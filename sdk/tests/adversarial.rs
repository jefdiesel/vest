//! Adversarial SDK refusal tests: one test per `VestingError` code (1–23), plus
//! SDK private/public target validation before any transaction is sent.

use std::collections::{BTreeMap, BTreeSet};

use vesting_core::*;
use vesting_sdk::*;

const A: AccountId = [1u8; 32]; // creator
const B: AccountId = [2u8; 32]; // beneficiary
const C: AccountId = [3u8; 32]; // separate cancel authority / second public account
const D: AccountId = [4u8; 32]; // separate milestone authority
const E: AccountId = [5u8; 32]; // stranger
const PRIV: AccountId = [6u8; 32]; // private (shielded) account in the wallet
const TOKEN: TokenId = [9u8; 32];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    next_id: ScheduleId,
    schedules: BTreeMap<ScheduleId, Schedule>,
    events: Vec<Event>,
    sent_txs: usize,
    claim_target: Option<AccountId>,
}

#[derive(Default)]
struct AdversarialBackend {
    now: Timestamp,
    next_id: ScheduleId,
    schedules: BTreeMap<ScheduleId, Schedule>,
    events: Vec<Event>,
    pending: Option<(ScheduleId, Schedule)>,
    sent_txs: usize,
    caller: Option<AccountId>,
    claim_target: Option<AccountId>,
    claim_as_of: Option<Timestamp>,
    private_accounts: BTreeSet<AccountId>,
    enforce_wallet_kinds: bool,
}

impl AdversarialBackend {
    fn new(now: Timestamp) -> Self {
        Self {
            now,
            ..Self::default()
        }
    }

    fn with_wallet_kinds(now: Timestamp, private: &[AccountId]) -> Self {
        Self {
            now,
            private_accounts: private.iter().copied().collect(),
            enforce_wallet_kinds: true,
            ..Self::default()
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            next_id: self.next_id,
            schedules: self.schedules.clone(),
            events: self.events.clone(),
            sent_txs: self.sent_txs,
            claim_target: self.claim_target,
        }
    }

    fn inject_schedule(&mut self, id: ScheduleId, schedule: Schedule) {
        self.schedules.insert(id, schedule);
        if self.next_id <= id {
            self.next_id = id + 1;
        }
    }

    fn ensure_public_role(&self, account: AccountId, role: &str) -> Result<(), BackendError> {
        if self.private_accounts.contains(&account) {
            return Err(BackendError::Io(format!(
                "{role}: a private account cannot hold a schedule role"
            )));
        }
        Ok(())
    }

    fn validate_wallet_kinds(
        &self,
        state: &Schedule,
        event: &Event,
        caller: Option<AccountId>,
        target: Option<AccountId>,
    ) -> Result<(), BackendError> {
        if !self.enforce_wallet_kinds {
            return Ok(());
        }
        if let Some(caller) = caller {
            self.ensure_public_role(caller, "caller")?;
        }
        match event {
            Event::Created { .. } => {
                self.ensure_public_role(state.creator, "creator")?;
                self.ensure_public_role(state.beneficiary, "beneficiary")?;
                self.ensure_public_role(state.cancel_authority, "cancel_authority")?;
                self.ensure_public_role(state.milestone_authority, "milestone_authority")?;
            }
            Event::Claimed { to_private, .. } => {
                if *to_private {
                    let dst = target.unwrap_or(state.beneficiary);
                    if !self.private_accounts.contains(&dst) {
                        return Err(BackendError::Io(
                            "the claim target is not a private account of this wallet".into(),
                        ));
                    }
                } else {
                    self.ensure_public_role(state.beneficiary, "beneficiary")?;
                }
            }
            Event::BeneficiaryTransferred { new, .. } => {
                self.ensure_public_role(*new, "new_beneficiary")?;
            }
            Event::Cancelled { .. }
            | Event::MilestoneSignalled { .. }
            | Event::MadeIrrevocable { .. } => {}
        }
        Ok(())
    }
}

