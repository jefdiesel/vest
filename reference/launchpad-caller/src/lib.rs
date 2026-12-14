//! Reference LEZ v0.4.1 launchpad caller program (RFP-016 / RFP-017 composition example).
//!
//! This crate is **not** part of Vest's guest image. It shows how a launchpad or investor
//! allocation program composes with the deployed Vest program (`Ag79c…`) in a single atomic
//! transaction:
//!
//! 1. **Works today (signed public allocator/operator account `X`):**
//!    The launchpad operator (or investor-allocation wallet) `X` signs a root transaction to
//!    `(X, L)` that also authorizes `(X, V)` and `(X, native)` / `(X, T)`. [`handle`] optionally
//!    collects the launchpad's own broker fee (Vest itself charges zero protocol fee and has no
//!    fee switch) and forwards `vesting_program::Instruction::Create { schedules }` to `(X, V)`
//!    with the lent grants over `(X, V)` and `(X, native)` / `(X, T)`.
//!
//! 2. **Not possible yet on the deployed program (PDA vault `P = for_public_pda(L, seed_P)`):**
//!    [`build_pda_vault_create_attempt`] constructs the `SyncMessage` a launchpad would send if
//!    it tried to fund Vest schedules directly from its own PDA vault `P`. Under LEZ v0.4.1's
//!    explicit-grant model, `.with_pda_seeds([seed_P])` authorizes only the addressed actor
//!    `(P, V)`, so Vest's downstream `.with_lent_grant(input)` escrow pull from `(P, native)` /
//!    `(P, T)` carries no grant and reverts. See `docs/INTEGRATING.md` ("Not possible yet").

use std::collections::BTreeSet;

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{
    account::{AccountId, Actor},
    native_token,
    program::{PdaSeed, ReceiveInput, Response, SyncMessage},
};
use vesting_core::{ScheduleKind, MAX_BATCH};
use vesting_program::{Asset, Instruction, NewSchedule, Sponsor};

/// Maximum token schedules per Vest `Create` transaction under LEZ v0.4.1's 10M-cycle cap
/// (matches `vesting_sdk::MAX_TOKEN_BATCH`).
pub const MAX_TOKEN_BATCH: usize = 60;

/// One buyer's vesting allocation inside [`LaunchpadMessage::AllocateAndVest`].
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct BuyerAllocation {
    pub nonce: [u8; 32],
    pub beneficiary: AccountId,
    pub amount: u128,
    pub kind: ScheduleKind,
    pub cancelable: Option<bool>,
    pub transferable: Option<bool>,
    pub cancel_authority: Option<AccountId>,
    pub milestone_authority: Option<AccountId>,
    pub sponsor: Option<Sponsor>,
}

/// Optional integrator broker fee collected by the launchpad itself in the same transaction.
/// Vest charges zero protocol fee and has no fee switch; any broker fee belongs to the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct BrokerFee {
    pub recipient: AccountId,
    pub amount: u128,
}

/// Root message sent to the launchpad allocator's actor `(X, L)`.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum LaunchpadMessage {
    /// Distribute an allocation across `buyers` by creating Vest schedules in one transaction,
    /// optionally routing a launchpad broker fee to `broker_fee.recipient`.
    AllocateAndVest {
        vesting_program: AccountId,
        asset: Asset,
        broker_fee: Option<BrokerFee>,
        buyers: Vec<BuyerAllocation>,
    },
}

