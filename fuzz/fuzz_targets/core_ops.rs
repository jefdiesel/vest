#![no_main]

use arbitrary::{Arbitrary, Unstructured};
use libfuzzer_sys::fuzz_target;
use vesting_core::{
    cancel, claim, claimable, create, create_batch, make_irrevocable, mul_div_floor, next_unlock,
    signal_milestone, transfer_beneficiary, AccountId, CreateParams, Event, Schedule, ScheduleKind,
    STATE_VERSION,
};

#[derive(Arbitrary, Debug, Clone, Copy)]
enum FuzzAccount {
    A,
    B,
    C,
    D,
    Raw([u8; 32]),
}

impl FuzzAccount {
    fn id(self) -> AccountId {
        match self {
            FuzzAccount::A => [1u8; 32],
            FuzzAccount::B => [2u8; 32],
            FuzzAccount::C => [3u8; 32],
            FuzzAccount::D => [4u8; 32],
            FuzzAccount::Raw(bytes) => bytes,
        }
    }
}

#[derive(Arbitrary, Debug, Clone)]
enum FuzzKind {
    CliffLinear { start: u64, cliff: u64, end: u64 },
    Linear { start: u64, end: u64 },
    Milestone { tranches: Vec<u128> },
}

impl From<FuzzKind> for ScheduleKind {
    fn from(kind: FuzzKind) -> Self {
        match kind {
            FuzzKind::CliffLinear { start, cliff, end } => {
                ScheduleKind::CliffLinear { start, cliff, end }
            }
            FuzzKind::Linear { start, end } => ScheduleKind::Linear { start, end },
            FuzzKind::Milestone { tranches } => ScheduleKind::Milestone { tranches },
        }
    }
}

#[derive(Arbitrary, Debug, Clone)]
struct FuzzCreate {
    creator: FuzzAccount,
    beneficiary: FuzzAccount,
    token: FuzzAccount,
    total: u128,
    kind: FuzzKind,
    cancelable: Option<bool>,
    transferable: Option<bool>,
    cancel_authority: Option<FuzzAccount>,
    milestone_authority: Option<FuzzAccount>,
}

impl From<FuzzCreate> for CreateParams {
    fn from(raw: FuzzCreate) -> Self {
        CreateParams {
            creator: raw.creator.id(),
            beneficiary: raw.beneficiary.id(),
            token: raw.token.id(),
            total: raw.total,
            kind: raw.kind.into(),
            cancelable: raw.cancelable,
            transferable: raw.transferable,
            cancel_authority: raw.cancel_authority.map(FuzzAccount::id),
            milestone_authority: raw.milestone_authority.map(FuzzAccount::id),
        }
    }
}

#[derive(Arbitrary, Debug, Clone)]
enum FuzzOp {
    Claim {
        caller: FuzzAccount,
        t: u64,
        to_private: bool,
    },
    Cancel {
        caller: FuzzAccount,
        t: u64,
    },
    MakeIrrevocable {
        caller: FuzzAccount,
        t: u64,
    },
    SignalMilestone {
        caller: FuzzAccount,
        index: usize,
        t: u64,
    },
    TransferBeneficiary {
        caller: FuzzAccount,
        new_beneficiary: FuzzAccount,
        t: u64,
    },
    Query {
        t: u64,
    },
    CheckBadVersion {
        bad_version: u8,
        t: u64,
    },
}

#[derive(Arbitrary, Debug)]
struct FuzzInput {
    create: FuzzCreate,
    create_t: u64,
    batch_tail: Vec<FuzzCreate>,
    ops: Vec<FuzzOp>,
    math_a: u128,
    math_b: u64,
    math_c: u64,
}

fn check_conservation(state: &Schedule, t: u64) {
    let total = state.total;
    let claimed = state.claimed;
    let refund = state
        .cancelled
        .as_ref()
        .map_or(0, |rec| total - rec.vested_at_cancel);
    let still_claimable = state.claimable_at(t);
    let still_locked = if state.cancelled.is_some() {
        0
    } else {
        total - state.vested_at(t)
    };
    assert_eq!(claimed + refund + still_claimable + still_locked, total);
    assert!(claimed <= state.vested_at(t));
    assert!(state.vested_at(t) <= total);
}

fn check_event_roundtrip(event: &Event) {
    let bytes = borsh::to_vec(event).expect("Event borsh encode");
    let decoded = borsh::from_slice::<Event>(&bytes).expect("Event borsh decode");
    assert_eq!(&decoded, event);
}

