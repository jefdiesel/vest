//! SPEL v0.8.1 event module for Vest (`--events events`).
//!
//! SPEL derives one event entry per public struct in this module with selector
//! `sha256("vesting::<StructName>")[..8]`. Each of the ten schedule event structs has the exact
//! same Borsh layout as `vesting_program::VestingEvent { schedule, event }`, and
//! [`ConfigInitialized`] has the exact same Borsh layout as
//! `vesting_program::ConfigInitializedEvent { config, token_program }` (eleven events total,
//! appended after the original seven with nothing renumbered).

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::account::AccountId;

use crate::Event;

/// SPEL reads one event per `impl VestEvent for <Struct>`; `NAME` is the event name in the
/// selector `sha256("vesting::<NAME>")[..8]`.
pub trait VestEvent: BorshSerialize {
    const NAME: &'static str;
}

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

/// Emitted when native LEZ is added to a sponsored token schedule's fee float
/// (`selector = sha256("vesting::FloatToppedUp")[..8]`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct FloatToppedUp {
    pub schedule: AccountId,
    pub event: Event,
}

/// Emitted when the creator withdraws the remaining fee float
/// (`selector = sha256("vesting::FloatWithdrawn")[..8]`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct FloatWithdrawn {
    pub schedule: AccountId,
    pub event: Event,
}

/// Emitted alongside `Claimed` when a private token claim draws native LEZ from the fee float
/// (`selector = sha256("vesting::FloatDrawn")[..8]`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct FloatDrawn {
    pub schedule: AccountId,
    pub event: Event,
}

/// Emitted alongside `Claimed` or `Cancelled` when the remaining fee float is automatically
/// refunded to the creator (`selector = sha256("vesting::FloatRefunded")[..8]`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct FloatRefunded {
    pub schedule: AccountId,
    pub event: Event,
}

impl VestEvent for Created {
    const NAME: &'static str = "Created";
}

impl VestEvent for Claimed {
    const NAME: &'static str = "Claimed";
}

impl VestEvent for Cancelled {
    const NAME: &'static str = "Cancelled";
}

impl VestEvent for MilestoneSignalled {
    const NAME: &'static str = "MilestoneSignalled";
}

impl VestEvent for BeneficiaryTransferred {
    const NAME: &'static str = "BeneficiaryTransferred";
}

impl VestEvent for MadeIrrevocable {
    const NAME: &'static str = "MadeIrrevocable";
}

impl VestEvent for ConfigInitialized {
    const NAME: &'static str = "ConfigInitialized";
}

impl VestEvent for FloatToppedUp {
    const NAME: &'static str = "FloatToppedUp";
}

impl VestEvent for FloatWithdrawn {
    const NAME: &'static str = "FloatWithdrawn";
}

impl VestEvent for FloatDrawn {
    const NAME: &'static str = "FloatDrawn";
}

impl VestEvent for FloatRefunded {
    const NAME: &'static str = "FloatRefunded";
}
