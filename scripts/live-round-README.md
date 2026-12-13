# Running `scripts/live-round.sh`

`scripts/live-round.sh` runs a dated live-evidence CLI round against the **current** Vest deployment on the official LEZ v0.4.1 testnet (`--profile lez-testnet`):

- **RPC:** `https://testnet.lez.logos.co`
- **Vest program:** `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`
- **Canonical token program:** `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y`

It is written for macOS bash 3.2+ (`set -u`, no `set -e`), puts no secrets on any command line, enforces a 10-minute per-step timeout, stops sending new transactions if cumulative fees pass `MAX_FEE_TOTAL`, records every step to `$OUT/results.jsonl` and `$OUT/logs/<step>.log`, and writes a requirement summary table to `$OUT/SUMMARY.md`.

---

## Prerequisites

1. Build the CLI with the `lez` feature:
   ```sh
   cargo build --release -p vesting-cli --features lez
   ```
2. `python3` in `PATH` (used for the process-group timeout watchdog, JSONL formatting, batch JSON generation, `u128` fee arithmetic, and Borsh event decoding).
3. A **throwaway test wallet** directory (`LEE_WALLET_HOME_DIR`) containing:
   - Three funded public accounts: `CREATOR`, `BENEFICIARY`, `THIRD`.
   - One private (shielded) account: `PRIVATE_DEST`.
   - Optional: for the token steps, a canonical token definition (`TOKEN_DEFINITION`) under `FWX7CE…` held by `CREATOR` (or by a separate wallet public account set in `TOKEN_HOLDING`). If you also want `dry_claim_public_token` to simulate with `action: applies`, initialize a holding of `TOKEN_DEFINITION` on `BENEFICIARY` beforehand (`vesting --profile lez-testnet --wallet "$LEE_WALLET_HOME_DIR" token-init --definition "$TOKEN_DEFINITION" --account "$BENEFICIARY"`).

---

## How to run

### 1. Inspect the plan without sending anything

```sh
bash scripts/live-round.sh --plan
```

You can also preview a subset:

```sh
bash scripts/live-round.sh --plan --only dry,create,events
```

### 2. Run a native public-only round

If the wallet is encrypted, pass the password via `LEE_WALLET_PASSWORD` (already in the environment) or a mode-600 file in `LEE_WALLET_PASSWORD_FILE` (read into `LEE_WALLET_PASSWORD` in memory; never echoed and never placed on argv). If the wallet is unencrypted, omit both.

```sh
export VESTING_BIN=./target/release/vesting
export LEE_WALLET_HOME_DIR=/path/to/test-wallet
export LEE_WALLET_PASSWORD_FILE=/path/to/test-wallet-password   # mode 600, if encrypted
export CREATOR=<public-addr-1>
export BENEFICIARY=<public-addr-2>
export THIRD=<public-addr-3>
export PRIVATE_DEST=<private-addr>
export OUT=./live-round-20261213
export MAX_FEE_TOTAL=25000000

bash scripts/live-round.sh
```

(Optionally `chmod +x scripts/live-round.sh` and invoke `./scripts/live-round.sh` directly.)

### 3. Run with optional token schedule and real-proof private claim

```sh
export TOKEN_DEFINITION=<canonical-token-def-on-FWX7CE>
export TOKEN_HOLDING=<optional-public-account-holding-token>   # omit if CREATOR holds it
export TOKEN_TOTAL=1000                                        # >= 100 base units recommended
export WITH_PRIVATE=1                                          # runs real-proof private claim LAST
export MAX_FEE_TOTAL=35000000

bash scripts/live-round.sh
```

> **Note on private-claim timing:** `WITH_PRIVATE=1` runs the real-proof private claim **last** among all sends (after all public operations have completed and been recorded) because local RISC Zero proving takes roughly 5–10 minutes on Apple Silicon (`docs/live/testnet-041-20261206.md`). If your machine needs more than 10 minutes for the private proof, raise `PRIVATE_TIMEOUT` (e.g. `PRIVATE_TIMEOUT=900`).

### 4. Rerun selected steps or groups (`--only`)

```sh
bash scripts/live-round.sh --only dry_batch_bisect_native
bash scripts/live-round.sh --only refusals,milestones
bash scripts/live-round.sh --only claim_private
```

Created schedule IDs, cumulative fees, and recorded transaction hashes are persisted in `$OUT/state.env` and `$OUT/txs.tsv`, so reruns reuse them and refresh `$OUT/SUMMARY.md` using the latest result per step.

Group names accepted by `--only`: `preflight`, `dry` (alias for `dry_create`, `dry_batch`, `dry_ops`), `dry_create`, `dry_batch`, `dry_ops`, `create`, `refusals`, `milestones`, `claims` (includes `claim_private`), `claims_private`, `concurrency`, `transfer`, `cancel` (or `cancel_irrevocable`), `events`, `summary` — plus any individual step ID shown by `--plan`.

---

## Environment variables

