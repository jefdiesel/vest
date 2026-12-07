mod common;

use common::*;
use proptest::prelude::*;
use vesting_core::*;

const E: AccountId = [5u8; 32];

#[derive(Debug, Clone)]
enum Action {
    Claim { t: u64, to_private: bool },
    Cancel { t: u64 },
    MakeIrrevocable { t: u64 },
    Transfer { to: u8, t: u64 },
    Signal { index: usize, t: u64 },
}

fn action_strategy() -> impl Strategy<Value = Action> {
    prop_oneof![
        (0u64..3_000, any::<bool>()).prop_map(|(t, to_private)| Action::Claim { t, to_private }),
        (0u64..3_000).prop_map(|t| Action::Cancel { t }),
        (0u64..3_000).prop_map(|t| Action::MakeIrrevocable { t }),
        (0u8..6, 0u64..3_000).prop_map(|(to, t)| Action::Transfer { to, t }),
        (0usize..=MAX_TRANCHES, 0u64..3_000).prop_map(|(index, t)| Action::Signal { index, t }),
    ]
}

fn apply(state: &Schedule, action: Action) -> Result<(Schedule, Event), VestingError> {
    match action {
        Action::Claim { t, to_private } => {
            claim(state, state.beneficiary, t, to_private).map(|(next, _, event)| (next, event))
        }
        Action::Cancel { t } => {
            cancel(state, state.cancel_authority, t).map(|(next, _, event)| (next, event))
        }
        Action::MakeIrrevocable { t } => make_irrevocable(state, state.cancel_authority, t),
        Action::Transfer { to, t } => transfer_beneficiary(state, state.beneficiary, [to; 32], t),
        Action::Signal { index, t } => signal_milestone(state, state.milestone_authority, index, t)
            .map(|(next, _, event)| (next, event)),
    }
}

fn kind_strategy() -> impl Strategy<Value = ScheduleKind> {
    prop_oneof![
        (0u64..500, 1u64..2_000).prop_map(|(start, span)| ScheduleKind::Linear {
            start,
            end: start + span,
        }),
        (0u64..500, 0u64..1_000, 1u64..1_000).prop_map(|(start, cliff_delta, tail)| {
            ScheduleKind::CliffLinear {
                start,
                cliff: start + cliff_delta,
                end: start + cliff_delta + tail,
            }
        }),
        prop::collection::vec(1u128..10_000, 1..=8)
            .prop_map(|tranches| ScheduleKind::Milestone { tranches }),
    ]
}

fn build_schedule(
    kind: ScheduleKind,
    total_hint: u128,
    cancelable: bool,
    transferable: bool,
    cancel_authority: AccountId,
    milestone_authority: AccountId,
    created_at: Timestamp,
) -> Schedule {
    let total = match &kind {
        ScheduleKind::Milestone { tranches } => tranches.iter().sum(),
        _ => total_hint.max(1),
    };
    let params = CreateParams {
        creator: A,
        beneficiary: B,
        token: TOKEN,
        total,
        kind,
        cancelable: Some(cancelable),
        transferable: Some(transferable),
        cancel_authority: Some(cancel_authority),
        milestone_authority: Some(milestone_authority),
    };
    create(params, created_at).unwrap().0
}

fn u64_boundary_strategy() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(0u64),
        Just(1u64),
        Just(2u64),
        Just(u64::MAX - 2),
        Just(u64::MAX - 1),
        Just(u64::MAX),
        any::<u64>(),
    ]
}

fn u128_amount_strategy() -> impl Strategy<Value = u128> {
    prop_oneof![
        Just(1u128),
        Just(2u128),
        1u128..1_000_000,
        Just(u128::MAX - 1),
        Just(u128::MAX),
        1u128..=u128::MAX,
    ]
}

fn float_amount_strategy() -> impl Strategy<Value = u128> {
    prop_oneof![
        Just(0u128),
        Just(1u128),
        0u128..100_000,
        Just(u128::MAX / 2),
        Just(u128::MAX),
    ]
}

fn account_strategy() -> impl Strategy<Value = AccountId> {
    prop_oneof![Just(A), Just(B), Just(C), Just(D), Just(E)]
}

