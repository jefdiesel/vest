//! Integration tests for `vesting_sdk::compose`: message encoding, account list assembly,
//! batch caps, and (under `feature = "lez"`) byte-level parity with `vesting-program`.

use vesting_core::ScheduleKind;
use vesting_sdk::compose::{
    build_create_plan_with_addresses, derive_batch_nonce, encode_create_message, ComposeAsset,
    ComposeSchedule, ComposeSponsor, CreateAddresses, CREATE_INSTRUCTION_TAG,
};

#[test]
fn compose_batch_of_three_buyers_produces_deduplicated_actor_list() {
    let v = [0xAA; 32];
    let c = [0xC0; 32];
    let tp = [0xBB; 32];
    let def = [0xDD; 32];
    let creator = [0x01; 32];
    let addrs = CreateAddresses {
        vesting_program: v,
        config_account: c,
        native_token_program: [0u8; 32],
        clock_account: [0xE1; 32],
        clock_program: [0xE2; 32],
    };

    let schedules: Vec<ComposeSchedule> = (0u8..3)
        .map(|i| ComposeSchedule {
            nonce: derive_batch_nonce(b"launchpad", u64::from(i)),
            beneficiary: [0x10 + i; 32],
            asset: ComposeAsset::Token {
                program: tp,
                definition: def,
            },
            total: 10_000 * u128::from(i + 1),
            kind: ScheduleKind::Linear {
                start: 1_000,
                end: 11_000,
            },
            cancelable: Some(false),
            transferable: Some(false),
            cancel_authority: None,
            milestone_authority: None,
            sponsor: if i == 0 {
                Some(ComposeSponsor {
                    deposit: 1_000,
                    per_claim: 500,
                })
            } else {
                None
            },
        })
        .collect();

    let sched_addrs = vec![[0x31; 32], [0x32; 32], [0x33; 32]];
    let plan = build_create_plan_with_addresses(addrs, creator, &schedules, sched_addrs.clone())
        .expect("plan builds");

    assert_eq!(plan.message, encode_create_message(&schedules).unwrap());
    assert_eq!(plan.message[0], CREATE_INSTRUCTION_TAG);
    assert_eq!(plan.schedule_addresses, sched_addrs);
    assert_eq!(plan.programs, vec![v, tp]);

    // Every (account, program) pair is unique.
    let mut seen = std::collections::BTreeSet::new();
    for entry in &plan.accounts {
        assert!(
            seen.insert((entry.account, entry.program)),
            "duplicate actor in plan: {entry:?}"
        );
    }

    // Signed actors: (creator, V), (creator, tp), (creator, native for sponsor).
    let signed: Vec<_> = plan.accounts.iter().filter(|a| a.signs).collect();
    assert_eq!(signed.len(), 3);
}
