//! Comprehensive program-level tests for PROGRAM-1 / PROGRAM-2 / PROGRAM-3 changes:
//! 1. `TopUpFloat`: happy paths (third-party payer, zero-deposit sponsor), every refusal
//!    (zero amount, native schedule, unsponsored token schedule, `per_claim == 0`, overflow,
//!    config target, unauthorized, dust `< per_claim`, cancelled, fully claimed, already
//!    withdrawable under the owner's P-01 rule), and `FloatToppedUp` event.
//! 2. `WithdrawFloat`: owner's P-01 rule boundary tests for every bullet on native-fee token
//!    schedules (fully claimed; cancelled with everything vested claimed vs cancelled with
//!    unclaimed vested tokens refused until more than 365 days after `cancel.at`; more than 365
//!    days past `end` for `Linear` & `CliffLinear`; milestone schedules after full claim,
//!    cancelled-and-claimed, more than 365 days after `cancel.at`, or more than 365 days after
//!    `last_time`), preserved automatic float refund on final claim & zero-vested cancel, every
//!    refusal, stray deposit handling, and `FloatWithdrawn` event.
//! 3. Conservation: escrow `(S, T)` / native vesting escrow `(S, native)` is never used for float,
//!    and float `(S, native)` is never used for token escrow.
//! 4. On-chain sink guards (V-05): `Create`, `Claim`, `ClaimAsOf`, and `TransferBeneficiary`
//!    refuse zero address, schedule's own account `S` (state, native, token holding), and
//!    config account `C`, both at `on_instruction` and at `on_internal`/`run_op`.

use std::collections::{BTreeMap, BTreeSet};

use borsh::BorshDeserialize;
use lee_core::{
    account::{AccountId, Actor, ActorState},
    native_token,
    program::{ReceiveInput, Response, SyncMessage},
};
use vesting_core::{Event, ScheduleKind};
use vesting_program::{
    clock, config_address, handle, schedule_address, selector, Asset, ConfigState, Instruction,
    Internal, NewSchedule, Op, ScheduleState, Sponsor, VestingEvent, CONFIG_STATE_TAG,
    CONFIG_VERSION, FLOAT_WITHDRAW_DELAY_MS,
};

const V: AccountId = AccountId::new([0xAA; 32]);
const TOKEN_PROGRAM: AccountId = AccountId::new([0xBB; 32]);
const DEF: AccountId = AccountId::new([0xCC; 32]);
const CREATOR: AccountId = AccountId::new([0x01; 32]);
const BENE: AccountId = AccountId::new([0x02; 32]);
const BENE2: AccountId = AccountId::new([0x03; 32]);
const STRANGER: AccountId = AccountId::new([0x04; 32]);
const CANCEL_AUTH: AccountId = AccountId::new([0x05; 32]);

/// Atomic depth-first LEZ message simulator tracking vesting actors, native LEZ balances,
/// and canonical token holdings. Any panic rolls back the entire transaction atomically.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MiniLedger {
    vesting_states: BTreeMap<Actor, Vec<u8>>,
    native_balances: BTreeMap<AccountId, u128>,
    token_holdings: BTreeMap<AccountId, (AccountId, u128)>,
    events: Vec<(AccountId, Event)>,
}

