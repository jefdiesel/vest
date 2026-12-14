//! Guard tests for RFP-017 Functionality 5 (batch bound vs 10,000,000-cycle cap) and
//! Performance 2 (`docs/COSTS.md` operation coverage for the current program `Ag79c…`).

use std::path::PathBuf;
use vesting_core::MAX_BATCH;
use vesting_sdk::{
    LEZ_PUBLIC_TX_CYCLE_CAP, MAX_TOKEN_BATCH, MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE,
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

/// RFP Functionality 5: `MAX_BATCH` (and `MAX_TOKEN_BATCH`) must stay within the LEZ v0.4.1
/// `LEZ_PUBLIC_TX_CYCLE_CAP` (10,000,000 cycles) using the measured per-schedule costs, and
/// `docs/COSTS.md` must name the exact same single-source-of-truth constants and values.
#[test]
fn f5_max_batch_fits_under_cycle_cap_and_matches_costs_doc() {
    assert_eq!(LEZ_PUBLIC_TX_CYCLE_CAP, 10_000_000);

    // Native batch bound: 129 measured on LEZ v0.4.1; code cap is MAX_BATCH = 120.
    let measured_native_max =
        (LEZ_PUBLIC_TX_CYCLE_CAP / MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE) as usize;
    assert_eq!(
        measured_native_max, 129,
        "MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE must correspond to the 129-schedule cap measured on LEZ v0.4.1"
    );
    assert!(
        MAX_BATCH <= measured_native_max,
        "MAX_BATCH ({MAX_BATCH}) exceeds measured native cap ({measured_native_max})"
    );
    assert!(
        (MAX_BATCH as u64) * MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE <= LEZ_PUBLIC_TX_CYCLE_CAP,
        "MAX_BATCH exceeds LEZ_PUBLIC_TX_CYCLE_CAP"
    );

    // Token batch bound: 63 measured on LEZ v0.4.1; code cap is MAX_TOKEN_BATCH = 60.
    let measured_token_max =
        (LEZ_PUBLIC_TX_CYCLE_CAP / MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE) as usize;
    assert_eq!(
        measured_token_max, 63,
        "MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE must correspond to the 63-schedule token cap measured on LEZ v0.4.1"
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
            "MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE",
            format_commas(MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE),
        ),
        ("MAX_BATCH", MAX_BATCH.to_string()),
        ("MAX_TOKEN_BATCH", MAX_TOKEN_BATCH.to_string()),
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
}

/// RFP Performance 2: `docs/COSTS.md` must keep a row for each required operation (create, claim
/// public, claim private, cancel, signal milestone, transfer beneficiary, make irrevocable) for
/// the current program `Ag79c…`, with every cell either measured on `Ag79c…` or explicitly marked
/// `to be measured on Ag79c`.
#[test]
fn p2_costs_doc_has_rows_for_all_rfp_operations_on_ag79c() {
    let doc = read_costs_doc();
    assert!(
        doc.contains("Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE"),
        "docs/COSTS.md must name the current program Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE"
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
        ("create token", "Create, token (0.4 token program"),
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
                "docs/COSTS.md row for {label} column {idx} must be measured or marked `to be measured on Ag79c`, got `{cell}`"
            );
        }
        let measured = row[4];
        assert!(
            measured.contains("Ag79c"),
            "docs/COSTS.md row for {label} must reference `Ag79c` in its Measured column, got `{measured}`"
        );
    }
}
