#!/bin/bash
# Live-evidence CLI round for the CURRENT Vest program on the official LEZ v0.4.1 testnet
# (Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE / token FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y)
# using the built-in `--profile lez-testnet` profile.
#
# Compatibility: macOS bash 3.2+, `set -u` only (no `set -e`).
# Order: dry-run creates & batch bisection -> SEND FIRST (public ops, then slow private proof last)
#        -> events read-back (rerunnable later via `--only events`) -> SUMMARY.md.
#
# Usage:
#   bash scripts/live-round.sh [--plan] [--only <step,step,...>] [-h|--help]
#
# Environment variables (all inputs via env; no secret on argv):
#   VESTING_BIN              Path to `vesting` binary built with `--features lez` (required)
#   LEE_WALLET_HOME_DIR      Wallet home directory (required; passed to `--wallet` and exported)
#   LEE_WALLET_PASSWORD      Optional wallet password in env (never echoed, never on argv)
#   LEE_WALLET_PASSWORD_FILE Optional mode-600/400 file containing wallet password
#   CREATOR                  Public account of the wallet (required)
#   BENEFICIARY              Public account of the wallet (required)
#   THIRD                    Third public account of the wallet (required)
#   PRIVATE_DEST             Private (shielded) account of the wallet (required)
#   TOKEN_DEFINITION         Optional canonical token definition address (FWX7CE...)
#   TOKEN_HOLDING            Optional public account holding TOKEN_DEFINITION (defaults to CREATOR)
#   TOKEN_TOTAL              Optional token amount in base units for live token schedule (default 1000)
#   OUT                      Output directory for results.jsonl, logs/, SUMMARY.md (required)
#   MAX_FEE_TOTAL            Stop sending new txs once cumulative fees paid pass this (required)
#   WITH_PRIVATE             Set to 1 to run the real-proof private claim (default 0)
#   INDEXER_URL              Optional LEZ v0.4.1 indexer_service URL for `--only events` (getEvents)
#   STEP_TIMEOUT             Per-step timeout in seconds (default 600 = 10 min)
#   CLIFF_LEAD_SECS          Cliff lead time in seconds when creating S_CLIFF (default 240)

set -u
umask 077

# ---------------------------------------------------------------------------
# Constants
# ---------------------------------------------------------------------------
ZERO_TOKEN="0000000000000000000000000000000000000000000000000000000000000000"
CURRENT_VEST_PROGRAM="Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE"
OFFICIAL_TOKEN_PROGRAM="FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y"
MAX_BATCH_CORE=140
EXEC_CAP_GAS=10000000

PLAN_ONLY=0
ONLY_SPEC=""

# ---------------------------------------------------------------------------
# Parse CLI arguments (--plan, --only <step,step>, -h/--help)
# ---------------------------------------------------------------------------
usage() {
  sed -n '2,29p' "$0" | sed 's/^# \{0,1\}//'
}

while [ $# -gt 0 ]; do
  case "$1" in
    --plan)
      PLAN_ONLY=1
      shift
      ;;
    --only)
      if [ $# -lt 2 ]; then
        echo "error: --only requires a comma-separated list of steps or groups" >&2
        exit 2
      fi
      ONLY_SPEC="$2"
      shift 2
      ;;
    --only=*)
      ONLY_SPEC="${1#--only=}"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown argument '$1' (expected --plan, --only <steps>, or --help)" >&2
      exit 2
      ;;
  esac
done

# ---------------------------------------------------------------------------
# Step registry (parallel indexed arrays for macOS bash 3.2 compatibility)
# ---------------------------------------------------------------------------
STEP_IDS=(
  preflight_config
  dry_create_linear_native
  dry_create_cliff_native
  dry_create_milestone_native
  dry_create_linear_token
  dry_create_cliff_token
  dry_create_milestone_token
  dry_batch_bisect_native
  dry_batch_bisect_token
  create_linear
  create_milestone
  create_irrevocable
  create_transferable
  create_cancel_auth
  create_ms_auth
  create_batch_3
  create_token_linear
  create_cliff
  dry_claim_public_native
  dry_claim_private_native
  dry_cancel_native
  dry_signal_milestone
  dry_transfer_beneficiary
  dry_make_irrevocable
  dry_claim_public_token
  dry_claim_private_token
  dry_cancel_token
  refusal_claim_before_cliff
  refusal_claim_non_beneficiary
  refusal_cancel_irrevocable
  refusal_signal_wrong_authority
  refusal_transfer_non_transferable
  refusal_private_claim_to_public
  milestone_signal_0
  milestone_claim_0
  milestone_signal_0_again
  milestone_signal_sep_auth
  claim_linear_summary
  claim_linear_public
  claim_cliff_retry_after
  concurrency_claims
  transfer_beneficiary
  claim_after_transfer
  make_irrevocable
  cancel_after_irrevocable
  cancel_cancelable
  claim_after_cancel
  cancel_wrong_authority
  cancel_separate_authority
  claim_private
  events
  summary
)

STEP_GROUPS=(
  preflight
  dry_create
  dry_create
  dry_create
  dry_create
  dry_create
  dry_create
  dry_batch
  dry_batch
  create
  create
  create
  create
  create
  create
  create
  create
  create
  dry_ops
  dry_ops
  dry_ops
  dry_ops
  dry_ops
  dry_ops
  dry_ops
  dry_ops
  dry_ops
  refusals
  refusals
  refusals
  refusals
  refusals
  refusals
  milestones
  milestones
  milestones
  milestones
  claims
  claims
  claims
  concurrency
  transfer
  transfer
  cancel
  cancel
  cancel
  cancel
  cancel
  cancel
  claims_private
  events
  summary
)

STEP_REQS=(
  "S1"
  "P2"
  "P2"
  "P2"
  "P2"
  "P2"
  "P2"
  "F5"
  "F5"
  "F1,U3"
  "F1"
  "F3"
  "F4"
  "Soft1"
  "Soft2"
  "F5"
  "F1"
  "F1"
  "P2"
  "P2"
  "P2"
  "P2"
  "P2"
  "P2"
  "P2"
  "P2"
  "P2"
  "U7,R1"
  "R1"
  "R2,F3"
  "Soft2"
  "F4"
  "PR3"
  "F1,R4"
  "F1,U3,P1"
  "R4"
  "Soft2"
  "U3,U4"
  "U3,P1"
  "R1,U7,P1"
  "R3"
  "F4"
  "F4"
  "F3"
  "F3,R2"
  "F3,R2"
  "F3,R2"
  "Soft1"
  "Soft1"
  "F2,PR1"
  "F6"
  "S1"
)

STEP_MODES=(
  read
  dry
  dry
  dry
  dry
  dry
  dry
  dry
  dry
  send
  send
  send
  send
  send
  send
  send
  send
  send
  dry
  dry
  dry
  dry
  dry
  dry
  dry
  dry
  dry
  refusal
  refusal
  refusal
  refusal
  refusal
  refusal
  send
  send
  refusal
  send
  read
  send
  send
  send
  send
  send
  send
  refusal
  send
  send
  refusal
  send
  send
  check
  check
)

STEP_DESCS=(
  "Verify on-chain config PDA (C, V) on official lez-testnet profile (Ag79c... -> FWX7CE...)"
  "Dry-run create linear (native): cycles, wire bytes, fee"
  "Dry-run create cliff-linear (native): cycles, wire bytes, fee"
  "Dry-run create milestone 3 tranches (native): cycles, wire bytes, fee"
  "Dry-run create linear (token, optional TOKEN_DEFINITION): cycles, wire bytes, fee"
  "Dry-run create cliff-linear (token, optional TOKEN_DEFINITION): cycles, wire bytes, fee"
  "Dry-run create milestone 3 tranches (token, optional TOKEN_DEFINITION): cycles, wire bytes, fee"
  "Dry-run bisect max native batch under 10M cycle cap (--gas-limit 10000000), print N and N+1"
  "Dry-run bisect max token batch under 10M cycle cap (optional TOKEN_DEFINITION), print N and N+1"
  "Create native linear schedule (S_LINEAR, already accruing)"
  "Create native 3-tranche milestone schedule (S_MILESTONE)"
  "Create native non-cancelable-from-start schedule (--cancelable false, S_IRREV)"
  "Create native transferable schedule (--transferable true, S_TRANSF)"
  "Create native schedule with separate cancel authority THIRD (S_CANCEL_AUTH)"
  "Create native milestone schedule with separate milestone authority THIRD (S_MS_AUTH)"
  "Create real batch of 3 recipients in one tx (S_BATCH_0, S_BATCH_1, S_BATCH_2)"
  "Create token linear schedule (S_TOKEN, optional TOKEN_DEFINITION)"
  "Create native cliff+linear schedule with cliff ~4 min ahead (S_CLIFF)"
  "Dry-run public native claim on S_LINEAR: cycles, wire bytes, fee"
  "Dry-run private native claim (public part) on S_LINEAR: cycles, fee"
  "Dry-run native cancel on S_LINEAR: cycles, wire bytes, fee"
  "Dry-run signal-milestone on S_MILESTONE: cycles, wire bytes, fee"
  "Dry-run transfer beneficiary on S_TRANSF: cycles, wire bytes, fee"
  "Dry-run make-irrevocable on S_LINEAR: cycles, wire bytes, fee"
  "Dry-run public token claim on S_TOKEN (optional TOKEN_DEFINITION)"
  "Dry-run private token claim (public part) on S_TOKEN (optional TOKEN_DEFINITION)"
  "Dry-run token cancel on S_TOKEN (optional TOKEN_DEFINITION)"
  "Refusal: claim S_CLIFF before cliff (code 9 + names next unlock time, state unchanged)"
  "Refusal: claim S_LINEAR by non-beneficiary THIRD (code 10, state unchanged)"
  "Refusal: cancel irrevocable S_IRREV (code 14, state unchanged)"
  "Refusal: signal S_MS_AUTH by wrong authority CREATOR (code 12, state unchanged)"
  "Refusal: transfer non-transferable S_LINEAR (code 20, state unchanged)"
  "Refusal: private claim S_LINEAR to PUBLIC account BENEFICIARY (refused pre-submit, state unchanged)"
  "Milestones: signal tranche 0 on S_MILESTONE"
  "Milestones: claim tranche 0 on S_MILESTONE"
  "Milestones: signal tranche 0 on S_MILESTONE again (deterministic code 18, claimable unchanged)"
  "Milestones: signal tranche 0 on S_MS_AUTH by separate milestone authority THIRD"
  "Claims: pre-claim summary on S_LINEAR (claimable, simulated fee, fee check)"
  "Claims: public claim on S_LINEAR"
  "Claims: wait for S_CLIFF cliff and retry Step 3 claim (must succeed)"
  "Concurrency: two claims on S_BATCH_0 (BENEFICIARY) and S_BATCH_1 (THIRD) started together, verify schedules/balances/blocks"
  "Transfer: transfer beneficiary on S_TRANSF from BENEFICIARY to THIRD"
  "Transfer: new beneficiary THIRD claims from S_TRANSF"
  "Cancel/Irrevocable: make S_MILESTONE irrevocable"
  "Cancel/Irrevocable: cancel S_MILESTONE after make-irrevocable (must fail code 14, state unchanged)"
  "Cancel/Irrevocable: cancel S_CLIFF (unvested refunded to CREATOR, vested remains claimable)"
  "Cancel/Irrevocable: BENEFICIARY claims vested remainder from cancelled S_CLIFF"
  "Cancel/Irrevocable: cancel S_CANCEL_AUTH as CREATOR (must fail code 11, state unchanged)"
  "Cancel/Irrevocable: cancel S_CANCEL_AUTH as separate cancel authority THIRD"
  "Claims (private, LAST send, optional WITH_PRIVATE=1): real-proof private claim on S_LINEAR to PRIVATE_DEST"
  "Events: read back events for every recorded tx (rerunnable via --only events; records 'not yet finalized' if lagging)"
  "Summary: write final requirement summary table to OUT/SUMMARY.md"
)

# ---------------------------------------------------------------------------
# Filter matching for --only
# ---------------------------------------------------------------------------
step_selected() {
  local sid=$1 sgrp=$2
  if [ -z "$ONLY_SPEC" ]; then
    return 0
  fi
  local IFS=","
  local tok
  for tok in $ONLY_SPEC; do
    # Trim spaces around commas
    tok=$(echo "$tok" | sed 's/^ *//;s/ *$//')
    if [ "$tok" = "$sid" ] || [ "$tok" = "$sgrp" ]; then
      return 0
    fi
    # Convenience group aliases
    if [ "$tok" = "dry" ]; then
      case "$sgrp" in dry_create|dry_batch|dry_ops) return 0 ;; esac
    fi
    if [ "$tok" = "claims" ] && [ "$sgrp" = "claims_private" ]; then
      return 0
    fi
    if [ "$tok" = "cancel_irrevocable" ] && [ "$sgrp" = "cancel" ]; then
      return 0
    fi
  done
  return 1
}