| Variable | Required | Default | Description |
|---|---|---|---|
| `VESTING_BIN` | Yes* | — | Path to the `vesting` binary compiled with `--features lez`. |
| `LEE_WALLET_HOME_DIR` | Yes* | — | LEZ wallet folder containing `wallet_config.json` and `storage.json`. Exported to the environment (used by `vesting wallet`, `cli/src/main.rs:387`) and passed to `--wallet`. |
| `LEE_WALLET_PASSWORD` | No | *(unset)* | Wallet password in the environment (`wallet::PASSWORD_ENV_VAR`, `sdk/src/lez.rs:310`). Never passed on argv, never echoed, never written to logs. |
| `LEE_WALLET_PASSWORD_FILE` | No | *(unset)* | Path to a mode-600 or mode-400 file containing the wallet password; loaded into `LEE_WALLET_PASSWORD` in memory without echoing. |
| `CREATOR` | Yes* | — | Public account of the wallet (base58 or 64-hex) that creates schedules and holds the creator role. |
| `BENEFICIARY` | Yes* | — | Public account of the wallet that acts as primary beneficiary. |
| `THIRD` | Yes* | — | Third public account of the wallet used as separate cancel authority, separate milestone authority, transfer recipient, non-beneficiary refusal caller, and second concurrent claimant. |
| `PRIVATE_DEST` | Yes* | — | Private (shielded) account of the wallet used for private-claim dry runs and the optional real-proof private claim. |
| `OUT` | Yes | — | Results directory (`results.jsonl`, `logs/<step>.log`, `txs.tsv`, `state.env`, `SUMMARY.md`, and isolated `--lez-map` / `--names` / `--state` files). |
| `MAX_FEE_TOTAL` | Yes* | — | Fee ceiling in native LEZ (integer). Before each live send, if cumulative fees paid exceed `MAX_FEE_TOTAL`, the script stops sending further transactions and records the stop. |
| `TOKEN_DEFINITION` | No | *(empty)* | Optional canonical token definition address on `FWX7CE…`. When unset, token dry runs, token batch bisection, and `create_token_linear` are cleanly recorded as skipped. |
| `TOKEN_HOLDING` | No | `$CREATOR` | Optional public account of the wallet holding `TOKEN_DEFINITION`. Because `vesting create` debits `--creator`'s holding (`sdk/src/lez.rs:1082-1097`) and a LEZ account holds at most one token definition, set this if `CREATOR` holds a different token. |
| `TOKEN_TOTAL` | No | `1000` | Token amount (in base units) escrowed by `create_token_linear`. Use at least `100` so tokens vest within the first minute after creation. |
| `WITH_PRIVATE` | No | `0` | Set to `1` to execute the real-proof private claim (`claim_private`, runs last). |
| `INDEXER_URL` | No | *(empty)* | Optional LEZ v0.4.1 `indexer_service` JSON-RPC URL (e.g. `http://127.0.0.1:8779`) for reading back F6 events via `getEvents`. |
| `STEP_TIMEOUT` | No | `600` | Per-step hard timeout in seconds (default 600s = 10 minutes). |
| `PRIVATE_TIMEOUT` | No | `$STEP_TIMEOUT` | Timeout in seconds specifically for `claim_private` (default 600s). |
| `CLIFF_LEAD_SECS` | No | `240` | Lead time in seconds for `S_CLIFF`'s cliff when created at the end of Step 2 (default 240s = 4 min). |

\* Not required for `--plan`, or for `--only events` / `--only summary` reruns (which only need `OUT` and optional `INDEXER_URL`).

---

## Expected cost in fees (**estimate**)

> **Disclaimer:** Every figure below is an **estimate** derived from the official LEZ v0.4.1 testnet dry-run table in `docs/COSTS.md` (`docs/COSTS.md:11-18`) and `docs/live/testnet-041-20261206.md` (`:72-86`), which were measured on the earlier pre-0.9.0 deployment (`H4BEP7…`) at base fee 8 before `(C, V)` `AssertTokenProgram` was added. Actual fees on `Ag79c…` depend on live base fees at head and add a small config-read overhead on token operations. Dry-run steps (Step 1) and refusal steps (Step 3) cost **0 LEZ** in fees.

### Per-transaction fee estimates (native LEZ base units)

