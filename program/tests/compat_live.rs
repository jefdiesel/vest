//! Live-chain account fixture compatibility checks (P-04, PROGRAM-3).
//!
//! Reads every `*.hex` file in `program/tests/fixtures/live/` (36 real accounts captured from the
//! official LEZ v0.4.1 testnet `Ag79c…`: 1 `config.hex` + 35 schedules across native/token,
//! linear/cliff-linear/milestone, CLI/SDK/app/Names Wallet nonces, and every observed state).
//!
//! For each file:
//! 1. Decodes the raw hex bytes with the current `ConfigState` (leading byte `0xC0`) or
//!    `ScheduleState` (leading byte `0x01`), asserting full byte consumption.
//! 2. Re-encodes with Borsh and asserts exact byte-for-byte identity.
//! 3. For schedules, runs read-only maths (`vested_at`, `claimable_at`, `next_unlock_after`,
//!    `can_withdraw_float`, `signalled_total`) across key timestamps without panicking and checks
//!    basic bounds (`vested <= total`, `claimable <= vested`).
//! 4. Loads the raw bytes directly into an in-process `MiniLedger` and runs:
//!    - the NEW handlers' refusal paths (`TopUpFloat` and `WithdrawFloat` on config, native
//!      schedules, and live token schedules whose `float == 0, per_claim == 0`);
//!    - at least one OLD operation allowed by the schedule's state (`ClaimAsOf`, `Cancel`, and/or
//!      `SignalMilestone` -> `ClaimAsOf`; or deterministic terminal `ClaimAsOf`/`Cancel` refusals
//!      when a schedule is already cancelled with nothing left to claim) to prove old schedules
//!      continue working under the upgraded code.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use borsh::BorshDeserialize;
use lee_core::{
    account::{AccountId, Actor, ActorState},
    native_token,
    program::{ReceiveInput, SyncMessage},
};
use vesting_core::{Event, Schedule, ScheduleKind, FLOAT_WITHDRAW_DELAY_MS};
use vesting_program::{
    clock, config_address, handle, schedule_address, selector, Asset, ConfigState, Instruction,
    Internal, ScheduleState, VestingEvent, CONFIG_STATE_TAG, CONFIG_VERSION, STATE_VERSION,
};

const V: AccountId = AccountId::new([0xAA; 32]);
const STRANGER: AccountId = AccountId::new([0x99; 32]);
const DEST: AccountId = AccountId::new([0x55; 32]);

/// Minimal atomic depth-first LEZ message simulator for replaying live fixture bytes in-process.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MiniLedger {
    token_program: AccountId,
    vesting_states: BTreeMap<Actor, Vec<u8>>,
    native_balances: BTreeMap<AccountId, u128>,
    token_holdings: BTreeMap<AccountId, (AccountId, u128)>,
    events: Vec<(AccountId, Event)>,
}

impl MiniLedger {
    fn from_config_bytes(cfg_bytes: &[u8]) -> Self {
        let cfg = ConfigState::try_from_slice(cfg_bytes).expect("valid live ConfigState");
        let mut vesting_states = BTreeMap::new();
        vesting_states.insert(Actor::new(config_address(&V), V), cfg_bytes.to_vec());
        Self {
            token_program: cfg.token_program,
            vesting_states,
            native_balances: BTreeMap::new(),
            token_holdings: BTreeMap::new(),
            events: Vec::new(),
        }
    }

