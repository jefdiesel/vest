//! Vest: RFP-017 token vesting on LEZ v0.4.1 — SPEL v0.8.1 IDL source crate.
//!
//! This crate is **not** compiled into the guest image and is **not** a dependency of
//! `vesting-program` or `vesting-core`. It mirrors the deployed program's root message enum
//! ([`Instruction`]), actor state ([`ScheduleState`] and [`ConfigState`]), and event module
//! ([`events`]) in one self-contained crate layout so `spel generate-idl` can parse everything
//! with `syn` in a single pass:
//!
//! ```sh
//! spel generate-idl idl-source --message Instruction --state ScheduleState --state ConfigState --events events
//! ```
//!
//! The unit tests in this crate serialize every mirrored type alongside the real
//! `vesting-program` / `vesting-core` types and assert byte-for-byte Borsh identity and selector
//! identity, so this mirror cannot drift from the deployed program.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::account::AccountId;

pub mod events;

/// What a schedule escrows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Asset {
    Native,
    /// A token of the 0.4 token program `program` (logos-blockchain/lez-programs).
    Token {
        program: AccountId,
        definition: AccountId,
    },
}

/// Fee sponsorship of private token claims, funded by the creator at creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Sponsor {
    /// Native LEZ the creator moves into `(S, native)` at creation.
    pub deposit: u128,
    /// Native LEZ paid to the claim's one-time alias on each private token claim.
    pub per_claim: u128,
}

/// The three schedule kinds listed in RFP Functionality 1.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum ScheduleKind {
    CliffLinear { start: u64, cliff: u64, end: u64 },
    Linear { start: u64, end: u64 },
    Milestone { tranches: Vec<u128> },
}

/// Parameters for one schedule in `Instruction::Create`.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct NewSchedule {
    pub nonce: [u8; 32],
    pub beneficiary: AccountId,
    pub asset: Asset,
    pub total: u128,
    pub kind: ScheduleKind,
    /// `None`: the RFP defaults (cancelable, not transferable, authorities = creator).
    pub cancelable: Option<bool>,
    pub transferable: Option<bool>,
    pub cancel_authority: Option<AccountId>,
    pub milestone_authority: Option<AccountId>,
    /// Token schedules only.
    pub sponsor: Option<Sponsor>,
}

/// Root calls to the caller's own actor `(X, V)`. Append-only.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Instruction {
    /// Creator: create and fund each schedule (native transfer, or token holding + transfer, plus
    /// an optional fee float). Sent to the caller's own actor `(X, V)`; reads the clock.
    Create { schedules: Vec<NewSchedule> },
    /// Beneficiary: pay what vested by the clock (rounded down to `granularity` ms, at least 1)
    /// to `to`. Public claims only (`to_private: false`); private claims must use `ClaimAsOf`.
    Claim {
        schedule: AccountId,
        to: AccountId,
        to_private: bool,
        granularity: u64,
    },
    /// Beneficiary: pay what vested by `as_of`; the transaction is valid only in blocks with
    /// timestamp >= as_of. No clock read: a private claim's proof never expires.
    ClaimAsOf {
        schedule: AccountId,
        to: AccountId,
        to_private: bool,
        as_of: u64,
    },
    /// Cancel authority: refund the unvested part to the creator; what vested stays claimable.
    /// Reads the clock at 1 ms.
    Cancel { schedule: AccountId },
    /// Cancel authority or creator: make a cancelable schedule irrevocable (one-way). Reads the
    /// clock.
    MakeIrrevocable { schedule: AccountId },
    /// Milestone authority: unlock tranche `index`; a repeat is refused (code 18). Reads the
    /// clock.
    SignalMilestone { schedule: AccountId, index: u32 },
    /// Beneficiary of a transferable schedule: hand the position to `new_beneficiary`. Reads the
    /// clock.
    TransferBeneficiary {
        schedule: AccountId,
        new_beneficiary: AccountId,
    },
    /// Program header key `(V, V)` only, write-once: initialize the config PDA `(C, V)` with the
    /// canonical token program id.
    InitConfig { token_program: AccountId },
    /// Anyone: add `amount` native LEZ (`>= per_claim`) to an active sponsored token schedule's
    /// fee float (`per_claim > 0`). Reads the clock at 1 ms.
    TopUpFloat { schedule: AccountId, amount: u128 },
    /// Creator: withdraw the whole remaining fee float when tokens are left unclaimed for more
    /// than 365 days past `end` (or `cancel.at` if cancelled with unclaimed vested tokens; or, for
    /// uncancelled milestones, more than 365 days after `last_time` with no state change). The
    /// float already returns to the creator automatically with the last claim (a later
    /// `WithdrawFloat` gets code 29). Reads the clock at 1 ms.
    WithdrawFloat { schedule: AccountId },
}