# ---------------------------------------------------------------------------
# --plan mode (prints planned steps without requiring wallet unlock or sending)
# ---------------------------------------------------------------------------
if [ "$PLAN_ONLY" -eq 1 ]; then
  printf "Live-evidence round plan (profile: lez-testnet, program: %s, token program: %s)\n" \
    "$CURRENT_VEST_PROGRAM" "$OFFICIAL_TOKEN_PROGRAM"
  if [ -n "$ONLY_SPEC" ]; then
    printf "Filter (--only): %s\n" "$ONLY_SPEC"
  fi
  printf "\n%-3s %-34s %-14s %-10s %-8s %s\n" "#" "STEP" "GROUP" "REQ" "MODE" "DESCRIPTION"
  printf "%-3s %-34s %-14s %-10s %-8s %s\n" "---" "----------------------------------" "--------------" "----------" "--------" "-----------"
  idx=0
  total=${#STEP_IDS[@]}
  while [ "$idx" -lt "$total" ]; do
    sid="${STEP_IDS[$idx]}"
    sgrp="${STEP_GROUPS[$idx]}"
    if step_selected "$sid" "$sgrp"; then
      printf "%-3d %-34s %-14s %-10s %-8s %s\n" \
        "$((idx + 1))" "$sid" "$sgrp" "${STEP_REQS[$idx]}" "${STEP_MODES[$idx]}" "${STEP_DESCS[$idx]}"
    fi
    idx=$((idx + 1))
  done
  exit 0
fi

# ---------------------------------------------------------------------------
# Environment validation (real execution)
# ---------------------------------------------------------------------------
# Check whether any selected step needs the CLI / wallet (events-only or summary-only reruns
# only need OUT and optional INDEXER_URL, so you can rerun `--only events` hours later without
# unlocking the wallet).
NEEDS_WALLET=0
idx=0
total=${#STEP_IDS[@]}
while [ "$idx" -lt "$total" ]; do
  sid="${STEP_IDS[$idx]}"
  sgrp="${STEP_GROUPS[$idx]}"
  if step_selected "$sid" "$sgrp"; then
    case "$sid" in
      events|summary) ;;
      *) NEEDS_WALLET=1 ;;
    esac
  fi
  idx=$((idx + 1))
done

missing_env=0
require_env() {
  local name=$1
  local val
  eval "val=\${$name:-}"
  if [ -z "$val" ]; then
    echo "error: required environment variable $name is not set" >&2
    missing_env=1
  fi
}

require_env OUT
if [ "$NEEDS_WALLET" -eq 1 ]; then
  require_env VESTING_BIN
  require_env LEE_WALLET_HOME_DIR
  require_env CREATOR
  require_env BENEFICIARY
  require_env THIRD
  require_env PRIVATE_DEST
  require_env MAX_FEE_TOTAL
fi

if [ "$missing_env" -ne 0 ]; then
  echo "See scripts/live-round-README.md or run with --help for required variables." >&2
  exit 2
fi

if ! command -v python3 >/dev/null 2>&1; then
  echo "error: python3 is required for timeouts, JSONL escaping, batch JSON, and event decoding" >&2
  exit 2
fi

VESTING_BIN="${VESTING_BIN:-}"
LEE_WALLET_HOME_DIR="${LEE_WALLET_HOME_DIR:-}"
CREATOR="${CREATOR:-}"
BENEFICIARY="${BENEFICIARY:-}"
THIRD="${THIRD:-}"
PRIVATE_DEST="${PRIVATE_DEST:-}"
MAX_FEE_TOTAL="${MAX_FEE_TOTAL:-0}"

if [ "$NEEDS_WALLET" -eq 1 ]; then
  if [ ! -x "$VESTING_BIN" ]; then
    echo "error: VESTING_BIN is not executable: $VESTING_BIN" >&2
    exit 2
  fi

  if [ ! -d "$LEE_WALLET_HOME_DIR" ] || [ ! -f "$LEE_WALLET_HOME_DIR/storage.json" ]; then
    echo "error: LEE_WALLET_HOME_DIR does not contain a LEZ wallet (storage.json missing): $LEE_WALLET_HOME_DIR" >&2
    exit 2
  fi

  case "$MAX_FEE_TOTAL" in
    ''|*[!0-9]*)
      echo "error: MAX_FEE_TOTAL must be a non-negative integer (got '$MAX_FEE_TOTAL')" >&2
      exit 2
      ;;
  esac

  # Export wallet home directory for the embedded wallet CLI (cli/src/main.rs:387)
  export LEE_WALLET_HOME_DIR

  # Wallet password handling: off argv, never echoed, never logged.
  # `LezBackend::open` reads `wallet::PASSWORD_ENV_VAR` = `LEE_WALLET_PASSWORD` (sdk/src/lez.rs:310).
  if [ -n "${LEE_WALLET_PASSWORD_FILE:-}" ]; then
    if [ ! -f "$LEE_WALLET_PASSWORD_FILE" ]; then
      echo "error: LEE_WALLET_PASSWORD_FILE does not exist: $LEE_WALLET_PASSWORD_FILE" >&2
      exit 2
    fi
    pw_mode=$(stat -f %Lp "$LEE_WALLET_PASSWORD_FILE" 2>/dev/null || stat -c %a "$LEE_WALLET_PASSWORD_FILE" 2>/dev/null || echo "")
    case "$pw_mode" in
      600|400) ;;
      *)
        echo "error: LEE_WALLET_PASSWORD_FILE must have permissions 600 or 400 (got '$pw_mode')" >&2
        exit 2
        ;;
    esac
    LEE_WALLET_PASSWORD=$(cat "$LEE_WALLET_PASSWORD_FILE")
    export LEE_WALLET_PASSWORD
  fi
fi

TOKEN_DEFINITION="${TOKEN_DEFINITION:-}"
TOKEN_HOLDING="${TOKEN_HOLDING:-}"
TOKEN_CREATOR="${TOKEN_HOLDING:-$CREATOR}"
TOKEN_TOTAL="${TOKEN_TOTAL:-1000}"
WITH_PRIVATE="${WITH_PRIVATE:-0}"
INDEXER_URL="${INDEXER_URL:-}"
STEP_TIMEOUT="${STEP_TIMEOUT:-600}"
PRIVATE_TIMEOUT="${PRIVATE_TIMEOUT:-$STEP_TIMEOUT}"
CLIFF_LEAD_SECS="${CLIFF_LEAD_SECS:-240}"

# ---------------------------------------------------------------------------
# Workspace & persisted state setup
# ---------------------------------------------------------------------------
mkdir -p "$OUT/logs" "$OUT/tmp"
RESULTS_JSONL="$OUT/results.jsonl"
STATE_FILE="$OUT/state.env"
TXS_TSV="$OUT/txs.tsv"
SUMMARY_MD="$OUT/SUMMARY.md"
LEZ_MAP="$OUT/vesting-lez-ids.json"
NAMES_BOOK="$OUT/vesting-names.json"
JSON_STATE="$OUT/vesting-state.json"

touch "$RESULTS_JSONL" "$STATE_FILE" "$TXS_TSV"
if [ ! -s "$TXS_TSV" ]; then
  printf "# step\tblock\ttx\texpected_event\tschedule_addr\n" > "$TXS_TSV"
fi

# Default persisted state variables (loaded/overwritten by $STATE_FILE if rerunning with --only)
S_LINEAR=""
S_CLIFF=""
S_MILESTONE=""
S_IRREV=""
S_TRANSF=""
S_CANCEL_AUTH=""
S_MS_AUTH=""
S_BATCH_0=""
S_BATCH_1=""
S_BATCH_2=""
S_TOKEN=""
LAST_CHAIN_TS=""
FEES_PAID_TOTAL=0
FEE_STOPPED=0

# shellcheck source=/dev/null
. "$STATE_FILE"

save_state() {
  local key=$1 val=$2
  eval "$key=\$val"
  python3 - "$STATE_FILE" "$key" "$val" <<'PY'
import os, shlex, sys
path, key, val = sys.argv[1], sys.argv[2], sys.argv[3]
lines = []
if os.path.exists(path):
    with open(path, "r", encoding="utf-8") as f:
        for line in f:
            if not line.startswith(key + "="):
                lines.append(line)
lines.append(f"{key}={shlex.quote(val)}\n")
tmp = path + ".tmp"
with open(tmp, "w", encoding="utf-8") as f:
    f.writelines(lines)
os.replace(tmp, path)
PY
}

record_tx() {
  local step=$1 block=$2 tx=$3 expected_ev=$4 sched_addr=$5
  [ -n "$tx" ] || return 0
  printf "%s\t%s\t%s\t%s\t%s\n" "$step" "${block:-0}" "$tx" "$expected_ev" "${sched_addr:-}" >> "$TXS_TSV"
}

# ---------------------------------------------------------------------------
# Core CLI invocation, timeout watchdog, parsing, fee accounting, JSONL logger
# ---------------------------------------------------------------------------
now_s() {
  date +%s
}

now_ms() {
  echo $(( $(date +%s) * 1000 ))
}

# Build safe display command (never includes secrets)
format_cmd() {
  python3 - "$@" <<'PY'
import shlex, sys
print(" ".join(shlex.quote(a) for a in sys.argv[1:]))
PY
}

# Run a command with a hard timeout (default 600s = 10 min), stdin=/dev/null,
# killing the entire process group on timeout. Appends stdout+stderr to log_file.
run_with_timeout() {
  local timeout_s=$1 log_file=$2
  shift 2
  python3 - "$timeout_s" "$log_file" "$@" <<'PY'
import os, signal, subprocess, sys
timeout_s = int(sys.argv[1])
log_file = sys.argv[2]
cmd = sys.argv[3:]
with open(log_file, "ab") as f:
    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.DEVNULL,
        stdout=f,
        stderr=subprocess.STDOUT,
        start_new_session=True,
    )
    try:
        rc = proc.wait(timeout=timeout_s)
        sys.exit(rc)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(os.getpgid(proc.pid), signal.SIGTERM)
        except OSError:
            pass
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
            except OSError:
                pass
            proc.wait()
        f.write(f"\n[live-round] TIMEOUT after {timeout_s}s\n".encode("utf-8"))
        sys.exit(124)
PY
}

# Common CLI prefix arguments (uses built-in official lez-testnet profile)
VEST_BASE_ARGS=(
  "$VESTING_BIN"
  --profile lez-testnet
  --wallet "$LEE_WALLET_HOME_DIR"
  --lez-map "$LEZ_MAP"
  --names "$NAMES_BOOK"
  --state "$JSON_STATE"
)

# Append one JSON line to $OUT/results.jsonl
# Args: step requirement command exit seconds tx expected got pass(true|false|null)
append_result() {
  local step=$1 req=$2 cmd=$3 rc=$4 secs=$5 tx=$6 expected=$7 got=$8 pass_val=$9
  python3 - "$RESULTS_JSONL" "$step" "$req" "$cmd" "$rc" "$secs" "$tx" "$expected" "$got" "$pass_val" <<'PY'
import json, sys
path, step, req, cmd, rc, secs, tx, expected, got, pass_val = sys.argv[1:11]
if pass_val == "true":
    p = True
elif pass_val == "false":
    p = False
else:
    p = None
rec = {
    "step": step,
    "requirement": req,
    "command": cmd,
    "exit": int(rc),
    "seconds": int(secs),
    "tx": tx,
    "expected": expected,
    "got": got,
    "pass": p,
}
with open(path, "a", encoding="utf-8") as f:
    f.write(json.dumps(rec, ensure_ascii=False) + "\n")
PY
  local tag="PASS"
  if [ "$pass_val" = "false" ]; then
    tag="FAIL"
  elif [ "$pass_val" = "null" ]; then
    tag="NOTE"
  fi
  printf "[%s] %-34s (%ss) req=[%s] %s%s\n" \
    "$tag" "$step" "$secs" "$req" "${tx:+tx=${tx} }" "$got"
}

# Parse `lez: tx <64hex> applied in block <N> (timestamp <T>)` from a file
parse_tx_hash() {
  grep -oE 'lez: tx [0-9a-f]{64} applied in block [0-9]+' "$1" 2>/dev/null | tail -1 | awk '{print $3}'
}

parse_tx_block() {
  grep -oE 'lez: tx [0-9a-f]{64} applied in block [0-9]+' "$1" 2>/dev/null | tail -1 | awk '{print $7}'
}

parse_tx_ts() {
  grep -oE 'lez: tx [0-9a-f]{64} applied in block [0-9]+ \(timestamp [0-9]+\)' "$1" 2>/dev/null | tail -1 | sed -n 's/.*timestamp \([0-9]*\)).*/\1/p'
}

update_chain_ts_from_log() {
  local ts
  ts=$(parse_tx_ts "$1")
  if [ -n "$ts" ]; then
    save_state LAST_CHAIN_TS "$ts"
  fi
}

parse_created_id() {
  grep -oE '^created schedule [0-9]+' "$1" 2>/dev/null | head -1 | awk '{print $3}'
}

parse_claimed_amount() {
  grep -oE '^claimed [0-9]+' "$1" 2>/dev/null | tail -1 | awk '{print $2}'
}

parse_refunded_amount() {
  grep -oE '^refunded [0-9]+ to the creator' "$1" 2>/dev/null | tail -1 | awk '{print $2}'
}

parse_remains_claimable() {
  grep -oE '^[0-9]+ remains claimable by the beneficiary' "$1" 2>/dev/null | tail -1 | awk '{print $1}'
}

parse_claimable_now() {
  grep -oE '^claimable now: [0-9]+' "$1" 2>/dev/null | tail -1 | awk '{print $3}'
}

# Read native balance of an account via `vesting balance <account>` (0 fees)
read_native_balance() {
  local acct=$1 tmp="$OUT/tmp/bal.out"
  : > "$tmp"
  run_with_timeout 60 "$tmp" "${VEST_BASE_ARGS[@]}" balance "$acct"
  local rc=$?
  if [ "$rc" -ne 0 ]; then
    echo ""
    return 1
  fi
  grep -oE '^native [0-9]+' "$tmp" 2>/dev/null | head -1 | awk '{print $2}'
}

# Read schedule on-chain PDA address (hex) via `vesting address <id>`
read_schedule_addr() {
  local sid=$1 tmp="$OUT/tmp/addr.out"
  [ -n "$sid" ] || { echo ""; return 1; }
  : > "$tmp"
  run_with_timeout 60 "$tmp" "${VEST_BASE_ARGS[@]}" address "$sid"
  local rc=$?
  if [ "$rc" -ne 0 ]; then
    echo ""
    return 1
  fi
  grep -oE '^[0-9a-f]{64}$' "$tmp" 2>/dev/null | head -1
}

# Read `vesting show <id>` into a file
read_show_to_file() {
  local sid=$1 out_f=$2
  : > "$out_f"
  run_with_timeout 60 "$out_f" "${VEST_BASE_ARGS[@]}" show "$sid"
}

