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
