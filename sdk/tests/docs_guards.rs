//! Guard tests for RFP-017 Functionality 5 (batch bound vs 10,000,000-cycle cap) and
//! Performance 2 (`docs/COSTS.md` operation coverage for the current program `Ag79c…`).

use std::path::PathBuf;
use vesting_core::MAX_BATCH;
use vesting_sdk::{
    LEZ_PUBLIC_TX_CYCLE_CAP, MAX_NATIVE_BATCH, MAX_TOKEN_BATCH, MEASURED_NATIVE_BATCH_CHAIN_MAX,
    MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE, MEASURED_NATIVE_MAX_BATCH_FEE,
    MEASURED_NATIVE_MAX_BATCH_RESERVE, MEASURED_TOKEN_BATCH_CHAIN_MAX,
    MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE,
};

fn read_costs_doc() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/COSTS.md");
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn format_commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// RFP Functionality 5: client-side `MAX_NATIVE_BATCH` (120) and `MAX_TOKEN_BATCH` (60) must stay
/// within the LEZ v0.4.1 `LEZ_PUBLIC_TX_CYCLE_CAP` (10,000,000 cycles) using the 2026-12-14
/// measured per-schedule costs, while the on-chain `MAX_BATCH` stays 140 (matching deployed
/// `657e2f3` so the upgrade does not shrink what works on chain), and `docs/COSTS.md` must name
/// the exact same single-source-of-truth constants and numbers.
#[test]
fn f5_max_batch_fits_under_cycle_cap_and_matches_costs_doc() {
    assert_eq!(LEZ_PUBLIC_TX_CYCLE_CAP, 10_000_000);
    assert_eq!(MEASURED_NATIVE_BATCH_CHAIN_MAX, 129);
    assert_eq!(MEASURED_TOKEN_BATCH_CHAIN_MAX, 63);
    assert_eq!(MAX_BATCH, 140);
    assert_eq!(MAX_NATIVE_BATCH, 120);
    assert_eq!(MAX_TOKEN_BATCH, 60);
    assert_eq!(MEASURED_NATIVE_MAX_BATCH_FEE, 74_151_920);
    assert_eq!(MEASURED_NATIVE_MAX_BATCH_RESERVE, 80_291_640);
    assert!(MEASURED_NATIVE_MAX_BATCH_RESERVE > MEASURED_NATIVE_MAX_BATCH_FEE);

    // Native batch bound: 129 apply on LEZ v0.4.1, 130 revert; client cap is MAX_NATIVE_BATCH = 120;
    // on-chain core bound is MAX_BATCH = 140 (>= chain max so the program never shrinks what works).
    let measured_native_max =
        (LEZ_PUBLIC_TX_CYCLE_CAP / MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE) as usize;
    assert_eq!(
        measured_native_max, MEASURED_NATIVE_BATCH_CHAIN_MAX,
        "MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE must correspond to the {MEASURED_NATIVE_BATCH_CHAIN_MAX}-schedule cap measured on LEZ v0.4.1"
    );
    assert!(
        MAX_NATIVE_BATCH <= measured_native_max,
        "MAX_NATIVE_BATCH ({MAX_NATIVE_BATCH}) exceeds measured native cap ({measured_native_max})"
    );
    assert!(
        MAX_BATCH >= measured_native_max,
        "on-chain MAX_BATCH ({MAX_BATCH}) must not be below measured chain cap ({measured_native_max})"
    );
    assert!(
        (MAX_NATIVE_BATCH as u64) * MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE
            <= LEZ_PUBLIC_TX_CYCLE_CAP,
        "MAX_NATIVE_BATCH exceeds LEZ_PUBLIC_TX_CYCLE_CAP"
    );
    assert!(
        ((MEASURED_NATIVE_BATCH_CHAIN_MAX as u64) + 1) * MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE
            > LEZ_PUBLIC_TX_CYCLE_CAP,
        "130 native schedules must exceed LEZ_PUBLIC_TX_CYCLE_CAP"
    );

    // Token batch bound: 63 apply on LEZ v0.4.1, 64 revert; CLI cap is MAX_TOKEN_BATCH = 60.
    let measured_token_max =
        (LEZ_PUBLIC_TX_CYCLE_CAP / MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE) as usize;
    assert_eq!(
        measured_token_max, MEASURED_TOKEN_BATCH_CHAIN_MAX,
        "MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE must correspond to the {MEASURED_TOKEN_BATCH_CHAIN_MAX}-schedule token cap measured on LEZ v0.4.1"
    );
    assert!(
        MAX_TOKEN_BATCH <= measured_token_max,
        "MAX_TOKEN_BATCH ({MAX_TOKEN_BATCH}) exceeds measured token cap ({measured_token_max})"
    );
    assert!(
        (MAX_TOKEN_BATCH as u64) * MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE
            <= LEZ_PUBLIC_TX_CYCLE_CAP,
        "MAX_TOKEN_BATCH exceeds LEZ_PUBLIC_TX_CYCLE_CAP"
    );
    assert!(
        ((MEASURED_TOKEN_BATCH_CHAIN_MAX as u64) + 1) * MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE
            > LEZ_PUBLIC_TX_CYCLE_CAP,
        "64 token schedules must exceed LEZ_PUBLIC_TX_CYCLE_CAP"
    );

    // Single source of truth: docs/COSTS.md must name every constant and its matching number.
    let doc = read_costs_doc();
    let expected_pairs = [
        (
            "LEZ_PUBLIC_TX_CYCLE_CAP",
            format_commas(LEZ_PUBLIC_TX_CYCLE_CAP),
        ),
        (
            "MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE",
            format_commas(MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE),
        ),
        (
            "MEASURED_NATIVE_BATCH_CHAIN_MAX",
            MEASURED_NATIVE_BATCH_CHAIN_MAX.to_string(),
        ),
        (
            "MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE",
            format_commas(MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE),
        ),
        (
            "MEASURED_TOKEN_BATCH_CHAIN_MAX",
            MEASURED_TOKEN_BATCH_CHAIN_MAX.to_string(),
        ),
        ("MAX_BATCH", MAX_BATCH.to_string()),
        ("MAX_NATIVE_BATCH", MAX_NATIVE_BATCH.to_string()),
        ("MAX_TOKEN_BATCH", MAX_TOKEN_BATCH.to_string()),
        (
            "MEASURED_NATIVE_MAX_BATCH_FEE",
            format_commas(MEASURED_NATIVE_MAX_BATCH_FEE),
        ),
        (
            "MEASURED_NATIVE_MAX_BATCH_RESERVE",
            format_commas(MEASURED_NATIVE_MAX_BATCH_RESERVE),
        ),
    ];
    for (name, value) in expected_pairs {
        assert!(
            doc.contains(name),
            "docs/COSTS.md must name constant `{name}`"
        );
        let row_matches = doc
            .lines()
            .any(|line| line.contains(name) && line.contains(&value));
        assert!(
            row_matches,
            "docs/COSTS.md must record `{name}` with value `{value}`"
        );
    }

    // Batch table & prose checks: 130/64 revert with cycle budget error, CLI refuses over limit
    // (code 7), and the real 59-native batch send is recorded.
    assert!(
        doc.contains("Execution exceeded its cycle budget"),
        "docs/COSTS.md must record the cycle-budget revert message for 130 native / 64 token"
    );
    assert!(
        doc.lines()
            .any(|l| l.starts_with("| 130 |") && l.contains("REVERTS")),
        "docs/COSTS.md batch table must show 130 native reverting"
    );
    assert!(
        doc.lines()
            .any(|l| l.starts_with("| 64 |") && l.contains("REVERTS")),
        "docs/COSTS.md batch table must show 64 token reverting"
    );
    assert!(
        doc.lines()
            .any(|l| l.starts_with("| 59 |") && l.contains("sent")),
        "docs/COSTS.md batch table must record the real batch of 59 native sent"
    );
    assert!(
        doc.contains("code 7"),
        "docs/COSTS.md must note CLI batch limit refusal (code 7)"
    );
}

