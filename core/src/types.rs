//! Plain types shared with the future on-chain program.

use borsh::{BorshDeserialize, BorshSerialize};

use crate::math::mul_div_floor;

/// An account address. Maps to the LEZ account id.
pub type AccountId = [u8; 32];
/// A token amount.
pub type Amount = u128;
/// Milliseconds, like the LEZ clock.
pub type Timestamp = u64;
/// The token definition's account.
pub type TokenId = [u8; 32];

/// Maximum number of milestone tranches in one schedule. Bounded so that the
/// signalled bitmap in the state stays small.
pub const MAX_TRANCHES: usize = 32;

/// On-chain upper bound on the number of schedules one create transaction may carry, matching the
/// deployed LEZ v0.4.1 image (`657e2f3`, `Ag79c…`).
///
/// The binding chain limit is the 10,000,000-cycle execution cap of a public transaction (measured
/// 2026-12-14 in `docs/COSTS.md`: 129 native / 63 token schedules apply; 130 / 64 revert).
/// Keeping `MAX_BATCH = 140` on chain avoids shrinking what already works on chain; the SDK and
/// CLI enforce the tighter client-side safe limits (`MAX_NATIVE_BATCH = 120`, `MAX_TOKEN_BATCH =
/// 60`) before simulating. Larger batches need `--gas-limit 10000000`.
pub const MAX_BATCH: usize = 140;

/// Current borsh layout version of [`Schedule`].
pub const STATE_VERSION: u8 = 1;

/// Waiting period (365 days in milliseconds) after which the creator may withdraw any remaining
/// fee float even if vested tokens remain unclaimed (owner's P-01 rule):
/// - for uncancelled time-based schedules (`Linear`, `CliffLinear`), measured from `end`;
/// - for cancelled schedules with unclaimed vested tokens, measured from `CancelRecord.at`;
/// - for uncancelled `Milestone` schedules (which have no `end`), measured from `Schedule.last_time`
///   (the last state change recorded on the schedule).
pub const FLOAT_WITHDRAW_DELAY_MS: Timestamp = 365 * 24 * 60 * 60 * 1_000;

/// The three schedule kinds listed in RFP Functionality 1.
#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub enum ScheduleKind {
    /// Nothing before `cliff`; at `cliff` the amount accrued since `start`
    /// unlocks at once, then linear release to `end`. `cliff == start` is
    /// allowed (that is plain linear with a cliff marker).
    CliffLinear {
        start: Timestamp,
        cliff: Timestamp,
        end: Timestamp,
    },
    /// Accrues continuously from `start` to `end`.
    Linear { start: Timestamp, end: Timestamp },
    /// The milestone authority signals tranche `i`; each signal unlocks that
    /// fixed amount. The tranches must sum to the schedule total.
    Milestone { tranches: Vec<Amount> },
}

impl ScheduleKind {
    /// Number of milestone tranches, or 0 for a time-based schedule.
    pub fn tranche_count(&self) -> usize {
        match self {
            ScheduleKind::Milestone { tranches } => tranches.len(),
            _ => 0,
        }
    }
}

/// Recorded when a cancelable schedule is cancelled.
#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct CancelRecord {
    /// Effective time of the cancellation (after the high-water mark).
    pub at: Timestamp,
    /// Vested amount frozen at cancellation. Vested-but-unclaimed tokens stay
    /// claimable by the beneficiary after cancellation.
    pub vested_at_cancel: Amount,
}

/// The full on-chain state of one vesting schedule.
#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub creator: AccountId,
    pub beneficiary: AccountId,
    pub token: TokenId,
    pub total: Amount,
    pub claimed: Amount,
    pub kind: ScheduleKind,
    pub cancelable: bool,
    pub transferable: bool,
    /// Defaults to `creator`. Soft requirement in the RFP.
    pub cancel_authority: AccountId,
    /// Defaults to `creator`. Soft requirement in the RFP.
    pub milestone_authority: AccountId,
    /// Signalled-milestones bitmap: one bit per tranche, packed into u64 words.
    pub signalled: Vec<u64>,
    pub cancelled: Option<CancelRecord>,
    /// High-water mark for time: canonical time can go backwards, so every
    /// operation uses `max(t, last_time)` and stores the result.
    pub last_time: Timestamp,
    pub version: u8,
}

impl Schedule {
    /// Apply the high-water mark to a supplied time.
    pub fn effective_time(&self, t: Timestamp) -> Timestamp {
        t.max(self.last_time)
    }

    /// Is milestone tranche `index` signalled?
    pub fn is_signalled(&self, index: usize) -> bool {
        let word = index / 64;
        let bit = index % 64;
        self.signalled
            .get(word)
            .map(|w| w & (1u64 << bit) != 0)
            .unwrap_or(false)
    }

    /// Mark milestone tranche `index` as signalled.
    pub fn set_signalled(&mut self, index: usize) {
        let word = index / 64;
        let bit = index % 64;
        if self.signalled.len() <= word {
            self.signalled.resize(word + 1, 0);
        }
        self.signalled[word] |= 1u64 << bit;
    }

    /// Sum of the amounts of signalled milestone tranches.
    pub fn signalled_total(&self) -> Amount {
        match &self.kind {
            ScheduleKind::Milestone { tranches } => tranches
                .iter()
                .enumerate()
                .filter(|(i, _)| self.is_signalled(*i))
                .map(|(_, amount)| *amount)
                .fold(0u128, u128::saturating_add),
            _ => 0,
        }
    }

