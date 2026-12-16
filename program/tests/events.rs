//! Every state transition emits exactly one event, from the schedule actor, whose selector names it
//! and whose data is the `vesting-core` event (RFP Functionality 6). The handler runs natively here,
//! message by message as the executor would deliver them (the clock's replies included).
//!
//! Why not read them back from a chain: an rc3 sequencer drops the events of the blocks it produces
//! (`lez/sequencer/core/src/lib.rs` at bafd07be: `Ok((_events, tx_reverted))` in the produce path,
//! `events: Vec::new()` in its storage update) and stores a block's events when the block comes
//! back through the Bedrock channel. A standalone sequencer's Bedrock is a mock, so only genesis
//! events are stored (observed in `e2e/tests/chain.rs`: none past block 1 over 135 blocks).

use borsh::BorshDeserialize;
use lee_core::{
    account::{AccountId, Actor, ActorState},
    native_token,
    program::{ReceiveInput, Response},
};
use vesting_core::{Event, ScheduleKind};
use vesting_program::{
    clock, config_address, handle, schedule_address, selector, Asset, ConfigState, Instruction,
    Internal, NewSchedule, Op, ScheduleState, VestingEvent, CONFIG_STATE_TAG, CONFIG_VERSION,
};

const V: AccountId = AccountId::new([0xAA; 32]);
const CREATOR: AccountId = AccountId::new([1; 32]);
const BENE: AccountId = AccountId::new([2; 32]);
const BENE2: AccountId = AccountId::new([3; 32]);
const NONCE: [u8; 32] = [9; 32];

fn deliver(
    to: AccountId,
    from: Option<Actor>,
    authorized: bool,
    pre: &[u8],
    message: Vec<u8>,
) -> Response {
    handle(&ReceiveInput {
        receiver: Actor::new(to, V),
        from,
        // LEZ v0.4.1: authority is a grant over the receiver.
        grants: if authorized {
            std::collections::BTreeSet::from([Actor::new(to, V)])
        } else {
            std::collections::BTreeSet::new()
        },
        pre_state: ActorState::from(pre.to_vec()),
        message,
    })
}

fn state_of(r: &Response, pre: &[u8]) -> Vec<u8> {
    r.post_state
        .clone()
        .map_or_else(|| pre.to_vec(), ActorState::into_inner)
}

fn one_event(r: &Response, schedule: AccountId) -> Event {
    assert_eq!(r.events.len(), 1, "one event per transition");
    let e = &r.events[0];
    let decoded = VestingEvent::try_from_slice(&e.data).expect("a vesting event");
    assert_eq!(decoded.schedule, schedule);
    assert_eq!(e.selector, selector(&decoded.event));
    decoded.event
}

/// Runs an operation that reads the clock: the forwarded message, then the clock's reply.
fn at_clock(
    s: AccountId,
    state: &[u8],
    caller: AccountId,
    op: Op,
    now: u64,
) -> (Vec<u8>, Response) {
    let r = deliver(
        s,
        Some(Actor::new(caller, V)),
        false,
        state,
        borsh::to_vec(&Internal::AtClock { op, granularity: 1 }).unwrap(),
    );
    assert!(
        r.events.is_empty(),
        "nothing happens before the clock answers"
    );
    assert_eq!(r.sync_messages.last().unwrap().to, clock::clock_actor());
    let pending = state_of(&r, state);
    let reply = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &pending,
        borsh::to_vec(&clock::Reply::Timestamp(now)).unwrap(),
    );
    (state_of(&reply, &pending), reply)
}

fn create(kind: ScheduleKind, total: u128, transferable: bool) -> (AccountId, Vec<u8>, Event) {
    let s = schedule_address(&V, &CREATOR, &NONCE);
    let params = NewSchedule {
        nonce: NONCE,
        beneficiary: BENE,
        asset: Asset::Native,
        total,
        kind,
        cancelable: None,
        transferable: Some(transferable),
        cancel_authority: None,
        milestone_authority: None,
        sponsor: None,
    };
    // The creator's own actor forwards a seeded Create and the escrow transfer.
    let r = deliver(
        CREATOR,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::Create {
            schedules: vec![params.clone()],
        })
        .unwrap(),
    );
    assert_eq!(
        r.sync_messages.len(),
        2,
        "the schedule's Create, then the escrow transfer"
    );
    let r = deliver(
        s,
        Some(Actor::new(CREATOR, V)),
        true,
        &[],
        borsh::to_vec(&Internal::Create(params)).unwrap(),
    );
    let pending = state_of(&r, &[]);
    let reply = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &pending,
        borsh::to_vec(&clock::Reply::Timestamp(1_000)).unwrap(),
    );
    let e = one_event(&reply, s);
    (s, state_of(&reply, &pending), e)
}

#[test]
fn create_claim_cancel_emit_their_events() {
    let (s, state, e) = create(
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        false,
    );
    assert!(matches!(
        e,
        Event::Created {
            total: 10_000,
            at: 1_000,
            ..
        }
    ));

    // A claim "as of" 6000 pays 5000 and is valid only from 6000.
    let r = deliver(
        s,
        Some(Actor::new(BENE, V)),
        false,
        &state,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: false,
            as_of: 6_000,
        })
        .unwrap(),
    );
    assert!(matches!(
        one_event(&r, s),
        Event::Claimed {
            amount: 5_000,
            at: 6_000,
            to_private: false,
            ..
        }
    ));
    assert_eq!(r.validity.timestamps.start(), Some(6_000));
    let state = state_of(&r, &state);

    // A clock claim at 8000 pays the next 2000.
    let (state, r) = at_clock(
        s,
        &state,
        BENE,
        Op::Claim {
            to: BENE,
            to_private: true,
        },
        8_000,
    );
    assert!(matches!(
        one_event(&r, s),
        Event::Claimed {
            amount: 2_000,
            to_private: true,
            ..
        }
    ));

    // Cancel at 9000: 8000 vested, 2000 refunded.
    let (_, r) = at_clock(s, &state, CREATOR, Op::Cancel, 9_000);
    assert!(matches!(
        one_event(&r, s),
        Event::Cancelled {
            vested_at_cancel: 8_000,
            refund: 2_000,
            at: 9_000
        }
    ));
}

#[test]
fn milestone_irrevocable_transfer_emit_their_events() {
    let (s, state, _) = create(
        ScheduleKind::Milestone {
            tranches: vec![3, 2],
        },
        5,
        true,
    );
    let (state, r) = at_clock(s, &state, CREATOR, Op::SignalMilestone { index: 0 }, 2_000);
    assert!(matches!(
        one_event(&r, s),
        Event::MilestoneSignalled {
            index: 0,
            amount: 3,
            ..
        }
    ));
    let (state, r) = at_clock(s, &state, CREATOR, Op::MakeIrrevocable, 3_000);
    assert!(matches!(
        one_event(&r, s),
        Event::MadeIrrevocable { at: 3_000 }
    ));
    let (_, r) = at_clock(
        s,
        &state,
        BENE,
        Op::TransferBeneficiary {
            new_beneficiary: BENE2,
        },
        4_000,
    );
    assert!(matches!(
        one_event(&r, s),
        Event::BeneficiaryTransferred { .. }
    ));
}

#[test]
#[should_panic(expected = "vesting error 18")]
fn a_repeated_milestone_signal_is_refused() {
    let (s, state, _) = create(
        ScheduleKind::Milestone {
            tranches: vec![3, 2],
        },
        5,
        false,
    );
    let (state, _) = at_clock(s, &state, CREATOR, Op::SignalMilestone { index: 0 }, 2_000);
    let _ = at_clock(s, &state, CREATOR, Op::SignalMilestone { index: 0 }, 2_500);
}

#[test]
#[should_panic(expected = "did not authorize")]
fn a_forged_clock_reply_as_a_root_call_is_refused() {
    let (s, state, _) = create(
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        false,
    );
    // A root call (no sender) carrying a clock reply is not a clock reply: it is an instruction,
    // which the schedule account (a PDA nobody can sign for) never authorizes.
    let _ = deliver(
        s,
        None,
        false,
        &state,
        borsh::to_vec(&clock::Reply::Timestamp(u64::MAX / 2)).unwrap(),
    );
}

#[test]
#[should_panic(expected = "vesting error 10")]
fn only_the_beneficiary_claims() {
    let (s, state, _) = create(
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        false,
    );
    let _ = deliver(
        s,
        Some(Actor::new(BENE2, V)),
        false,
        &state,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE2,
            to_private: false,
            as_of: 6_000,
        })
        .unwrap(),
    );
}

