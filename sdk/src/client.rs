//! Full lifecycle API for modules built on the vesting program.

use crate::backend::{Backend, FeeEstimate, ScheduleId, TokenAccount};
use crate::error::SdkError;
use vesting_core::{
    cancel, claim, claimable, create, create_batch, make_irrevocable, next_unlock,
    signal_milestone, transfer_beneficiary, AccountId, Amount, CreateParams, Event, Schedule,
    Timestamp,
};

/// LEZ v0.4.1 execution cap for one public transaction (zkVM cycles).
/// Single source of truth shared with `docs/COSTS.md` and `sdk/tests/docs_guards.rs`.
pub const LEZ_PUBLIC_TX_CYCLE_CAP: u64 = 10_000_000;

/// Measured per-schedule cycle cost for a native batch create on LEZ v0.4.1 (`Ag79c…`,
/// 2026-12-14, `docs/COSTS.md`): 129 native schedules took 9,938,125 cycles
/// (`ceil(9_938_125 / 129) = 77_040`, so `LEZ_PUBLIC_TX_CYCLE_CAP / 77_040 == 129`).
pub const MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE: u64 = 77_040;

/// Measured chain maximum for native batch create on LEZ v0.4.1 (`Ag79c…`, 2026-12-14):
/// 129 apply (9,938,125 cycles); 130 revert with `Execution exceeded its cycle budget`.
pub const MEASURED_NATIVE_BATCH_CHAIN_MAX: usize = 129;

/// Measured per-schedule cycle cost for a canonical token batch create on LEZ v0.4.1 (`Ag79c…`,
/// 2026-12-14, `docs/COSTS.md`): 63 token schedules took 9,965,887 cycles
/// (`ceil(9_965_887 / 63) = 158_189`, so `LEZ_PUBLIC_TX_CYCLE_CAP / 158_189 == 63`).
pub const MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE: u64 = 158_189;

/// Measured chain maximum for canonical token batch create on LEZ v0.4.1 (`Ag79c…`, 2026-12-14):
/// 63 apply (9,965,887 cycles); 64 revert with `Execution exceeded its cycle budget`.
pub const MEASURED_TOKEN_BATCH_CHAIN_MAX: usize = 63;

/// Measured fee at head (native LEZ) for a batch at the CLI native limit (`MAX_NATIVE_BATCH = 120`)
/// on LEZ v0.4.1 (`Ag79c…`, 2026-12-14, `docs/COSTS.md`).
pub const MEASURED_NATIVE_MAX_BATCH_FEE: u64 = 74_151_920;

/// Measured fee reserve (native LEZ) that the paying account must hold for a batch at the CLI
/// native limit (`MAX_NATIVE_BATCH = 120`) on LEZ v0.4.1 (`Ag79c…`, 2026-12-14, `docs/COSTS.md`).
pub const MEASURED_NATIVE_MAX_BATCH_RESERVE: u64 = 80_291_640;

/// Client-side safe limit on native schedules per create batch (margin under the 129-schedule
/// chain cycle cap; the on-chain program bound `vesting_core::MAX_BATCH` stays 140 to match the
/// deployed `657e2f3` image).
pub const MAX_NATIVE_BATCH: usize = 120;

/// Plain-language refusal when a native batch exceeds [`MAX_NATIVE_BATCH`].
pub const MAX_NATIVE_BATCH_MSG: &str =
    "A native batch carries at most 120 schedules (the chain fits 129; the on-chain bound is 140). Split the batch.";

/// The most token schedules one create batch may carry. Measured maximum on LEZ v0.4.1
/// (2026-12-14, `docs/COSTS.md`) is 63 under the 10,000,000-cycle execution cap; 60 leaves
/// margin for heavier schedule kinds (cliff, milestone).
pub const MAX_TOKEN_BATCH: usize = 60;

/// Plain-language refusal when a token batch exceeds [`MAX_TOKEN_BATCH`].
pub const MAX_TOKEN_BATCH_MSG: &str =
    "A token batch carries at most 60 schedules (the chain fits 63). Split the batch.";

