//! End-to-end program-level composition tests driving BOTH `launchpad_caller::handle` and the
//! real `vesting_program::handle` through a grant-enforcing LEZ v0.4.1 synchronous dispatcher.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use borsh::BorshDeserialize;
use launchpad_caller::{
    build_pda_vault_create_attempt, handle as launchpad_handle, BrokerFee, BuyerAllocation,
    LaunchpadMessage,
};
use lee_core::{
    account::{AccountId, Actor, ActorState},
    native_token,
    program::{PdaSeed, ReceiveInput, SyncMessage},
};
use vesting_core::{Event, ScheduleKind};
use vesting_program::{
    clock, config_address, handle as vesting_handle, schedule_address, selector, Asset,
    ConfigState, Instruction, NewSchedule, ScheduleState, VestingEvent, CONFIG_STATE_TAG,
    CONFIG_VERSION,
};

const L: AccountId = AccountId::new([0x4C; 32]);
const V: AccountId = AccountId::new([0xAA; 32]);
const TOKEN_PROG: AccountId = AccountId::new([0xBB; 32]);
const TOKEN_DEF: AccountId = AccountId::new([0xDD; 32]);
const ALLOCATOR: AccountId = AccountId::new([0x01; 32]);
const FEE_TREASURY: AccountId = AccountId::new([0x09; 32]);
const BUYER_1: AccountId = AccountId::new([0x11; 32]);
const BUYER_2: AccountId = AccountId::new([0x12; 32]);
const BUYER_3: AccountId = AccountId::new([0x13; 32]);

type Delivery = (Actor, Option<Actor>, BTreeSet<Actor>, Vec<u8>);

/// Transactional in-process LEZ v0.4.1 dispatcher enforcing:
/// - explicit grant forwarding (`msg.grants ⊆ sender_input.grants`);
/// - PDA seed authorization (`msg.pda_seeds` authorizes ONLY `msg.to` when
///   `msg.to.account_id == for_public_pda(sender.program_account_id, seed)`);
/// - real `launchpad_caller::handle`, `vesting_program::handle`, native/token transfer
///   authorization checks, clock replies, and atomic rollback on any failure.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ComposedLedger {
    vesting_states: BTreeMap<Actor, Vec<u8>>,
    native_balances: BTreeMap<AccountId, u128>,
    token_holdings: BTreeMap<AccountId, (AccountId, u128)>,
    events: Vec<(AccountId, Event)>,
}

impl ComposedLedger {
    fn new() -> Self {
        let mut ledger = Self {
            vesting_states: BTreeMap::new(),
            native_balances: BTreeMap::new(),
            token_holdings: BTreeMap::new(),
            events: Vec::new(),
        };
        let cfg = ConfigState {
            tag: CONFIG_STATE_TAG,
            version: CONFIG_VERSION,
            token_program: TOKEN_PROG,
        };
        ledger.vesting_states.insert(
            Actor::new(config_address(&V), V),
            borsh::to_vec(&cfg).unwrap(),
        );
        ledger
    }

    fn deliver_sync_message(
        sender: Actor,
        sender_grants: &BTreeSet<Actor>,
        msg: SyncMessage,
    ) -> Result<Delivery, String> {
        let mut next_grants = BTreeSet::new();
        for g in &msg.grants {
            if !sender_grants.contains(g) {
                return Err(format!(
                    "unauthorized grant forwarding of ({}, {})",
                    g.account_id, g.program_account_id
                ));
            }
            next_grants.insert(*g);
        }
        // LEZ v0.4.1 rule: a PDA seed authorizes ONLY the addressed actor `msg.to`.
        for seed in &msg.pda_seeds {
            if AccountId::for_public_pda(&sender.program_account_id, seed) == msg.to.account_id {
                next_grants.insert(msg.to);
            }
        }
        Ok((msg.to, Some(sender), next_grants, msg.message))
    }

    fn execute_root(
        &mut self,
        receiver: Actor,
        grants: BTreeSet<Actor>,
        message: Vec<u8>,
        now: u64,
    ) -> Result<(), String> {
        self.execute_queue(VecDeque::from([(receiver, None, grants, message)]), now)
    }