impl MiniLedger {
    fn new() -> Self {
        let mut vesting_states = BTreeMap::new();
        let cfg = ConfigState {
            tag: CONFIG_STATE_TAG,
            version: CONFIG_VERSION,
            token_program: TOKEN_PROGRAM,
        };
        vesting_states.insert(
            Actor::new(config_address(&V), V),
            borsh::to_vec(&cfg).unwrap(),
        );
        Self {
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
            Actor::new(caller, TOKEN_PROGRAM),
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
        } else if receiver.program_account_id == TOKEN_PROGRAM {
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

fn sponsored_token_params(nonce: [u8; 32], sponsor: Option<Sponsor>) -> NewSchedule {
    NewSchedule {
        nonce,
        beneficiary: BENE,
        asset: Asset::Token {
            program: TOKEN_PROGRAM,
            definition: DEF,
        },
        total: 10_000,
        kind: ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        cancelable: Some(true),
        transferable: Some(true),
        cancel_authority: None,
        milestone_authority: None,
        sponsor,
    }
}

fn native_params(nonce: [u8; 32]) -> NewSchedule {
    NewSchedule {
        nonce,
        beneficiary: BENE,
        asset: Asset::Native,
        total: 10_000,
        kind: ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        cancelable: Some(true),
        transferable: Some(true),
        cancel_authority: None,
        milestone_authority: None,
        sponsor: None,
    }
}

fn deliver_raw(
    to: AccountId,
    from: Option<Actor>,
    authorized: bool,
    pre: &[u8],
    message: Vec<u8>,
) -> Response {
    handle(&ReceiveInput {
        receiver: Actor::new(to, V),
        from,
        grants: if authorized {
            BTreeSet::from([Actor::new(to, V)])
        } else {
            BTreeSet::new()
        },
        pre_state: ActorState::from(pre.to_vec()),
        message,
    })
}

// =========================================================================
// 1. TopUpFloat paths & refusals
// =========================================================================

#[test]
fn top_up_float_allows_anyone_on_sponsored_schedule_and_refuses_invalid_cases() {
    let mut ledger = MiniLedger::new();
    ledger.native_balances.insert(CREATOR, 50_000);
    ledger.native_balances.insert(STRANGER, 20_000);
    ledger.token_holdings.insert(CREATOR, (DEF, 100_000));

    // Create sponsored token schedule (deposit 1_000, per_claim 300).
    let nonce1 = [0x11; 32];
    let s1 = schedule_address(&V, &CREATOR, &nonce1);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce1,
                    Some(Sponsor {
                        deposit: 1_000,
                        per_claim: 300,
                    }),
                )],
            },
            1_000,
        )
        .unwrap();
    let schedule_before = ledger.schedule_state(s1).schedule.unwrap();

    // Third-party STRANGER tops up 600 LEZ -> float 1_000 -> 1_600; Schedule untouched.
    let evs = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s1,
                amount: 600,
            },
            5_000,
        )
        .unwrap();
    assert_eq!(
        evs,
        vec![(
            s1,
            Event::FloatToppedUp {
                payer: *STRANGER.value(),
                amount: 600,
                float_total: 1_600,
            }
        )]
    );
    let st1 = ledger.schedule_state(s1);
    assert_eq!(st1.float, 1_600);
    assert_eq!(ledger.native(s1), 1_600);
    assert_eq!(ledger.native(STRANGER), 19_400);
    assert_eq!(ledger.tokens(s1), 10_000);
    assert_eq!(
        st1.schedule.unwrap(),
        schedule_before,
        "TopUpFloat must never mutate core::Schedule (including last_time)"
    );

    // Zero-deposit sponsored schedule (deposit 0, per_claim 200) can be topped up.
    let nonce_zero_dep = [0x12; 32];
    let s_zd = schedule_address(&V, &CREATOR, &nonce_zero_dep);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce_zero_dep,
                    Some(Sponsor {
                        deposit: 0,
                        per_claim: 200,
                    }),
                )],
            },
            1_000,
        )
        .unwrap();
    ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_zd,
                amount: 400,
            },
            2_000,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_zd).float, 400);
    assert_eq!(ledger.native(s_zd), 400);

    // Refusal: amount == 0 -> code 26 (ZeroFloatAmount).
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s1,
                amount: 0,
            },
            5_000,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 26"), "{err}");

    // Refusal: unsponsored token schedule (sponsor: None -> per_claim == 0) -> code 27.
    let nonce_unspon = [0x13; 32];
    let s_unspon = schedule_address(&V, &CREATOR, &nonce_unspon);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(nonce_unspon, None)],
            },
            1_000,
        )
        .unwrap();
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_unspon,
                amount: 100,
            },
            5_000,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 27"), "{err}");

    // Refusal: token schedule with deposit > 0 but per_claim == 0 -> code 27.
    let nonce_pc0 = [0x14; 32];
    let s_pc0 = schedule_address(&V, &CREATOR, &nonce_pc0);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce_pc0,
                    Some(Sponsor {
                        deposit: 500,
                        per_claim: 0,
                    }),
                )],
            },
            1_000,
        )
        .unwrap();
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_pc0,
                amount: 100,
            },
            5_000,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 27"), "{err}");

    // Refusal: native schedule -> code 27 (never pollutes native vesting escrow).
    let nonce_nat = [0x15; 32];
    let s_nat = schedule_address(&V, &CREATOR, &nonce_nat);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![native_params(nonce_nat)],
            },
            1_000,
        )
        .unwrap();
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_nat,
                amount: 100,
            },
            5_000,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 27"), "{err}");
    assert_eq!(ledger.native(s_nat), 10_000);

    // Refusal: targeting config account C.
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: config_address(&V),
                amount: 100,
            },
            5_000,
        )
        .unwrap_err();
    assert!(err.contains("config account is not a schedule"), "{err}");

    // Refusal: dust top-up below per_claim (P-02) -> code 33 (FloatTopUpBelowPerClaim).
    for dust in [1u128, 299] {
        let err = ledger
            .apply_tx(
                STRANGER,
                &[],
                &Instruction::TopUpFloat {
                    schedule: s1,
                    amount: dust,
                },
                5_000,
            )
            .unwrap_err();
        assert!(err.contains("vesting error 33"), "dust={dust}: {err}");
    }
    // Exact boundary amount == per_claim (300) succeeds.
    ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s1,
                amount: 300,
            },
            5_000,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s1).float, 1_900);

    // Owner's P-01 rule + P-03: 30d + 1ms and exact 365d past end are NOT yet withdrawable,
    // so TopUpFloat succeeds; > 365d past end IS withdrawable, so TopUpFloat refuses (code 36).
    let exact_30d = 11_000 + 30 * 24 * 60 * 60 * 1_000;
    let exact_365d = 11_000 + FLOAT_WITHDRAW_DELAY_MS;
    ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s1,
                amount: 300,
            },
            exact_30d + 1,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s1).float, 2_200);
    ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s1,
                amount: 300,
            },
            exact_365d,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s1).float, 2_500);
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s1,
                amount: 300,
            },
            exact_365d + 1,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 36"), "{err}");

    // Refusal: cancelled schedule (P-03) -> code 34.
    let nonce_canc = [0x16; 32];
    let s_canc = schedule_address(&V, &CREATOR, &nonce_canc);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce_canc,
                    Some(Sponsor {
                        deposit: 500,
                        per_claim: 200,
                    }),
                )],
            },
            1_000,
        )
        .unwrap();
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Cancel { schedule: s_canc },
            6_000,
        )
        .unwrap();
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_canc,
                amount: 200,
            },
            6_100,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 34"), "{err}");

    // Refusal: fully claimed schedule (P-03) -> code 35.
    let nonce_full = [0x17; 32];
    let s_full = schedule_address(&V, &CREATOR, &nonce_full);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce_full,
                    Some(Sponsor {
                        deposit: 500,
                        per_claim: 200,
                    }),
                )],
            },
            1_000,
        )
        .unwrap();
    ledger
        .apply_tx(
            BENE,
            &[Actor::new(BENE, TOKEN_PROGRAM)],
            &Instruction::ClaimAsOf {
                schedule: s_full,
                to: BENE,
                to_private: false,
                as_of: 11_000,
            },
            11_000,
        )
        .unwrap();
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_full,
                amount: 200,
            },
            11_100,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 35"), "{err}");

    // Refusal: checked_add overflow -> code 22 (ArithmeticOverflow).
    let mut overflow_state = ledger.schedule_state(s1);
    overflow_state.float = u128::MAX - 299;
    let encoded_overflow = borsh::to_vec(&overflow_state).unwrap();
    let ov_err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let r = deliver_raw(
            s1,
            Some(Actor::new(STRANGER, V)),
            false,
            &encoded_overflow,
            borsh::to_vec(&Internal::AtClock {
                op: Op::TopUpFloat { amount: 300 },
                granularity: 1,
            })
            .unwrap(),
        );
        let pending = r.post_state.unwrap().into_inner();
        deliver_raw(
            s1,
            Some(clock::clock_actor()),
            false,
            &pending,
            borsh::to_vec(&clock::Reply::Timestamp(5_000)).unwrap(),
        )
    }));
    let ov_msg = ov_err
        .unwrap_err()
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    assert!(ov_msg.contains("vesting error 22"), "{ov_msg}");

    // Refusal: unauthorized root call.
    let unauth = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        deliver_raw(
            STRANGER,
            None,
            false,
            &[],
            borsh::to_vec(&Instruction::TopUpFloat {
                schedule: s1,
                amount: 100,
            })
            .unwrap(),
        )
    }));
    assert!(unauth.is_err());

    // Atomicity: if payer has insufficient native LEZ, state reverts completely.
    let before = ledger.clone();
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s1,
                amount: 999_999,
            },
            5_000,
        )
        .unwrap_err();
    assert!(err.contains("native balance short"), "{err}");
    assert_eq!(ledger, before);
}

// =========================================================================
// 2. WithdrawFloat paths, preserved auto-refunds & refusals
// =========================================================================

