//! Helpers for composing with Vest (`Instruction::Create`) from a launchpad (RFP-016),
//! investor-allocation flow, or another LEZ v0.4.1 program.
//!
//! ## What works on the deployed Vest program today (safe patterns first)
//!
//! 1. **Recommended — Launchpad's own allocator account (`Instruction::Create` direct):** A
//!    dedicated public account `A` controlled by the launchpad (holding only the batch funds and
//!    no unrelated Vest beneficiary or authority roles) sends `Instruction::Create { schedules }`
//!    directly to `(A, V)`.
//! 2. **Advanced — Chained call from an immutable LEZ program `L` using the launchpad's own
//!    dedicated allocator account `A`:** `A` signs a root transaction to `(A, L)` that also
//!    authorizes `(A, V)` and `(A, native)` / `(A, T)`. `L` runs its own logic (including any
//!    optional integrator broker fee) and forwards `Instruction::Create { schedules }` to `(A, V)`
//!    with those lent grants (`build_chained_create_sync_message`).
//!
//! **Authority warning (V-03):** signing for `(X, V)` under another program `L`'s root gives `L`
//! full Vest authority as `X` for that transaction (`ClaimAsOf`, `Cancel`, `TransferBeneficiary`,
//! `MakeIrrevocable`, `SignalMilestone`) and `(X, native)` / `(X, T)` lets `L` spend `X`'s full
//! balance. Never ask end-users for a grant over `(user, V)`; always use the launchpad's own
//! dedicated allocator account `A` and deploy `L` immutable.
//!
//! ## What is NOT possible yet without changing the deployed program
//!
//! A caller program's own PDA vault `P = for_public_pda(L, seed_P)` (which has no signing key)
//! cannot act as payer/creator of `Instruction::Create` on the deployed program: under LEZ
//! v0.4.1's explicit-grant model, a seed grant on a message to `(P, V)` authorizes only `(P, V)`,
//! not `(P, T)` or `(P, native)`, so Vest's `.with_lent_grant(input)` escrow pull fails. See
//! `docs/INTEGRATING.md` ("Not possible yet") for the full trace and the smallest append-only
//! program change that would enable PDA-funded creates.
//!
//! ## Fixed-account (ATA) and token-holding rules
//!
//! - **One token per public account:** each public token holding holds at most one token
//!   definition (`FWX7CE…`).
//! - **Paying side (`Create`):** the creator `X` must fund token schedules from an **ordinary**
//!   public account holding that token (`(X, T)`), **not** from a fixed Associated Token Account
//!   (ATA), because an ATA is a PDA of the ATA program with no signing key.
//! - **Receiving side (`Claim`):** beneficiaries do not need a token holding at creation time;
//!   when they claim publicly, Vest routes to an existing holding or sets up their deterministic
//!   fixed account (ATA) once.
//! - **Protocol fee:** Vest charges **zero protocol fee** and has no fee switch. Integrators that
//!   want a broker fee charge it in their own program or wallet flow.

use std::collections::BTreeSet;

use borsh::{BorshDeserialize, BorshSerialize};
use vesting_core::{AccountId, Amount, ScheduleKind};

use crate::{SdkError, MAX_NATIVE_BATCH, MAX_TOKEN_BATCH};

/// Asset escrowed by a composed schedule. Mirrors `vesting_program::Asset` byte-for-byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum ComposeAsset {
    /// Native LEZ (`NATIVE_TOKEN_PROGRAM_ID`).
    Native,
    /// A fungible token on the canonical LEZ v0.4 token program pinned in Vest's `(C, V)` config.
    Token {
        program: AccountId,
        definition: AccountId,
    },
}

/// Optional native LEZ fee sponsorship for private claims of a token schedule.
/// Mirrors `vesting_program::Sponsor` byte-for-byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ComposeSponsor {
    /// Native LEZ deposited by the creator into `(S, native)` at creation.
    pub deposit: Amount,
    /// Native LEZ paid to the claimant's one-time alias on each private token claim.
    pub per_claim: Amount,
}

/// One schedule entry inside `Instruction::Create { schedules }`.
/// Mirrors `vesting_program::NewSchedule` byte-for-byte.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ComposeSchedule {
    pub nonce: [u8; 32],
    pub beneficiary: AccountId,
    pub asset: ComposeAsset,
    pub total: Amount,
    pub kind: ScheduleKind,
    /// `None` defaults to `true` (cancelable).
    pub cancelable: Option<bool>,
    /// `None` defaults to `false` (non-transferable).
    pub transferable: Option<bool>,
    /// `None` defaults to the creator account.
    pub cancel_authority: Option<AccountId>,
    /// `None` defaults to the creator account.
    pub milestone_authority: Option<AccountId>,
    /// Token schedules only; must be `None` for `ComposeAsset::Native`.
    pub sponsor: Option<ComposeSponsor>,
}

