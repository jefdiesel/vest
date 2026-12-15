//! The storage/chain boundary shared by the SDK and its consumers.
//!
//! `LezBackend` (feature `lez`) implements it on the chain; the CLI and the Basecamp module's
//! tests supply a JSON-file implementation, and the SDK's tests an in-memory one.

use vesting_core::{AccountId, Amount, Event, Schedule, Timestamp};

/// Resolved token-holding account for `(owner, definition)` under the single destination rule
/// shared by the module, CLI `summary`, and CLI `claim`:
/// (a) `owner` itself if it already holds `definition`,
/// (b) the beneficiary's fixed account (ATA PDA) if it already exists on chain,
/// (c) any other ordinary public account in the wallet that already holds `definition`,
/// (d) else the beneficiary's fixed account (ATA PDA) with `exists = false`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenAccount {
    pub account: AccountId,
    pub exists: bool,
    pub balance: Amount,
    pub is_ata: bool,
}

/// Backend-local handle for a schedule. The chain backend will map this to a
/// program account address.
pub type ScheduleId = u64;

#[derive(Debug)]
pub enum BackendError {
    Io(String),
    Decode(String),
    NotFound(ScheduleId),
    /// A transaction was submitted (`hash`) but was not yet found in a block after the extended
    /// polling window. Callers (the CLI) exit with code 2 and do not consume a local schedule id.
    NotConfirmed {
        hash: String,
    },
    /// A dry-run simulation completed without sending a transaction; holds the wallet's report.
    DryRun(String),
    /// A `create` / `create-batch` targeted a schedule address that already exists on chain
    /// (for example, an earlier send timed out locally and landed later).
    AlreadyExists {
        address: String,
    },
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackendError::Io(message) => write!(f, "backend I/O error: {}", message),
            BackendError::Decode(message) => write!(f, "backend data is corrupt: {}", message),
            BackendError::NotFound(id) => write!(f, "no schedule with id {}", id),
            BackendError::NotConfirmed { hash } => write!(
                f,
                "not confirmed yet: transaction {hash}; check again with `vesting show-tx {hash}`"
            ),
            BackendError::DryRun(report) => write!(f, "dry run:\n{}", report),
            BackendError::AlreadyExists { address } => write!(
                f,
                "That schedule already exists on the chain (an earlier send landed). Run `vesting import {address}` to add it to your list."
            ),
        }
    }
}

impl std::error::Error for BackendError {}

/// Who pays a transaction's fee.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeePayer {
    /// The signing caller's public account (every public transaction, and private claims
    /// when the wallet falls back to the public beneficiary to pay the fee).
    Caller,
    /// A pre-funded private account in the wallet (on LEZ v0.4.1, private transaction fees
    /// must come from a pre-existing balance, not from tokens/LEZ received inside the claim).
    ClaimTarget,
}

/// What a transition would cost on chain, from a simulation that sends nothing (the wallet's
/// dry run, as `vesting --dry-run` prints it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeeEstimate {
    /// The fee at the chain's current base fees, in native LEZ (smallest unit).
    pub fee: Amount,
    /// What the payer must be able to pay for the transaction to be admitted (at least `fee`;
    /// the surplus of a public reserve is not charged).
    pub reserve: Amount,
    pub payer: FeePayer,
    /// Pre-existing native LEZ balance of the fee payer chosen by the wallet, when the backend
    /// can tell. On LEZ v0.4.1, neither public nor private fees can be paid out of what a claim
    /// itself receives.
    pub available: Option<Amount>,
    /// Why the simulated action would revert (a reverted public action still pays its fee).
    pub revert_reason: Option<String>,
}

impl FeeEstimate {
    /// Build a fee estimate for a LEZ v0.4.1 private claim from the wallet's chosen fee payer
    /// and its pre-existing native balance (never adding what the claim itself brings).
    pub fn for_private_claim(
        fee: Amount,
        reserve: Amount,
        payer_is_private: bool,
        pre_existing_balance: Amount,
    ) -> Self {
        Self {
            fee,
            reserve,
            payer: if payer_is_private {
                FeePayer::ClaimTarget
            } else {
                FeePayer::Caller
            },
            available: Some(pre_existing_balance),
            revert_reason: None,
        }
    }

    /// What the payer must have for the transaction to be admitted: a public payer the reserve
    /// (admission holds the fee at the gas limit, at least `fee`); a private payer the fee
    /// (LEZ clamps a private reserve to the payer's balance).
    pub fn needed(&self) -> Amount {
        match self.payer {
            FeePayer::Caller => self.reserve.max(self.fee),
            FeePayer::ClaimTarget => self.fee,
        }
    }

    /// Whether the payer can pay, when the backend can tell.
    pub fn covered(&self) -> Option<bool> {
        self.available.map(|have| have >= self.needed())
    }

    /// How much native LEZ the fee payer is short of [`Self::needed`] (the fee reserve for a
    /// public payer), or `None` when covered or when the payer's balance is unknown.
    pub fn shortfall(&self) -> Option<Amount> {
        let have = self.available?;
        let need = self.needed();
        (have < need).then_some(need - have)
    }
}

/// Everything the SDK needs from a ledger. Kept deliberately small.
pub trait Backend {
    /// Current time in milliseconds, or an override for testing.
    fn now(&self) -> Timestamp;