#[test]
fn withdraw_float_paths_refusals_and_preserved_auto_refunds() {
    let mut ledger = MiniLedger::new();
    ledger.native_balances.insert(CREATOR, 100_000);
    ledger.native_balances.insert(STRANGER, 20_000);
    ledger.token_holdings.insert(CREATOR, (DEF, 100_000));

    // (a) Cancelled with unclaimed vested tokens: Cancel keeps float, WithdrawFloat rescues it,
    //     separate cancel_authority is refused, beneficiary still claims all vested tokens.
    let nonce_a = [0x21; 32];
    let s_a = schedule_address(&V, &CREATOR, &nonce_a);
    let mut params_a = sponsored_token_params(
        nonce_a,
        Some(Sponsor {
            deposit: 1_000,
            per_claim: 300,
        }),
    );
    params_a.cancel_authority = Some(CANCEL_AUTH);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![params_a],
            },
            1_000,
        )
        .unwrap();

    // Active schedule before end: creator cannot withdraw yet (code 30).
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_a },
            5_000,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 30"), "{err}");

    // Cancel by CANCEL_AUTH at t = 6_000: 5_000 vested, 5_000 refunded; float stays 1_000.
    ledger
        .apply_tx(
            CANCEL_AUTH,
            &[],
            &Instruction::Cancel { schedule: s_a },
            6_000,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_a).float, 1_000);
    assert_eq!(ledger.native(s_a), 1_000);

    // Non-creator refusals: CANCEL_AUTH, BENE, STRANGER -> code 28 (NotCreator).
    let cancel_365d = 6_000 + FLOAT_WITHDRAW_DELAY_MS;
    for who in [CANCEL_AUTH, BENE, STRANGER] {
        let err = ledger
            .apply_tx(
                who,
                &[],
                &Instruction::WithdrawFloat { schedule: s_a },
                cancel_365d + 1,
            )
            .unwrap_err();
        assert!(err.contains("vesting error 28"), "{who}: {err}");
    }

    // Owner's P-01 rule: cancelled with unclaimed vested tokens -> creator CANNOT withdraw
    // immediately, after 30 days, or at exact 365 days after cancel.at (code 30).
    for early in [6_100, 6_000 + 30 * 24 * 60 * 60 * 1_000 + 1, cancel_365d] {
        let err = ledger
            .apply_tx(
                CREATOR,
                &[],
                &Instruction::WithdrawFloat { schedule: s_a },
                early,
            )
            .unwrap_err();
        assert!(
            err.contains("vesting error 30"),
            "early={early} expected code 30: {err}"
        );
    }

    // Strictly > 365 days after cancel.at -> creator withdraws all 1_000 float, sets float = 0,
    // leaves 5_000 token escrow intact.
    let creator_nat_before = ledger.native(CREATOR);
    let evs = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_a },
            cancel_365d + 1,
        )
        .unwrap();
    assert_eq!(
        evs,
        vec![(
            s_a,
            Event::FloatWithdrawn {
                recipient: *CREATOR.value(),
                amount: 1_000,
                at: cancel_365d + 1,
            }
        )]
    );
    assert_eq!(ledger.schedule_state(s_a).float, 0);
    assert_eq!(ledger.native(s_a), 0);
    assert_eq!(ledger.native(CREATOR), creator_nat_before + 1_000);
    assert_eq!(ledger.tokens(s_a), 5_000);

    // Double withdraw refused (code 29: NoFloatToWithdraw).
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_a },
            cancel_365d + 2,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 29"), "{err}");

    // Beneficiary still claims all 5_000 vested tokens privately (0 float draw).
    ledger
        .apply_tx(
            BENE,
            &[Actor::new(BENE, TOKEN_PROGRAM)],
            &Instruction::ClaimAsOf {
                schedule: s_a,
                to: BENE,
                to_private: true,
                as_of: cancel_365d + 2,
            },
            cancel_365d + 2,
        )
        .unwrap();
    assert_eq!(ledger.tokens(s_a), 0);
    assert_eq!(ledger.tokens(BENE), 5_000);

    // (b) Preserved auto-refund on Cancel when claimed >= vested_at_cancel (e.g. before start).
    let nonce_b = [0x22; 32];
    let s_b = schedule_address(&V, &CREATOR, &nonce_b);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce_b,
                    Some(Sponsor {
                        deposit: 800,
                        per_claim: 200,
                    }),
                )],
            },
            500,
        )
        .unwrap();
    let creator_nat_before = ledger.native(CREATOR);
    let cancel_evs = ledger
        .apply_tx(CREATOR, &[], &Instruction::Cancel { schedule: s_b }, 500)
        .unwrap();
    assert_eq!(ledger.schedule_state(s_b).float, 0);
    assert_eq!(ledger.native(s_b), 0);
    assert_eq!(ledger.native(CREATOR), creator_nat_before + 800);
    // Auto-refund emits Event::FloatRefunded alongside Event::Cancelled (P-09).
    assert!(
        cancel_evs.contains(&(
            s_b,
            Event::FloatRefunded {
                recipient: *CREATOR.value(),
                amount: 800,
                at: 500,
            }
        )),
        "expected FloatRefunded on zero-vested cancel auto-refund: {cancel_evs:?}"
    );
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_b },
            600,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 29"), "{err}");

    // (c) Preserved auto-refund on final Claim emits FloatDrawn + FloatRefunded (P-09),
    //     and TopUpFloat is refused on a fully claimed schedule (P-03, code 35).
    let nonce_c = [0x23; 32];
    let s_c = schedule_address(&V, &CREATOR, &nonce_c);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce_c,
                    Some(Sponsor {
                        deposit: 700,
                        per_claim: 200,
                    }),
                )],
            },
            1_000,
        )
        .unwrap();
    let creator_nat_before = ledger.native(CREATOR);
    let final_evs = ledger
        .apply_tx(
            BENE,
            &[Actor::new(BENE, TOKEN_PROGRAM)],
            &Instruction::ClaimAsOf {
                schedule: s_c,
                to: BENE,
                to_private: true,
                as_of: 11_000,
            },
            11_000,
        )
        .unwrap();
    // 200 drawn to BENE (FloatDrawn), 500 auto-refunded to CREATOR (FloatRefunded).
    assert_eq!(ledger.schedule_state(s_c).float, 0);
    assert_eq!(ledger.native(CREATOR), creator_nat_before + 500);
    assert!(
        final_evs.contains(&(
            s_c,
            Event::FloatDrawn {
                recipient: *BENE.value(),
                amount: 200,
                float_remaining: 500,
                at: 11_000,
            }
        )),
        "expected FloatDrawn on private claim: {final_evs:?}"
    );
    assert!(
        final_evs.contains(&(
            s_c,
            Event::FloatRefunded {
                recipient: *CREATOR.value(),
                amount: 500,
                at: 11_000,
            }
        )),
        "expected FloatRefunded on final claim auto-refund: {final_evs:?}"
    );
    // Topping up a fully claimed schedule is refused (P-03, code 35).
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_c,
                amount: 333,
            },
            11_100,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 35"), "{err}");

    // (d) More than 365 days past `end` (boundary check + stray native deposit protection).
    let nonce_d = [0x24; 32];
    let s_d = schedule_address(&V, &CREATOR, &nonce_d);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce_d,
                    Some(Sponsor {
                        deposit: 900,
                        per_claim: 300,
                    }),
                )],
            },
            1_000,
        )
        .unwrap();
    // Simulate a stray native deposit of 555 LEZ sent directly to (s_d, native) outside Vest.
    *ledger.native_balances.entry(s_d).or_insert(0) += 555;
    let exact_365d = 11_000 + FLOAT_WITHDRAW_DELAY_MS;
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_d },
            exact_365d,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 30"), "{err}");

    let creator_nat_before = ledger.native(CREATOR);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_d },
            exact_365d + 1,
        )
        .unwrap();
    // Strictly withdraws tracked float (900), never the 555 stray deposit; token escrow intact.
    assert_eq!(ledger.schedule_state(s_d).float, 0);
    assert_eq!(ledger.native(CREATOR), creator_nat_before + 900);
    assert_eq!(ledger.native(s_d), 555);
    assert_eq!(ledger.tokens(s_d), 10_000);
    // Second withdraw refuses (float == 0) despite 555 stray LEZ in (s_d, native).
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_d },
            exact_365d + 2,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 29"), "{err}");

    // (e) Milestone schedule (P-01 + P-09): refused at exact 365 days since last_time; TopUpFloat
    //     does not reset last_time; SignalMilestone resets last_time; cancelled with unclaimed
    //     signalled tranche refuses WithdrawFloat until > 365 days after cancel.at; irrevocable
    //     milestone with unsignalled tranche unlocks WithdrawFloat at > 365 days.
    let nonce_m = [0x25; 32];
    let s_m = schedule_address(&V, &CREATOR, &nonce_m);
    let mut params_m = sponsored_token_params(
        nonce_m,
        Some(Sponsor {
            deposit: 600,
            per_claim: 200,
        }),
    );
    params_m.kind = ScheduleKind::Milestone {
        tranches: vec![4_000, 6_000],
    };
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![params_m],
            },
            1_000,
        )
        .unwrap();
    let exact_ms_365d = 1_000 + FLOAT_WITHDRAW_DELAY_MS;
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_m },
            exact_ms_365d,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 30"), "{err}");
    // TopUpFloat at t = 5_000 must NOT reset last_time (stays 1_000).
    ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_m,
                amount: 200,
            },
            5_000,
        )
        .unwrap();
    assert_eq!(
        ledger.schedule_state(s_m).schedule.unwrap().last_time,
        1_000
    );
    // Signal tranche 0 at t = 2_000 -> advances last_time to 2_000; then cancel at t = 3_000
    // -> float stays (4_000 vested unclaimed) -> WithdrawFloat refused until > 365d after 3_000.
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::SignalMilestone {
                schedule: s_m,
                index: 0,
            },
            2_000,
        )
        .unwrap();
    assert_eq!(
        ledger.schedule_state(s_m).schedule.unwrap().last_time,
        2_000
    );
    ledger
        .apply_tx(CREATOR, &[], &Instruction::Cancel { schedule: s_m }, 3_000)
        .unwrap();
    assert_eq!(ledger.schedule_state(s_m).float, 800);
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_m },
            3_000 + FLOAT_WITHDRAW_DELAY_MS,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 30"), "{err}");
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_m },
            3_000 + FLOAT_WITHDRAW_DELAY_MS + 1,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_m).float, 0);

    // Irrevocable milestone with an unsignalled tranche: creator withdraws after > 365d inactivity.
    let nonce_m_irrev = [0x27; 32];
    let s_m_irrev = schedule_address(&V, &CREATOR, &nonce_m_irrev);
    let mut params_m_irrev = sponsored_token_params(
        nonce_m_irrev,
        Some(Sponsor {
            deposit: 500,
            per_claim: 200,
        }),
    );
    params_m_irrev.cancelable = Some(false);
    params_m_irrev.kind = ScheduleKind::Milestone {
        tranches: vec![4_000, 6_000],
    };
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![params_m_irrev],
            },
            10_000,
        )
        .unwrap();
    let irrev_exact = 10_000 + FLOAT_WITHDRAW_DELAY_MS;
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat {
                schedule: s_m_irrev,
            },
            irrev_exact,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 30"), "{err}");
    // Top-up at exact 365d is allowed; after > 365d inactivity is refused (P-03, code 36).
    let err = ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_m_irrev,
                amount: 200,
            },
            irrev_exact + 1,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 36"), "{err}");
    // Creator withdraws all 500 after > 365d inactivity; token escrow remains untouched.
    let creator_nat_before = ledger.native(CREATOR);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat {
                schedule: s_m_irrev,
            },
            irrev_exact + 1,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_m_irrev).float, 0);
    assert_eq!(ledger.native(CREATOR), creator_nat_before + 500);
    assert_eq!(ledger.tokens(s_m_irrev), 10_000);

    // (f) Native schedule: WithdrawFloat always refused (code 29) and never touches vesting escrow.
    let nonce_nat = [0x26; 32];
    let s_nat = schedule_address(&V, &CREATOR, &nonce_nat);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![native_params(nonce_nat)],
            },
            1_000,
        )
        .unwrap();
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_nat },
            exact_365d + 1,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 29"), "{err}");
    assert_eq!(ledger.native(s_nat), 10_000);

    // (g) Targeting config account C refused; unauthorized root call refused.
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat {
                schedule: config_address(&V),
            },
            exact_365d + 1,
        )
        .unwrap_err();
    assert!(err.contains("config account is not a schedule"), "{err}");
    let unauth = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        deliver_raw(
            CREATOR,
            None,
            false,
            &[],
            borsh::to_vec(&Instruction::WithdrawFloat { schedule: s_a }).unwrap(),
        )
    }));
    assert!(unauth.is_err());
}