| Phase / Operation | Count | Est. fee / tx | Est. subtotal | Paid by |
|---|---:|---:|---:|---|
| Step 1 dry runs & batch bisection | 11–17 | 0 | 0 | — |
| Step 2: native `create` (linear, cliff, milestone, irrevocable, transferable, cancel-auth, ms-auth) | 7 | ~709k–725k | ~5,000,000 | `CREATOR` |
| Step 2: native `create-batch` (3 schedules in 1 tx) | 1 | ~1,800k–2,000k | ~1,900,000 | `CREATOR` |
| Step 2 (optional): token `create` linear (unsponsored) | 0 or 1 | ~1,350k–1,450k | ~1,400,000 | `TOKEN_HOLDING` / `CREATOR` |
| Step 3: 6 refusals (pre-submission) | 6 | 0 | 0 | — |
| Step 4: `signal-milestone` (creator) + `claim` (beneficiary) + `signal-milestone` (`THIRD`) | 3 | ~610k / ~458k / ~610k | ~1,680,000 | `CREATOR`, `BENEFICIARY`, `THIRD` |
| Step 5: public `claim` (`S_LINEAR`, `S_CLIFF`) | 2 | ~466k | ~932,000 | `BENEFICIARY` |
| Step 6: concurrent `claim` (`S_BATCH_0`, `S_BATCH_1`) | 2 | ~466k | ~932,000 | `BENEFICIARY`, `THIRD` |
| Step 7: `transfer` (`BENEFICIARY`) + `claim` (`THIRD`) | 2 | ~628k / ~466k | ~1,095,000 | `BENEFICIARY`, `THIRD` |
| Step 8: `make-irrevocable` + `cancel` (`CREATOR`), `claim` (`BENEFICIARY`), `cancel` (`THIRD`) | 4 | ~607k / ~624k / ~466k / ~624k | ~2,320,000 | `CREATOR`, `BENEFICIARY`, `THIRD` |
| Step 5c (optional `WITH_PRIVATE=1`): real-proof private native `claim` | 0 or 1 | ~5,400k–6,000k | ~5,700,000 | `BENEFICIARY` |

### Estimated totals & recommended account funding

- **Native public-only round (20 live txs):**
  - Estimated fees: **~13.9M LEZ** (plus **2.3M LEZ** escrowed across the native schedules, part of which returns to `CREATOR` via cancellations and to `BENEFICIARY`/`THIRD` via claims).
  - Recommended `MAX_FEE_TOTAL`: `25000000`.
- **With optional token schedule (`TOKEN_DEFINITION` set, 21 live txs):**
  - Estimated fees: **~15.3M LEZ** (+ `TOKEN_TOTAL` base units of the token).
- **With optional real-proof private claim (`WITH_PRIVATE=1`, 21–22 live txs):**
  - Estimated fees: **~19.6M–21.5M LEZ**.
  - Recommended `MAX_FEE_TOTAL`: `35000000`.
- **Recommended starting native LEZ balances before running:**
  - `CREATOR`: **≥ 15,000,000 LEZ** (≥ 18,000,000 if also paying for `create_token_linear`).
  - `BENEFICIARY`: **≥ 10,000,000 LEZ** (note: `cli/src/main.rs:828-839` enforces the ~6.2M LEZ private fee-reserve check even during `dry_claim_private_native`, so `BENEFICIARY` should hold ≥ 7M LEZ even when `WITH_PRIVATE=0`, and ≥ 12M LEZ when `WITH_PRIVATE=1`).
  - `THIRD`: **≥ 5,000,000 LEZ**.

---

## Outputs in `$OUT`

- `$OUT/results.jsonl` — one JSON object per executed step with keys `step`, `requirement`, `command`, `exit`, `seconds`, `tx`, `expected`, `got`, `pass`.
- `$OUT/logs/<step>.log` — full command output (and before/after `show` snapshots for refusals, both background logs for concurrency, probe history for batch bisection, decoded events for F6).
- `$OUT/txs.tsv` — tab-separated record of every applied transaction (`step`, `block`, `tx`, `expected_event`, `schedule_addr`).
- `$OUT/state.env` — persisted schedule IDs (`S_LINEAR`, `S_CLIFF`, etc.), last chain timestamp, and `FEES_PAID_TOTAL` for `--only` reruns.
- `$OUT/SUMMARY.md` — requirement-level summary table (`requirement → steps → verdict`), per-step table, and recorded transactions table.

---

## Rerunning the events step (`--only events`)

On the official LEZ v0.4.1 testnet:

1. The `vesting` CLI has **no `events` subcommand** (`cli/src/args.rs:119-289`), and `https://testnet.lez.logos.co` (the sequencer RPC) does not serve program events (`docs/EVENTS.md:18-20`).
2. Events are served by LEZ v0.4.1's `indexer_service` (`getEvents`) only for **Bedrock-finalized** blocks, which can lag wall-clock time by several hours (~7 hours was observed in `docs/live/events-041-20261207.md:64-67`).

During the initial run (when `INDEXER_URL` is unset or the round's blocks are not yet finalized), Step 9 records `"not yet finalized"` instead of failing.

Once Bedrock finalizes the round's blocks and you have `indexer_service` running against a Logos Blockchain node (see `tools/indexer/run-indexer.sh` and `docs/live/events-041-20261207.md:73-88`), rerun **only** the events step (no wallet password or wallet vars needed):

```sh
OUT=./live-round-20261213 \
INDEXER_URL=http://127.0.0.1:8779 \
bash scripts/live-round.sh --only events
```

This queries `getLastFinalizedBlockId` and `getEvents` (`{"tx_hash": ...}`) for every transaction in `$OUT/txs.tsv`, verifies SHA-256 selectors and Borsh `VestingEvent` payloads emitted by `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`, appends the new `events` record to `$OUT/results.jsonl`, writes decoded output to `$OUT/logs/events.log`, and updates `$OUT/SUMMARY.md`. If some blocks are still above the indexer's finalized tip, it records `"not yet finalized"` again so you can safely rerun until all transactions are finalized.
