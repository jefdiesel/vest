//! Unit and property tests for V-06's synchronous `ReadState` recipient holding check on public
//! token `Claim` / `ClaimAsOf` (`to_private: false`).

use std::collections::BTreeSet;

use borsh::BorshDeserialize;
use lee_core::{
    account::{AccountId, Actor, ActorState},
    native_token,
    program::{ReceiveInput, Response, StateReply, SyncMessage},
};
use token_core::{TokenDefinition, TokenHolding, TokenState};
use vesting_core::{Event, ScheduleKind};
use vesting_program::{
    clock, config_address, handle, schedule_address, schedule_seed, selector, Asset, Internal,
    NewSchedule, Op, Pending, ScheduleState, Sponsor, VestingEvent, STATE_VERSION,
};

const V: AccountId = AccountId::new([0xAA; 32]);
const TOKEN_PROG: AccountId = AccountId::new([0xBB; 32]);
const OTHER_TOKEN_PROG: AccountId = AccountId::new([0xBC; 32]);
const DEF: AccountId = AccountId::new([0xCC; 32]);
const OTHER_DEF: AccountId = AccountId::new([0xCD; 32]);
const CREATOR: AccountId = AccountId::new([1; 32]);
const BENE: AccountId = AccountId::new([2; 32]);
const DEST: AccountId = AccountId::new([3; 32]);
const NONCE: [u8; 32] = [9; 32];

