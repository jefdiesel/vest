//! Synthetic backward-compatibility golden fixtures written by this tree (and cross-checked
//! field-by-field against the deployed `657e2f3` struct definitions).
//!
//! Real live-chain account byte fixtures captured from testnet are checked separately by
//! `program/tests/compat_live.rs` (`program/tests/fixtures/live/*.hex`).
//!
//! These synthetic fixtures exercise:
//! 1. An old-format `ScheduleState` decoding unchanged and running claim, top-up, cancel,
//!    and float withdrawal under the new code.
//! 2. An old-format `ConfigState` decoding unchanged.
//! 3. All 8 pre-existing `Instruction` variants (`0..=7`) encoding to the exact same bytes.

use borsh::BorshDeserialize;
use lee_core::{
    account::{AccountId, Actor, ActorState},
    native_token,
    program::{ReceiveInput, Response},
};
use vesting_core::{Event, ScheduleKind};
use vesting_program::{
    clock, config_address, handle, schedule_address, selector, Asset, ConfigState, Instruction,
    Internal, NewSchedule, Op, ScheduleState, Sponsor, VestingEvent, CONFIG_STATE_TAG,
    CONFIG_VERSION, FLOAT_WITHDRAW_DELAY_MS,
};

const V: AccountId = AccountId::new([0xAA; 32]);
const TOKEN_PROGRAM: AccountId = AccountId::new([0xBB; 32]);
const DEFINITION: AccountId = AccountId::new([0xCC; 32]);
const CREATOR: AccountId = AccountId::new([0x01; 32]);
const BENE: AccountId = AccountId::new([0x02; 32]);
const BENE2: AccountId = AccountId::new([0x03; 32]);
const SCHEDULE_ID: AccountId = AccountId::new([0x11; 32]);
const NONCE: [u8; 32] = [0x42; 32];

fn decode_hex(s: &str) -> Vec<u8> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    assert_eq!(clean.len() % 2, 0);
    (0..clean.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).unwrap())
        .collect()
}

/// Exact Borsh bytes of a sponsored token `ScheduleState` produced by the pre-PROGRAM-1 encoder:
/// - `version = 1`, `nonce = [0x42; 32]`, `asset = Token { program: [0xBB; 32], definition: [0xCC; 32] }`
/// - `schedule = Some(Schedule { creator: [0x01; 32], beneficiary: [0x02; 32], token: [0xCC; 32],
///   total: 10_000, claimed: 0, kind: Linear { start: 1_000, end: 11_000 }, cancelable: true,
///   transferable: true, cancel_authority: [0x01; 32], milestone_authority: [0x01; 32],
///   signalled: [], cancelled: None, last_time: 1_000, version: 1 })`
/// - `float = 1_000`, `per_claim = 300`, `pending = None`
const OLD_SPONSORED_TOKEN_SCHEDULE_STATE_HEX: &str = "\
    01\
    4242424242424242424242424242424242424242424242424242424242424242\
    01\
    bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\
    cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc\
    01\
    0101010101010101010101010101010101010101010101010101010101010101\
    0202020202020202020202020202020202020202020202020202020202020202\
    cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc\
    10270000000000000000000000000000\
    00000000000000000000000000000000\
    01e803000000000000f82a000000000000\
    0101\
    0101010101010101010101010101010101010101010101010101010101010101\
    0101010101010101010101010101010101010101010101010101010101010101\
    00000000\
    00\
    e803000000000000\
    01\
    e8030000000000000000000000000000\
    2c010000000000000000000000000000\
    00";

/// Exact Borsh bytes of `ConfigState` produced by the pre-PROGRAM-1 encoder.
const OLD_CONFIG_STATE_HEX: &str = "\
    c001\
    bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// Exact Borsh bytes of the 8 pre-PROGRAM-1 `Instruction` variants (`0..=7`).
const OLD_INSTR_CREATE_HEX: &str = "\
    00\
    01000000\
    4242424242424242424242424242424242424242424242424242424242424242\
    0202020202020202020202020202020202020202020202020202020202020202\
    01\
    bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\
    cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc\
    10270000000000000000000000000000\
    01e803000000000000f82a000000000000\
    0101\
    0101\
    00\
    00\
    01e80300000000000000000000000000002c010000000000000000000000000000";

const OLD_INSTR_CLAIM_HEX: &str = "\
    01\
    1111111111111111111111111111111111111111111111111111111111111111\
    0202020202020202020202020202020202020202020202020202020202020202\
    00\
    60ea000000000000";

