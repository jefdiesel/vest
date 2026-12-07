//! Plain-words output for the CLI.

use chrono::{DateTime, Utc};
use vesting_core::{
    next_unlock, AccountId, Amount, Schedule, ScheduleKind, Timestamp, VestingError, WaitingFor,
};

/// A UTC timestamp such as `2027-01-01 00:00 UTC`.
pub fn utc(milliseconds: Timestamp) -> String {
    match DateTime::<Utc>::from_timestamp_millis(milliseconds as i64) {
        Some(date) => date.format("%Y-%m-%d %H:%M UTC").to_string(),
        None => format!("{} ms (outside the supported date range)", milliseconds),
    }
}

pub fn human_duration(from: Timestamp, to: Timestamp) -> String {
    let seconds = to.saturating_sub(from) / 1_000;
    if seconds < 60 {
        return format!("{} seconds", seconds);
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{} minutes", minutes);
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{} hours", hours);
    }
    format!("{} days", hours / 24)
}

/// The fee lines of a pre-claim summary (RFP Usability 4).
pub fn fee_lines(summary: &vesting_sdk::PreClaimSummary) -> Vec<String> {
    use vesting_sdk::FeePayer;
    let Some(estimate) = &summary.fee else {
        return vec![if summary.claimable == 0 {
            "estimated fee: none (nothing to claim now)".to_string()
        } else {
            "estimated fee: 0 (local ledger: no fees)".to_string()
        }];
    };
    let payer = match estimate.payer {
        FeePayer::Caller => "the claiming public account",
        FeePayer::ClaimTarget => "a pre-funded private account in the wallet",
    };
    let mut lines = vec![format!(
        "estimated fee: {} native LEZ, paid by {} (reserve {})",
        estimate.fee, payer, estimate.reserve
    )];
    if let Some(have) = estimate.available {
        let need = estimate.needed();
        lines.push(if have >= need {
            format!("fee check: ok (the payer will have {})", have)
        } else {
            format!(
                "fee check: NOT ENOUGH: the payer will have {}, {} short",
                have,
                need - have
            )
        });
    }
    if let Some(reason) = &estimate.revert_reason {
        lines.push(format!("the simulated claim REVERTS: {}", reason));
    }
    lines
}

/// One line describing the next unlock, using the words from the RFP.
pub fn next_unlock_line(state: &Schedule, now: Timestamp) -> String {
    if state.cancelled.is_some() {
        return "next unlock: none (the schedule was cancelled)".to_string();
    }
    if matches!(state.kind, ScheduleKind::Milestone { .. }) && state.claimed < state.total {
        return "next unlock: awaiting a milestone signal".to_string();
    }
    match next_unlock(state, now) {
        Some(at) => format!("next unlock in {} ({})", human_duration(now, at), utc(at)),
        None if state.claimable_at(now) > 0 => format!(
            "next unlock: none (fully vested; {} not yet claimed)",
            state.claimable_at(now)
        ),
        None => "next unlock: none (everything vested has been claimed)".to_string(),
    }
}