# Extract persistent (non-clock-drifting) state lines from `show` output for comparison.
# If mode="exact_claimable", keeps `claimable now:` too (appropriate for pre-cliff & milestone schedules).
filter_show_state() {
  local in_f=$1 mode=${2:-persistent}
  if [ "$mode" = "exact_claimable" ]; then
    grep -E '^(schedule |type:|token:|token program:|creator:|beneficiary:|total:|claimed:|claimable now:|cancelable:|transferable:|cancelled at )' "$in_f" 2>/dev/null || true
  else
    grep -E '^(schedule |type:|token:|token program:|creator:|beneficiary:|total:|claimed:|cancelable:|transferable:|cancelled at )' "$in_f" 2>/dev/null || true
  fi
}

# Add fee delta to FEES_PAID_TOTAL in the current shell (sets LAST_FEE_PAID; do NOT call in $()).
LAST_FEE_PAID=""
add_fee_paid() {
  local before=$1 after=$2 principal_out=$3 principal_in=$4
  LAST_FEE_PAID=""
  if [ -z "$before" ] || [ -z "$after" ]; then
    return 0
  fi
  local delta new_total
  delta=$(python3 - "$before" "$after" "$principal_out" "$principal_in" <<'PY'
import sys
b, a, pout, pin = [int(x) for x in sys.argv[1:5]]
fee = (b - pout + pin) - a
print(fee if fee > 0 else 0)
PY
)
  new_total=$(python3 - "$FEES_PAID_TOTAL" "$delta" <<'PY'
import sys
print(int(sys.argv[1]) + int(sys.argv[2]))
PY
)
  save_state FEES_PAID_TOTAL "$new_total"
  LAST_FEE_PAID="$delta"
}

# Check MAX_FEE_TOTAL before any real send; returns 1 if budget exceeded.
check_fee_budget() {
  local step=$1 req=$2 cmd_str=$3
  local exceeded
  exceeded=$(python3 - "$FEES_PAID_TOTAL" "$MAX_FEE_TOTAL" <<'PY'
import sys
print("1" if int(sys.argv[1]) > int(sys.argv[2]) else "0")
PY
)
  if [ "$exceeded" = "1" ]; then
    FEE_STOPPED=1
    local log_f="$OUT/logs/${step}.log"
    printf "STOPPED: cumulative fees paid (%s) exceeded MAX_FEE_TOTAL (%s)\n" \
      "$FEES_PAID_TOTAL" "$MAX_FEE_TOTAL" > "$log_f"
    append_result "$step" "$req" "$cmd_str" 0 0 "" \
      "send within MAX_FEE_TOTAL=$MAX_FEE_TOTAL" \
      "stopped: fees paid ($FEES_PAID_TOTAL) > MAX_FEE_TOTAL ($MAX_FEE_TOTAL)" \
      "false"
    return 1
  fi
  return 0
}

# Parse DryRunReport metrics from a log file: prints "cycles|bytes|gas|fee|status"
parse_dry_run_report() {
  python3 - "$1" <<'PY'
import re, sys
text = open(sys.argv[1], "r", encoding="utf-8", errors="replace").read()
def find_num(pat):
    m = re.search(pat, text, re.IGNORECASE | re.MULTILINE)
    if not m:
        return "-"
    n = re.search(r"[0-9]+", m.group(0))
    return n.group(0) if n else "-"

cyc = find_num(r"(?:metered cycles|public cycles)[^\n]*")
byt = find_num(r"wire bytes[^\n]*")
gas = find_num(r"declared gas[^\n]*")
fee = find_num(r"fee at head[^\n]*")

has_dry = "dry run:" in text
rev_m = re.search(r"(?:action\s+REVERTS|REVERTS)[^\n]*", text)
app_m = re.search(r"action:\s*applies", text)
err_m = re.search(r"^error:[^\n]*", text, re.MULTILINE)

if rev_m:
    status = "REVERTS: " + rev_m.group(0).strip()[:160]
elif app_m:
    status = "applies"
elif has_dry and cyc != "-":
    status = "simulated"
elif err_m:
    status = err_m.group(0).strip()[:160]
else:
    lines = [l.strip() for l in text.splitlines() if l.strip()]
    status = (lines[-1] if lines else "no output")[:160]

print(f"{cyc}|{byt}|{gas}|{fee}|{status}")
PY
}

# Run one dry-run measurement step (0 fees)
# Args: step req mode(public|private) expected_desc cmd_args...
run_dry_step() {
  local step=$1 req=$2 mode=$3 expected=$4
  shift 4
  local log_f="$OUT/logs/${step}.log"
  local cmd_str
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" --dry-run "$@")
  local t0 t1 secs rc
  t0=$(now_s)
  printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
  run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" --dry-run "$@"
  rc=$?
  t1=$(now_s); secs=$((t1 - t0))

  local parsed cyc byt gas fee status pass_val="false"
  parsed=$(parse_dry_run_report "$log_f")
  cyc=$(printf "%s" "$parsed" | cut -d'|' -f1)
  byt=$(printf "%s" "$parsed" | cut -d'|' -f2)
  gas=$(printf "%s" "$parsed" | cut -d'|' -f3)
  fee=$(printf "%s" "$parsed" | cut -d'|' -f4)
  status=$(printf "%s" "$parsed" | cut -d'|' -f5-)

  if [ "$rc" -eq 124 ]; then
    status="timeout after ${STEP_TIMEOUT}s"
    pass_val="false"
  elif [ "$mode" = "private" ]; then
    # DryRunReport::Private reports public cycles and fee_at_head (wire_bytes is '-')
    if [ "$cyc" != "-" ] && [ "$fee" != "-" ]; then
      case "$status" in
        REVERTS*) pass_val="false" ;;
        *) pass_val="true" ;;
      esac
    fi
  else
    if [ "$cyc" != "-" ] && [ "$byt" != "-" ]; then
      case "$status" in
        applies|simulated) pass_val="true" ;;
        *) pass_val="false" ;;
      esac
    fi
  fi

  local got="cycles=${cyc} wire_bytes=${byt} declared_gas=${gas} fee_at_head=${fee} status=${status}"
  append_result "$step" "$req" "$cmd_str" "$rc" "$secs" "" "$expected" "$got" "$pass_val"
}

# Helper for dry-run batch probe (returns 0 if applies under 10M cap, 1 otherwise; prints parsed line)
probe_batch_size() {
  local kind=$1 n=$2 creator=$3 tok=$4 json_f=$5 log_f=$6
  python3 - "$creator" "$BENEFICIARY" "$tok" "$n" "$json_f" <<'PY'
import json, sys
c, b, tok, n, path = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4]), sys.argv[5]
amt = "100" if tok == "0" * 64 else "1"
rows = [{
    "creator": c,
    "beneficiary": b,
    "token": tok,
    "total": amt,
    "kind": {"type": "linear", "start": 1, "end": 2},
} for _ in range(n)]
with open(path, "w", encoding="utf-8") as f:
    json.dump(rows, f)
PY
  : > "$log_f"
  run_with_timeout "$STEP_TIMEOUT" "$log_f" \
    "${VEST_BASE_ARGS[@]}" --gas-limit "$EXEC_CAP_GAS" --dry-run create-batch "$json_f"
  local rc=$?
  local parsed
  parsed=$(parse_dry_run_report "$log_f")
  printf "%s" "$parsed"
  local status
  status=$(printf "%s" "$parsed" | cut -d'|' -f5-)
  if [ "$rc" -ne 124 ] && [ "$status" = "applies" ]; then
    return 0
  fi
  return 1
}

run_batch_bisect() {
  local step=$1 req=$2 kind=$3 creator=$4 tok=$5
  local log_f="$OUT/logs/${step}.log"
  local cmd_str
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" --gas-limit "$EXEC_CAP_GAS" --dry-run create-batch "$OUT/tmp/bisect-${kind}-N.json")
  local t0 t1 secs
  t0=$(now_s)
  printf "# step: %s (bisecting 1..%d under --gas-limit %d)\n\n" "$step" "$MAX_BATCH_CORE" "$EXEC_CAP_GAS" > "$log_f"

  local probe_log="$OUT/tmp/bisect-${kind}.probe.log"
  local probe_json="$OUT/tmp/bisect-${kind}.json"
  local p1 p_hi p_mid
  p1=$(probe_batch_size "$kind" 1 "$creator" "$tok" "$probe_json" "$probe_log")
  local r1=$?
  printf "N=1 -> %s\n" "$p1" >> "$log_f"
  if [ "$r1" -ne 0 ]; then
    cat "$probe_log" >> "$log_f"
    t1=$(now_s); secs=$((t1 - t0))
    append_result "$step" "$req" "$cmd_str" 1 "$secs" "" \
      "bisect max $kind batch under 10M cycle cap (cycles at N and N+1)" \
      "N=1 failed to simulate: $p1" "false"
    return
  fi

  local lo=1 hi=$MAX_BATCH_CORE
  local lo_info="$p1" hi_info=""
  p_hi=$(probe_batch_size "$kind" "$hi" "$creator" "$tok" "$probe_json" "$probe_log")
  local r_hi=$?
  printf "N=%d -> %s\n" "$hi" "$p_hi" >> "$log_f"

  if [ "$r_hi" -eq 0 ]; then
    # Even MAX_BATCH_CORE (140) simulated; probe 141 to show core::BatchTooLarge (code 7)
    lo=$MAX_BATCH_CORE
    lo_info="$p_hi"
    hi=$((MAX_BATCH_CORE + 1))
    hi_info=$(probe_batch_size "$kind" "$hi" "$creator" "$tok" "$probe_json" "$probe_log")
    printf "N=%d -> %s\n" "$hi" "$hi_info" >> "$log_f"
  else
    hi_info="$p_hi"
    while [ $((lo + 1)) -lt "$hi" ]; do
      local mid=$(( (lo + hi) / 2 ))
      p_mid=$(probe_batch_size "$kind" "$mid" "$creator" "$tok" "$probe_json" "$probe_log")
      local r_mid=$?
      printf "N=%d -> %s\n" "$mid" "$p_mid" >> "$log_f"
      if [ "$r_mid" -eq 0 ]; then
        lo=$mid
        lo_info="$p_mid"
      else
        hi=$mid
        hi_info="$p_mid"
      fi
    done
  fi

  local lo_cyc lo_byt lo_fee hi_cyc hi_byt hi_st
  lo_cyc=$(printf "%s" "$lo_info" | cut -d'|' -f1)
  lo_byt=$(printf "%s" "$lo_info" | cut -d'|' -f2)
  lo_fee=$(printf "%s" "$lo_info" | cut -d'|' -f4)
  hi_cyc=$(printf "%s" "$hi_info" | cut -d'|' -f1)
  hi_byt=$(printf "%s" "$hi_info" | cut -d'|' -f2)
  hi_st=$(printf "%s" "$hi_info" | cut -d'|' -f5-)

  printf "\nRESULT: max_%s_batch=%d (cycles=%s bytes=%s fee=%s); N+1=%d (cycles=%s bytes=%s status=%s)\n" \
    "$kind" "$lo" "$lo_cyc" "$lo_byt" "$lo_fee" "$hi" "$hi_cyc" "$hi_byt" "$hi_st" >> "$log_f"

  t1=$(now_s); secs=$((t1 - t0))
  local got="N=${lo} (cycles=${lo_cyc}, bytes=${lo_byt}, fee=${lo_fee}); N+1=${hi} (cycles=${hi_cyc}, bytes=${hi_byt}, ${hi_st})"
  append_result "$step" "$req" "$cmd_str" 0 "$secs" "" \
    "largest $kind batch N applying under 10M cycles and N+1 exceeding cap" \
    "$got" "true"
}