// =========================================================================
// 3. Conservation: escrow never used for float, float never used for escrow
// =========================================================================

#[test]
fn conservation_escrow_and_float_are_strictly_isolated_across_full_lifecycle() {
    let mut ledger = MiniLedger::new();
    let init_creator_nat = 50_000u128;
    let init_stranger_nat = 20_000u128;
    let init_creator_tok = 30_000u128;
    let total = 10_000u128;
    let init_deposit = 1_000u128;
    let per_claim = 350u128;

    ledger.native_balances.insert(CREATOR, init_creator_nat);
    ledger.native_balances.insert(STRANGER, init_stranger_nat);
    ledger.native_balances.insert(BENE, 0);
    ledger
        .token_holdings
        .insert(CREATOR, (DEF, init_creator_tok));

    let nonce = [0x31; 32];
    let s = schedule_address(&V, &CREATOR, &nonce);

    let check_invariants = |l: &MiniLedger, total_top_ups: u128| {
        let st = l.schedule_state(s);
        let sched = st.schedule.as_ref().unwrap();
        // Token conservation: creator_tok + bene_tok + schedule_tok == init_creator_tok
        assert_eq!(
            l.tokens(CREATOR) + l.tokens(BENE) + l.tokens(s),
            init_creator_tok,
            "token conservation broken"
        );
        // Token escrow matches schedule accounting:
        let refund = sched
            .cancelled
            .as_ref()
            .map_or(0, |c| sched.total - c.vested_at_cancel);
        assert_eq!(
            l.tokens(s) + sched.claimed + refund,
            total,
            "schedule token escrow accounting broken"
        );
        // Native float conservation:
        assert_eq!(l.native(s), st.float, "native float balance != state.float");
        assert_eq!(
            l.native(CREATOR) + l.native(STRANGER) + l.native(BENE) + l.native(s),
            init_creator_nat + init_stranger_nat,
            "total native LEZ conservation broken"
        );
        let net_float_in = init_deposit + total_top_ups;
        let creator_refunded = l.native(CREATOR) - (init_creator_nat - init_deposit);
        let bene_drawn = l.native(BENE);
        assert_eq!(
            st.float + bene_drawn + creator_refunded,
            net_float_in,
            "float accounting broken"
        );
    };

    // 1. Create
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce,
                    Some(Sponsor {
                        deposit: init_deposit,
                        per_claim,
                    }),
                )],
            },
            1_000,
        )
        .unwrap();
    check_invariants(&ledger, 0);

    // 2. Private claim 1 at t = 3_000 (2_000 tokens, 350 float draw)
    ledger
        .apply_tx(
            BENE,
            &[Actor::new(BENE, TOKEN_PROGRAM)],
            &Instruction::ClaimAsOf {
                schedule: s,
                to: BENE,
                to_private: true,
                as_of: 3_000,
            },
            3_000,
        )
        .unwrap();
    check_invariants(&ledger, 0);

    // 3. TopUpFloat by STRANGER (+500)
    ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s,
                amount: 500,
            },
            3_500,
        )
        .unwrap();
    check_invariants(&ledger, 500);

    // 4. Private claim 2 at t = 5_000 (2_000 tokens, 350 float draw)
    ledger
        .apply_tx(
            BENE,
            &[Actor::new(BENE, TOKEN_PROGRAM)],
            &Instruction::ClaimAsOf {
                schedule: s,
                to: BENE,
                to_private: true,
                as_of: 5_000,
            },
            5_000,
        )
        .unwrap();
    check_invariants(&ledger, 500);

    // 5. Cancel at t = 7_000 (6_000 vested, 4_000 refunded; 2_000 still claimable; float = 800 stays)
    ledger
        .apply_tx(CREATOR, &[], &Instruction::Cancel { schedule: s }, 7_000)
        .unwrap();
    check_invariants(&ledger, 500);

    // 6. WithdrawFloat by CREATOR after > 365 days past cancel.at (7_000 + FLOAT_WITHDRAW_DELAY_MS + 1):
    //    800 LEZ returned to creator; 2_000 tokens still in escrow.
    let cancel_365d = 7_000 + FLOAT_WITHDRAW_DELAY_MS;
    assert!(ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s },
            cancel_365d,
        )
        .unwrap_err()
        .contains("vesting error 30"));
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s },
            cancel_365d + 1,
        )
        .unwrap();
    check_invariants(&ledger, 500);
    assert_eq!(ledger.schedule_state(s).float, 0);
    assert_eq!(ledger.tokens(s), 2_000);

    // 7. Final private claim after withdraw (2_000 tokens paid, 0 float draw)
    ledger
        .apply_tx(
            BENE,
            &[Actor::new(BENE, TOKEN_PROGRAM)],
            &Instruction::ClaimAsOf {
                schedule: s,
                to: BENE,
                to_private: true,
                as_of: cancel_365d + 2,
            },
            cancel_365d + 2,
        )
        .unwrap();
    check_invariants(&ledger, 500);
    assert_eq!(ledger.tokens(s), 0);
    assert_eq!(ledger.tokens(BENE), 6_000);
    assert_eq!(ledger.native(BENE), 700);
}

