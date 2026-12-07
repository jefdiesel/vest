# Vest

Vest is a privacy-preserving token vesting program for the Logos Execution Zone (LEZ v0.4.1), built for Logos [RFP-017](docs/RFP-017.md). A creator locks native LEZ or a 0.4 token on a linear, cliff + linear, or milestone schedule, and the beneficiary claims vested tokens to a public account or to a private account the creator never learns.

Licence: MIT OR Apache-2.0.

## Status

Vest is live on the **official LEZ v0.4.1 testnet** (`https://testnet.lez.logos.co`, profile `lez-testnet`).

| Item | Value |
| --- | --- |
| Network | Official LEZ v0.4.1 testnet (`https://testnet.lez.logos.co`) |
| Vest program ID | `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` (`041ce26ec3b0f4075dea37fb67ee99b720240bf4702a5bc4d24586618b6834e9`) |
| Vest image ID | `2358eeff8892b8a5f612da9a7c0821c177689b8665c3413f946ecfc489999a44` (reproducible Docker build of `b0e284e`) |
| Token program ID | `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD` |
| Upgrade status | **Updatable until security review** (test deployment; do not lock real value yet) |

Every operation — linear, cliff + linear, milestone, cancel, make irrevocable, transfer, token schedules, and real-proof private claims — ran live on this testnet on 2026-12-06. See the full run log in [`docs/live/testnet-041-20261206.md`](docs/live/testnet-041-20261206.md) and the full deployment, address, and verification guide in [`docs/DEPLOYMENT.md`](docs/DEPLOYMENT.md).

## CLI quick start

### Install and build

Building the CLI with the LEZ backend requires Rust (`rust-toolchain.toml` pins `1.98.1`) and the RISC Zero toolchain (`rzup`). On Linux, install `libpcsclite-dev` and `pkg-config` for the wallet's Keycard support.

Install the RISC Zero toolchain:

```sh
rzup install cargo-risczero 3.1.0
```

```sh
rzup install rust
```

Build the `vesting` CLI with LEZ support:

```sh
cargo build --release -p vesting-cli --features lez
```

The binary is written to `target/release/vesting`.

### Pick the network and set up a wallet

Pass `--profile lez-testnet` together with `--wallet <dir>` to use the official LEZ v0.4.1 testnet. The profile (`networks/lez-testnet.json`) sets the RPC URL, pinned zone ID, Vest program ID, token program ID, and LNS registry automatically. For another chain or your own deployment, pass `--network <url> --wallet <dir> --program <id>` (and `--token-program <id>` for tokens), or pass `--profile path/to/network.json`.

Create a wallet and a public account (for creating schedules, claiming publicly, or holding schedule authorities):

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet wallet account new public
```

Create a private account in the beneficiary's wallet (for private claims):

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet wallet account new private
```

Check an account's native and token balance:

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet balance <ACCOUNT>
```

Notes before creating schedules:

- Times are Unix milliseconds.
- Native LEZ uses the all-zero token ID (`0000000000000000000000000000000000000000000000000000000000000000`).
- Account arguments accept 64-character hex, base58, or LNS names. Schedule roles (creator, beneficiary, cancel authority, milestone authority) must be public accounts.
- Local schedule IDs (`0`, `1`, …) are stored in `--lez-map` (default `vesting-lez-ids.json`). Pass `--dry-run` to any write command to simulate cycles, wire bytes, and fee without sending.

### Create schedules

Create a **linear** native LEZ schedule:

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet create --creator <CREATOR> --beneficiary <BENEFICIARY> --token 0000000000000000000000000000000000000000000000000000000000000000 --total 600000 --kind linear --start 1767225600000 --end 1798761600000
```

Create a **cliff + linear** native LEZ schedule:

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet create --creator <CREATOR> --beneficiary <BENEFICIARY> --token 0000000000000000000000000000000000000000000000000000000000000000 --total 300000 --kind cliff-linear --start 1767225600000 --cliff 1798761600000 --end 1893456000000
```

Create a **milestone** schedule (transferable, two tranches):

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet create --creator <CREATOR> --beneficiary <BENEFICIARY> --token 0000000000000000000000000000000000000000000000000000000000000000 --total 200000 --kind milestone --tranche 100000 --tranche 100000 --transferable true
```

