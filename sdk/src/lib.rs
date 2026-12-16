//! SDK for building Logos modules on the RFP-017 vesting program.
//!
//! The full lifecycle lives in `Client`; storage and chain access are behind
//! the small `Backend` trait, so the same API works against a local ledger
//! (the CLI's JSON file, tests) and the LEZ program (`LezBackend`, feature `lez`).

pub mod backend;
pub mod client;
/// Helpers for composing with Vest (`Instruction::Create`) from launchpads and other programs.
pub mod compose;
pub mod error;
/// LEZ v0.4.1 backend. The `wire` mirror and its offline tests build with no chain dependencies;
/// `LezBackend` itself needs the `lez` feature.
pub mod lez;
/// LNS names for account arguments (feature `names`).
#[cfg(feature = "names")]
pub mod names;
/// Editable LEZ v0.4.1 network profiles (feature `names`).
#[cfg(feature = "names")]
pub mod network;
/// A paced, retrying relay in front of a public RPC (feature `guard`).
#[cfg(feature = "guard")]
pub mod rpc_guard;
/// Public transaction timestamp window helpers for 60 s blocks.
pub mod time_window;
/// Shared plain-words fee lines and privacy disclosure.
pub mod words;

pub use backend::{Backend, BackendError, FeeEstimate, FeePayer, ScheduleId, TokenAccount};
pub use client::{
    check_batch_limits, check_native_batch_limit, check_token_batch_limit, pre_claim_summary,
    AccountKind, AccountRef, Client, PreClaimSummary, LEZ_PUBLIC_TX_CYCLE_CAP, MAX_NATIVE_BATCH,
    MAX_NATIVE_BATCH_MSG, MAX_TOKEN_BATCH, MAX_TOKEN_BATCH_MSG, MEASURED_NATIVE_BATCH_CHAIN_MAX,
    MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE, MEASURED_NATIVE_MAX_BATCH_FEE,
    MEASURED_NATIVE_MAX_BATCH_RESERVE, MEASURED_TOKEN_BATCH_CHAIN_MAX,
    MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE,
};
pub use error::SdkError;
#[cfg(feature = "lez")]
pub use lez::LezBackend;
pub use lez::{resolve_token_account, SubmittedTx};
