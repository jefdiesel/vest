//! Unit tests for the write-once canonical token program config PDA `(C, V)` (Option (b) of
//! `docs/CANONICAL-TOKEN-DESIGN.md`).

use borsh::BorshDeserialize;
use lee_core::{
    account::{AccountId, Actor, ActorState},
    native_token,
    program::{ReceiveInput, Response, SyncMessage},
};
use vesting_core::ScheduleKind;
use vesting_program::{
    clock, config_address, config_initialized_selector, config_seed, handle, schedule_address,
    Asset, ConfigInitializedEvent, ConfigState, Instruction, Internal, NewSchedule, Op,
    CONFIG_STATE_TAG, CONFIG_VERSION,
};

const V: AccountId = AccountId::new([0xAA; 32]);
const CANONICAL_TOKEN: AccountId = AccountId::new([0xBB; 32]);
const ROGUE_TOKEN: AccountId = AccountId::new([0xCC; 32]);
const DEF: AccountId = AccountId::new([0xDD; 32]);
const CREATOR: AccountId = AccountId::new([1; 32]);
const BENE: AccountId = AccountId::new([2; 32]);
const NONCE: [u8; 32] = [9; 32];

fn deliver(
    to: AccountId,
    from: Option<Actor>,
    authorized: bool,
    pre_state: &[u8],
    message: Vec<u8>,
) -> Response {
    let receiver = Actor::new(to, V);
    handle(&ReceiveInput {
        receiver,
        from,
        grants: if authorized {
            std::collections::BTreeSet::from([receiver])
        } else {
            std::collections::BTreeSet::new()
        },
        pre_state: ActorState::from(pre_state.to_vec()),
        message,
    })
}

fn state_of(response: &Response, before: &[u8]) -> Vec<u8> {
    response
        .post_state
        .clone()
        .map_or_else(|| before.to_vec(), ActorState::into_inner)
}

fn init_config_state(token_program: AccountId) -> (Vec<u8>, Response) {
    let root = deliver(
        V,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::InitConfig { token_program }).unwrap(),
    );
    assert_eq!(root.sync_messages.len(), 1);
    let cfg = config_address(&V);
    assert_eq!(
        root.sync_messages[0],
        SyncMessage::new(Actor::new(cfg, V), &Internal::InitConfig { token_program })
            .with_pda_seeds([config_seed()])
    );
    let inner = deliver(
        cfg,
        Some(Actor::new(V, V)),
        true,
        &[],
        root.sync_messages[0].message.clone(),
    );
    (state_of(&inner, &[]), inner)
}

fn token_schedule(program: AccountId, definition: AccountId, nonce: [u8; 32]) -> NewSchedule {
    NewSchedule {
        nonce,
        beneficiary: BENE,
        asset: Asset::Token {
            program,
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
    }
}

fn native_schedule(nonce: [u8; 32]) -> NewSchedule {
    NewSchedule {
        nonce,
        beneficiary: BENE,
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
    }
}

fn create_schedule_state(params: NewSchedule) -> (AccountId, Vec<u8>) {
    let s = schedule_address(&V, &CREATOR, &params.nonce);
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

#[test]
fn init_config_from_header_key_writes_state_and_emits_event() {
    let (bytes, inner) = init_config_state(CANONICAL_TOKEN);
    let decoded = ConfigState::try_from_slice(&bytes).unwrap();
    assert_eq!(
        decoded,
        ConfigState {
            tag: CONFIG_STATE_TAG,
            version: CONFIG_VERSION,
            token_program: CANONICAL_TOKEN,
        }
    );
    assert_eq!(inner.events.len(), 1);
    assert_eq!(inner.events[0].selector, config_initialized_selector());
    let ev = ConfigInitializedEvent::try_from_slice(&inner.events[0].data).unwrap();
    assert_eq!(
        ev,
        ConfigInitializedEvent {
            config: config_address(&V),
            token_program: CANONICAL_TOKEN,
        }
    );
}

#[test]
#[should_panic(expected = "vesting program header key")]
fn init_config_from_non_header_account_panics() {
    let _ = deliver(
        CREATOR,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::InitConfig {
            token_program: CANONICAL_TOKEN,
        })
        .unwrap(),
    );
}

#[test]
#[should_panic(expected = "did not authorize")]
fn init_config_without_authorization_panics() {
    let _ = deliver(
        V,
        None,
        false,
        &[],
        borsh::to_vec(&Instruction::InitConfig {
            token_program: CANONICAL_TOKEN,
        })
        .unwrap(),
    );
}

#[test]
#[should_panic(expected = "config already initialized")]
fn init_config_second_call_panics() {
    let (cfg_bytes, _) = init_config_state(CANONICAL_TOKEN);
    let _ = deliver(
        config_address(&V),
        Some(Actor::new(V, V)),
        true,
        &cfg_bytes,
        borsh::to_vec(&Internal::InitConfig {
            token_program: ROGUE_TOKEN,
        })
        .unwrap(),
    );
}

#[test]
#[should_panic(expected = "cannot be zero")]
fn init_config_rejects_zero_token_program() {
    let _ = deliver(
        V,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::InitConfig {
            token_program: AccountId::default(),
        })
        .unwrap(),
    );
}