    fn apply_tx(
        &mut self,
        caller: AccountId,
        extra_grants: &[Actor],
        instr: &Instruction,
        now: u64,
    ) -> Result<Vec<(AccountId, Event)>, String> {
        let snapshot = self.clone();
        let start_events = self.events.len();
        let mut grants = BTreeSet::from([
            Actor::new(caller, V),
            Actor::native_balance(caller),
            Actor::new(caller, self.token_program),
        ]);
        for g in extra_grants {
            grants.insert(*g);
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.dispatch(
                Actor::new(caller, V),
                None,
                grants,
                borsh::to_vec(instr).unwrap(),
                now,
            );
        }));
        match result {
            Ok(()) => Ok(self.events[start_events..].to_vec()),
            Err(payload) => {
                *self = snapshot;
                let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                    (*s).to_string()
                } else if let Some(s) = payload.downcast_ref::<String>() {
                    s.clone()
                } else {
                    "panic".to_string()
                };
                Err(msg)
            }
        }
    }

    fn dispatch(
        &mut self,
        receiver: Actor,
        from: Option<Actor>,
        grants: BTreeSet<Actor>,
        message: Vec<u8>,
        now: u64,
    ) {
        if receiver.program_account_id == V {
            let pre = self
                .vesting_states
                .get(&receiver)
                .cloned()
                .unwrap_or_default();
            let resp = handle(&ReceiveInput {
                receiver,
                from,
                grants,
                pre_state: ActorState::from(pre),
                message,
            });
            if let Some(post) = resp.post_state {
                self.vesting_states.insert(receiver, post.into_inner());
            }
            for ev in &resp.events {
                if let Ok(ve) = VestingEvent::try_from_slice(&ev.data) {
                    assert_eq!(ev.selector, selector(&ve.event));
                    self.events.push((ve.schedule, ve.event));
                }
            }
            for sm in resp.sync_messages {
                self.deliver_sync(receiver, sm, now);
            }
        } else if receiver == clock::clock_actor() {
            let clock::Message::ReadTimestamp { granularity } =
                borsh::from_slice(&message).expect("clock read")
            else {
                panic!("unexpected clock message");
            };
            let rounded = (now / granularity) * granularity;
            let reply_to = from.expect("clock read has sender");
            self.dispatch(
                reply_to,
                Some(clock::clock_actor()),
                BTreeSet::new(),
                borsh::to_vec(&clock::Reply::Timestamp(rounded)).unwrap(),
                now,
            );
        } else if receiver.program_account_id == native_token::NATIVE_TOKEN_PROGRAM_ID {
            assert!(
                grants.contains(&receiver),
                "native transfer missing grant over {}",
                receiver.account_id
            );
            let native_token::Message::Transfer { to, amount } =
                borsh::from_slice(&message).expect("native transfer")
            else {
                panic!("unexpected native message");
            };
            let bal = self.native_balances.entry(receiver.account_id).or_insert(0);
            assert!(
                *bal >= amount,
                "native balance short on {}: have {}, need {}",
                receiver.account_id,
                *bal,
                amount
            );
            *bal -= amount;
            *self.native_balances.entry(to).or_insert(0) += amount;
        } else if receiver.program_account_id == self.token_program {
            match borsh::from_slice::<token_core::Message>(&message).expect("token message") {
                token_core::Message::InitializeHolding { definition } => {
                    assert!(
                        grants.contains(&receiver),
                        "InitializeHolding missing grant over {}",
                        receiver.account_id
                    );
                    self.token_holdings
                        .entry(receiver.account_id)
                        .or_insert((definition, 0));
                }
                token_core::Message::Transfer { to, amount } => {
                    assert!(
                        grants.contains(&receiver),
                        "token Transfer missing grant over {}",
                        receiver.account_id
                    );
                    let (def, bal) = self
                        .token_holdings
                        .get_mut(&receiver.account_id)
                        .expect("sender token holding exists");
                    let def = *def;
                    assert!(*bal >= amount, "token balance short");
                    *bal -= amount;
                    let entry = self.token_holdings.entry(to).or_insert((def, 0));
                    assert_eq!(entry.0, def, "destination holds different token");
                    entry.1 += amount;
                }
                other => panic!("unexpected token message: {other:?}"),
            }
        } else {
            panic!("unknown target actor: {receiver:?}");
        }
    }

    fn deliver_sync(&mut self, sender: Actor, sm: SyncMessage, now: u64) {
        let mut grants = sm.grants;
        for seed in &sm.pda_seeds {
            let derived = AccountId::for_public_pda(&sender.program_account_id, seed);
            if derived == sm.to.account_id {
                grants.insert(sm.to);
            }
        }
        self.dispatch(sm.to, Some(sender), grants, sm.message, now);
    }

    fn schedule_state(&self, s: AccountId) -> ScheduleState {
        let bytes = &self.vesting_states[&Actor::new(s, V)];
        ScheduleState::try_from_slice(bytes).unwrap()
    }

    fn native(&self, a: AccountId) -> u128 {
        self.native_balances.get(&a).copied().unwrap_or(0)
    }

    fn tokens(&self, a: AccountId) -> u128 {
        self.token_holdings.get(&a).map_or(0, |(_, b)| *b)
    }
}

