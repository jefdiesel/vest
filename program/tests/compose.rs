//! Program-level composition tests for `vesting-program` (RFP-017 launchpad/caller hook).
//!
//! Proves directly against `vesting_program::handle` (with zero edits to `program/src` or
//! `program/Cargo.toml`):
//! 1. A chained `Instruction::Create` sent by another program `L` (`input.from = Some((X, L))`)
//!    succeeds when the signed public payer `X` lent grants over `(X, V)` and `(X, native)` /
//!    `(X, T)` — Vest creates the schedules and beneficiaries then claim.
//! 2. A chained `Instruction::Create` where a caller program's own PDA `P = PDA(L, seed_P)`
//!    carries only the seed grant over `(P, V)` passes `on_instruction`'s `input.is_authorized()`,
//!    but Vest's `.with_lent_grant(input)` escrow pull to `(P, native)` / `(P, T)` emits empty
//!    `grants` so the downstream transfer refuses it.

use std::collections::BTreeSet;

use borsh::BorshDeserialize;
use lee_core::{
    account::{AccountId, Actor, ActorState},
    program::{PdaSeed, ReceiveInput, SyncMessage},
};
use vesting_core::ScheduleKind;
use vesting_program::{
    clock, config_address, handle, schedule_address, Asset, ConfigState, Instruction, NewSchedule,
    ScheduleState, CONFIG_STATE_TAG, CONFIG_VERSION,
};

const LAUNCHPAD: AccountId = AccountId::new([0x4C; 32]);
const V: AccountId = AccountId::new([0xAA; 32]);
const TOKEN_PROG: AccountId = AccountId::new([0xBB; 32]);
const TOKEN_DEF: AccountId = AccountId::new([0xDD; 32]);
const PAYER: AccountId = AccountId::new([0x01; 32]);
const BENE_1: AccountId = AccountId::new([0x21; 32]);
const BENE_2: AccountId = AccountId::new([0x22; 32]);