    fn execute_queue(&mut self, mut queue: VecDeque<Delivery>, now: u64) -> Result<(), String> {
        let mut working = self.clone();

        while let Some((receiver, from, grants, message)) = queue.pop_front() {
            if receiver == clock::clock_actor() {
                let reply_to = from.expect("clock request must have sender");
                queue.push_back((
                    reply_to,
                    Some(clock::clock_actor()),
                    BTreeSet::new(),
                    borsh::to_vec(&clock::Reply::Timestamp(now)).unwrap(),
                ));
                continue;
            }
            if receiver.program_account_id == L {
                let input = ReceiveInput {
                    receiver,
                    from,
                    grants: grants.clone(),
                    pre_state: ActorState::from(Vec::new()),
                    message,
                };
                let resp = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    launchpad_handle(&input)
                }))
                .map_err(|_| "launchpad actor panicked".to_string())?;
                for msg in resp.sync_messages {
                    queue.push_back(Self::deliver_sync_message(receiver, &grants, msg)?);
                }
                continue;
            }
            if receiver.program_account_id == V {
                let pre = working
                    .vesting_states
                    .get(&receiver)
                    .cloned()
                    .unwrap_or_default();
                let input = ReceiveInput {
                    receiver,
                    from,
                    grants: grants.clone(),
                    pre_state: ActorState::from(pre),
                    message,
                };
                let resp = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    vesting_handle(&input)
                }))
                .map_err(|_| "vesting actor panicked".to_string())?;
                if let Some(post) = resp.post_state {
                    working.vesting_states.insert(receiver, post.into_inner());
                }
                for ev in &resp.events {
                    let decoded = VestingEvent::try_from_slice(&ev.data)
                        .map_err(|e| format!("bad event: {e}"))?;
                    assert_eq!(ev.selector, selector(&decoded.event));
                    working.events.push((decoded.schedule, decoded.event));
                }
                for msg in resp.sync_messages {
                    queue.push_back(Self::deliver_sync_message(receiver, &grants, msg)?);
                }
                continue;
            }
            if receiver.program_account_id == native_token::NATIVE_TOKEN_PROGRAM_ID {
                if !grants.contains(&receiver) {
                    return Err("sender native balance must authorize the transfer".into());
                }
                let msg: native_token::Message =
                    borsh::from_slice(&message).map_err(|e| format!("bad native message: {e}"))?;
                let native_token::Message::Transfer { to, amount } = msg else {
                    return Err("unexpected native message".into());
                };
                let src = receiver.account_id;
                let src_bal = working.native_balances.get(&src).copied().unwrap_or(0);
                if src_bal < amount {
                    return Err(format!("native short: need {amount}, have {src_bal}"));
                }
                working.native_balances.insert(src, src_bal - amount);
                *working.native_balances.entry(to).or_default() += amount;
                continue;
            }
            if receiver.program_account_id == TOKEN_PROG {
                let msg: token_core::Message =
                    borsh::from_slice(&message).map_err(|e| format!("bad token message: {e}"))?;
                match msg {
                    token_core::Message::InitializeHolding { definition } => {
                        if !grants.contains(&receiver) {
                            return Err("holding account must authorize its initialization".into());
                        }
                        working
                            .token_holdings
                            .entry(receiver.account_id)
                            .or_insert((definition, 0));
                    }
                    token_core::Message::Transfer { to, amount } => {
                        if !grants.contains(&receiver) {
                            return Err("sender holding must authorize the transfer".into());
                        }
                        let src = receiver.account_id;
                        let Some(&(src_def, src_bal)) = working.token_holdings.get(&src) else {
                            return Err("source holding missing".into());
                        };
                        if src_bal < amount {
                            return Err(format!("token short: need {amount}, have {src_bal}"));
                        }
                        let Some(&(dst_def, dst_bal)) = working.token_holdings.get(&to) else {
                            return Err("destination holding missing".into());
                        };
                        if dst_def != src_def {
                            return Err("token definition mismatch".into());
                        }
                        working
                            .token_holdings
                            .insert(src, (src_def, src_bal - amount));
                        working
                            .token_holdings
                            .insert(to, (dst_def, dst_bal + amount));
                    }
                    token_core::Message::ReadState => {
                        let reply_to = from.expect("ReadState must have sender");
                        let state_bytes = working
                            .token_holdings
                            .get(&receiver.account_id)
                            .map(|&(definition_id, balance)| {
                                token_core::TokenState::Holding(token_core::TokenHolding {
                                    definition_id,
                                    balance,
                                })
                                .encode()
                            })
                            .unwrap_or_default();
                        queue.push_back((
                            reply_to,
                            Some(receiver),
                            BTreeSet::new(),
                            borsh::to_vec(&lee_core::program::StateReply {
                                state: ActorState::from(state_bytes),
                            })
                            .unwrap(),
                        ));
                    }
                    _ => return Err("unexpected token message".into()),
                }
                continue;
            }
            return Err(format!("unknown program {}", receiver.program_account_id));
        }

        *self = working;
        Ok(())
    }
}