/// One `(account, program)` actor entry that a transaction calling Vest `Create` must declare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorEntry {
    pub account: AccountId,
    pub program: AccountId,
    /// `true` when the transaction's creator/payer must sign/authorize this actor.
    pub signs: bool,
    /// Human-readable role of this actor in the transaction.
    pub role: &'static str,
}

/// Complete, ready-to-wire `Instruction::Create` payload and deduplicated actor list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateCallPlan {
    /// Target actor `(creator, vesting_program)` that receives `message`.
    pub target: ActorEntry,
    /// Exact Borsh-encoded `vesting_program::Instruction::Create { schedules }` bytes.
    pub message: Vec<u8>,
    /// Deduplicated ordered list of `(account, program)` actors the transaction must declare.
    pub accounts: Vec<ActorEntry>,
    /// Deployed program ids that must be present in the transaction's `ProgramCatalog`.
    pub programs: Vec<AccountId>,
    /// Derived on-chain schedule PDA addresses, in the same order as `schedules`.
    pub schedule_addresses: Vec<AccountId>,
}

/// Chain-level program and PDA addresses needed to assemble a [`CreateCallPlan`] without
/// depending on `lee_core`. Under `--features lez`, [`build_create_plan`] computes these
/// automatically from `vesting_program`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreateAddresses {
    pub vesting_program: AccountId,
    pub config_account: AccountId,
    pub native_token_program: AccountId,
    pub clock_account: AccountId,
    pub clock_program: AccountId,
}

/// Borsh tag of `vesting_program::Instruction::Create`.
pub const CREATE_INSTRUCTION_TAG: u8 = 0;
/// Borsh tag of `vesting_program::Instruction::TopUpFloat`.
pub const TOP_UP_FLOAT_INSTRUCTION_TAG: u8 = 8;
/// Borsh tag of `vesting_program::Instruction::WithdrawFloat`.
pub const WITHDRAW_FLOAT_INSTRUCTION_TAG: u8 = 9;

/// Complete, ready-to-wire `Instruction::TopUpFloat` or `Instruction::WithdrawFloat` payload and
/// deduplicated actor list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloatCallPlan {
    /// Target actor `(caller, vesting_program)` that receives `message`.
    pub target: ActorEntry,
    /// Exact Borsh-encoded instruction bytes.
    pub message: Vec<u8>,
    /// Deduplicated ordered list of `(account, program)` actors the transaction must declare.
    pub accounts: Vec<ActorEntry>,
    /// Deployed program ids that must be present in the transaction's `ProgramCatalog`.
    pub programs: Vec<AccountId>,
}

/// Encode `Instruction::TopUpFloat { schedule, amount }` as exact Borsh bytes matching
/// `vesting_program::Instruction::TopUpFloat`. Refuses `amount == 0`.
pub fn encode_top_up_float_message(
    schedule: AccountId,
    amount: Amount,
) -> Result<Vec<u8>, SdkError> {
    if amount == 0 {
        return Err(SdkError::Core(vesting_core::VestingError::ZeroFloatAmount));
    }
    #[derive(BorshSerialize)]
    struct WireTopUpFloat {
        tag: u8,
        schedule: AccountId,
        amount: Amount,
    }
    borsh::to_vec(&WireTopUpFloat {
        tag: TOP_UP_FLOAT_INSTRUCTION_TAG,
        schedule,
        amount,
    })
    .map_err(|e| SdkError::Backend(format!("borsh encode failed: {e}")))
}

/// Encode `Instruction::WithdrawFloat { schedule }` as exact Borsh bytes matching
/// `vesting_program::Instruction::WithdrawFloat`.
pub fn encode_withdraw_float_message(schedule: AccountId) -> Result<Vec<u8>, SdkError> {
    #[derive(BorshSerialize)]
    struct WireWithdrawFloat {
        tag: u8,
        schedule: AccountId,
    }
    borsh::to_vec(&WireWithdrawFloat {
        tag: WITHDRAW_FLOAT_INSTRUCTION_TAG,
        schedule,
    })
    .map_err(|e| SdkError::Backend(format!("borsh encode failed: {e}")))
}

