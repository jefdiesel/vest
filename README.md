# Vest

Privacy-preserving token vesting for the Logos Execution Zone (LEZ 0.4), built for Logos
[RFP-017](docs/RFP-017.md). A creator locks native LEZ or a 0.4 token for a beneficiary on a
cliff + linear, fully linear or milestone schedule; the beneficiary claims what has vested to a
public account or to a private account the creator never learns.

Licence: MIT OR Apache-2.0.

## Live on the official LEZ v0.4.1 testnet

Network profile: [`networks/lez-testnet.json`](networks/lez-testnet.json) (channel `0404…04`, zone `52a0e231…1bcb`).

| Field | Value |
|---|---|
| RPC | `https://testnet.lez.logos.co` |
| Vest program id | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` (updatable; every new schedule) |
| Token program id | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` (Logos's official token program) |
| ATA program id | `CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ` (one fixed receive account per owner & token) |
| Earlier Vest (read, claim, cancel only) | `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` on its token program `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD` (VESTTEST) |
| LNS registry | `7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U` |

Since 2026-12-10 Vest uses Logos's official token program `FWX7CE…`: the program `Ag79c…` (image `1335ec31…`, the same Vest 0.9.0 code as before) was deployed and its write-once config pins `FWX7CE…` (init-config tx `c19bbbee…d611`, block 12614). On 2026-12-16 both programs were updated in place (same ids, same config) to image `7c29037c…`, the V-06 fix: a public token claim now checks the recipient's holding first ([`docs/SECURITY-REVIEW.md`](docs/SECURITY-REVIEW.md) V-06). The first deployment `H4BEP7…` keeps its schedules on our token copy `DtFUN7…` (VESTTEST): the clients (vesting CLI, the Vest app — `0.11.2` / module `0.10.2` — and the web viewer) still read, claim and cancel them, and make no new ones there ([`VEST-TWO-DEPLOY.md`](VEST-TWO-DEPLOY.md)).

### Who you trust

On the current `lez-testnet` deployment, **Vest is updatable by one deployer header key** (the same key that ran `InitConfig`): its holder can replace the guest code via `program-loader update` and move every native escrow, token escrow, and fee float (and spend funds from signers who interact with it afterwards). This is deliberate on testnet so fixes can ship. **Before any deployment that holds real value**, Vest is locked immutable in `program_loader` (after `InitConfig`), and the pinned token program and ATA program headers are verified immutable on chain (see [`deploy/RUNBOOK.md`](deploy/RUNBOOK.md#before-mainnet)).

Programs and keys a user trusts today on `lez-testnet`:

- **Vest program (`Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`) & its deployer header key** (and earlier Vest `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` & its deployer header key): updatable on testnet.
- **Canonical token program (`FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y`) & its header key** (and `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD` for earlier Vest): holds every token escrow; verify immutability on chain before mainnet.
- **ATA program (`CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ`) & its header key**: holds tokens claimed to fixed receive accounts; verify immutability on chain before mainnet.
- **LEZ system clock program & block producers (sequencers)**: chain-governed clock and block timestamps used for vesting.
- **RPC endpoint (`https://testnet.lez.logos.co`) & LNS registry (`7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U`)**: unauthenticated RPC reads for views and name resolution.

## Using the Vest app in Basecamp

Vest opens straight into a working read-only view of schedules on `lez-testnet`, with no wallet or other app required. Current packages: app **`vesting_ui` `0.11.2`** (release [`vest-0.11.2`](https://github.com/jefdiesel/vest/releases/tag/vest-0.11.2), published under `lns:vest`) and core module **`vesting` `0.10.2`** (release [`vest-module-0.10.2`](https://github.com/jefdiesel/vest/releases/tag/vest-module-0.10.2)).

### Install

Choose any of the following ways to install Vest in Basecamp:

- **Basecamp App Manager (this repository):** open **App Manager → Add a repository**, paste `https://raw.githubusercontent.com/jefdiesel/vest/refs/heads/main/logos-repo.json`, then choose **Vest → Install**. Both packages are also listed in the Names repository (`https://logos-names.wrapit.workers.dev/basecamp/logos-repo.json`).
- **LEZ Program Registry app:** open the **Program Registry** app, find the **`vest`** listing (program `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`, app `vesting_ui`, published under `lns:vest`), and install from there.
- **Downloadable release `.lgx` files:** download `vesting-0.10.2.lgx` from [`vest-module-0.10.2`](https://github.com/jefdiesel/vest/releases/tag/vest-module-0.10.2) and `vesting_ui-0.11.2.lgx` from [`vest-0.11.2`](https://github.com/jefdiesel/vest/releases/tag/vest-0.11.2). In Basecamp → Package Manager → **Install Local Package**, install **`vesting-0.10.2.lgx`** first, then **`vesting_ui-0.11.2.lgx`**.
- **Build from git (no other app needed):**

```sh
git clone https://github.com/jefdiesel/vest.git && cd vest
(cd miniapp/module && nix build .#lgx-portable)
(cd miniapp && nix build .#lgx-portable)
```

Then in Basecamp → Package Manager → **Install Local Package**, install **`miniapp/module/result/vesting-0.10.2.lgx`** (the core module) first, then **`miniapp/result/vesting_ui-0.11.2.lgx`** (the app).

### Choose a signer

To create, claim, cancel, make permanent, unlock a milestone, or transfer a schedule, pick either signer from the top banner or **Settings → Signing**:

- **Names Wallet (default when installed):** connect Names Wallet on `lez-testnet` (0.18+ for LEZ schedules; 0.20+ for private native and token claims; 0.21+ for token calls; 0.22+ pre-ticks the signing account).
- **LEZ wallet folder (built-in, no other app needed):** enter a local LEZ v0.4.1 wallet folder path (for example `~/.lee/wallet`) and optional password, then press **Open**. The password stays in memory only inside the `vesting` module and is dropped when you press **Stop using this folder** or switch back to Names Wallet. Every write shows Vest's own confirmation sheet first (with simulated fee, gas check, and privacy disclosure for claims).

**Security trade-off:** Names Wallet keeps your keys in its own separate app and shows its own independent approval screen before signing. A LEZ wallet folder is opened directly by Vest's `vesting` core module, with confirmation shown inside Vest itself; do not use the same wallet folder in another app or CLI at the same time.

Fund a public account with test LEZ for fees (~0.47M LEZ for a public LEZ claim; ~1.2M LEZ for a public token claim; ~5.6M–6.2M LEZ reserve for a private claim).

### Create a schedule

1. Connect **Names Wallet** or open a **LEZ wallet folder** from the top banner or **Settings**.
2. Open **Paying out** and select **New schedule**.
3. Choose **What to pay** (**LEZ** or a canonical token; press **Add token** to add a token by definition id), **Paid from** (a public LEZ account, or Vest automatically selects an ordinary token account holding that token), **How much**, and **Who receives it** (a base58/hex address or LNS name, which Vest resolves and displays before creation).
4. Pick the schedule kind — **Evenly** (linear), **Cliff, then evenly** (cliff + linear), or **Milestones** — set dates in the calendar or tranche amounts, and configure **You can cancel it later**, **They can hand it to someone else**, an optional claim-fee float (token schedules), or separate cancel/milestone authorities under **More options** ([screenshot](docs/screenshots/02-create-form-cliff-linear.png)).
5. Approve the transaction (in Names Wallet, or on Vest's confirmation sheet in wallet-folder mode). The receipt shows the transaction id and **Schedule code**; the recipient's Vest discovers the schedule automatically on chain, or they can add it under **Unvested → Add a schedule by code**.

### Claim (public and private)

1. Open **Vest** and connect **Names Wallet** or open your **LEZ wallet folder**.
2. Select a schedule under **Claimable** (locked schedules appear under **Unvested** with their next unlock time) to inspect what is claimable now, already claimed, and still locked.
3. Choose a destination:
   - **Public claim (*My public account*):** sends native LEZ to your public beneficiary account, or sends a canonical token to an existing holding or your fixed receive account (ATA — if it does not exist yet, Vest presents a one-time **"Set up your account for `<token>`"** sheet before the claim). Press **Check claim** to review the pre-claim summary (amount, destination, estimated fee, and fee check; [screenshot](docs/screenshots/07-public-claim-confirm.png)), then confirm (**Claim in Names Wallet** or **Claim**).
   - **Private claim (*A private account*):** supported for both LEZ and canonical token schedules, paying a one-time blinded address only your wallet can link to your private account. Press **Check claim**; Vest simulates the claim, checks that your paying public account covers the fee reserve (blocking with the exact shortfall if short), and displays the **privacy disclosure** explaining what is visible on chain and what stays private ([screenshot](docs/screenshots/08-private-claim-confirm.png)). Confirm (**Claim privately**); proving runs locally (~5–10 minutes on Apple silicon) while Basecamp stays responsive, and the claim lands once included.

### Cancel a schedule

1. Open **Paying out** and find the schedule under **Schedules you manage**.
2. Press **Cancel** (available only while the schedule is cancelable and has not been made permanent).
3. Review the confirmation sheet — it shows that unvested tokens return to the creator, tokens already vested remain claimable by the beneficiary, and cancelling cannot be undone ([screenshot](docs/screenshots/04-cancel-confirm.png)) — then approve in Names Wallet or confirm on Vest's sheet.
4. Once included, the schedule stops unlocking and records the unvested refund; the beneficiary still sees and can claim everything vested before the cancel.

Full walkthrough (including milestones, making a schedule permanent, transfers, and troubleshooting): [`docs/USER-GUIDE.md`](docs/USER-GUIDE.md). All 38 Basecamp screenshots: [`docs/screenshots/`](docs/screenshots/README.md). Click-through checklist: [`docs/BASECAMP-TEST.md`](docs/BASECAMP-TEST.md). Release notes: [`CHANGES-0.11.2.md`](CHANGES-0.11.2.md), [`CHANGES-0.11.1.md`](CHANGES-0.11.1.md), [`CHANGES-0.11.0.md`](CHANGES-0.11.0.md).

### Where tokens come from and go to

This is how the chain works. It is the token program's rule on Logos:

- **One token per account.** Each public token account holds only one kind of token.
- **One fixed account per owner and token.** Each owner has one fixed account for each token. Its address is fixed by the owner and the token.
- **Public claims.** When you claim a token publicly, Vest sends it to an account in your open wallet that already holds that token. If none holds it yet, Vest uses the beneficiary's fixed account for that token.
- **One-time set-up.** If the beneficiary's fixed account does not exist yet, Vest sets it up once with one approval (about 471,000 LEZ) before your first claim (about 770,000 LEZ). Later claims for that token go straight to it.
- **Paying out.** The payer funds token schedules from an ordinary token account — a normal wallet account that holds the token. A fixed account has no key of its own, so it cannot sign a create.

## CLI quick start (official testnet)

Build the CLI with `--features vesting-cli/lez` (see [Build and test](#build-and-test)), initialize a wallet and create/fund a public account (`vesting --profile lez-testnet --wallet ./my-wallet wallet init` then `vesting --profile lez-testnet --wallet ./my-wallet wallet account new public`), then:

```sh
V="target/release/vesting --profile lez-testnet --wallet ./my-wallet"
$V create --creator <addr> --beneficiary <addr> --token 0000000000000000000000000000000000000000000000000000000000000000 --total 1000000 --kind linear --start <ms> --end <ms>
$V token-account <token-def> --owner <addr>         # print the fixed receive address (ATA) & status
$V token-account <token-def> --owner <addr> --create # quote the fee via dry run and create the fixed account
$V claim 0 --yes                                     # public: uses token_account_for for token schedules; or --to <public-addr> / --to-private <private-addr>
$V cancel 0
```

`--profile lez-testnet` fills in the RPC, zone id, Vest program id, canonical token program id, ATA program id (`programs.ata`), and LNS registry from `networks/lez-testnet.json`. Pass a canonical token definition address to `--token` (instead of the zero address) for a token schedule. On the receiving side, default public token claims route to `token_account_for(beneficiary, token)` (the beneficiary account itself if it holds that token, else its fixed ATA; override explicitly with `claim <id> --to <public account>`). On the paying side, Vest `Create` spends from an ordinary account holding the token (not directly from a fixed ATA without changing `program/`).

## Live evidence

- [`docs/screenshots/install/`](docs/screenshots/install/README.md) — **installing Vest** on a blank Basecamp 0.4.2 (2026-12-17): from this git repo's `logos-repo.json` and from the Program Registry app (listing `lns://vest`, three checks passed), each opened and reading the testnet.
- [`docs/live/testnet-ag79c-20261214.md`](docs/live/testnet-ag79c-20261214.md) — **current program `Ag79c…` / `FWX7CE…`**, full CLI live round (blocks 17180–17284): create (linear, cliff+linear, milestone; native & Names token), public claim & cliff refusal, real-proof private token claim, cancel, signal, make irrevocable, transfer, separate authorities, 59-native real batch & chain/CLI batch limits, concurrent claims in one block, `show-tx` finality, and post-0.9.0 costs.
- [`docs/live/events-ag79c-20261214.md`](docs/live/events-ag79c-20261214.md) — **current program `Ag79c…`**, live `indexer_service` `getEvents` read-back: 269/269 events in 89 transactions across all seven event kinds (32/32 listed 2026-12-13 transactions matched, 0 missing, 0 mismatched).
- [`docs/screenshots/`](docs/screenshots/README.md) — **current program `Ag79c…`**, Vest 0.11.1 in Basecamp 0.4.2 with Names Wallet 0.24.0 as signer: 38 screenshots of the recipient and creator views, create, cancel, make permanent, transfer, milestone signal, public and real-proof private claims (pre-claim summary, privacy disclosure, Names Wallet fee sheets) and a token schedule end to end, with transaction ids.
- [`docs/live/basecamp-wallet-folder-20261213.md`](docs/live/basecamp-wallet-folder-20261213.md) — **current program `Ag79c…`**, Vest 0.11.0 / module 0.10.0 in Basecamp 0.4.1 with a LEZ wallet folder and no Names Wallet installed: read-only start, password unlock, linear create, public claim (with fee check and 0-LEZ shortfall refusal), real-proof private claim (with disclosure and fee check), cancel, and background sends.
- [`docs/live/testnet-041-20261206.md`](docs/live/testnet-041-20261206.md) — *(earlier program `H4BEP7…`)* every CLI operation live on the official testnet (native and token, public and real-proof private claims, refusals, dry-run costs, batch sizes).
- [`docs/live/events-041-20261207.md`](docs/live/events-041-20261207.md) — *(earlier program `H4BEP7…`)* all 25 testnet transactions read back as events from LEZ v0.4.1's `indexer_service` (`getEvents`), 0 missing, 0 mismatched.
- [`docs/live/basecamp-private-claim-20261207.md`](docs/live/basecamp-private-claim-20261207.md) — *(earlier program `H4BEP7…`)* private native and token claims, schedule creation, and cancellation from the Vest Basecamp app through Names Wallet 0.20.0.
- [`docs/live/basecamp-app-tests-041.md`](docs/live/basecamp-app-tests-041.md) — *(earlier program `H4BEP7…`)* the app tested round by round inside a real Basecamp with real sends: what passed, what each round found, and what was fixed.

## What is here

| Part | What it does |
| --- | --- |
| `core/` (`vesting-core`) | Every vesting rule: schedule maths, state, all transitions as pure functions, stable error codes, borsh events. No LEZ dependency. |
| `program/` (`vesting-program`) | The LEZ v0.4.1 program. It routes messages, reads the clock, stores the core `Schedule` and moves native LEZ or 0.4 tokens from a per-schedule escrow; one event per transition. |
| `methods/` | Guest builds (risc0 3.1.0): the program, and the 0.4 token program (`vendor/lez-programs-token`: logos-blockchain/lez-programs `472ea41`, its LEZ v0.4.x branch, rebuilt on v0.4.1) for tests and deployments. Native by default; `RISC0_USE_DOCKER=1` builds in RISC Zero's pinned Docker builder (`deploy/repro-build.sh`). |
| `sdk/` (`vesting-sdk`) | `Client` with the full lifecycle and the `Backend` trait, including the pre-claim summary with the claim's simulated fee; feature `lez` adds `LezBackend`, which talks to the program through a LEZ wallet (public and private claims, dry runs, deploy, token helpers); feature `names` the LNS resolver. |
| `cli/` (`vesting-cli`) | The `vesting` binary: a JSON-file backend for trying the rules offline, the chain with `--network`/`--wallet` (feature `lez`); LNS names accepted for every account. |
| `idl/`, `idl-source/`, `idl-check/` | The SPEL v0.8.1 generated IDL v2 (`idl/vesting.spel.json`, with the earlier hand-written `idl/vesting.json` kept as a reference), checked byte for byte against the program's own encoding. |
| `miniapp/` | Basecamp packages: the `vesting` core module (`miniapp/module`, Rust over the SDK on the chain) and the `vesting_ui` app (QML). |
| `web/viewer/` | A static, read-only page that reads a schedule from the chain and shows vested, claimable, locked and the next unlock. |
| `e2e/`, `scripts/` | End to end on an in-process standalone LEZ v0.4.1 sequencer driving `scripts/e2e.sh` (CI: `.github/workflows/e2e.yml`); measurement and public-chain smoke scripts. |
| `vendor/logos-sdk/` | The `lns`, `rpc` and `accounts` crates of logos-sdk, vendored for LNS name resolution. |

Documentation: [program IDL](docs/IDL.md) · [events](docs/EVENTS.md) · [costs and batch limit](docs/COSTS.md) ·
[integrating from launchpads](docs/INTEGRATING.md) · [threat model](docs/THREAT-MODEL.md) · [claiming without Vest](docs/CLAIM-WITHOUT-VEST.md) · [how versions treat existing schedules](docs/UPGRADES.md) · [reliability tests](docs/RELIABILITY-TESTS.md) · [canonical token design](docs/CANONICAL-TOKEN-DESIGN.md) · [deploy runbook](deploy/RUNBOOK.md) · [SPEL notes](docs/SPEL-GAP.md) ·
[the user guide](docs/USER-GUIDE.md) · [Basecamp click-through test](docs/BASECAMP-TEST.md) · [RFP-017 requirements → evidence](docs/REQUIREMENTS-MAP.md).

## Build and test

As CI's unit job runs them (no risc0 toolchain needed):

```sh
cargo fmt --all -- --check
cargo test -p vesting-core -p vesting-sdk -p vesting-cli -p vesting-program -p idl-check \
  -p vesting -p launchpad-caller -p vesting-module-core -p logos-lns -p logos-rpc -p logos-accounts
node --test web/viewer/test/logic.test.mjs miniapp/logic.test.mjs sdk/qml/VestSDK.test.mjs reference/faucet-miniapp/logic.test.mjs
```

The program's guests and the LEZ backend need the risc0 toolchain (`rzup install rust`,
`rzup install cargo-risczero 3.1.0`):

```sh
cargo build --release -p vesting-cli -p vesting-methods --features vesting-cli/lez
# guests: target/riscv-guest/vesting-methods/{vesting_guest,token_guest}/riscv32im-risc0-zkvm-elf/release/*.bin
```

End to end, as CI runs it (`vesting-e2e` embeds an in-process LEZ v0.4.1 standalone sequencer,
taking LEZ's `networks/local.json` and the built CLI/guest binaries; dev-mode proofs):

```sh
LOCAL_JSON=... VESTING_BIN=target/release/vesting VESTING_ELF=... TOKEN_ELF=... \
  RISC0_DEV_MODE=1 cargo test --release -p vesting-e2e -- --ignored --nocapture
```

## Trying the rules offline (JSON backend)

Without `--network`/`--wallet` the CLI keeps schedules and events in a JSON state file and moves
no tokens: it is for trying the rules. `--state <path>` picks the file
(default `vesting-state.json`) and `--now <milliseconds>` overrides the clock so you can
reproduce cliff dates and unlocks. Accounts are 32-byte addresses written as 64 hex characters
(or base58), or LNS names (below).

Below, `ALICE` is the creator/cancel authority, `BOB` the beneficiary, `TOKEN` the token
definition and `PRIV` a private (shielded) destination account:

```sh
ALICE=0101010101010101010101010101010101010101010101010101010101010101
BOB=0202020202020202020202020202020202020202020202020202020202020202
TOKEN=0303030303030303030303030303030303030303030303030303030303030303
PRIV=0404040404040404040404040404040404040404040404040404040404040404
STATE=./vesting-state.json
V="vesting --state $STATE"     # or: cargo run -p vesting-cli --bin vesting -- ...
```

Times are Unix milliseconds. The CLI prints amounts as decimal numbers and dates in UTC.

### 1. Create a schedule

Three schedule kinds are supported.

```sh
# Fully linear: 1,000,000 tokens from 2026-01-01 to 2027-01-01.
$V --now 1767225600000 create \
  --creator $ALICE --beneficiary $BOB --token $TOKEN \
  --total 1000000 --kind linear \
  --start 1767225600000 --end 1798761600000

# Cliff + linear: 1-year cliff, 3-year linear release.
$V --now 1767225600000 create \
  --creator $ALICE --beneficiary $BOB --token $TOKEN \
  --total 1000000 --kind cliff-linear \
  --start 1767225600000 --cliff 1798761600000 --end 1893456000000

# Milestone: two tranches of 25% and 75%.
$V create \
  --creator $ALICE --beneficiary $BOB --token $TOKEN \
  --total 1000000 --kind milestone \
  --tranche 250000 --tranche 750000
```

Options: `--cancelable true|false` (default `true`), `--transferable true|false` (default
`false`), `--cancel-authority <account>`, `--milestone-authority <account>`. A cancelable
schedule can later be made irrevocable, but never the reverse.

Batch creation takes a JSON file (amounts are strings):

```json
[
  {"creator":"<64 hex>","beneficiary":"<64 hex>","token":"<64 hex>",
   "total":"1000","kind":{"type":"linear","start":0,"end":1000}},
  {"creator":"<64 hex>","beneficiary":"<64 hex>","token":"<64 hex>",
   "total":"100","kind":{"type":"milestone","tranches":["40","60"]}}
]
```

```sh
$V create-batch batch.json
```

### 2. Inspect a schedule

Schedules are numbered from 0 in the order they are created.

```sh
$V --now 1775000000000 show 0
$V --now 1775000000000 claimable 0
$V list --creator $ALICE
$V list --beneficiary $BOB
```

`claimable` prints the amount available now and the next unlock, for example
`next unlock in 3 days (2027-01-01 00:00 UTC)`. A milestone schedule instead says
`next unlock: awaiting a milestone signal`.

### 3. Claim

```sh
# Public claim: everything currently vested goes to a public account.
$V --now 1775000000000 claim 0

# Private claim: prints the RFP privacy disclosure and asks for confirmation.
$V --now 1775000000000 claim 0 --to-private $PRIV
$V --now 1775000000000 claim 0 --to-private $PRIV --yes   # non-interactive
```

The disclosure states what is visible on-chain (claim amount, beneficiary address, vesting
schedule address) and what is not (the destination private account and subsequent movements).
Declining the prompt submits no claim. An empty claim returns a clear error with the reason —
for example `the cliff is at ...`, `waiting for the milestone authority`, or
`everything vested has already been claimed`.

Mutating commands default to the natural caller (beneficiary for `claim` and `transfer`, cancel
authority for `cancel` and `make-irrevocable`, milestone authority for signalling). Override with
`--as-account <account>` to test authorisation failures.

### 4. Cancel, signal, transfer

```sh
$V --now 1775000000000 cancel 0            # refunds unvested tokens to the creator
$V signal-milestone 0 0                    # unlock tranche 0
$V --now 1775000000000 make-irrevocable 0
$V transfer 0 $BOB                         # only if --transferable true was set at creation
```

After cancellation, tokens vested before the cancel remain claimable by the beneficiary;
unvested tokens go back to the creator.

## For launchpads and other programs

Launchpads (RFP-016) and investor-allocation tools can create up to 120 native or 60 canonical-token Vest schedules in one transaction using [`vesting_sdk::compose`](sdk/src/compose.rs) — either directly from a signed public wallet account or via a chained call from another LEZ program forwarding a signed payer's grants (see [`reference/launchpad-caller/`](reference/launchpad-caller/src/lib.rs)). Vest charges zero protocol fee and has no fee switch; integrators that want a broker fee collect it in their own program or flow. Full message layout, accounts, costs, fixed-account rules, and what is not yet possible for unsigned PDA vaults are in [`docs/INTEGRATING.md`](docs/INTEGRATING.md).

## Using the SDK from a module

```rust,ignore
use vesting_sdk::{AccountKind, AccountRef, Client};

let mut client = Client::new(my_backend); // implements vesting_sdk::Backend
let (id, _, _) = client.create(params)?;
let summary = client.pre_claim_summary(id, beneficiary, AccountRef::private(shielded_account))?;
client.claim_private(id, beneficiary, AccountRef::private(shielded_account))?;
```

`claim_private` refuses a public target with `SdkError::TargetNotPrivate` (code 1001) before any
state change. `pre_claim_summary(id, caller, destination)` simulates the very claim the client
would send (`Backend::estimate_fee`; on LEZ the wallet's dry run, nothing proven or sent) and
returns its fee, who pays it (the claiming public account, or for a CLI private claim a pre-funded
private account in the wallet) and `fee_covered`, whether that payer holds enough for the reserve.
A local ledger charges no fee (`fee: None`). The CLI prints it with
`vesting summary <id> [--to-private <account>]` and refuses a private claim whose payer cannot
cover the fee reserve.

## LNS names instead of addresses

Every account argument accepts either a 64-hex address or a logos-names v5 name: `creator`,
`beneficiary`, `token`, cancel/milestone authorities, `--as-account`, `--to-private`, transfer
targets, `list` filters and batch rows (`"beneficiary": "alice"`). Names are resolved at the
moment of the action through the `lns` module of `logos-sdk` (vendored in `vendor/logos-sdk/`,
used through `vesting_sdk::names` by the CLI and the Basecamp module); the resolved address is
what goes on chain. Addresses may be 64 hex characters or base58 (`Public/…` too). No on-chain
change is needed.

```sh
$V --lns 7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U --lns-rpc https://testnet.lez.logos.co create \
  --creator alice --beneficiary bob --token $TOKEN \
  --total 1000 --kind linear --start 0 --end 1000
```

Before the schedule is sent, the CLI prints `alice resolves to <address>` for every name, so a
mistyped name cannot silently pay a stranger. Unknown names, expired names and names with no
owner fail with a one-line error and nothing is sent. With `--profile lez-testnet`, `--lns` and
`--lns-rpc` come from `networks/lez-testnet.json`; otherwise pass `--lns` explicitly (if
`--network` is set, `--lns-rpc` defaults to that URL).

`show` and `list` display a name as `alice (5T7Az…)` when the name was seen earlier in this CLI.
The mapping is kept in a local name book (`--names`, default `vesting-names.json`); it is only a
display convenience, never chain state.


## On LEZ (the `lez` feature)

```sh
cargo build --release -p vesting-cli -p vesting-methods --features vesting-cli/lez
V="target/release/vesting --network http://127.0.0.1:3290 --wallet ~/my-wallet"
$V wallet init                                     # explicit create: prints recovery phrase once, requires password
$V wallet account new public                       # the LEZ wallet's own command line
$V deploy --elf target/riscv-guest/vesting-methods/vesting_guest/riscv32im-risc0-zkvm-elf/release/vesting_guest.bin --payer <hex>
P="--program <program hex> --lez-map ids.json"     # add --token-program <hex> for token schedules
$V $P create --creator <hex> --beneficiary <hex> --token 00..00 --total 1000000 --kind linear --start <ms> --end <ms>
$V $P claim 0 --yes                                # public; --to-private <private account hex> for private
$V $P cancel 0 --as-account <creator hex>
$V $P summary 0 --to-private <private account hex> # claimable, the simulated fee, the fee check
$V $P --dry-run claim 0 --yes                      # the wallet's full report: cycles, bytes, fee
```

`scripts/e2e.sh` exercises every operation this way; `scripts/pub-smoke.sh` is the public-chain
smoke. Deployments are updatable (the header key stays in the deploying wallet) unless
`--immutable` is given. Full deployment, in-place upgrade, and one-time `init-config` /
`show-config` steps are in [`deploy/RUNBOOK.md`](deploy/RUNBOOK.md).

### Deployments

| Chain | Program | Token program | Image | Notes |
|---|---|---|---|---|
| **Official LEZ v0.4.1 testnet**, deployed 2026-12-10 on Logos's official token program, updated 2026-12-16 (V-06 fix) | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `7c29037cef8cd8e97605c29faabe94d1fba6ce17443ed379d5ce3ff72ffccc15` (`4280876`; was `1335ec31…`, `657e2f3`) | current, updatable; config `3AZ2rjYY…ABds1`; every new schedule ([`VEST-TWO-DEPLOY.md`](VEST-TWO-DEPLOY.md); live wallet-folder run [`docs/live/basecamp-wallet-folder-20261213.md`](docs/live/basecamp-wallet-folder-20261213.md)) |
| **Official LEZ v0.4.1 testnet** (`https://testnet.lez.logos.co`), deployed 2026-12-03, updated 2026-12-06, 2026-12-07 (Vest 0.9.0) and 2026-12-16 (V-06 fix) *(earlier: read, claim, cancel only)* | `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` (`041ce26e…4e9`) | `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD` | `7c29037cef8cd8e97605c29faabe94d1fba6ce17443ed379d5ce3ff72ffccc15` (`4280876`; was `1335ec31…`, `657e2f3`) | earlier deployment (read, claim, cancel only), updatable; CLI live run ([`docs/live/testnet-041-20261206.md`](docs/live/testnet-041-20261206.md)), 25/25 indexer events ([`docs/live/events-041-20261207.md`](docs/live/events-041-20261207.md)), Basecamp private claims ([`docs/live/basecamp-private-claim-20261207.md`](docs/live/basecamp-private-claim-20261207.md)), canonical token program pinned to `DtFUN7…` ([`docs/live/canonical-token-041-20261207.md`](docs/live/canonical-token-041-20261207.md)) |
| Public rc3 demo chain (`lez.nameswallet.app`), 2026-11-20 *(historical)* | `1a0cd691626eed61f82296bfd9d89609453a8fa8c947994a70dd1cbaa661327d` | `FCvRhHFs…zqz` | `2feaa8d38d50ef1e5ba5269a7bff6f9983928b4fc627c4d0780c2342d6008ab6` | historical pre-0.4.1 demo; native smoke (`docs/live/pub-smoke-program-20261120.txt`) and token / private claim / batch run (`docs/live/pub-full-20261120.txt`) |

Events: every transition emits one `ProgramEvent` (selector = first 8 bytes of
`SHA256("vesting::<Variant>")`, data = borsh `VestingEvent { schedule, event }` with the core
event; plus `vesting::ConfigInitialized` from `InitConfig` in 0.9.0); `program/tests/events.rs`
and `program/tests/config.rs` check them. On the official LEZ v0.4.1 testnet, events are read back
from `indexer_service` (`getEvents`, verified 269/269 on `Ag79c…` in
[`docs/live/events-ag79c-20261214.md`](docs/live/events-ag79c-20261214.md) and 25/25 on `H4BEP7…` in
[`docs/live/events-041-20261207.md`](docs/live/events-041-20261207.md)); the public sequencer
endpoint does not serve `getEvents` and a standalone sequencer serves none. Details in
[`docs/EVENTS.md`](docs/EVENTS.md).

## Mini-app and viewer

- `miniapp/`: two Basecamp packages, the `vesting` core module (`0.10.2`) and the
  `vesting_ui` app (`0.11.2`). Without a wallet
  installed, Vest opens on a working read-only view of schedules from the chain and offers a signer
  picker in the top banner and **Settings → Signing**:
  - **Names Wallet (default when installed, via the Names Wallet SDK)**: keeps keys in its own app
    and shows its own approval screen before signing (0.18+ for LEZ create/cancel/milestone/transfer;
    0.20+ for private native and token claims; 0.21+ for token schedules; 0.22+ pre-ticks the signer).
  - **LEZ wallet folder (built-in, no extra app required)**: opens a local LEZ v0.4.1 wallet folder
    (for example `~/.lee/wallet`) inside the `vesting` module with the password held in memory only.
    Every write shows Vest's own confirmation sheet first; all wallet-folder writes (`create`,
    `claim`, `cancel`, `make_irrevocable`, `signal_milestone`, `transfer`) run on a background
    worker thread (`wallet_send_start`/`wallet_send_status`), and private claims prove in the
    background (`claim_private_start`/`claim_private_status`) with live elapsed time so Basecamp's
    UI stays responsive.
  - **Still CLI-only**: batch creation (`vesting create-batch`).
  - Build and module calls: [`miniapp/README.md`](miniapp/README.md); for people:
    [`docs/USER-GUIDE.md`](docs/USER-GUIDE.md); install and click-through:
    [`docs/BASECAMP-TEST.md`](docs/BASECAMP-TEST.md).
- `web/viewer/`: `cd web/viewer && python3 -m http.server 8099`, then open the page and give a
  schedule account (or a creator and nonce, or an LNS name). Defaults to the official LEZ v0.4.1
  testnet (`web/viewer/network.json`) and refuses non-canonical token schedules.

## Known limits

- **Canonical token restriction:** active on the official LEZ v0.4.1 testnet — `Ag79c…` is pinned
  via its write-once config PDA `(C, V)` (`init-config` tx `c19bbbee…d611`, block `12614`) to
  Logos's official token program `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y`, and every client
  (SDK, CLI, Basecamp module/UI, web viewer) fails closed against `(C, V)`
  ([`docs/CANONICAL-TOKEN-DESIGN.md`](docs/CANONICAL-TOKEN-DESIGN.md)).
- The token fee float of private token claims can be drawn by a beneficiary as plain LEZ (the
  program cannot tell a private destination from a public one on LEZ v0.4.1); the creator's loss is
  capped by the deposit. Details in [`docs/IDL.md`](docs/IDL.md) and [`docs/THREAT-MODEL.md`](docs/THREAT-MODEL.md).
- The public sequencer endpoint does not serve `getEvents`, and a standalone sequencer stores no
  program events; on the official LEZ v0.4.1 testnet, events are read through `indexer_service`
  (`getEvents`, [`docs/live/events-ag79c-20261214.md`](docs/live/events-ag79c-20261214.md) on
  `Ag79c…` and [`docs/live/events-041-20261207.md`](docs/live/events-041-20261207.md) on `H4BEP7…`)
  and lag wall-clock time by chain finality (~9 hours on 2026-12-14; [`docs/EVENTS.md`](docs/EVENTS.md)).
- Schedule ids in the CLI and SDK are local; a beneficiary on another machine imports the
  schedule account (`vesting import <account>`). The Basecamp app discovers schedules automatically
  from the chain with schedule-code import as a fallback.
- In Basecamp (`0.11.0`), wallet-folder writes (`wallet_send_start`/`wallet_send_status`) and
  wallet-folder private claims (`claim_private_start`/`claim_private_status`, proving ~5 to 10
  minutes on Apple silicon) run on background worker threads so cached accounts, schedule lists,
  and status remain readable; starting a second write or switching signers/folders/networks is
  locked until the active job finishes.