// =========================================================================
// 4. Sink guards (V-05) on Create, Claim, ClaimAsOf, TransferBeneficiary
// =========================================================================

#[test]
fn sink_guards_refuse_schedule_config_and_zero_at_every_entry_point() {
    let mut ledger = MiniLedger::new();
    ledger.native_balances.insert(CREATOR, 100_000);
    let cfg = config_address(&V);
    let zero = AccountId::default();

    // 1. Create refuses beneficiary == S (own schedule), C (config), or 0 (code 31).
    let nonce_bad = [0x41; 32];
    let s_bad = schedule_address(&V, &CREATOR, &nonce_bad);
    for (label, bad_bene) in [("schedule S", s_bad), ("config C", cfg), ("zero", zero)] {
        let mut params = native_params(nonce_bad);
        params.beneficiary = bad_bene;
        let err = ledger
            .apply_tx(
                CREATOR,
                &[],
                &Instruction::Create {
                    schedules: vec![params.clone()],
                },
                1_000,
            )
            .unwrap_err();
        assert!(
            err.contains("vesting error 31"),
            "Instruction::Create with beneficiary={label}: {err}"
        );
        // Also refused if delivered directly as Internal::Create.
        let direct = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            deliver_raw(
                s_bad,
                Some(Actor::new(CREATOR, V)),
                true,
                &[],
                borsh::to_vec(&Internal::Create(params)).unwrap(),
            )
        }));
        let msg = direct
            .unwrap_err()
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(
            msg.contains("vesting error 31"),
            "Internal::Create with beneficiary={label}: {msg}"
        );
    }

    // Create a valid transferable schedule for Claim / ClaimAsOf / TransferBeneficiary checks.
    let nonce_ok = [0x42; 32];
    let s = schedule_address(&V, &CREATOR, &nonce_ok);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![native_params(nonce_ok)],
            },
            1_000,
        )
        .unwrap();
    let raw_state = ledger.vesting_states[&Actor::new(s, V)].clone();

    // 2. Claim (clock) & ClaimAsOf refuse to == S, C, or 0 (code 32) at both layers.
    for (label, bad_to) in [("schedule S", s), ("config C", cfg), ("zero", zero)] {
        let err = ledger
            .apply_tx(
                BENE,
                &[],
                &Instruction::Claim {
                    schedule: s,
                    to: bad_to,
                    to_private: false,
                    granularity: 1,
                },
                6_000,
            )
            .unwrap_err();
        assert!(
            err.contains("vesting error 32"),
            "Instruction::Claim to={label}: {err}"
        );

        let err = ledger
            .apply_tx(
                BENE,
                &[],
                &Instruction::ClaimAsOf {
                    schedule: s,
                    to: bad_to,
                    to_private: false,
                    as_of: 6_000,
                },
                6_000,
            )
            .unwrap_err();
        assert!(
            err.contains("vesting error 32"),
            "Instruction::ClaimAsOf to={label}: {err}"
        );

        // Direct Internal::ClaimAsOf bypass attempt is also refused in run_op.
        let direct = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            deliver_raw(
                s,
                Some(Actor::new(BENE, V)),
                false,
                &raw_state,
                borsh::to_vec(&Internal::ClaimAsOf {
                    to: bad_to,
                    to_private: false,
                    as_of: 6_000,
                })
                .unwrap(),
            )
        }));
        let msg = direct
            .unwrap_err()
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(
            msg.contains("vesting error 32"),
            "Internal::ClaimAsOf to={label}: {msg}"
        );
    }

    // 3. TransferBeneficiary refuses new_beneficiary == S, C, or 0 (code 31) at both layers.
    for (label, bad_bene) in [("schedule S", s), ("config C", cfg), ("zero", zero)] {
        let err = ledger
            .apply_tx(
                BENE,
                &[],
                &Instruction::TransferBeneficiary {
                    schedule: s,
                    new_beneficiary: bad_bene,
                },
                6_000,
            )
            .unwrap_err();
        assert!(
            err.contains("vesting error 31"),
            "Instruction::TransferBeneficiary new={label}: {err}"
        );

        // Direct Internal::AtClock -> on_clock bypass attempt is also refused in run_op.
        let direct = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let r = deliver_raw(
                s,
                Some(Actor::new(BENE, V)),
                false,
                &raw_state,
                borsh::to_vec(&Internal::AtClock {
                    op: Op::TransferBeneficiary {
                        new_beneficiary: bad_bene,
                    },
                    granularity: 1,
                })
                .unwrap(),
            );
            let pending = r.post_state.unwrap().into_inner();
            deliver_raw(
                s,
                Some(clock::clock_actor()),
                false,
                &pending,
                borsh::to_vec(&clock::Reply::Timestamp(6_000)).unwrap(),
            )
        }));
        let msg = direct
            .unwrap_err()
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(
            msg.contains("vesting error 31"),
            "Internal::AtClock TransferBeneficiary new={label}: {msg}"
        );
    }

    // Legitimate claim and transfer still work cleanly.
    ledger
        .apply_tx(
            BENE,
            &[],
            &Instruction::ClaimAsOf {
                schedule: s,
                to: BENE,
                to_private: false,
                as_of: 6_000,
            },
            6_000,
        )
        .unwrap();
    assert_eq!(ledger.native(BENE), 5_000);
    ledger
        .apply_tx(
            BENE,
            &[],
            &Instruction::TransferBeneficiary {
                schedule: s,
                new_beneficiary: BENE2,
            },
            6_100,
        )
        .unwrap();
    assert_eq!(
        ledger.schedule_state(s).schedule.unwrap().beneficiary,
        *BENE2.value()
    );
}

// =========================================================================
// 5. P-02, P-07, and additional edge-case coverage
// =========================================================================

#[test]
fn p02_private_claim_draw_is_invariant_across_top_ups_when_float_at_or_above_per_claim() {
    let mut ledger = MiniLedger::new();
    ledger.native_balances.insert(CREATOR, 50_000);
    ledger.native_balances.insert(STRANGER, 50_000);
    ledger.token_holdings.insert(CREATOR, (DEF, 50_000));

    let nonce = [0x51; 32];
    let s = schedule_address(&V, &CREATOR, &nonce);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce,
                    Some(Sponsor {
                        deposit: 300,
                        per_claim: 300,
                    }),
                )],
            },
            1_000,
        )
        .unwrap();

    // Clone state before top-up (float == per_claim == 300).
    let state_before = ledger.vesting_states[&Actor::new(s, V)].clone();

    // Top up by 10_000 -> float = 10_300 (far larger than predicted).
    ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s,
                amount: 10_000,
            },
            4_000,
        )
        .unwrap();
    let state_after = ledger.vesting_states[&Actor::new(s, V)].clone();

    let claim_msg = borsh::to_vec(&Internal::ClaimAsOf {
        to: BENE,
        to_private: true,
        as_of: 5_000,
    })
    .unwrap();
    let r_before = deliver_raw(
        s,
        Some(Actor::new(BENE, V)),
        false,
        &state_before,
        claim_msg.clone(),
    );
    let r_after = deliver_raw(s, Some(Actor::new(BENE, V)), false, &state_after, claim_msg);

    // Every emitted sync message (AssertTokenProgram, InitializeHolding, native draw of 300,
    // token transfer of 4_000) is byte-for-byte identical despite the larger float.
    assert_eq!(r_before.sync_messages, r_after.sync_messages);
}