# Run a refusal step: snapshot state before & after, verify non-zero exit, no tx sent,
# expected error pattern matched, and schedule state unchanged.
# Args: step req sched_id compare_mode(persistent|exact_claimable) err_regex expected_desc cmd_args...
run_refusal_step() {
  local step=$1 req=$2 sched_id=$3 cmp_mode=$4 err_regex=$5 expected=$6
  shift 6
  local log_f="$OUT/logs/${step}.log"
  local cmd_str
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" "$@")

  if [ -z "$sched_id" ]; then
    printf "SKIPPED: prerequisite schedule not created\n" > "$log_f"
    append_result "$step" "$req" "$cmd_str" 0 0 "" "$expected" "skipped: schedule missing" "false"
    return
  fi

  local before_f="$OUT/tmp/${step}.before.show"
  local after_f="$OUT/tmp/${step}.after.show"
  local cmd_f="$OUT/tmp/${step}.cmd.out"
  local t0 t1 secs rc
  t0=$(now_s)

  read_show_to_file "$sched_id" "$before_f"
  : > "$cmd_f"
  run_with_timeout "$STEP_TIMEOUT" "$cmd_f" "${VEST_BASE_ARGS[@]}" "$@"
  rc=$?
  read_show_to_file "$sched_id" "$after_f"
  t1=$(now_s); secs=$((t1 - t0))

  {
    printf "# step: %s\n# cmd: %s\n# exit: %d\n\n" "$step" "$cmd_str" "$rc"
    printf "=== SHOW BEFORE (schedule %s) ===\n" "$sched_id"
    cat "$before_f"
    printf "\n=== COMMAND OUTPUT ===\n"
    cat "$cmd_f"
    printf "\n=== SHOW AFTER (schedule %s) ===\n" "$sched_id"
    cat "$after_f"
  } > "$log_f"

  local tx
  tx=$(parse_tx_hash "$cmd_f")
  local before_norm after_norm state_same=0
  before_norm=$(filter_show_state "$before_f" "$cmp_mode")
  after_norm=$(filter_show_state "$after_f" "$cmp_mode")
  if [ -n "$before_norm" ] && [ "$before_norm" = "$after_norm" ]; then
    state_same=1
  fi

  local matched_err=0
  if grep -qE "$err_regex" "$cmd_f" 2>/dev/null; then
    matched_err=1
  fi

  local err_line
  err_line=$(grep -E '^(error:|status:|backend|the claim target)' "$cmd_f" 2>/dev/null | head -2 | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
  [ -n "$err_line" ] || err_line=$(tail -n 2 "$cmd_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')

  local pass_val="false"
  local got=""
  if [ "$rc" -eq 124 ]; then
    got="timeout after ${STEP_TIMEOUT}s"
  elif [ "$rc" -eq 0 ]; then
    got="UNEXPECTED SUCCESS (exit 0): $err_line"
  elif [ -n "$tx" ]; then
    got="UNEXPECTED TX SENT ($tx): $err_line"
  elif [ "$state_same" -ne 1 ]; then
    got="STATE CHANGED after refusal: $err_line"
  elif [ "$matched_err" -ne 1 ]; then
    got="refused (state unchanged) but error did not match /$err_regex/: $err_line"
  else
    pass_val="true"
    got="refused, state unchanged: $err_line"
  fi

  append_result "$step" "$req" "$cmd_str" "$rc" "$secs" "$tx" "$expected" "$got" "$pass_val"
}

# Wait until `vesting claimable <id>` reports > 0 (polls every 15s up to $STEP_TIMEOUT)
wait_until_claimable() {
  local sid=$1 log_f=$2
  local deadline=$(( $(now_s) + STEP_TIMEOUT ))
  local probe="$OUT/tmp/wait-claimable.out"
  while [ "$(now_s)" -lt "$deadline" ]; do
    : > "$probe"
    run_with_timeout 60 "$probe" "${VEST_BASE_ARGS[@]}" claimable "$sid"
    local amt
    amt=$(parse_claimable_now "$probe")
    printf "[wait_claimable] %s schedule=%s claimable=%s\n" "$(date -u +%FT%TZ)" "$sid" "${amt:-?}" >> "$log_f"
    if [ -n "$amt" ] && [ "$amt" != "0" ]; then
      return 0
    fi
    sleep 15
  done
  return 1
}

# ===========================================================================
# STEP 0: Preflight config check (read-only, 0 fees)
# ===========================================================================
if step_selected "preflight_config" "preflight"; then
  log_f="$OUT/logs/preflight_config.log"
  cmd_str=$(format_cmd "$VESTING_BIN" --profile lez-testnet show-config)
  t0=$(now_s)
  printf "# step: preflight_config\n# cmd: %s\n\n" "$cmd_str" > "$log_f"
  run_with_timeout "$STEP_TIMEOUT" "$log_f" "$VESTING_BIN" --profile lez-testnet show-config
  rc=$?
  t1=$(now_s); secs=$((t1 - t0))
  pass_val="false"
  if [ "$rc" -eq 0 ] \
     && grep -q "$CURRENT_VEST_PROGRAM" "$log_f" \
     && grep -q "status: initialized" "$log_f" \
     && grep -q "$OFFICIAL_TOKEN_PROGRAM" "$log_f"; then
    pass_val="true"
    got="program=$CURRENT_VEST_PROGRAM status=initialized token_program=$OFFICIAL_TOKEN_PROGRAM"
  else
    got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
  fi
  append_result "preflight_config" "S1" "$cmd_str" "$rc" "$secs" "" \
    "Ag79c... initialized and pinned to FWX7CE..." "$got" "$pass_val"
fi

# ===========================================================================
# STEP 1a: Costs by DRY RUN — Create (linear, cliff, milestone; native & token) [P2]
# ===========================================================================
DRY_NOW=$(now_ms)
DRY_START=$((DRY_NOW - 60000))
DRY_CLIFF=$((DRY_NOW + 300000))
DRY_END=$((DRY_NOW + 3600000))

if step_selected "dry_create_linear_native" "dry_create"; then
  run_dry_step "dry_create_linear_native" "P2" "public" \
    "dry-run cycles and wire bytes for native linear create" \
    create --creator "$CREATOR" --beneficiary "$BENEFICIARY" --token "$ZERO_TOKEN" \
    --total 600000 --kind linear --start "$DRY_START" --end "$DRY_END"
fi

if step_selected "dry_create_cliff_native" "dry_create"; then
  run_dry_step "dry_create_cliff_native" "P2" "public" \
    "dry-run cycles and wire bytes for native cliff-linear create" \
    create --creator "$CREATOR" --beneficiary "$BENEFICIARY" --token "$ZERO_TOKEN" \
    --total 400000 --kind cliff-linear --start "$DRY_START" --cliff "$DRY_CLIFF" --end "$DRY_END"
fi

if step_selected "dry_create_milestone_native" "dry_create"; then
  run_dry_step "dry_create_milestone_native" "P2" "public" \
    "dry-run cycles and wire bytes for native 3-tranche milestone create" \
    create --creator "$CREATOR" --beneficiary "$BENEFICIARY" --token "$ZERO_TOKEN" \
    --total 300000 --kind milestone --tranche 100000 --tranche 100000 --tranche 100000
fi

if step_selected "dry_create_linear_token" "dry_create"; then
  if [ -n "$TOKEN_DEFINITION" ]; then
    run_dry_step "dry_create_linear_token" "P2" "public" \
      "dry-run cycles and wire bytes for token linear create" \
      create --creator "$TOKEN_CREATOR" --beneficiary "$BENEFICIARY" --token "$TOKEN_DEFINITION" \
      --total "$TOKEN_TOTAL" --kind linear --start "$DRY_START" --end "$DRY_END"
  else
    printf "SKIPPED: TOKEN_DEFINITION not set\n" > "$OUT/logs/dry_create_linear_token.log"
    append_result "dry_create_linear_token" "P2" "" 0 0 "" \
      "dry-run token linear create" "skipped (TOKEN_DEFINITION unset)" "null"
  fi
fi

if step_selected "dry_create_cliff_token" "dry_create"; then
  if [ -n "$TOKEN_DEFINITION" ]; then
    run_dry_step "dry_create_cliff_token" "P2" "public" \
      "dry-run cycles and wire bytes for token cliff-linear create" \
      create --creator "$TOKEN_CREATOR" --beneficiary "$BENEFICIARY" --token "$TOKEN_DEFINITION" \
      --total "$TOKEN_TOTAL" --kind cliff-linear --start "$DRY_START" --cliff "$DRY_CLIFF" --end "$DRY_END"
  else
    printf "SKIPPED: TOKEN_DEFINITION not set\n" > "$OUT/logs/dry_create_cliff_token.log"
    append_result "dry_create_cliff_token" "P2" "" 0 0 "" \
      "dry-run token cliff-linear create" "skipped (TOKEN_DEFINITION unset)" "null"
  fi
fi

if step_selected "dry_create_milestone_token" "dry_create"; then
  if [ -n "$TOKEN_DEFINITION" ]; then
    # Use 3 equal-ish tranches summing to >= 3
    run_dry_step "dry_create_milestone_token" "P2" "public" \
      "dry-run cycles and wire bytes for token 3-tranche milestone create" \
      create --creator "$TOKEN_CREATOR" --beneficiary "$BENEFICIARY" --token "$TOKEN_DEFINITION" \
      --total 3 --kind milestone --tranche 1 --tranche 1 --tranche 1
  else
    printf "SKIPPED: TOKEN_DEFINITION not set\n" > "$OUT/logs/dry_create_milestone_token.log"
    append_result "dry_create_milestone_token" "P2" "" 0 0 "" \
      "dry-run token milestone create" "skipped (TOKEN_DEFINITION unset)" "null"
  fi
fi

# ===========================================================================
# STEP 1b: Batch limit bisection by DRY RUN (0 fees) [F5]
# ===========================================================================
if step_selected "dry_batch_bisect_native" "dry_batch"; then
  run_batch_bisect "dry_batch_bisect_native" "F5" "native" "$CREATOR" "$ZERO_TOKEN"
fi

if step_selected "dry_batch_bisect_token" "dry_batch"; then
  if [ -n "$TOKEN_DEFINITION" ]; then
    run_batch_bisect "dry_batch_bisect_token" "F5" "token" "$TOKEN_CREATOR" "$TOKEN_DEFINITION"
  else
    printf "SKIPPED: TOKEN_DEFINITION not set\n" > "$OUT/logs/dry_batch_bisect_token.log"
    append_result "dry_batch_bisect_token" "F5" "" 0 0 "" \
      "bisect max token batch under 10M cycle cap" "skipped (TOKEN_DEFINITION unset)" "null"
  fi
fi

# ===========================================================================
# STEP 2: Create live schedules (SEND FIRST) [F1 F3 F4 F5 Soft1 Soft2]
# Note: S_CLIFF is created LAST in Step 2 so its cliff (~4 min ahead) stays in
# the future during Step 3 refusals.
# ===========================================================================
run_create_step() {
  local step=$1 req=$2 state_var=$3 payer=$4 principal_native=$5 expected=$6
  shift 6
  local log_f="$OUT/logs/${step}.log"
  local cmd_str
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" "$@")

  check_fee_budget "$step" "$req" "$cmd_str" || return

  local bal_before bal_after fee_paid t0 t1 secs rc
  bal_before=$(read_native_balance "$payer")
  t0=$(now_s)
  printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
  run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" "$@"
  rc=$?
  t1=$(now_s); secs=$((t1 - t0))
  bal_after=$(read_native_balance "$payer")

  local tx blk sid saddr pass_val="false" got=""
  tx=$(parse_tx_hash "$log_f")
  blk=$(parse_tx_block "$log_f")
  sid=$(parse_created_id "$log_f")

  if [ "$rc" -eq 0 ] && [ -n "$sid" ] && [ -n "$tx" ]; then
    update_chain_ts_from_log "$log_f"
    save_state "$state_var" "$sid"
    saddr=$(read_schedule_addr "$sid")
    add_fee_paid "$bal_before" "$bal_after" "$principal_native" 0; fee_paid="$LAST_FEE_PAID"
    record_tx "$step" "$blk" "$tx" "Created" "$saddr"
    pass_val="true"
    got="schedule=${sid} addr=${saddr} block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
  else
    if [ -n "$tx" ]; then
      add_fee_paid "$bal_before" "$bal_after" "$principal_native" 0
    fi
    got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
  fi
  append_result "$step" "$req" "$cmd_str" "$rc" "$secs" "$tx" "$expected" "$got" "$pass_val"
}

if step_selected "create_linear" "create"; then
  NOW=$(now_ms)
  run_create_step "create_linear" "F1,U3" "S_LINEAR" "$CREATOR" 600000 \
    "create native linear schedule (600000 over 1h)" \
    create --creator "$CREATOR" --beneficiary "$BENEFICIARY" --token "$ZERO_TOKEN" \
    --total 600000 --kind linear --start $((NOW - 60000)) --end $((NOW + 3600000))
fi

if step_selected "create_milestone" "create"; then
  run_create_step "create_milestone" "F1" "S_MILESTONE" "$CREATOR" 300000 \
    "create native 3-tranche milestone schedule (3x100000)" \
    create --creator "$CREATOR" --beneficiary "$BENEFICIARY" --token "$ZERO_TOKEN" \
    --total 300000 --kind milestone --tranche 100000 --tranche 100000 --tranche 100000
fi

if step_selected "create_irrevocable" "create"; then
  NOW=$(now_ms)
  run_create_step "create_irrevocable" "F3" "S_IRREV" "$CREATOR" 100000 \
    "create native non-cancelable-from-start schedule (--cancelable false)" \
    create --creator "$CREATOR" --beneficiary "$BENEFICIARY" --token "$ZERO_TOKEN" \
    --total 100000 --kind linear --start $((NOW - 60000)) --end $((NOW + 3600000)) \
    --cancelable false
fi

if step_selected "create_transferable" "create"; then
  NOW=$(now_ms)
  run_create_step "create_transferable" "F4" "S_TRANSF" "$CREATOR" 200000 \
    "create native transferable schedule (--transferable true)" \
    create --creator "$CREATOR" --beneficiary "$BENEFICIARY" --token "$ZERO_TOKEN" \
    --total 200000 --kind linear --start $((NOW - 60000)) --end $((NOW + 3600000)) \
    --transferable true
fi

if step_selected "create_cancel_auth" "create"; then
  NOW=$(now_ms)
  run_create_step "create_cancel_auth" "Soft1" "S_CANCEL_AUTH" "$CREATOR" 200000 \
    "create native schedule with separate cancel authority THIRD" \
    create --creator "$CREATOR" --beneficiary "$BENEFICIARY" --token "$ZERO_TOKEN" \
    --total 200000 --kind linear --start $((NOW - 60000)) --end $((NOW + 3600000)) \
    --cancel-authority "$THIRD"
fi

if step_selected "create_ms_auth" "create"; then
  run_create_step "create_ms_auth" "Soft2" "S_MS_AUTH" "$CREATOR" 200000 \
    "create native milestone schedule with separate milestone authority THIRD" \
    create --creator "$CREATOR" --beneficiary "$BENEFICIARY" --token "$ZERO_TOKEN" \
    --total 200000 --kind milestone --tranche 100000 --tranche 100000 \
    --milestone-authority "$THIRD"
fi

if step_selected "create_batch_3" "create"; then
  step="create_batch_3"
  log_f="$OUT/logs/${step}.log"
  batch_json="$OUT/tmp/batch-3.json"
  NOW=$(now_ms)
  python3 - "$CREATOR" "$BENEFICIARY" "$THIRD" "$ZERO_TOKEN" "$NOW" "$batch_json" <<'PY'
import json, sys
c, b, t, z, now, path = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5]), sys.argv[6]
rows = [
    {"creator": c, "beneficiary": b, "token": z, "total": "100000",
     "kind": {"type": "linear", "start": now - 60000, "end": now + 3600000}},
    {"creator": c, "beneficiary": t, "token": z, "total": "100000",
     "kind": {"type": "linear", "start": now - 60000, "end": now + 3600000}},
    {"creator": c, "beneficiary": c, "token": z, "total": "100000",
     "kind": {"type": "milestone", "tranches": ["50000", "50000"]}},
]
with open(path, "w", encoding="utf-8") as f:
    json.dump(rows, f, indent=2)