/// Launchpad program entry point: validates the allocation, optionally takes the launchpad's own
/// broker fee, and chains `vesting_program::Instruction::Create` to `(X, vesting_program)` using
/// the signed allocator `X`'s lent grants.
pub fn handle(input: &ReceiveInput) -> Response {
    assert!(
        input.is_authorized(),
        "launchpad: {} did not authorize this allocation",
        input.receiver.account_id
    );
    let allocator = input.receiver.account_id;
    match borsh::from_slice::<LaunchpadMessage>(&input.message).expect("launchpad: invalid message")
    {
        LaunchpadMessage::AllocateAndVest {
            vesting_program,
            asset,
            broker_fee,
            buyers,
        } => {
            assert!(!buyers.is_empty(), "launchpad: buyers list is empty");
            let cap = match asset {
                Asset::Native => MAX_BATCH,
                Asset::Token { .. } => MAX_TOKEN_BATCH,
            };
            assert!(
                buyers.len() <= cap,
                "launchpad: {} buyers exceeds Vest batch cap of {}",
                buyers.len(),
                cap
            );

            let mut response = Response::keep_state();

            // 1. Optional integrator broker fee (Vest itself charges 0 protocol fee).
            if let Some(fee) = broker_fee {
                if fee.amount > 0 {
                    let fee_msg = match asset {
                        Asset::Native => SyncMessage::new(
                            Actor::native_balance(allocator),
                            &native_token::Message::Transfer {
                                to: fee.recipient,
                                amount: fee.amount,
                            },
                        )
                        .with_lent_grant(input),
                        Asset::Token { program, .. } => SyncMessage::new(
                            Actor::new(allocator, program),
                            &token_core::Message::Transfer {
                                to: fee.recipient,
                                amount: fee.amount,
                            },
                        )
                        .with_lent_grant(input),
                    };
                    response = response.send(fee_msg);
                }
            }

            // 2. Build Vest's Instruction::Create for all N buyers.
            let mut has_sponsor = false;
            let schedules: Vec<NewSchedule> = buyers
                .into_iter()
                .map(|b| {
                    if b.sponsor.is_some() {
                        has_sponsor = true;
                    }
                    NewSchedule {
                        nonce: b.nonce,
                        beneficiary: b.beneficiary,
                        asset,
                        total: b.amount,
                        kind: b.kind,
                        cancelable: b.cancelable,
                        transferable: b.transferable,
                        cancel_authority: b.cancel_authority,
                        milestone_authority: b.milestone_authority,
                        sponsor: b.sponsor,
                    }
                })
                .collect();

            // 3. Forward only the explicit grants Vest needs over `allocator`.
            let mut needed = BTreeSet::new();
            needed.insert(Actor::new(allocator, vesting_program));
            match asset {
                Asset::Native => {
                    needed.insert(Actor::native_balance(allocator));
                }
                Asset::Token { program, .. } => {
                    needed.insert(Actor::new(allocator, program));
                    if has_sponsor {
                        needed.insert(Actor::native_balance(allocator));
                    }
                }
            }
            for actor in &needed {
                assert!(
                    input.grants.contains(actor),
                    "launchpad: missing grant over ({}, {}) for Vest Create",
                    actor.account_id,
                    actor.program_account_id
                );
            }

            let create_msg = SyncMessage::new(
                Actor::new(allocator, vesting_program),
                &Instruction::Create { schedules },
            )
            .with_grants(needed);

            response.send(create_msg)
        }
    }
}

/// Demonstrates the PDA-vault call that a launchpad *would* like to send when its own PDA account
/// `vault = for_public_pda(launchpad_program, vault_seed)` holds the pool tokens.
///
/// Under LEZ v0.4.1's explicit-grant model, `.with_pda_seeds([vault_seed])` authorizes only the
/// addressed actor `(vault, vesting_program)` — NOT `(vault, token_program)` or `(vault, native)`
/// — so Vest's deployed `Instruction::Create` fails when pulling escrow via
/// `.with_lent_grant(input)`. Tested in `tests/vesting_compose.rs`.
pub fn build_pda_vault_create_attempt(
    launchpad_program: AccountId,
    vault_seed: PdaSeed,
    vesting_program: AccountId,
    schedules: Vec<NewSchedule>,
) -> SyncMessage {
    let vault = AccountId::for_public_pda(&launchpad_program, &vault_seed);
    SyncMessage::new(
        Actor::new(vault, vesting_program),
        &Instruction::Create { schedules },
    )
    .with_pda_seeds([vault_seed])
}