/// Static check for token batches: refuses any batch containing at least one non-native token
/// schedule with more than [`MAX_TOKEN_BATCH`] schedules.
pub fn check_token_batch_limit(params: &[CreateParams]) -> Result<(), SdkError> {
    if params.len() > MAX_TOKEN_BATCH && params.iter().any(|p| p.token != [0u8; 32]) {
        return Err(SdkError::TokenBatchTooLarge {
            count: params.len(),
            max: MAX_TOKEN_BATCH,
        });
    }
    Ok(())
}

/// Static check for native batches: refuses any batch with more than [`MAX_NATIVE_BATCH`] (120)
/// schedules before simulating (leaving margin under the 129-schedule chain cycle cap while
/// keeping `vesting_core::MAX_BATCH = 140` on chain).
pub fn check_native_batch_limit(params: &[CreateParams]) -> Result<(), SdkError> {
    if params.len() > MAX_NATIVE_BATCH {
        return Err(SdkError::NativeBatchTooLarge {
            count: params.len(),
            max: MAX_NATIVE_BATCH,
        });
    }
    Ok(())
}

/// Static check for both client-side batch limits (`MAX_TOKEN_BATCH = 60`,
/// `MAX_NATIVE_BATCH = 120`).
pub fn check_batch_limits(params: &[CreateParams]) -> Result<(), SdkError> {
    check_token_batch_limit(params)?;
    check_native_batch_limit(params)
}

/// Account kinds, modelled locally until LEZ exposes them in a shared crate.
///
/// The kind a caller declares is only a first check: `claim_private` refuses a target declared
/// public before anything is sent, and `LezBackend` then asks the wallet whether the target is a
/// private account it holds, refusing otherwise. A flag cannot make an account private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountKind {
    Public,
    Private,
}

/// A destination account together with its declared kind (see [`AccountKind`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountRef {
    pub id: AccountId,
    pub kind: AccountKind,
}

impl AccountRef {
    pub fn public(id: AccountId) -> Self {
        Self {
            id,
            kind: AccountKind::Public,
        }
    }

    pub fn private(id: AccountId) -> Self {
        Self {
            id,
            kind: AccountKind::Private,
        }
    }
}

/// What a module shows the user before asking them to confirm a claim (RFP Usability 4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreClaimSummary {
    pub schedule: ScheduleId,
    pub claimable: Amount,
    /// The simulated fee (native LEZ). 0 when nothing is claimable or the backend charges none.
    pub estimated_fee: Amount,
    /// The backend's simulation of this claim; `None` when nothing is claimable now or the
    /// backend charges no fees (a local ledger).
    pub fee: Option<FeeEstimate>,
    /// Whether the fee's payer can pay it, when the backend can tell (the private path's gas
    /// check): `Some(false)` means the claim would be refused for its fee.
    pub fee_covered: Option<bool>,
    pub next_unlock: Option<Timestamp>,
    pub destination_kind: AccountKind,
}