fn deliver(
    to: AccountId,
    from: Option<Actor>,
    authorized: bool,
    pre: &[u8],
    message: Vec<u8>,
) -> Response {
    let receiver = Actor::new(to, V);
    handle(&ReceiveInput {
        receiver,
        from,
        grants: if authorized {
            BTreeSet::from([receiver])
        } else {
            BTreeSet::new()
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

fn create_token_schedule(
    nonce: [u8; 32],
    kind: ScheduleKind,
    total: u128,
    sponsor: Option<Sponsor>,
) -> (AccountId, Vec<u8>) {
    let s = schedule_address(&V, &CREATOR, &nonce);
    let params = NewSchedule {
        nonce,
        beneficiary: BENE,
        asset: Asset::Token {
            program: TOKEN_PROG,
            definition: DEF,
        },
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

fn start_public_claim_as_of(
    s: AccountId,
    state: &[u8],
    to: AccountId,
    as_of: u64,
) -> (Vec<u8>, Response) {
    let r = deliver(
        s,
        Some(Actor::new(BENE, V)),
        false,
        state,
        borsh::to_vec(&Internal::ClaimAsOf {
            to,
            to_private: false,
            as_of,
        })
        .unwrap(),
    );
    let pending_state = state_of(&r, state);
    (pending_state, r)
}

fn start_public_clock_claim(
    s: AccountId,
    state: &[u8],
    to: AccountId,
    now: u64,
) -> (Vec<u8>, Response) {
    let req = deliver(
        s,
        Some(Actor::new(BENE, V)),
        false,
        state,
        borsh::to_vec(&Internal::AtClock {
            op: Op::Claim {
                to,
                to_private: false,
            },
            granularity: 1,
        })
        .unwrap(),
    );
    let clock_pending = state_of(&req, state);
    let r = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &clock_pending,
        borsh::to_vec(&clock::Reply::Timestamp(now)).unwrap(),
    );
    let check_pending = state_of(&r, &clock_pending);
    (check_pending, r)
}

fn reply_token_state(s: AccountId, pending_state: &[u8], from: Actor, state: Vec<u8>) -> Response {
    deliver(
        s,
        Some(from),
        false,
        pending_state,
        borsh::to_vec(&StateReply {
            state: ActorState::from(state),
        })
        .unwrap(),
    )
}

#[test]
fn claim_as_of_public_token_with_right_holding_checks_then_claims() {
    let (s, state) = create_token_schedule(
        NONCE,
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );

    // Step 1: ClaimAsOf emits AssertTokenProgram + ReadState and does NOT advance `claimed`.
    let (pending_bytes, step1) = start_public_claim_as_of(s, &state, DEST, 6_000);
    assert!(
        step1.events.is_empty(),
        "no Claimed event before ReadState reply"
    );
    assert_eq!(step1.validity.timestamps.start(), Some(6_000));
    assert_eq!(step1.sync_messages.len(), 2);
    assert_eq!(
        step1.sync_messages[0],
        SyncMessage::new(
            Actor::new(config_address(&V), V),
            &Internal::AssertTokenProgram {
                program: TOKEN_PROG
            },
        )
    );
    assert_eq!(
        step1.sync_messages[1],
        SyncMessage::new(
            Actor::new(DEST, TOKEN_PROG),
            &token_core::Message::ReadState
        )
    );
    let mid = ScheduleState::try_from_slice(&pending_bytes).unwrap();
    assert_eq!(mid.version, STATE_VERSION);
    assert_eq!(
        mid.schedule.as_ref().unwrap().claimed,
        0,
        "claimed must remain unchanged while ReadState is pending"
    );
    assert_eq!(
        mid.pending,
        Some(Pending::CheckTokenRecipient {
            caller: BENE,
            to: DEST,
            t: 6_000,
            enforce_validity_window: true,
        })
    );

    // Step 2: matching holding reply advances `claimed`, clears `pending`, emits event + transfer.
    let holding = TokenState::Holding(TokenHolding {
        definition_id: DEF,
        balance: 123,
    })
    .encode();
    let step2 = reply_token_state(s, &pending_bytes, Actor::new(DEST, TOKEN_PROG), holding);
    assert_eq!(step2.validity.timestamps.start(), Some(6_000));
    assert_eq!(step2.events.len(), 1);
    let ev = VestingEvent::try_from_slice(&step2.events[0].data).unwrap();
    assert_eq!(step2.events[0].selector, selector(&ev.event));
    assert_eq!(
        ev.event,
        Event::Claimed {
            amount: 5_000,
            to_private: false,
            claimed_total: 5_000,
            at: 6_000,
        }
    );
    assert_eq!(step2.sync_messages.len(), 1);
    assert_eq!(
        step2.sync_messages[0],
        SyncMessage::new(
            Actor::new(s, TOKEN_PROG),
            &token_core::Message::Transfer {
                to: DEST,
                amount: 5_000,
            },
        )
        .with_pda_seeds([schedule_seed(&CREATOR, &NONCE)])
    );
    let post = ScheduleState::try_from_slice(&state_of(&step2, &pending_bytes)).unwrap();
    assert_eq!(post.version, STATE_VERSION);
    assert!(post.pending.is_none());
    assert_eq!(post.schedule.unwrap().claimed, 5_000);
}

#[test]
fn clock_claim_public_token_with_right_holding_checks_then_claims_and_refunds_float() {
    let (s, state) = create_token_schedule(
        [0x12; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        Some(Sponsor {
            deposit: 500,
            per_claim: 100,
        }),
    );

    let (pending_bytes, step1) = start_public_clock_claim(s, &state, DEST, 11_000);
    assert!(step1.events.is_empty());
    assert_eq!(step1.validity.timestamps.start(), None);
    assert_eq!(step1.sync_messages.len(), 2);
    assert_eq!(
        step1.sync_messages[1],
        SyncMessage::new(
            Actor::new(DEST, TOKEN_PROG),
            &token_core::Message::ReadState
        )
    );
    let mid = ScheduleState::try_from_slice(&pending_bytes).unwrap();
    assert_eq!(mid.schedule.as_ref().unwrap().claimed, 0);
    assert_eq!(mid.float, 500);
    assert_eq!(
        mid.pending,
        Some(Pending::CheckTokenRecipient {
            caller: BENE,
            to: DEST,
            t: 11_000,
            enforce_validity_window: false,
        })
    );

    let holding = TokenState::Holding(TokenHolding {
        definition_id: DEF,
        balance: 0,
    })
    .encode();
    let step2 = reply_token_state(s, &pending_bytes, Actor::new(DEST, TOKEN_PROG), holding);
    assert_eq!(step2.validity.timestamps.start(), None);
    assert_eq!(step2.sync_messages.len(), 2);
    assert_eq!(step2.sync_messages[0].to, Actor::new(s, TOKEN_PROG));
    assert_eq!(step2.sync_messages[1].to, Actor::native_balance(s));
    let native_token::Message::Transfer { to, amount } =
        borsh::from_slice(&step2.sync_messages[1].message).unwrap()
    else {
        panic!("expected float refund transfer");
    };
    assert_eq!(to, CREATOR);
    assert_eq!(amount, 500);
    let post = ScheduleState::try_from_slice(&state_of(&step2, &pending_bytes)).unwrap();
    assert!(post.pending.is_none());
    assert_eq!(post.float, 0);
    assert_eq!(post.schedule.unwrap().claimed, 10_000);
}

#[test]
#[should_panic(expected = "vesting: recipient has no token holding; initialize it first")]
fn claim_as_of_public_token_refuses_missing_holding() {
    let (s, state) = create_token_schedule(
        [0x21; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );
    let (pending_bytes, _) = start_public_claim_as_of(s, &state, DEST, 6_000);
    let _ = reply_token_state(s, &pending_bytes, Actor::new(DEST, TOKEN_PROG), Vec::new());
}

#[test]
#[should_panic(expected = "vesting: recipient has no token holding; initialize it first")]
fn clock_claim_public_token_refuses_missing_holding() {
    let (s, state) = create_token_schedule(
        [0x22; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );
    let (pending_bytes, _) = start_public_clock_claim(s, &state, DEST, 6_000);
    let _ = reply_token_state(s, &pending_bytes, Actor::new(DEST, TOKEN_PROG), Vec::new());
}

#[test]
#[should_panic(expected = "vesting: recipient holds another token")]
fn claim_as_of_public_token_refuses_holding_of_another_token() {
    let (s, state) = create_token_schedule(
        [0x23; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );
    let (pending_bytes, _) = start_public_claim_as_of(s, &state, DEST, 6_000);
    let wrong = TokenState::Holding(TokenHolding {
        definition_id: OTHER_DEF,
        balance: 999,
    })
    .encode();
    let _ = reply_token_state(s, &pending_bytes, Actor::new(DEST, TOKEN_PROG), wrong);
}

#[test]
#[should_panic(expected = "vesting: recipient is a token definition")]
fn claim_as_of_public_token_refuses_token_definition_state() {
    let (s, state) = create_token_schedule(
        [0x24; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );
    let (pending_bytes, _) = start_public_claim_as_of(s, &state, DEST, 6_000);
    let def_state = TokenState::Definition(TokenDefinition {
        name: "VEST".to_string(),
        total_supply: 1_000_000,
        authority: None,
    })
    .encode();
    let _ = reply_token_state(s, &pending_bytes, Actor::new(DEST, TOKEN_PROG), def_state);
}

#[test]
#[should_panic(expected = "vesting: recipient token balance overflow")]
fn claim_as_of_public_token_refuses_balance_overflow() {
    let (s, state) = create_token_schedule(
        [0x25; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );
    let (pending_bytes, _) = start_public_claim_as_of(s, &state, DEST, 6_000);
    // Payout is 5_000; u128::MAX - 4_999 + 5_000 overflows.
    let overflow_holding = TokenState::Holding(TokenHolding {
        definition_id: DEF,
        balance: u128::MAX - 4_999,
    })
    .encode();
    let _ = reply_token_state(
        s,
        &pending_bytes,
        Actor::new(DEST, TOKEN_PROG),
        overflow_holding,
    );
}

#[test]
fn claim_as_of_public_token_allows_exact_u128_max_boundary() {
    let (s, state) = create_token_schedule(
        [0x26; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );
    let (pending_bytes, _) = start_public_claim_as_of(s, &state, DEST, 6_000);
    let boundary_holding = TokenState::Holding(TokenHolding {
        definition_id: DEF,
        balance: u128::MAX - 5_000,
    })
    .encode();
    let step2 = reply_token_state(
        s,
        &pending_bytes,
        Actor::new(DEST, TOKEN_PROG),
        boundary_holding,
    );
    let post = ScheduleState::try_from_slice(&state_of(&step2, &pending_bytes)).unwrap();
    assert!(post.pending.is_none());
    assert_eq!(post.schedule.unwrap().claimed, 5_000);
}

#[test]
#[should_panic(expected = "vesting: unexpected sender for token state reply")]
fn state_reply_from_wrong_account_is_refused() {
    let (s, state) = create_token_schedule(
        [0x27; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );
    let (pending_bytes, _) = start_public_claim_as_of(s, &state, DEST, 6_000);
    let holding = TokenState::Holding(TokenHolding {
        definition_id: DEF,
        balance: 0,
    })
    .encode();
    // Sent by BENE instead of DEST.
    let _ = reply_token_state(s, &pending_bytes, Actor::new(BENE, TOKEN_PROG), holding);
}

#[test]
#[should_panic(expected = "vesting: unexpected sender for token state reply")]
fn state_reply_from_wrong_program_is_refused() {
    let (s, state) = create_token_schedule(
        [0x28; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );
    let (pending_bytes, _) = start_public_claim_as_of(s, &state, DEST, 6_000);
    let holding = TokenState::Holding(TokenHolding {
        definition_id: DEF,
        balance: 0,
    })
    .encode();
    let _ = reply_token_state(
        s,
        &pending_bytes,
        Actor::new(DEST, OTHER_TOKEN_PROG),
        holding,
    );
}

#[test]
#[should_panic(expected = "vesting: unexpected token state reply")]
fn unsolicited_state_reply_when_not_pending_is_refused() {
    let (s, state) = create_token_schedule(
        [0x29; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );
    let holding = TokenState::Holding(TokenHolding {
        definition_id: DEF,
        balance: 0,
    })
    .encode();
    let _ = reply_token_state(s, &state, Actor::new(DEST, TOKEN_PROG), holding);
}

#[test]
#[should_panic(expected = "vesting: a clock reply while waiting on a token state read")]
fn clock_reply_while_waiting_on_token_state_is_refused() {
    let (s, state) = create_token_schedule(
        [0x2A; 32],
        ScheduleKind::Linear {
            start: 1_000,
            end: 11_000,
        },
        10_000,
        None,
    );
    let (pending_bytes, _) = start_public_claim_as_of(s, &state, DEST, 6_000);
    let _ = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &pending_bytes,
        borsh::to_vec(&clock::Reply::Timestamp(6_000)).unwrap(),
    );
}

#[test]
fn pending_layout_remains_backwards_compatible() {
    assert_eq!(STATE_VERSION, 1);

    let p_create = Pending::Create {
        creator: CREATOR,
        params: NewSchedule {
            nonce: NONCE,
            beneficiary: BENE,
            asset: Asset::Native,
            total: 100,
            kind: ScheduleKind::Linear { start: 1, end: 2 },
            cancelable: None,
            transferable: None,
            cancel_authority: None,
            milestone_authority: None,
            sponsor: None,
        },
    };
    let p_op = Pending::Op {
        caller: BENE,
        op: Op::Cancel,
    };
    let p_check = Pending::CheckTokenRecipient {
        caller: BENE,
        to: DEST,
        t: 6_000,
        enforce_validity_window: true,
    };

    assert_eq!(borsh::to_vec(&p_create).unwrap()[0], 0);
    assert_eq!(borsh::to_vec(&p_op).unwrap()[0], 1);
    assert_eq!(borsh::to_vec(&p_check).unwrap()[0], 2);
}

/// Property test: across schedule kinds, timestamps, recipient state variants, definitions, and
/// pre-existing balances, public token claims succeed if and only if `(to, T)` holds the
/// schedule's `definition` and `balance + amount <= u128::MAX`.
#[test]
fn property_public_token_claim_accepts_iff_matching_holding_without_overflow() {
    let kinds = [
        (
            [0x41; 32],
            ScheduleKind::Linear {
                start: 1_000,
                end: 11_000,
            },
            10_000u128,
            6_000u64,
            5_000u128,
        ),
        (
            [0x42; 32],
            ScheduleKind::CliffLinear {
                start: 1_000,
                cliff: 4_000,
                end: 11_000,
            },
            20_000u128,
            6_000u64,
            10_000u128,
        ),
        (
            [0x43; 32],
            ScheduleKind::Linear {
                start: 1_000,
                end: 2_000,
            },
            1u128,
            2_000u64,
            1u128,
        ),
    ];

    for (nonce, kind, total, as_of, expected_amount) in kinds {
        let (s, state) = create_token_schedule(nonce, kind, total, None);
        let (pending_bytes, _) = start_public_claim_as_of(s, &state, DEST, as_of);

        let reply_cases: Vec<(Vec<u8>, bool)> = vec![
            // Missing holding
            (Vec::new(), false),
            // Token definition instead of holding
            (
                TokenState::Definition(TokenDefinition {
                    name: "X".into(),
                    total_supply: total,
                    authority: None,
                })
                .encode(),
                false,
            ),
            // Holding of another token (zero balance)
            (
                TokenState::Holding(TokenHolding {
                    definition_id: OTHER_DEF,
                    balance: 0,
                })
                .encode(),
                false,
            ),
            // Holding of another token (non-zero balance)
            (
                TokenState::Holding(TokenHolding {
                    definition_id: OTHER_DEF,
                    balance: 42,
                })
                .encode(),
                false,
            ),
            // Matching holding, zero balance
            (
                TokenState::Holding(TokenHolding {
                    definition_id: DEF,
                    balance: 0,
                })
                .encode(),
                true,
            ),
            // Matching holding, typical balance
            (
                TokenState::Holding(TokenHolding {
                    definition_id: DEF,
                    balance: 1_000_000,
                })
                .encode(),
                true,
            ),
            // Matching holding, exact u128::MAX - expected_amount boundary
            (
                TokenState::Holding(TokenHolding {
                    definition_id: DEF,
                    balance: u128::MAX - expected_amount,
                })
                .encode(),
                true,
            ),
            // Matching holding, overflows by 1
            (
                TokenState::Holding(TokenHolding {
                    definition_id: DEF,
                    balance: u128::MAX - expected_amount + 1,
                })
                .encode(),
                false,
            ),
            // Matching holding, u128::MAX
            (
                TokenState::Holding(TokenHolding {
                    definition_id: DEF,
                    balance: u128::MAX,
                })
                .encode(),
                false,
            ),
        ];

        for (reply_bytes, should_succeed) in reply_cases {
            let res = std::panic::catch_unwind(|| {
                reply_token_state(s, &pending_bytes, Actor::new(DEST, TOKEN_PROG), reply_bytes)
            });
            assert_eq!(
                res.is_ok(),
                should_succeed,
                "mismatch for nonce={nonce:?} expected_amount={expected_amount}"
            );
            if let Ok(resp) = res {
                let post = ScheduleState::try_from_slice(&state_of(&resp, &pending_bytes)).unwrap();
                assert_eq!(post.version, STATE_VERSION);
                assert!(post.pending.is_none());
                assert_eq!(post.schedule.unwrap().claimed, expected_amount);
                assert_eq!(resp.sync_messages.len(), 1);
                assert_eq!(resp.events.len(), 1);
            }
        }
    }
}