    /// Current time in milliseconds, returning an error if a chain backend's clock read fails.
    /// Local/in-memory backends whose clock cannot fail inherit `Ok(self.now())`.
    fn try_now(&self) -> Result<Timestamp, BackendError> {
        Ok(self.now())
    }

    fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError>;
    fn store(&mut self, id: ScheduleId, schedule: &Schedule) -> Result<(), BackendError>;
    fn next_id(&mut self) -> ScheduleId;
    fn list(&self) -> Vec<(ScheduleId, Schedule)>;
    /// Record an event from a successful state transition.
    fn submit(&mut self, event: &Event) -> Result<(), BackendError>;

    /// Destination account for the next private claim. The LEZ backend needs it to build a one-time
    /// blinded alias; other backends ignore it. Account *kind* is never taken from the caller —
    /// LEZ asks the wallet. Defaults to a no-op so existing backends need no change.
    fn set_claim_target(&mut self, _target: [u8; 32]) {}

    /// Clear any previously queued private claim destination so a subsequent claim cannot inherit
    /// it.
    fn clear_claim_target(&mut self) {}

    /// Explicit public destination account for the next public claim (e.g., a token's dedicated
    /// account in the receiver's wallet when it differs from the schedule's beneficiary). Ignored
    /// for private claims and by backends that do not distinguish destination from beneficiary.
    fn set_public_claim_target(&mut self, _target: [u8; 32]) {}

    /// Clear any previously queued public claim destination so a subsequent claim pays the
    /// beneficiary directly.
    fn clear_public_claim_target(&mut self) {}

    /// The chain's current clock timestamp for the next `ClaimAsOf` (distinct from `event.at`,
    /// which applies `max(now, state.last_time)`). When the canonical clock steps backwards below
    /// `last_time`, passing `now` keeps `.timestamp_window(as_of..)` immediately valid while the
    /// program still applies `state.effective_time(as_of)` on chain.
    fn set_claim_as_of(&mut self, _as_of: Timestamp) {}

    /// The account acting in the next transition (the transaction's signer on LEZ). The client
    /// sets it before every operation; other backends ignore it.
    fn set_caller(&mut self, _caller: [u8; 32]) {}

    /// Simulate the transaction that `submit` would send for `event` (the new `state` of schedule
    /// `id`, signed by the caller last given to `set_caller`) and report its fee, sending nothing.
    /// `Ok(None)`: this backend charges no fees (a local ledger).
    fn estimate_fee(
        &mut self,
        _id: ScheduleId,
        _state: &Schedule,
        _event: &Event,
    ) -> Result<Option<FeeEstimate>, BackendError> {
        Ok(None)
    }

    /// Store and submit several new schedules. LEZ sends them as one transaction (RFP
    /// Functionality 5); the default stores and submits them one by one.
    fn submit_batch(
        &mut self,
        items: &[(ScheduleId, Schedule, Event)],
    ) -> Result<(), BackendError> {
        for (id, state, event) in items {
            self.store(*id, state)?;
            self.submit(event)?;
        }
        Ok(())
    }

    /// Resolve the token-holding account for `(owner, definition)`:
    /// (a) `owner` itself if it holds `definition`, else (b) the fixed ATA account (exists or not).
    /// Returns `Ok(None)` on local/in-memory backends that have no token/ATA program.
    fn token_account_for(
        &self,
        _owner: AccountId,
        _definition: AccountId,
    ) -> Result<Option<TokenAccount>, BackendError> {
        Ok(None)
    }

    /// Simulate `ata_core::Message::Create` for `(owner, definition)` paid by `fee_payer` and
    /// report its fee without sending anything. `Ok(None)` when this backend charges no fees.
    fn estimate_create_token_account_fee(
        &mut self,
        _owner: AccountId,
        _definition: AccountId,
        _fee_payer: AccountId,
    ) -> Result<Option<FeeEstimate>, BackendError> {
        Ok(None)
    }

    /// Create the fixed token account (ATA) for `(owner, definition)` via `ata_core::Message::Create`,
    /// with `fee_payer` signing and paying the public transaction fee. Returns the ATA account id.
    fn create_token_account(
        &mut self,
        _owner: AccountId,
        _definition: AccountId,
        _fee_payer: AccountId,
    ) -> Result<AccountId, BackendError> {
        Err(BackendError::Io(
            "creating a fixed token account requires the LEZ backend".into(),
        ))
    }

    /// Add `amount` native LEZ to a sponsored token schedule's fee float (`per_claim > 0`),
    /// funded by `payer`. Returns the new float balance.
    fn top_up_float(
        &mut self,
        _id: ScheduleId,
        _payer: AccountId,
        _amount: Amount,
    ) -> Result<Amount, BackendError> {
        Err(BackendError::Io(
            "topping up a fee float requires a backend that tracks fee floats".into(),
        ))
    }

    /// Withdraw the whole remaining fee float of schedule `id` to its creator (`caller` must be
    /// the creator). Returns the withdrawn native LEZ amount.
    fn withdraw_float(
        &mut self,
        _id: ScheduleId,
        _caller: AccountId,
    ) -> Result<Amount, BackendError> {
        Err(BackendError::Io(
            "withdrawing a fee float requires a backend that tracks fee floats".into(),
        ))
    }
}