Optional creation flags: `--cancelable true|false` (default `true`), `--transferable true|false` (default `false`), `--cancel-authority <ACCOUNT>`, and `--milestone-authority <ACCOUNT>`.

For a **token schedule** (a 0.4 fungible token under `--token-program`, set automatically by `--profile lez-testnet`), the beneficiary needs an initialized token holding before making a public claim (for testing, `token-new` creates a test token definition):

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet token-new --holder <CREATOR> --supply 1000000000000
```

Initialize the beneficiary's holding for that token definition:

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet token-init --definition <TOKEN_DEF> --account <BENEFICIARY>
```

Create a **token** schedule:

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet create --creator <CREATOR> --beneficiary <BENEFICIARY> --token <TOKEN_DEF> --total 600000000 --kind linear --start 1767225600000 --end 1798761600000
```

Create a **sponsored token** schedule (deposits a native LEZ float that pays up to `--sponsor-per-claim` to the private alias on each private claim; unused float returns to the creator when the schedule finishes):

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet --sponsor-deposit 30000000 --sponsor-per-claim 12000000 create --creator <CREATOR> --beneficiary <BENEFICIARY> --token <TOKEN_DEF> --total 600000000 --kind linear --start 1767225600000 --end 1798761600000
```

### Share and inspect schedules

Print the on-chain address of local schedule `0` so the beneficiary can import it on another machine:

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet address 0
```

Import an existing on-chain schedule account into the beneficiary's local ID map:

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet import <SCHEDULE_ACCOUNT>
```

Show the full on-chain state of schedule `0`:

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet show 0
```

Show what is claimable right now and when the next unlock happens:

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet claimable 0
```

Simulate a claim and print the fee check without sending anything:

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet summary 0
```

List schedules in the local map (optionally filtered by `--creator` or `--beneficiary`):

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet list --beneficiary <BENEFICIARY>
```

### Claim (public and private)

Claim everything currently vested to the beneficiary's **public** account:

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet claim 0 --yes
```

Before a **private** claim, check the simulated fee and reserve against a private account in the beneficiary's wallet:

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet summary 0 --to-private <PRIVATE_ACCOUNT>
```

Claim to a **private** account with a real local RISC Zero proof (prints the privacy disclosure and prompts before proving; add `--yes` for non-interactive runs):

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet claim 0 --to-private <PRIVATE_ACCOUNT>
```

**Private claim fee and proving time:**

- On LEZ v0.4.1, a private transaction's fee must come from a pre-existing balance, not from tokens received inside the claim itself. Unless another private account in the wallet is already funded, **the claiming public account pays the fee**.
- The CLI checks the payer's balance against the fee reserve before proving and refuses to send if the balance is short.
- Measured on the official testnet: **5,967,472 native LEZ** (~5.97M LEZ; ~6.2M reserve) for a token private claim.
- Real proof generation runs locally and takes about **5–8 minutes** on a recent Mac (measured: 276 s for a native private claim and 503 s for a token private claim on a Mac mini M4).

### Cancel, make irrevocable, transfer, and signal milestones

Cancel a cancelable schedule (refunds unvested tokens to the creator; already-vested tokens stay claimable by the beneficiary):

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet cancel 1 --as-account <CREATOR>
```

Make a cancelable schedule permanently irrevocable (one-way; later `cancel` calls fail with code 14):

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet make-irrevocable 2 --as-account <CREATOR>
```

Transfer beneficiary rights to another public account (only allowed if `--transferable true` was set at creation):

```sh
target/release/vesting --profile lez-testnet --wallet ./beneficiary-wallet transfer 2 <NEW_BENEFICIARY> --as-account <BENEFICIARY>
```

Signal milestone tranche `0` on a milestone schedule (idempotent check: repeating an already-signalled index fails with code 18):

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet signal-milestone 2 0 --as-account <CREATOR>
```

### Batch create

Put multiple schedules from one creator in a JSON file (amounts are decimal strings; account fields accept hex, base58, or LNS names):