    /// Amount vested at time `t`. For a cancelled schedule this is frozen at
    /// the cancellation record; otherwise the high-water mark is applied.
    pub fn vested_at(&self, t: Timestamp) -> Amount {
        if let Some(record) = &self.cancelled {
            return record.vested_at_cancel;
        }
        let t = self.effective_time(t);
        match &self.kind {
            ScheduleKind::Linear { start, end } => Self::linear_vested(self.total, *start, *end, t),
            ScheduleKind::CliffLinear { start, cliff, end } => {
                if t < *cliff {
                    0
                } else {
                    Self::linear_vested(self.total, *start, *end, t)
                }
            }
            ScheduleKind::Milestone { .. } => self.signalled_total(),
        }
    }

    fn linear_vested(total: Amount, start: Timestamp, end: Timestamp, t: Timestamp) -> Amount {
        if t <= start {
            return 0;
        }
        if t >= end {
            return total;
        }
        mul_div_floor(total, t - start, end - start)
    }

    /// Amount currently claimable at time `t`.
    pub fn claimable_at(&self, t: Timestamp) -> Amount {
        self.vested_at(t).saturating_sub(self.claimed)
    }

    /// Whether the creator is eligible to withdraw any remaining fee float at time `t`
    /// (owner's P-01 rule):
    /// - allowed when fully claimed (`claimed >= total`);
    /// - allowed when cancelled and everything vested at cancellation has been claimed
    ///   (`claimed >= cancel.vested_at_cancel`);
    /// - cancelled with unclaimed vested tokens: refused until strictly more than
    ///   [`FLOAT_WITHDRAW_DELAY_MS`] (365 days) after `cancel.at`;
    /// - uncancelled time-based schedules (`Linear`, `CliffLinear`): allowed strictly more than
    ///   [`FLOAT_WITHDRAW_DELAY_MS`] (365 days) past `end`, whatever is unclaimed;
    /// - uncancelled `Milestone` schedules (no `end`): allowed strictly more than
    ///   [`FLOAT_WITHDRAW_DELAY_MS`] (365 days) after `last_time` (the last state change recorded
    ///   on the schedule).
    pub fn can_withdraw_float(&self, t: Timestamp) -> bool {
        if self.claimed >= self.total {
            return true;
        }
        let t = self.effective_time(t);
        if let Some(cancel) = &self.cancelled {
            if self.claimed >= cancel.vested_at_cancel {
                return true;
            }
            return t.saturating_sub(cancel.at) > FLOAT_WITHDRAW_DELAY_MS;
        }
        match &self.kind {
            ScheduleKind::Linear { end, .. } | ScheduleKind::CliffLinear { end, .. } => {
                t.saturating_sub(*end) > FLOAT_WITHDRAW_DELAY_MS
            }
            ScheduleKind::Milestone { .. } => {
                t.saturating_sub(self.last_time) > FLOAT_WITHDRAW_DELAY_MS
            }
        }
    }

    /// Smallest time at or after `t` at which something becomes claimable, or
    /// `None` if nothing ever will. Milestone schedules always return `None`:
    /// their unlocks are driven by the milestone authority, not by time.
    pub fn next_unlock_after(&self, t: Timestamp) -> Option<Timestamp> {
        if self.cancelled.is_some() {
            return None;
        }
        if matches!(self.kind, ScheduleKind::Milestone { .. }) {
            return None;
        }
        if self.claimed >= self.total {
            return None;
        }
        let t = self.effective_time(t);
        let end = match &self.kind {
            ScheduleKind::Linear { end, .. } => *end,
            ScheduleKind::CliffLinear { end, .. } => *end,
            ScheduleKind::Milestone { .. } => unreachable!(),
        };
        if t >= end {
            return None;
        }

        let current = self.claimable_at(t);
        if self.claimable_at(end) <= current {
            return None;
        }

        // `claimable_at` is monotone in t, so binary search for the first time
        // at which claimable grows beyond what is already claimable at `t`.
        let mut lo = t.saturating_add(1);
        let mut hi = end;
        if lo > hi {
            return None;
        }
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.claimable_at(mid) > current {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        Some(lo)
    }
}

/// Parameters supplied by the creator. `None` means "use the RFP default".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateParams {
    pub creator: AccountId,
    pub beneficiary: AccountId,
    pub token: TokenId,
    pub total: Amount,
    pub kind: ScheduleKind,
    /// `None` defaults to `true` (RFP Functionality 3).
    pub cancelable: Option<bool>,
    /// `None` defaults to `false`. Fixed at creation, never changes.
    pub transferable: Option<bool>,
    /// `None` defaults to `creator`.
    pub cancel_authority: Option<AccountId>,
    /// `None` defaults to `creator`.
    pub milestone_authority: Option<AccountId>,
}

impl CreateParams {
    /// A simple linear schedule with all RFP defaults applied.
    pub fn linear(
        creator: AccountId,
        beneficiary: AccountId,
        token: TokenId,
        total: Amount,
        start: Timestamp,
        end: Timestamp,
    ) -> Self {
        Self {
            creator,
            beneficiary,
            token,
            total,
            kind: ScheduleKind::Linear { start, end },
            cancelable: None,
            transferable: None,
            cancel_authority: None,
            milestone_authority: None,
        }
    }
}
