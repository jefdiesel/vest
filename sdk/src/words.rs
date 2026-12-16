//! Plain-words fee lines and privacy disclosure shared by the CLI and the Basecamp module.

use crate::backend::FeePayer;
use crate::client::PreClaimSummary;
use std::fmt::Display;

/// The fee lines of a pre-claim summary (RFP Usability 4).
pub fn fee_lines(summary: &PreClaimSummary) -> Vec<String> {
    let Some(estimate) = &summary.fee else {
        return vec![if summary.claimable == 0 {
            "estimated fee: none (nothing to claim now)".to_string()
        } else {
            "estimated fee: 0 (local ledger: no fees)".to_string()
        }];
    };
    // Never print a reverting simulation's gas burn as if it were the cost of claiming.
    if let Some(reason) = &estimate.revert_reason {
        return vec![format!("the simulated claim REVERTS: {}", reason)];
    }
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
    lines
}

/// The RFP Privacy disclosure, shown before every private claim.
pub fn privacy_disclosure(
    amount: impl Display,
    beneficiary: &str,
    id: u64,
    destination: &str,
) -> String {
    format!(
        "Privacy disclosure — claim to a private account\n\
         Claiming {} from schedule {}.\n\
         Visible on-chain: the claim amount ({}), the beneficiary address ({}), and the vesting schedule address.\n\
         The fee is paid in public from {}.\n\
         Not traceable: the destination private account ({}) and any subsequent movements of the claimed tokens.\n\
         A one-time address receives it; only your wallet can link it to your account.",
        amount, id, amount, beneficiary, beneficiary, destination
    )
}

/// Plain-words notice for a fee-float top-up (P-03): names who pays, states that the top-up is
/// non-refundable to the payer, and states that unused float goes back to the creator
/// automatically with the last claim (or via `float-withdraw` after 365 days unclaimed).
pub fn float_top_up_notice(
    amount: impl Display,
    payer: &str,
    creator: &str,
    when_withdrawable: &str,
) -> String {
    format!(
        "Float top-up notice:\n\
         - Paying account: {} (amount: {} LEZ)\n\
         - Not refundable to the payer: any unused float belongs to the schedule's creator ({}).\n\
         - Return to creator: any remaining float goes back to {} {}.",
        payer, amount, creator, creator, when_withdrawable
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccountKind, FeeEstimate, FeePayer, PreClaimSummary};
    use vesting_core::Amount;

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

    #[test]
    fn reverting_simulation_never_prints_fee_as_cost() {
        let mut s = summary(80_006_192, 80_006_192, 100_000_000, FeePayer::Caller);
        s.fee.as_mut().unwrap().revert_reason = Some("target holding missing".into());
        let lines = fee_lines(&s);
        assert_eq!(
            lines,
            vec!["the simulated claim REVERTS: target holding missing".to_string()]
        );
        assert!(!lines
            .iter()
            .any(|l| l.contains("80006192") || l.contains("estimated fee")));
    }

    #[test]
    fn privacy_disclosure_names_public_fee_and_one_time_address() {
        let text = privacy_disclosure("2 LEZ", "alice", 3, "Private/Dest");
        assert!(text.contains("Privacy disclosure"));
        assert!(text.contains("Claiming 2 LEZ from schedule 3."));
        assert!(text.contains("Visible on-chain:"));
        assert!(text.contains("The fee is paid in public from alice."));
        assert!(text.contains("Not traceable: the destination private account (Private/Dest)"));
        assert!(text.contains(
            "A one-time address receives it; only your wallet can link it to your account."
        ));
    }
}