/// The pre-claim summary of schedule `id` for `caller` claiming to `destination` (the
/// beneficiary's own account for a public claim, a private account for a private one), at the
/// backend's time. When something is claimable it simulates the very claim transaction to get
/// its fee (`Backend::estimate_fee`); nothing is sent. A private destination declared public is
/// refused as `claim_private` refuses it.
pub fn pre_claim_summary<B: Backend>(
    backend: &mut B,
    id: ScheduleId,
    caller: AccountId,
    destination: AccountRef,
) -> Result<PreClaimSummary, SdkError> {
    let now = backend
        .try_now()
        .map_err(|error| SdkError::Backend(error.to_string()))?;
    let state = backend
        .load(id)
        .map_err(|error| SdkError::Backend(error.to_string()))?;
    let claimable_now = state.claimable_at(now);
    let to_private = destination.kind == AccountKind::Private;
    let mut fee = None;
    if claimable_now > 0 {
        // The claim the client would send, as `Client::claim` builds it. A claim the rules refuse
        // (a caller who is not the beneficiary) is the same error the claim itself would give.
        let (next, _amount, event) = claim(&state, caller, now, to_private)?;
        // Only once the claim is valid: a target left behind by a refused claim would steer the
        // backend's next claim.
        if to_private {
            backend.set_claim_target(destination.id);
            backend.clear_public_claim_target();
        } else if destination.id != caller {
            backend.set_public_claim_target(destination.id);
            backend.clear_claim_target();
        } else {
            backend.clear_public_claim_target();
            backend.clear_claim_target();
        }
        backend.set_caller(caller);
        backend.set_claim_as_of(now);
        let fee_res = backend
            .estimate_fee(id, &next, &event)
            .map_err(|error| SdkError::Backend(error.to_string()));
        backend.clear_public_claim_target();
        backend.clear_claim_target();
        fee = fee_res?;
    }
    let fee_covered = fee.as_ref().and_then(FeeEstimate::covered);
    Ok(PreClaimSummary {
        schedule: id,
        claimable: claimable_now,
        estimated_fee: fee.as_ref().map_or(0, |estimate| estimate.fee),
        fee,
        fee_covered,
        next_unlock: next_unlock(&state, now),
        destination_kind: destination.kind,
    })
}

pub struct Client<B: Backend> {
    backend: B,
}