type RawCreateTuple = (
    AccountId,
    AccountId,
    u128,
    ScheduleKind,
    Option<bool>,
    Option<bool>,
    Option<AccountId>,
    Option<AccountId>,
);

fn build_create_params(raw: RawCreateTuple) -> CreateParams {
    let (
        creator,
        beneficiary,
        total_hint,
        kind,
        cancelable,
        transferable,
        cancel_authority,
        milestone_authority,
    ) = raw;
    let total = match &kind {
        ScheduleKind::Milestone { tranches } => tranches.iter().sum(),
        _ => total_hint,
    };
    CreateParams {
        creator,
        beneficiary,
        token: TOKEN,
        total,
        kind,
        cancelable,
        transferable,
        cancel_authority,
        milestone_authority,
    }
}

fn create_params_strategy() -> impl Strategy<Value = CreateParams> {
    let fields = (
        account_strategy(),
        account_strategy(),
        1u128..1_000_000,
        kind_strategy(),
        prop::option::of(any::<bool>()),
        prop::option::of(any::<bool>()),
        prop::option::of(account_strategy()),
        prop::option::of(account_strategy()),
    );
    fields.prop_map(build_create_params)
}

/// Mirror of `program/src/lib.rs::run_op`'s token fee-sponsor float accounting.
#[derive(Debug, Clone)]
struct SponsorModel {
    deposit: u128,
    float: u128,
    per_claim: u128,
    paid_to_claims: u128,
    refunded_to_creator: u128,
    refund_events: usize,
}

impl SponsorModel {
    fn new(deposit: u128, per_claim: u128) -> Self {
        Self {
            deposit,
            float: deposit,
            per_claim,
            paid_to_claims: 0,
            refunded_to_creator: 0,
            refund_events: 0,
        }
    }

    fn on_claim(&mut self, to_private: bool) {
        if to_private {
            let draw = self.per_claim.min(self.float);
            if draw > 0 {
                let rem = self.float.checked_sub(draw).expect("float underflow");
                let paid = self.paid_to_claims.checked_add(draw).expect("overflow");
                self.float = rem;
                self.paid_to_claims = paid;
            }
        }
    }

    fn settle_if_done(&mut self, next: &Schedule) {
        let claimable_ever = next
            .cancelled
            .as_ref()
            .map_or(next.total, |c| c.vested_at_cancel);
        let done = next.claimed >= claimable_ever;
        if done && self.float > 0 {
            let refunded = self
                .refunded_to_creator
                .checked_add(self.float)
                .expect("overflow");
            self.refunded_to_creator = refunded;
            self.float = 0;
            self.refund_events += 1;
        }
    }

    fn check_invariants(&self, state: &Schedule) {
        let accounted = self
            .paid_to_claims
            .checked_add(self.refunded_to_creator)
            .and_then(|sum| sum.checked_add(self.float))
            .expect("sponsor accounting overflow");
        assert_eq!(accounted, self.deposit, "sponsor float conservation broken");
        assert!(self.refund_events <= 1, "sponsor float refunded twice");
        let claimable_ever = state
            .cancelled
            .as_ref()
            .map_or(state.total, |c| c.vested_at_cancel);
        if state.claimed >= claimable_ever {
            assert_eq!(self.float, 0, "unused float stranded after completion");
        }
    }
}