```json
[
  {
    "creator": "<CREATOR>",
    "beneficiary": "<BENEFICIARY_1>",
    "token": "0000000000000000000000000000000000000000000000000000000000000000",
    "total": "1000000",
    "kind": { "type": "linear", "start": 1767225600000, "end": 1798761600000 }
  },
  {
    "creator": "<CREATOR>",
    "beneficiary": "<BENEFICIARY_2>",
    "token": "0000000000000000000000000000000000000000000000000000000000000000",
    "total": "2000000",
    "kind": { "type": "milestone", "tranches": ["500000", "1500000"] }
  }
]
```

Create all schedules in one transaction:

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet create-batch batch.json
```

The wallet's default gas limit (`2,000,000`) covers roughly 29 native or 14 token schedules. For larger batches, pass `--gas-limit 10000000` (LEZ v0.4.1's 10M-cycle cap; tested on the official testnet up to 64 native schedules or 64 token schedules in one transaction):

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet --gas-limit 10000000 create-batch batch.json
```

## Costs

On the official LEZ v0.4.1 testnet (`--dry-run` against the deployed program):

- Create linear (native): 87,764 cycles · 709,104 LEZ
- Public claim (native): 57,565 cycles · 466,192 LEZ
- Cancel (native): 77,228 cycles · 623,688 LEZ
- Create token, sponsored: 171,382 cycles · 1,380,376 LEZ
- Public claim (token): 87,159 cycles · 703,984 LEZ
- Private claim (token): 5,967,472 LEZ (paid by the claiming public account)
- Batch create: up to 64 native schedules (4,721,478 cycles, 37,929,512 LEZ) or 64 token schedules (9,684,299 cycles) in one transaction

Full operation and batch tables are in [`docs/COSTS.md`](docs/COSTS.md) and [`docs/live/testnet-041-20261206.md`](docs/live/testnet-041-20261206.md).

## Events

Every state transition emits one LEZ `ProgramEvent` from the schedule actor: `selector` is the first 8 bytes of `SHA256("vesting::<Variant>")`, and `data` is Borsh `VestingEvent { schedule, event }`.