fn decode_hex_fixture(label: &str, text: &str) -> Vec<u8> {
    let mut clean = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let body = trimmed
            .strip_prefix("0x")
            .or_else(|| trimmed.strip_prefix("0X"))
            .unwrap_or(trimmed);
        for ch in body.chars() {
            if !ch.is_whitespace() {
                clean.push(ch);
            }
        }
    }
    assert!(
        !clean.is_empty(),
        "fixture {label}: hex content must not be empty"
    );
    assert_eq!(
        clean.len() % 2,
        0,
        "fixture {label}: hex length must be even (got {})",
        clean.len()
    );
    (0..clean.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&clean[i..i + 2], 16)
                .unwrap_or_else(|e| panic!("fixture {label}: invalid hex at offset {i}: {e}"))
        })
        .collect()
}

fn exercise_schedule_maths(label: &str, sched: &Schedule) {
    let mut times = vec![
        0u64,
        sched.last_time.saturating_sub(1),
        sched.last_time,
        sched.last_time.saturating_add(1),
        sched.last_time.saturating_add(FLOAT_WITHDRAW_DELAY_MS),
        sched
            .last_time
            .saturating_add(FLOAT_WITHDRAW_DELAY_MS)
            .saturating_add(1),
        u64::MAX,
    ];
    match &sched.kind {
        ScheduleKind::Linear { start, end } => {
            times.extend([
                start.saturating_sub(1),
                *start,
                start.saturating_add(end.saturating_sub(*start) / 2),
                *end,
                end.saturating_add(FLOAT_WITHDRAW_DELAY_MS),
                end.saturating_add(FLOAT_WITHDRAW_DELAY_MS)
                    .saturating_add(1),
            ]);
        }
        ScheduleKind::CliffLinear { start, cliff, end } => {
            times.extend([
                start.saturating_sub(1),
                *start,
                cliff.saturating_sub(1),
                *cliff,
                cliff.saturating_add(end.saturating_sub(*cliff) / 2),
                *end,
                end.saturating_add(FLOAT_WITHDRAW_DELAY_MS),
                end.saturating_add(FLOAT_WITHDRAW_DELAY_MS)
                    .saturating_add(1),
            ]);
        }
        ScheduleKind::Milestone { .. } => {
            let sig = sched.signalled_total();
            assert!(
                sig <= sched.total,
                "fixture {label}: signalled_total ({sig}) exceeded total ({})",
                sched.total
            );
        }
    }
    if let Some(cancel) = &sched.cancelled {
        times.push(cancel.at);
        times.push(cancel.at.saturating_add(FLOAT_WITHDRAW_DELAY_MS));
        times.push(
            cancel
                .at
                .saturating_add(FLOAT_WITHDRAW_DELAY_MS)
                .saturating_add(1),
        );
    }

    for t in times {
        let vested = sched.vested_at(t);
        let claimable = sched.claimable_at(t);
        let _next = sched.next_unlock_after(t);
        let _can_withdraw = sched.can_withdraw_float(t);
        assert!(
            vested <= sched.total,
            "fixture {label}: vested_at({t}) = {vested} exceeded total {}",
            sched.total
        );
        assert!(
            claimable <= vested,
            "fixture {label}: claimable_at({t}) = {claimable} exceeded vested {vested}"
        );
        assert!(
            claimable <= sched.total.saturating_sub(sched.claimed),
            "fixture {label}: claimable_at({t}) = {claimable} exceeded unclaimed remainder"
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FixtureKind {
    Config,
    Schedule,
}

fn check_fixture_bytes(label: &str, bytes: &[u8]) -> FixtureKind {
    assert!(!bytes.is_empty(), "fixture {label}: empty bytes");
    match bytes[0] {
        CONFIG_STATE_TAG => {
            let cfg = ConfigState::try_from_slice(bytes)
                .unwrap_or_else(|e| panic!("fixture {label}: failed to decode ConfigState: {e}"));
            assert_eq!(cfg.tag, CONFIG_STATE_TAG, "fixture {label}: config tag");
            assert_eq!(
                cfg.version, CONFIG_VERSION,
                "fixture {label}: config version"
            );
            let reencoded = borsh::to_vec(&cfg).expect("re-encode ConfigState");
            assert_eq!(
                reencoded, bytes,
                "fixture {label}: ConfigState re-encoded bytes drifted from raw fixture"
            );
            FixtureKind::Config
        }
        STATE_VERSION => {
            let state = ScheduleState::try_from_slice(bytes)
                .unwrap_or_else(|e| panic!("fixture {label}: failed to decode ScheduleState: {e}"));
            assert_eq!(
                state.version, STATE_VERSION,
                "fixture {label}: schedule state version"
            );
            let reencoded = borsh::to_vec(&state).expect("re-encode ScheduleState");
            assert_eq!(
                reencoded, bytes,
                "fixture {label}: ScheduleState re-encoded bytes drifted from raw fixture"
            );
            if let Some(sched) = &state.schedule {
                exercise_schedule_maths(label, sched);
            }
            FixtureKind::Schedule
        }
        other => panic!(
            "fixture {label}: unrecognized leading byte 0x{other:02x} (expected ScheduleState version 0x{STATE_VERSION:02x} or ConfigState tag 0x{CONFIG_STATE_TAG:02x})"
        ),
    }
}

#[derive(Default)]
struct LiveLedgerStats {
    claims_ok: usize,
    cancels_ok: usize,
    milestone_signals_ok: usize,
    terminal_checked: usize,
    new_handler_refusals_ok: usize,
}

fn exercise_live_config_in_ledger(label: &str, cfg_bytes: &[u8], stats: &mut LiveLedgerStats) {
    let cfg = ConfigState::try_from_slice(cfg_bytes).unwrap();
    let mut ledger = MiniLedger::from_config_bytes(cfg_bytes);
    ledger.native_balances.insert(STRANGER, 10_000_000);
    let c = config_address(&V);

    // New handlers refuse config account C.
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: c,
                amount: 1_000,
            },
            1_000,
        )
        .unwrap_err();
    assert!(
        err.contains("config account is not a schedule"),
        "{label}: TopUpFloat on config: {err}"
    );
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::WithdrawFloat { schedule: c },
            1_000,
        )
        .unwrap_err();
    assert!(
        err.contains("config account is not a schedule"),
        "{label}: WithdrawFloat on config: {err}"
    );
    stats.new_handler_refusals_ok += 2;

    // Old config paths: AssertTokenProgram accepts pinned token program, refuses another;
    // second InitConfig is refused.
    let ok_assert = handle(&ReceiveInput {
        receiver: Actor::new(c, V),
        from: Some(Actor::new(STRANGER, V)),
        grants: BTreeSet::new(),
        pre_state: ActorState::from(cfg_bytes.to_vec()),
        message: borsh::to_vec(&Internal::AssertTokenProgram {
            program: cfg.token_program,
        })
        .unwrap(),
    });
    assert!(ok_assert.post_state.is_none());

    let bad_assert = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handle(&ReceiveInput {
            receiver: Actor::new(c, V),
            from: Some(Actor::new(STRANGER, V)),
            grants: BTreeSet::new(),
            pre_state: ActorState::from(cfg_bytes.to_vec()),
            message: borsh::to_vec(&Internal::AssertTokenProgram {
                program: AccountId::new([0xEE; 32]),
            })
            .unwrap(),
        })
    }));
    let msg = bad_assert
        .unwrap_err()
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    assert!(
        msg.contains("vesting error 24"),
        "{label}: wrong token program must fail with code 24, got: {msg}"
    );

    let reinit = ledger
        .apply_tx(
            V,
            &[],
            &Instruction::InitConfig {
                token_program: cfg.token_program,
            },
            1_000,
        )
        .unwrap_err();
    assert!(
        reinit.contains("config already initialized"),
        "{label}: second InitConfig: {reinit}"
    );
}