/// Operations forwarded from a caller's actor to the schedule actor.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Op {
    Claim { to: AccountId, to_private: bool },
    Cancel,
    MakeIrrevocable,
    SignalMilestone { index: u32 },
    TransferBeneficiary { new_beneficiary: AccountId },
    WithdrawFloat,
    TopUpFloat { amount: u128 },
}

/// A clock read in flight; set and cleared inside one transaction.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Pending {
    Create {
        creator: AccountId,
        params: NewSchedule,
    },
    Op {
        caller: AccountId,
        op: Op,
    },
}

/// Recorded when a cancelable schedule is cancelled.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct CancelRecord {
    pub at: u64,
    pub vested_at_cancel: u128,
}

/// `vesting-core`'s `Schedule`, stored verbatim inside [`ScheduleState`].
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Schedule {
    pub creator: AccountId,
    pub beneficiary: AccountId,
    pub token: AccountId,
    pub total: u128,
    pub claimed: u128,
    pub kind: ScheduleKind,
    pub cancelable: bool,
    pub transferable: bool,
    pub cancel_authority: AccountId,
    pub milestone_authority: AccountId,
    pub signalled: Vec<u64>,
    pub cancelled: Option<CancelRecord>,
    pub last_time: u64,
    pub version: u8,
}

/// The schedule actor `(S, V)`: the core schedule plus the chain's bookkeeping.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ScheduleState {
    pub version: u8,
    pub nonce: [u8; 32],
    pub asset: Asset,
    /// `None` only while the creating clock read is in flight.
    pub schedule: Option<Schedule>,
    pub float: u128,
    pub per_claim: u128,
    pub pending: Option<Pending>,
}

/// The write-once config actor `(C, V)`: leading tag `0xC0`, version `1`, and canonical token
/// program id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ConfigState {
    pub tag: u8,
    pub version: u8,
    pub token_program: AccountId,
}

/// `vesting-core`'s `Event`, carried inside each schedule event payload.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Event {
    Created {
        creator: AccountId,
        beneficiary: AccountId,
        token: AccountId,
        total: u128,
        kind: ScheduleKind,
        cancelable: bool,
        transferable: bool,
        cancel_authority: AccountId,
        milestone_authority: AccountId,
        at: u64,
    },
    Claimed {
        amount: u128,
        to_private: bool,
        claimed_total: u128,
        at: u64,
    },
    Cancelled {
        vested_at_cancel: u128,
        refund: u128,
        at: u64,
    },
    MilestoneSignalled {
        index: u16,
        amount: u128,
        at: u64,
    },
    BeneficiaryTransferred {
        old: AccountId,
        new: AccountId,
        at: u64,
    },
    MadeIrrevocable {
        at: u64,
    },
    FloatToppedUp {
        payer: AccountId,
        amount: u128,
        float_total: u128,
    },
    FloatWithdrawn {
        recipient: AccountId,
        amount: u128,
        at: u64,
    },
    FloatDrawn {
        recipient: AccountId,
        amount: u128,
        float_remaining: u128,
        at: u64,
    },
    FloatRefunded {
        recipient: AccountId,
        amount: u128,
        at: u64,
    },
}

/// An event's data: the schedule it happened to and the core event.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct VestingEvent {
    pub schedule: AccountId,
    pub event: Event,
}