#[test]
fn withdraw_float_works_after_transfer_beneficiary_and_make_irrevocable_and_refuses_when_pending() {
    let mut ledger = MiniLedger::new();
    ledger.native_balances.insert(CREATOR, 50_000);
    ledger.token_holdings.insert(CREATOR, (DEF, 50_000));

    let nonce = [0x52; 32];
    let s = schedule_address(&V, &CREATOR, &nonce);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(
                    nonce,
                    Some(Sponsor {
                        deposit: 500,
                        per_claim: 200,
                    }),
                )],
            },
            1_000,
        )
        .unwrap();

    // Transfer beneficiary to BENE2 and make schedule irrevocable.
    ledger
        .apply_tx(
            BENE,
            &[],
            &Instruction::TransferBeneficiary {
                schedule: s,
                new_beneficiary: BENE2,
            },
            2_000,
        )
        .unwrap();
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::MakeIrrevocable { schedule: s },
            3_000,
        )
        .unwrap();

    // Pending clock read blocks both TopUpFloat and WithdrawFloat.
    let mut pending_state = ledger.schedule_state(s);
    pending_state.pending = Some(vesting_program::Pending::Op {
        caller: CREATOR,
        op: Op::MakeIrrevocable,
    });
    let raw_pending = borsh::to_vec(&pending_state).unwrap();
    for op in [Op::TopUpFloat { amount: 200 }, Op::WithdrawFloat] {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            deliver_raw(
                s,
                Some(Actor::new(CREATOR, V)),
                false,
                &raw_pending,
                borsh::to_vec(&Internal::AtClock { op, granularity: 1 }).unwrap(),
            )
        }));
        assert!(res.is_err(), "pending clock read must refuse new op");
    }

    // After 365d delay past end: BENE2 is refused (code 28), CREATOR withdraws all 500.
    let after_delay = 11_000 + FLOAT_WITHDRAW_DELAY_MS + 1;
    let err = ledger
        .apply_tx(
            BENE2,
            &[],
            &Instruction::WithdrawFloat { schedule: s },
            after_delay,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 28"), "{err}");
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s },
            after_delay,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s).float, 0);
}