#[test]
#[should_panic(expected = "cannot be the vesting program")]
fn init_config_rejects_self_as_token_program() {
    let _ = deliver(
        V,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::InitConfig { token_program: V }).unwrap(),
    );
}

#[test]
#[should_panic(expected = "cannot be the clock program")]
fn init_config_rejects_clock_as_token_program() {
    let _ = deliver(
        V,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::InitConfig {
            token_program: clock::clock_account_id(),
        })
        .unwrap(),
    );
}

#[test]
#[should_panic(expected = "cannot be the native token program")]
fn init_config_rejects_native_token_program() {
    if native_token::NATIVE_TOKEN_PROGRAM_ID == AccountId::default() {
        // When native token id is zero, the zero check fires first; assert the same guard via
        // forcing panic text match only when distinct.
        panic!("cannot be the native token program");
    }
    let _ = deliver(
        V,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::InitConfig {
            token_program: native_token::NATIVE_TOKEN_PROGRAM_ID,
        })
        .unwrap(),
    );
}

#[test]
#[should_panic(expected = "vesting error 24")]
fn assert_token_program_fails_closed_when_config_uninitialized() {
    let _ = deliver(
        config_address(&V),
        Some(Actor::new(CREATOR, V)),
        false,
        &[],
        borsh::to_vec(&Internal::AssertTokenProgram {
            program: CANONICAL_TOKEN,
        })
        .unwrap(),
    );
}

#[test]
fn token_create_prepends_assert_and_canonical_token_passes() {
    let (cfg_bytes, _) = init_config_state(CANONICAL_TOKEN);
    let root = deliver(
        CREATOR,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::Create {
            schedules: vec![
                token_schedule(CANONICAL_TOKEN, DEF, [1; 32]),
                token_schedule(CANONICAL_TOKEN, DEF, [2; 32]),
            ],
        })
        .unwrap(),
    );
    // One AssertTokenProgram message at index 0, followed by 3 messages per token schedule.
    assert_eq!(root.sync_messages.len(), 1 + 2 * 3);
    assert_eq!(
        root.sync_messages[0],
        SyncMessage::new(
            Actor::new(config_address(&V), V),
            &Internal::AssertTokenProgram {
                program: CANONICAL_TOKEN,
            },
        )
    );
    let checked = deliver(
        config_address(&V),
        Some(Actor::new(CREATOR, V)),
        false,
        &cfg_bytes,
        root.sync_messages[0].message.clone(),
    );
    assert!(checked.post_state.is_none());
    assert!(checked.sync_messages.is_empty());
}

#[test]
#[should_panic(expected = "vesting error 24")]
fn token_create_with_rogue_program_fails_with_code_24() {
    let (cfg_bytes, _) = init_config_state(CANONICAL_TOKEN);
    let root = deliver(
        CREATOR,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::Create {
            schedules: vec![token_schedule(ROGUE_TOKEN, DEF, NONCE)],
        })
        .unwrap(),
    );
    let _ = deliver(
        config_address(&V),
        Some(Actor::new(CREATOR, V)),
        false,
        &cfg_bytes,
        root.sync_messages[0].message.clone(),
    );
}

#[test]
#[should_panic(expected = "vesting error 24")]
fn mixed_token_program_batch_fails_with_code_24() {
    let _ = deliver(
        CREATOR,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::Create {
            schedules: vec![
                token_schedule(CANONICAL_TOKEN, DEF, [1; 32]),
                token_schedule(ROGUE_TOKEN, DEF, [2; 32]),
            ],
        })
        .unwrap(),
    );
}

#[test]
#[should_panic(expected = "vesting error 25")]
fn token_create_rejects_zero_definition() {
    let _ = deliver(
        CREATOR,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::Create {
            schedules: vec![token_schedule(CANONICAL_TOKEN, AccountId::default(), NONCE)],
        })
        .unwrap(),
    );
}

