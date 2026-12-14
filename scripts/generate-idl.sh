#!/usr/bin/env bash
# Generate Vest's SPEL v2 IDL from `idl-source/` using SPEL v0.8.1 and byte-check the output
# against `vesting-program` via `idl-check`.
#
# Usage:
#   scripts/generate-idl.sh            # generates idl/vesting.spel.json and runs idl-check
#   scripts/generate-idl.sh --check    # generates to a temp file, runs idl-check, and fails if
#                                      # it differs from the committed idl/vesting.spel.json
#
# Environment:
#   SPEL_TAG          git tag of logos-co/spel to install (default: v0.8.1)
#   SPEL_REPO         git URL for SPEL (default: https://github.com/logos-co/spel.git)
#   SPEL_BIN          optional path to an already-installed `spel` binary
#   SPEL_USE_EXISTING set to 1 to accept any `spel` on PATH without checking its version
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SPEL_TAG="${SPEL_TAG:-v0.8.1}"
SPEL_VERSION="${SPEL_TAG#v}"
SPEL_REPO="${SPEL_REPO:-https://github.com/logos-co/spel.git}"
COMMITTED="$ROOT/idl/vesting.spel.json"
CHECK_ONLY=0

if [ "${1:-}" = "--check" ]; then
  CHECK_ONLY=1
elif [ -n "${1:-}" ]; then
  echo "usage: $0 [--check]" >&2
  exit 2
fi

resolve_spel() {
  if [ -n "${SPEL_BIN:-}" ] && [ -x "$SPEL_BIN" ]; then
    echo "$SPEL_BIN"
    return 0
  fi
  if command -v spel >/dev/null 2>&1; then
    if [ "${SPEL_USE_EXISTING:-0}" = "1" ] || spel --version 2>/dev/null | grep -q "$SPEL_VERSION"; then
      command -v spel
      return 0
    fi
  fi
  echo "Installing spel $SPEL_TAG from $SPEL_REPO..." >&2
  cargo install --locked --git "$SPEL_REPO" --tag "$SPEL_TAG" --bin spel >&2
  command -v spel
}

SPEL="$(resolve_spel)"
echo "Using SPEL: $SPEL ($("$SPEL" --version 2>/dev/null || echo "$SPEL_TAG"))"

# Verify the mirror crate matches the deployed program byte-for-byte before generating.
cargo test --manifest-path "$ROOT/Cargo.toml" -p vesting

OUT="$COMMITTED"
TMP_OUT=""
if [ "$CHECK_ONLY" -eq 1 ]; then
  TMP_OUT="$(mktemp -t vesting.spel.XXXXXX.json)"
  trap 'rm -f "$TMP_OUT"' EXIT
  OUT="$TMP_OUT"
fi

HELP="$("$SPEL" generate-idl --help 2>&1 || true)"
run_spel_gen() {
  local out="$1"
  shift
  if echo "$HELP" | grep -q -- "--output"; then
    "$SPEL" generate-idl "$ROOT/idl-source" --message Instruction "$@" --events events --output "$out"
  elif echo "$HELP" | grep -q -- " -o"; then
    "$SPEL" generate-idl "$ROOT/idl-source" --message Instruction "$@" --events events -o "$out"
  else
    "$SPEL" generate-idl "$ROOT/idl-source" --message Instruction "$@" --events events > "$out"
  fi
}

if ! run_spel_gen "$OUT" --state ScheduleState --state ConfigState; then
  echo "Retrying spel generate-idl with comma-separated --state list..." >&2
  run_spel_gen "$OUT" --state ScheduleState,ConfigState
fi

echo "Generated SPEL v2 IDL at $OUT"
cargo run --manifest-path "$ROOT/Cargo.toml" -p idl-check -- --require-config-state "$OUT"

if [ "$CHECK_ONLY" -eq 1 ]; then
  if [ ! -f "$COMMITTED" ]; then
    echo "ERROR: committed $COMMITTED does not exist; run scripts/generate-idl.sh and commit it." >&2
    exit 1
  fi
  if ! diff -u "$COMMITTED" "$OUT"; then
    echo "ERROR: generated IDL differs from committed $COMMITTED; run scripts/generate-idl.sh and commit the result." >&2
    exit 1
  fi
  echo "OK: committed idl/vesting.spel.json matches fresh SPEL $SPEL_TAG generation."
fi