PY
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" create-batch "$batch_json")
  if check_fee_budget "$step" "F5" "$cmd_str"; then
    bal_before=$(read_native_balance "$CREATOR")
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" create-batch "$batch_json"
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_after=$(read_native_balance "$CREATOR")
    tx=$(parse_tx_hash "$log_f")
    blk=$(parse_tx_block "$log_f")
    id0=$(grep -oE '^created schedule [0-9]+' "$log_f" | sed -n '1p' | awk '{print $3}')
    id1=$(grep -oE '^created schedule [0-9]+' "$log_f" | sed -n '2p' | awk '{print $3}')
    id2=$(grep -oE '^created schedule [0-9]+' "$log_f" | sed -n '3p' | awk '{print $3}')
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$id0" ] && [ -n "$id1" ] && [ -n "$id2" ] && [ -n "$tx" ]; then
      update_chain_ts_from_log "$log_f"
      save_state S_BATCH_0 "$id0"
      save_state S_BATCH_1 "$id1"
      save_state S_BATCH_2 "$id2"
      addr0=$(read_schedule_addr "$id0")
      add_fee_paid "$bal_before" "$bal_after" 300000 0; fee_paid="$LAST_FEE_PAID"
      record_tx "$step" "$blk" "$tx" "Created*3" "$addr0"
      pass_val="true"
      got="schedules=${id0},${id1},${id2} block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
    else
      if [ -n "$tx" ]; then
        add_fee_paid "$bal_before" "$bal_after" 300000 0
      fi
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "F5" "$cmd_str" "$rc" "$secs" "$tx" \
      "create 3 schedules for 3 recipients in one tx" "$got" "$pass_val"
  fi
fi

if step_selected "create_token_linear" "create"; then
  if [ -n "$TOKEN_DEFINITION" ]; then
    NOW=$(now_ms)
    run_create_step "create_token_linear" "F1" "S_TOKEN" "$TOKEN_CREATOR" 0 \
      "create canonical token linear schedule on FWX7CE..." \
      create --creator "$TOKEN_CREATOR" --beneficiary "$BENEFICIARY" --token "$TOKEN_DEFINITION" \
      --total "$TOKEN_TOTAL" --kind linear --start $((NOW - 60000)) --end $((NOW + 3600000))
  else
    printf "SKIPPED: TOKEN_DEFINITION not set\n" > "$OUT/logs/create_token_linear.log"
    append_result "create_token_linear" "F1" "" 0 0 "" \
      "create canonical token linear schedule" "skipped (TOKEN_DEFINITION unset)" "null"
  fi
fi

if step_selected "create_cliff" "create"; then
  # Anchor cliff to max(local_now, last_chain_ts) so clock skew never puts cliff in the past
  LOCAL_NOW=$(now_ms)
  BASE_TS=$(python3 - "$LOCAL_NOW" "${LAST_CHAIN_TS:-0}" <<'PY'
import sys
print(max(int(sys.argv[1]), int(sys.argv[2])))
PY
)
  CLIFF_AT=$((BASE_TS + CLIFF_LEAD_SECS * 1000))
  run_create_step "create_cliff" "F1" "S_CLIFF" "$CREATOR" 400000 \
    "create native cliff+linear schedule with cliff ${CLIFF_LEAD_SECS}s ahead" \
    create --creator "$CREATOR" --beneficiary "$BENEFICIARY" --token "$ZERO_TOKEN" \
    --total 400000 --kind cliff-linear --start $((BASE_TS - 10000)) --cliff "$CLIFF_AT" --end $((BASE_TS + 3600000))
fi

# ===========================================================================
# STEP 1c: Costs by DRY RUN — Post-create operations (0 fees) [P2]
# ===========================================================================
if step_selected "dry_claim_public_native" "dry_ops"; then
  if [ -n "$S_LINEAR" ]; then
    run_dry_step "dry_claim_public_native" "P2" "public" \
      "dry-run cycles and wire bytes for public native claim" \
      claim "$S_LINEAR" --as-account "$BENEFICIARY" --yes
  else
    append_result "dry_claim_public_native" "P2" "" 0 0 "" \
      "dry-run public native claim" "skipped: S_LINEAR missing" "false"
  fi
fi

if step_selected "dry_claim_private_native" "dry_ops"; then
  if [ -n "$S_LINEAR" ]; then
    run_dry_step "dry_claim_private_native" "P2" "private" \
      "dry-run public-part cycles and fee for private native claim" \
      claim "$S_LINEAR" --to-private "$PRIVATE_DEST" --as-account "$BENEFICIARY" --yes
  else
    append_result "dry_claim_private_native" "P2" "" 0 0 "" \
      "dry-run private native claim (public part)" "skipped: S_LINEAR missing" "false"
  fi
fi

if step_selected "dry_cancel_native" "dry_ops"; then
  if [ -n "$S_LINEAR" ]; then
    run_dry_step "dry_cancel_native" "P2" "public" \
      "dry-run cycles and wire bytes for native cancel" \
      cancel "$S_LINEAR" --as-account "$CREATOR"
  else
    append_result "dry_cancel_native" "P2" "" 0 0 "" \
      "dry-run native cancel" "skipped: S_LINEAR missing" "false"
  fi
fi

if step_selected "dry_signal_milestone" "dry_ops"; then
  if [ -n "$S_MILESTONE" ]; then
    run_dry_step "dry_signal_milestone" "P2" "public" \
      "dry-run cycles and wire bytes for signal-milestone" \
      signal-milestone "$S_MILESTONE" 0 --as-account "$CREATOR"
  else
    append_result "dry_signal_milestone" "P2" "" 0 0 "" \
      "dry-run signal-milestone" "skipped: S_MILESTONE missing" "false"
  fi
fi

if step_selected "dry_transfer_beneficiary" "dry_ops"; then
  if [ -n "$S_TRANSF" ]; then
    run_dry_step "dry_transfer_beneficiary" "P2" "public" \
      "dry-run cycles and wire bytes for transfer beneficiary" \
      transfer "$S_TRANSF" "$THIRD" --as-account "$BENEFICIARY"
  else
    append_result "dry_transfer_beneficiary" "P2" "" 0 0 "" \
      "dry-run transfer beneficiary" "skipped: S_TRANSF missing" "false"
  fi
fi

if step_selected "dry_make_irrevocable" "dry_ops"; then
  if [ -n "$S_LINEAR" ]; then
    run_dry_step "dry_make_irrevocable" "P2" "public" \
      "dry-run cycles and wire bytes for make-irrevocable" \
      make-irrevocable "$S_LINEAR" --as-account "$CREATOR"
  else
    append_result "dry_make_irrevocable" "P2" "" 0 0 "" \
      "dry-run make-irrevocable" "skipped: S_LINEAR missing" "false"
  fi
fi

if step_selected "dry_claim_public_token" "dry_ops"; then
  if [ -n "$TOKEN_DEFINITION" ] && [ -n "$S_TOKEN" ]; then
    run_dry_step "dry_claim_public_token" "P2" "public" \
      "dry-run cycles and wire bytes for public token claim" \
      claim "$S_TOKEN" --as-account "$BENEFICIARY" --yes
  else
    printf "SKIPPED: TOKEN_DEFINITION unset or S_TOKEN missing\n" > "$OUT/logs/dry_claim_public_token.log"
    append_result "dry_claim_public_token" "P2" "" 0 0 "" \
      "dry-run public token claim" "skipped (TOKEN_DEFINITION unset or S_TOKEN missing)" "null"
  fi
fi

if step_selected "dry_claim_private_token" "dry_ops"; then
  if [ -n "$TOKEN_DEFINITION" ] && [ -n "$S_TOKEN" ]; then
    run_dry_step "dry_claim_private_token" "P2" "private" \
      "dry-run public-part cycles and fee for private token claim" \
      claim "$S_TOKEN" --to-private "$PRIVATE_DEST" --as-account "$BENEFICIARY" --yes
  else
    printf "SKIPPED: TOKEN_DEFINITION unset or S_TOKEN missing\n" > "$OUT/logs/dry_claim_private_token.log"
    append_result "dry_claim_private_token" "P2" "" 0 0 "" \
      "dry-run private token claim (public part)" "skipped (TOKEN_DEFINITION unset or S_TOKEN missing)" "null"
  fi
fi

if step_selected "dry_cancel_token" "dry_ops"; then
  if [ -n "$TOKEN_DEFINITION" ] && [ -n "$S_TOKEN" ]; then
    run_dry_step "dry_cancel_token" "P2" "public" \
      "dry-run cycles and wire bytes for token cancel" \
      cancel "$S_TOKEN" --as-account "$TOKEN_CREATOR"
  else
    printf "SKIPPED: TOKEN_DEFINITION unset or S_TOKEN missing\n" > "$OUT/logs/dry_cancel_token.log"
    append_result "dry_cancel_token" "P2" "" 0 0 "" \
      "dry-run token cancel" "skipped (TOKEN_DEFINITION unset or S_TOKEN missing)" "null"
  fi
fi

# ===========================================================================
# STEP 3: Refusals that must leave state unchanged [U7 R1 R2 F4 PR3 Soft2]
# ===========================================================================
if step_selected "refusal_claim_before_cliff" "refusals"; then
  # Must fail with code 9 AND name the next unlock / cliff time (U7)
  run_refusal_step "refusal_claim_before_cliff" "U7,R1" "$S_CLIFF" "exact_claimable" \
    "cliff is at [0-9]+ ms.*code 9" \
    "refused before cliff with code 9 naming next unlock time, state unchanged" \
    claim "$S_CLIFF" --as-account "$BENEFICIARY" --yes
fi

if step_selected "refusal_claim_non_beneficiary" "refusals"; then
  run_refusal_step "refusal_claim_non_beneficiary" "R1" "$S_LINEAR" "persistent" \
    "code 10" \
    "refused claim by non-beneficiary THIRD (code 10), state unchanged" \
    claim "$S_LINEAR" --as-account "$THIRD" --yes
fi

if step_selected "refusal_cancel_irrevocable" "refusals"; then
  run_refusal_step "refusal_cancel_irrevocable" "R2,F3" "$S_IRREV" "persistent" \
    "code 14" \
    "refused cancel of irrevocable schedule (code 14), state unchanged" \
    cancel "$S_IRREV" --as-account "$CREATOR"
fi

if step_selected "refusal_signal_wrong_authority" "refusals"; then
  run_refusal_step "refusal_signal_wrong_authority" "Soft2" "$S_MS_AUTH" "exact_claimable" \
    "code 12" \
    "refused signal-milestone by wrong authority CREATOR (code 12), state unchanged" \
    signal-milestone "$S_MS_AUTH" 0 --as-account "$CREATOR"
fi

if step_selected "refusal_transfer_non_transferable" "refusals"; then
  run_refusal_step "refusal_transfer_non_transferable" "F4" "$S_LINEAR" "persistent" \
    "code 20" \
    "refused transfer of non-transferable schedule (code 20), state unchanged" \
    transfer "$S_LINEAR" "$THIRD" --as-account "$BENEFICIARY"
fi

if step_selected "refusal_private_claim_to_public" "refusals"; then
  # Passing PUBLIC account BENEFICIARY to --to-private must be refused before sending (PR3, sdk/src/lez.rs:1253-1256)
  run_refusal_step "refusal_private_claim_to_public" "PR3" "$S_LINEAR" "persistent" \
    "not a private account" \
    "refused private claim targeting PUBLIC account before sending (PR3), state unchanged" \
    claim "$S_LINEAR" --to-private "$BENEFICIARY" --as-account "$BENEFICIARY" --yes
fi

# ===========================================================================
# STEP 4: Milestones [F1 R4 Soft2]
# ===========================================================================
if step_selected "milestone_signal_0" "milestones"; then
  step="milestone_signal_0"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" signal-milestone "$S_MILESTONE" 0 --as-account "$CREATOR")
  if [ -z "$S_MILESTONE" ]; then
    append_result "$step" "F1,R4" "$cmd_str" 0 0 "" "signal tranche 0" "skipped: S_MILESTONE missing" "false"
  elif check_fee_budget "$step" "F1,R4" "$cmd_str"; then
    bal_before=$(read_native_balance "$CREATOR")
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      signal-milestone "$S_MILESTONE" 0 --as-account "$CREATOR"
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_after=$(read_native_balance "$CREATOR")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && grep -q "signalled milestone 0: unlocked 100000" "$log_f"; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_before" "$bal_after" 0 0; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_MILESTONE")
      record_tx "$step" "$blk" "$tx" "MilestoneSignalled 0 100000" "$saddr"
      pass_val="true"
      got="signalled milestone 0 unlocked=100000 block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_before" "$bal_after" 0 0
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "F1,R4" "$cmd_str" "$rc" "$secs" "$tx" \
      "signal tranche 0 unlocking 100000" "$got" "$pass_val"
  fi
fi

if step_selected "milestone_claim_0" "milestones"; then
  step="milestone_claim_0"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" claim "$S_MILESTONE" --as-account "$BENEFICIARY" --yes)
  if [ -z "$S_MILESTONE" ]; then
    append_result "$step" "F1,U3,P1" "$cmd_str" 0 0 "" "claim tranche 0" "skipped: S_MILESTONE missing" "false"
  elif check_fee_budget "$step" "F1,U3,P1" "$cmd_str"; then
    bal_before=$(read_native_balance "$BENEFICIARY")
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      claim "$S_MILESTONE" --as-account "$BENEFICIARY" --yes
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_after=$(read_native_balance "$BENEFICIARY")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f"); claimed=$(parse_claimed_amount "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && [ "${claimed:-0}" = "100000" ]; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_before" "$bal_after" 0 "$claimed"; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_MILESTONE")
      record_tx "$step" "$blk" "$tx" "Claimed 100000" "$saddr"
      pass_val="true"
      got="claimed=${claimed} block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_before" "$bal_after" 0 "${claimed:-0}"
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "F1,U3,P1" "$cmd_str" "$rc" "$secs" "$tx" \
      "claim 100000 from milestone tranche 0" "$got" "$pass_val"
  fi