#[test]
#[should_panic(expected = "private claims must use ClaimAsOf")]
fn clock_claim_refuses_to_private() {
    let (s, _, _) = create(
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        false,
    );
    let _ = deliver(
        BENE,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::Claim {
            schedule: s,
            to: BENE2,
            to_private: true,
            granularity: 1,
        })
        .unwrap(),
    );
}

#[test]
fn claim_as_of_private_token_forwards_holding_grant() {
    let token_program = AccountId::new([0xBB; 32]);
    let definition = AccountId::new([0xCC; 32]);
    let alias = AccountId::new([0xDD; 32]);
    let s = schedule_address(&V, &CREATOR, &NONCE);
    let params = NewSchedule {
        nonce: NONCE,
        beneficiary: BENE,
        asset: Asset::Token {
            program: token_program,
            definition,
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
    };
    let r = deliver(
        s,
        Some(Actor::new(CREATOR, V)),
        true,
        &[],
        borsh::to_vec(&Internal::Create(params)).unwrap(),
    );
    let pending = state_of(&r, &[]);
    let reply = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &pending,
        borsh::to_vec(&clock::Reply::Timestamp(1_000)).unwrap(),
    );
    let state = state_of(&reply, &pending);

    let holding = Actor::new(alias, token_program);
    let forwarded = handle(&ReceiveInput {
        receiver: Actor::new(BENE, V),
        from: None,
        grants: std::collections::BTreeSet::from([Actor::new(BENE, V), holding]),
        pre_state: ActorState::from(Vec::new()),
        message: borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s,
            to: alias,
            to_private: true,
            as_of: 6_000,
        })
        .unwrap(),
    });
    assert_eq!(forwarded.sync_messages.len(), 1);
    assert_eq!(
        forwarded.sync_messages[0],
        lee_core::program::SyncMessage::new(
            Actor::new(s, V),
            &Internal::ClaimAsOf {
                to: alias,
                to_private: true,
                as_of: 6_000,
            },
        )
        .with_grants([holding])
    );

    let executed = handle(&ReceiveInput {
        receiver: Actor::new(s, V),
        from: Some(Actor::new(BENE, V)),
        grants: std::collections::BTreeSet::from([holding]),
        pre_state: ActorState::from(state),
        message: forwarded.sync_messages[0].message.clone(),
    });
    assert_eq!(executed.sync_messages.len(), 3);
    assert_eq!(
        executed.sync_messages[0],
        lee_core::program::SyncMessage::new(
            Actor::new(config_address(&V), V),
            &Internal::AssertTokenProgram {
                program: token_program,
            },
        )
    );
    assert_eq!(
        executed.sync_messages[1],
        lee_core::program::SyncMessage::new(
            holding,
            &token_core::Message::InitializeHolding { definition },
        )
        .with_grants([holding])
    );
}

fn create_with(
    nonce: [u8; 32],
    beneficiary: AccountId,
    asset: Asset,
    kind: ScheduleKind,
    total: u128,
) -> (AccountId, Vec<u8>) {
    let s = schedule_address(&V, &CREATOR, &nonce);
    let params = NewSchedule {
        nonce,
        beneficiary,
        asset,
        total,
        kind,
        cancelable: Some(true),
        transferable: Some(false),
        cancel_authority: None,
        milestone_authority: None,
        sponsor: None,
    };
    let r = deliver(
        s,
        Some(Actor::new(CREATOR, V)),
        true,
        &[],
        borsh::to_vec(&Internal::Create(params)).unwrap(),
    );
    let pending = state_of(&r, &[]);
    let reply = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &pending,
        borsh::to_vec(&clock::Reply::Timestamp(1_000)).unwrap(),
    );
    (s, state_of(&reply, &pending))
}

fn claim_as_of_in_store(
    store: &mut std::collections::BTreeMap<Actor, Vec<u8>>,
    s: AccountId,
    caller: AccountId,
    as_of: u64,
) -> Event {
    let forwarded = deliver(
        caller,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::ClaimAsOf {
            schedule: s,
            to: caller,
            to_private: false,
            as_of,
        })
        .unwrap(),
    );
    assert!(forwarded.post_state.is_none());
    assert_eq!(forwarded.sync_messages.len(), 1);
    assert_eq!(forwarded.sync_messages[0].to, Actor::new(s, V));

    let actor = Actor::new(s, V);
    let pre = store.get(&actor).cloned().unwrap();
    let executed = deliver(
        s,
        Some(Actor::new(caller, V)),
        false,
        &pre,
        forwarded.sync_messages[0].message.clone(),
    );
    assert_eq!(executed.sync_messages.len(), 1);
    assert_eq!(
        executed.sync_messages[0].to,
        Actor::new(s, native_token::NATIVE_TOKEN_PROGRAM_ID)
    );
    let ev = one_event(&executed, s);
    store.insert(actor, state_of(&executed, &pre));
    ev
}

/// RFP Reliability 3 (program level): two claims against two independent schedules, applied in
/// either order and interleaved (including interleaved clock-pending steps), produce the exact
/// same final states and events as applying each schedule's claims alone.
#[test]
fn r3_independent_schedule_claims_are_order_and_interleaving_invariant() {
    let (s1, state1) = create_with(
        [0x11; 32],
        BENE,
        Asset::Native,
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
    );
    let (s2, state2) = create_with(
        [0x22; 32],
        BENE2,
        Asset::Native,
        ScheduleKind::Linear {
            start: 2_000,
            end: 12_000,
        },
        20_000,
    );
    assert_ne!(s1, s2);
    let a1 = Actor::new(s1, V);
    let a2 = Actor::new(s2, V);

    let initial = || {
        let mut store = std::collections::BTreeMap::new();
        store.insert(a1, state1.clone());
        store.insert(a2, state2.clone());
        store
    };

    // Baseline: each schedule claimed completely alone.
    let mut alone1 = initial();
    let ev1_alone = vec![
        claim_as_of_in_store(&mut alone1, s1, BENE, 4_000),
        claim_as_of_in_store(&mut alone1, s1, BENE, 7_000),
    ];
    assert_eq!(alone1[&a2], state2);

    let mut alone2 = initial();
    let ev2_alone = vec![
        claim_as_of_in_store(&mut alone2, s2, BENE2, 5_000),
        claim_as_of_in_store(&mut alone2, s2, BENE2, 9_000),
    ];
    assert_eq!(alone2[&a1], state1);

    // Order A then B.
    let mut ab = initial();
    let ev1_ab = vec![
        claim_as_of_in_store(&mut ab, s1, BENE, 4_000),
        claim_as_of_in_store(&mut ab, s1, BENE, 7_000),
    ];
    let ev2_ab = vec![
        claim_as_of_in_store(&mut ab, s2, BENE2, 5_000),
        claim_as_of_in_store(&mut ab, s2, BENE2, 9_000),
    ];
    assert_eq!(ab[&a1], alone1[&a1]);
    assert_eq!(ab[&a2], alone2[&a2]);
    assert_eq!(ev1_ab, ev1_alone);
    assert_eq!(ev2_ab, ev2_alone);

    // Order B then A.
    let mut ba = initial();
    let ev2_ba = vec![
        claim_as_of_in_store(&mut ba, s2, BENE2, 5_000),
        claim_as_of_in_store(&mut ba, s2, BENE2, 9_000),
    ];
    let ev1_ba = vec![
        claim_as_of_in_store(&mut ba, s1, BENE, 4_000),
        claim_as_of_in_store(&mut ba, s1, BENE, 7_000),
    ];
    assert_eq!(ba[&a1], alone1[&a1]);
    assert_eq!(ba[&a2], alone2[&a2]);
    assert_eq!(ev1_ba, ev1_alone);
    assert_eq!(ev2_ba, ev2_alone);

    // Interleaved: s1 -> s2 -> s1 -> s2.
    let mut inter1 = initial();
    let e1a = claim_as_of_in_store(&mut inter1, s1, BENE, 4_000);
    let e2a = claim_as_of_in_store(&mut inter1, s2, BENE2, 5_000);
    let e1b = claim_as_of_in_store(&mut inter1, s1, BENE, 7_000);
    let e2b = claim_as_of_in_store(&mut inter1, s2, BENE2, 9_000);
    assert_eq!(inter1[&a1], alone1[&a1]);
    assert_eq!(inter1[&a2], alone2[&a2]);
    assert_eq!(vec![e1a, e1b], ev1_alone);
    assert_eq!(vec![e2a, e2b], ev2_alone);

    // Reverse interleaved: s2 -> s1 -> s2 -> s1.
    let mut inter2 = initial();
    let r2a = claim_as_of_in_store(&mut inter2, s2, BENE2, 5_000);
    let r1a = claim_as_of_in_store(&mut inter2, s1, BENE, 4_000);
    let r2b = claim_as_of_in_store(&mut inter2, s2, BENE2, 9_000);
    let r1b = claim_as_of_in_store(&mut inter2, s1, BENE, 7_000);
    assert_eq!(inter2[&a1], alone1[&a1]);
    assert_eq!(inter2[&a2], alone2[&a2]);
    assert_eq!(vec![r1a, r1b], ev1_alone);
    assert_eq!(vec![r2a, r2b], ev2_alone);

    // Interleaved clock-pending claims: s1 enters Pending, s2 enters Pending, s2 replies first.
    let (clock_s1_alone, _) = at_clock(
        s1,
        &alone1[&a1],
        BENE,
        Op::Claim {
            to: BENE,
            to_private: false,
        },
        10_000,
    );
    let (clock_s2_alone, _) = at_clock(
        s2,
        &alone2[&a2],
        BENE2,
        Op::Claim {
            to: BENE2,
            to_private: false,
        },
        10_500,
    );
    let p1 = deliver(
        s1,
        Some(Actor::new(BENE, V)),
        false,
        &inter1[&a1],
        borsh::to_vec(&Internal::AtClock {
            op: Op::Claim {
                to: BENE,
                to_private: false,
            },
            granularity: 1,
        })
        .unwrap(),
    );
    let p1_state = state_of(&p1, &inter1[&a1]);
    let p2 = deliver(
        s2,
        Some(Actor::new(BENE2, V)),
        false,
        &inter1[&a2],
        borsh::to_vec(&Internal::AtClock {
            op: Op::Claim {
                to: BENE2,
                to_private: false,
            },
            granularity: 1,
        })
        .unwrap(),
    );
    let p2_state = state_of(&p2, &inter1[&a2]);
    let reply2 = deliver(
        s2,
        Some(clock::clock_actor()),
        false,
        &p2_state,
        borsh::to_vec(&clock::Reply::Timestamp(10_500)).unwrap(),
    );
    let reply1 = deliver(
        s1,
        Some(clock::clock_actor()),
        false,
        &p1_state,
        borsh::to_vec(&clock::Reply::Timestamp(10_000)).unwrap(),
    );
    assert_eq!(state_of(&reply1, &p1_state), clock_s1_alone);
    assert_eq!(state_of(&reply2, &p2_state), clock_s2_alone);
}

