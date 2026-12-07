//! SDK for building Logos modules on the RFP-017 vesting program.
//!
//! The full lifecycle lives in `Client`; storage and chain access are behind
//! the small `Backend` trait, so the same API works against a local ledger
//! (the CLI's JSON file, tests) and the LEZ program (`LezBackend`, feature `lez`).

/// Launchpad allocation tables: parse JSON/CSV, validate, split into batches, summarise.
pub mod allocations;
pub mod backend;
pub mod client;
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

pub use allocations::{
    parse_allocations, parse_allocations_csv, parse_allocations_json, parse_public_address,
    plan_allocations, AllocatedRow, AllocationBatch, AllocationConfig, AllocationError,
    AllocationPlan, AllocationRow, AllocationSummary, RowError, SponsorConfig, TableFormat,
    ESTIMATED_FEE_NATIVE_LINEAR, ESTIMATED_FEE_NATIVE_MILESTONE, ESTIMATED_FEE_TOKEN,
    ESTIMATED_FEE_TOKEN_SPONSORED, MEASURED_BATCH_LIMIT,
};
pub use backend::{Backend, BackendError, FeeEstimate, FeePayer, ScheduleId};
pub use client::{pre_claim_summary, AccountKind, AccountRef, Client, PreClaimSummary};
pub use error::SdkError;
#[cfg(feature = "lez")]
pub use lez::LezBackend;