#[test]
fn launchpad_caller_creates_token_and_native_schedules_with_broker_fee_and_buyers_claim() {
    let mut ledger = ComposedLedger::new();
    ledger
        .token_holdings
        .insert(ALLOCATOR, (TOKEN_DEF, 100_000));
    ledger.token_holdings.insert(FEE_TREASURY, (TOKEN_DEF, 0));
    ledger.token_holdings.insert(BUYER_1, (TOKEN_DEF, 0));
    ledger.token_holdings.insert(BUYER_2, (TOKEN_DEF, 0));
    ledger.token_holdings.insert(BUYER_3, (TOKEN_DEF, 0));

    let buyers = vec![
        BuyerAllocation {
            nonce: [0xA1; 32],
            beneficiary: BUYER_1,
            amount: 10_000,
            kind: ScheduleKind::Linear {
                start: 1_000,
                end: 11_000,
            },
            cancelable: Some(false),
            transferable: Some(false),
            cancel_authority: None,
            milestone_authority: None,
            sponsor: None,
        },
        BuyerAllocation {
            nonce: [0xA2; 32],
            beneficiary: BUYER_2,
            amount: 20_000,
            kind: ScheduleKind::CliffLinear {
                start: 1_000,
                cliff: 6_000,
                end: 11_000,
            },
            cancelable: Some(false),
            transferable: Some(true),
            cancel_authority: None,
            milestone_authority: None,
            sponsor: None,
        },
        BuyerAllocation {
            nonce: [0xA3; 32],
            beneficiary: BUYER_3,
            amount: 30_000,
            kind: ScheduleKind::Linear {
                start: 1_000,
                end: 11_000,
            },
            cancelable: Some(false),
            transferable: Some(false),
            cancel_authority: None,
            milestone_authority: None,
            sponsor: None,
        },
    ];

    // One atomic transaction: launchpad takes a 1,500-token broker fee and creates 3 Vest schedules.
    let msg = borsh::to_vec(&LaunchpadMessage::AllocateAndVest {
        vesting_program: V,
        asset: Asset::Token {
            program: TOKEN_PROG,
            definition: TOKEN_DEF,
        },
        broker_fee: Some(BrokerFee {
            recipient: FEE_TREASURY,
            amount: 1_500,
        }),
        buyers,
    })
    .unwrap();

    let signed_grants = BTreeSet::from([
        Actor::new(ALLOCATOR, L),
        Actor::new(ALLOCATOR, V),
        Actor::new(ALLOCATOR, TOKEN_PROG),
    ]);
    ledger
        .execute_root(Actor::new(ALLOCATOR, L), signed_grants, msg, 1_000)
        .expect("launchpad chained create succeeds");

    // Allocator spent 60,000 into Vest escrows + 1,500 broker fee = 61,500.
    assert_eq!(ledger.token_holdings[&ALLOCATOR], (TOKEN_DEF, 38_500));
    assert_eq!(ledger.token_holdings[&FEE_TREASURY], (TOKEN_DEF, 1_500));

    let s1 = schedule_address(&V, &ALLOCATOR, &[0xA1; 32]);
    let s2 = schedule_address(&V, &ALLOCATOR, &[0xA2; 32]);
    let s3 = schedule_address(&V, &ALLOCATOR, &[0xA3; 32]);
    assert_eq!(ledger.token_holdings[&s1], (TOKEN_DEF, 10_000));
    assert_eq!(ledger.token_holdings[&s2], (TOKEN_DEF, 20_000));
    assert_eq!(ledger.token_holdings[&s3], (TOKEN_DEF, 30_000));

    // All three buyers claim 50% at t = 6,000 via Vest directly.
    for (buyer, sched, expected) in [
        (BUYER_1, s1, 5_000u128),
        (BUYER_2, s2, 10_000),
        (BUYER_3, s3, 15_000),
    ] {
        let claim = borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: sched,
            to: buyer,
            to_private: false,
            as_of: 6_000,
        })
        .unwrap();
        ledger
            .execute_root(
                Actor::new(buyer, V),
                BTreeSet::from([Actor::new(buyer, V)]),
                claim,
                6_000,
            )
            .expect("buyer claim succeeds");
        assert_eq!(ledger.token_holdings[&buyer], (TOKEN_DEF, expected));
        let st = ScheduleState::try_from_slice(&ledger.vesting_states[&Actor::new(sched, V)])
            .unwrap()
            .schedule
            .unwrap();
        assert_eq!(st.claimed, expected);
    }
}