fn exercise_live_schedule_in_ledger(
    label: &str,
    cfg_bytes: &[u8],
    raw_bytes: &[u8],
    stats: &mut LiveLedgerStats,
) {
    let state = ScheduleState::try_from_slice(raw_bytes).unwrap();
    let sched = state
        .schedule
        .as_ref()
        .unwrap_or_else(|| panic!("{label}: live schedule must have schedule = Some(...)"));
    assert!(
        state.pending.is_none(),
        "{label}: live schedule at rest must have pending = None"
    );
    // Live testnet inventory fact: all 337 live schedules currently have float == 0, per_claim == 0.
    assert_eq!(state.float, 0, "{label}: expected live float == 0");
    assert_eq!(state.per_claim, 0, "{label}: expected live per_claim == 0");

    let creator = AccountId::new(sched.creator);
    let bene = AccountId::new(sched.beneficiary);
    let cancel_auth = AccountId::new(sched.cancel_authority);
    let milestone_auth = AccountId::new(sched.milestone_authority);
    let s = schedule_address(&V, &creator, &state.nonce);

    let claimable_ever = sched
        .cancelled
        .as_ref()
        .map_or(sched.total, |c| c.vested_at_cancel);
    let remaining_escrow = claimable_ever.saturating_sub(sched.claimed);

    let mut base = MiniLedger::from_config_bytes(cfg_bytes);
    base.vesting_states
        .insert(Actor::new(s, V), raw_bytes.to_vec());
    base.native_balances.insert(STRANGER, 10_000_000);
    match state.asset {
        Asset::Native => {
            base.native_balances.insert(s, remaining_escrow);
        }
        Asset::Token {
            program,
            definition,
        } => {
            assert_eq!(
                program, base.token_program,
                "{label}: live token schedule must match live config.hex token_program"
            );
            base.token_holdings
                .insert(s, (definition, remaining_escrow));
            base.native_balances.insert(s, state.float);
        }
    }

    // -------------------------------------------------------------------------
    // 1. NEW handlers' refusal paths (in-process ledger)
    // -------------------------------------------------------------------------
    let t_after = match &sched.kind {
        ScheduleKind::Linear { end, .. } | ScheduleKind::CliffLinear { end, .. } => end
            .max(&sched.last_time)
            .saturating_add(FLOAT_WITHDRAW_DELAY_MS)
            .saturating_add(1),
        ScheduleKind::Milestone { .. } => sched
            .last_time
            .saturating_add(FLOAT_WITHDRAW_DELAY_MS)
            .saturating_add(1),
    };

    {
        let mut l = base.clone();
        // TopUpFloat: refused with code 27 (NoFloatSponsor) on both native and unsponsored
        // (`per_claim == 0`) live token schedules; escrow and state untouched.
        let err = l
            .apply_tx(
                STRANGER,
                &[],
                &Instruction::TopUpFloat {
                    schedule: s,
                    amount: 1_000,
                },
                sched.last_time,
            )
            .unwrap_err();
        assert!(
            err.contains("vesting error 27"),
            "{label}: expected TopUpFloat refusal code 27, got: {err}"
        );
        assert_eq!(l, base, "{label}: failed TopUpFloat must revert cleanly");
        stats.new_handler_refusals_ok += 1;

        // WithdrawFloat by creator: refused with code 29 (NoFloatToWithdraw) on both native and
        // float == 0 live token schedules; escrow and state untouched.
        let err = l
            .apply_tx(
                creator,
                &[],
                &Instruction::WithdrawFloat { schedule: s },
                t_after,
            )
            .unwrap_err();
        assert!(
            err.contains("vesting error 29"),
            "{label}: expected WithdrawFloat refusal code 29, got: {err}"
        );
        assert_eq!(l, base, "{label}: failed WithdrawFloat must revert cleanly");
        stats.new_handler_refusals_ok += 1;

        // WithdrawFloat by non-creator STRANGER: code 29 on native (asset check runs first),
        // code 28 (NotCreator) on token schedules.
        let expected_code = match state.asset {
            Asset::Native => "vesting error 29",
            Asset::Token { .. } => "vesting error 28",
        };
        let err = l
            .apply_tx(
                STRANGER,
                &[],
                &Instruction::WithdrawFloat { schedule: s },
                t_after,
            )
            .unwrap_err();
        assert!(
            err.contains(expected_code),
            "{label}: expected non-creator WithdrawFloat refusal {expected_code}, got: {err}"
        );
        assert_eq!(l, base);
        stats.new_handler_refusals_ok += 1;
    }

    // -------------------------------------------------------------------------
    // 2. OLD operations allowed by the schedule's live state (proving old schedules still work)
    // -------------------------------------------------------------------------
    let mut ran_old_op = false;

    // (a) Claim (directly if claimable now or by `end` for time-based schedules; or after
    //     Signalling the first unsignalled tranche for an uncancelled Milestone schedule).
    let direct_claim_time: Option<u64> = if sched.cancelled.is_some() {
        if sched.claimed < claimable_ever {
            Some(sched.last_time)
        } else {
            None
        }
    } else if sched.claimed < sched.total {
        match &sched.kind {
            ScheduleKind::Linear { end, .. } | ScheduleKind::CliffLinear { end, .. } => {
                Some((*end).max(sched.last_time))
            }
            ScheduleKind::Milestone { .. } => {
                if sched.signalled_total() > sched.claimed {
                    Some(sched.last_time)
                } else {
                    None
                }
            }
        }
    } else {
        None
    };

    if let Some(t_claim) = direct_claim_time {
        let mut l = base.clone();
        let expected_payout = sched.claimable_at(t_claim);
        assert!(expected_payout > 0, "{label}: expected positive claimable");
        let evs = l
            .apply_tx(
                bene,
                &[],
                &Instruction::ClaimAsOf {
                    schedule: s,
                    to: DEST,
                    to_private: false,
                    as_of: t_claim,
                },
                t_claim,
            )
            .unwrap_or_else(|e| panic!("{label}: ClaimAsOf failed: {e}"));
        assert!(
            evs.iter().any(|(addr, ev)| {
                *addr == s
                    && matches!(ev, Event::Claimed { amount, .. } if *amount == expected_payout)
            }),
            "{label}: expected Claimed({expected_payout}), got {evs:?}"
        );
        match state.asset {
            Asset::Native => {
                assert_eq!(l.native(DEST), expected_payout, "{label}: native payout");
                assert_eq!(
                    l.native(s),
                    remaining_escrow - expected_payout,
                    "{label}: remaining native escrow"
                );
            }
            Asset::Token { .. } => {
                assert_eq!(l.tokens(DEST), expected_payout, "{label}: token payout");
                assert_eq!(
                    l.tokens(s),
                    remaining_escrow - expected_payout,
                    "{label}: remaining token escrow"
                );
            }
        }
        assert_eq!(
            l.schedule_state(s).schedule.unwrap().claimed,
            sched.claimed + expected_payout
        );
        stats.claims_ok += 1;
        ran_old_op = true;
    } else if sched.cancelled.is_none() && sched.claimed < sched.total {
        // Uncancelled milestone with no currently-unclaimed signalled tranche: signal first
        // unsignalled tranche, then claim it.
        if let ScheduleKind::Milestone { tranches } = &sched.kind {
            let next_idx = (0..tranches.len())
                .find(|&i| !sched.is_signalled(i))
                .unwrap_or_else(|| {
                    panic!("{label}: milestone has unclaimed total but all signalled")
                });
            let tranche_amount = tranches[next_idx];
            let mut l = base.clone();
            let t_sig = sched.last_time.saturating_add(1);
            let sig_evs = l
                .apply_tx(
                    milestone_auth,
                    &[],
                    &Instruction::SignalMilestone {
                        schedule: s,
                        index: next_idx as u32,
                    },
                    t_sig,
                )
                .unwrap_or_else(|e| panic!("{label}: SignalMilestone({next_idx}) failed: {e}"));
            assert!(
                sig_evs.iter().any(|(addr, ev)| {
                    *addr == s
                        && matches!(
                            ev,
                            Event::MilestoneSignalled { index, amount, .. }
                                if *index == next_idx as u16 && *amount == tranche_amount
                        )
                }),
                "{label}: expected MilestoneSignalled({next_idx}, {tranche_amount}), got {sig_evs:?}"
            );
            stats.milestone_signals_ok += 1;

            let claim_evs = l
                .apply_tx(
                    bene,
                    &[],
                    &Instruction::ClaimAsOf {
                        schedule: s,
                        to: DEST,
                        to_private: false,
                        as_of: t_sig,
                    },
                    t_sig,
                )
                .unwrap_or_else(|e| panic!("{label}: post-signal ClaimAsOf failed: {e}"));
            assert!(
                claim_evs.iter().any(|(addr, ev)| {
                    *addr == s
                        && matches!(ev, Event::Claimed { amount, .. } if *amount == tranche_amount)
                }),
                "{label}: expected Claimed({tranche_amount}), got {claim_evs:?}"
            );
            match state.asset {
                Asset::Native => assert_eq!(l.native(DEST), tranche_amount),
                Asset::Token { .. } => assert_eq!(l.tokens(DEST), tranche_amount),
            }
            stats.claims_ok += 1;
            ran_old_op = true;
        }
    }

    // (b) Cancel (whenever the live schedule is cancelable and not yet cancelled).
    if sched.cancelable && sched.cancelled.is_none() {
        let mut l = base.clone();
        let t_cancel = sched.last_time;
        let expected_vested = sched.vested_at(t_cancel);
        let expected_refund = sched.total - expected_vested;
        let creator_before = match state.asset {
            Asset::Native => l.native(creator),
            Asset::Token { .. } => l.tokens(creator),
        };
        let evs = l
            .apply_tx(
                cancel_auth,
                &[],
                &Instruction::Cancel { schedule: s },
                t_cancel,
            )
            .unwrap_or_else(|e| panic!("{label}: Cancel failed: {e}"));
        assert!(
            evs.iter().any(|(addr, ev)| {
                *addr == s
                    && matches!(
                        ev,
                        Event::Cancelled {
                            vested_at_cancel,
                            refund,
                            ..
                        } if *vested_at_cancel == expected_vested && *refund == expected_refund
                    )
            }),
            "{label}: expected Cancelled(vested={expected_vested}, refund={expected_refund}), got {evs:?}"
        );
        let creator_after = match state.asset {
            Asset::Native => l.native(creator),
            Asset::Token { .. } => l.tokens(creator),
        };
        assert_eq!(
            creator_after,
            creator_before + expected_refund,
            "{label}: creator refund mismatch"
        );
        assert!(l.schedule_state(s).schedule.unwrap().cancelled.is_some());
        stats.cancels_ok += 1;
        ran_old_op = true;
    }

    // (c) Terminal schedules (already cancelled AND everything vested already claimed):
    //     verify ClaimAsOf refuses cleanly with code 9 and Cancel refuses cleanly with code 15.
    if !ran_old_op {
        assert!(
            sched.cancelled.is_some() && sched.claimed >= claimable_ever,
            "{label}: non-terminal schedule did not run a mutating old op"
        );
        let mut l = base.clone();
        let err_claim = l
            .apply_tx(
                bene,
                &[],
                &Instruction::ClaimAsOf {
                    schedule: s,
                    to: DEST,
                    to_private: false,
                    as_of: sched.last_time,
                },
                sched.last_time,
            )
            .unwrap_err();
        assert!(
            err_claim.contains("vesting error 9"),
            "{label}: terminal ClaimAsOf expected code 9, got: {err_claim}"
        );
        let err_cancel = l
            .apply_tx(
                cancel_auth,
                &[],
                &Instruction::Cancel { schedule: s },
                sched.last_time,
            )
            .unwrap_err();
        assert!(
            err_cancel.contains("vesting error 15"),
            "{label}: terminal Cancel expected code 15, got: {err_cancel}"
        );
        stats.terminal_checked += 1;
    }
}