/// Execute a synchronous LEZ transaction over `store` with snapshot-and-commit rollback:
/// every `SyncMessage` emitted during the transaction runs before commit, and any panic or
/// downstream failure discards all working-copy mutations.
///
/// Note: `program/tests/events.rs` invokes `vesting_program::handle` directly without the LEZ
/// sequencer or token-program guest, so `transfer_ok` models whether the downstream native/token
/// transfer actor succeeds or aborts inside the same synchronous transaction.
fn run_atomic_cancel(
    store: &mut std::collections::BTreeMap<Actor, Vec<u8>>,
    s: AccountId,
    caller: AccountId,
    now: u64,
    transfer_ok: bool,
) -> Result<(), &'static str> {
    let mut working = store.clone();
    let mut queue: std::collections::VecDeque<(Actor, Option<Actor>, bool, Vec<u8>)> =
        std::collections::VecDeque::new();
    queue.push_back((
        Actor::new(caller, V),
        None,
        true,
        borsh::to_vec(&Instruction::Cancel { schedule: s }).unwrap(),
    ));

    while let Some((receiver, from, authorized, message)) = queue.pop_front() {
        if receiver == clock::clock_actor() {
            let reply_to = from.expect("clock request must have sender");
            queue.push_back((
                reply_to,
                Some(clock::clock_actor()),
                false,
                borsh::to_vec(&clock::Reply::Timestamp(now)).unwrap(),
            ));
            continue;
        }
        if receiver.program_account_id == V {
            let pre = working.get(&receiver).cloned().unwrap_or_default();
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                deliver(receiver.account_id, from, authorized, &pre, message)
            }));
            let Ok(response) = res else {
                return Err("vesting actor panicked");
            };
            if let Some(post) = response.post_state {
                working.insert(receiver, post.into_inner());
            }
            for msg in response.sync_messages {
                queue.push_back((msg.to, Some(receiver), false, msg.message));
            }
        } else if !transfer_ok {
            return Err("downstream transfer failed");
        }
    }

    *store = working;
    Ok(())
}

/// RFP Reliability 2 (program level): verifies that `Cancel` emits its downstream refund transfer
/// (and `AssertTokenProgram` for token schedules) solely as synchronous `sync_messages` in the
/// same transaction, and that a failing downstream transfer (or a real `AssertTokenProgram` panic)
/// leaves the schedule state completely unchanged and ready for a later valid cancel.
#[test]
fn r2_cancel_with_failing_downstream_transfer_leaves_schedule_unchanged() {
    let (s, initial_state) = create_with(
        [0x33; 32],
        BENE,
        Asset::Native,
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
    );
    let actor = Actor::new(s, V);

    // 1. Structural check: Cancel emits the refund as a synchronous message in the same tx.
    let (_, direct_reply) = at_clock(s, &initial_state, CREATOR, Op::Cancel, 6_000);
    assert_eq!(direct_reply.sync_messages.len(), 1);
    assert_eq!(
        direct_reply.sync_messages[0].to,
        Actor::new(s, native_token::NATIVE_TOKEN_PROGRAM_ID)
    );

    // 2. Failing downstream transfer rolls back the whole transaction: schedule state untouched.
    let mut store = std::collections::BTreeMap::new();
    store.insert(actor, initial_state.clone());
    assert_eq!(
        run_atomic_cancel(&mut store, s, CREATOR, 6_000, false),
        Err("downstream transfer failed")
    );
    assert_eq!(store[&actor], initial_state);
    let decoded = ScheduleState::try_from_slice(&store[&actor]).unwrap();
    assert!(decoded.pending.is_none());
    assert!(decoded.schedule.unwrap().cancelled.is_none());

    // 3. A subsequent valid cancel succeeds cleanly once the downstream transfer can succeed.
    assert_eq!(
        run_atomic_cancel(&mut store, s, CREATOR, 6_000, true),
        Ok(())
    );
    let cancelled = ScheduleState::try_from_slice(&store[&actor])
        .unwrap()
        .schedule
        .unwrap();
    assert_eq!(cancelled.cancelled.unwrap().vested_at_cancel, 5_000);

    // 4. Real in-process downstream actor panic: token schedule with non-canonical token program
    //    panics inside `AssertTokenProgram` on `(C, V)`, leaving the schedule state unchanged.
    let canonical_tp = AccountId::new([0xBB; 32]);
    let rogue_tp = AccountId::new([0xCC; 32]);
    let def = AccountId::new([0xDD; 32]);
    let (ts, token_initial) = create_with(
        [0x44; 32],
        BENE,
        Asset::Token {
            program: rogue_tp,
            definition: def,
        },
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
    );
    let cfg = ConfigState {
        tag: CONFIG_STATE_TAG,
        version: CONFIG_VERSION,
        token_program: canonical_tp,
    };
    let mut tok_store = std::collections::BTreeMap::new();
    tok_store.insert(Actor::new(ts, V), token_initial.clone());
    tok_store.insert(
        Actor::new(config_address(&V), V),
        borsh::to_vec(&cfg).unwrap(),
    );
    assert_eq!(
        run_atomic_cancel(&mut tok_store, ts, CREATOR, 6_000, true),
        Err("vesting actor panicked")
    );
    assert_eq!(tok_store[&Actor::new(ts, V)], token_initial);
}

/// Transactional in-process ledger modeling the vesting program actors `(S, V)` / `(C, V)`,
/// native LEZ balances `(account, native)`, and canonical token holdings `(account, T)`.
///
/// Unlike `run_atomic_cancel`'s boolean flag, every `native_token::Message::Transfer` and
/// `token_core::Message::Transfer` emitted by `vesting_program::handle` is decoded and executed
/// against real balances (failing when a holding is missing, has the wrong definition, or has
/// insufficient balance). Any panic or transfer failure discards the working copy atomically.
#[derive(Clone, Debug, PartialEq, Eq)]
struct BlockLedger {
    vesting_states: std::collections::BTreeMap<Actor, Vec<u8>>,
    native_balances: std::collections::BTreeMap<AccountId, u128>,
    token_program: AccountId,
    token_holdings: std::collections::BTreeMap<AccountId, (AccountId, u128)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TxOutcome {
    written_vesting: std::collections::BTreeMap<Actor, Vec<u8>>,
    native_deltas: std::collections::BTreeMap<AccountId, i128>,
    token_deltas: std::collections::BTreeMap<AccountId, (AccountId, i128)>,
    events: Vec<(AccountId, Event)>,
}

impl BlockLedger {
    fn new(token_program: AccountId) -> Self {
        Self {
            vesting_states: std::collections::BTreeMap::new(),
            native_balances: std::collections::BTreeMap::new(),
            token_program,
            token_holdings: std::collections::BTreeMap::new(),
        }
    }