impl Backend for AdversarialBackend {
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
        // Stage write until `submit` succeeds, matching `LezBackend`.
        self.pending = Some((id, schedule.clone()));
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
            .map(|(id, s)| (*id, s.clone()))
            .collect()
    }

    fn set_caller(&mut self, caller: [u8; 32]) {
        self.caller = Some(caller);
    }

    fn set_claim_target(&mut self, target: [u8; 32]) {
        self.claim_target = Some(target);
    }

    fn set_claim_as_of(&mut self, as_of: Timestamp) {
        self.claim_as_of = Some(as_of);
    }

    fn submit(&mut self, event: &Event) -> Result<(), BackendError> {
        let (id, state) = self
            .pending
            .take()
            .ok_or_else(|| BackendError::Io("store() must precede submit()".into()))?;
        let caller = self.caller.take();
        let target = self.claim_target.take();
        self.validate_wallet_kinds(&state, event, caller, target)?;
        self.schedules.insert(id, state);
        self.events.push(event.clone());
        self.sent_txs += 1;
        Ok(())
    }

    fn submit_batch(
        &mut self,
        items: &[(ScheduleId, Schedule, Event)],
    ) -> Result<(), BackendError> {
        let caller = self.caller.take();
        for (_, state, event) in items {
            self.validate_wallet_kinds(state, event, caller, None)?;
        }
        for (id, state, event) in items {
            self.schedules.insert(*id, state.clone());
            self.events.push(event.clone());
        }
        self.sent_txs += 1;
        Ok(())
    }
}

fn linear(total: Amount, start: Timestamp, end: Timestamp) -> CreateParams {
    CreateParams::linear(A, B, TOKEN, total, start, end)
}

fn milestone(tranches: Vec<Amount>) -> CreateParams {
    let total: Amount = tranches.iter().sum();
    CreateParams {
        kind: ScheduleKind::Milestone { tranches },
        ..linear(total, 0, 1)
    }
}

// ── Program refusal codes 1–23 ──────────────────────────────────────────────────────

#[test]
fn refusal_code_01_zero_total() {
    let mut client = Client::new(AdversarialBackend::new(100));
    let before = client.backend().snapshot();
    let err = client.create(linear(0, 0, 1_000)).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::ZeroTotal));
    assert_eq!(err.code(), 1);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_02_invalid_times() {
    let mut client = Client::new(AdversarialBackend::new(100));
    let before = client.backend().snapshot();

    let bad_cases = [
        linear(100, 500, 500),
        linear(100, 600, 500),
        CreateParams {
            kind: ScheduleKind::CliffLinear {
                start: 100,
                cliff: 50,
                end: 200,
            },
            ..linear(100, 100, 200)
        },
        CreateParams {
            kind: ScheduleKind::CliffLinear {
                start: 100,
                cliff: 200,
                end: 200,
            },
            ..linear(100, 100, 200)
        },
    ];
    for params in bad_cases {
        let err = client.create(params).unwrap_err();
        assert_eq!(err, SdkError::Core(VestingError::InvalidTimes));
        assert_eq!(err.code(), 2);
        assert_eq!(client.backend().snapshot(), before);
    }
}