proptest! {
    /// Proves linear schedules conserve escrow and keep claimed, time, and vested monotone under random actions.
    #[test]
    fn linear_conservation_under_random_actions(
        total in 1u128..1_000_000,
        start in 0u64..500,
        span in 1u64..2_000,
        actions in prop::collection::vec(action_strategy(), 0..20),
    ) {
        let mut state = linear(total, start, start + span);
        // Compare at each state's effective time: cancellation deliberately
        // freezes vested, so a far-future comparison would be misleading.
        let mut previous_vested = state.vested_at(state.last_time);
        for action in actions {
            if let Ok((next, _)) = apply(&state, action) {
                check_conservation(&next, 3_000);
                prop_assert!(next.claimed >= state.claimed, "claimed went down");
                prop_assert!(next.last_time >= state.last_time, "time went backwards");
                // Vested at the effective time can only grow, or stay frozen
                // after cancellation.
                let vested = next.vested_at(next.last_time);
                prop_assert!(vested >= previous_vested, "vested went down");
                previous_vested = vested;
                state = next;
            }
        }
        check_conservation(&state, 3_000);
    }

    /// Proves cliff+linear schedules conserve escrow and respect cliff, monotonicity, and cancellation under random actions.
    #[test]
    fn cliff_linear_conservation_under_random_actions(
        total in 1u128..1_000_000,
        start in 0u64..500,
        cliff_delta in 0u64..1_000,
        tail in 1u64..1_000,
        transferable in any::<bool>(),
        actions in prop::collection::vec(action_strategy(), 0..25),
    ) {
        let cliff = start + cliff_delta;
        let end = cliff + tail;
        let mut state = build_schedule(
            ScheduleKind::CliffLinear { start, cliff, end },
            total,
            true,
            transferable,
            A,
            A,
            start,
        );
        let mut previous_vested = state.vested_at(state.last_time);
        for action in actions {
            if let Ok((next, _)) = apply(&state, action) {
                check_conservation(&next, 3_000);
                prop_assert!(next.claimed >= state.claimed, "claimed went down");
                prop_assert!(next.last_time >= state.last_time, "time went backwards");
                let vested = next.vested_at(next.last_time);
                prop_assert!(vested >= previous_vested, "vested went down");
                if next.last_time < cliff && next.cancelled.is_none() {
                    prop_assert_eq!(vested, 0, "vested before cliff");
                }
                previous_vested = vested;
                state = next;
            }
        }
        check_conservation(&state, 3_000);
    }

    /// Proves milestone schedules conserve escrow and never vest above total under random actions.
    #[test]
    fn milestone_conservation_under_random_actions(
        parts in prop::collection::vec(1u128..10_000, 1..=MAX_TRANCHES),
        actions in prop::collection::vec(action_strategy(), 0..20),
    ) {
        let total: u128 = parts.iter().sum();
        let mut state = milestone(parts);
        for action in actions {
            if let Ok((next, _)) = apply(&state, action) {
                check_conservation(&next, 3_000);
                prop_assert!(next.claimed >= state.claimed, "claimed went down");
                prop_assert!(next.vested_at(3_000) <= total);
                state = next;
            }
        }
        check_conservation(&state, 3_000);
    }

    /// Proves every schedule kind with arbitrary flags and authorities conserves escrow across all operations in any order.
    #[test]
    fn all_kinds_conservation_under_random_actions(
        kind in kind_strategy(),
        total_hint in 1u128..1_000_000,
        cancelable in any::<bool>(),
        transferable in any::<bool>(),
        created_at in 0u64..500,
        actions in prop::collection::vec(action_strategy(), 0..30),
    ) {
        let mut state = build_schedule(kind, total_hint, cancelable, transferable, C, D, created_at);
        let original_total = state.total;
        let original_transferable = state.transferable;
        let mut total_paid = 0u128;
        let mut total_refunded = 0u128;

        for action in actions {
            if let Ok((next, event)) = apply(&state, action) {
                match event {
                    Event::Claimed { amount, .. } => total_paid += amount,
                    Event::Cancelled { refund, .. } => total_refunded += refund,
                    _ => {}
                }
                prop_assert_eq!(next.total, original_total);
                prop_assert_eq!(next.transferable, original_transferable);
                prop_assert_eq!(next.claimed, total_paid);
                check_conservation(&next, 3_000);
                state = next;
            }
        }

        // Drain whatever remains vested at far future (after signalling any remaining milestones if active).
        if state.cancelled.is_none() {
            let count = state.kind.tranche_count();
            for index in 0..count {
                if let Ok((next, _, _)) = signal_milestone(&state, state.milestone_authority, index, 3_000) {
                    state = next;
                }
            }
        }
        if let Ok((next, amount, _)) = claim(&state, state.beneficiary, u64::MAX, false) {
            total_paid += amount;
            state = next;
        }
        prop_assert_eq!(total_paid + total_refunded, original_total);
        check_conservation(&state, u64::MAX);
    }

    /// Proves cancellation splits the remaining escrow exactly so refund + vested_at_cancel equals total.
    #[test]
    fn cancel_splits_exact_unvested_refund_and_vested_remainder(
        kind in kind_strategy(),
        total_hint in 1u128..1_000_000,
        created_at in 0u64..500,
        pre_actions in prop::collection::vec(action_strategy(), 0..10),
        cancel_t in 0u64..3_000,
    ) {
        let mut state = build_schedule(kind, total_hint, true, true, C, D, created_at);
        for action in pre_actions {
            if matches!(action, Action::Cancel { .. } | Action::MakeIrrevocable { .. }) {
                continue;
            }
            if let Ok((next, _)) = apply(&state, action) {
                state = next;
            }
        }
        let escrow_before = state.total - state.claimed;
        let (cancelled, refund, event) = cancel(&state, C, cancel_t).unwrap();
        let record = cancelled.cancelled.as_ref().unwrap();
        let vested = record.vested_at_cancel;
        let unclaimed_vested = vested - state.claimed;

        prop_assert_eq!(vested + refund, state.total);
        prop_assert_eq!(refund + unclaimed_vested, escrow_before);
        prop_assert_eq!(cancelled.claimable_at(u64::MAX), unclaimed_vested);
        prop_assert_eq!(
            event,
            Event::Cancelled {
                vested_at_cancel: vested,
                refund,
                at: state.effective_time(cancel_t),
            }
        );
        check_conservation(&cancelled, u64::MAX);
    }

    /// Proves claims after cancellation never exceed vested_at_cancel regardless of subsequent clock values.
    #[test]
    fn claims_after_cancel_never_exceed_vested_at_cancel(
        kind in kind_strategy(),
        total_hint in 1u128..1_000_000,
        created_at in 0u64..500,
        pre_actions in prop::collection::vec(action_strategy(), 0..8),
        cancel_t in 0u64..3_000,
        post_times in prop::collection::vec(u64_boundary_strategy(), 1..15),
    ) {
        let mut state = build_schedule(kind, total_hint, true, false, C, D, created_at);
        for action in pre_actions {
            if matches!(action, Action::Cancel { .. } | Action::MakeIrrevocable { .. }) {
                continue;
            }
            if let Ok((next, _)) = apply(&state, action) {
                state = next;
            }
        }
        let (mut state, refund, _) = cancel(&state, C, cancel_t).unwrap();
        let cap = state.cancelled.as_ref().unwrap().vested_at_cancel;

        for t in post_times {
            prop_assert_eq!(state.vested_at(t), cap);
            match claim(&state, state.beneficiary, t, false) {
                Ok((next, amount, _)) => {
                    prop_assert!(amount > 0);
                    prop_assert!(next.claimed <= cap);
                    state = next;
                }
                Err(VestingError::NothingClaimable { next_unlock, reason }) => {
                    prop_assert_eq!(state.claimed, cap);
                    prop_assert_eq!(next_unlock, None);
                    prop_assert_eq!(reason, WaitingFor::CancelledAndFullyClaimed);
                }
                Err(other) => prop_assert!(false, "unexpected error after cancel: {:?}", other),
            }
            check_conservation(&state, t);
        }
        prop_assert!(state.claimed <= cap);
        prop_assert_eq!(cap + refund, state.total);
    }

    /// Proves only the designated authority can cancel, signal, or transfer, and a transferred schedule pays only the new beneficiary.
    #[test]
    fn authorities_enforce_exact_caller_and_transfer_redirects_claims(
        kind in kind_strategy(),
        total_hint in 1u128..1_000_000,
        t in 1u64..3_000,
    ) {
        // Distinct roles: creator=A, beneficiary=B, cancel_authority=C, milestone_authority=D, stranger=E.
        let mut state = build_schedule(kind, total_hint, true, true, C, D, 0);

        // Only cancel_authority (C) may cancel; A, B, D, E are refused.
        for wrong in [A, B, D, E] {
            prop_assert_eq!(
                cancel(&state, wrong, t).unwrap_err(),
                VestingError::NotCancelAuthority
            );
        }
        // Only cancel_authority (C) or creator (A) may make_irrevocable; B, D, E are refused.
        for wrong in [B, D, E] {
            prop_assert_eq!(
                make_irrevocable(&state, wrong, t).unwrap_err(),
                VestingError::NotCancelAuthority
            );
        }
        // Only milestone_authority (D) may signal; A, B, C, E are refused.
        for wrong in [A, B, C, E] {
            prop_assert_eq!(
                signal_milestone(&state, wrong, 0, t).unwrap_err(),
                VestingError::NotMilestoneAuthority
            );
        }
        // Only beneficiary (B) may transfer or claim; A, C, D, E are refused.
        for wrong in [A, C, D, E] {
            prop_assert_eq!(
                transfer_beneficiary(&state, wrong, E, t).unwrap_err(),
                VestingError::NotBeneficiary
            );
            prop_assert_eq!(
                claim(&state, wrong, u64::MAX, false).unwrap_err(),
                VestingError::NotBeneficiary
            );
        }

        // Unlock all tranches for milestone schedules via the milestone authority D.
        let count = state.kind.tranche_count();
        for index in 0..count {
            state = signal_milestone(&state, D, index, t).unwrap().0;
        }

        // Transfer beneficiary B -> E; old beneficiary B can no longer claim or transfer, E receives everything.
        let (transferred, _) = transfer_beneficiary(&state, B, E, t).unwrap();
        prop_assert_eq!(transferred.beneficiary, E);
        prop_assert_eq!(
            claim(&transferred, B, u64::MAX, false).unwrap_err(),
            VestingError::NotBeneficiary
        );
        prop_assert_eq!(
            transfer_beneficiary(&transferred, B, C, t).unwrap_err(),
            VestingError::NotBeneficiary
        );
        let (paid, amount, _) = claim(&transferred, E, u64::MAX, false).unwrap();
        prop_assert_eq!(amount, transferred.total);
        prop_assert_eq!(paid.claimed, transferred.total);
        check_conservation(&paid, u64::MAX);
    }

    /// Proves irrevocable schedules can never be cancelled and the cancelable=false flag is strictly one-way.
    #[test]
    fn irrevocable_is_one_way_and_can_never_be_cancelled(
        kind in kind_strategy(),
        total_hint in 1u128..1_000_000,
        initially_cancelable in any::<bool>(),
        actions in prop::collection::vec(action_strategy(), 0..20),
        cancel_t in 0u64..3_000,
    ) {
        let mut state = build_schedule(kind, total_hint, initially_cancelable, true, C, D, 0);
        if initially_cancelable {
            state = make_irrevocable(&state, C, 10).unwrap().0;
        }
        prop_assert!(!state.cancelable);
        prop_assert_eq!(
            make_irrevocable(&state, C, 20).unwrap_err(),
            VestingError::AlreadyIrrevocable
        );
        prop_assert_eq!(
            cancel(&state, C, cancel_t).unwrap_err(),
            VestingError::NotCancelable
        );

        for action in actions {
            if let Ok((next, _)) = apply(&state, action) {
                prop_assert!(!next.cancelable, "cancelable flipped back to true");
                prop_assert!(next.cancelled.is_none(), "irrevocable schedule was cancelled");
                state = next;
            }
        }
        prop_assert_eq!(
            cancel(&state, C, u64::MAX).unwrap_err(),
            VestingError::NotCancelable
        );
        prop_assert_eq!(
            make_irrevocable(&state, C, u64::MAX).unwrap_err(),
            VestingError::AlreadyIrrevocable
        );
    }

    /// Proves backwards clock steps never lower claimable amounts due to the monotonic high-water mark.
    #[test]
    fn time_backwards_never_lowers_claimable(
        total in 1u128..1_000_000,
        times in prop::collection::vec(0u64..2_000, 1..30),
    ) {
        let mut state = linear(total, 0, 1_000);
        let mut previous = state.claimable_at(0);
        for t in times {
            let now = state.claimable_at(t);
            prop_assert!(now >= previous, "time going backwards lowered claimable");
            previous = now;
            if let Ok((next, _, _)) = claim(&state, B, t, false) {
                state = next;
                previous = state.claimable_at(t);
            }
        }
    }

    /// Proves linear vested_at is monotone, bounded by total, and exact at end across full u128 totals.
    #[test]
    fn vested_is_monotone_and_bounded(
        total in 1u128..u128::MAX,
        start in 0u64..1_000,
        end_delta in 1u64..1_000_000,
        ts in prop::collection::vec(0u64..2_000_000, 1..30),
    ) {
        let end = start + end_delta;
        let state = linear(total, start, end);
        let mut ordered = ts;
        ordered.sort_unstable();
        let mut previous = 0;
        for t in ordered {
            let vested = state.vested_at(t);
            prop_assert!(vested >= previous, "vested went down at t={}", t);
            prop_assert!(vested <= total, "vested exceeded total at t={}", t);
            previous = vested;
        }
        prop_assert_eq!(state.vested_at(end), total, "vested(end) must be exact");
    }

    /// Proves clocks at or around start, cliff, end, and u64 extremes never panic and never overpay.
    #[test]
    fn clock_boundaries_and_u64_extremes_never_panic_or_overpay(
        total in u128_amount_strategy(),
        raw_a in u64_boundary_strategy(),
        raw_b in u64_boundary_strategy(),
        raw_cliff in u64_boundary_strategy(),
        use_cliff in any::<bool>(),
    ) {
        let (start, end) = if raw_a < raw_b {
            (raw_a, raw_b)
        } else if raw_b < raw_a {
            (raw_b, raw_a)
        } else if raw_a == u64::MAX {
            (u64::MAX - 1, u64::MAX)
        } else {
            (raw_a, raw_a + 1)
        };
        let span = end - start;
        let cliff = start + (raw_cliff % span);
        let kind = if use_cliff {
            ScheduleKind::CliffLinear { start, cliff, end }
        } else {
            ScheduleKind::Linear { start, end }
        };

        let mut probes = vec![
            0u64,
            1u64,
            start.saturating_sub(1),
            start,
            start.saturating_add(1),
            cliff.saturating_sub(1),
            cliff,
            cliff.saturating_add(1),
            end.saturating_sub(1),
            end,
            end.saturating_add(1),
            u64::MAX - 1,
            u64::MAX,
        ];
        probes.sort_unstable();
        probes.dedup();

        // Read-only boundary checks from a schedule created at t = 0.
        let fresh = build_schedule(kind.clone(), total, true, false, A, A, 0);
        let mut prev_vested = 0u128;
        for &t in &probes {
            let v = fresh.vested_at(t);
            prop_assert!(v >= prev_vested, "vested decreased at t={}", t);
            prop_assert!(v <= total, "vested exceeded total at t={}", t);
            if use_cliff && t < cliff {
                prop_assert_eq!(v, 0, "vested before cliff at t={}", t);
            }
            if t <= start {
                prop_assert_eq!(v, 0, "vested at or before start at t={}", t);
            }
            if t >= end {
                prop_assert_eq!(v, total, "vested at or after end must be total");
            }
            let _ = next_unlock(&fresh, t);
            prev_vested = v;
        }

        // Sequential claims across every boundary probe never panic and never overpay.
        let mut state = fresh;
        let mut paid = 0u128;
        for &t in &probes {
            if let Ok((next, amount, _)) = claim(&state, B, t, false) {
                paid = paid.checked_add(amount).expect("paid overflow");
                prop_assert_eq!(paid, next.claimed);
                prop_assert!(paid <= total);
                check_conservation(&next, t);
                state = next;
            }
        }
        prop_assert_eq!(paid, total);
        prop_assert_eq!(claim(&state, B, u64::MAX, false).unwrap_err().code(), 9);
    }

    /// Proves signalling the same milestone index twice fails deterministically and never unlocks twice.
    #[test]
    fn a_second_milestone_signal_never_unlocks_twice(
        parts in prop::collection::vec(1u128..10_000, 1..=MAX_TRANCHES),
        index in 0usize..MAX_TRANCHES,
    ) {
        let state = milestone(parts);
        if index >= state.kind.tranche_count() {
            return Ok(());
        }
        let (signalled, amount, _) = signal_milestone(&state, A, index, 1).unwrap();
        prop_assert_eq!(signalled.claimable_at(1), amount);
        prop_assert!(signal_milestone(&signalled, A, index, 2).is_err());
        prop_assert_eq!(signalled, {
            let mut again = state.clone();
            again.set_signalled(index);
            again.last_time = 1;
            again
        });
    }

    /// Proves token sponsor float deposits, per-claim draws, and completion refunds conserve deposit, never underflow, and never refund twice.
    #[test]
    fn token_sponsor_float_conserves_deposit_never_underflows_or_refunds_twice(
        kind in kind_strategy(),
        total_hint in 1u128..1_000_000,
        deposit in float_amount_strategy(),
        per_claim in float_amount_strategy(),
        actions in prop::collection::vec(action_strategy(), 0..25),
    ) {
        let mut state = build_schedule(kind, total_hint, true, true, C, D, 0);
        let mut sponsor = SponsorModel::new(deposit, per_claim);
        sponsor.check_invariants(&state);

        for action in actions {
            if let Ok((next, event)) = apply(&state, action) {
                if let Event::Claimed { to_private, .. } = event {
                    sponsor.on_claim(to_private);
                }
                sponsor.settle_if_done(&next);
                sponsor.check_invariants(&next);
                state = next;
            }
        }

        // Complete the schedule (signal any remaining tranches, claim remainder) and verify final refund.
        if state.cancelled.is_none() {
            let count = state.kind.tranche_count();
            for index in 0..count {
                if let Ok((next, _, _)) = signal_milestone(&state, state.milestone_authority, index, 3_000) {
                    sponsor.settle_if_done(&next);
                    sponsor.check_invariants(&next);
                    state = next;
                }
            }
        }
        if let Ok((next, _, _)) = claim(&state, state.beneficiary, u64::MAX, true) {
            sponsor.on_claim(true);
            sponsor.settle_if_done(&next);
            sponsor.check_invariants(&next);
            state = next;
        }
        // A post-completion transfer (if transferable) must never trigger a second float refund.
        let other = if state.beneficiary == E { B } else { E };
        if let Ok((next, _)) = transfer_beneficiary(&state, state.beneficiary, other, u64::MAX) {
            sponsor.settle_if_done(&next);
            sponsor.check_invariants(&next);
            state = next;
        }
        prop_assert_eq!(sponsor.float, 0);
        sponsor.check_invariants(&state);
    }

    /// Proves create_batch produces identical states and events to N single create calls, and reports the first failing item or oversize batch.
    #[test]
    fn batch_creation_equals_n_single_creations(
        items in prop::collection::vec(create_params_strategy(), 0..=40),
        t in 0u64..10_000,
        bad_pos in 0usize..40,
    ) {
        let (batch_states, batch_events) = create_batch(items.clone(), t).unwrap();
        let mut single_states = Vec::with_capacity(items.len());
        let mut single_events = Vec::with_capacity(items.len());
        for item in &items {
            let (s, e) = create(item.clone(), t).unwrap();
            single_states.push(s);
            single_events.push(e);
        }
        prop_assert_eq!(batch_states, single_states);
        prop_assert_eq!(batch_events, single_events);

        // Injecting one invalid item fails at that exact index with the single-item error.
        if let Some(first) = items.first() {
            let idx = bad_pos % items.len();
            let mut corrupted = items.clone();
            corrupted[idx].total = 0;
            let expected_err = create(corrupted[idx].clone(), t).unwrap_err();
            let batch_err = create_batch(corrupted, t).unwrap_err();
            prop_assert_eq!(
                batch_err,
                VestingError::BatchItemFailed {
                    index: idx,
                    source: Box::new(expected_err),
                }
            );

            // Exceeding MAX_BATCH fails with BatchTooLarge.
            let oversized = vec![first.clone(); MAX_BATCH + 1];
            prop_assert_eq!(
                create_batch(oversized, t).unwrap_err(),
                VestingError::BatchTooLarge { len: MAX_BATCH + 1 }
            );
        }
    }
}