/// Build a [`FloatCallPlan`] for `Instruction::TopUpFloat` given explicit chain addresses.
pub fn build_top_up_float_plan_with_addresses(
    addrs: CreateAddresses,
    payer: AccountId,
    schedule: AccountId,
    amount: Amount,
) -> Result<FloatCallPlan, SdkError> {
    if schedule == addrs.config_account {
        return Err(SdkError::Backend("config account is not a schedule".into()));
    }
    let message = encode_top_up_float_message(schedule, amount)?;
    let target = ActorEntry {
        account: payer,
        program: addrs.vesting_program,
        signs: true,
        role: "payer vesting actor (X, V)",
    };
    let mut accounts = vec![target.clone()];
    push_unique_actor(
        &mut accounts,
        ActorEntry {
            account: payer,
            program: addrs.native_token_program,
            signs: true,
            role: "payer native LEZ balance (X, native)",
        },
    );
    push_unique_actor(
        &mut accounts,
        ActorEntry {
            account: schedule,
            program: addrs.vesting_program,
            signs: false,
            role: "schedule state PDA (S, V)",
        },
    );
    push_unique_actor(
        &mut accounts,
        ActorEntry {
            account: schedule,
            program: addrs.native_token_program,
            signs: false,
            role: "schedule native fee float (S, native)",
        },
    );
    push_unique_actor(
        &mut accounts,
        ActorEntry {
            account: addrs.clock_account,
            program: addrs.clock_program,
            signs: false,
            role: "LEZ clock actor",
        },
    );
    Ok(FloatCallPlan {
        target,
        message,
        accounts,
        programs: vec![addrs.vesting_program],
    })
}

/// Build a [`FloatCallPlan`] for `Instruction::WithdrawFloat` given explicit chain addresses.
pub fn build_withdraw_float_plan_with_addresses(
    addrs: CreateAddresses,
    creator: AccountId,
    schedule: AccountId,
) -> Result<FloatCallPlan, SdkError> {
    if schedule == addrs.config_account {
        return Err(SdkError::Backend("config account is not a schedule".into()));
    }
    let message = encode_withdraw_float_message(schedule)?;
    let target = ActorEntry {
        account: creator,
        program: addrs.vesting_program,
        signs: true,
        role: "creator vesting actor (creator, V)",
    };
    let mut accounts = vec![target.clone()];
    push_unique_actor(
        &mut accounts,
        ActorEntry {
            account: schedule,
            program: addrs.vesting_program,
            signs: false,
            role: "schedule state PDA (S, V)",
        },
    );
    push_unique_actor(
        &mut accounts,
        ActorEntry {
            account: schedule,
            program: addrs.native_token_program,
            signs: false,
            role: "schedule native fee float (S, native)",
        },
    );
    push_unique_actor(
        &mut accounts,
        ActorEntry {
            account: creator,
            program: addrs.native_token_program,
            signs: false,
            role: "creator native LEZ balance (creator, native)",
        },
    );
    push_unique_actor(
        &mut accounts,
        ActorEntry {
            account: addrs.clock_account,
            program: addrs.clock_program,
            signs: false,
            role: "LEZ clock actor",
        },
    );
    Ok(FloatCallPlan {
        target,
        message,
        accounts,
        programs: vec![addrs.vesting_program],
    })
}