#[test]
fn live_testnet_fixtures_decode_roundtrip_maths_and_in_process_ledger() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/live");
    assert!(
        dir.exists(),
        "live fixtures directory missing: {}",
        dir.display()
    );
    let mut hex_files: Vec<PathBuf> = Vec::new();
    let entries =
        std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("failed to read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("hex") {
            hex_files.push(path);
        }
    }
    hex_files.sort();
    assert!(
        hex_files.len() >= 36,
        "expected at least 36 live fixture files in {}, found {}",
        dir.display(),
        hex_files.len()
    );

    let mut configs: Vec<(String, Vec<u8>)> = Vec::new();
    let mut schedules: Vec<(String, Vec<u8>)> = Vec::new();
    for path in &hex_files {
        let label = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("<unknown>")
            .to_string();
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let bytes = decode_hex_fixture(&label, &text);
        match check_fixture_bytes(&label, &bytes) {
            FixtureKind::Config => configs.push((label, bytes)),
            FixtureKind::Schedule => schedules.push((label, bytes)),
        }
    }
    assert!(
        !configs.is_empty(),
        "expected live config.hex fixture in {}",
        dir.display()
    );
    assert!(
        schedules.len() >= 35,
        "expected at least 35 live schedule fixtures, found {}",
        schedules.len()
    );

    let mut stats = LiveLedgerStats::default();
    let cfg_bytes = &configs[0].1;
    for (label, bytes) in &configs {
        exercise_live_config_in_ledger(label, bytes, &mut stats);
    }
    for (label, bytes) in &schedules {
        exercise_live_schedule_in_ledger(label, cfg_bytes, bytes, &mut stats);
    }

    assert_eq!(
        stats.new_handler_refusals_ok,
        configs.len() * 2 + schedules.len() * 3
    );
    assert!(stats.claims_ok > 0, "expected live schedules to run claims");
    assert!(
        stats.cancels_ok > 0,
        "expected live schedules to run cancels"
    );
    println!(
        "compat_live: checked {} live fixture file(s) in {} ({} schedule(s), {} config(s)); \
         in-process ledger: {} new-handler refusals verified, {} claims ok, {} cancels ok, \
         {} milestone signals ok, {} terminal schedules verified (all live schedules have float=0, per_claim=0)",
        hex_files.len(),
        dir.display(),
        schedules.len(),
        configs.len(),
        stats.new_handler_refusals_ok,
        stats.claims_ok,
        stats.cancels_ok,
        stats.milestone_signals_ok,
        stats.terminal_checked,
    );
}