fi

if step_selected "milestone_signal_0_again" "milestones"; then
  # Must be rejected with deterministic error code 18 and claimable unchanged (R4)
  run_refusal_step "milestone_signal_0_again" "R4" "$S_MILESTONE" "exact_claimable" \
    "already signalled.*code 18" \
    "duplicate signal of tranche 0 rejected with code 18, claimable unchanged" \
    signal-milestone "$S_MILESTONE" 0 --as-account "$CREATOR"
fi

if step_selected "milestone_signal_sep_auth" "milestones"; then
  step="milestone_signal_sep_auth"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" signal-milestone "$S_MS_AUTH" 0 --as-account "$THIRD")
  if [ -z "$S_MS_AUTH" ]; then
    append_result "$step" "Soft2" "$cmd_str" 0 0 "" "signal by separate authority THIRD" "skipped: S_MS_AUTH missing" "false"
  elif check_fee_budget "$step" "Soft2" "$cmd_str"; then
    bal_before=$(read_native_balance "$THIRD")
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      signal-milestone "$S_MS_AUTH" 0 --as-account "$THIRD"
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_after=$(read_native_balance "$THIRD")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && grep -q "signalled milestone 0: unlocked 100000" "$log_f"; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_before" "$bal_after" 0 0; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_MS_AUTH")
      record_tx "$step" "$blk" "$tx" "MilestoneSignalled 0 100000" "$saddr"
      pass_val="true"
      got="separate authority THIRD signalled milestone 0 unlocked=100000 block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_before" "$bal_after" 0 0
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "Soft2" "$cmd_str" "$rc" "$secs" "$tx" \
      "separate milestone authority THIRD signals tranche 0" "$got" "$pass_val"
  fi
fi

# ===========================================================================
# STEP 5 (public part): Claims [U3 U4 P1 R1]
# ===========================================================================
if step_selected "claim_linear_summary" "claims"; then
  step="claim_linear_summary"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" summary "$S_LINEAR" --as-account "$BENEFICIARY")
  if [ -z "$S_LINEAR" ]; then
    append_result "$step" "U3,U4" "$cmd_str" 0 0 "" "pre-claim summary" "skipped: S_LINEAR missing" "false"
  else
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      summary "$S_LINEAR" --as-account "$BENEFICIARY"
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    pass_val="false"
    if [ "$rc" -eq 0 ] \
       && grep -qE '^claimable now: [1-9][0-9]* ' "$log_f" \
       && grep -qE '^estimated fee: [1-9][0-9]* ' "$log_f" \
       && grep -q '^fee check: ok' "$log_f"; then
      pass_val="true"
    fi
    got=$(grep -E '^(claimable now|estimated fee|fee check)' "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    [ -n "$got" ] || got=$(tail -n 2 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    append_result "$step" "U3,U4" "$cmd_str" "$rc" "$secs" "" \
      "claimable > 0, numeric simulated fee > 0, fee check ok" "$got" "$pass_val"
  fi
fi

if step_selected "claim_linear_public" "claims"; then
  step="claim_linear_public"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" claim "$S_LINEAR" --as-account "$BENEFICIARY" --yes)
  if [ -z "$S_LINEAR" ]; then
    append_result "$step" "U3,P1" "$cmd_str" 0 0 "" "public claim on S_LINEAR" "skipped: S_LINEAR missing" "false"
  elif check_fee_budget "$step" "U3,P1" "$cmd_str"; then
    bal_before=$(read_native_balance "$BENEFICIARY")
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      claim "$S_LINEAR" --as-account "$BENEFICIARY" --yes
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_after=$(read_native_balance "$BENEFICIARY")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f"); claimed=$(parse_claimed_amount "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && [ -n "$claimed" ] && [ "$claimed" != "0" ]; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_before" "$bal_after" 0 "$claimed"; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_LINEAR")
      record_tx "$step" "$blk" "$tx" "Claimed ${claimed}" "$saddr"
      pass_val="true"
      got="claimed=${claimed} block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_before" "$bal_after" 0 "${claimed:-0}"
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "U3,P1" "$cmd_str" "$rc" "$secs" "$tx" \
      "single-tx public claim on S_LINEAR (> 0)" "$got" "$pass_val"
  fi
fi

if step_selected "claim_cliff_retry_after" "claims"; then
  step="claim_cliff_retry_after"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" claim "$S_CLIFF" --as-account "$BENEFICIARY" --yes)
  if [ -z "$S_CLIFF" ]; then
    append_result "$step" "R1,U7,P1" "$cmd_str" 0 0 "" "retry cliff claim after cliff" "skipped: S_CLIFF missing" "false"
  elif check_fee_budget "$step" "R1,U7,P1" "$cmd_str"; then
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    if ! wait_until_claimable "$S_CLIFF" "$log_f"; then
      t1=$(now_s); secs=$((t1 - t0))
      append_result "$step" "R1,U7,P1" "$cmd_str" 124 "$secs" "" \
        "S_CLIFF becomes claimable after cliff and retry succeeds" \
        "timeout waiting for S_CLIFF cliff (${STEP_TIMEOUT}s)" "false"
    else
      bal_before=$(read_native_balance "$BENEFICIARY")
      run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
        claim "$S_CLIFF" --as-account "$BENEFICIARY" --yes
      rc=$?
      t1=$(now_s); secs=$((t1 - t0))
      bal_after=$(read_native_balance "$BENEFICIARY")
      tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f"); claimed=$(parse_claimed_amount "$log_f")
      pass_val="false"
      if [ "$rc" -eq 0 ] && [ -n "$tx" ] && [ -n "$claimed" ] && [ "$claimed" != "0" ]; then
        update_chain_ts_from_log "$log_f"
        add_fee_paid "$bal_before" "$bal_after" 0 "$claimed"; fee_paid="$LAST_FEE_PAID"
        saddr=$(read_schedule_addr "$S_CLIFF")
        record_tx "$step" "$blk" "$tx" "Claimed ${claimed}" "$saddr"
        pass_val="true"
        got="retried claim succeeded: claimed=${claimed} block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
      else
        [ -n "$tx" ] && add_fee_paid "$bal_before" "$bal_after" 0 "${claimed:-0}"
        got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
      fi
      append_result "$step" "R1,U7,P1" "$cmd_str" "$rc" "$secs" "$tx" \
        "retried claim on S_CLIFF succeeds after cliff (> 0)" "$got" "$pass_val"
    fi
  fi
fi

# ===========================================================================
# STEP 6: Concurrency — two independent claims launched simultaneously [R3]
# ===========================================================================
if step_selected "concurrency_claims" "concurrency"; then
  step="concurrency_claims"
  log_f="$OUT/logs/${step}.log"
  log_a="$OUT/tmp/conc-a.log"
  log_b="$OUT/tmp/conc-b.log"
  # Use separate --names files so the two concurrent processes never race on ctx.save()
  names_a="$OUT/vesting-names-conc-a.json"
  names_b="$OUT/vesting-names-conc-b.json"
  cmd_a_str=$(format_cmd "$VESTING_BIN" --profile lez-testnet --wallet "$LEE_WALLET_HOME_DIR" --lez-map "$LEZ_MAP" --names "$names_a" --state "$JSON_STATE" claim "$S_BATCH_0" --as-account "$BENEFICIARY" --yes)
  cmd_b_str=$(format_cmd "$VESTING_BIN" --profile lez-testnet --wallet "$LEE_WALLET_HOME_DIR" --lez-map "$LEZ_MAP" --names "$names_b" --state "$JSON_STATE" claim "$S_BATCH_1" --as-account "$THIRD" --yes)
  cmd_str="${cmd_a_str} & ${cmd_b_str} & wait"

  if [ -z "$S_BATCH_0" ] || [ -z "$S_BATCH_1" ]; then
    append_result "$step" "R3" "$cmd_str" 0 0 "" \
      "two concurrent independent claims succeed cleanly" \
      "skipped: S_BATCH_0 or S_BATCH_1 missing" "false"
  elif check_fee_budget "$step" "R3" "$cmd_str"; then
    bal_a_before=$(read_native_balance "$BENEFICIARY")
    bal_b_before=$(read_native_balance "$THIRD")
    read_show_to_file "$S_BATCH_0" "$OUT/tmp/conc-a.before.show"
    read_show_to_file "$S_BATCH_1" "$OUT/tmp/conc-b.before.show"
    : > "$log_a"
    : > "$log_b"
    t0=$(now_s)

    run_with_timeout "$STEP_TIMEOUT" "$log_a" \
      "$VESTING_BIN" --profile lez-testnet --wallet "$LEE_WALLET_HOME_DIR" \
      --lez-map "$LEZ_MAP" --names "$names_a" --state "$JSON_STATE" \
      claim "$S_BATCH_0" --as-account "$BENEFICIARY" --yes &
    pid_a=$!

    run_with_timeout "$STEP_TIMEOUT" "$log_b" \
      "$VESTING_BIN" --profile lez-testnet --wallet "$LEE_WALLET_HOME_DIR" \
      --lez-map "$LEZ_MAP" --names "$names_b" --state "$JSON_STATE" \
      claim "$S_BATCH_1" --as-account "$THIRD" --yes &
    pid_b=$!

    wait "$pid_a"; rc_a=$?
    wait "$pid_b"; rc_b=$?
    t1=$(now_s); secs=$((t1 - t0))

    bal_a_after=$(read_native_balance "$BENEFICIARY")
    bal_b_after=$(read_native_balance "$THIRD")
    read_show_to_file "$S_BATCH_0" "$OUT/tmp/conc-a.after.show"
    read_show_to_file "$S_BATCH_1" "$OUT/tmp/conc-b.after.show"

    {
      printf "# step: %s\n# cmd_a: %s (exit=%d)\n# cmd_b: %s (exit=%d)\n" \
        "$step" "$cmd_a_str" "$rc_a" "$cmd_b_str" "$rc_b"
      printf "# balance BENEFICIARY: %s -> %s\n" "${bal_a_before:-?}" "${bal_a_after:-?}"
      printf "# balance THIRD: %s -> %s\n\n" "${bal_b_before:-?}" "${bal_b_after:-?}"
      printf "=== CLAIM A (schedule %s, BENEFICIARY) ===\n" "$S_BATCH_0"; cat "$log_a"
      printf "\n=== CLAIM B (schedule %s, THIRD) ===\n" "$S_BATCH_1"; cat "$log_b"
      printf "\n=== SHOW A AFTER ===\n"; cat "$OUT/tmp/conc-a.after.show"
      printf "\n=== SHOW B AFTER ===\n"; cat "$OUT/tmp/conc-b.after.show"
    } > "$log_f"

    tx_a=$(parse_tx_hash "$log_a"); blk_a=$(parse_tx_block "$log_a"); cl_a=$(parse_claimed_amount "$log_a")
    tx_b=$(parse_tx_hash "$log_b"); blk_b=$(parse_tx_block "$log_b"); cl_b=$(parse_claimed_amount "$log_b")
    show_cl_a=$(grep -oE '^claimed: [0-9]+' "$OUT/tmp/conc-a.after.show" | awk '{print $2}')
    show_cl_b=$(grep -oE '^claimed: [0-9]+' "$OUT/tmp/conc-b.after.show" | awk '{print $2}')

    fee_a=""; fee_b=""
    if [ -n "$tx_a" ]; then
      add_fee_paid "$bal_a_before" "$bal_a_after" 0 "${cl_a:-0}"; fee_a="$LAST_FEE_PAID"
    fi
    if [ -n "$tx_b" ]; then
      add_fee_paid "$bal_b_before" "$bal_b_after" 0 "${cl_b:-0}"; fee_b="$LAST_FEE_PAID"
    fi
    if [ -n "$tx_a" ]; then
      saddr_a=$(read_schedule_addr "$S_BATCH_0")
      record_tx "concurrency_claim_a" "$blk_a" "$tx_a" "Claimed ${cl_a:-0}" "$saddr_a"
      update_chain_ts_from_log "$log_a"
    fi
    if [ -n "$tx_b" ]; then
      saddr_b=$(read_schedule_addr "$S_BATCH_1")
      record_tx "concurrency_claim_b" "$blk_b" "$tx_b" "Claimed ${cl_b:-0}" "$saddr_b"
      update_chain_ts_from_log "$log_b"
    fi

    rc=0; [ "$rc_a" -eq 0 ] || rc=$rc_a; [ "$rc_b" -eq 0 ] || rc=$rc_b
    if [ -n "$tx_a" ] && [ -n "$tx_b" ]; then
      tx_pair="${tx_a},${tx_b}"
    else
      tx_pair="${tx_a}${tx_b}"
    fi
    pass_val="false"
    if [ "$rc_a" -eq 0 ] && [ "$rc_b" -eq 0 ] \
       && [ -n "$tx_a" ] && [ -n "$tx_b" ] \
       && [ -n "$cl_a" ] && [ "$cl_a" != "0" ] \
       && [ -n "$cl_b" ] && [ "$cl_b" != "0" ] \
       && [ "$show_cl_a" = "$cl_a" ] && [ "$show_cl_b" = "$cl_b" ]; then
      pass_val="true"
    fi
    same_blk="no"
    [ -n "$blk_a" ] && [ "$blk_a" = "$blk_b" ] && same_blk="yes"
    got="A(sched=${S_BATCH_0} claimed=${cl_a:-?} block=${blk_a:-?} bal=${bal_a_before:-?}->${bal_a_after:-?} fee=${fee_a:-?}); B(sched=${S_BATCH_1} claimed=${cl_b:-?} block=${blk_b:-?} bal=${bal_b_before:-?}->${bal_b_after:-?} fee=${fee_b:-?}); same_block=${same_blk}"
    append_result "$step" "R3" "$cmd_str" "$rc" "$secs" "$tx_pair" \
      "both concurrent claims succeed with independent state and balances" "$got" "$pass_val"
  fi
fi