const OLD_INSTR_CLAIM_AS_OF_HEX: &str = "\
    02\
    1111111111111111111111111111111111111111111111111111111111111111\
    0202020202020202020202020202020202020202020202020202020202020202\
    01\
    8813000000000000";

const OLD_INSTR_CANCEL_HEX: &str = "\
    03\
    1111111111111111111111111111111111111111111111111111111111111111";

const OLD_INSTR_MAKE_IRREVOCABLE_HEX: &str = "\
    04\
    1111111111111111111111111111111111111111111111111111111111111111";

const OLD_INSTR_SIGNAL_MILESTONE_HEX: &str = "\
    05\
    1111111111111111111111111111111111111111111111111111111111111111\
    02000000";

const OLD_INSTR_TRANSFER_BENEFICIARY_HEX: &str = "\
    06\
    1111111111111111111111111111111111111111111111111111111111111111\
    0303030303030303030303030303030303030303030303030303030303030303";

const OLD_INSTR_INIT_CONFIG_HEX: &str = "\
    07\
    bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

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

#[test]
fn golden_old_schedule_state_and_config_state_bytes_match_encoder() {
    let s = schedule_address(&V, &CREATOR, &NONCE);
    let params = NewSchedule {
        nonce: NONCE,
        beneficiary: BENE,
        asset: Asset::Token {
            program: TOKEN_PROGRAM,
            definition: DEFINITION,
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
        sponsor: Some(Sponsor {
            deposit: 1_000,
            per_claim: 300,
        }),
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
    let encoded_state = state_of(&reply, &pending);
    assert_eq!(
        encoded_state,
        decode_hex(OLD_SPONSORED_TOKEN_SCHEDULE_STATE_HEX),
        "old ScheduleState golden fixture must match byte-for-byte"
    );
    let decoded = ScheduleState::try_from_slice(&encoded_state).unwrap();
    assert_eq!(decoded.float, 1_000);
    assert_eq!(decoded.per_claim, 300);

    let cfg = ConfigState {
        tag: CONFIG_STATE_TAG,
        version: CONFIG_VERSION,
        token_program: TOKEN_PROGRAM,
    };
    assert_eq!(
        borsh::to_vec(&cfg).unwrap(),
        decode_hex(OLD_CONFIG_STATE_HEX),
        "old ConfigState golden fixture must match byte-for-byte"
    );
    let cfg_back = ConfigState::try_from_slice(&decode_hex(OLD_CONFIG_STATE_HEX)).unwrap();
    assert_eq!(cfg_back, cfg);
    let _ = config_address(&V);
}

#[test]
fn golden_old_instructions_encode_to_exact_same_bytes() {
    let cases: Vec<(&str, Instruction, &str)> = vec![
        (
            "Create",
            Instruction::Create {
                schedules: vec![NewSchedule {
                    nonce: NONCE,
                    beneficiary: BENE,
                    asset: Asset::Token {
                        program: TOKEN_PROGRAM,
                        definition: DEFINITION,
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
                    sponsor: Some(Sponsor {
                        deposit: 1_000,
                        per_claim: 300,
                    }),
                }],
            },
            OLD_INSTR_CREATE_HEX,
        ),
        (
            "Claim",
            Instruction::Claim {
                schedule: SCHEDULE_ID,
                to: BENE,
                to_private: false,
                granularity: 60_000,
            },
            OLD_INSTR_CLAIM_HEX,
        ),
        (
            "ClaimAsOf",
            Instruction::ClaimAsOf {
                schedule: SCHEDULE_ID,
                to: BENE,
                to_private: true,
                as_of: 5_000,
            },
            OLD_INSTR_CLAIM_AS_OF_HEX,
        ),
        (
            "Cancel",
            Instruction::Cancel {
                schedule: SCHEDULE_ID,
            },
            OLD_INSTR_CANCEL_HEX,
        ),
        (
            "MakeIrrevocable",
            Instruction::MakeIrrevocable {
                schedule: SCHEDULE_ID,
            },
            OLD_INSTR_MAKE_IRREVOCABLE_HEX,
        ),
        (
            "SignalMilestone",
            Instruction::SignalMilestone {
                schedule: SCHEDULE_ID,
                index: 2,
            },
            OLD_INSTR_SIGNAL_MILESTONE_HEX,
        ),
        (
            "TransferBeneficiary",
            Instruction::TransferBeneficiary {
                schedule: SCHEDULE_ID,
                new_beneficiary: BENE2,
            },
            OLD_INSTR_TRANSFER_BENEFICIARY_HEX,
        ),
        (
            "InitConfig",
            Instruction::InitConfig {
                token_program: TOKEN_PROGRAM,
            },
            OLD_INSTR_INIT_CONFIG_HEX,
        ),
    ];

    for (name, instr, expected_hex) in cases {
        let encoded = borsh::to_vec(&instr).unwrap();
        assert_eq!(
            encoded,
            decode_hex(expected_hex),
            "Instruction::{name} wire bytes drifted from pre-PROGRAM-1 golden fixture"
        );
    }
}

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

fn events_of(r: &Response, schedule: AccountId) -> Vec<Event> {
    r.events
        .iter()
        .map(|e| {
            let decoded = VestingEvent::try_from_slice(&e.data).expect("vesting event");
            assert_eq!(decoded.schedule, schedule);
            assert_eq!(e.selector, selector(&decoded.event));
            decoded.event
        })
        .collect()
}

fn one_event(r: &Response, schedule: AccountId) -> Event {
    let evs = events_of(r, schedule);
    assert_eq!(evs.len(), 1);
    evs.into_iter().next().unwrap()
}

/// Starts from the exact pre-PROGRAM-1 `ScheduleState` bytes and exercises:
/// decode -> partial ClaimAsOf (private, draws float) -> TopUpFloat (by third party)
/// -> Cancel (keeps float because vested tokens remain unclaimed) -> WithdrawFloat (by creator)
/// -> final ClaimAsOf (beneficiary still gets all vested tokens with 0 float draw).
#[test]
fn old_format_schedule_decodes_and_can_be_claimed_topped_up_cancelled_and_withdrawn() {
    let s = schedule_address(&V, &CREATOR, &NONCE);
    let old_bytes = decode_hex(OLD_SPONSORED_TOKEN_SCHEDULE_STATE_HEX);

    // 1. Decode old-format bytes unchanged.
    let decoded = ScheduleState::try_from_slice(&old_bytes).expect("old state decodes");
    assert_eq!(decoded.version, 1);
    assert_eq!(decoded.float, 1_000);
    assert_eq!(decoded.per_claim, 300);
    assert_eq!(decoded.schedule.as_ref().unwrap().total, 10_000);

    // 2. Partial private ClaimAsOf at t = 4_000: claims 3_000 tokens, draws 300 float (1000 -> 700).
    let r_claim1 = deliver(
        s,
        Some(Actor::new(BENE, V)),
        false,
        &old_bytes,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: true,
            as_of: 4_000,
        })
        .unwrap(),
    );
    let claim1_events = events_of(&r_claim1, s);
    assert_eq!(claim1_events.len(), 2);
    assert!(matches!(
        claim1_events[0],
        Event::Claimed {
            amount: 3_000,
            to_private: true,
            claimed_total: 3_000,
            at: 4_000,
        }
    ));
    assert_eq!(
        claim1_events[1],
        Event::FloatDrawn {
            recipient: *BENE.value(),
            amount: 300,
            float_remaining: 700,
            at: 4_000,
        }
    );
    let state = state_of(&r_claim1, &old_bytes);
    assert_eq!(ScheduleState::try_from_slice(&state).unwrap().float, 700);

    // 3. Third party (BENE2) tops up the float by 500 via Instruction::TopUpFloat -> float 1_200.
    let top_up_root = handle(&ReceiveInput {
        receiver: Actor::new(BENE2, V),
        from: None,
        grants: std::collections::BTreeSet::from([
            Actor::new(BENE2, V),
            Actor::native_balance(BENE2),
        ]),
        pre_state: ActorState::default(),
        message: borsh::to_vec(&Instruction::TopUpFloat {
            schedule: s,
            amount: 500,
        })
        .unwrap(),
    });
    assert_eq!(top_up_root.sync_messages.len(), 2);
    assert_eq!(top_up_root.sync_messages[0].to, Actor::new(s, V));
    assert_eq!(
        top_up_root.sync_messages[1].to,
        Actor::native_balance(BENE2)
    );
    let r_top_up_pending = deliver(
        s,
        Some(Actor::new(BENE2, V)),
        false,
        &state,
        top_up_root.sync_messages[0].message.clone(),
    );
    let pending_state = state_of(&r_top_up_pending, &state);
    let r_top_up = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &pending_state,
        borsh::to_vec(&clock::Reply::Timestamp(5_000)).unwrap(),
    );
    assert_eq!(
        one_event(&r_top_up, s),
        Event::FloatToppedUp {
            payer: *BENE2.value(),
            amount: 500,
            float_total: 1_200,
        }
    );
    let state = state_of(&r_top_up, &pending_state);
    assert_eq!(ScheduleState::try_from_slice(&state).unwrap().float, 1_200);

    // 4. Cancel at t = 6_000: 5_000 vested, 3_000 claimed -> 2_000 remains claimable -> float stays 1_200.
    let (state, r_cancel) = at_clock(s, &state, CREATOR, Op::Cancel, 6_000);
    assert_eq!(
        one_event(&r_cancel, s),
        Event::Cancelled {
            vested_at_cancel: 5_000,
            refund: 5_000,
            at: 6_000,
        }
    );
    assert_eq!(ScheduleState::try_from_slice(&state).unwrap().float, 1_200);

    // 5. Owner's P-01 rule: cancelled with 2_000 unclaimed vested tokens -> creator CANNOT
    //    withdraw immediately or at exact 365 days after cancel.at (6_000 + FLOAT_WITHDRAW_DELAY_MS),
    //    and CAN withdraw at 6_000 + FLOAT_WITHDRAW_DELAY_MS + 1; escrow untouched.
    let cancel_365d = 6_000 + FLOAT_WITHDRAW_DELAY_MS;
    for early in [6_100, 6_000 + 30 * 24 * 60 * 60 * 1_000 + 1, cancel_365d] {
        let too_early = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            at_clock(s, &state, CREATOR, Op::WithdrawFloat, early)
        }));
        assert!(too_early.is_err(), "expected refusal at t={early}");
    }
    let (state, r_withdraw) = at_clock(s, &state, CREATOR, Op::WithdrawFloat, cancel_365d + 1);
    assert_eq!(
        one_event(&r_withdraw, s),
        Event::FloatWithdrawn {
            recipient: *CREATOR.value(),
            amount: 1_200,
            at: cancel_365d + 1,
        }
    );
    assert_eq!(r_withdraw.sync_messages.len(), 1);
    assert_eq!(r_withdraw.sync_messages[0].to, Actor::native_balance(s));
    let native_token::Message::Transfer { to, amount } =
        borsh::from_slice(&r_withdraw.sync_messages[0].message).unwrap()
    else {
        panic!("expected native transfer");
    };
    assert_eq!(to, CREATOR);
    assert_eq!(amount, 1_200);
    let post_withdraw = ScheduleState::try_from_slice(&state).unwrap();
    assert_eq!(post_withdraw.float, 0);
    assert_eq!(post_withdraw.per_claim, 300);

    // 6. Beneficiary still claims the remaining 2_000 vested tokens (0 float draw).
    let r_claim2 = deliver(
        s,
        Some(Actor::new(BENE, V)),
        false,
        &state,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: true,
            as_of: cancel_365d + 2,
        })
        .unwrap(),
    );
    assert!(matches!(
        one_event(&r_claim2, s),
        Event::Claimed {
            amount: 2_000,
            claimed_total: 5_000,
            ..
        }
    ));
    assert!(
        r_claim2
            .sync_messages
            .iter()
            .all(|m| m.to != Actor::native_balance(s)),
        "no native transfer when float is 0"
    );
}

