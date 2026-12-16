//! SDK tests against an in-memory backend.

use std::collections::BTreeMap;
use vesting_core::*;
use vesting_sdk::*;

#[derive(Default)]
struct MemoryBackend {
    now: Timestamp,
    clock_error: Option<String>,
    next_id: ScheduleId,
    schedules: BTreeMap<ScheduleId, Schedule>,
    events: Vec<Event>,
    /// What `estimate_fee` answers (`None`: no fees, like a local ledger).
    fee: Option<FeeEstimate>,
    /// What the last `estimate_fee` was asked to simulate.
    estimated: Vec<(ScheduleId, Event, Option<[u8; 32]>)>,
    caller: Option<[u8; 32]>,
    target: Option<[u8; 32]>,
    claim_as_of: Option<Timestamp>,
}

impl MemoryBackend {
    fn new(now: Timestamp) -> Self {
        Self {
            now,
            ..Self::default()
        }
    }
}

impl Backend for MemoryBackend {
    fn now(&self) -> Timestamp {
        self.now
    }
    fn try_now(&self) -> Result<Timestamp, BackendError> {
        if let Some(error) = &self.clock_error {
            return Err(BackendError::Io(error.clone()));
        }
        Ok(self.now)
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
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    fn list(&self) -> Vec<(ScheduleId, Schedule)> {
        self.schedules
            .iter()
            .map(|(id, state)| (*id, state.clone()))
            .collect()
    }
    fn submit(&mut self, event: &Event) -> Result<(), BackendError> {
        self.events.push(event.clone());
        Ok(())
    }
    fn set_caller(&mut self, caller: [u8; 32]) {
        self.caller = Some(caller);
    }
    fn set_claim_target(&mut self, target: [u8; 32]) {
        self.target = Some(target);
    }
    fn set_claim_as_of(&mut self, as_of: Timestamp) {
        self.claim_as_of = Some(as_of);
    }
    fn estimate_fee(
        &mut self,
        id: ScheduleId,
        _state: &Schedule,
        event: &Event,
    ) -> Result<Option<FeeEstimate>, BackendError> {
        self.estimated.push((id, event.clone(), self.target.take()));
        Ok(self.fee.clone())
    }
}

const A: AccountId = [1u8; 32];
const B: AccountId = [2u8; 32];
const C: AccountId = [3u8; 32];

fn linear_params(total: Amount, start: Timestamp, end: Timestamp) -> CreateParams {
    CreateParams::linear(A, B, [9u8; 32], total, start, end)
}

#[test]
fn full_linear_lifecycle_through_sdk() {
    let mut client = Client::new(MemoryBackend::new(500));
    let (id, state, event) = client.create(linear_params(1_000, 0, 1_000)).unwrap();
    assert_eq!(id, 0);
    assert_eq!(state.total, 1_000);
    assert!(matches!(event, Event::Created { at: 500, .. }));

    assert_eq!(client.claimable(id).unwrap(), 500);
    let summary = client
        .pre_claim_summary(id, B, AccountRef::public(B))
        .unwrap();
    assert_eq!(summary.claimable, 500);
    // A local ledger charges no fee: the estimate is 0 and there is nothing to check.
    assert_eq!(summary.estimated_fee, 0);
    assert_eq!(summary.fee, None);
    assert_eq!(summary.fee_covered, None);
    assert_eq!(summary.destination_kind, AccountKind::Public);
    assert!(summary.next_unlock.is_some());

    let (next, amount, event) = client.claim_public(id, B).unwrap();
    assert_eq!(amount, 500);
    assert_eq!(next.claimed, 500);
    assert!(matches!(
        event,
        Event::Claimed {
            to_private: false,
            ..
        }
    ));

    let (cancelled, refund, _) = client.cancel(id, A).unwrap();
    assert_eq!(refund, 500);
    // Cancellation froze vested at 500, which was already claimed.
    let error = client.claim_public(id, B).unwrap_err();
    assert_eq!(
        error,
        SdkError::Core(VestingError::NothingClaimable {
            next_unlock: None,
            reason: WaitingFor::CancelledAndFullyClaimed,
        })
    );
    assert_eq!(client.show(id).unwrap(), cancelled);

    assert_eq!(client.list().len(), 1);
    assert_eq!(client.backend().events.len(), 3);
}

#[test]
fn claim_private_refuses_a_public_target() {
    let mut client = Client::new(MemoryBackend::new(500));
    let (id, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();

    let summary = client
        .pre_claim_summary(id, B, AccountRef::private(C))
        .unwrap();
    assert_eq!(summary.destination_kind, AccountKind::Private);

    let error = client
        .claim_private(id, B, AccountRef::public(C))
        .unwrap_err();
    assert_eq!(error.code(), 1001);
    assert!(error.message().contains("public account"));
    // Validation failed before any state change.
    assert_eq!(client.claimable(id).unwrap(), 500);
    assert_eq!(client.backend().events.len(), 1); // only the create event

    let (_, amount, event) = client.claim_private(id, B, AccountRef::private(C)).unwrap();
    assert_eq!(amount, 500);
    assert!(matches!(
        event,
        Event::Claimed {
            to_private: true,
            ..
        }
    ));
}

#[test]
fn milestone_lifecycle_through_sdk() {
    let mut client = Client::new(MemoryBackend::new(0));
    let params = CreateParams {
        kind: ScheduleKind::Milestone {
            tranches: vec![40, 60],
        },
        ..linear_params(100, 0, 1)
    };
    let (id, _, _) = client.create(params).unwrap();

    let error = client.claim_public(id, B).unwrap_err();
    assert_eq!(
        error,
        SdkError::Core(VestingError::NothingClaimable {
            next_unlock: None,
            reason: WaitingFor::Milestone,
        })
    );
    let summary = client
        .pre_claim_summary(id, B, AccountRef::public(B))
        .unwrap();
    assert_eq!(summary.claimable, 0);
    assert_eq!(summary.next_unlock, None);
    // Nothing claimable: nothing to simulate.
    assert!(client.backend().estimated.is_empty());

    let (_, amount, _) = client.signal_milestone(id, A, 0).unwrap();
    assert_eq!(amount, 40);
    assert_eq!(client.claim_public(id, B).unwrap().1, 40);
    assert_eq!(client.signal_milestone(id, A, 0).unwrap_err().code(), 18);
    assert_eq!(client.signal_milestone(id, A, 1).unwrap().1, 60);
    assert_eq!(client.claim_public(id, B).unwrap().1, 60);
}

#[test]
fn batch_create_irrevocable_and_transfer_through_sdk() {
    let mut client = Client::new(MemoryBackend::new(5));
    let params = vec![
        linear_params(10, 0, 10),
        CreateParams {
            transferable: Some(true),
            ..linear_params(20, 0, 10)
        },
    ];
    let created = client.create_batch(params).unwrap();
    assert_eq!(created.len(), 2);
    assert_eq!(client.list().len(), 2);

    let (_, _) = client.make_irrevocable(1, A).unwrap();
    assert_eq!(client.cancel(1, A).unwrap_err().code(), 14);

    assert_eq!(client.transfer_beneficiary(0, B, C).unwrap_err().code(), 20);
    let (_, event) = client.transfer_beneficiary(1, B, C).unwrap();
    assert!(matches!(event, Event::BeneficiaryTransferred { new, .. } if new == C));
    assert_eq!(client.claim_public(1, B).unwrap_err().code(), 10);
    assert_eq!(client.claim_public(1, C).unwrap().1, 10);
}

fn chain_fee(fee: Amount, available: Option<Amount>, payer: FeePayer) -> FeeEstimate {
    FeeEstimate {
        fee,
        reserve: fee * 2,
        payer,
        available,
        revert_reason: None,
    }
}

#[test]
fn the_summary_carries_the_simulated_fee_and_sends_nothing() {
    let mut backend = MemoryBackend::new(500);
    backend.fee = Some(chain_fee(1_234, Some(10_000), FeePayer::Caller));
    let mut client = Client::new(backend);
    let (id, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();

    let summary = client
        .pre_claim_summary(id, B, AccountRef::public(B))
        .unwrap();
    assert_eq!(summary.claimable, 500);
    assert_eq!(summary.estimated_fee, 1_234);
    assert_eq!(summary.fee_covered, Some(true));
    assert_eq!(summary.fee.as_ref().unwrap().payer, FeePayer::Caller);
    // The very claim was simulated: schedule 0, by B, for the 500 vested now, to a public account.
    let (sim_id, event, target) = client.backend().estimated[0].clone();
    assert_eq!(sim_id, id);
    assert_eq!(target, None);
    assert!(matches!(
        event,
        Event::Claimed {
            amount: 500,
            to_private: false,
            ..
        }
    ));
    // Nothing was stored or submitted.
    assert_eq!(client.backend().events.len(), 1);
    assert_eq!(client.claimable(id).unwrap(), 500);
}

#[test]
fn a_private_summary_simulates_the_private_claim_and_checks_the_payer() {
    let mut backend = MemoryBackend::new(500);
    // The private target would hold less than the fee: the check says so before any claim.
    backend.fee = Some(chain_fee(900, Some(899), FeePayer::ClaimTarget));
    let mut client = Client::new(backend);
    let (id, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();

    let summary = client
        .pre_claim_summary(id, B, AccountRef::private(C))
        .unwrap();
    assert_eq!(summary.estimated_fee, 900);
    assert_eq!(summary.fee_covered, Some(false));
    let (_, event, target) = client.backend().estimated[0].clone();
    assert_eq!(target, Some(C));
    assert!(matches!(
        event,
        Event::Claimed {
            to_private: true,
            ..
        }
    ));

    // A caller who may not claim gets the claim's own error, not a fee.
    let error = client
        .pre_claim_summary(id, C, AccountRef::public(C))
        .unwrap_err();
    assert_eq!(error.code(), 10);
}

#[test]
fn a_refused_claim_leaves_no_private_target_behind() {
    // Before the cliff nothing is claimable: the private claim is refused, and the backend must
    // not keep its target for the next (public) claim.
    let mut client = Client::new(MemoryBackend::new(100));
    let params = CreateParams {
        kind: ScheduleKind::CliffLinear {
            start: 0,
            cliff: 500,
            end: 1_000,
        },
        ..linear_params(1_000, 0, 1_000)
    };
    let (id, _, _) = client.create(params).unwrap();
    assert_eq!(
        client
            .claim_private(id, B, AccountRef::private(C))
            .unwrap_err()
            .code(),
        9
    );
    assert_eq!(client.backend().target, None);
    // A caller who may not claim: the summary refuses before naming a target.
    let mut backend = MemoryBackend::new(500);
    backend.fee = Some(chain_fee(1, Some(10), FeePayer::ClaimTarget));
    let mut client = Client::new(backend);
    let (id, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();
    assert_eq!(
        client
            .pre_claim_summary(id, C, AccountRef::private(C))
            .unwrap_err()
            .code(),
        10
    );
    assert_eq!(client.backend().target, None);
    // A valid private claim still names its target.
    client.claim_private(id, B, AccountRef::private(C)).unwrap();
    assert_eq!(client.backend().target, Some(C));
}

#[test]
fn a_public_payer_needs_the_reserve_a_private_one_the_fee() {
    // Public: admission holds the reserve (2 000 here), so 1 500 is not enough for a 1 000 fee.
    let mut backend = MemoryBackend::new(500);
    backend.fee = Some(chain_fee(1_000, Some(1_500), FeePayer::Caller));
    let mut client = Client::new(backend);
    let (id, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();
    let summary = client
        .pre_claim_summary(id, B, AccountRef::public(B))
        .unwrap();
    assert_eq!(summary.fee_covered, Some(false));
    assert_eq!(summary.fee.as_ref().unwrap().needed(), 2_000);
    // Private: LEZ clamps the reserve to the payer's balance; the fee is what must be there.
    let estimate = chain_fee(1_000, Some(1_500), FeePayer::ClaimTarget);
    assert_eq!(estimate.needed(), 1_000);
    assert_eq!(estimate.covered(), Some(true));
    assert_eq!(chain_fee(1_000, None, FeePayer::Caller).covered(), None);
}

#[test]
fn private_claim_fee_estimate_uses_pre_existing_balance_and_real_payer_kind() {
    // Public fallback (beneficiary pays): needs reserve.max(fee), never adds `brings`.
    let public_fallback = FeeEstimate::for_private_claim(1_000, 2_000, false, 50_000);
    assert_eq!(public_fallback.payer, FeePayer::Caller);
    assert_eq!(public_fallback.needed(), 2_000);
    assert_eq!(public_fallback.covered(), Some(true));

    let public_short = FeeEstimate::for_private_claim(1_000, 2_000, false, 1_500);
    assert_eq!(public_short.payer, FeePayer::Caller);
    assert_eq!(public_short.covered(), Some(false));

    // Pre-funded private payer: needs fee, uses pre-existing balance (0 fails even if claim > fee).
    let private_zero = FeeEstimate::for_private_claim(1_000, 2_000, true, 0);
    assert_eq!(private_zero.payer, FeePayer::ClaimTarget);
    assert_eq!(private_zero.needed(), 1_000);
    assert_eq!(private_zero.covered(), Some(false));

    let private_funded = FeeEstimate::for_private_claim(1_000, 2_000, true, 1_200);
    assert_eq!(private_funded.payer, FeePayer::ClaimTarget);
    assert_eq!(private_funded.covered(), Some(true));
}

#[test]
fn failed_clock_read_aborts_summary_and_client_ops_instead_of_using_zero() {
    let mut client = Client::new(MemoryBackend::new(500));
    let (id, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();

    client.backend_mut().clock_error = Some("could not read the chain's clock".into());
    for err in [
        client
            .pre_claim_summary(id, B, AccountRef::private(C))
            .unwrap_err(),
        client.claimable(id).unwrap_err(),
        client.claim_public(id, B).unwrap_err(),
        client
            .claim_private(id, B, AccountRef::private(C))
            .unwrap_err(),
        client.cancel(id, A).unwrap_err(),
        client.create(linear_params(100, 0, 100)).unwrap_err(),
    ] {
        assert_eq!(err.code(), 1000, "expected Backend error, got {err:?}");
        assert!(err.message().contains("clock"), "{err}");
    }
}

#[test]
fn claim_passes_raw_clock_as_of_when_clock_steps_backwards() {
    let mut client = Client::new(MemoryBackend::new(600));
    let (id, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();
    // Cancel at 600 so last_time = 600 and vested_at_cancel = 600 (nothing claimed yet).
    client.cancel(id, A).unwrap();

    // Canonical clock steps backwards to 550 (< last_time 600).
    client.backend_mut().now = 550;
    let (_, amount, event) = client.claim_public(id, B).unwrap();
    assert_eq!(amount, 600);
    assert!(matches!(event, Event::Claimed { at: 600, .. }));
    // Backend receives raw clock 550 for ClaimAsOf.as_of so timestamp_window(550..) stays valid.
    assert_eq!(client.backend().claim_as_of, Some(550));
}

#[test]
fn non_canonical_token_program_error_has_stable_code_and_plain_message() {
    let err = SdkError::NonCanonicalTokenProgram {
        program: [0x11; 32],
        expected: Some([0x22; 32]),
    };
    assert_eq!(err.code(), 1002);
    assert!(err
        .message()
        .starts_with("Vest only accepts tokens made with the network's token program"));
    let uninit = SdkError::NonCanonicalTokenProgram {
        program: [0x11; 32],
        expected: None,
    };
    assert_eq!(uninit.code(), 1002);
    assert!(uninit.message().contains("not initialized"));
}

#[test]
fn client_clears_public_claim_target_when_destination_is_caller() {
    #[derive(Default)]
    struct TrackingBackend {
        inner: MemoryBackend,
        public_claim_target: Option<AccountId>,
        fail_estimate: bool,
        last_public_dest: Option<AccountId>,
    }

    impl Backend for TrackingBackend {
        fn now(&self) -> Timestamp {
            self.inner.now()
        }
        fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
            self.inner.load(id)
        }
        fn store(&mut self, id: ScheduleId, schedule: &Schedule) -> Result<(), BackendError> {
            self.inner.store(id, schedule)
        }
        fn next_id(&mut self) -> ScheduleId {
            self.inner.next_id()
        }
        fn list(&self) -> Vec<(ScheduleId, Schedule)> {
            self.inner.list()
        }
        fn set_caller(&mut self, caller: [u8; 32]) {
            self.inner.set_caller(caller);
        }
        fn set_public_claim_target(&mut self, target: [u8; 32]) {
            self.public_claim_target = Some(target);
        }
        fn clear_public_claim_target(&mut self) {
            self.public_claim_target = None;
        }
        fn estimate_fee(
            &mut self,
            _id: ScheduleId,
            _state: &Schedule,
            _event: &Event,
        ) -> Result<Option<FeeEstimate>, BackendError> {
            if self.fail_estimate {
                return Err(BackendError::Io("transient RPC failure".into()));
            }
            let _ = self.public_claim_target.take();
            Ok(None)
        }
        fn submit(&mut self, event: &Event) -> Result<(), BackendError> {
            if matches!(
                event,
                Event::Claimed {
                    to_private: false,
                    ..
                }
            ) {
                self.last_public_dest = Some(self.public_claim_target.take().unwrap_or(B));
            }
            self.inner.submit(event)
        }
    }

    let mut backend = TrackingBackend {
        inner: MemoryBackend::new(500),
        ..Default::default()
    };
    backend.fail_estimate = true;
    let mut client = Client::new(backend);
    let (id1, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();
    let (id2, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();
    let (id3, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();

    // 1. Even if a backend left public_claim_target set after a failed pre_claim_summary,
    // Client::claim_public clears it so payout goes to the caller (B), not C.
    assert!(client
        .pre_claim_summary(id1, B, AccountRef::public(C))
        .is_err());
    client.claim_public(id2, B).unwrap();
    assert_eq!(client.backend().last_public_dest, Some(B));

    // 2. Client::claim_public_to(id, B, B) also clears any stale public_claim_target.
    assert!(client
        .pre_claim_summary(id1, B, AccountRef::public(C))
        .is_err());
    client.claim_public_to(id3, B, B).unwrap();
    assert_eq!(client.backend().last_public_dest, Some(B));

    // 3. pre_claim_summary with destination == caller clears a stale public_claim_target.
    assert!(client
        .pre_claim_summary(id1, B, AccountRef::public(C))
        .is_err());
    assert!(client
        .pre_claim_summary(id1, B, AccountRef::public(B))
        .is_err());
    assert_eq!(client.backend().public_claim_target, None);
}

#[test]
fn token_batch_over_60_is_refused_statically_while_60_and_native_61_succeed() {
    let mut client = Client::new(MemoryBackend::new(100));
    let token_row = || CreateParams {
        token: [0x55; 32],
        ..linear_params(1_000, 0, 1_000)
    };

    // 61 token schedules: statically refused before core/backend.
    let too_many: Vec<CreateParams> = (0..61).map(|_| token_row()).collect();
    let err = client.create_batch(too_many).unwrap_err();
    assert_eq!(
        err.message(),
        "A token batch carries at most 60 schedules (the chain fits 63). Split the batch."
    );
    assert_eq!(err.code(), 1003);
    assert!(client.list().is_empty());

    // 60 token schedules: allowed.
    let sixty_tokens: Vec<CreateParams> = (0..60).map(|_| token_row()).collect();
    assert_eq!(client.create_batch(sixty_tokens).unwrap().len(), 60);

    // 61 native schedules: allowed (client-side native limit is MAX_NATIVE_BATCH = 120;
    // on-chain core::MAX_BATCH = 140).
    let sixty_one_native: Vec<CreateParams> = (0..61)
        .map(|_| CreateParams {
            token: [0; 32],
            ..linear_params(1_000, 0, 1_000)
        })
        .collect();
    assert_eq!(client.create_batch(sixty_one_native).unwrap().len(), 61);

    // 121 native schedules: refused statically by SDK (code 1004) even though core::MAX_BATCH is 140.
    let too_many_native: Vec<CreateParams> = (0..121)
        .map(|_| CreateParams {
            token: [0; 32],
            ..linear_params(1_000, 0, 1_000)
        })
        .collect();
    let err = client.create_batch(too_many_native).unwrap_err();
    assert_eq!(err.code(), 1004);
    assert!(err.message().contains("120"), "{err}");
}

#[test]
fn client_top_up_float_refuses_cancelled_fully_claimed_native_and_past_delay_before_backend() {
    let mut client = Client::new(MemoryBackend::new(500));
    let (tok_id, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();
    let (nat_id, _, _) = client
        .create(CreateParams::linear(A, B, [0; 32], 1_000, 0, 1_000))
        .unwrap();

    // Zero amount -> code 26.
    assert_eq!(client.top_up_float(tok_id, C, 0).unwrap_err().code(), 26);
    // Native schedule -> code 27.
    assert_eq!(client.top_up_float(nat_id, C, 500).unwrap_err().code(), 27);

    // At 30d + 1 ms and at exact 365d past end: NOT yet withdrawable (30-day rule removed;
    // Client passes core check and reaches MemoryBackend, which does not implement float storage).
    client.backend_mut().now = 1_000 + 30 * 24 * 60 * 60 * 1_000 + 1;
    assert_eq!(
        client.top_up_float(tok_id, C, 500).unwrap_err().code(),
        1000
    );
    assert_eq!(client.withdraw_float(tok_id, A).unwrap_err().code(), 30);

    client.backend_mut().now = 1_000 + FLOAT_WITHDRAW_DELAY_MS;
    assert_eq!(
        client.top_up_float(tok_id, C, 500).unwrap_err().code(),
        1000
    );
    assert_eq!(client.withdraw_float(tok_id, A).unwrap_err().code(), 30);

    // Past 365-day delay -> top-up refused with code 36; withdraw passes core check (reaches backend 1000).
    client.backend_mut().now = 1_000 + FLOAT_WITHDRAW_DELAY_MS + 1;
    assert_eq!(client.top_up_float(tok_id, C, 500).unwrap_err().code(), 36);
    assert_eq!(client.withdraw_float(tok_id, A).unwrap_err().code(), 1000);

    // Cancelled with unclaimed vested tokens -> top-up refused (code 34); withdraw refused until > 365d after cancel.at.
    client.backend_mut().now = 500;
    client.cancel(tok_id, A).unwrap();
    assert_eq!(client.top_up_float(tok_id, C, 500).unwrap_err().code(), 34);
    assert_eq!(client.withdraw_float(tok_id, A).unwrap_err().code(), 30);
    client.backend_mut().now = 500 + FLOAT_WITHDRAW_DELAY_MS;
    assert_eq!(client.withdraw_float(tok_id, A).unwrap_err().code(), 30);
    client.backend_mut().now = 500 + FLOAT_WITHDRAW_DELAY_MS + 1;
    assert_eq!(client.withdraw_float(tok_id, A).unwrap_err().code(), 1000);

    // Fully claimed -> top-up refused (code 35); withdraw passes core check.
    let (full_id, _, _) = client.create(linear_params(1_000, 0, 1_000)).unwrap();
    client.backend_mut().now = 1_000;
    client.claim_public(full_id, B).unwrap();
    assert_eq!(client.top_up_float(full_id, C, 500).unwrap_err().code(), 35);
    assert_eq!(client.withdraw_float(full_id, A).unwrap_err().code(), 1000);
}

#[test]
fn client_token_account_for_routes_default_public_token_claims_and_creates_ata() {
    use vesting_sdk::{FeeEstimate, FeePayer, TokenAccount};

    struct AtaMockBackend {
        inner: MemoryBackend,
        ata_addr: [u8; 32],
        ata_exists: bool,
        owner_holds_token: bool,
        public_claim_target: Option<[u8; 32]>,
        last_public_dest: Option<[u8; 32]>,
        created_calls: Vec<([u8; 32], [u8; 32], [u8; 32])>,
    }

    impl Backend for AtaMockBackend {
        fn now(&self) -> u64 {
            self.inner.now()
        }
        fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
            self.inner.load(id)
        }
        fn store(&mut self, id: ScheduleId, schedule: &Schedule) -> Result<(), BackendError> {
            self.inner.store(id, schedule)
        }
        fn next_id(&mut self) -> ScheduleId {
            self.inner.next_id()
        }
        fn list(&self) -> Vec<(ScheduleId, Schedule)> {
            self.inner.list()
        }
        fn set_public_claim_target(&mut self, target: [u8; 32]) {
            self.public_claim_target = Some(target);
        }
        fn clear_public_claim_target(&mut self) {
            self.public_claim_target = None;
        }
        fn submit(&mut self, event: &Event) -> Result<(), BackendError> {
            if matches!(
                event,
                Event::Claimed {
                    to_private: false,
                    ..
                }
            ) {
                self.last_public_dest = Some(self.public_claim_target.take().unwrap_or(B));
            }
            self.inner.submit(event)
        }
        fn token_account_for(
            &self,
            owner: [u8; 32],
            _definition: [u8; 32],
        ) -> Result<Option<TokenAccount>, BackendError> {
            if self.owner_holds_token {
                Ok(Some(TokenAccount {
                    account: owner,
                    exists: true,
                    balance: 77,
                    is_ata: false,
                }))
            } else {
                Ok(Some(TokenAccount {
                    account: self.ata_addr,
                    exists: self.ata_exists,
                    balance: if self.ata_exists { 10 } else { 0 },
                    is_ata: true,
                }))
            }
        }
        fn estimate_create_token_account_fee(
            &mut self,
            _owner: [u8; 32],
            _definition: [u8; 32],
            _fee_payer: [u8; 32],
        ) -> Result<Option<FeeEstimate>, BackendError> {
            Ok(Some(FeeEstimate {
                fee: 500_000,
                reserve: 625_000,
                payer: FeePayer::Caller,
                available: Some(2_000_000),
                revert_reason: None,
            }))
        }
        fn create_token_account(
            &mut self,
            owner: [u8; 32],
            definition: [u8; 32],
            fee_payer: [u8; 32],
        ) -> Result<[u8; 32], BackendError> {
            self.created_calls.push((owner, definition, fee_payer));
            self.ata_exists = true;
            Ok(self.ata_addr)
        }
    }

    let tok = [0x88; 32];
    let ata = [0x99; 32];
    let mut client = Client::new(AtaMockBackend {
        inner: MemoryBackend::new(500),
        ata_addr: ata,
        ata_exists: false,
        owner_holds_token: false,
        public_claim_target: None,
        last_public_dest: None,
        created_calls: Vec::new(),
    });

    // Before creation: fixed account does not exist yet.
    let before = client.token_account_for(B, tok).unwrap().unwrap();
    assert_eq!(
        before,
        TokenAccount {
            account: ata,
            exists: false,
            balance: 0,
            is_ata: true,
        }
    );

    // Dry-run fee estimate, then create ATA paid by A.
    let fee = client
        .estimate_create_token_account_fee(B, tok, A)
        .unwrap()
        .unwrap();
    assert_eq!(fee.fee, 500_000);
    assert_eq!(fee.covered(), Some(true));
    let created = client.create_token_account(B, tok, A).unwrap();
    assert_eq!(created, ata);
    assert_eq!(client.backend().created_calls, vec![(B, tok, A)]);

    // After creation: exists = true, and default claim_public routes to the fixed ATA.
    let (id_tok, _, _) = client
        .create(CreateParams {
            token: tok,
            ..linear_params(1_000, 0, 1_000)
        })
        .unwrap();
    client.claim_public(id_tok, B).unwrap();
    assert_eq!(client.backend().last_public_dest, Some(ata));

    // When owner itself holds the token (rule a): claim_public pays owner directly.
    client.backend_mut().owner_holds_token = true;
    let (id_tok2, _, _) = client
        .create(CreateParams {
            token: tok,
            ..linear_params(1_000, 0, 1_000)
        })
        .unwrap();
    client.claim_public(id_tok2, B).unwrap();
    assert_eq!(client.backend().last_public_dest, Some(B));

    // Native LEZ schedule still claims to beneficiary directly regardless of ATA.
    client.backend_mut().owner_holds_token = false;
    let (id_native, _, _) = client
        .create(CreateParams {
            token: [0; 32],
            ..linear_params(1_000, 0, 1_000)
        })
        .unwrap();
    client.claim_public(id_native, B).unwrap();
    assert_eq!(client.backend().last_public_dest, Some(B));
}