# ===========================================================================
# STEP 7: Transfer beneficiary, then new beneficiary claims [F4]
# ===========================================================================
if step_selected "transfer_beneficiary" "transfer"; then
  step="transfer_beneficiary"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" transfer "$S_TRANSF" "$THIRD" --as-account "$BENEFICIARY")
  if [ -z "$S_TRANSF" ]; then
    append_result "$step" "F4" "$cmd_str" 0 0 "" "transfer beneficiary to THIRD" "skipped: S_TRANSF missing" "false"
  elif check_fee_budget "$step" "F4" "$cmd_str"; then
    bal_before=$(read_native_balance "$BENEFICIARY")
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      transfer "$S_TRANSF" "$THIRD" --as-account "$BENEFICIARY"
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_after=$(read_native_balance "$BENEFICIARY")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && grep -q "^beneficiary of schedule ${S_TRANSF} is now" "$log_f"; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_before" "$bal_after" 0 0; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_TRANSF")
      record_tx "$step" "$blk" "$tx" "BeneficiaryTransferred" "$saddr"
      pass_val="true"
      got="transferred S_TRANSF(${S_TRANSF}) to THIRD block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_before" "$bal_after" 0 0
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "F4" "$cmd_str" "$rc" "$secs" "$tx" \
      "transfer beneficiary on S_TRANSF to THIRD" "$got" "$pass_val"
  fi
fi

if step_selected "claim_after_transfer" "transfer"; then
  step="claim_after_transfer"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" claim "$S_TRANSF" --as-account "$THIRD" --yes)
  if [ -z "$S_TRANSF" ]; then
    append_result "$step" "F4" "$cmd_str" 0 0 "" "new beneficiary THIRD claims" "skipped: S_TRANSF missing" "false"
  elif check_fee_budget "$step" "F4" "$cmd_str"; then
    bal_before=$(read_native_balance "$THIRD")
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      claim "$S_TRANSF" --as-account "$THIRD" --yes
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_after=$(read_native_balance "$THIRD")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f"); claimed=$(parse_claimed_amount "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && [ -n "$claimed" ] && [ "$claimed" != "0" ]; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_before" "$bal_after" 0 "$claimed"; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_TRANSF")
      record_tx "$step" "$blk" "$tx" "Claimed ${claimed}" "$saddr"
      pass_val="true"
      got="new beneficiary THIRD claimed=${claimed} block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_before" "$bal_after" 0 "${claimed:-0}"
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "F4" "$cmd_str" "$rc" "$secs" "$tx" \
      "new beneficiary THIRD claims vested tokens on S_TRANSF (> 0)" "$got" "$pass_val"
  fi
fi

# ===========================================================================
# STEP 8: Make irrevocable, cancel cancelable (+ claim vested), separate cancel authority [F3 R2 Soft1]
# ===========================================================================
if step_selected "make_irrevocable" "cancel"; then
  step="make_irrevocable"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" make-irrevocable "$S_MILESTONE" --as-account "$CREATOR")
  if [ -z "$S_MILESTONE" ]; then
    append_result "$step" "F3" "$cmd_str" 0 0 "" "make S_MILESTONE irrevocable" "skipped: S_MILESTONE missing" "false"
  elif check_fee_budget "$step" "F3" "$cmd_str"; then
    bal_before=$(read_native_balance "$CREATOR")
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      make-irrevocable "$S_MILESTONE" --as-account "$CREATOR"
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_after=$(read_native_balance "$CREATOR")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && grep -q "^schedule ${S_MILESTONE} is now irrevocable" "$log_f"; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_before" "$bal_after" 0 0; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_MILESTONE")
      record_tx "$step" "$blk" "$tx" "MadeIrrevocable" "$saddr"
      pass_val="true"
      got="schedule ${S_MILESTONE} irrevocable block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_before" "$bal_after" 0 0
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "F3" "$cmd_str" "$rc" "$secs" "$tx" \
      "convert S_MILESTONE to irrevocable" "$got" "$pass_val"
  fi
fi

if step_selected "cancel_after_irrevocable" "cancel"; then
  run_refusal_step "cancel_after_irrevocable" "F3,R2" "$S_MILESTONE" "exact_claimable" \
    "code 14" \
    "cancel of now-irrevocable S_MILESTONE fails (code 14), state unchanged" \
    cancel "$S_MILESTONE" --as-account "$CREATOR"
fi

if step_selected "cancel_cancelable" "cancel"; then
  step="cancel_cancelable"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" cancel "$S_CLIFF" --as-account "$CREATOR")
  if [ -z "$S_CLIFF" ]; then
    append_result "$step" "F3,R2" "$cmd_str" 0 0 "" "cancel S_CLIFF" "skipped: S_CLIFF missing" "false"
  elif check_fee_budget "$step" "F3,R2" "$cmd_str"; then
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    # Ensure fresh vested balance accrued since Step 5 so post-cancel claim is non-zero
    wait_until_claimable "$S_CLIFF" "$log_f" >/dev/null 2>&1 || true
    bal_before=$(read_native_balance "$CREATOR")
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      cancel "$S_CLIFF" --as-account "$CREATOR"
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_after=$(read_native_balance "$CREATOR")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f")
    refund=$(parse_refunded_amount "$log_f")
    remains=$(parse_remains_claimable "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && [ -n "$refund" ] && [ "$refund" != "0" ]; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_before" "$bal_after" 0 "$refund"; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_CLIFF")
      record_tx "$step" "$blk" "$tx" "Cancelled ${refund}" "$saddr"
      pass_val="true"
      got="cancelled S_CLIFF refund=${refund} remains_claimable=${remains:-?} block=${blk} creator_bal=${bal_before:-?}->${bal_after:-?} fee=${fee_paid:-?}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_before" "$bal_after" 0 "${refund:-0}"
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "F3,R2" "$cmd_str" "$rc" "$secs" "$tx" \
      "cancel S_CLIFF: unvested refunded to creator, vested remains claimable" "$got" "$pass_val"
  fi
fi

if step_selected "claim_after_cancel" "cancel"; then
  step="claim_after_cancel"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" claim "$S_CLIFF" --as-account "$BENEFICIARY" --yes)
  if [ -z "$S_CLIFF" ]; then
    append_result "$step" "F3,R2" "$cmd_str" 0 0 "" "claim vested after cancel" "skipped: S_CLIFF missing" "false"
  elif check_fee_budget "$step" "F3,R2" "$cmd_str"; then
    bal_before=$(read_native_balance "$BENEFICIARY")
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      claim "$S_CLIFF" --as-account "$BENEFICIARY" --yes
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_after=$(read_native_balance "$BENEFICIARY")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f"); claimed=$(parse_claimed_amount "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && [ -n "$claimed" ] && [ "$claimed" != "0" ]; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_before" "$bal_after" 0 "$claimed"; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_CLIFF")
      record_tx "$step" "$blk" "$tx" "Claimed ${claimed}" "$saddr"
      pass_val="true"
      got="claimed vested remainder after cancel: claimed=${claimed} block=${blk} fee=${fee_paid:-?} total_fees=${FEES_PAID_TOTAL}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_before" "$bal_after" 0 "${claimed:-0}"
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "F3,R2" "$cmd_str" "$rc" "$secs" "$tx" \
      "beneficiary claims vested-at-cancel tokens after cancellation (> 0)" "$got" "$pass_val"
  fi
fi

if step_selected "cancel_wrong_authority" "cancel"; then
  run_refusal_step "cancel_wrong_authority" "Soft1" "$S_CANCEL_AUTH" "persistent" \
    "code 11" \
    "creator cannot cancel schedule with separate cancel authority THIRD (code 11), state unchanged" \
    cancel "$S_CANCEL_AUTH" --as-account "$CREATOR"
fi

if step_selected "cancel_separate_authority" "cancel"; then
  step="cancel_separate_authority"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" cancel "$S_CANCEL_AUTH" --as-account "$THIRD")
  if [ -z "$S_CANCEL_AUTH" ]; then
    append_result "$step" "Soft1" "$cmd_str" 0 0 "" "cancel by separate authority THIRD" "skipped: S_CANCEL_AUTH missing" "false"
  elif check_fee_budget "$step" "Soft1" "$cmd_str"; then
    bal_third_before=$(read_native_balance "$THIRD")
    bal_cre_before=$(read_native_balance "$CREATOR")
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    run_with_timeout "$STEP_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      cancel "$S_CANCEL_AUTH" --as-account "$THIRD"
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_third_after=$(read_native_balance "$THIRD")
    bal_cre_after=$(read_native_balance "$CREATOR")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f"); refund=$(parse_refunded_amount "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && grep -q "^cancelled schedule ${S_CANCEL_AUTH}" "$log_f"; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_third_before" "$bal_third_after" 0 0; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_CANCEL_AUTH")
      record_tx "$step" "$blk" "$tx" "Cancelled ${refund:-0}" "$saddr"
      pass_val="true"
      got="THIRD cancelled S_CANCEL_AUTH refund=${refund:-?} creator_bal=${bal_cre_before:-?}->${bal_cre_after:-?} block=${blk} fee=${fee_paid:-?}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_third_before" "$bal_third_after" 0 0
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "Soft1" "$cmd_str" "$rc" "$secs" "$tx" \
      "separate cancel authority THIRD cancels S_CANCEL_AUTH and refunds creator" "$got" "$pass_val"
  fi
fi

# ===========================================================================
# STEP 5c (LAST send): Real-proof private claim (optional WITH_PRIVATE=1) [F2 PR1]
# ===========================================================================
if step_selected "claim_private" "claims_private"; then
  step="claim_private"
  log_f="$OUT/logs/${step}.log"
  cmd_str=$(format_cmd "${VEST_BASE_ARGS[@]}" claim "$S_LINEAR" --to-private "$PRIVATE_DEST" --as-account "$BENEFICIARY" --yes)
  if [ "$WITH_PRIVATE" != "1" ]; then
    printf "SKIPPED: WITH_PRIVATE is not 1 (set WITH_PRIVATE=1 to run real-proof private claim)\n" > "$log_f"
    append_result "$step" "F2,PR1" "$cmd_str" 0 0 "" \
      "real-proof private claim to PRIVATE_DEST" \
      "skipped (set WITH_PRIVATE=1 to run)" "null"
  elif [ -z "$S_LINEAR" ]; then
    append_result "$step" "F2,PR1" "$cmd_str" 0 0 "" \
      "real-proof private claim to PRIVATE_DEST" "skipped: S_LINEAR missing" "false"
  elif check_fee_budget "$step" "F2,PR1" "$cmd_str"; then
    t0=$(now_s)
    printf "# step: %s\n# cmd: %s\n\n" "$step" "$cmd_str" > "$log_f"
    wait_until_claimable "$S_LINEAR" "$log_f" >/dev/null 2>&1 || true
    bal_ben_before=$(read_native_balance "$BENEFICIARY")
    bal_priv_before=$(read_native_balance "$PRIVATE_DEST")
    run_with_timeout "$PRIVATE_TIMEOUT" "$log_f" "${VEST_BASE_ARGS[@]}" \
      claim "$S_LINEAR" --to-private "$PRIVATE_DEST" --as-account "$BENEFICIARY" --yes
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    bal_ben_after=$(read_native_balance "$BENEFICIARY")
    bal_priv_after=$(read_native_balance "$PRIVATE_DEST")
    tx=$(parse_tx_hash "$log_f"); blk=$(parse_tx_block "$log_f"); claimed=$(parse_claimed_amount "$log_f")
    pass_val="false"
    if [ "$rc" -eq 0 ] && [ -n "$tx" ] && [ -n "$claimed" ] && [ "$claimed" != "0" ] \
       && grep -q "Privacy disclosure" "$log_f" \
       && grep -q "(private)" "$log_f"; then
      update_chain_ts_from_log "$log_f"
      add_fee_paid "$bal_ben_before" "$bal_ben_after" 0 0; fee_paid="$LAST_FEE_PAID"
      saddr=$(read_schedule_addr "$S_LINEAR")
      record_tx "$step" "$blk" "$tx" "Claimed ${claimed} to_private" "$saddr"
      pass_val="true"
      got="private claim succeeded: claimed=${claimed} block=${blk} priv_bal=${bal_priv_before:-?}->${bal_priv_after:-?} fee=${fee_paid:-?} secs=${secs}"
    else
      [ -n "$tx" ] && add_fee_paid "$bal_ben_before" "$bal_ben_after" 0 0
      got=$(tail -n 3 "$log_f" 2>/dev/null | tr '\n' ' ' | sed 's/  */ /g;s/ $//')
    fi
    append_result "$step" "F2,PR1" "$cmd_str" "$rc" "$secs" "$tx" \
      "real-proof private claim to PRIVATE_DEST with privacy disclosure" "$got" "$pass_val"
  fi
fi