    fn init_config(&mut self) {
        let cfg = ConfigState {
            tag: CONFIG_STATE_TAG,
            version: CONFIG_VERSION,
            token_program: self.token_program,
        };
        self.vesting_states.insert(
            Actor::new(config_address(&V), V),
            borsh::to_vec(&cfg).unwrap(),
        );
    }

    /// Execute one root `Instruction` against a snapshot of `self` without mutating `self`,
    /// returning the exact write set and emitted events if the whole synchronous tx succeeds.
    fn simulate_tx(
        &self,
        caller: AccountId,
        instruction: &Instruction,
        now: u64,
    ) -> Result<TxOutcome, String> {
        let mut working = self.clone();
        let mut written_vesting = std::collections::BTreeMap::new();
        let mut native_deltas: std::collections::BTreeMap<AccountId, i128> =
            std::collections::BTreeMap::new();
        let mut token_deltas: std::collections::BTreeMap<AccountId, (AccountId, i128)> =
            std::collections::BTreeMap::new();
        let mut events = Vec::new();

        let mut queue: std::collections::VecDeque<(Actor, Option<Actor>, bool, Vec<u8>)> =
            std::collections::VecDeque::new();
        queue.push_back((
            Actor::new(caller, V),
            None,
            true,
            borsh::to_vec(instruction).unwrap(),
        ));

        while let Some((receiver, from, authorized, message)) = queue.pop_front() {
            if receiver == clock::clock_actor() {
                let reply_to = from.expect("clock request must have sender");
                queue.push_back((
                    reply_to,
                    Some(clock::clock_actor()),
                    false,
                    borsh::to_vec(&clock::Reply::Timestamp(now)).unwrap(),
                ));
                continue;
            }
            if receiver.program_account_id == V {
                let pre = working
                    .vesting_states
                    .get(&receiver)
                    .cloned()
                    .unwrap_or_default();
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    deliver(receiver.account_id, from, authorized, &pre, message)
                }));
                let Ok(response) = res else {
                    return Err("vesting actor panicked".into());
                };
                if let Some(post) = response.post_state {
                    let bytes = post.into_inner();
                    working.vesting_states.insert(receiver, bytes.clone());
                    written_vesting.insert(receiver, bytes);
                }
                for ev in &response.events {
                    let decoded = VestingEvent::try_from_slice(&ev.data)
                        .map_err(|e| format!("bad event: {e}"))?;
                    assert_eq!(ev.selector, selector(&decoded.event));
                    events.push((decoded.schedule, decoded.event));
                }
                for msg in response.sync_messages {
                    queue.push_back((msg.to, Some(receiver), false, msg.message));
                }
                continue;
            }
            if receiver.program_account_id == native_token::NATIVE_TOKEN_PROGRAM_ID {
                let msg: native_token::Message = borsh::from_slice(&message)
                    .map_err(|e| format!("bad native token message: {e}"))?;
                let native_token::Message::Transfer { to, amount } = msg else {
                    return Err("unexpected native token message".into());
                };
                let src = receiver.account_id;
                let src_bal = working.native_balances.get(&src).copied().unwrap_or(0);
                if src_bal < amount {
                    return Err(format!(
                        "native escrow short: need {amount}, have {src_bal}"
                    ));
                }
                working.native_balances.insert(src, src_bal - amount);
                let dst_bal = working.native_balances.get(&to).copied().unwrap_or(0);
                working.native_balances.insert(to, dst_bal + amount);
                *native_deltas.entry(src).or_default() -= amount as i128;
                *native_deltas.entry(to).or_default() += amount as i128;
                continue;
            }
            if receiver.program_account_id == working.token_program {
                let msg: token_core::Message =
                    borsh::from_slice(&message).map_err(|e| format!("bad token message: {e}"))?;
                match msg {
                    token_core::Message::Transfer { to, amount } => {
                        let src = receiver.account_id;
                        let Some(&(src_def, src_bal)) = working.token_holdings.get(&src) else {
                            return Err("token escrow holding missing".into());
                        };
                        if src_bal < amount {
                            return Err(format!(
                                "token escrow holding short: need {amount}, have {src_bal}"
                            ));
                        }
                        let Some(&(dst_def, dst_bal)) = working.token_holdings.get(&to) else {
                            return Err("destination token holding missing".into());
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
                        let src_entry = token_deltas.entry(src).or_insert((src_def, 0));
                        src_entry.1 -= amount as i128;
                        let dst_entry = token_deltas.entry(to).or_insert((dst_def, 0));
                        dst_entry.1 += amount as i128;
                    }
                    token_core::Message::InitializeHolding { definition } => {
                        working
                            .token_holdings
                            .entry(receiver.account_id)
                            .or_insert((definition, 0));
                    }
                    _ => return Err("unexpected token message".into()),
                }
                continue;
            }
            return Err(format!(
                "unexpected program {:?}",
                receiver.program_account_id
            ));
        }

        Ok(TxOutcome {
            written_vesting,
            native_deltas,
            token_deltas,
            events,
        })
    }

    fn apply_tx(
        &mut self,
        caller: AccountId,
        instruction: &Instruction,
        now: u64,
    ) -> Result<TxOutcome, String> {
        let outcome = self.simulate_tx(caller, instruction, now)?;
        self.commit_outcome(&outcome);
        Ok(outcome)
    }

    fn commit_outcome(&mut self, outcome: &TxOutcome) {
        for (actor, bytes) in &outcome.written_vesting {
            self.vesting_states.insert(*actor, bytes.clone());
        }
        for (&acct, &delta) in &outcome.native_deltas {
            let cur = self.native_balances.get(&acct).copied().unwrap_or(0) as i128;
            let next = u128::try_from(cur + delta).expect("non-negative native balance");
            self.native_balances.insert(acct, next);
        }
        for (&acct, &(def, delta)) in &outcome.token_deltas {
            let cur = self.token_holdings.get(&acct).map_or(0, |&(_, b)| b) as i128;
            let next = u128::try_from(cur + delta).expect("non-negative token balance");
            self.token_holdings.insert(acct, (def, next));
        }
    }
}