fuzz_target!(|data: &[u8]| {
    let mut u = Unstructured::new(data);
    let Ok(input) = FuzzInput::arbitrary(&mut u) else {
        return;
    };

    // Exercise exact integer math within its documented b <= c precondition (and c == 0 guard).
    let _ = mul_div_floor(input.math_a, input.math_b.min(input.math_c), input.math_c);
    let _ = mul_div_floor(input.math_a, input.math_b, 0);

    let first_params: CreateParams = input.create.into();

    // Exercise batch creation on arbitrary items (errors are expected; panics are bugs).
    let mut batch = Vec::with_capacity(1 + input.batch_tail.len());
    batch.push(first_params.clone());
    batch.extend(input.batch_tail.into_iter().map(CreateParams::from));
    match create_batch(batch, input.create_t) {
        Ok((states, events)) => {
            assert_eq!(states.len(), events.len());
            for event in &events {
                check_event_roundtrip(event);
            }
        }
        Err(err) => {
            assert!(err.code() > 0);
            let _ = err.message();
        }
    }

    // Exercise single schedule validation + every state transition.
    let (mut state, created_event) = match create(first_params, input.create_t) {
        Ok(ok) => ok,
        Err(err) => {
            assert!(err.code() > 0);
            let _ = err.message();
            return;
        }
    };
    check_event_roundtrip(&created_event);
    check_conservation(&state, input.create_t);

    for op in input.ops {
        match op {
            FuzzOp::Claim {
                caller,
                t,
                to_private,
            } => match claim(&state, caller.id(), t, to_private) {
                Ok((next, amount, event)) => {
                    assert!(amount > 0);
                    assert_eq!(next.claimed, state.claimed + amount);
                    assert!(next.last_time >= state.last_time);
                    check_conservation(&next, t);
                    check_event_roundtrip(&event);
                    state = next;
                }
                Err(err) => {
                    assert!(err.code() > 0);
                    let _ = err.message();
                }
            },
            FuzzOp::Cancel { caller, t } => match cancel(&state, caller.id(), t) {
                Ok((next, refund, event)) => {
                    let rec = next.cancelled.as_ref().expect("cancel record");
                    assert_eq!(rec.vested_at_cancel + refund, next.total);
                    assert!(next.last_time >= state.last_time);
                    check_conservation(&next, t);
                    check_event_roundtrip(&event);
                    state = next;
                }
                Err(err) => {
                    assert!(err.code() > 0);
                    let _ = err.message();
                }
            },
            FuzzOp::MakeIrrevocable { caller, t } => {
                match make_irrevocable(&state, caller.id(), t) {
                    Ok((next, event)) => {
                        assert!(!next.cancelable);
                        assert!(next.last_time >= state.last_time);
                        check_conservation(&next, t);
                        check_event_roundtrip(&event);
                        state = next;
                    }
                    Err(err) => {
                        assert!(err.code() > 0);
                        let _ = err.message();
                    }
                }
            }
            FuzzOp::SignalMilestone { caller, index, t } => {
                match signal_milestone(&state, caller.id(), index, t) {
                    Ok((next, amount, event)) => {
                        assert!(amount > 0);
                        assert!(next.is_signalled(index));
                        assert!(next.last_time >= state.last_time);
                        check_conservation(&next, t);
                        check_event_roundtrip(&event);
                        state = next;
                    }
                    Err(err) => {
                        assert!(err.code() > 0);
                        let _ = err.message();
                    }
                }
            }
            FuzzOp::TransferBeneficiary {
                caller,
                new_beneficiary,
                t,
            } => match transfer_beneficiary(&state, caller.id(), new_beneficiary.id(), t) {
                Ok((next, event)) => {
                    assert_eq!(next.beneficiary, new_beneficiary.id());
                    assert!(next.last_time >= state.last_time);
                    check_conservation(&next, t);
                    check_event_roundtrip(&event);
                    state = next;
                }
                Err(err) => {
                    assert!(err.code() > 0);
                    let _ = err.message();
                }
            },
            FuzzOp::Query { t } => {
                let _ = claimable(&state, t);
                let _ = next_unlock(&state, t);
                let _ = state.signalled_total();
                check_conservation(&state, t);
            }
            FuzzOp::CheckBadVersion { bad_version, t } => {
                if bad_version != STATE_VERSION {
                    let mut wrong = state.clone();
                    wrong.version = bad_version;
                    assert_eq!(
                        claim(&wrong, wrong.beneficiary, t, false)
                            .unwrap_err()
                            .code(),
                        23
                    );
                    assert_eq!(
                        cancel(&wrong, wrong.cancel_authority, t)
                            .unwrap_err()
                            .code(),
                        23
                    );
                    assert_eq!(
                        make_irrevocable(&wrong, wrong.cancel_authority, t)
                            .unwrap_err()
                            .code(),
                        23
                    );
                    assert_eq!(
                        signal_milestone(&wrong, wrong.milestone_authority, 0, t)
                            .unwrap_err()
                            .code(),
                        23
                    );
                    assert_eq!(
                        transfer_beneficiary(&wrong, wrong.beneficiary, [9u8; 32], t)
                            .unwrap_err()
                            .code(),
                        23
                    );
                }
            }
        }
    }

    // Final schedule state must always round-trip cleanly through borsh.
    let encoded = borsh::to_vec(&state).expect("Schedule borsh encode");
    let decoded = borsh::from_slice::<Schedule>(&encoded).expect("Schedule borsh decode");
    assert_eq!(decoded, state);
});