# ===========================================================================
# STEP 9: Events read-back [F6] (rerunnable later via `--only events`)
# Note: `vesting` CLI has no `events` subcommand (cli/src/args.rs:119-289) and
# LEZ v0.4.1 sequencer RPC serves no events (docs/EVENTS.md:18-20). When
# INDEXER_URL is set (pointing to LEZ v0.4.1 indexer_service), we query
# `getEvents` directly for every tx in $OUT/txs.tsv and decode the Borsh
# VestingEvent payloads for Ag79c...; otherwise we record "not yet finalized".
# ===========================================================================
if step_selected "events" "events"; then
  step="events"
  log_f="$OUT/logs/${step}.log"
  t0=$(now_s)
  tx_count=$(python3 - "$TXS_TSV" <<'PY'
import sys
n = 0
with open(sys.argv[1], "r", encoding="utf-8") as f:
    for line in f:
        s = line.strip()
        if s and not s.startswith("#"):
            n += 1
print(n)
PY
)

  if [ "$tx_count" -eq 0 ]; then
    printf "# No transactions recorded in %s yet.\n" "$TXS_TSV" > "$log_f"
    t1=$(now_s); secs=$((t1 - t0))
    append_result "$step" "F6" "events (no recorded txs)" 0 "$secs" "" \
      "read back Vest events for every recorded tx" \
      "not yet finalized (no recorded transactions in $TXS_TSV)" "null"
  elif [ -z "$INDEXER_URL" ]; then
    {
      printf "# Events read-back (F6) — %s\n" "$(date -u +%FT%TZ)"
      printf "# Note: vesting CLI has no events subcommand (cli/src/args.rs:119-289) and\n"
      printf "# https://testnet.lez.logos.co serves no program events (docs/EVENTS.md:18-20).\n"
      printf "# Events are served by LEZ v0.4.1 indexer_service (getEvents) once Bedrock finalizes\n"
      printf "# each block (can lag by hours). Recorded transactions (%s):\n\n" "$tx_count"
      cat "$TXS_TSV"
      printf "\n# Rerun later once an indexer_service is synced:\n"
      printf "#   INDEXER_URL=http://127.0.0.1:8779 bash scripts/live-round.sh --only events\n"
    } > "$log_f"
    t1=$(now_s); secs=$((t1 - t0))
    append_result "$step" "F6" "events (INDEXER_URL unset; CLI has no events subcommand)" 0 "$secs" "" \
      "read back Vest events for every recorded tx" \
      "not yet finalized (${tx_count} txs recorded; no CLI events subcommand — set INDEXER_URL and rerun with --only events)" \
      "null"
  else
    cmd_str="getEvents @ ${INDEXER_URL} (program=${CURRENT_VEST_PROGRAM}, txs=${TXS_TSV})"
    ev_summary=$(python3 - "$INDEXER_URL" "$TXS_TSV" "$CURRENT_VEST_PROGRAM" "$log_f" <<'PY'
import base64, datetime, hashlib, json, struct, sys, urllib.request

url, txs_path, vest_prog, log_path = sys.argv[1:5]
VARIANTS = ["Created", "Claimed", "Cancelled", "MilestoneSignalled",
            "BeneficiaryTransferred", "MadeIrrevocable"]
SELECTORS = {hashlib.sha256(f"vesting::{v}".encode()).hexdigest()[:16]: v for v in VARIANTS}
B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"

def b58(b):
    n = int.from_bytes(b, "big")
    s = ""
    while n:
        n, r = divmod(n, 58)
        s = B58[r] + s
    return "1" * (len(b) - len(b.lstrip(b"\0"))) + s

_rid = 0
def rpc(method, *params):
    global _rid
    _rid += 1
    body = {"jsonrpc": "2.0", "id": _rid, "method": method, "params": list(params)}
    req = urllib.request.Request(url, json.dumps(body).encode(), {"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=30) as r:
        resp = json.load(r)
    if "error" in resp:
        raise RuntimeError(str(resp["error"]))
    return resp.get("result")

class Reader:
    def __init__(self, b):
        self.b, self.i = b, 0
    def take(self, n):
        v = self.b[self.i:self.i + n]
        self.i += n
        return v
    def u8(self): return self.take(1)[0]
    def u16(self): return struct.unpack("<H", self.take(2))[0]
    def u32(self): return struct.unpack("<I", self.take(4))[0]
    def u64(self): return struct.unpack("<Q", self.take(8))[0]
    def u128(self): return int.from_bytes(self.take(16), "little")
    def acc(self): return b58(self.take(32))

def decode_event(data):
    r = Reader(data)
    out = {"schedule": r.acc()}
    tag = r.u8()
    kind = VARIANTS[tag] if tag < len(VARIANTS) else f"?{tag}"
    out["kind"] = kind
    if kind == "Created":
        out.update(creator=r.acc(), beneficiary=r.acc(), token=r.acc(), total=r.u128())
        k = r.u8()
        if k == 0:
            out["schedule_kind"] = {"type": "CliffLinear", "start": r.u64(), "cliff": r.u64(), "end": r.u64()}
        elif k == 1:
            out["schedule_kind"] = {"type": "Linear", "start": r.u64(), "end": r.u64()}
        else:
            n = r.u32()
            out["schedule_kind"] = {"type": "Milestone", "tranches": [r.u128() for _ in range(n)]}
        out.update(cancelable=bool(r.u8()), transferable=bool(r.u8()),
                   cancel_authority=r.acc(), milestone_authority=r.acc())
    elif kind == "Claimed":
        out.update(amount=r.u128(), to_private=bool(r.u8()), claimed_total=r.u128())
    elif kind == "Cancelled":
        out.update(vested_at_cancel=r.u128(), refund=r.u128())
    elif kind == "MilestoneSignalled":
        out.update(index=r.u16(), amount=r.u128())
    elif kind == "BeneficiaryTransferred":
        out.update(old=r.acc(), new=r.acc())
    out["at"] = r.u64()
    if r.i != len(data):
        out["trailing_bytes"] = len(data) - r.i
    return out

out_lines = [f"# Events read-back for {vest_prog} via {url} at {datetime.datetime.now(datetime.timezone.utc).isoformat()}"]
try:
    status = rpc("getStatus")
    tip = rpc("getLastFinalizedBlockId")
    out_lines.append(f"# getStatus: {json.dumps(status)}")
    out_lines.append(f"# getLastFinalizedBlockId: {tip}")
except Exception as e:
    out_lines.append(f"# indexer unreachable: {e}")
    with open(log_path, "w", encoding="utf-8") as f:
        f.write("\n".join(out_lines) + "\n")
    print(f"PENDING|not yet finalized (indexer {url} unreachable: {str(e)[:120]})")
    sys.exit(0)

found = pending = failed = total = 0
with open(txs_path, "r", encoding="utf-8") as f:
    for line in f:
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split("\t")
        if len(parts) < 4:
            continue
        step_name, blk_s, txh, exp = parts[0], parts[1], parts[2], parts[3]
        blk = int(blk_s) if blk_s.isdigit() else 0
        total += 1
        res = None
        err = None
        try:
            res = rpc("getEvents", {"tx_hash": txh})
        except Exception as e:
            err = str(e)
        vest = [e for e in (res or []) if e.get("program_account_id") == vest_prog]
        if vest:
            decoded_list = []
            problems = []
            for ev in vest:
                d = decode_event(base64.b64decode(ev["data"]))
                sel = ev.get("selector", "")
                if SELECTORS.get(sel) != d.get("kind"):
                    problems.append(f"selector {sel} != {d.get('kind')}")
                if d.get("trailing_bytes"):
                    problems.append(f"trailing_bytes={d['trailing_bytes']}")
                decoded_list.append(d)
            exp_toks = exp.split()
            exp_kind = exp_toks[0] if exp_toks else ""
            if exp_kind == "Created*3":
                if len(decoded_list) != 3 or any(d["kind"] != "Created" for d in decoded_list):
                    problems.append(f"expected 3 Created events, got {len(decoded_list)}")
            elif exp_kind and decoded_list[0]["kind"] != exp_kind:
                problems.append(f"kind {decoded_list[0]['kind']} != {exp_kind}")
            if "to_private" in exp_toks and not decoded_list[0].get("to_private"):
                problems.append("to_private=false")
            if problems:
                failed += 1
                out_lines.append(f"MISMATCH {step_name} block={blk} tx={txh} problems={problems} decoded={json.dumps(decoded_list)}")
            else:
                found += 1
                out_lines.append(f"FOUND    {step_name} block={blk} tx={txh} decoded={json.dumps(decoded_list)}")
        elif tip is None or (blk > 0 and blk > int(tip)):
            pending += 1
            out_lines.append(f"PENDING  {step_name} block={blk} tx={txh} (not yet finalized; indexer tip={tip})")
        else:
            failed += 1
            out_lines.append(f"MISSING  {step_name} block={blk} tx={txh} (block <= tip {tip}; err={err})")

out_lines.append(f"\n# totals: total={total} found={found} pending={pending} failed={failed} tip={tip}")
with open(log_path, "w", encoding="utf-8") as f:
    f.write("\n".join(out_lines) + "\n")

if failed > 0:
    print(f"FAIL|{found}/{total} found, {pending} pending, {failed} failed/missing (indexer tip={tip})")
elif pending > 0:
    print(f"PENDING|not yet finalized ({found}/{total} found, {pending} pending; indexer tip={tip})")
else:
    print(f"PASS|verified {found}/{total} events on {vest_prog} (indexer tip={tip})")
PY
)
    rc=$?
    t1=$(now_s); secs=$((t1 - t0))
    ev_verdict=$(printf "%s" "$ev_summary" | cut -d'|' -f1)
    ev_msg=$(printf "%s" "$ev_summary" | cut -d'|' -f2-)
    case "$ev_verdict" in
      PASS)    pass_val="true" ;;
      PENDING) pass_val="null" ;;
      *)       pass_val="false" ;;
    esac
    append_result "$step" "F6" "$cmd_str" "$rc" "$secs" "" \
      "every recorded tx emits matching VestingEvent on Ag79c..." "$ev_msg" "$pass_val"
  fi
fi

# ===========================================================================
# STEP 10: Generate final $OUT/SUMMARY.md (always refreshed at end of run)
# ===========================================================================
write_summary() {
  local t0 t1 secs
  t0=$(now_s)
  python3 - "$RESULTS_JSONL" "$TXS_TSV" "$SUMMARY_MD" "$FEES_PAID_TOTAL" "$MAX_FEE_TOTAL" "$CURRENT_VEST_PROGRAM" "$OFFICIAL_TOKEN_PROGRAM" <<'PY'
import datetime, json, os, sys

jsonl_path, txs_path, md_path, fees_paid, max_fee, vest_prog, tok_prog = sys.argv[1:8]

latest = {}
order = []
if os.path.exists(jsonl_path):
    with open(jsonl_path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                rec = json.loads(line)
            except Exception:
                continue
            step = rec.get("step", "")
            if step == "summary":
                continue
            if step not in latest:
                order.append(step)
            latest[step] = rec

# Group by requirement ID (preserving logical RFP order)
req_order = ["F1", "F2", "F3", "F4", "F5", "F6", "U3", "U4", "U7", "R1", "R2", "R3", "R4", "P1", "P2", "S1", "PR1", "PR3", "Soft1", "Soft2"]
by_req = {}
for step in order:
    rec = latest[step]
    reqs = [r.strip() for r in str(rec.get("requirement", "")).split(",") if r.strip()]
    for r in reqs:
        by_req.setdefault(r, []).append(rec)
        if r not in req_order:
            req_order.append(r)

def req_verdict(recs):
    if any(r.get("pass") is False for r in recs):
        return "FAIL"
    if all(r.get("pass") is True for r in recs):
        return "PASS"
    if any("not yet finalized" in str(r.get("got", "")) for r in recs):
        return "PENDING (not yet finalized)"
    if any(r.get("pass") is True for r in recs):
        return "PARTIAL (optional steps skipped)"
    return "SKIPPED"

lines = []
lines.append(f"# Vest Live-Evidence Round Summary")
lines.append("")
lines.append(f"- **Generated (UTC):** {datetime.datetime.now(datetime.timezone.utc).strftime('%Y-%m-%d %H:%M:%SZ')}")
lines.append(f"- **Network profile:** `lez-testnet` (`https://testnet.lez.logos.co`)")
lines.append(f"- **Vest program:** `{vest_prog}`")
lines.append(f"- **Token program:** `{tok_prog}`")
lines.append(f"- **Cumulative fees paid:** `{fees_paid}` / `MAX_FEE_TOTAL={max_fee}` native LEZ")
lines.append("")
lines.append("## Requirement Summary")
lines.append("")
lines.append("| Requirement | Steps | Verdict |")
lines.append("|---|---|---|")
for req in req_order:
    recs = by_req.get(req)
    if not recs:
        continue
    steps_s = ", ".join(f"`{r['step']}`" for r in recs)
    lines.append(f"| **{req}** | {steps_s} | **{req_verdict(recs)}** |")

lines.append("")
lines.append("## Step-by-Step Results (latest run per step)")
lines.append("")
lines.append("| Step | Req | Exit | Secs | Tx | Result | Verdict |")
lines.append("|---|---|---:|---:|---|---|---|")
for step in order:
    r = latest[step]
    p = r.get("pass")
    v = "PASS" if p is True else ("FAIL" if p is False else "PENDING/SKIP")
    tx = r.get("tx", "")
    tx_short = (tx[:12] + "…") if len(tx) > 16 and "," not in tx else tx
    got = str(r.get("got", "")).replace("|", "\\|")
    lines.append(f"| `{step}` | {r.get('requirement','')} | {r.get('exit','')} | {r.get('seconds','')} | `{tx_short}` | {got} | **{v}** |")

if os.path.exists(txs_path):
    tx_rows = []
    with open(txs_path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            tx_rows.append(line.split("\t"))
    if tx_rows:
        lines.append("")
        lines.append("## Recorded Transactions (for F6 event read-back)")
        lines.append("")
        lines.append("| Step | Block | Tx | Expected Event | Schedule Address |")
        lines.append("|---|---:|---|---|---|")
        for row in tx_rows:
            row += [""] * (5 - len(row))
            lines.append(f"| `{row[0]}` | {row[1]} | `{row[2]}` | {row[3]} | `{row[4]}` |")

with open(md_path, "w", encoding="utf-8") as f:
    f.write("\n".join(lines) + "\n")
PY
  rc=$?
  t1=$(now_s); secs=$((t1 - t0))
  if step_selected "summary" "summary"; then
    local pv="false"
    [ "$rc" -eq 0 ] && [ -s "$SUMMARY_MD" ] && pv="true"
    append_result "summary" "S1" "write $SUMMARY_MD" "$rc" "$secs" "" \
      "generate $SUMMARY_MD requirement summary table" "wrote $SUMMARY_MD" "$pv"
  fi
}

write_summary

printf "\n== Live round finished. Results: %s | Summary: %s | Fees paid: %s / %s\n" \
  "$RESULTS_JSONL" "$SUMMARY_MD" "$FEES_PAID_TOTAL" "$MAX_FEE_TOTAL"
exit 0