#[test]
fn owner_p01_rule_boundary_tests_for_every_bullet_on_sponsored_token_schedules() {
    let mut ledger = MiniLedger::new();
    ledger.native_balances.insert(CREATOR, 200_000);
    ledger.native_balances.insert(STRANGER, 200_000);
    ledger.token_holdings.insert(CREATOR, (DEF, 200_000));
    let sponsor = Some(Sponsor {
        deposit: 1_000,
        per_claim: 300,
    });
    let thirty_days = 30 * 24 * 60 * 60 * 1_000u64;

    // -------------------------------------------------------------------------
    // Bullet 1: fully claimed (claimed == total) -> allowed; just before (claimed < total) -> refused
    // -------------------------------------------------------------------------
    let nonce_b1 = [0x61; 32];
    let s_b1 = schedule_address(&V, &CREATOR, &nonce_b1);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(nonce_b1, sponsor)],
            },
            1_000,
        )
        .unwrap();
    // Partial claim (9_999 / 10_000 claimed at t = 10_999): 1 token left unclaimed -> WithdrawFloat refused (code 30), TopUpFloat allowed.
    ledger
        .apply_tx(
            BENE,
            &[Actor::new(BENE, TOKEN_PROGRAM)],
            &Instruction::ClaimAsOf {
                schedule: s_b1,
                to: BENE,
                to_private: false,
                as_of: 10_999,
            },
            10_999,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_b1).schedule.unwrap().claimed, 9_999);
    assert!(ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_b1 },
            11_000 + FLOAT_WITHDRAW_DELAY_MS,
        )
        .unwrap_err()
        .contains("vesting error 30"));
    ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_b1,
                amount: 300,
            },
            11_000 + FLOAT_WITHDRAW_DELAY_MS,
        )
        .unwrap();
    // Final claim (claimed == total): auto-refunds float; and direct state with claimed == total & float > 0 allows WithdrawFloat immediately.
    let mut fully_claimed_with_float = ledger.schedule_state(s_b1);
    fully_claimed_with_float.schedule.as_mut().unwrap().claimed = 10_000;
    let raw_fc = borsh::to_vec(&fully_claimed_with_float).unwrap();
    let r_pending = deliver_raw(
        s_b1,
        Some(Actor::new(CREATOR, V)),
        false,
        &raw_fc,
        borsh::to_vec(&Internal::AtClock {
            op: Op::WithdrawFloat,
            granularity: 1,
        })
        .unwrap(),
    );
    let r_done = deliver_raw(
        s_b1,
        Some(clock::clock_actor()),
        false,
        &r_pending.post_state.unwrap().into_inner(),
        borsh::to_vec(&clock::Reply::Timestamp(11_000)).unwrap(),
    );
    assert_eq!(
        ScheduleState::try_from_slice(&r_done.post_state.unwrap().into_inner())
            .unwrap()
            .float,
        0
    );
    // Live final claim auto-refunds and locks TopUpFloat (code 35).
    ledger
        .apply_tx(
            BENE,
            &[Actor::new(BENE, TOKEN_PROGRAM)],
            &Instruction::ClaimAsOf {
                schedule: s_b1,
                to: BENE,
                to_private: false,
                as_of: 11_000,
            },
            11_000,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_b1).float, 0);
    assert!(ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_b1,
                amount: 300,
            },
            11_001,
        )
        .unwrap_err()
        .contains("vesting error 35"));

    // -------------------------------------------------------------------------
    // Bullet 2: cancelled AND claimed == vested_at_cancel -> allowed;
    //           cancelled with vested tokens still unclaimed -> refused (beneficiary keeps sponsorship!)
    // -------------------------------------------------------------------------
    let nonce_b2 = [0x62; 32];
    let s_b2 = schedule_address(&V, &CREATOR, &nonce_b2);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(nonce_b2, sponsor)],
            },
            1_000,
        )
        .unwrap();
    // Cancel at t = 6_000 -> 5_000 vested, 0 claimed -> float stays 1_000.
    ledger
        .apply_tx(CREATOR, &[], &Instruction::Cancel { schedule: s_b2 }, 6_000)
        .unwrap();
    assert_eq!(ledger.schedule_state(s_b2).float, 1_000);
    // Creator CANNOT withdraw immediately or after 30 days (code 30); TopUpFloat refused (code 34).
    assert!(ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_b2 },
            6_000,
        )
        .unwrap_err()
        .contains("vesting error 30"));
    assert!(ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_b2 },
            6_000 + thirty_days + 1,
        )
        .unwrap_err()
        .contains("vesting error 30"));
    assert!(ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_b2,
                amount: 300,
            },
            6_001,
        )
        .unwrap_err()
        .contains("vesting error 34"));
    // Beneficiary claims the 5_000 vested tokens privately at t = 6_500: STILL gets the 300 LEZ
    // fee draw (`FloatDrawn`), and the remaining 700 LEZ auto-refunds (`FloatRefunded`)!
    let bene_nat_before = ledger.native(BENE);
    let creator_nat_before = ledger.native(CREATOR);
    let evs = ledger
        .apply_tx(
            BENE,
            &[Actor::new(BENE, TOKEN_PROGRAM)],
            &Instruction::ClaimAsOf {
                schedule: s_b2,
                to: BENE,
                to_private: true,
                as_of: 6_500,
            },
            6_500,
        )
        .unwrap();
    assert_eq!(ledger.native(BENE), bene_nat_before + 300);
    assert_eq!(ledger.native(CREATOR), creator_nat_before + 700);
    assert!(evs
        .iter()
        .any(|(_, e)| matches!(e, Event::FloatDrawn { amount: 300, .. })));
    assert!(evs
        .iter()
        .any(|(_, e)| matches!(e, Event::FloatRefunded { amount: 700, .. })));
    // Direct check: cancelled state where claimed == vested_at_cancel and float > 0 allows WithdrawFloat immediately.
    let mut canc_claimed_with_float = ledger.schedule_state(s_b2);
    canc_claimed_with_float.float = 400;
    let raw_cc = borsh::to_vec(&canc_claimed_with_float).unwrap();
    let r_pending = deliver_raw(
        s_b2,
        Some(Actor::new(CREATOR, V)),
        false,
        &raw_cc,
        borsh::to_vec(&Internal::AtClock {
            op: Op::WithdrawFloat,
            granularity: 1,
        })
        .unwrap(),
    );
    let r_done = deliver_raw(
        s_b2,
        Some(clock::clock_actor()),
        false,
        &r_pending.post_state.unwrap().into_inner(),
        borsh::to_vec(&clock::Reply::Timestamp(6_500)).unwrap(),
    );
    assert_eq!(
        ScheduleState::try_from_slice(&r_done.post_state.unwrap().into_inner())
            .unwrap()
            .float,
        0
    );

    // -------------------------------------------------------------------------
    // Bullet 3: > 365 days past `end` for BOTH Linear AND CliffLinear (just before / just after)
    // -------------------------------------------------------------------------
    for (idx, kind) in [
        (
            0x63u8,
            ScheduleKind::Linear {
                start: 1_000,
                end: 11_000,
            },
        ),
        (
            0x64u8,
            ScheduleKind::CliffLinear {
                start: 1_000,
                cliff: 5_000,
                end: 11_000,
            },
        ),
    ] {
        let nonce = [idx; 32];
        let s = schedule_address(&V, &CREATOR, &nonce);
        let mut params = sponsored_token_params(nonce, sponsor);
        params.kind = kind;
        ledger
            .apply_tx(
                CREATOR,
                &[],
                &Instruction::Create {
                    schedules: vec![params],
                },
                1_000,
            )
            .unwrap();
        let exact_end_365d = 11_000 + FLOAT_WITHDRAW_DELAY_MS;
        // 30d + 1ms: WithdrawFloat refused (code 30), TopUpFloat allowed.
        assert!(ledger
            .apply_tx(
                CREATOR,
                &[],
                &Instruction::WithdrawFloat { schedule: s },
                11_000 + thirty_days + 1,
            )
            .unwrap_err()
            .contains("vesting error 30"));
        // Exact 365d (just before): WithdrawFloat refused (code 30), TopUpFloat allowed.
        assert!(ledger
            .apply_tx(
                CREATOR,
                &[],
                &Instruction::WithdrawFloat { schedule: s },
                exact_end_365d,
            )
            .unwrap_err()
            .contains("vesting error 30"));
        ledger
            .apply_tx(
                STRANGER,
                &[],
                &Instruction::TopUpFloat {
                    schedule: s,
                    amount: 300,
                },
                exact_end_365d,
            )
            .unwrap();
        assert_eq!(ledger.schedule_state(s).float, 1_300);
        // 365d + 1ms (just after): TopUpFloat refused (code 36), WithdrawFloat succeeds.
        assert!(ledger
            .apply_tx(
                STRANGER,
                &[],
                &Instruction::TopUpFloat {
                    schedule: s,
                    amount: 300,
                },
                exact_end_365d + 1,
            )
            .unwrap_err()
            .contains("vesting error 36"));
        let creator_nat_before = ledger.native(CREATOR);
        ledger
            .apply_tx(
                CREATOR,
                &[],
                &Instruction::WithdrawFloat { schedule: s },
                exact_end_365d + 1,
            )
            .unwrap();
        assert_eq!(ledger.schedule_state(s).float, 0);
        assert_eq!(ledger.native(CREATOR), creator_nat_before + 1_300);
        assert_eq!(ledger.tokens(s), 10_000);
    }

    // -------------------------------------------------------------------------
    // Bullet 4: cancelled with unclaimed vested tokens and never claimed ->
    //           refused at cancel.at + 365d, allowed at cancel.at + 365d + 1
    //           (even if beneficiary transferred the cancelled schedule later!)
    // -------------------------------------------------------------------------
    let nonce_b4 = [0x65; 32];
    let s_b4 = schedule_address(&V, &CREATOR, &nonce_b4);
    let mut params_b4 = sponsored_token_params(nonce_b4, sponsor);
    // Long schedule end = 10_000_000 so cancel.at + 365d is clearly before end + 365d.
    params_b4.kind = ScheduleKind::Linear {
        start: 1_000,
        end: 10_000_000,
    };
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![params_b4],
            },
            1_000,
        )
        .unwrap();
    ledger
        .apply_tx(CREATOR, &[], &Instruction::Cancel { schedule: s_b4 }, 5_000)
        .unwrap();
    // Beneficiary transfers the cancelled schedule at t = 8_000 (advances last_time to 8_000, cancel.at stays 5_000).
    ledger
        .apply_tx(
            BENE,
            &[],
            &Instruction::TransferBeneficiary {
                schedule: s_b4,
                new_beneficiary: BENE2,
            },
            8_000,
        )
        .unwrap();
    let exact_cancel_365d = 5_000 + FLOAT_WITHDRAW_DELAY_MS;
    assert!(ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_b4 },
            exact_cancel_365d,
        )
        .unwrap_err()
        .contains("vesting error 30"));
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_b4 },
            exact_cancel_365d + 1,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_b4).float, 0);

    // -------------------------------------------------------------------------
    // Bullet 5: Milestone schedule (no end):
    //   - uncancelled: refused at last_time + 365d (TopUpFloat ok), allowed at last_time + 365d + 1 (TopUpFloat code 36)
    //   - cancelled with unclaimed vested: refused at cancel.at + 365d, allowed at cancel.at + 365d + 1
    // -------------------------------------------------------------------------
    let nonce_b5 = [0x66; 32];
    let s_b5 = schedule_address(&V, &CREATOR, &nonce_b5);
    let mut params_b5 = sponsored_token_params(nonce_b5, sponsor);
    params_b5.kind = ScheduleKind::Milestone {
        tranches: vec![4_000, 6_000],
    };
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![params_b5],
            },
            2_000,
        )
        .unwrap();
    let exact_ms_365d = 2_000 + FLOAT_WITHDRAW_DELAY_MS;
    // Just before: WithdrawFloat refused (code 30), TopUpFloat allowed (and does not advance last_time).
    assert!(ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_b5 },
            exact_ms_365d,
        )
        .unwrap_err()
        .contains("vesting error 30"));
    ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_b5,
                amount: 300,
            },
            exact_ms_365d,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_b5).float, 1_300);
    // Just after: TopUpFloat refused (code 36), WithdrawFloat succeeds.
    assert!(ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_b5,
                amount: 300,
            },
            exact_ms_365d + 1,
        )
        .unwrap_err()
        .contains("vesting error 36"));
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_b5 },
            exact_ms_365d + 1,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_b5).float, 0);
}