/// Validate a batch of composed schedules against Vest's on-chain and cycle-cap rules before
/// encoding or submitting anything.
///
/// Checks:
/// - non-empty batch;
/// - client-side native ceiling `MAX_NATIVE_BATCH` (120) and token ceiling `MAX_TOKEN_BATCH` (60)
///   (the on-chain bound `vesting_core::MAX_BATCH` stays 140);
/// - non-zero token definition id;
/// - single token program across the batch (no mixing token programs);
/// - no `sponsor` on native schedules;
/// - distinct nonces across the batch (prevents PDA collisions).
pub fn validate_create_batch(schedules: &[ComposeSchedule]) -> Result<(), SdkError> {
    if schedules.is_empty() {
        return Err(SdkError::Backend("vesting create batch is empty".into()));
    }
    let has_token = schedules
        .iter()
        .any(|s| matches!(s.asset, ComposeAsset::Token { .. }));
    if has_token && schedules.len() > MAX_TOKEN_BATCH {
        return Err(SdkError::TokenBatchTooLarge {
            count: schedules.len(),
            max: MAX_TOKEN_BATCH,
        });
    }
    if schedules.len() > MAX_NATIVE_BATCH {
        return Err(SdkError::NativeBatchTooLarge {
            count: schedules.len(),
            max: MAX_NATIVE_BATCH,
        });
    }

    let mut seen_nonces = BTreeSet::new();
    let mut token_program: Option<AccountId> = None;
    for (idx, s) in schedules.iter().enumerate() {
        if !seen_nonces.insert(s.nonce) {
            return Err(SdkError::Backend(format!(
                "duplicate schedule nonce at batch index {idx}"
            )));
        }
        match s.asset {
            ComposeAsset::Native => {
                if s.sponsor.is_some() {
                    return Err(SdkError::Backend(format!(
                        "schedule {idx}: fee sponsor is only supported for token schedules"
                    )));
                }
            }
            ComposeAsset::Token {
                program,
                definition,
            } => {
                if definition == [0u8; 32] {
                    return Err(SdkError::Core(
                        vesting_core::VestingError::InvalidTokenDefinition,
                    ));
                }
                match token_program {
                    None => token_program = Some(program),
                    Some(prev) if prev == program => {}
                    Some(_) => {
                        return Err(SdkError::Core(
                            vesting_core::VestingError::NonCanonicalTokenProgram,
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Encode `Instruction::Create { schedules }` as exact Borsh bytes matching
/// `vesting_program::Instruction::Create`. Validates batch rules first.
pub fn encode_create_message(schedules: &[ComposeSchedule]) -> Result<Vec<u8>, SdkError> {
    validate_create_batch(schedules)?;
    #[derive(BorshSerialize)]
    struct WireCreate<'a> {
        tag: u8,
        schedules: &'a [ComposeSchedule],
    }
    borsh::to_vec(&WireCreate {
        tag: CREATE_INSTRUCTION_TAG,
        schedules,
    })
    .map_err(|e| SdkError::Backend(format!("borsh encode failed: {e}")))
}

/// Build a complete [`CreateCallPlan`] given explicit chain addresses and pre-derived schedule
/// PDA addresses (useful in crates that do not enable the `lez` feature).
pub fn build_create_plan_with_addresses(
    addrs: CreateAddresses,
    creator: AccountId,
    schedules: &[ComposeSchedule],
    schedule_addresses: Vec<AccountId>,
) -> Result<CreateCallPlan, SdkError> {
    let message = encode_create_message(schedules)?;
    if schedule_addresses.len() != schedules.len() {
        return Err(SdkError::Backend(format!(
            "schedule_addresses length ({}) must match schedules length ({})",
            schedule_addresses.len(),
            schedules.len()
        )));
    }

    let target = ActorEntry {
        account: creator,
        program: addrs.vesting_program,
        signs: true,
        role: "creator vesting actor (X, V)",
    };
    let mut accounts = vec![target.clone()];
    let mut programs = vec![addrs.vesting_program];
    let mut batch_token_program: Option<AccountId> = None;

    for (s, &sched_addr) in schedules.iter().zip(schedule_addresses.iter()) {
        match s.asset {
            ComposeAsset::Native => {
                push_unique_actor(
                    &mut accounts,
                    ActorEntry {
                        account: creator,
                        program: addrs.native_token_program,
                        signs: true,
                        role: "creator native LEZ balance (X, native)",
                    },
                );
                push_unique_actor(
                    &mut accounts,
                    ActorEntry {
                        account: sched_addr,
                        program: addrs.vesting_program,
                        signs: false,
                        role: "schedule state PDA (S, V)",
                    },
                );
                push_unique_actor(
                    &mut accounts,
                    ActorEntry {
                        account: sched_addr,
                        program: addrs.native_token_program,
                        signs: false,
                        role: "schedule native escrow (S, native)",
                    },
                );
            }
            ComposeAsset::Token {
                program,
                definition,
            } => {
                batch_token_program = Some(program);
                if !programs.contains(&program) {
                    programs.push(program);
                }
                push_unique_actor(
                    &mut accounts,
                    ActorEntry {
                        account: creator,
                        program,
                        signs: true,
                        role: "creator ordinary token holding (X, T) — not an ATA",
                    },
                );
                push_unique_actor(
                    &mut accounts,
                    ActorEntry {
                        account: definition,
                        program,
                        signs: false,
                        role: "token definition (D, T)",
                    },
                );
                if s.sponsor.is_some() {
                    push_unique_actor(
                        &mut accounts,
                        ActorEntry {
                            account: creator,
                            program: addrs.native_token_program,
                            signs: true,
                            role: "creator native LEZ for sponsor float (X, native)",
                        },
                    );
                }
                push_unique_actor(
                    &mut accounts,
                    ActorEntry {
                        account: sched_addr,
                        program: addrs.vesting_program,
                        signs: false,
                        role: "schedule state PDA (S, V)",
                    },
                );
                push_unique_actor(
                    &mut accounts,
                    ActorEntry {
                        account: sched_addr,
                        program,
                        signs: false,
                        role: "schedule token escrow holding (S, T)",
                    },
                );
                if s.sponsor.is_some() {
                    push_unique_actor(
                        &mut accounts,
                        ActorEntry {
                            account: sched_addr,
                            program: addrs.native_token_program,
                            signs: false,
                            role: "schedule native fee float (S, native)",
                        },
                    );
                }
            }
        }
    }

    if batch_token_program.is_some() {
        push_unique_actor(
            &mut accounts,
            ActorEntry {
                account: addrs.config_account,
                program: addrs.vesting_program,
                signs: false,
                role: "write-once canonical token config PDA (C, V)",
            },
        );
    }

    push_unique_actor(
        &mut accounts,
        ActorEntry {
            account: addrs.clock_account,
            program: addrs.clock_program,
            signs: false,
            role: "LEZ clock actor",
        },
    );

    Ok(CreateCallPlan {
        target,
        message,
        accounts,
        programs,
        schedule_addresses,
    })
}

fn push_unique_actor(list: &mut Vec<ActorEntry>, entry: ActorEntry) {
    if let Some(existing) = list
        .iter_mut()
        .find(|e| e.account == entry.account && e.program == entry.program)
    {
        // Signing authority dominates non-signing if the same actor appears twice.
        if entry.signs {
            existing.signs = true;
        }
        return;
    }
    list.push(entry);
}

/// Derive a deterministic 32-byte schedule nonce from a caller-chosen `domain` tag and sequence
/// `index`, matching the pattern used by `LezBackend`.
pub fn derive_batch_nonce(domain: &[u8], index: u64) -> [u8; 32] {
    let mut out = [0u8; 32];
    let len = domain.len().min(24);
    out[..len].copy_from_slice(&domain[..len]);
    out[24..].copy_from_slice(&index.to_le_bytes());
    out
}

/// Build a complete [`CreateCallPlan`] on LEZ v0.4.1, deriving every schedule PDA address, the
/// write-once config PDA `(C, V)`, `NATIVE_TOKEN_PROGRAM_ID`, and the clock actor directly from
/// `vesting-program` and `lee_core`.
#[cfg(feature = "lez")]
pub fn build_create_plan(
    vesting_program: AccountId,
    creator: AccountId,
    schedules: &[ComposeSchedule],
) -> Result<CreateCallPlan, SdkError> {
    let v = lee_core::account::AccountId::new(vesting_program);
    let c = lee_core::account::AccountId::new(creator);
    let schedule_addresses: Vec<AccountId> = schedules
        .iter()
        .map(|s| vesting_program::schedule_address(&v, &c, &s.nonce).into_value())
        .collect();
    let addrs = CreateAddresses {
        vesting_program,
        config_account: vesting_program::config_address(&v).into_value(),
        native_token_program: lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID.into_value(),
        clock_account: vesting_program::clock::CLOCK_PROGRAM_ACCOUNT_ID.into_value(),
        clock_program: vesting_program::clock::clock_account_id().into_value(),
    };
    build_create_plan_with_addresses(addrs, creator, schedules, schedule_addresses)
}

/// Build a [`FloatCallPlan`] for `Instruction::TopUpFloat` on LEZ v0.4.1.
#[cfg(feature = "lez")]
pub fn build_top_up_float_plan(
    vesting_program: AccountId,
    payer: AccountId,
    schedule: AccountId,
    amount: Amount,
) -> Result<FloatCallPlan, SdkError> {
    let v = lee_core::account::AccountId::new(vesting_program);
    let addrs = CreateAddresses {
        vesting_program,
        config_account: vesting_program::config_address(&v).into_value(),
        native_token_program: lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID.into_value(),
        clock_account: vesting_program::clock::CLOCK_PROGRAM_ACCOUNT_ID.into_value(),
        clock_program: vesting_program::clock::clock_account_id().into_value(),
    };
    build_top_up_float_plan_with_addresses(addrs, payer, schedule, amount)
}

/// Build a [`FloatCallPlan`] for `Instruction::WithdrawFloat` on LEZ v0.4.1.
#[cfg(feature = "lez")]
pub fn build_withdraw_float_plan(
    vesting_program: AccountId,
    creator: AccountId,
    schedule: AccountId,
) -> Result<FloatCallPlan, SdkError> {
    let v = lee_core::account::AccountId::new(vesting_program);
    let addrs = CreateAddresses {
        vesting_program,
        config_account: vesting_program::config_address(&v).into_value(),
        native_token_program: lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID.into_value(),
        clock_account: vesting_program::clock::CLOCK_PROGRAM_ACCOUNT_ID.into_value(),
        clock_program: vesting_program::clock::clock_account_id().into_value(),
    };
    build_withdraw_float_plan_with_addresses(addrs, creator, schedule)
}

/// Convert [`ComposeSchedule`] to `vesting_program::NewSchedule` (available with feature `lez`).
#[cfg(feature = "lez")]
pub fn to_program_schedule(s: &ComposeSchedule) -> vesting_program::NewSchedule {
    vesting_program::NewSchedule {
        nonce: s.nonce,
        beneficiary: lee_core::account::AccountId::new(s.beneficiary),
        asset: match s.asset {
            ComposeAsset::Native => vesting_program::Asset::Native,
            ComposeAsset::Token {
                program,
                definition,
            } => vesting_program::Asset::Token {
                program: lee_core::account::AccountId::new(program),
                definition: lee_core::account::AccountId::new(definition),
            },
        },
        total: s.total,
        kind: s.kind.clone(),
        cancelable: s.cancelable,
        transferable: s.transferable,
        cancel_authority: s.cancel_authority.map(lee_core::account::AccountId::new),
        milestone_authority: s.milestone_authority.map(lee_core::account::AccountId::new),
        sponsor: s.sponsor.map(|sp| vesting_program::Sponsor {
            deposit: sp.deposit,
            per_claim: sp.per_claim,
        }),
    }
}

/// Build the exact `lee_core::program::SyncMessage` another LEZ v0.4.1 program sends to
/// `(creator, vesting_program)` when chaining `Instruction::Create` on behalf of a signed public
/// account `creator`.
///
/// Verifies that `caller_grants` holds every grant Vest needs (`(creator, V)` plus
/// `(creator, native)` and/or `(creator, T)`) and attaches only those exact grants. Returns an
/// explicit error if any required grant is missing (for example, if a caller attempts to use an
/// unsigned PDA vault whose escrow actors are not in `caller_grants`).
#[cfg(feature = "lez")]
pub fn build_chained_create_sync_message(
    vesting_program: AccountId,
    creator: AccountId,
    schedules: &[ComposeSchedule],
    caller_grants: &BTreeSet<lee_core::account::Actor>,
) -> Result<lee_core::program::SyncMessage, SdkError> {
    use lee_core::account::{AccountId as LeeId, Actor};

    let plan = build_create_plan(vesting_program, creator, schedules)?;
    let required: Vec<Actor> = plan
        .accounts
        .iter()
        .filter(|a| a.signs)
        .map(|a| Actor::new(LeeId::new(a.account), LeeId::new(a.program)))
        .collect();
    for actor in &required {
        if !caller_grants.contains(actor) {
            return Err(SdkError::Backend(format!(
                "missing required grant over actor ({}, {}): signed public payer grants are required for Vest Create",
                actor.account_id, actor.program_account_id
            )));
        }
    }
    let program_schedules: Vec<vesting_program::NewSchedule> =
        schedules.iter().map(to_program_schedule).collect();
    let msg = lee_core::program::SyncMessage::new(
        Actor::new(LeeId::new(creator), LeeId::new(vesting_program)),
        &vesting_program::Instruction::Create {
            schedules: program_schedules,
        },
    )
    .with_grants(required);
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_native(nonce: u8, beneficiary: u8, total: u128) -> ComposeSchedule {
        ComposeSchedule {
            nonce: [nonce; 32],
            beneficiary: [beneficiary; 32],
            asset: ComposeAsset::Native,
            total,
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

    fn sample_token(
        nonce: u8,
        beneficiary: u8,
        token_program: [u8; 32],
        definition: [u8; 32],
        total: u128,
        sponsor: Option<ComposeSponsor>,
    ) -> ComposeSchedule {
        ComposeSchedule {
            nonce: [nonce; 32],
            beneficiary: [beneficiary; 32],
            asset: ComposeAsset::Token {
                program: token_program,
                definition,
            },
            total,
            kind: ScheduleKind::CliffLinear {
                start: 1_000,
                cliff: 4_000,
                end: 11_000,
            },
            cancelable: Some(false),
            transferable: Some(true),
            cancel_authority: Some([0x99; 32]),
            milestone_authority: None,
            sponsor,
        }
    }

    #[test]
    fn encode_and_plan_native_and_token_batches() {
        let v = [0xAA; 32];
        let c = [0xC0; 32];
        let tp = [0xBB; 32];
        let def = [0xDD; 32];
        let creator = [0x01; 32];
        let addrs = CreateAddresses {
            vesting_program: v,
            config_account: c,
            native_token_program: [0x00; 32],
            clock_account: [0xEE; 32],
            clock_program: [0xEF; 32],
        };

        // Native batch of 2 does NOT include config PDA (C, V) and deduplicates creator native.
        let native_items = vec![sample_native(1, 2, 1_000), sample_native(2, 3, 2_000)];
        let plan = build_create_plan_with_addresses(
            addrs,
            creator,
            &native_items,
            vec![[0x11; 32], [0x12; 32]],
        )
        .unwrap();
        assert_eq!(plan.message[0], CREATE_INSTRUCTION_TAG);
        assert_eq!(plan.programs, vec![v]);
        assert!(!plan.accounts.iter().any(|a| a.account == c));
        assert_eq!(
            plan.accounts
                .iter()
                .filter(|a| a.account == creator && a.program == [0x00; 32])
                .count(),
            1
        );
        assert!(plan
            .accounts
            .iter()
            .any(|a| a.account == addrs.clock_account));

        // Token batch with sponsor includes (X, T), (D, T), (X, native), (S, V), (S, T),
        // (S, native), (C, V), and clock.
        let token_items = vec![sample_token(
            1,
            2,
            tp,
            def,
            5_000,
            Some(ComposeSponsor {
                deposit: 500,
                per_claim: 100,
            }),
        )];
        let plan = build_create_plan_with_addresses(addrs, creator, &token_items, vec![[0x21; 32]])
            .unwrap();
        assert_eq!(plan.programs, vec![v, tp]);
        assert!(plan
            .accounts
            .iter()
            .any(|a| a.account == creator && a.program == tp && a.signs));
        assert!(plan
            .accounts
            .iter()
            .any(|a| a.account == creator && a.program == [0; 32] && a.signs));
        assert!(plan
            .accounts
            .iter()
            .any(|a| a.account == def && a.program == tp && !a.signs));
        assert!(plan
            .accounts
            .iter()
            .any(|a| a.account == [0x21; 32] && a.program == tp && !a.signs));
        assert!(plan
            .accounts
            .iter()
            .any(|a| a.account == [0x21; 32] && a.program == [0; 32] && !a.signs));
        assert!(plan
            .accounts
            .iter()
            .any(|a| a.account == c && a.program == v && !a.signs));
    }

    #[test]
    fn validation_rejects_empty_duplicate_nonces_oversized_and_bad_token_batches() {
        assert!(encode_create_message(&[]).is_err());

        let dup = vec![sample_native(7, 2, 100), sample_native(7, 3, 200)];
        assert!(encode_create_message(&dup).is_err());

        let bad_sponsor = vec![ComposeSchedule {
            sponsor: Some(ComposeSponsor {
                deposit: 10,
                per_claim: 5,
            }),
            ..sample_native(1, 2, 100)
        }];
        assert!(encode_create_message(&bad_sponsor).is_err());

        let zero_def = vec![sample_token(1, 2, [0xBB; 32], [0; 32], 100, None)];
        assert!(matches!(
            encode_create_message(&zero_def),
            Err(SdkError::Core(
                vesting_core::VestingError::InvalidTokenDefinition
            ))
        ));

        let mixed_tp = vec![
            sample_token(1, 2, [0xBB; 32], [0xDD; 32], 100, None),
            sample_token(2, 3, [0xBC; 32], [0xDD; 32], 100, None),
        ];
        assert!(matches!(
            encode_create_message(&mixed_tp),
            Err(SdkError::Core(
                vesting_core::VestingError::NonCanonicalTokenProgram
            ))
        ));

        let too_many_tokens: Vec<ComposeSchedule> = (0..=MAX_TOKEN_BATCH)
            .map(|i| ComposeSchedule {
                nonce: derive_batch_nonce(b"tok", i as u64),
                ..sample_token(0, 2, [0xBB; 32], [0xDD; 32], 100, None)
            })
            .collect();
        assert!(matches!(
            encode_create_message(&too_many_tokens),
            Err(SdkError::TokenBatchTooLarge { count: 61, max: 60 })
        ));

        let too_many_native: Vec<ComposeSchedule> = (0..=MAX_NATIVE_BATCH)
            .map(|i| ComposeSchedule {
                nonce: derive_batch_nonce(b"nat", i as u64),
                ..sample_native(0, 2, 100)
            })
            .collect();
        assert!(matches!(
            encode_create_message(&too_many_native),
            Err(SdkError::NativeBatchTooLarge {
                count: 121,
                max: 120
            })
        ));
    }

    #[cfg(feature = "lez")]
    #[test]
    fn lez_compose_message_matches_vesting_program_borsh_and_checks_grants() {
        use lee_core::account::{AccountId as LeeId, Actor};
        use lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID;

        let v = [0xAA; 32];
        let tp = [0xBB; 32];
        let def = [0xDD; 32];
        let creator = [0x01; 32];
        let schedules = vec![
            sample_token(
                1,
                2,
                tp,
                def,
                5_000,
                Some(ComposeSponsor {
                    deposit: 200,
                    per_claim: 50,
                }),
            ),
            sample_token(2, 3, tp, def, 7_500, None),
        ];

        let plan = build_create_plan(v, creator, &schedules).unwrap();
        let real_instr = vesting_program::Instruction::Create {
            schedules: schedules.iter().map(to_program_schedule).collect(),
        };
        assert_eq!(plan.message, borsh::to_vec(&real_instr).unwrap());

        // Missing token grant is rejected before sending.
        let only_vesting_grant = BTreeSet::from([Actor::new(LeeId::new(creator), LeeId::new(v))]);
        assert!(
            build_chained_create_sync_message(v, creator, &schedules, &only_vesting_grant).is_err()
        );

        // Full signed payer grants succeed and produce the exact SyncMessage.
        let full_grants = BTreeSet::from([
            Actor::new(LeeId::new(creator), LeeId::new(v)),
            Actor::new(LeeId::new(creator), LeeId::new(tp)),
            Actor::new(LeeId::new(creator), NATIVE_TOKEN_PROGRAM_ID),
        ]);
        let msg = build_chained_create_sync_message(v, creator, &schedules, &full_grants).unwrap();
        assert_eq!(msg.to, Actor::new(LeeId::new(creator), LeeId::new(v)));
        assert_eq!(msg.message, plan.message);
        assert_eq!(msg.grants, full_grants);
    }

    #[test]
    fn float_call_plan_builders_encode_and_declare_expected_actors() {
        let v = [0xAA; 32];
        let c = [0xC0; 32];
        let native = [0x00; 32];
        let clock_acct = [0xEE; 32];
        let clock_prog = [0xEF; 32];
        let payer = [0x04; 32];
        let creator = [0x01; 32];
        let schedule = [0x11; 32];
        let addrs = CreateAddresses {
            vesting_program: v,
            config_account: c,
            native_token_program: native,
            clock_account: clock_acct,
            clock_program: clock_prog,
        };

        // Zero amount top-up is refused.
        assert!(matches!(
            build_top_up_float_plan_with_addresses(addrs, payer, schedule, 0),
            Err(SdkError::Core(vesting_core::VestingError::ZeroFloatAmount))
        ));
        // Config account as schedule is refused.
        assert!(build_top_up_float_plan_with_addresses(addrs, payer, c, 500).is_err());
        assert!(build_withdraw_float_plan_with_addresses(addrs, creator, c).is_err());

        let top_up = build_top_up_float_plan_with_addresses(addrs, payer, schedule, 500).unwrap();
        assert_eq!(top_up.message[0], TOP_UP_FLOAT_INSTRUCTION_TAG);
        assert_eq!(top_up.message.len(), 1 + 32 + 16);
        assert_eq!(top_up.programs, vec![v]);
        assert_eq!(top_up.accounts.len(), 5);
        assert!(top_up.accounts[0].account == payer && top_up.accounts[0].signs);
        assert!(
            top_up.accounts[1].account == payer
                && top_up.accounts[1].program == native
                && top_up.accounts[1].signs
        );
        assert!(top_up.accounts[2].account == schedule && !top_up.accounts[2].signs);
        assert!(
            top_up.accounts[3].account == schedule
                && top_up.accounts[3].program == native
                && !top_up.accounts[3].signs
        );
        assert!(top_up.accounts[4].account == clock_acct && !top_up.accounts[4].signs);

        let withdraw = build_withdraw_float_plan_with_addresses(addrs, creator, schedule).unwrap();
        assert_eq!(withdraw.message[0], WITHDRAW_FLOAT_INSTRUCTION_TAG);
        assert_eq!(withdraw.message.len(), 1 + 32);
        assert_eq!(withdraw.programs, vec![v]);
        assert_eq!(withdraw.accounts.len(), 5);
        assert!(withdraw.accounts[0].account == creator && withdraw.accounts[0].signs);
        assert!(withdraw.accounts[1].account == schedule && !withdraw.accounts[1].signs);
        assert!(
            withdraw.accounts[2].account == schedule
                && withdraw.accounts[2].program == native
                && !withdraw.accounts[2].signs
        );
        assert!(
            withdraw.accounts[3].account == creator
                && withdraw.accounts[3].program == native
                && !withdraw.accounts[3].signs
        );
        assert!(withdraw.accounts[4].account == clock_acct && !withdraw.accounts[4].signs);

        // Both float builders declare every account credited by their transfer.
        let top_up_declared: Vec<_> = top_up
            .accounts
            .iter()
            .map(|a| (a.account, a.program))
            .collect();
        let top_up_credits = crate::lez::credits_for_top_up_float(schedule, 500, native);
        assert!(
            crate::lez::check_declared_transfer_credits(&top_up_declared, &top_up_credits).is_ok()
        );
        let withdraw_declared: Vec<_> = withdraw
            .accounts
            .iter()
            .map(|a| (a.account, a.program))
            .collect();
        let withdraw_credits = crate::lez::credits_for_withdraw_float(creator, 500, native);
        assert!(
            crate::lez::check_declared_transfer_credits(&withdraw_declared, &withdraw_credits)
                .is_ok()
        );
    }

    #[cfg(feature = "lez")]
    #[test]
    fn lez_float_builders_match_vesting_program_borsh_bytes() {
        use lee_core::account::AccountId as LeeId;
        let v = [0xAA; 32];
        let payer = [0x04; 32];
        let creator = [0x01; 32];
        let schedule = [0x11; 32];

        let top_up = build_top_up_float_plan(v, payer, schedule, 750).unwrap();
        assert_eq!(
            top_up.message,
            borsh::to_vec(&vesting_program::Instruction::TopUpFloat {
                schedule: LeeId::new(schedule),
                amount: 750,
            })
            .unwrap()
        );

        let withdraw = build_withdraw_float_plan(v, creator, schedule).unwrap();
        assert_eq!(
            withdraw.message,
            borsh::to_vec(&vesting_program::Instruction::WithdrawFloat {
                schedule: LeeId::new(schedule),
            })
            .unwrap()
        );
    }
}
