# Vest — fuzzing harness (`cargo-fuzz`)

Standalone fuzzing crate for `vesting-core` and `vesting-program`. It declares its own
`[workspace]` in `fuzz/Cargo.toml` so it is intentionally **excluded** from the main workspace,
CI unit/e2e jobs, and reproducible guest builds.

## Targets

| Target | What it tests |
| --- | --- |
| `decode_instruction` | Feeds arbitrary bytes into `borsh::from_slice::<Instruction>` (plus `Internal` and `ScheduleState`). Must never panic; every accepted payload must canonically re-encode to the exact input bytes and decode back equal. |
| `core_ops` | Feeds arbitrary `CreateParams`, batches, clock timestamps, `mul_div_floor` inputs, and operation sequences (`claim`, `cancel`, `make_irrevocable`, `signal_milestone`, `transfer_beneficiary`, queries, version checks) into `vesting-core`. Must never panic; every accepted state transition must preserve escrow conservation, monotonicity, and borsh round-trip. |
| `decode_event` | Feeds arbitrary bytes into `borsh::from_slice::<VestingEvent>` (the on-chain `ProgramEvent.data` payload) and `borsh::from_slice::<Event>`. Must never panic; computes `vesting_program::selector` and verifies canonical borsh round-trip. |

## Prerequisites

`cargo-fuzz` requires a nightly Rust toolchain (for `-Z sanitizer=address` and libFuzzer):

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
```

## Running

Run commands from the repository root (`cargo-fuzz` looks for `fuzz/Cargo.toml`), or from inside
`fuzz/` with `--fuzz-dir .`:

```sh
# List targets
cargo +nightly fuzz list

# Run each target for 60 seconds
cargo +nightly fuzz run decode_instruction -- -max_total_time=60
cargo +nightly fuzz run core_ops -- -max_total_time=60
cargo +nightly fuzz run decode_event -- -max_total_time=60

# Longer audit run (e.g., 10 minutes per target with 4 jobs)
cargo +nightly fuzz run core_ops -- -max_total_time=600 -jobs=4 -workers=4

# Reproduce a crash artifact
cargo +nightly fuzz run core_ops fuzz/artifacts/core_ops/<crash-file>
```

Build-only check without running libFuzzer:

```sh
cargo +nightly fuzz build
```