The sequencer's JSON-RPC does not serve events. To read events back from the testnet, run LEZ v0.4.1's `indexer_service` and query `getEvents`. See [`docs/EVENTS.md`](docs/EVENTS.md) for the event schemas and byte layouts, and [`docs/DEPLOYMENT.md#reading-events-back`](docs/DEPLOYMENT.md#reading-events-back) for indexer setup and `getEvents` examples.

## Basecamp app and viewer

The Basecamp mini-app (`miniapp/`: the `vesting` core module and `vesting_ui` QML app) connects to your wallet through the Names Wallet SDK (Names Wallet, or any wallet implementing the SDK) and holds no keys of its own. Today it discovers schedules for your connected accounts, displays claimable amounts and next unlocks, looks up LNS names as you type, and lets you create, claim to a public account, cancel, make permanent, unlock a milestone, and transfer native LEZ schedules.

See [`docs/USER-GUIDE.md`](docs/USER-GUIDE.md) for the end-user walkthrough, [`miniapp/README.md`](miniapp/README.md) for building the packages, and [`docs/BASECAMP-TEST.md`](docs/BASECAMP-TEST.md) for the install and click-through check.

For a quick read-only lookup in a browser, `web/viewer/` is a static page that reads a schedule's state from the chain and shows vested, claimable, locked, and next unlock amounts.

## Documentation

- [Deployment, addresses, verification, and event indexer](docs/DEPLOYMENT.md)
- [Official testnet live run (2026-12-06)](docs/live/testnet-041-20261206.md)
- [Program IDL](docs/IDL.md)
- [Events and Borsh layouts](docs/EVENTS.md)
- [Costs and batch limits](docs/COSTS.md)
- [User guide (Basecamp app)](docs/USER-GUIDE.md)
- [Basecamp click-through test](docs/BASECAMP-TEST.md)
- [Reliability tests](docs/RELIABILITY-TESTS.md)
- [SPEL IDL notes](docs/SPEL-GAP.md)
- [RFP-017 requirements to evidence](docs/REQUIREMENTS-MAP.md)
- [RFP-017 specification](docs/RFP-017.md)

## What is here

| Part | What it does |
| --- | --- |
| `core/` (`vesting-core`) | Vesting rules: schedule maths, state, pure transition functions, stable error codes, Borsh events. No LEZ dependency. |
| `program/` (`vesting-program`) | The LEZ v0.4.1 program. Routes messages, reads the clock, stores `Schedule`, moves native LEZ or 0.4 tokens from per-schedule escrows, and emits one event per transition. |
| `methods/` | RISC Zero 3.1.0 guest builds: the Vest program and the 0.4 token program (`vendor/lez-programs-token`). Supports reproducible Docker builds (`deploy/repro-build.sh`). |
| `sdk/` (`vesting-sdk`) | `Client` and `Backend` trait, pre-claim fee summaries, `LezBackend` (feature `lez`), network profiles (`networks/lez-testnet.json`), and LNS resolution (feature `names`). |
| `cli/` (`vesting-cli`) | The `vesting` binary: offline JSON ledger by default, or LEZ chain with `--profile`/`--network` and `--wallet` (feature `lez`); accepts LNS names everywhere. |
| `idl/`, `idl-check/` | SPEL v2 IDL of the program, checked byte for byte against the program's Borsh encoding. |
| `deploy/` | Reproducible Docker guest builder (`repro-build.sh`), pinned image IDs (`expected-image-ids.txt`), resumable deploy kit (`deploy.sh`, `lib.py`, `params.toml`, `rehearse.sh`, `RUNBOOK.md`). |
| `miniapp/` | Basecamp packages: `vesting` core module (`miniapp/module`) and `vesting_ui` QML app. |
| `web/viewer/` | Static read-only web page for inspecting a schedule on chain. |
| `e2e/`, `scripts/` | In-process LEZ v0.4.1 standalone sequencer end-to-end suite (`scripts/e2e.sh`, CI `.github/workflows/e2e.yml`) and public-chain smoke script (`scripts/pub-smoke.sh`). |
| `vendor/logos-sdk/` | Vendored `lns`, `rpc`, and `accounts` crates for LNS name resolution. |

## Trying the rules offline (JSON backend)

Without `--profile`, `--network`, or `--wallet`, `vesting` keeps schedules in a local JSON file (`--state`, default `vesting-state.json`) and moves no tokens. Pass `--now <ms>` to step the clock and test cliffs, linear accrual, milestones, cancellations, and transfers without a chain or RISC Zero toolchain.

Build the offline CLI (no RISC Zero toolchain needed):

```sh
cargo build -p vesting-cli
```

Create a linear schedule in a local JSON state file:

```sh
cargo run -p vesting-cli --bin vesting -- --state ./vesting-state.json --now 1767225600000 create --creator 0101010101010101010101010101010101010101010101010101010101010101 --beneficiary 0202020202020202020202020202020202020202020202020202020202020202 --token 0303030303030303030303030303030303030303030303030303030303030303 --total 1000000 --kind linear --start 1767225600000 --end 1798761600000
```

Inspect what has vested at a later timestamp:

```sh
cargo run -p vesting-cli --bin vesting -- --state ./vesting-state.json --now 1775000000000 show 0
```

Claim publicly at that timestamp:

```sh
cargo run -p vesting-cli --bin vesting -- --state ./vesting-state.json --now 1775000000000 claim 0
```

Claim to a private account (prints the privacy disclosure and asks for confirmation; pass `--yes` to skip):

```sh
cargo run -p vesting-cli --bin vesting -- --state ./vesting-state.json --now 1775000000000 claim 0 --to-private 0404040404040404040404040404040404040404040404040404040404040404 --yes
```

Cancel the schedule and refund unvested tokens:

```sh
cargo run -p vesting-cli --bin vesting -- --state ./vesting-state.json --now 1775000000000 cancel 0
```

Mutating commands default to the natural caller (beneficiary for `claim` and `transfer`, cancel authority for `cancel` and `make-irrevocable`, milestone authority for `signal-milestone`). Override with `--as-account <ACCOUNT>` to test authorization failures.

## LNS names instead of addresses

Every account argument accepts either an address (64 hex chars or base58, including `Public/…`) or a logos-names v5 name: `creator`, `beneficiary`, `token`, authorities, `--as-account`, `--to-private`, transfer targets, `list` filters, and `create-batch` rows. Names are resolved through `vesting_sdk::names` at the moment of the action, and the resolved address is what goes on chain.

When you use `--profile lez-testnet`, `--lns` and `--lns-rpc` are already configured from `networks/lez-testnet.json`. Otherwise pass `--lns <LNS_PROGRAM>` (and `--lns-rpc <URL>` if `--network` is not set):

```sh
target/release/vesting --profile lez-testnet --wallet ./creator-wallet create --creator alice --beneficiary bob --token 0000000000000000000000000000000000000000000000000000000000000000 --total 1000 --kind linear --start 1767225600000 --end 1798761600000
```

Before sending anything, the CLI prints `<name> resolves to <address>` for each name. Unknown, expired, or unowned names fail with a one-line error and send nothing. Seen names are cached locally in `--names` (default `vesting-names.json`) for display in `show` and `list`.

## Using the SDK from a module

```rust,ignore
use vesting_sdk::{AccountRef, Client};

let mut client = Client::new(my_backend); // implements vesting_sdk::Backend
let (id, _, _) = client.create(params)?;
let summary = client.pre_claim_summary(id, beneficiary, AccountRef::private(shielded_account))?;
client.claim_private(id, beneficiary, AccountRef::private(shielded_account))?;
```

`claim_private` refuses a public target with `SdkError::TargetNotPrivate` (code 1001) before any state change. `pre_claim_summary(id, caller, destination)` simulates the exact claim via `Backend::estimate_fee` (on LEZ, the wallet's dry run — nothing proven or sent) and returns its fee, who pays it (the claiming public account, or a pre-funded private account in the wallet), and `fee_covered`. A local ledger charges no fee (`fee: None`).

## Build and test

Format check (no RISC Zero toolchain needed):

```sh
cargo fmt --all -- --check
```

Rust unit and integration tests:

```sh
cargo test -p vesting-core -p vesting-sdk -p vesting-cli -p vesting-program -p idl-check -p vesting-module-core -p logos-lns -p logos-rpc -p logos-accounts
```

Mini-app and viewer Node tests:

```sh
node --test web/viewer/test/logic.test.mjs miniapp/logic.test.mjs reference/faucet-miniapp/logic.test.mjs
```

Build the CLI with LEZ support and both guest ELFs (`target/riscv-guest/vesting-methods/{vesting_guest,token_guest}/riscv32im-risc0-zkvm-elf/release/*.bin`):

```sh
cargo build --release -p vesting-cli -p vesting-methods --features vesting-cli/lez
```

End-to-end suite against an in-process standalone LEZ v0.4.1 sequencer (dev-mode receipts; needs LEZ v0.4.1 `networks/local.json`):

```sh
LOCAL_JSON=<path/to/local.json> VESTING_BIN=target/release/vesting VESTING_ELF=target/riscv-guest/vesting-methods/vesting_guest/riscv32im-risc0-zkvm-elf/release/vesting_guest.bin TOKEN_ELF=target/riscv-guest/vesting-methods/token_guest/riscv32im-risc0-zkvm-elf/release/token_guest.bin RISC0_DEV_MODE=1 cargo test --release -p vesting-e2e -- --ignored --nocapture
```

## Known limits

- **Updatable testnet deployment:** The official testnet deployment is updatable until security review completes. Whoever holds the header key controls the program and its escrows; do not lock real value before review.
- **Token fee float:** On LEZ v0.4.1, the program cannot distinguish a private alias from a public account the beneficiary controls, so a beneficiary could claim a sponsored token schedule "privately" to a public account and draw `sponsor_per_claim` as plain LEZ. The creator's exposure is capped by `--sponsor-deposit`, and unused float returns to the creator once the schedule finishes (`docs/IDL.md`).
- **Event indexing:** The sequencer's JSON-RPC does not serve program events, and standalone sequencers drop events on produced blocks. Read events from a Bedrock-backed LEZ v0.4.1 indexer (`docs/DEPLOYMENT.md`, `docs/EVENTS.md`).
- **Local schedule IDs:** Schedule IDs (`0`, `1`, …) are local to each machine's `--lez-map` file; a beneficiary on another machine imports the schedule by its on-chain account (`vesting import <account>`).