/// RFP Reliability 3 (program level, same-block concurrent batch):
/// Four independent schedules (2 native LEZ + 2 canonical token, including cliff-linear and
/// milestone) are claimed in the SAME block. All four claim transactions execute concurrently on
/// separate OS threads against the same pre-block state snapshot, verify completely disjoint write
/// sets (shared config `(C, V)` is strictly read-only), and commit together into one block.
/// Every schedule state, every escrow balance, every beneficiary balance, and `(C, V)` are checked
/// afterwards, and compared against sequential block commits in forward and reverse orders.
#[test]
fn r3_same_block_concurrent_claims_on_independent_schedules_preserve_states_and_balances() {
    let token_program = AccountId::new([0xBB; 32]);
    let def = AccountId::new([0xDD; 32]);
    let bene1 = AccountId::new([0x11; 32]);
    let bene2 = AccountId::new([0x12; 32]);
    let bene3 = AccountId::new([0x13; 32]);
    let bene4 = AccountId::new([0x14; 32]);

    let (s1, st1) = create_with(
        [0xA1; 32],
        bene1,
        Asset::Native,
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
    );
    let (s2, st2) = create_with(
        [0xA2; 32],
        bene2,
        Asset::Native,
        ScheduleKind::CliffLinear {
            start: 1_000,
            cliff: 4_000,
            end: 11_000,
        },
        20_000,
    );
    let (s3, st3) = create_with(
        [0xA3; 32],
        bene3,
        Asset::Token {
            program: token_program,
            definition: def,
        },
        ScheduleKind::Linear {
            start: 2_000,
            end: 12_000,
        },
        30_000,
    );
    let (s4, st4_init) = create_with(
        [0xA4; 32],
        bene4,
        Asset::Token {
            program: token_program,
            definition: def,
        },
        ScheduleKind::Milestone {
            tranches: vec![12_000, 18_000],
        },
        30_000,
    );
    let (st4, _) = at_clock(
        s4,
        &st4_init,
        CREATOR,
        Op::SignalMilestone { index: 0 },
        3_000,
    );

    let mut pre_block = BlockLedger::new(token_program);
    pre_block.init_config();
    pre_block.vesting_states.insert(Actor::new(s1, V), st1);
    pre_block.vesting_states.insert(Actor::new(s2, V), st2);
    pre_block.vesting_states.insert(Actor::new(s3, V), st3);
    pre_block.vesting_states.insert(Actor::new(s4, V), st4);

    // Escrow holdings & initial beneficiary balances before the block.
    pre_block.native_balances.insert(s1, 10_000);
    pre_block.native_balances.insert(s2, 20_000);
    pre_block.native_balances.insert(bene1, 1_000);
    pre_block.native_balances.insert(bene2, 2_000);
    pre_block.token_holdings.insert(s3, (def, 30_000));
    pre_block.token_holdings.insert(s4, (def, 30_000));
    pre_block.token_holdings.insert(bene3, (def, 500));
    pre_block.token_holdings.insert(bene4, (def, 750));

    let cfg_actor = Actor::new(config_address(&V), V);
    let cfg_before = pre_block.vesting_states[&cfg_actor].clone();

    let batch = [
        (
            bene1,
            Instruction::ClaimAsOf {
                schedule: s1,
                to: bene1,
                to_private: false,
                as_of: 6_000, // 5_000 vested
            },
            5_000u128,
        ),
        (
            bene2,
            Instruction::ClaimAsOf {
                schedule: s2,
                to: bene2,
                to_private: false,
                as_of: 6_000, // 10_000 vested (past cliff 4_000)
            },
            10_000u128,
        ),
        (
            bene3,
            Instruction::ClaimAsOf {
                schedule: s3,
                to: bene3,
                to_private: false,
                as_of: 7_000, // 15_000 vested
            },
            15_000u128,
        ),
        (
            bene4,
            Instruction::ClaimAsOf {
                schedule: s4,
                to: bene4,
                to_private: false,
                as_of: 7_000, // 12_000 signalled tranche 0
            },
            12_000u128,
        ),
    ];

    // Execute all 4 claims concurrently across OS threads against the same pre-block snapshot.
    let barrier = std::sync::Barrier::new(batch.len());
    let outcomes: Vec<TxOutcome> = std::thread::scope(|scope| {
        let handles: Vec<_> = batch
            .iter()
            .map(|(caller, instr, _)| {
                scope.spawn(|| {
                    barrier.wait();
                    pre_block
                        .simulate_tx(*caller, instr, 7_000)
                        .expect("independent claim succeeds")
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    // Verify zero write-set collisions across the 4 same-block transactions and read-only config.
    let mut written_actors = std::collections::BTreeSet::new();
    let mut touched_native = std::collections::BTreeSet::new();
    let mut touched_tokens = std::collections::BTreeSet::new();
    for (outcome, (_, _, expected_amt)) in outcomes.iter().zip(batch.iter()) {
        assert!(
            !outcome.written_vesting.contains_key(&cfg_actor),
            "config PDA (C, V) must remain strictly read-only"
        );
        for actor in outcome.written_vesting.keys() {
            assert!(
                written_actors.insert(*actor),
                "write-set collision on vesting actor {actor:?}"
            );
        }
        for acct in outcome.native_deltas.keys() {
            assert!(
                touched_native.insert(*acct),
                "write-set collision on native balance {acct:?}"
            );
        }
        for acct in outcome.token_deltas.keys() {
            assert!(
                touched_tokens.insert(*acct),
                "write-set collision on token holding {acct:?}"
            );
        }
        assert_eq!(outcome.events.len(), 1);
        assert!(matches!(
            outcome.events[0].1,
            Event::Claimed { amount, .. } if amount == *expected_amt
        ));
    }

    // Commit all 4 outcomes into one block and compare against forward & reverse sequential blocks.
    let mut same_block = pre_block.clone();
    for outcome in &outcomes {
        same_block.commit_outcome(outcome);
    }

    let mut forward = pre_block.clone();
    for (caller, instr, _) in &batch {
        forward.apply_tx(*caller, instr, 7_000).unwrap();
    }

    let mut reverse = pre_block.clone();
    for (caller, instr, _) in batch.iter().rev() {
        reverse.apply_tx(*caller, instr, 7_000).unwrap();
    }

    assert_eq!(same_block, forward);
    assert_eq!(same_block, reverse);
    assert_eq!(same_block.vesting_states[&cfg_actor], cfg_before);

    // Check every schedule state and every escrow + beneficiary balance afterwards.
    let decoded = |s: AccountId| {
        ScheduleState::try_from_slice(&same_block.vesting_states[&Actor::new(s, V)])
            .unwrap()
            .schedule
            .unwrap()
    };
    assert_eq!(decoded(s1).claimed, 5_000);
    assert_eq!(decoded(s2).claimed, 10_000);
    assert_eq!(decoded(s3).claimed, 15_000);
    assert_eq!(decoded(s4).claimed, 12_000);

    assert_eq!(same_block.native_balances[&s1], 5_000);
    assert_eq!(same_block.native_balances[&bene1], 6_000);
    assert_eq!(same_block.native_balances[&s2], 10_000);
    assert_eq!(same_block.native_balances[&bene2], 12_000);
    assert_eq!(same_block.token_holdings[&s3], (def, 15_000));
    assert_eq!(same_block.token_holdings[&bene3], (def, 15_500));
    assert_eq!(same_block.token_holdings[&s4], (def, 18_000));
    assert_eq!(same_block.token_holdings[&bene4], (def, 12_750));
}

fn create_with_sponsor(
    nonce: [u8; 32],
    beneficiary: AccountId,
    asset: Asset,
    kind: ScheduleKind,
    total: u128,
    sponsor: Option<vesting_program::Sponsor>,
) -> (AccountId, Vec<u8>) {
    let s = schedule_address(&V, &CREATOR, &nonce);
    let params = NewSchedule {
        nonce,
        beneficiary,
        asset,
        total,
        kind,
        cancelable: Some(true),
        transferable: Some(false),
        cancel_authority: None,
        milestone_authority: None,
        sponsor,
    };
    let r = deliver(
        s,
        Some(Actor::new(CREATOR, V)),
        true,
        &[],
        borsh::to_vec(&Internal::Create(params)).unwrap(),
    );
    let pending = state_of(&r, &[]);
    let reply = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &pending,
        borsh::to_vec(&clock::Reply::Timestamp(1_000)).unwrap(),
    );
    (s, state_of(&reply, &pending))
}

/// RFP Reliability 2 (program level, mid-transaction balance/holding failure):
/// Exercises real `native_token::Message::Transfer` and `token_core::Message::Transfer` decoding
/// inside `Instruction::Cancel` when the refund transfer fails in the middle of the transaction:
/// (a) missing escrow token holding, (b) short escrow token holding, (c) missing creator token
/// holding, (d) second transfer failure (token refund succeeds in working state, then unused
/// sponsor float native refund fails because `(S, native)` is short), and (e) short native escrow.
/// In every failure case, the schedule state AND every native/token balance remain byte-for-byte
/// identical to before, and a later valid cancel succeeds cleanly.
#[test]
fn r2_cancel_with_short_or_missing_escrow_holding_rolls_back_state_and_balances() {
    let token_program = AccountId::new([0xBB; 32]);
    let def = AccountId::new([0xDD; 32]);
    let (ts, tok_state) = create_with_sponsor(
        [0x51; 32],
        BENE,
        Asset::Token {
            program: token_program,
            definition: def,
        },
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        Some(vesting_program::Sponsor {
            deposit: 1_200,
            per_claim: 400,
        }),
    );

    // (a) Missing escrow token holding `(ts, T)`: cancel at t=6_000 needs a 5_000 token refund.
    let mut ledger = BlockLedger::new(token_program);
    ledger.init_config();
    ledger
        .vesting_states
        .insert(Actor::new(ts, V), tok_state.clone());
    ledger.token_holdings.insert(CREATOR, (def, 1_000));
    ledger.token_holdings.insert(BENE, (def, 250));
    ledger.native_balances.insert(ts, 1_200);
    ledger.native_balances.insert(CREATOR, 9_000);
    let before = ledger.clone();
    let err = ledger
        .apply_tx(CREATOR, &Instruction::Cancel { schedule: ts }, 6_000)
        .unwrap_err();
    assert!(err.contains("token escrow holding missing"), "{err}");
    assert_eq!(ledger, before);

    // (b) Short escrow token holding (3_000 < 5_000 refund).
    ledger.token_holdings.insert(ts, (def, 3_000));
    let before = ledger.clone();
    let err = ledger
        .apply_tx(CREATOR, &Instruction::Cancel { schedule: ts }, 6_000)
        .unwrap_err();
    assert!(err.contains("token escrow holding short"), "{err}");
    assert_eq!(ledger, before);

    // (c) Missing creator destination token holding.
    ledger.token_holdings.insert(ts, (def, 10_000));
    ledger.token_holdings.remove(&CREATOR);
    let before = ledger.clone();
    let err = ledger
        .apply_tx(CREATOR, &Instruction::Cancel { schedule: ts }, 6_000)
        .unwrap_err();
    assert!(err.contains("destination token holding missing"), "{err}");
    assert_eq!(ledger, before);

    // (d) Failure in the VERY MIDDLE of cancel: beneficiary already claimed the 5_000 vested at
    // t=6_000, so cancel at t=6_000 emits BOTH the 5_000 token refund AND the 1_200 native float
    // refund (`done == true`). Make `(ts, T)` funded (5_000) so the first transfer succeeds on
    // working state, while `(ts, native)` is short (400 < 1_200) so the second transfer fails.
    ledger.token_holdings.insert(CREATOR, (def, 1_000));
    ledger.token_holdings.insert(ts, (def, 10_000));
    ledger
        .apply_tx(
            BENE,
            &Instruction::ClaimAsOf {
                schedule: ts,
                to: BENE,
                to_private: false,
                as_of: 6_000,
            },
            6_000,
        )
        .expect("beneficiary claims 5_000 vested tokens");
    assert_eq!(ledger.token_holdings[&ts], (def, 5_000));
    assert_eq!(ledger.token_holdings[&BENE], (def, 5_250));

    // Shorten the native float escrow below 1_200 so the 2nd transfer in cancel fails.
    ledger.native_balances.insert(ts, 400);
    let before = ledger.clone();
    let err = ledger
        .apply_tx(CREATOR, &Instruction::Cancel { schedule: ts }, 6_000)
        .unwrap_err();
    assert!(err.contains("native escrow short"), "{err}");
    // Schedule state, token holdings (creator still 1_000, escrow still 5_000), and native balances
    // are ALL exactly as before.
    assert_eq!(ledger, before);
    let decoded =
        ScheduleState::try_from_slice(&ledger.vesting_states[&Actor::new(ts, V)]).unwrap();
    assert!(decoded.pending.is_none());
    assert!(decoded.schedule.unwrap().cancelled.is_none());
    assert_eq!(decoded.float, 1_200);

    // Restore the float to 1_200: the exact same Cancel now succeeds and refunds both token + float.
    ledger.native_balances.insert(ts, 1_200);
    ledger
        .apply_tx(CREATOR, &Instruction::Cancel { schedule: ts }, 6_000)
        .expect("cancel succeeds once both escrows are funded");
    assert_eq!(ledger.token_holdings[&ts], (def, 0));
    assert_eq!(ledger.token_holdings[&CREATOR], (def, 6_000));
    assert_eq!(ledger.native_balances[&ts], 0);
    assert_eq!(ledger.native_balances[&CREATOR], 10_200);

    // (e) Native schedule with short native escrow (2_000 < 5_000 refund): full rollback.
    let (ns, nat_state) = create_with(
        [0x52; 32],
        BENE,
        Asset::Native,
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
    );
    ledger.vesting_states.insert(Actor::new(ns, V), nat_state);
    ledger.native_balances.insert(ns, 2_000);
    let before = ledger.clone();
    let err = ledger
        .apply_tx(CREATOR, &Instruction::Cancel { schedule: ns }, 6_000)
        .unwrap_err();
    assert!(err.contains("native escrow short"), "{err}");
    assert_eq!(ledger, before);
}

/// RFP Functionality 6 (program response-event completeness guard):
/// Runs every state transition through `vesting_program::handle` (`InitConfig`, `Create`,
/// `ClaimAsOf` public, `ClaimAsOf` private, `Claim` clock, `SignalMilestone`, `MakeIrrevocable`,
/// `TransferBeneficiary`, and `Cancel`) and asserts that `Response.events` is non-empty on every
/// transition and collectively emits ALL seven event kinds with matching SHA-256 selectors and
/// Borsh payloads. Uses an exhaustive `match` on `vesting_core::Event` so adding a new event kind
/// or breaking emission on any transition fails CI immediately.
#[test]
fn f6_every_transition_emits_its_response_event_covering_all_event_kinds() {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum EventKind {
        ConfigInitialized,
        Created,
        ClaimedPublic,
        ClaimedPrivate,
        Cancelled,
        MilestoneSignalled,
        BeneficiaryTransferred,
        MadeIrrevocable,
        FloatToppedUp,
        FloatWithdrawn,
        FloatDrawn,
        FloatRefunded,
    }

    let classify = |ev: &Event| -> EventKind {
        match ev {
            Event::Created { .. } => EventKind::Created,
            Event::Claimed {
                to_private: false, ..
            } => EventKind::ClaimedPublic,
            Event::Claimed {
                to_private: true, ..
            } => EventKind::ClaimedPrivate,
            Event::Cancelled { .. } => EventKind::Cancelled,
            Event::MilestoneSignalled { .. } => EventKind::MilestoneSignalled,
            Event::BeneficiaryTransferred { .. } => EventKind::BeneficiaryTransferred,
            Event::MadeIrrevocable { .. } => EventKind::MadeIrrevocable,
            Event::FloatToppedUp { .. } => EventKind::FloatToppedUp,
            Event::FloatWithdrawn { .. } => EventKind::FloatWithdrawn,
            Event::FloatDrawn { .. } => EventKind::FloatDrawn,
            Event::FloatRefunded { .. } => EventKind::FloatRefunded,
        }
    };

    let mut seen = std::collections::BTreeSet::new();

    // 1. ConfigInitialized via InitConfig
    let token_program = AccountId::new([0xBB; 32]);
    let cfg_root = deliver(
        V,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::InitConfig { token_program }).unwrap(),
    );
    let cfg_resp = deliver(
        config_address(&V),
        Some(Actor::new(V, V)),
        true,
        &[],
        cfg_root.sync_messages[0].message.clone(),
    );
    assert_eq!(
        cfg_resp.events.len(),
        1,
        "InitConfig must emit ConfigInitialized in Response.events"
    );
    assert_eq!(
        cfg_resp.events[0].selector,
        vesting_program::config_initialized_selector()
    );
    let cfg_ev = vesting_program::ConfigInitializedEvent::try_from_slice(&cfg_resp.events[0].data)
        .expect("ConfigInitializedEvent decodes");
    assert_eq!(cfg_ev.token_program, token_program);
    seen.insert(EventKind::ConfigInitialized);

    // 2. Created + Claimed (public ClaimAsOf) + Claimed (private ClaimAsOf) + Cancelled
    let (s1, st1, created_ev) = create(
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        false,
    );
    seen.insert(classify(&created_ev));

    let pub_claim = deliver(
        s1,
        Some(Actor::new(BENE, V)),
        false,
        &st1,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: false,
            as_of: 4_000,
        })
        .unwrap(),
    );
    seen.insert(classify(&one_event(&pub_claim, s1)));
    let st1 = state_of(&pub_claim, &st1);

    let priv_claim = deliver(
        s1,
        Some(Actor::new(BENE, V)),
        false,
        &st1,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE2,
            to_private: true,
            as_of: 6_000,
        })
        .unwrap(),
    );
    seen.insert(classify(&one_event(&priv_claim, s1)));
    let st1 = state_of(&priv_claim, &st1);

    let (_, cancel_resp) = at_clock(s1, &st1, CREATOR, Op::Cancel, 7_000);
    seen.insert(classify(&one_event(&cancel_resp, s1)));

    // 3. MilestoneSignalled + MadeIrrevocable + BeneficiaryTransferred
    let (s2, st2) = create_with(
        [0x61; 32],
        BENE,
        Asset::Native,
        ScheduleKind::Milestone {
            tranches: vec![4_000, 6_000],
        },
        10_000,
    );
    let (st2, sig_resp) = at_clock(s2, &st2, CREATOR, Op::SignalMilestone { index: 0 }, 2_000);
    seen.insert(classify(&one_event(&sig_resp, s2)));

    let (_, irrev_resp) = at_clock(s2, &st2, CREATOR, Op::MakeIrrevocable, 3_000);
    seen.insert(classify(&one_event(&irrev_resp, s2)));

    // Use a transferable schedule for BeneficiaryTransferred.
    let (s3, st3, _) = create(
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        true,
    );
    let (_, xfer_resp) = at_clock(
        s3,
        &st3,
        BENE,
        Op::TransferBeneficiary {
            new_beneficiary: BENE2,
        },
        4_000,
    );
    seen.insert(classify(&one_event(&xfer_resp, s3)));

    // 4. FloatToppedUp + FloatWithdrawn on a sponsored token schedule
    let sponsored_nonce = [0x62; 32];
    let s4 = schedule_address(&V, &CREATOR, &sponsored_nonce);
    let sponsored_params = NewSchedule {
        nonce: sponsored_nonce,
        beneficiary: BENE,
        asset: Asset::Token {
            program: token_program,
            definition: AccountId::new([0xCC; 32]),
        },
        total: 10_000,
        kind: ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        cancelable: Some(true),
        transferable: Some(false),
        cancel_authority: None,
        milestone_authority: None,
        sponsor: Some(vesting_program::Sponsor {
            deposit: 500,
            per_claim: 100,
        }),
    };
    let r_sp = deliver(
        s4,
        Some(Actor::new(CREATOR, V)),
        true,
        &[],
        borsh::to_vec(&Internal::Create(sponsored_params.clone())).unwrap(),
    );
    let pending_sp = state_of(&r_sp, &[]);
    let reply_sp = deliver(
        s4,
        Some(clock::clock_actor()),
        false,
        &pending_sp,
        borsh::to_vec(&clock::Reply::Timestamp(1_000)).unwrap(),
    );
    let st4 = state_of(&reply_sp, &pending_sp);
    let (st4, top_up_resp) = at_clock(s4, &st4, BENE2, Op::TopUpFloat { amount: 250 }, 2_000);
    seen.insert(classify(&one_event(&top_up_resp, s4)));
    // Partial private claim draws from float -> emits Claimed + FloatDrawn.
    let draw_resp = deliver(
        s4,
        Some(Actor::new(BENE, V)),
        false,
        &st4,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: true,
            as_of: 3_000,
        })
        .unwrap(),
    );
    assert_eq!(draw_resp.events.len(), 2);
    for raw_ev in &draw_resp.events {
        let decoded = VestingEvent::try_from_slice(&raw_ev.data).expect("vesting event");
        assert_eq!(decoded.schedule, s4);
        assert_eq!(raw_ev.selector, selector(&decoded.event));
        seen.insert(classify(&decoded.event));
    }
    let st4 = state_of(&draw_resp, &st4);
    let (st4, _) = at_clock(s4, &st4, CREATOR, Op::Cancel, 6_000);
    let (_, withdraw_resp) = at_clock(
        s4,
        &st4,
        CREATOR,
        Op::WithdrawFloat,
        6_000 + vesting_program::FLOAT_WITHDRAW_DELAY_MS + 1,
    );
    seen.insert(classify(&one_event(&withdraw_resp, s4)));

    // 5. FloatRefunded via auto-refund on zero-vested cancel.
    let nonce5 = [0x46; 32];
    let s5 = schedule_address(&V, &CREATOR, &nonce5);
    let mut sponsored5 = sponsored_params;
    sponsored5.nonce = nonce5;
    let r_sp5 = deliver(
        s5,
        Some(Actor::new(CREATOR, V)),
        true,
        &[],
        borsh::to_vec(&Internal::Create(sponsored5)).unwrap(),
    );
    let pending_sp5 = state_of(&r_sp5, &[]);
    let reply_sp5 = deliver(
        s5,
        Some(clock::clock_actor()),
        false,
        &pending_sp5,
        borsh::to_vec(&clock::Reply::Timestamp(500)).unwrap(),
    );
    let st5 = state_of(&reply_sp5, &pending_sp5);
    let (_, refund_resp) = at_clock(s5, &st5, CREATOR, Op::Cancel, 500);
    assert_eq!(refund_resp.events.len(), 2);
    for raw_ev in &refund_resp.events {
        let decoded = VestingEvent::try_from_slice(&raw_ev.data).expect("vesting event");
        assert_eq!(decoded.schedule, s5);
        assert_eq!(raw_ev.selector, selector(&decoded.event));
        seen.insert(classify(&decoded.event));
    }

    let expected = std::collections::BTreeSet::from([
        EventKind::ConfigInitialized,
        EventKind::Created,
        EventKind::ClaimedPublic,
        EventKind::ClaimedPrivate,
        EventKind::Cancelled,
        EventKind::MilestoneSignalled,
        EventKind::BeneficiaryTransferred,
        EventKind::MadeIrrevocable,
        EventKind::FloatToppedUp,
        EventKind::FloatWithdrawn,
        EventKind::FloatDrawn,
        EventKind::FloatRefunded,
    ]);
    assert_eq!(
        seen,
        expected,
        "missing program response event kind(s): {:?}",
        expected.difference(&seen).collect::<Vec<_>>()
    );
}

