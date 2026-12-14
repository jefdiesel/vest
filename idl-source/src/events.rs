//! SPEL v0.8.1 event module for Vest (`--events events`).
//!
//! SPEL derives one event entry per public struct in this module with selector
//! `sha256("vesting::<StructName>")[..8]`. Each of the six schedule event structs has the exact
//! same Borsh layout as `vesting_program::VestingEvent { schedule, event }`, and
//! [`ConfigInitialized`] has the exact same Borsh layout as
//! `vesting_program::ConfigInitializedEvent { config, token_program }`.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::account::AccountId;

use crate::Event;

/// Emitted when a vesting schedule is created (`selector = sha256("vesting::Created")[..8]`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Created {
    pub schedule: AccountId,
    pub event: Event,
}

/// Emitted when vested tokens are claimed (`selector = sha256("vesting::Claimed")[..8]`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Claimed {
    pub schedule: AccountId,
    pub event: Event,
}

/// Emitted when a cancelable schedule is cancelled (`selector = sha256("vesting::Cancelled")[..8]`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Cancelled {
    pub schedule: AccountId,
    pub event: Event,
}

/// Emitted when a milestone tranche is signalled
/// (`selector = sha256("vesting::MilestoneSignalled")[..8]`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct MilestoneSignalled {
    pub schedule: AccountId,
    pub event: Event,
}

/// Emitted when a transferable schedule changes beneficiary
/// (`selector = sha256("vesting::BeneficiaryTransferred")[..8]`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct BeneficiaryTransferred {
    pub schedule: AccountId,
    pub event: Event,
}

/// Emitted when a schedule is made irrevocable
/// (`selector = sha256("vesting::MadeIrrevocable")[..8]`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct MadeIrrevocable {
    pub schedule: AccountId,
    pub event: Event,
}

/// Emitted once when `InitConfig` initializes `(C, V)`
/// (`selector = sha256("vesting::ConfigInitialized")[..8]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ConfigInitialized {
    pub config: AccountId,
    pub token_program: AccountId,
}
