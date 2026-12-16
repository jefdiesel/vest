# Vest — SPEL v0.8.1 and the vesting IDL

Updated **2026-12-14** (replaces the earlier 2026-11-20 survey of `logos-co/spel`).

## What changed since November 2026

In November 2026, `logos-co/spel`'s default `main` branch still targeted the retired
instruction-based IDL v1 (`#[lez_program]`, `spel init`), and the LEZ 0.4 actor-model IDL v2
generator lived only on an unmerged `refactor/lez-v0.4.x` branch.

On **2026-12-04**, Logos released **SPEL v0.8.1** (`github.com/logos-co/spel`, tag `v0.8.1`):
- Targets **LEZ 0.4.x** and the actor model directly.
- Emits **IDL format v2** with top-level keys `version` (`"2"`), `name`, `messages` (with
  positional Borsh `tag`s), `state_types` (a list of state type names), `events` (with
  `sha256("<name>::<event>")[..8]` selectors and per-event payload structs), and a self-contained
  `types` array (omitting `"fields"` on unit enum variants).
- Provides `spel generate-idl <CRATE_DIR> --message <ENUM> [--state <TYPE>...] [--events <MODULE>]`,
  which parses a crate directly with `syn` with **no proc-macro annotations required**. Events are
  discovered from structs implementing a local event trait with `const NAME: &'static str` inside
  the `--events` module.

## Crate shape and how Vest feeds `spel generate-idl`

`vesting-program` (`program/`) and `vesting-core` (`core/`) are kept byte-identical to the
deployed testnet program (`Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`, image `7c29037c…` since the 2026-12-16 update).
Because `program/src/lib.rs` splits types across `program/` and `core/` and wraps the six schedule
events inside a single `VestingEvent { schedule, event: core::Event }` struct, the workspace adds a
small, self-contained mirror crate **`idl-source/`** (package `vesting`, library
`vesting_idl_source`; **not** part of the guest image and **not** a dependency of `program/` or
`core/`):

- **Message enum:** `Instruction` (all 8 root variants, tags `0..=7`, matching
  `vesting_program::Instruction`).
- **State types:** `ScheduleState` and `ConfigState` (for the write-once `(C, V)` config PDA),
  both passed via `--state` so SPEL emits both in `state_types` and `types`.
- **Events module:** `pub mod events` (`idl-source/src/events.rs`), defining
  `pub trait VestEvent: BorshSerialize { const NAME: &'static str; }` plus one public struct and
  `impl VestEvent` per emitted event selector (`Created`, `Claimed`, `Cancelled`,
  `MilestoneSignalled`, `BeneficiaryTransferred`, `MadeIrrevocable`, `ConfigInitialized`), each
  matching the exact Borsh payload emitted by `vesting-program` (`{ schedule, event }` for the six
  schedule events and `{ config, token_program }` for `ConfigInitialized`).

`idl-source`'s own unit tests (`cargo test -p vesting`) serialize every mirrored type alongside the
real `vesting-program` / `vesting-core` types and assert byte-for-byte Borsh identity and selector
identity, so the mirror cannot drift from the deployed program.

## How to regenerate and verify

Run one command from the repository root:

```sh
bash scripts/generate-idl.sh
```

What `scripts/generate-idl.sh` does:
1. Uses `spel` v0.8.1 (installing it from `https://github.com/logos-co/spel.git` at tag `v0.8.1` if
   not already installed).
2. Runs `cargo test -p vesting` to verify `idl-source/` matches `vesting-program` byte-for-byte.
3. Runs `spel generate-idl idl-source --message Instruction --state ScheduleState --state ConfigState --events events`
   (falling back to `--state ScheduleState,ConfigState` if needed), writing
   **`idl/vesting.spel.json`**.
4. Runs `cargo run -p idl-check -- --require-config-state idl/vesting.spel.json`, which:
   - understands the real SPEL v0.8.1 format (`state_types` list, unit enum variants without
     `"fields"`, per-event payload structs);
   - byte-checks every message, tag, both state types (`ScheduleState` and `ConfigState`), every
     event payload, and every event selector in `idl/vesting.spel.json` against `vesting-program`
     using an independent Borsh encoder; and
   - compares `idl/vesting.spel.json` field by field against the earlier hand-written reference
     `idl/vesting.json`, printing any structural differences (such as per-event struct wrappers
     `Created`, `Claimed`, … vs the shared `VestingEvent` wrapper, noting identical Borsh layout).

CI (`.github/workflows/e2e.yml`, job `spel-idl`) runs `bash scripts/generate-idl.sh --check` (using
the exact same commands) and fails if fresh SPEL v0.8.1 generation differs from the committed
`idl/vesting.spel.json`.

## Reference files

- `idl/vesting.spel.json` — **primary IDL**: generated with SPEL v0.8.1 via
  `scripts/generate-idl.sh` and byte-checked against `vesting-program` by `idl-check`.
- `idl/vesting.json` — earlier hand-written SPEL IDL v2 reference, kept alongside
  `idl/vesting.spel.json` and still byte-checked by `idl-check`.
- `idl-source/` — self-contained mirror crate parsed by `spel generate-idl`.
- `idl-check/` — offline byte-level verifier and field-by-field diff tool.