#[test]
fn refusal_code_03_empty_tranches() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let before = client.backend().snapshot();
    let params = CreateParams {
        kind: ScheduleKind::Milestone { tranches: vec![] },
        ..linear(100, 0, 1)
    };
    let err = client.create(params).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::EmptyTranches));
    assert_eq!(err.code(), 3);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_04_too_many_tranches() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let before = client.backend().snapshot();
    let tranches = vec![1u128; MAX_TRANCHES + 1];
    let err = client.create(milestone(tranches)).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::TooManyTranches));
    assert_eq!(err.code(), 4);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_05_zero_tranche() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let before = client.backend().snapshot();
    let params = CreateParams {
        kind: ScheduleKind::Milestone {
            tranches: vec![40, 0, 60],
        },
        ..linear(100, 0, 1)
    };
    let err = client.create(params).unwrap_err();
    let expected = SdkError::Core(VestingError::ZeroTranche { index: 1 });
    assert_eq!(err, expected);
    assert_eq!(err.code(), 5);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_06_tranche_sum_mismatch() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let before = client.backend().snapshot();
    let params = CreateParams {
        kind: ScheduleKind::Milestone {
            tranches: vec![40, 50],
        },
        ..linear(100, 0, 1)
    };
    let err = client.create(params).unwrap_err();
    let expected = SdkError::Core(VestingError::TrancheSumMismatch {
        expected: 100,
        got: 90,
    });
    assert_eq!(err, expected);
    assert_eq!(err.code(), 6);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_07_batch_too_large() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let before = client.backend().snapshot();
    let batch = vec![linear(100, 0, 10); MAX_BATCH + 1];
    let err = client.create_batch(batch).unwrap_err();
    let expected = SdkError::Core(VestingError::BatchTooLarge { len: MAX_BATCH + 1 });
    assert_eq!(err, expected);
    assert_eq!(err.code(), 7);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_08_batch_item_failed() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let before = client.backend().snapshot();
    let batch = vec![linear(100, 0, 10), linear(0, 0, 10), linear(200, 0, 10)];
    let err = client.create_batch(batch).unwrap_err();
    let expected = SdkError::Core(VestingError::BatchItemFailed {
        index: 1,
        source: Box::new(VestingError::ZeroTotal),
    });
    assert_eq!(err, expected);
    assert_eq!(err.code(), 8);
    // Atomic: item 0 was never stored and nothing was sent.
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_09_nothing_claimable() {
    let mut client = Client::new(AdversarialBackend::new(100));
    let (cliff_id, _, _) = client
        .create(CreateParams {
            kind: ScheduleKind::CliffLinear {
                start: 0,
                cliff: 500,
                end: 1_000,
            },
            ..linear(1_000, 0, 1_000)
        })
        .unwrap();
    let (ms_id, _, _) = client.create(milestone(vec![100])).unwrap();
    let (lin_id, _, _) = client.create(linear(10, 100, 1_100)).unwrap();

    // Before cliff.
    let before = client.backend().snapshot();
    let err = client.claim_public(cliff_id, B).unwrap_err();
    assert_eq!(err.code(), 9);
    assert_eq!(
        err,
        SdkError::Core(VestingError::NothingClaimable {
            next_unlock: Some(500),
            reason: WaitingFor::Cliff { at: 500 },
        })
    );
    assert_eq!(client.backend().snapshot(), before);

    // Before milestone signal.
    let err = client.claim_public(ms_id, B).unwrap_err();
    assert_eq!(err.code(), 9);
    assert_eq!(
        err,
        SdkError::Core(VestingError::NothingClaimable {
            next_unlock: None,
            reason: WaitingFor::Milestone,
        })
    );
    assert_eq!(client.backend().snapshot(), before);

    // Linear accrual at start.
    let err = client.claim_public(lin_id, B).unwrap_err();
    assert_eq!(err.code(), 9);
    assert_eq!(
        err,
        SdkError::Core(VestingError::NothingClaimable {
            next_unlock: Some(200),
            reason: WaitingFor::Accrual { at: Some(200) },
        })
    );
    assert_eq!(client.backend().snapshot(), before);

    // Fully claimed.
    client.backend_mut().now = 2_000;
    client.claim_public(lin_id, B).unwrap();
    let before_done = client.backend().snapshot();
    let err = client.claim_public(lin_id, B).unwrap_err();
    assert_eq!(err.code(), 9);
    assert_eq!(
        err,
        SdkError::Core(VestingError::NothingClaimable {
            next_unlock: None,
            reason: WaitingFor::FullyClaimed,
        })
    );
    assert_eq!(client.backend().snapshot(), before_done);

    // Cancelled and fully claimed.
    client.cancel(ms_id, A).unwrap();
    let before_cancelled = client.backend().snapshot();
    let err = client.claim_public(ms_id, B).unwrap_err();
    assert_eq!(err.code(), 9);
    assert_eq!(
        err,
        SdkError::Core(VestingError::NothingClaimable {
            next_unlock: None,
            reason: WaitingFor::CancelledAndFullyClaimed,
        })
    );
    assert_eq!(client.backend().snapshot(), before_cancelled);
}

#[test]
fn refusal_code_10_not_beneficiary() {
    let mut client = Client::new(AdversarialBackend::new(500));
    let (id, _, _) = client
        .create(CreateParams {
            transferable: Some(true),
            ..linear(1_000, 0, 1_000)
        })
        .unwrap();
    let before = client.backend().snapshot();

    for wrong in [A, C, E] {
        let err = client.claim_public(id, wrong).unwrap_err();
        assert_eq!(err, SdkError::Core(VestingError::NotBeneficiary));
        assert_eq!(err.code(), 10);
        assert_eq!(client.backend().snapshot(), before);

        let err = client
            .claim_private(id, wrong, AccountRef::private(PRIV))
            .unwrap_err();
        assert_eq!(err, SdkError::Core(VestingError::NotBeneficiary));
        assert_eq!(err.code(), 10);
        assert_eq!(client.backend().snapshot(), before);

        let err = client.transfer_beneficiary(id, wrong, E).unwrap_err();
        assert_eq!(err, SdkError::Core(VestingError::NotBeneficiary));
        assert_eq!(err.code(), 10);
        assert_eq!(client.backend().snapshot(), before);
    }
}