#[test]
fn p07_on_chain_max_batch_stays_140_matching_deployed_image() {
    assert_eq!(vesting_core::MAX_BATCH, 140);
    let make_batch = |n: usize| -> Instruction {
        Instruction::Create {
            schedules: (0..n)
                .map(|i| {
                    let mut nonce = [0u8; 32];
                    nonce[..8].copy_from_slice(&(i as u64).to_le_bytes());
                    native_params(nonce)
                })
                .collect(),
        }
    };
    // 140 schedules pass Instruction::Create's on-chain length check (121..=140 not shrunk).
    let r140 = deliver_raw(
        CREATOR,
        None,
        true,
        &[],
        borsh::to_vec(&make_batch(140)).unwrap(),
    );
    assert_eq!(r140.sync_messages.len(), 280);

    // 141 schedules panic with vesting error 7.
    let r141 = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        deliver_raw(
            CREATOR,
            None,
            true,
            &[],
            borsh::to_vec(&make_batch(141)).unwrap(),
        )
    }));
    let msg = r141
        .unwrap_err()
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    assert!(msg.contains("vesting error 7"), "{msg}");
}

/// Rehearsal finding 2 (JOB-PROGRAM-4 item 2): the final claim's own transaction already returns
/// the whole remaining float to the creator (automatic refund with `Event::FloatRefunded`), so a
/// separate `WithdrawFloat` afterwards always gets `vesting error 29` (`NoFloatToWithdraw`) — both
/// after a full claim and after a cancel once the vested part is claimed (public or private).
#[test]
fn final_claim_auto_refunds_whole_float_and_later_withdraw_gets_code_29() {
    let mut ledger = MiniLedger::new();
    ledger.native_balances.insert(CREATOR, 200_000);
    ledger.native_balances.insert(STRANGER, 200_000);
    ledger.token_holdings.insert(CREATOR, (DEF, 200_000));
    let sponsor = Some(Sponsor {
        deposit: 1_000,
        per_claim: 300,
    });

    // Case 1: Full public claim of an ended sponsored schedule returns the whole float (including
    // a stranger's top-up) to the creator in the claim's own transaction, and a subsequent
    // WithdrawFloat gets code 29.
    let nonce_full = [0x81; 32];
    let s_full = schedule_address(&V, &CREATOR, &nonce_full);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(nonce_full, sponsor)],
            },
            1_000,
        )
        .unwrap();
    ledger
        .apply_tx(
            STRANGER,
            &[],
            &Instruction::TopUpFloat {
                schedule: s_full,
                amount: 400,
            },
            5_000,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_full).float, 1_400);
    assert_eq!(ledger.native(s_full), 1_400);

    let creator_nat_before = ledger.native(CREATOR);
    let events = ledger
        .apply_tx(
            BENE,
            &[],
            &Instruction::ClaimAsOf {
                schedule: s_full,
                to: BENE,
                to_private: false,
                as_of: 11_000,
            },
            11_000,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_full).float, 0);
    assert_eq!(ledger.native(s_full), 0);
    assert_eq!(ledger.tokens(s_full), 0);
    assert_eq!(ledger.native(CREATOR), creator_nat_before + 1_400);
    let refunded_count = events
        .iter()
        .filter(|(sched, ev)| {
            *sched == s_full
                && matches!(
                    ev,
                    Event::FloatRefunded {
                        recipient,
                        amount: 1_400,
                        ..
                    } if *recipient == *CREATOR.value()
                )
        })
        .count();
    assert_eq!(refunded_count, 1, "expected FloatRefunded on final claim");

    // Any later WithdrawFloat gets code 29 (no float left).
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_full },
            11_001,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 29"), "{err}");

    // Case 2: Cancelled sponsored schedule with vested tokens unclaimed — cancel keeps the float,
    // then the final claim of the vested part returns the whole float to the creator in the
    // claim's own transaction, and WithdrawFloat afterwards gets code 29.
    let nonce_cancel = [0x82; 32];
    let s_cancel = schedule_address(&V, &CREATOR, &nonce_cancel);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(nonce_cancel, sponsor)],
            },
            1_000,
        )
        .unwrap();
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Cancel { schedule: s_cancel },
            6_000,
        )
        .unwrap();
    // Float stays intact while vested tokens remain unclaimed; WithdrawFloat refused (code 30).
    assert_eq!(ledger.schedule_state(s_cancel).float, 1_000);
    assert!(ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_cancel },
            6_001,
        )
        .unwrap_err()
        .contains("vesting error 30"));

    // Final claim of the vested part triggers automatic float refund to creator.
    let creator_nat_before = ledger.native(CREATOR);
    let events = ledger
        .apply_tx(
            BENE,
            &[],
            &Instruction::ClaimAsOf {
                schedule: s_cancel,
                to: BENE,
                to_private: false,
                as_of: 6_000,
            },
            6_002,
        )
        .unwrap();
    assert_eq!(ledger.schedule_state(s_cancel).float, 0);
    assert_eq!(ledger.native(s_cancel), 0);
    assert_eq!(ledger.tokens(s_cancel), 0);
    assert_eq!(ledger.native(CREATOR), creator_nat_before + 1_000);
    assert!(events.iter().any(|(sched, ev)| {
        *sched == s_cancel
            && matches!(
                ev,
                Event::FloatRefunded {
                    recipient,
                    amount: 1_000,
                    ..
                } if *recipient == *CREATOR.value()
            )
    }));

    // WithdrawFloat afterwards gets code 29.
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_cancel },
            6_003,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 29"), "{err}");

    // Case 3: Private final claim draws `per_claim` to the private alias and automatically
    // refunds the remaining `float - per_claim` to the creator in the same transaction;
    // WithdrawFloat afterwards gets code 29.
    let nonce_priv = [0x83; 32];
    let s_priv = schedule_address(&V, &CREATOR, &nonce_priv);
    let alias = AccountId::new([0x77; 32]);
    ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::Create {
                schedules: vec![sponsored_token_params(nonce_priv, sponsor)],
            },
            1_000,
        )
        .unwrap();
    let creator_nat_before = ledger.native(CREATOR);
    let events = ledger
        .apply_tx(
            BENE,
            &[Actor::new(alias, TOKEN_PROGRAM)],
            &Instruction::ClaimAsOf {
                schedule: s_priv,
                to: alias,
                to_private: true,
                as_of: 11_000,
            },
            11_000,
        )
        .unwrap();
    assert_eq!(ledger.native(alias), 300);
    assert_eq!(ledger.native(CREATOR), creator_nat_before + 700);
    assert_eq!(ledger.schedule_state(s_priv).float, 0);
    assert_eq!(ledger.native(s_priv), 0);
    assert!(events.iter().any(|(sched, ev)| {
        *sched == s_priv
            && matches!(
                ev,
                Event::FloatDrawn {
                    recipient,
                    amount: 300,
                    float_remaining: 700,
                    ..
                } if *recipient == *alias.value()
            )
    }));
    assert!(events.iter().any(|(sched, ev)| {
        *sched == s_priv
            && matches!(
                ev,
                Event::FloatRefunded {
                    recipient,
                    amount: 700,
                    ..
                } if *recipient == *CREATOR.value()
            )
    }));
    let err = ledger
        .apply_tx(
            CREATOR,
            &[],
            &Instruction::WithdrawFloat { schedule: s_priv },
            11_001,
        )
        .unwrap_err();
    assert!(err.contains("vesting error 29"), "{err}");
}