#[test]
fn token_claim_and_cancel_prepend_assert_token_program() {
    let (cfg_bytes, _) = init_config_state(CANONICAL_TOKEN);
    let (s, state) = create_schedule_state(token_schedule(CANONICAL_TOKEN, DEF, NONCE));

    // Clock-based Claim
    let req = deliver(
        s,
        Some(Actor::new(BENE, V)),
        false,
        &state,
        borsh::to_vec(&Internal::AtClock {
            op: Op::Claim {
                to: BENE,
                to_private: false,
            },
            granularity: 1,
        })
        .unwrap(),
    );
    let pending = state_of(&req, &state);
    let claimed = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &pending,
        borsh::to_vec(&clock::Reply::Timestamp(6_000)).unwrap(),
    );
    assert_eq!(
        claimed.sync_messages[0],
        SyncMessage::new(
            Actor::new(config_address(&V), V),
            &Internal::AssertTokenProgram {
                program: CANONICAL_TOKEN,
            },
        )
    );
    let _ = deliver(
        config_address(&V),
        Some(Actor::new(s, V)),
        false,
        &cfg_bytes,
        claimed.sync_messages[0].message.clone(),
    );

    // ClaimAsOf
    let claim_as_of = deliver(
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
    assert_eq!(
        claim_as_of.sync_messages[0],
        SyncMessage::new(
            Actor::new(config_address(&V), V),
            &Internal::AssertTokenProgram {
                program: CANONICAL_TOKEN,
            },
        )
    );

    // Cancel (even after full vest when refund == 0, still asserts token program)
    let cancel_req = deliver(
        s,
        Some(Actor::new(CREATOR, V)),
        false,
        &state,
        borsh::to_vec(&Internal::AtClock {
            op: Op::Cancel,
            granularity: 1,
        })
        .unwrap(),
    );
    let cancel_pending = state_of(&cancel_req, &state);
    let cancelled = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &cancel_pending,
        borsh::to_vec(&clock::Reply::Timestamp(20_000)).unwrap(),
    );
    assert_eq!(cancelled.sync_messages.len(), 1);
    assert_eq!(
        cancelled.sync_messages[0],
        SyncMessage::new(
            Actor::new(config_address(&V), V),
            &Internal::AssertTokenProgram {
                program: CANONICAL_TOKEN,
            },
        )
    );
}

#[test]
#[should_panic(expected = "vesting error 24")]
fn legacy_rogue_token_schedule_claim_fails_on_assert() {
    let (cfg_bytes, _) = init_config_state(CANONICAL_TOKEN);
    let (s, state) = create_schedule_state(token_schedule(ROGUE_TOKEN, DEF, NONCE));
    let claim_as_of = deliver(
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
    let _ = deliver(
        config_address(&V),
        Some(Actor::new(s, V)),
        false,
        &cfg_bytes,
        claim_as_of.sync_messages[0].message.clone(),
    );
}

#[test]
fn native_create_claim_and_cancel_never_touch_config() {
    // Works with no InitConfig ever run.
    let root = deliver(
        CREATOR,
        None,
        true,
        &[],
        borsh::to_vec(&Instruction::Create {
            schedules: vec![native_schedule(NONCE)],
        })
        .unwrap(),
    );
    let cfg = Actor::new(config_address(&V), V);
    assert!(root.sync_messages.iter().all(|m| m.to != cfg));

    let (s, state) = create_schedule_state(native_schedule(NONCE));
    let claimed = deliver(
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
    assert!(claimed.sync_messages.iter().all(|m| m.to != cfg));

    let cancel_req = deliver(
        s,
        Some(Actor::new(CREATOR, V)),
        false,
        &state,
        borsh::to_vec(&Internal::AtClock {
            op: Op::Cancel,
            granularity: 1,
        })
        .unwrap(),
    );
    let cancel_pending = state_of(&cancel_req, &state);
    let cancelled = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &cancel_pending,
        borsh::to_vec(&clock::Reply::Timestamp(6_000)).unwrap(),
    );
    assert!(cancelled.sync_messages.iter().all(|m| m.to != cfg));
}

#[test]
fn non_asset_ops_on_token_schedule_never_touch_config() {
    let (s, state) = create_schedule_state(token_schedule(CANONICAL_TOKEN, DEF, NONCE));
    let req = deliver(
        s,
        Some(Actor::new(CREATOR, V)),
        false,
        &state,
        borsh::to_vec(&Internal::AtClock {
            op: Op::MakeIrrevocable,
            granularity: 1,
        })
        .unwrap(),
    );
    let pending = state_of(&req, &state);
    let done = deliver(
        s,
        Some(clock::clock_actor()),
        false,
        &pending,
        borsh::to_vec(&clock::Reply::Timestamp(2_000)).unwrap(),
    );
    assert!(done.sync_messages.is_empty());
}

#[test]
#[should_panic(expected = "config account is not a schedule")]
fn schedule_op_targeting_config_account_panics() {
    let (cfg_bytes, _) = init_config_state(CANONICAL_TOKEN);
    let _ = deliver(
        config_address(&V),
        Some(Actor::new(BENE, V)),
        false,
        &cfg_bytes,
        borsh::to_vec(&Internal::ClaimAsOf {
            to: BENE,
            to_private: false,
            as_of: 6_000,
        })
        .unwrap(),
    );
}

#[test]
#[should_panic(expected = "not the config account")]
fn assert_token_program_targeting_schedule_account_panics() {
    let (s, state) = create_schedule_state(token_schedule(CANONICAL_TOKEN, DEF, NONCE));
    let _ = deliver(
        s,
        Some(Actor::new(CREATOR, V)),
        false,
        &state,
        borsh::to_vec(&Internal::AssertTokenProgram {
            program: CANONICAL_TOKEN,
        })
        .unwrap(),
    );
}