/// Emitted once when `InitConfig` initializes `(C, V)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ConfigInitializedEvent {
    pub config: AccountId,
    pub token_program: AccountId,
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;

    fn a(byte: u8) -> AccountId {
        AccountId::new([byte; 32])
    }

    fn sample_new_schedule() -> (NewSchedule, vesting_program::NewSchedule) {
        (
            NewSchedule {
                nonce: [3; 32],
                beneficiary: a(4),
                asset: Asset::Token {
                    program: a(5),
                    definition: a(6),
                },
                total: 1_000,
                kind: ScheduleKind::Milestone {
                    tranches: vec![400, 600],
                },
                cancelable: Some(true),
                transferable: None,
                cancel_authority: Some(a(7)),
                milestone_authority: None,
                sponsor: Some(Sponsor {
                    deposit: 50,
                    per_claim: 10,
                }),
            },
            vesting_program::NewSchedule {
                nonce: [3; 32],
                beneficiary: a(4),
                asset: vesting_program::Asset::Token {
                    program: a(5),
                    definition: a(6),
                },
                total: 1_000,
                kind: vesting_core::ScheduleKind::Milestone {
                    tranches: vec![400, 600],
                },
                cancelable: Some(true),
                transferable: None,
                cancel_authority: Some(a(7)),
                milestone_authority: None,
                sponsor: Some(vesting_program::Sponsor {
                    deposit: 50,
                    per_claim: 10,
                }),
            },
        )
    }

    #[test]
    fn every_mirrored_instruction_matches_program_borsh_bytes() {
        let (mirror_ns, real_ns) = sample_new_schedule();
        let (s, t) = (a(1), a(2));
        let cases: Vec<(&str, Instruction, vesting_program::Instruction)> = vec![
            (
                "Create",
                Instruction::Create {
                    schedules: vec![mirror_ns],
                },
                vesting_program::Instruction::Create {
                    schedules: vec![real_ns],
                },
            ),
            (
                "Claim",
                Instruction::Claim {
                    schedule: s,
                    to: t,
                    to_private: true,
                    granularity: 60_000,
                },
                vesting_program::Instruction::Claim {
                    schedule: s,
                    to: t,
                    to_private: true,
                    granularity: 60_000,
                },
            ),
            (
                "ClaimAsOf",
                Instruction::ClaimAsOf {
                    schedule: s,
                    to: t,
                    to_private: false,
                    as_of: 1_795_000_000_000,
                },
                vesting_program::Instruction::ClaimAsOf {
                    schedule: s,
                    to: t,
                    to_private: false,
                    as_of: 1_795_000_000_000,
                },
            ),
            (
                "Cancel",
                Instruction::Cancel { schedule: s },
                vesting_program::Instruction::Cancel { schedule: s },
            ),
            (
                "MakeIrrevocable",
                Instruction::MakeIrrevocable { schedule: s },
                vesting_program::Instruction::MakeIrrevocable { schedule: s },
            ),
            (
                "SignalMilestone",
                Instruction::SignalMilestone {
                    schedule: s,
                    index: 7,
                },
                vesting_program::Instruction::SignalMilestone {
                    schedule: s,
                    index: 7,
                },
            ),
            (
                "TransferBeneficiary",
                Instruction::TransferBeneficiary {
                    schedule: s,
                    new_beneficiary: t,
                },
                vesting_program::Instruction::TransferBeneficiary {
                    schedule: s,
                    new_beneficiary: t,
                },
            ),
            (
                "InitConfig",
                Instruction::InitConfig {
                    token_program: a(5),
                },
                vesting_program::Instruction::InitConfig {
                    token_program: a(5),
                },
            ),
            (
                "TopUpFloat",
                Instruction::TopUpFloat {
                    schedule: s,
                    amount: 500,
                },
                vesting_program::Instruction::TopUpFloat {
                    schedule: s,
                    amount: 500,
                },
            ),
            (
                "WithdrawFloat",
                Instruction::WithdrawFloat { schedule: s },
                vesting_program::Instruction::WithdrawFloat { schedule: s },
            ),
        ];

        for (tag, (name, mirror, real)) in cases.into_iter().enumerate() {
            let m_bytes = borsh::to_vec(&mirror).unwrap();
            let r_bytes = borsh::to_vec(&real).unwrap();
            assert_eq!(m_bytes[0] as usize, tag, "{name} Borsh tag");
            assert_eq!(m_bytes, r_bytes, "{name} Borsh bytes");
        }
    }

    #[test]
    fn every_mirrored_state_and_helper_type_matches_program_borsh_bytes() {
        let (mirror_ns, real_ns) = sample_new_schedule();

        // ScheduleState (active + Op::Claim pending)
        let mirror_active = ScheduleState {
            version: 1,
            nonce: [3; 32],
            asset: Asset::Native,
            schedule: Some(Schedule {
                creator: a(1),
                beneficiary: a(4),
                token: a(6),
                total: 1_000,
                claimed: 400,
                kind: ScheduleKind::CliffLinear {
                    start: 10,
                    cliff: 20,
                    end: 30,
                },
                cancelable: true,
                transferable: false,
                cancel_authority: a(7),
                milestone_authority: a(1),
                signalled: vec![1],
                cancelled: Some(CancelRecord {
                    at: 25,
                    vested_at_cancel: 750,
                }),
                last_time: 25,
                version: 1,
            }),
            float: 0,
            per_claim: 0,
            pending: Some(Pending::Op {
                caller: a(4),
                op: Op::Claim {
                    to: a(9),
                    to_private: true,
                },
            }),
        };
        let real_active = vesting_program::ScheduleState {
            version: 1,
            nonce: [3; 32],
            asset: vesting_program::Asset::Native,
            schedule: Some(vesting_core::Schedule {
                creator: [1; 32],
                beneficiary: [4; 32],
                token: [6; 32],
                total: 1_000,
                claimed: 400,
                kind: vesting_core::ScheduleKind::CliffLinear {
                    start: 10,
                    cliff: 20,
                    end: 30,
                },
                cancelable: true,
                transferable: false,
                cancel_authority: [7; 32],
                milestone_authority: [1; 32],
                signalled: vec![1],
                cancelled: Some(vesting_core::CancelRecord {
                    at: 25,
                    vested_at_cancel: 750,
                }),
                last_time: 25,
                version: 1,
            }),
            float: 0,
            per_claim: 0,
            pending: Some(vesting_program::Pending::Op {
                caller: a(4),
                op: vesting_program::Op::Claim {
                    to: a(9),
                    to_private: true,
                },
            }),
        };
        assert_eq!(
            borsh::to_vec(&mirror_active).unwrap(),
            borsh::to_vec(&real_active).unwrap()
        );

        // ScheduleState (in-flight Create pending)
        let mirror_creating = ScheduleState {
            version: 1,
            nonce: [3; 32],
            asset: Asset::Token {
                program: a(5),
                definition: a(6),
            },
            schedule: None,
            float: 50,
            per_claim: 10,
            pending: Some(Pending::Create {
                creator: a(1),
                params: mirror_ns,
            }),
        };
        let real_creating = vesting_program::ScheduleState {
            version: 1,
            nonce: [3; 32],
            asset: vesting_program::Asset::Token {
                program: a(5),
                definition: a(6),
            },
            schedule: None,
            float: 50,
            per_claim: 10,
            pending: Some(vesting_program::Pending::Create {
                creator: a(1),
                params: real_ns,
            }),
        };
        assert_eq!(
            borsh::to_vec(&mirror_creating).unwrap(),
            borsh::to_vec(&real_creating).unwrap()
        );

        // All Op variants
        let op_cases = [
            (
                Op::Claim {
                    to: a(2),
                    to_private: false,
                },
                vesting_program::Op::Claim {
                    to: a(2),
                    to_private: false,
                },
            ),
            (Op::Cancel, vesting_program::Op::Cancel),
            (Op::MakeIrrevocable, vesting_program::Op::MakeIrrevocable),
            (
                Op::SignalMilestone { index: 3 },
                vesting_program::Op::SignalMilestone { index: 3 },
            ),
            (
                Op::TransferBeneficiary {
                    new_beneficiary: a(8),
                },
                vesting_program::Op::TransferBeneficiary {
                    new_beneficiary: a(8),
                },
            ),
            (Op::WithdrawFloat, vesting_program::Op::WithdrawFloat),
            (
                Op::TopUpFloat { amount: 500 },
                vesting_program::Op::TopUpFloat { amount: 500 },
            ),
        ];
        for (m, r) in op_cases {
            assert_eq!(borsh::to_vec(&m).unwrap(), borsh::to_vec(&r).unwrap());
        }

        // ConfigState
        let mirror_cfg = ConfigState {
            tag: vesting_program::CONFIG_STATE_TAG,
            version: vesting_program::CONFIG_VERSION,
            token_program: a(5),
        };
        let real_cfg = vesting_program::ConfigState {
            tag: vesting_program::CONFIG_STATE_TAG,
            version: vesting_program::CONFIG_VERSION,
            token_program: a(5),
        };
        assert_eq!(
            borsh::to_vec(&mirror_cfg).unwrap(),
            borsh::to_vec(&real_cfg).unwrap()
        );
    }

    #[test]
    fn every_mirrored_event_and_selector_matches_program() {
        let sched = a(1);
        let mirror_created = Event::Created {
            creator: a(1),
            beneficiary: a(2),
            token: a(0),
            total: 9,
            kind: ScheduleKind::Linear { start: 1, end: 2 },
            cancelable: true,
            transferable: false,
            cancel_authority: a(1),
            milestone_authority: a(1),
            at: 5,
        };
        let real_created = vesting_core::Event::Created {
            creator: [1; 32],
            beneficiary: [2; 32],
            token: [0; 32],
            total: 9,
            kind: vesting_core::ScheduleKind::Linear { start: 1, end: 2 },
            cancelable: true,
            transferable: false,
            cancel_authority: [1; 32],
            milestone_authority: [1; 32],
            at: 5,
        };
        assert_eq!(
            borsh::to_vec(&events::Created {
                schedule: sched,
                event: mirror_created.clone(),
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_created.clone(),
            })
            .unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::Created")[..8],
            vesting_program::selector(&real_created)
        );

        let mirror_claimed = Event::Claimed {
            amount: 3,
            to_private: true,
            claimed_total: 4,
            at: 6,
        };
        let real_claimed = vesting_core::Event::Claimed {
            amount: 3,
            to_private: true,
            claimed_total: 4,
            at: 6,
        };
        assert_eq!(
            borsh::to_vec(&events::Claimed {
                schedule: sched,
                event: mirror_claimed,
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_claimed.clone(),
            })
            .unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::Claimed")[..8],
            vesting_program::selector(&real_claimed)
        );

        let mirror_cancelled = Event::Cancelled {
            vested_at_cancel: 7,
            refund: 2,
            at: 8,
        };
        let real_cancelled = vesting_core::Event::Cancelled {
            vested_at_cancel: 7,
            refund: 2,
            at: 8,
        };
        assert_eq!(
            borsh::to_vec(&events::Cancelled {
                schedule: sched,
                event: mirror_cancelled,
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_cancelled.clone(),
            })
            .unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::Cancelled")[..8],
            vesting_program::selector(&real_cancelled)
        );

        let mirror_ms = Event::MilestoneSignalled {
            index: 1,
            amount: 600,
            at: 9,
        };
        let real_ms = vesting_core::Event::MilestoneSignalled {
            index: 1,
            amount: 600,
            at: 9,
        };
        assert_eq!(
            borsh::to_vec(&events::MilestoneSignalled {
                schedule: sched,
                event: mirror_ms,
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_ms.clone(),
            })
            .unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::MilestoneSignalled")[..8],
            vesting_program::selector(&real_ms)
        );

        let mirror_xfer = Event::BeneficiaryTransferred {
            old: a(2),
            new: a(3),
            at: 10,
        };
        let real_xfer = vesting_core::Event::BeneficiaryTransferred {
            old: [2; 32],
            new: [3; 32],
            at: 10,
        };
        assert_eq!(
            borsh::to_vec(&events::BeneficiaryTransferred {
                schedule: sched,
                event: mirror_xfer,
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_xfer.clone(),
            })
            .unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::BeneficiaryTransferred")[..8],
            vesting_program::selector(&real_xfer)
        );

        let mirror_irrev = Event::MadeIrrevocable { at: 11 };
        let real_irrev = vesting_core::Event::MadeIrrevocable { at: 11 };
        assert_eq!(
            borsh::to_vec(&events::MadeIrrevocable {
                schedule: sched,
                event: mirror_irrev.clone(),
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_irrev.clone(),
            })
            .unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::MadeIrrevocable")[..8],
            vesting_program::selector(&real_irrev)
        );

        // VestingEvent wrapper itself
        assert_eq!(
            borsh::to_vec(&VestingEvent {
                schedule: sched,
                event: mirror_irrev,
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_irrev,
            })
            .unwrap()
        );

        // ConfigInitialized event
        let mirror_cfg_ev = events::ConfigInitialized {
            config: a(1),
            token_program: a(5),
        };
        let real_cfg_ev = vesting_program::ConfigInitializedEvent {
            config: a(1),
            token_program: a(5),
        };
        assert_eq!(
            borsh::to_vec(&mirror_cfg_ev).unwrap(),
            borsh::to_vec(&real_cfg_ev).unwrap()
        );
        assert_eq!(
            borsh::to_vec(&ConfigInitializedEvent {
                config: a(1),
                token_program: a(5),
            })
            .unwrap(),
            borsh::to_vec(&real_cfg_ev).unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::ConfigInitialized")[..8],
            vesting_program::config_initialized_selector()
        );

        let mirror_top_up = Event::FloatToppedUp {
            payer: a(4),
            amount: 500,
            float_total: 1_500,
        };
        let real_top_up = vesting_core::Event::FloatToppedUp {
            payer: [4; 32],
            amount: 500,
            float_total: 1_500,
        };
        assert_eq!(
            borsh::to_vec(&events::FloatToppedUp {
                schedule: sched,
                event: mirror_top_up,
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_top_up.clone(),
            })
            .unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::FloatToppedUp")[..8],
            vesting_program::selector(&real_top_up)
        );

        let mirror_withdraw = Event::FloatWithdrawn {
            recipient: a(1),
            amount: 650,
            at: 12,
        };
        let real_withdraw = vesting_core::Event::FloatWithdrawn {
            recipient: [1; 32],
            amount: 650,
            at: 12,
        };
        assert_eq!(
            borsh::to_vec(&events::FloatWithdrawn {
                schedule: sched,
                event: mirror_withdraw,
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_withdraw.clone(),
            })
            .unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::FloatWithdrawn")[..8],
            vesting_program::selector(&real_withdraw)
        );

        let mirror_drawn = Event::FloatDrawn {
            recipient: a(2),
            amount: 300,
            float_remaining: 700,
            at: 13,
        };
        let real_drawn = vesting_core::Event::FloatDrawn {
            recipient: [2; 32],
            amount: 300,
            float_remaining: 700,
            at: 13,
        };
        assert_eq!(
            borsh::to_vec(&events::FloatDrawn {
                schedule: sched,
                event: mirror_drawn,
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_drawn.clone(),
            })
            .unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::FloatDrawn")[..8],
            vesting_program::selector(&real_drawn)
        );

        let mirror_refunded = Event::FloatRefunded {
            recipient: a(1),
            amount: 400,
            at: 14,
        };
        let real_refunded = vesting_core::Event::FloatRefunded {
            recipient: [1; 32],
            amount: 400,
            at: 14,
        };
        assert_eq!(
            borsh::to_vec(&events::FloatRefunded {
                schedule: sched,
                event: mirror_refunded,
            })
            .unwrap(),
            borsh::to_vec(&vesting_program::VestingEvent {
                schedule: sched,
                event: real_refunded.clone(),
            })
            .unwrap()
        );
        assert_eq!(
            &sha2::Sha256::digest(b"vesting::FloatRefunded")[..8],
            vesting_program::selector(&real_refunded)
        );
    }
}