/// RFP Performance 2: `docs/COSTS.md` must keep a row for each required operation (create, claim
/// public, claim private, cancel, signal milestone, transfer beneficiary, make irrevocable) for
/// the current program `Ag79c…`, with every cell measured on `Ag79c…` and zero placeholders left.
#[test]
fn p2_costs_doc_has_rows_for_all_rfp_operations_on_ag79c() {
    let doc = read_costs_doc();
    assert!(
        doc.contains("Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE"),
        "docs/COSTS.md must name the current program Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE"
    );
    assert!(
        !doc.to_ascii_lowercase().contains("to be measured"),
        "docs/COSTS.md must have no `to be measured` placeholder left"
    );

    let section_start = doc
        .find("## Per operation (program `Ag79c…`)")
        .expect("docs/COSTS.md must contain `## Per operation (program `Ag79c…`)`");
    let after_start = &doc[section_start..];
    let section_end = after_start[1..]
        .find("\n## ")
        .map_or(after_start.len(), |idx| idx + 1);
    let section = &after_start[..section_end];

    let rows: Vec<Vec<&str>> = section
        .lines()
        .filter(|line| line.starts_with('|'))
        .skip(2) // header + separator
        .map(|line| {
            line.trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect::<Vec<_>>()
        })
        .collect();

    assert!(
        !rows.is_empty(),
        "docs/COSTS.md `Per operation` table has no data rows"
    );

    let required_rows = [
        (
            "create native linear",
            "Create, native, 1 schedule (linear)",
        ),
        (
            "create native cliff+linear",
            "Create, native, 1 schedule (cliff + linear)",
        ),
        (
            "create native milestone",
            "Create, native, 1 schedule (milestone",
        ),
        ("create token linear", "Create, token, 1 schedule (linear)"),
        (
            "create token cliff+linear",
            "Create, token, 1 schedule (cliff + linear)",
        ),
        (
            "create token milestone",
            "Create, token, 1 schedule (milestone",
        ),
        ("create token sponsor", "Create, token, with fee sponsor"),
        ("claim public native", "Claim to a public account, native"),
        (
            "claim public milestone",
            "Claim to a public account, milestone",
        ),
        ("claim public token", "Claim to a public account, token"),
        ("claim private native", "Claim to a private account, native"),
        ("claim private token", "Claim to a private account, token"),
        ("cancel native", "Cancel, native"),
        ("cancel token", "Cancel, token"),
        ("signal milestone", "Signal milestone"),
        ("transfer beneficiary", "Transfer beneficiary"),
        ("make irrevocable", "Make irrevocable"),
    ];

    for (label, prefix) in required_rows {
        let row = rows
            .iter()
            .find(|cols| cols.first().is_some_and(|op| op.starts_with(prefix)))
            .unwrap_or_else(|| {
                panic!("docs/COSTS.md is missing required Ag79c… row for {label} (`{prefix}`)")
            });
        assert_eq!(
            row.len(),
            5,
            "docs/COSTS.md row for {label} must have 5 columns, got {row:?}"
        );
        for (idx, cell) in row.iter().enumerate() {
            assert!(
                !cell.is_empty() && *cell != "–" && *cell != "-",
                "docs/COSTS.md row for {label} column {idx} must be measured, got `{cell}`"
            );
        }
        let measured = row[4];
        assert!(
            measured.contains("Ag79c"),
            "docs/COSTS.md row for {label} must reference `Ag79c` in its Measured column, got `{measured}`"
        );
    }
}