pub fn schedule_kind_line(state: &Schedule) -> String {
    match &state.kind {
        ScheduleKind::Linear { start, end } => {
            format!("type: linear from {} to {}", utc(*start), utc(*end))
        }
        ScheduleKind::CliffLinear { start, cliff, end } => format!(
            "type: cliff + linear, start {}, cliff {}, end {}",
            utc(*start),
            utc(*cliff),
            utc(*end)
        ),
        ScheduleKind::Milestone { tranches } => format!(
            "type: milestone, {} tranches: {}",
            tranches.len(),
            tranches
                .iter()
                .map(|amount| amount.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub fn show(
    id: u64,
    state: &Schedule,
    now: Timestamp,
    display: impl Fn(&AccountId) -> String,
) -> String {
    let mut lines = vec![
        format!("schedule {}", id),
        schedule_kind_line(state),
        format!("token: {}", display(&state.token)),
        format!("creator: {}", display(&state.creator)),
        format!("beneficiary: {}", display(&state.beneficiary)),
        format!("total: {}", state.total),
        format!("claimed: {}", state.claimed),
        format!("claimable now: {}", state.claimable_at(now)),
        next_unlock_line(state, now),
        format!(
            "cancelable: {}",
            if state.cancelable {
                "yes"
            } else {
                "no, irrevocable"
            }
        ),
        format!(
            "transferable: {}",
            if state.transferable { "yes" } else { "no" }
        ),
    ];
    if let Some(record) = &state.cancelled {
        lines.push(format!(
            "cancelled at {}; vested at cancellation {}, refund {}",
            utc(record.at),
            record.vested_at_cancel,
            state.total - record.vested_at_cancel
        ));
    }
    lines.join("\n")
}

pub fn error(error: &VestingError) -> String {
    format!("error: {} (code {})", error.message(), error.code())
}

pub fn waiting_reason(reason: &WaitingFor) -> String {
    match reason {
        WaitingFor::Cliff { at } => format!("waiting for the cliff at {}", utc(*at)),
        WaitingFor::Accrual { at: Some(at) } => {
            format!("waiting for accrual; next unlock at {}", utc(*at))
        }
        WaitingFor::Accrual { at: None } => "waiting for accrual".to_string(),
        WaitingFor::Milestone => "waiting for a milestone signal".to_string(),
        WaitingFor::FullyClaimed => "everything vested has been claimed".to_string(),
        WaitingFor::CancelledAndFullyClaimed => {
            "cancelled and everything vested at cancellation has been claimed".to_string()
        }
    }
}

/// The RFP Privacy disclosure, printed before every private claim.
pub fn privacy_disclosure(amount: Amount, beneficiary: &str, id: u64, destination: &str) -> String {
    format!(
        "Privacy disclosure — claim to a private account\n\
         Claiming {} from schedule {}.\n\
         Visible on-chain: the claim amount ({}), the beneficiary address ({}), and the vesting schedule address.\n\
         Not traceable: the destination private account ({}) and any subsequent movements of the claimed tokens.",
        amount, id, amount, beneficiary, destination
    )
}

/// Plain-words summary of an allocation plan before (or instead of) sending batches.
pub fn allocation_plan(
    plan: &vesting_sdk::AllocationPlan,
    creator: &str,
    token: &str,
) -> Vec<String> {
    let s = &plan.summary;
    let asset = if s.is_native { "native LEZ" } else { "token" };
    let mut lines = vec![
        format!(
            "allocation plan: {} schedule(s) in {} batch(es) (max {} per batch, {})",
            s.total_rows, s.batch_count, s.batch_size, asset
        ),
        format!("creator: {}", creator),
        format!("token: {}", token),
        format!("total escrow: {}", s.total_escrow),
    ];
    if s.total_sponsor_float > 0 {
        lines.push(format!(
            "sponsor float: {} native LEZ ({} deposit x {} schedule(s), {} per private claim)",
            s.total_sponsor_float, s.sponsor.deposit, s.total_rows, s.sponsor.per_claim
        ));
    } else {
        lines.push("sponsor float: 0 native LEZ".to_string());
    }
    lines.push(format!(
        "estimated creation fees: {} native LEZ (reserve {}, paid by creator)",
        s.total_estimated_fee.fee, s.total_estimated_fee.reserve
    ));
    if s.batch_count > 1 {
        for batch in &plan.batches {
            lines.push(format!(
                "  batch {}/{}: {} schedule(s), escrow {}, sponsor float {}, estimated fee {} (reserve {})",
                batch.batch_index + 1,
                s.batch_count,
                batch.params.len(),
                batch.escrow,
                batch.sponsor_float,
                batch.estimated_fee.fee,
                batch.estimated_fee.reserve
            ));
        }
    }
    if s.needs_raised_gas_limit {
        lines.push(
            "note: a batch exceeds the LEZ wallet's 2,000,000 default gas limit; pass --gas-limit 10000000 on LEZ"
                .to_string(),
        );
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use vesting_sdk::{AccountKind, FeeEstimate, FeePayer, PreClaimSummary};

    fn summary(fee: Amount, reserve: Amount, have: Amount, payer: FeePayer) -> PreClaimSummary {
        PreClaimSummary {
            schedule: 0,
            claimable: 5,
            estimated_fee: fee,
            fee: Some(FeeEstimate {
                fee,
                reserve,
                payer,
                available: Some(have),
                revert_reason: None,
            }),
            fee_covered: None,
            next_unlock: None,
            destination_kind: AccountKind::Public,
        }
    }

    #[test]
    fn the_fee_check_asks_a_public_payer_for_the_reserve() {
        // Between the fee and the reserve: the sequencer would refuse it.
        let lines = fee_lines(&summary(341_088, 425_032, 350_000, FeePayer::Caller));
        assert_eq!(
            lines[1],
            "fee check: NOT ENOUGH: the payer will have 350000, 75032 short"
        );
        let lines = fee_lines(&summary(341_088, 425_032, 425_032, FeePayer::Caller));
        assert!(lines[1].starts_with("fee check: ok"), "{lines:?}");
        // A private payer's reserve is clamped to its balance: the fee decides.
        let lines = fee_lines(&summary(341_088, 425_032, 350_000, FeePayer::ClaimTarget));
        assert!(lines[1].starts_with("fee check: ok"), "{lines:?}");
        assert!(
            lines[0].contains("pre-funded private account"),
            "{}",
            lines[0]
        );
        assert!(
            !lines[0].contains("what the claim brings it"),
            "{}",
            lines[0]
        );
    }
}