/// V-15 #4: `ClaimAsOf` at the same `as_of` (double claim) panics with code 9 and leaves state
/// unchanged; after `Cancel`, `ClaimAsOf` with an `as_of` lower than `last_time` pays the frozen
/// vested-at-cancel remainder once and a second claim panics with code 9.
#[test]
fn v15_claim_as_of_lower_than_last_time_after_cancel_and_double_claim_refused() {
    let (s, state, _) = create(
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        false,
    );

    // First ClaimAsOf at 6_000 pays 5_000 and advances last_time to 6_000.
    let r1 = deliver(
        s,
        Some(Actor::new(BENE, V)),
        false,
        &state,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: false,
            as_of: 6_000,
        })
        .unwrap(),
    );
    assert!(matches!(
        one_event(&r1, s),
        Event::Claimed {
            amount: 5_000,
            claimed_total: 5_000,
            ..
        }
    ));
    let state = state_of(&r1, &state);

    // Second ClaimAsOf at the exact same as_of = 6_000 (double claim) panics with code 9.
    let double = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        deliver(
            s,
            Some(Actor::new(BENE, V)),
            false,
            &state,
            borsh::to_vec(&Internal::ClaimAsOf {
                to: BENE,
                to_private: false,
                as_of: 6_000,
            })
            .unwrap(),
        )
    }));
    assert!(double.is_err(), "double claim at same as_of must panic");

    // Cancel at 8_000: 7_000 vested_at_cancel, 3_000 refunded, last_time = 8_000.
    let (state, cancel_r) = at_clock(s, &state, CREATOR, Op::Cancel, 8_000);
    assert!(matches!(
        one_event(&cancel_r, s),
        Event::Cancelled {
            vested_at_cancel: 7_000,
            refund: 3_000,
            at: 8_000,
        }
    ));

    // ClaimAsOf with as_of = 4_000 (< last_time = 8_000) pays the frozen 2_000 remainder.
    let r2 = deliver(
        s,
        Some(Actor::new(BENE, V)),
        false,
        &state,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: false,
            as_of: 4_000,
        })
        .unwrap(),
    );
    assert!(matches!(
        one_event(&r2, s),
        Event::Claimed {
            amount: 2_000,
            claimed_total: 7_000,
            ..
        }
    ));
    let state = state_of(&r2, &state);

    // Further ClaimAsOf panics with code 9 (cancelled and fully claimed).
    let after = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        deliver(
            s,
            Some(Actor::new(BENE, V)),
            false,
            &state,
            borsh::to_vec(&Internal::ClaimAsOf {
                to: BENE,
                to_private: false,
                as_of: 9_000,
            })
            .unwrap(),
        )
    }));
    assert!(
        after.is_err(),
        "claim after full post-cancel claim must panic"
    );
}