#[test]
fn refusal_code_11_not_cancel_authority() {
    let mut client = Client::new(AdversarialBackend::new(500));
    let (id, _, _) = client
        .create(CreateParams {
            cancel_authority: Some(C),
            ..linear(1_000, 0, 1_000)
        })
        .unwrap();
    let before = client.backend().snapshot();

    // Even the creator A cannot cancel when separate cancel_authority C is set.
    for wrong in [A, B, D, E] {
        let err = client.cancel(id, wrong).unwrap_err();
        assert_eq!(err, SdkError::Core(VestingError::NotCancelAuthority));
        assert_eq!(err.code(), 11);
        assert_eq!(client.backend().snapshot(), before);
    }
    // Beneficiary and strangers cannot make_irrevocable either.
    for wrong in [B, D, E] {
        let err = client.make_irrevocable(id, wrong).unwrap_err();
        assert_eq!(err, SdkError::Core(VestingError::NotCancelAuthority));
        assert_eq!(err.code(), 11);
        assert_eq!(client.backend().snapshot(), before);
    }
}

#[test]
fn refusal_code_12_not_milestone_authority() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let (id, _, _) = client
        .create(CreateParams {
            milestone_authority: Some(D),
            ..milestone(vec![40, 60])
        })
        .unwrap();
    let before = client.backend().snapshot();

    // Even the creator A cannot signal when separate milestone_authority D is set.
    for wrong in [A, B, C, E] {
        let err = client.signal_milestone(id, wrong, 0).unwrap_err();
        assert_eq!(err, SdkError::Core(VestingError::NotMilestoneAuthority));
        assert_eq!(err.code(), 12);
        assert_eq!(client.backend().snapshot(), before);
    }
}

#[test]
fn refusal_code_13_not_milestone_schedule() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let (lin_id, _, _) = client.create(linear(1_000, 0, 1_000)).unwrap();
    let (cliff_id, _, _) = client
        .create(CreateParams {
            kind: ScheduleKind::CliffLinear {
                start: 0,
                cliff: 100,
                end: 1_000,
            },
            ..linear(1_000, 0, 1_000)
        })
        .unwrap();
    let before = client.backend().snapshot();

    for id in [lin_id, cliff_id] {
        let err = client.signal_milestone(id, A, 0).unwrap_err();
        assert_eq!(err, SdkError::Core(VestingError::NotMilestoneSchedule));
        assert_eq!(err.code(), 13);
        assert_eq!(client.backend().snapshot(), before);
    }
}

#[test]
fn refusal_code_14_not_cancelable() {
    let mut client = Client::new(AdversarialBackend::new(500));
    let (id_created, _, _) = client
        .create(CreateParams {
            cancelable: Some(false),
            ..linear(1_000, 0, 1_000)
        })
        .unwrap();
    let (id_made, _, _) = client.create(linear(1_000, 0, 1_000)).unwrap();
    client.make_irrevocable(id_made, A).unwrap();
    let before = client.backend().snapshot();

    for id in [id_created, id_made] {
        let err = client.cancel(id, A).unwrap_err();
        assert_eq!(err, SdkError::Core(VestingError::NotCancelable));
        assert_eq!(err.code(), 14);
        assert_eq!(client.backend().snapshot(), before);
    }
}