#[test]
fn pda_vault_caller_reverts_on_escrow_transfer_because_seed_grants_only_addressed_actor() {
    let mut ledger = ComposedLedger::new();
    let vault_seed = PdaSeed::new([0x77; 32]);
    let vault = AccountId::for_public_pda(&L, &vault_seed);
    ledger.token_holdings.insert(vault, (TOKEN_DEF, 50_000));
    ledger.native_balances.insert(vault, 50_000);

    // 1. Token schedule funded from launchpad PDA vault.
    let token_attempt = build_pda_vault_create_attempt(
        L,
        vault_seed,
        V,
        vec![NewSchedule {
            nonce: [0xB1; 32],
            beneficiary: BUYER_1,
            asset: Asset::Token {
                program: TOKEN_PROG,
                definition: TOKEN_DEF,
            },
            total: 10_000,
            kind: ScheduleKind::Linear {
                start: 1_000,
                end: 11_000,
            },
            cancelable: None,
            transferable: None,
            cancel_authority: None,
            milestone_authority: None,
            sponsor: None,
        }],
    );

    let delivered = ComposedLedger::deliver_sync_message(
        Actor::new(ALLOCATOR, L),
        &BTreeSet::new(),
        token_attempt,
    )
    .expect("seed authorizes (vault, V)");
    // Seed grant authorizes ONLY (vault, V), NOT (vault, TOKEN_PROG).
    assert_eq!(delivered.2, BTreeSet::from([Actor::new(vault, V)]));

    let before = ledger.clone();
    let err = ledger
        .execute_queue(VecDeque::from([delivered]), 1_000)
        .unwrap_err();
    assert!(
        err.contains("sender holding must authorize the transfer"),
        "expected token transfer auth failure, got: {err}"
    );
    assert_eq!(ledger, before, "failed tx must roll back atomically");

    // 2. Native schedule funded from launchpad PDA vault fails for the exact same reason.
    let native_attempt = build_pda_vault_create_attempt(
        L,
        vault_seed,
        V,
        vec![NewSchedule {
            nonce: [0xB2; 32],
            beneficiary: BUYER_1,
            asset: Asset::Native,
            total: 10_000,
            kind: ScheduleKind::Linear {
                start: 1_000,
                end: 11_000,
            },
            cancelable: None,
            transferable: None,
            cancel_authority: None,
            milestone_authority: None,
            sponsor: None,
        }],
    );
    let delivered_native = ComposedLedger::deliver_sync_message(
        Actor::new(ALLOCATOR, L),
        &BTreeSet::new(),
        native_attempt,
    )
    .expect("seed authorizes (vault, V)");
    let err = ledger
        .execute_queue(VecDeque::from([delivered_native]), 1_000)
        .unwrap_err();
    assert!(
        err.contains("sender native balance must authorize the transfer"),
        "expected native transfer auth failure, got: {err}"
    );
    assert_eq!(ledger, before);
}