#[test]
fn old_format_schedule_float_withdrawable_after_365_days_past_end() {
    let s = schedule_address(&V, &CREATOR, &NONCE);
    let old_bytes = decode_hex(OLD_SPONSORED_TOKEN_SCHEDULE_STATE_HEX);
    let exact_30d = 11_000 + 30 * 24 * 60 * 60 * 1_000;
    let exact_365d = 11_000 + FLOAT_WITHDRAW_DELAY_MS;

    // At 30d + 1ms and at exact 365 days past end: refused (code 30).
    for early in [exact_30d + 1, exact_365d] {
        let too_early = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            at_clock(s, &old_bytes, CREATOR, Op::WithdrawFloat, early)
        }));
        assert!(too_early.is_err(), "expected refusal at t={early}");
    }

    // At 365 days + 1 ms past end: succeeds, returning all 1_000 float to CREATOR.
    let (state, r_withdraw) = at_clock(s, &old_bytes, CREATOR, Op::WithdrawFloat, exact_365d + 1);
    assert_eq!(
        one_event(&r_withdraw, s),
        Event::FloatWithdrawn {
            recipient: *CREATOR.value(),
            amount: 1_000,
            at: exact_365d + 1,
        }
    );
    assert_eq!(ScheduleState::try_from_slice(&state).unwrap().float, 0);
    // All 10_000 tokens remain claimable by beneficiary.
    let r_claim = deliver(
        s,
        Some(Actor::new(BENE, V)),
        false,
        &state,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: false,
            as_of: exact_365d + 1,
        })
        .unwrap(),
    );
    assert!(matches!(
        one_event(&r_claim, s),
        Event::Claimed {
            amount: 10_000,
            claimed_total: 10_000,
            ..
        }
    ));
}