#[test]
fn refusal_code_15_already_cancelled() {
    let mut client = Client::new(AdversarialBackend::new(500));
    let (id, _, _) = client.create(linear(1_000, 0, 1_000)).unwrap();
    client.cancel(id, A).unwrap();
    let before = client.backend().snapshot();

    let err = client.cancel(id, A).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::AlreadyCancelled));
    assert_eq!(err.code(), 15);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_16_already_irrevocable() {
    let mut client = Client::new(AdversarialBackend::new(500));
    let (id, _, _) = client.create(linear(1_000, 0, 1_000)).unwrap();
    client.make_irrevocable(id, A).unwrap();
    let before = client.backend().snapshot();

    let err = client.make_irrevocable(id, A).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::AlreadyIrrevocable));
    assert_eq!(err.code(), 16);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_17_cancelled_schedule() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let (id, _, _) = client.create(milestone(vec![40, 60])).unwrap();
    client.cancel(id, A).unwrap();
    let before = client.backend().snapshot();

    let err = client.make_irrevocable(id, A).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::CancelledSchedule));
    assert_eq!(err.code(), 17);
    assert_eq!(client.backend().snapshot(), before);

    let err = client.signal_milestone(id, A, 0).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::CancelledSchedule));
    assert_eq!(err.code(), 17);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_18_milestone_already_signalled() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let (id, _, _) = client.create(milestone(vec![40, 60])).unwrap();
    client.signal_milestone(id, A, 0).unwrap();
    let before = client.backend().snapshot();

    let err = client.signal_milestone(id, A, 0).unwrap_err();
    let expected = SdkError::Core(VestingError::MilestoneAlreadySignalled { index: 0 });
    assert_eq!(err, expected);
    assert_eq!(err.code(), 18);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_19_milestone_out_of_range() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let (id, _, _) = client.create(milestone(vec![40, 60])).unwrap();
    let before = client.backend().snapshot();

    for index in [2usize, 32, usize::MAX] {
        let err = client.signal_milestone(id, A, index).unwrap_err();
        let expected = SdkError::Core(VestingError::MilestoneOutOfRange { index });
        assert_eq!(err, expected);
        assert_eq!(err.code(), 19);
        assert_eq!(client.backend().snapshot(), before);
    }
}

#[test]
fn refusal_code_20_not_transferable() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let (id, _, _) = client.create(linear(1_000, 0, 1_000)).unwrap();
    let before = client.backend().snapshot();

    let err = client.transfer_beneficiary(id, B, C).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::NotTransferable));
    assert_eq!(err.code(), 20);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_21_same_beneficiary() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let (id, _, _) = client
        .create(CreateParams {
            transferable: Some(true),
            ..linear(1_000, 0, 1_000)
        })
        .unwrap();
    let before = client.backend().snapshot();

    let err = client.transfer_beneficiary(id, B, B).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::SameBeneficiary));
    assert_eq!(err.code(), 21);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn refusal_code_22_arithmetic_overflow() {
    let mut client = Client::new(AdversarialBackend::new(0));
    let before = client.backend().snapshot();

    // Tranche sum overflowing u128 is rejected during creation validation.
    let params = CreateParams {
        kind: ScheduleKind::Milestone {
            tranches: vec![u128::MAX, 1],
        },
        ..linear(u128::MAX, 0, 1)
    };
    let err = client.create(params).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::ArithmeticOverflow));
    assert_eq!(err.code(), 22);
    assert_eq!(client.backend().snapshot(), before);

    // Corrupted state where signalled tranches exceed total also rejects cancel cleanly.
    let (mut corrupt, _) = create(milestone(vec![50, 50]), 0).unwrap();
    corrupt.total = 10;
    corrupt.set_signalled(0);
    client.backend_mut().inject_schedule(42, corrupt);
    let before_cancel = client.backend().snapshot();
    let err = client.cancel(42, A).unwrap_err();
    assert_eq!(err, SdkError::Core(VestingError::ArithmeticOverflow));
    assert_eq!(err.code(), 22);
    assert_eq!(client.backend().snapshot(), before_cancel);
}

#[test]
fn refusal_code_23_version_mismatch() {
    let mut client = Client::new(AdversarialBackend::new(500));
    let (mut future_schedule, _) = create(
        CreateParams {
            transferable: Some(true),
            ..milestone(vec![50, 50])
        },
        0,
    )
    .unwrap();
    future_schedule.version = STATE_VERSION + 1;
    client.backend_mut().inject_schedule(0, future_schedule);
    let before = client.backend().snapshot();

    let expected = SdkError::Core(VestingError::VersionMismatch {
        expected: STATE_VERSION,
        got: STATE_VERSION + 1,
    });
    for err in [
        client.claim_public(0, B).unwrap_err(),
        client
            .claim_private(0, B, AccountRef::private(PRIV))
            .unwrap_err(),
        client.cancel(0, A).unwrap_err(),
        client.make_irrevocable(0, A).unwrap_err(),
        client.signal_milestone(0, A, 0).unwrap_err(),
        client.transfer_beneficiary(0, B, C).unwrap_err(),
    ] {
        assert_eq!(err, expected);
        assert_eq!(err.code(), 23);
        assert_eq!(client.backend().snapshot(), before);
    }
}