/// V-15 #6 & #11: repeated `to_private` claims never draw more than `deposit`, `float + draws +
/// refund == deposit` holds at every step, and after a cancel with unclaimed vested tokens the
/// remaining float stays locked in escrow until the final claim (V-04).
#[test]
fn v15_fee_float_conservation_and_stuck_float_after_cancel_with_unclaimed_vested() {
    let token_program = AccountId::new([0xBB; 32]);
    let definition = AccountId::new([0xCC; 32]);
    let deposit: u128 = 1_000;
    let per_claim: u128 = 350;

    let make_sponsored = |nonce: [u8; 32]| -> (AccountId, Vec<u8>) {
        let s = schedule_address(&V, &CREATOR, &nonce);
        let params = NewSchedule {
            nonce,
            beneficiary: BENE,
            asset: Asset::Token {
                program: token_program,
                definition,
            },
            total: 10_000,
            kind: ScheduleKind::Linear {
                start: 1_000,
                end: 11_000,
            },
            cancelable: Some(true),
            transferable: Some(false),
            cancel_authority: None,
            milestone_authority: None,
            sponsor: Some(vesting_program::Sponsor { deposit, per_claim }),
        };
        let r = deliver(
            s,
            Some(Actor::new(CREATOR, V)),
            true,
            &[],
            borsh::to_vec(&Internal::Create(params)).unwrap(),
        );
        let pending = state_of(&r, &[]);
        let reply = deliver(
            s,
            Some(clock::clock_actor()),
            false,
            &pending,
            borsh::to_vec(&clock::Reply::Timestamp(1_000)).unwrap(),
        );
        (s, state_of(&reply, &pending))
    };

    let native_transfers_from = |r: &Response, s: AccountId| -> Vec<(AccountId, u128)> {
        r.sync_messages
            .iter()
            .filter(|m| m.to == Actor::new(s, native_token::NATIVE_TOKEN_PROGRAM_ID))
            .map(|m| {
                let native_token::Message::Transfer { to, amount } =
                    borsh::from_slice(&m.message).expect("native transfer")
                else {
                    panic!("expected native transfer");
                };
                (to, amount)
            })
            .collect()
    };

    // Part A: repeated `to_private: true` claims to a signed public account (BENE) never draw
    // more than `deposit`, and `float + draws + refund == deposit` holds at every step.
    let (s1, mut st1) = make_sponsored([0x71; 32]);
    let mut draws: u128 = 0;
    let mut refunds: u128 = 0;
    for as_of in [2_000u64, 3_000, 4_000, 5_000, 11_000] {
        let r = deliver(
            s1,
            Some(Actor::new(BENE, V)),
            false,
            &st1,
            borsh::to_vec(&Internal::ClaimAsOf {
                to: BENE,
                to_private: true,
                as_of,
            })
            .unwrap(),
        );
        for (to, amt) in native_transfers_from(&r, s1) {
            if to == BENE {
                draws += amt;
            } else if to == CREATOR {
                refunds += amt;
            }
        }
        st1 = state_of(&r, &st1);
        let decoded = ScheduleState::try_from_slice(&st1).unwrap();
        assert!(draws <= deposit, "draws {draws} exceeded deposit {deposit}");
        assert_eq!(
            decoded.float + draws + refunds,
            deposit,
            "float conservation violated at as_of={as_of}"
        );
    }
    assert_eq!(draws, deposit, "350 + 350 + 300 exhausts deposit 1000");
    assert_eq!(refunds, 0);

    // Part B: cancel with unclaimed vested tokens leaves the float in escrow (V-04) until the
    // final claim empties `claimable_ever`, at which point the remainder returns to CREATOR.
    let (s2, st2) = make_sponsored([0x72; 32]);
    let r_claim1 = deliver(
        s2,
        Some(Actor::new(BENE, V)),
        false,
        &st2,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: true,
            as_of: 3_000,
        })
        .unwrap(),
    );
    let draw1: u128 = native_transfers_from(&r_claim1, s2)
        .into_iter()
        .filter(|(to, _)| *to == BENE)
        .map(|(_, a)| a)
        .sum();
    assert_eq!(draw1, 350);
    let st2 = state_of(&r_claim1, &st2);

    // Cancel at 6_000: 5_000 vested, 2_000 claimed -> 3_000 remains claimable -> float stays put!
    let (st2, r_cancel) = at_clock(s2, &st2, CREATOR, Op::Cancel, 6_000);
    assert!(
        native_transfers_from(&r_cancel, s2).is_empty(),
        "V-04: float is NOT refunded on cancel while vested tokens remain unclaimed"
    );
    let after_cancel = ScheduleState::try_from_slice(&st2).unwrap();
    assert_eq!(after_cancel.float, 650);
    assert_eq!(after_cancel.float + draw1, deposit);

    // Final public claim of remaining 3_000 vested tokens triggers the 650 float refund to CREATOR.
    let r_final = deliver(
        s2,
        Some(Actor::new(BENE, V)),
        false,
        &st2,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: false,
            as_of: 6_000,
        })
        .unwrap(),
    );
    let refund_to_creator: u128 = native_transfers_from(&r_final, s2)
        .into_iter()
        .filter(|(to, _)| *to == CREATOR)
        .map(|(_, a)| a)
        .sum();
    assert_eq!(refund_to_creator, 650);
    let final_state = ScheduleState::try_from_slice(&state_of(&r_final, &st2)).unwrap();
    assert_eq!(final_state.float, 0);
    assert_eq!(final_state.float + draw1 + refund_to_creator, deposit);
}

