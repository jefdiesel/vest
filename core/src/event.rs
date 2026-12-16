//! Borsh event records for every state transition. See docs/EVENTS.md.

use borsh::{BorshDeserialize, BorshSerialize};

use crate::types::{AccountId, Amount, ScheduleKind, Timestamp, TokenId};

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Created {
        creator: AccountId,
        beneficiary: AccountId,
        token: TokenId,
        total: Amount,
        kind: ScheduleKind,
        cancelable: bool,
        transferable: bool,
        cancel_authority: AccountId,
        milestone_authority: AccountId,
        /// Effective time of the creation.
        at: Timestamp,
    },
    Claimed {
        amount: Amount,
        to_private: bool,
        claimed_total: Amount,
        /// Effective time of the claim.
        at: Timestamp,
    },
    Cancelled {
        vested_at_cancel: Amount,
        refund: Amount,
        /// Effective time of the cancellation.
        at: Timestamp,
    },
    MilestoneSignalled {
        index: u16,
        amount: Amount,
        /// Effective time of the signal.
        at: Timestamp,
    },
    BeneficiaryTransferred {
        old: AccountId,
        new: AccountId,
        /// Effective time of the transfer.
        at: Timestamp,
    },
    MadeIrrevocable {
        /// Effective time of the change.
        at: Timestamp,
    },
    /// Native LEZ added to a sponsored token schedule's fee float.
    FloatToppedUp {
        payer: AccountId,
        amount: Amount,
        float_total: Amount,
    },
    /// Remaining fee float withdrawn by the schedule's creator.
    FloatWithdrawn {
        recipient: AccountId,
        amount: Amount,
        /// Effective time of the withdrawal.
        at: Timestamp,
    },
    /// Native LEZ drawn from a sponsored token schedule's fee float on a private claim.
    FloatDrawn {
        recipient: AccountId,
        amount: Amount,
        float_remaining: Amount,
        /// Effective time of the claim.
        at: Timestamp,
    },
    /// Remaining fee float automatically refunded to the creator when nothing more can be claimed.
    FloatRefunded {
        recipient: AccountId,
        amount: Amount,
        /// Effective time of the operation that triggered the automatic refund.
        at: Timestamp,
    },
}