#[test]
fn checker_handles_all_schedule_kinds_states_and_config() {
    use vesting_core::CancelRecord;

    fn encode_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    let cfg = ConfigState {
        tag: CONFIG_STATE_TAG,
        version: CONFIG_VERSION,
        token_program: AccountId::new([0xBB; 32]),
    };
    let cfg_hex = format!(
        "# config sample\n0x{}\n",
        encode_hex(&borsh::to_vec(&cfg).unwrap())
    );
    assert_eq!(
        check_fixture_bytes("synthetic_config", &decode_hex_fixture("cfg", &cfg_hex)),
        FixtureKind::Config
    );

    let cases = [
        (
            "native_linear",
            ScheduleState {
                version: STATE_VERSION,
                nonce: [1; 32],
                asset: Asset::Native,
                schedule: Some(Schedule {
                    creator: [1; 32],
                    beneficiary: [2; 32],
                    token: [0; 32],
                    total: 10_000,
                    claimed: 2_500,
                    kind: ScheduleKind::Linear {
                        start: 1_000,
                        end: 11_000,
                    },
                    cancelable: true,
                    transferable: false,
                    cancel_authority: [1; 32],
                    milestone_authority: [1; 32],
                    signalled: vec![],
                    cancelled: None,
                    last_time: 3_500,
                    version: 1,
                }),
                float: 0,
                per_claim: 0,
                pending: None,
            },
        ),
        (
            "token_cliff_cancelled",
            ScheduleState {
                version: STATE_VERSION,
                nonce: [2; 32],
                asset: Asset::Token {
                    program: AccountId::new([0xBB; 32]),
                    definition: AccountId::new([0xCC; 32]),
                },
                schedule: Some(Schedule {
                    creator: [1; 32],
                    beneficiary: [2; 32],
                    token: [0xCC; 32],
                    total: 10_000,
                    claimed: 1_000,
                    kind: ScheduleKind::CliffLinear {
                        start: 1_000,
                        cliff: 4_000,
                        end: 11_000,
                    },
                    cancelable: true,
                    transferable: true,
                    cancel_authority: [5; 32],
                    milestone_authority: [1; 32],
                    signalled: vec![],
                    cancelled: Some(CancelRecord {
                        at: 6_000,
                        vested_at_cancel: 5_000,
                    }),
                    last_time: 6_000,
                    version: 1,
                }),
                float: 600,
                per_claim: 300,
                pending: None,
            },
        ),
        (
            "token_milestone_signalled",
            ScheduleState {
                version: STATE_VERSION,
                nonce: [3; 32],
                asset: Asset::Token {
                    program: AccountId::new([0xBB; 32]),
                    definition: AccountId::new([0xCC; 32]),
                },
                schedule: Some(Schedule {
                    creator: [1; 32],
                    beneficiary: [2; 32],
                    token: [0xCC; 32],
                    total: 1_000,
                    claimed: 400,
                    kind: ScheduleKind::Milestone {
                        tranches: vec![400, 600],
                    },
                    cancelable: false,
                    transferable: false,
                    cancel_authority: [1; 32],
                    milestone_authority: [6; 32],
                    signalled: vec![1],
                    cancelled: None,
                    last_time: 5_000,
                    version: 1,
                }),
                float: 500,
                per_claim: 250,
                pending: None,
            },
        ),
    ];

    for (label, st) in cases {
        let raw = borsh::to_vec(&st).unwrap();
        let hex_text = encode_hex(&raw);
        let decoded = decode_hex_fixture(label, &hex_text);
        assert_eq!(check_fixture_bytes(label, &decoded), FixtureKind::Schedule);
    }
}