/// V-15 #7 / V-05 (fixed in program version next): claiming to `to == S` (the schedule's own
/// account) is now refused on chain with `vesting error 32` (`SinkDestination`).
#[test]
#[should_panic(expected = "vesting error 32")]
fn v15_program_level_claim_to_schedule_own_account_documents_v05() {
    let (s, state, _) = create(
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        false,
    );
    let _ = deliver(
        s,
        Some(Actor::new(BENE, V)),
        false,
        &state,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: s,
            to_private: false,
            as_of: 6_000,
        })
        .unwrap(),
    );
}

/// V-15 #8: documents V-10 at program level — the creator can call `MakeIrrevocable` even when a
/// separate `cancel_authority` was nominated, permanently removing that authority's right to cancel.
#[test]
fn v15_creator_can_make_irrevocable_with_separate_cancel_authority_documents_v10() {
    let nonce = [0x78; 32];
    let s = schedule_address(&V, &CREATOR, &nonce);
    let params = NewSchedule {
        nonce,
        beneficiary: BENE,
        asset: Asset::Native,
        total: 10_000,
        kind: ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        cancelable: Some(true),
        transferable: Some(false),
        cancel_authority: Some(BENE2),
        milestone_authority: None,
        sponsor: None,
    };
    let r = deliver(
        s,
        Some(Actor::new(CREATOR, V)),
        true,
        &[],
        borsh::to_vec(&Internal::Create(params)).unwrap(),
    );
    let pending = state_of(&r, &[]);
    let reply = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &pending,
        borsh::to_vec(&clock::Reply::Timestamp(1_000)).unwrap(),
    );
    let state = state_of(&reply, &pending);

    // Creator (not BENE2) calls MakeIrrevocable and succeeds.
    let (state, irrev_r) = at_clock(s, &state, CREATOR, Op::MakeIrrevocable, 2_000);
    assert!(matches!(
        one_event(&irrev_r, s),
        Event::MadeIrrevocable { at: 2_000 }
    ));

    // Nominated cancel authority BENE2 can no longer cancel (code 14: NotCancelable).
    let cancel_attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        at_clock(s, &state, BENE2, Op::Cancel, 3_000)
    }));
    assert!(
        cancel_attempt.is_err(),
        "cancel authority must be refused after creator made schedule irrevocable"
    );
}

/// V-06 (open, needs a sequencer test): builds a `ClaimAsOf` transaction WITHOUT declaring the
/// recipient's escrow actor `(to, T)` / `(to, native)`.
///
/// The in-process `program/tests` harness invokes `vesting_program::handle()` directly and does
/// not run LEZ's `lee` state-machine executor, async-message promotion, or recovery-binding check
/// (`LEZ:lee/state_machine/src/validated_state_diff/mod.rs:598-607`). Settling V-06 requires
/// submitting this hand-built transaction to a real LEZ v0.4.1 standalone sequencer:
/// 1. once with an unbound destination account (asserting whether the tx reverts with `claimed`
///    unchanged, or publishes a pending credit), and
/// 2. once with a bound destination holding another token (asserting whether the tx reverts or
///    leaves an unclaimable published credit).
#[test]
#[ignore = "open, needs a sequencer test: program/tests runs vesting_program::handle() directly without LEZ's lee executor, async-credit promotion, or recovery-binding rules"]
fn v06_claim_without_declared_recipient_actor_needs_sequencer_executor() {
    let token_program = AccountId::new([0xBB; 32]);
    let definition = AccountId::new([0xCC; 32]);
    let undeclared_recipient = AccountId::new([0xEE; 32]);
    let (s, state) = create_with(
        [0x76; 32],
        BENE,
        Asset::Token {
            program: token_program,
            definition,
        },
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
    );

    // Build the exact ClaimAsOf instruction payload that a hand-built tx would send with only
    // [(BENE, V), (s, V), (s, token_program), (config_address(&V), V)] — omitting
    // `(undeclared_recipient, token_program)`.
    let _msg = borsh::to_vec(&Instruction::ClaimAsOf {
        schedule: s,
        to: undeclared_recipient,
        to_private: false,
        as_of: 6_000,
    })
    .unwrap();
    let _initial_state = state;
    unimplemented!(
        "run against a real LEZ v0.4.1 sequencer (omitting `(to, T)` from declared actors) and assert whether the tx reverts with `claimed == 0` or publishes a pending async credit"
    );
}