// ── Private / public target path validation ─────────────────────────────────────────

#[test]
fn private_claim_refuses_public_account_ref_before_anything_is_sent() {
    let mut client = Client::new(AdversarialBackend::with_wallet_kinds(500, &[PRIV]));
    let (id, _, _) = client.create(linear(1_000, 0, 1_000)).unwrap();
    let before = client.backend().snapshot();

    // Passing a public AccountRef to claim_private fails immediately with code 1001.
    let err = client
        .claim_private(id, B, AccountRef::public(C))
        .unwrap_err();
    let expected = SdkError::TargetNotPrivate { account: C };
    assert_eq!(err, expected);
    assert_eq!(err.code(), 1001);
    assert_eq!(client.backend().snapshot(), before);
}

#[test]
fn private_claim_refuses_public_account_disguised_as_private_before_send() {
    let mut client = Client::new(AdversarialBackend::with_wallet_kinds(500, &[PRIV]));
    let (id, _, _) = client.create(linear(1_000, 0, 1_000)).unwrap();
    let before = client.backend().snapshot();

    // Even if the caller labels public account C as AccountKind::Private, the wallet-backed
    // check refuses before any state is committed or transaction is sent.
    let err = client
        .claim_private(id, B, AccountRef::private(C))
        .unwrap_err();
    assert_eq!(err.code(), 1000);
    assert!(err.message().contains("not a private account"));
    assert_eq!(client.backend().snapshot(), before);

    // A genuine private account in the wallet succeeds.
    let (_, amount, event) = client
        .claim_private(id, B, AccountRef::private(PRIV))
        .unwrap();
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
fn public_path_refuses_private_account_before_anything_is_sent() {
    let mut client = Client::new(AdversarialBackend::with_wallet_kinds(500, &[PRIV]));
    let (id, _, _) = client
        .create(CreateParams {
            transferable: Some(true),
            ..linear(1_000, 0, 1_000)
        })
        .unwrap();

    // Creating a schedule with a private account in any public role is refused before send.
    let bad_creates = [
        CreateParams::linear(PRIV, B, TOKEN, 100, 0, 1_000),
        CreateParams::linear(A, PRIV, TOKEN, 100, 0, 1_000),
        CreateParams {
            cancel_authority: Some(PRIV),
            ..linear(100, 0, 1_000)
        },
        CreateParams {
            milestone_authority: Some(PRIV),
            ..linear(100, 0, 1_000)
        },
    ];
    for params in bad_creates {
        let schedules_before = client.backend().schedules.clone();
        let events_before = client.backend().events.clone();
        let txs_before = client.backend().sent_txs;
        let err = client.create(params).unwrap_err();
        assert_eq!(err.code(), 1000);
        assert!(err.message().contains("private account"));
        assert_eq!(client.backend().schedules, schedules_before);
        assert_eq!(client.backend().events, events_before);
        assert_eq!(client.backend().sent_txs, txs_before);
    }

    // Transferring beneficiary rights to a private account is refused before send.
    let before = client.backend().snapshot();
    let err = client.transfer_beneficiary(id, B, PRIV).unwrap_err();
    assert_eq!(err.code(), 1000);
    assert!(err.message().contains("private account"));
    assert_eq!(client.backend().snapshot(), before);

    // Calling claim_public on a schedule whose beneficiary is a private account is refused before send.
    let params = CreateParams::linear(A, PRIV, TOKEN, 100, 0, 1_000);
    let (mut priv_schedule, _) = create(params, 0).unwrap();
    priv_schedule.last_time = 0;
    client.backend_mut().inject_schedule(99, priv_schedule);
    let before_claim = client.backend().snapshot();
    let err = client.claim_public(99, PRIV).unwrap_err();
    assert_eq!(err.code(), 1000);
    assert!(err.message().contains("private account"));
    assert_eq!(client.backend().snapshot(), before_claim);
}
