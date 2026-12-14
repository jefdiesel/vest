//! CLI entrypoint for `idl-check`: byte-checks a SPEL v2 IDL JSON file against `vesting-program`
//! and prints a field-by-field comparison against the earlier hand-written reference
//! `idl/vesting.json`.
//!
//! Usage:
//!   cargo run -p idl-check -- [--require-config-state] idl/vesting.spel.json

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut require_config_state = false;
    let mut path: Option<PathBuf> = None;
    for arg in std::env::args().skip(1) {
        if arg == "--require-config-state" {
            require_config_state = true;
        } else if path.is_none() {
            path = Some(PathBuf::from(arg));
        } else {
            eprintln!("usage: idl-check [--require-config-state] <path-to-generated-idl.json>");
            return ExitCode::from(2);
        }
    }
    let Some(path) = path else {
        eprintln!("usage: idl-check [--require-config-state] <path-to-generated-idl.json>");
        return ExitCode::from(2);
    };
    let generated = match idl_check::load_idl(&path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("idl-check: {e}");
            return ExitCode::FAILURE;
        }
    };

    idl_check::verify_idl_against_program(&generated, require_config_state);
    println!(
        "idl-check: {} matches vesting-program byte-for-byte (messages, tags, state, events, selectors).",
        path.display()
    );

    let diffs = idl_check::diff_idls(&idl_check::handwritten_idl(), &generated);
    if diffs.is_empty() {
        println!("idl-check: 0 differences vs idl/vesting.json.");
    } else {
        println!(
            "idl-check: {} difference(s) vs earlier hand-written idl/vesting.json:",
            diffs.len()
        );
        for d in &diffs {
            println!("  - {d}");
        }
    }
    ExitCode::SUCCESS
}