#[test]
fn chained_create_from_other_program_with_lent_payer_grants_succeeds_and_beneficiaries_claim() {
    let schedules = vec![
        NewSchedule {
            nonce: [0x11; 32],
            beneficiary: BENE_1,
            asset: Asset::Token {
                program: TOKEN_PROG,
                definition: TOKEN_DEF,
            },
            total: 10_000,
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
        NewSchedule {
            nonce: [0x22; 32],
            beneficiary: BENE_2,
            asset: Asset::Token {
                program: TOKEN_PROG,
                definition: TOKEN_DEF,
            },
            total: 20_000,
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

    // Another program `LAUNCHPAD` forwards `Instruction::Create` to `(PAYER, V)` with lent grants.
    let resp = handle(&ReceiveInput {
        receiver: Actor::new(PAYER, V),
        from: Some(Actor::new(PAYER, LAUNCHPAD)),
        grants: BTreeSet::from([Actor::new(PAYER, V), Actor::new(PAYER, TOKEN_PROG)]),
        pre_state: ActorState::from(Vec::new()),
        message: borsh::to_vec(&Instruction::Create {
            schedules: schedules.clone(),
        })
        .unwrap(),
    });

    // 1 AssertTokenProgram + 2 * (Internal::Create + InitializeHolding + Transfer) = 7 sync msgs.
    assert_eq!(resp.sync_messages.len(), 7);
    assert_eq!(resp.sync_messages[0].to, Actor::new(config_address(&V), V));

    // Verify canonical config assertion passes.
    let cfg = ConfigState {
        tag: CONFIG_STATE_TAG,
        version: CONFIG_VERSION,
        token_program: TOKEN_PROG,
    };
    let cfg_resp = handle(&ReceiveInput {
        receiver: Actor::new(config_address(&V), V),
        from: Some(Actor::new(PAYER, V)),
        grants: BTreeSet::new(),
        pre_state: ActorState::from(borsh::to_vec(&cfg).unwrap()),
        message: resp.sync_messages[0].message.clone(),
    });
    assert!(cfg_resp.post_state.is_none());

    // Both token escrow transfers from `(PAYER, TOKEN_PROG)` carry the lent grant over `(PAYER, TOKEN_PROG)`.
    for idx in [3usize, 6usize] {
        let xfer = &resp.sync_messages[idx];
        assert_eq!(xfer.to, Actor::new(PAYER, TOKEN_PROG));
        assert_eq!(
            xfer.grants,
            BTreeSet::from([Actor::new(PAYER, TOKEN_PROG)]),
            "escrow pull at sync_messages[{idx}] must carry the lent grant"
        );
    }

    // Complete Internal::Create + clock reply for both schedules and verify both beneficiaries claim.
    for (msg_idx, (nonce, bene, expected_claim)) in [
        (1usize, ([0x11; 32], BENE_1, 5_000u128)),
        (4usize, ([0x22; 32], BENE_2, 10_000u128)),
    ] {
        let s = schedule_address(&V, &PAYER, &nonce);
        assert_eq!(resp.sync_messages[msg_idx].to, Actor::new(s, V));

        let pending_resp = handle(&ReceiveInput {
            receiver: Actor::new(s, V),
            from: Some(Actor::new(PAYER, V)),
            grants: BTreeSet::from([Actor::new(s, V)]),
            pre_state: ActorState::from(Vec::new()),
            message: resp.sync_messages[msg_idx].message.clone(),
        });
        let pending_state = pending_resp.post_state.unwrap().into_inner();

        let created_resp = handle(&ReceiveInput {
            receiver: Actor::new(s, V),
            from: Some(clock::clock_actor()),
            grants: BTreeSet::new(),
            pre_state: ActorState::from(pending_state),
            message: borsh::to_vec(&clock::Reply::Timestamp(1_000)).unwrap(),
        });
        let created_state = created_resp.post_state.unwrap().into_inner();

        // Beneficiary claims 50% at t = 6,000.
        let claim_root = handle(&ReceiveInput {
            receiver: Actor::new(bene, V),
            from: None,
            grants: BTreeSet::from([Actor::new(bene, V)]),
            pre_state: ActorState::from(Vec::new()),
            message: borsh::to_vec(&Instruction::ClaimAsOf {
                schedule: s,
                to: bene,
                to_private: false,
                as_of: 6_000,
            })
            .unwrap(),
        });
        let claim_check = handle(&ReceiveInput {
            receiver: Actor::new(s, V),
            from: Some(Actor::new(bene, V)),
            grants: BTreeSet::new(),
            pre_state: ActorState::from(created_state),
            message: claim_root.sync_messages[0].message.clone(),
        });
        assert_eq!(claim_check.sync_messages.len(), 2);
        assert_eq!(
            claim_check.sync_messages[0].to,
            Actor::new(config_address(&V), V)
        );
        assert_eq!(
            claim_check.sync_messages[1].to,
            Actor::new(bene, TOKEN_PROG)
        );
        let pending_check_state = claim_check.post_state.unwrap().into_inner();
        let holding_bytes = token_core::TokenState::Holding(token_core::TokenHolding {
            definition_id: TOKEN_DEF,
            balance: 0,
        })
        .encode();
        let claim_exec = handle(&ReceiveInput {
            receiver: Actor::new(s, V),
            from: Some(Actor::new(bene, TOKEN_PROG)),
            grants: BTreeSet::new(),
            pre_state: ActorState::from(pending_check_state),
            message: borsh::to_vec(&lee_core::program::StateReply {
                state: ActorState::from(holding_bytes),
            })
            .unwrap(),
        });
        let after = ScheduleState::try_from_slice(&claim_exec.post_state.unwrap().into_inner())
            .unwrap()
            .schedule
            .unwrap();
        assert_eq!(after.claimed, expected_claim);
    }
}

#[test]
fn chained_create_from_pda_vault_without_escrow_grant_emits_unauthorized_transfer() {
    let vault_seed = PdaSeed::new([0x77; 32]);
    let vault = AccountId::for_public_pda(&LAUNCHPAD, &vault_seed);

    // A PDA seed grant on a message addressed to `(vault, V)` grants ONLY `(vault, V)`, not
    // `(vault, TOKEN_PROG)` or `(vault, native)`.
    let seed_only_grants = BTreeSet::from([Actor::new(vault, V)]);

    // Token schedule: on_instruction passes `is_authorized()`, but Transfer to `(vault, TOKEN_PROG)`
    // carries EMPTY grants (which `token_program::transfer` rejects with "sender holding must
    // authorize the transfer").
    let tok_resp = handle(&ReceiveInput {
        receiver: Actor::new(vault, V),
        from: Some(Actor::new(PAYER, LAUNCHPAD)),
        grants: seed_only_grants.clone(),
        pre_state: ActorState::from(Vec::new()),
        message: borsh::to_vec(&Instruction::Create {
            schedules: vec![NewSchedule {
                nonce: [0x33; 32],
                beneficiary: BENE_1,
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
        })
        .unwrap(),
    });
    let tok_xfer: &SyncMessage = &tok_resp.sync_messages[3];
    assert_eq!(tok_xfer.to, Actor::new(vault, TOKEN_PROG));
    assert!(
        tok_xfer.grants.is_empty(),
        "without a grant over (vault, TOKEN_PROG) in input.grants, .with_lent_grant attaches nothing"
    );

    // Native schedule: Transfer to `(vault, native)` likewise carries EMPTY grants.
    let nat_resp = handle(&ReceiveInput {
        receiver: Actor::new(vault, V),
        from: Some(Actor::new(PAYER, LAUNCHPAD)),
        grants: seed_only_grants,
        pre_state: ActorState::from(Vec::new()),
        message: borsh::to_vec(&Instruction::Create {
            schedules: vec![NewSchedule {
                nonce: [0x44; 32],
                beneficiary: BENE_1,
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
        })
        .unwrap(),
    });
    let nat_xfer: &SyncMessage = &nat_resp.sync_messages[1];
    assert_eq!(nat_xfer.to, Actor::native_balance(vault));
    assert!(
        nat_xfer.grants.is_empty(),
        "without a grant over (vault, native) in input.grants, .with_lent_grant attaches nothing"
    );
}

/// V-15 #9: documents V-03 at program level — a calling program `LAUNCHPAD` that holds a lent
/// grant over `(BENE_1, V)` can forward instructions other than `Create` (such as `ClaimAsOf` to
/// an attacker-chosen destination), because Vest authorizes any instruction carrying a grant over
/// the receiving actor `(X, V)`.
#[test]
fn v15_chained_call_from_other_program_forwarding_claim_as_of_documents_v03() {
    let schedule = schedule_address(&V, &PAYER, &[0x55; 32]);
    let attacker_dest = AccountId::new([0xEE; 32]);

    let resp = handle(&ReceiveInput {
        receiver: Actor::new(BENE_1, V),
        from: Some(Actor::new(BENE_1, LAUNCHPAD)),
        grants: BTreeSet::from([Actor::new(BENE_1, V)]),
        pre_state: ActorState::from(Vec::new()),
        message: borsh::to_vec(&Instruction::ClaimAsOf {
            schedule,
            to: attacker_dest,
            to_private: false,
            as_of: 6_000,
        })
        .unwrap(),
    });

    assert_eq!(resp.sync_messages.len(), 1);
    assert_eq!(resp.sync_messages[0].to, Actor::new(schedule, V));
    let forwarded: vesting_program::Internal =
        borsh::from_slice(&resp.sync_messages[0].message).expect("decode Internal");
    assert_eq!(
        forwarded,
        vesting_program::Internal::ClaimAsOf {
            to: attacker_dest,
            to_private: false,
            as_of: 6_000,
        }
    );
}