impl<B: Backend> Client<B> {
    pub fn new(backend: B) -> Self {
        Self { backend }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn now(&self) -> Timestamp {
        self.backend.now()
    }

    pub fn try_now(&self) -> Result<Timestamp, SdkError> {
        self.backend
            .try_now()
            .map_err(|error| SdkError::Backend(error.to_string()))
    }

    fn schedule(&self, id: ScheduleId) -> Result<Schedule, SdkError> {
        self.backend
            .load(id)
            .map_err(|error| SdkError::Backend(error.to_string()))
    }

    fn record(&mut self, id: ScheduleId, state: &Schedule, event: Event) -> Result<(), SdkError> {
        self.backend
            .store(id, state)
            .map_err(|error| SdkError::Backend(error.to_string()))?;
        self.backend
            .submit(&event)
            .map_err(|error| SdkError::Backend(error.to_string()))
    }

    /// Create one schedule (RFP Usability 1).
    pub fn create(
        &mut self,
        params: CreateParams,
    ) -> Result<(ScheduleId, Schedule, Event), SdkError> {
        crate::lez::check_sink_beneficiary(params.beneficiary, None, &[])
            .map_err(|error| SdkError::Backend(error.to_string()))?;
        let now = self.try_now()?;
        let (state, event) = create(params, now)?;
        let id = self.backend.next_id();
        self.backend.set_caller(state.creator);
        self.record(id, &state, event.clone())?;
        Ok((id, state, event))
    }

    /// Create a batch of schedules (RFP Functionality 5).
    pub fn create_batch(
        &mut self,
        params: Vec<CreateParams>,
    ) -> Result<Vec<(ScheduleId, Schedule, Event)>, SdkError> {
        check_batch_limits(&params)?;
        for item in &params {
            crate::lez::check_sink_beneficiary(item.beneficiary, None, &[])
                .map_err(|error| SdkError::Backend(error.to_string()))?;
        }
        let now = self.try_now()?;
        let (states, events) = create_batch(params, now)?;
        let mut created = Vec::with_capacity(states.len());
        for (state, event) in states.into_iter().zip(events) {
            let id = self.backend.next_id();
            created.push((id, state, event));
        }
        if let Some((_, first, _)) = created.first() {
            self.backend.set_caller(first.creator);
        }
        self.backend
            .submit_batch(&created)
            .map_err(|error| SdkError::Backend(error.to_string()))?;
        Ok(created)
    }

    pub fn show(&self, id: ScheduleId) -> Result<Schedule, SdkError> {
        self.schedule(id)
    }

    pub fn list(&self) -> Vec<(ScheduleId, Schedule)> {
        self.backend.list()
    }

    pub fn claimable(&self, id: ScheduleId) -> Result<Amount, SdkError> {
        let now = self.try_now()?;
        Ok(claimable(&self.schedule(id)?, now))
    }

    /// Pre-claim summary with the simulated fee (RFP Usability 4); see [`pre_claim_summary`].
    /// A public claim always pays the beneficiary: pass `AccountRef::public(beneficiary)`.
    pub fn pre_claim_summary(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
        destination: AccountRef,
    ) -> Result<PreClaimSummary, SdkError> {
        pre_claim_summary(&mut self.backend, id, caller, destination)
    }

    /// The backend, mutably (backend-specific calls: import, balances, ...).
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Claim to whichever destination the core event flag describes.
    pub fn claim(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
        to_private: bool,
    ) -> Result<(Schedule, Amount, Event), SdkError> {
        self.claim_to(id, caller, to_private, None)
    }

    /// `claim`, telling the backend the private `target` only once the claim is valid (a target
    /// left behind by a refused claim must never steer a later one).
    fn claim_to(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
        to_private: bool,
        target: Option<AccountId>,
    ) -> Result<(Schedule, Amount, Event), SdkError> {
        let state = self.schedule(id)?;
        let now = self.try_now()?;
        let (next, _local, event) = claim(&state, caller, now, to_private)?;
        self.backend.set_caller(caller);
        self.backend.set_claim_as_of(now);
        self.backend.clear_public_claim_target();
        if let Some(target) = target {
            self.backend.set_claim_target(target);
        } else {
            self.backend.clear_claim_target();
        }
        self.record(id, &next, event.clone())?;
        // What the ledger did, which on LEZ is what the chain paid. If an RPC node serves a
        // lagging view right after inclusion, fall back to the confirmed local transition.
        let loaded = self.schedule(id)?;
        let after = if loaded.claimed < next.claimed {
            next
        } else {
            loaded
        };
        let amount = after.claimed.saturating_sub(state.claimed);
        Ok((after, amount, event))
    }

    /// Resolve the token-holding account for `(owner, definition)`:
    /// (a) `owner` itself if it holds `definition`, else (b) the fixed ATA account (exists or not).
    pub fn token_account_for(
        &self,
        owner: AccountId,
        definition: AccountId,
    ) -> Result<Option<TokenAccount>, SdkError> {
        self.backend
            .token_account_for(owner, definition)
            .map_err(|error| SdkError::Backend(error.to_string()))
    }

    /// Simulate `ata_core::Message::Create` for `(owner, definition)` paid by `fee_payer` and
    /// report its fee without sending anything.
    pub fn estimate_create_token_account_fee(
        &mut self,
        owner: AccountId,
        definition: AccountId,
        fee_payer: AccountId,
    ) -> Result<Option<FeeEstimate>, SdkError> {
        self.backend
            .estimate_create_token_account_fee(owner, definition, fee_payer)
            .map_err(|error| SdkError::Backend(error.to_string()))
    }

    /// Create the fixed token account (ATA) for `(owner, definition)`, paid by `fee_payer`.
    pub fn create_token_account(
        &mut self,
        owner: AccountId,
        definition: AccountId,
        fee_payer: AccountId,
    ) -> Result<AccountId, SdkError> {
        self.backend
            .create_token_account(owner, definition, fee_payer)
            .map_err(|error| SdkError::Backend(error.to_string()))
    }

    /// Claim to a public account: for a native LEZ schedule, pays the beneficiary directly; for a
    /// token schedule when the backend resolves `token_account_for(caller, token)`, pays that
    /// account (either `caller` itself if it holds the token, or the fixed ATA receive account).
    pub fn claim_public(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
    ) -> Result<(Schedule, Amount, Event), SdkError> {
        let state = self.schedule(id)?;
        if state.token != [0u8; 32] {
            if let Some(ta) = self
                .backend
                .token_account_for(caller, state.token)
                .map_err(|error| SdkError::Backend(error.to_string()))?
            {
                return self.claim_public_to(id, caller, ta.account);
            }
        }
        self.backend.clear_public_claim_target();
        self.claim(id, caller, false)
    }

    /// Claim publicly to an explicit public destination account (e.g. a token's dedicated account
    /// in the receiver's wallet), signed by `caller` (the schedule's beneficiary).
    pub fn claim_public_to(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
        destination: AccountId,
    ) -> Result<(Schedule, Amount, Event), SdkError> {
        crate::lez::check_sink_claim_destination(destination, None)
            .map_err(|error| SdkError::Backend(error.to_string()))?;
        let state = self.schedule(id)?;
        let now = self.try_now()?;
        let (next, _local, event) = claim(&state, caller, now, false)?;
        self.backend.set_caller(caller);
        self.backend.set_claim_as_of(now);
        self.backend.clear_claim_target();
        if destination != caller {
            self.backend.set_public_claim_target(destination);
        } else {
            self.backend.clear_public_claim_target();
        }
        self.record(id, &next, event.clone())?;
        let loaded = self.schedule(id)?;
        let after = if loaded.claimed < next.claimed {
            next
        } else {
            loaded
        };
        let amount = after.claimed.saturating_sub(state.claimed);
        Ok((after, amount, event))
    }

    /// Claim to a private account, refusing a target that is not private
    /// (RFP Privacy 3). Nothing is recorded when validation fails.
    pub fn claim_private(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
        target: AccountRef,
    ) -> Result<(Schedule, Amount, Event), SdkError> {
        if target.kind != AccountKind::Private {
            return Err(SdkError::TargetNotPrivate { account: target.id });
        }
        // The LEZ backend sends to a one-time alias of this account (and checks with the wallet
        // that it is private); other backends ignore the target.
        self.claim_to(id, caller, true, Some(target.id))
    }

    pub fn cancel(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
    ) -> Result<(Schedule, Amount, Event), SdkError> {
        let state = self.schedule(id)?;
        let now = self.try_now()?;
        let (next, _local, event) = cancel(&state, caller, now)?;
        self.backend.set_caller(caller);
        self.record(id, &next, event.clone())?;
        let after = self.schedule(id)?;
        let refund = after.cancelled.as_ref().map_or(0, |record| {
            state.total.saturating_sub(record.vested_at_cancel)
        });
        Ok((after, refund, event))
    }

    pub fn make_irrevocable(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
    ) -> Result<(Schedule, Event), SdkError> {
        let state = self.schedule(id)?;
        let now = self.try_now()?;
        let (next, event) = make_irrevocable(&state, caller, now)?;
        self.backend.set_caller(caller);
        self.record(id, &next, event.clone())?;
        Ok((next, event))
    }

    pub fn signal_milestone(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
        index: usize,
    ) -> Result<(Schedule, Amount, Event), SdkError> {
        let state = self.schedule(id)?;
        let now = self.try_now()?;
        let (next, amount, event) = signal_milestone(&state, caller, index, now)?;
        self.backend.set_caller(caller);
        self.record(id, &next, event.clone())?;
        Ok((next, amount, event))
    }

    pub fn transfer_beneficiary(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
        new_beneficiary: AccountId,
    ) -> Result<(Schedule, Event), SdkError> {
        crate::lez::check_sink_beneficiary(new_beneficiary, None, &[])
            .map_err(|error| SdkError::Backend(error.to_string()))?;
        let state = self.schedule(id)?;
        let now = self.try_now()?;
        let (next, event) = transfer_beneficiary(&state, caller, new_beneficiary, now)?;
        self.backend.set_caller(caller);
        self.record(id, &next, event.clone())?;
        Ok((next, event))
    }

    /// Add `amount` native LEZ (`>= per_claim`) to an active sponsored token schedule's fee float
    /// (`per_claim > 0`), signed and funded by `payer`. Refuses before building if the schedule is
    /// native, cancelled, fully claimed, or already float-withdrawable by the creator (P-03).
    /// Top-ups are non-refundable to `payer`; any remaining float belongs to `schedule.creator`.
    /// Returns the new float balance.
    pub fn top_up_float(
        &mut self,
        id: ScheduleId,
        payer: AccountId,
        amount: Amount,
    ) -> Result<Amount, SdkError> {
        if amount == 0 {
            return Err(SdkError::Core(vesting_core::VestingError::ZeroFloatAmount));
        }
        let state = self.schedule(id)?;
        let now = self.try_now()?;
        if state.token == [0u8; 32] {
            return Err(SdkError::Core(vesting_core::VestingError::NoFloatSponsor));
        }
        if state.cancelled.is_some() {
            return Err(SdkError::Core(
                vesting_core::VestingError::FloatTopUpCancelled,
            ));
        }
        if state.claimed >= state.total {
            return Err(SdkError::Core(
                vesting_core::VestingError::FloatTopUpFullyClaimed,
            ));
        }
        if vesting_core::can_withdraw_float(&state, now) {
            return Err(SdkError::Core(
                vesting_core::VestingError::FloatTopUpAlreadyWithdrawable,
            ));
        }
        self.backend
            .top_up_float(id, payer, amount)
            .map_err(|error| SdkError::Backend(error.to_string()))
    }

    /// Withdraw the whole remaining fee float of schedule `id` to its creator (`caller` must be
    /// the creator). The float goes back to the creator automatically with the last claim (a later
    /// `WithdrawFloat` gets code 29); this call exists for tokens left unclaimed for more than 365
    /// days past `end` or `cancel.at` (or, for an uncancelled milestone schedule, 365 days with no
    /// change). Returns the withdrawn native LEZ amount.
    pub fn withdraw_float(
        &mut self,
        id: ScheduleId,
        caller: AccountId,
    ) -> Result<Amount, SdkError> {
        let state = self.schedule(id)?;
        let now = self.try_now()?;
        if caller != state.creator {
            return Err(SdkError::Core(vesting_core::VestingError::NotCreator));
        }
        if !vesting_core::can_withdraw_float(&state, now) {
            return Err(SdkError::Core(
                vesting_core::VestingError::FloatNotWithdrawable,
            ));
        }
        self.backend
            .withdraw_float(id, caller)
            .map_err(|error| SdkError::Backend(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::BackendError;
    use std::collections::BTreeMap;
    use vesting_core::ScheduleKind;

    struct RecordingBackend {
        now: Timestamp,
        next: ScheduleId,
        schedules: BTreeMap<ScheduleId, Schedule>,
        fail_estimate: bool,
        public_target: Option<AccountId>,
        private_target: Option<AccountId>,
        submitted_public_targets: Vec<Option<AccountId>>,
        submitted_private_targets: Vec<Option<AccountId>>,
    }

    impl RecordingBackend {
        fn new(now: Timestamp) -> Self {
            Self {
                now,
                next: 1,
                schedules: BTreeMap::new(),
                fail_estimate: false,
                public_target: None,
                private_target: None,
                submitted_public_targets: Vec::new(),
                submitted_private_targets: Vec::new(),
            }
        }
    }

    impl Backend for RecordingBackend {
        fn now(&self) -> Timestamp {
            self.now
        }

        fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
            self.schedules
                .get(&id)
                .cloned()
                .ok_or(BackendError::NotFound(id))
        }

        fn store(&mut self, id: ScheduleId, schedule: &Schedule) -> Result<(), BackendError> {
            self.schedules.insert(id, schedule.clone());
            Ok(())
        }

        fn next_id(&mut self) -> ScheduleId {
            let id = self.next;
            self.next += 1;
            id
        }

        fn list(&self) -> Vec<(ScheduleId, Schedule)> {
            self.schedules
                .iter()
                .map(|(id, s)| (*id, s.clone()))
                .collect()
        }

        fn submit(&mut self, event: &Event) -> Result<(), BackendError> {
            if matches!(event, Event::Claimed { .. }) {
                self.submitted_public_targets
                    .push(self.public_target.take());
                self.submitted_private_targets
                    .push(self.private_target.take());
            }
            Ok(())
        }

        fn set_claim_target(&mut self, target: [u8; 32]) {
            self.private_target = Some(target);
        }

        fn clear_claim_target(&mut self) {
            self.private_target = None;
        }

        fn set_public_claim_target(&mut self, target: [u8; 32]) {
            self.public_target = Some(target);
        }

        fn clear_public_claim_target(&mut self) {
            self.public_target = None;
        }

        fn estimate_fee(
            &mut self,
            _id: ScheduleId,
            _state: &Schedule,
            _event: &Event,
        ) -> Result<Option<FeeEstimate>, BackendError> {
            if self.fail_estimate {
                // Intentionally does NOT take queued targets, simulating an early wallet error.
                return Err(BackendError::Io("wallet locked".into()));
            }
            self.public_target = None;
            self.private_target = None;
            Ok(None)
        }
    }

    #[test]
    fn failed_estimate_does_not_steer_later_claim_destination() {
        let creator = [0x01; 32];
        let beneficiary = [0x02; 32];
        let earlier_dest = [0x33; 32];
        let backend = RecordingBackend::new(500);
        let mut client = Client::new(backend);

        let params = CreateParams {
            creator,
            beneficiary,
            token: [0; 32],
            total: 1_000,
            kind: ScheduleKind::Linear {
                start: 0,
                end: 1_000,
            },
            cancelable: Some(true),
            transferable: Some(false),
            cancel_authority: None,
            milestone_authority: None,
        };
        let (id1, _, _) = client.create(params.clone()).unwrap();
        let (id2, _, _) = client.create(params).unwrap();

        // Estimate fails after queueing public destination `earlier_dest`.
        client.backend_mut().fail_estimate = true;
        let err = client
            .pre_claim_summary(id1, beneficiary, AccountRef::public(earlier_dest))
            .unwrap_err();
        assert!(matches!(err, SdkError::Backend(_)), "{err:?}");

        // A subsequent plain claim with no explicit destination must go to the default (`None`),
        // not `earlier_dest`.
        client.claim(id2, beneficiary, false).unwrap();
        assert_eq!(client.backend().submitted_public_targets, vec![None]);
        assert_eq!(client.backend().submitted_private_targets, vec![None]);

        // Same check for a failed private estimate followed by a claim with no private target.
        let private_dest = [0x44; 32];
        let err = client
            .pre_claim_summary(id1, beneficiary, AccountRef::private(private_dest))
            .unwrap_err();
        assert!(matches!(err, SdkError::Backend(_)), "{err:?}");
        client.claim(id1, beneficiary, true).unwrap();
        assert_eq!(client.backend().submitted_public_targets, vec![None, None]);
        assert_eq!(client.backend().submitted_private_targets, vec![None, None]);
    }

    #[test]
    fn v05_client_refuses_zero_beneficiary_and_zero_claim_destination() {
        let creator = [0x01; 32];
        let beneficiary = [0x02; 32];
        let mut client = Client::new(RecordingBackend::new(500));

        let bad_params = CreateParams {
            creator,
            beneficiary: [0u8; 32],
            token: [0; 32],
            total: 1_000,
            kind: ScheduleKind::Linear {
                start: 0,
                end: 1_000,
            },
            cancelable: Some(true),
            transferable: Some(true),
            cancel_authority: None,
            milestone_authority: None,
        };
        let err = client.create(bad_params.clone()).unwrap_err();
        assert!(err.to_string().contains("zero address"), "{err}");
        let err = client.create_batch(vec![bad_params]).unwrap_err();
        assert!(err.to_string().contains("zero address"), "{err}");

        let ok_params = CreateParams {
            creator,
            beneficiary,
            token: [0; 32],
            total: 1_000,
            kind: ScheduleKind::Linear {
                start: 0,
                end: 1_000,
            },
            cancelable: Some(true),
            transferable: Some(true),
            cancel_authority: None,
            milestone_authority: None,
        };
        let (id, _, _) = client.create(ok_params).unwrap();
        let err = client
            .transfer_beneficiary(id, beneficiary, [0u8; 32])
            .unwrap_err();
        assert!(err.to_string().contains("zero address"), "{err}");
        let err = client
            .claim_public_to(id, beneficiary, [0u8; 32])
            .unwrap_err();
        assert!(err.to_string().contains("zero address"), "{err}");
    }
}
