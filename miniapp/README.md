# Vest mini-app for Basecamp

The packages in this tree are `vesting_ui` 0.11.1 and `vesting` 0.10.1 (LEZ v0.4.1, the official testnet), published as release `vest-0.11.1` with macOS and Linux `.lgx` packages.

Two Basecamp packages:

| Package | Folder | What it is |
|---|---|---|
| `vesting` (core module) | `module/` | The module: a Rust crate (`module/rust-lib`, trait `VestingModule`) over `module/core` (`vesting-module-core`), which reads the chain directly via RPC and signs either through Names Wallet payloads or directly with `LezBackend` (a LEZ v0.4.1 wallet folder). Built with `logos-module-builder`'s `mkLogosModule`. |
| `vesting_ui` (app) | this folder | The view: `qml/Main.qml` and `qml/logic.mjs`, no C++, plus the Names Wallet SDK (`qml/NamesWallet.qml`, `qml/NamesWalletSDK.mjs`). It calls the module with `logos.callModuleAsync("vesting", method, args, …)`. Built with `mkLogosQmlModule`; depends on `vesting >=0.10.0`. |

## Loading Vest in Basecamp from git (with no other app)

```sh
git clone https://github.com/jefdiesel/vest.git && cd vest
(cd miniapp/module && nix build .#lgx-portable)
(cd miniapp && nix build .#lgx-portable)
```

In Basecamp → Package Manager → **Install Local Package**, install `miniapp/module/result/vesting-0.10.0.lgx` first, then `miniapp/result/vesting_ui-0.11.0.lgx`. Open **Vest**: it starts on a working read-only view of schedules from the chain with no other app required.

## Two signers and the security trade-off

Vest supports two signers (chosen in the top banner or **Settings → Signing**):

1. **Names Wallet (default when installed):** Vest talks to Names Wallet through the Names Wallet SDK (`qml/NamesWallet.qml` + `qml/NamesWalletSDK.mjs`).
2. **LEZ wallet folder (built-in fallback):** enter a folder path (hint `~/.lee/wallet`) and optional password, then press **Open**. The password is sent via `configure` and kept in memory inside the `vesting` module only — never in `settings.json`, never in logs, never in errors, and never in QML storage. Every write shows Vest's own confirmation sheet first. Press **Stop using this folder** (or switch back to Names Wallet) to drop the opened wallet and wipe the password from memory.

**Trade-off:** Names Wallet keeps your keys in its own separate app and shows its own independent approval screen before signing. A LEZ wallet folder is opened directly by Vest's `vesting` core module, with confirmation shown inside Vest itself. Do not use the same wallet folder in another app or CLI at the same time.

The module's calls (`module/rust-lib/src/lib.rs`; each answers JSON `{"ok":true,…}` or
`{"ok":false,"error":…,"code":…}`):

| Call | SDK / what it does |
|---|---|
| `settings()`, `configure(json)`, `close_wallet()` | The settings (never includes the password), the network in use, `connected`, `wallet_open`, and `wallet_locked`. `configure` saves settings (keeping `password` in memory only) and reconnects. `close_wallet` drops any opened wallet folder and wipes the in-memory password, returning to read-only / Names mode. |
| `accounts()`, `token_holdings()`, `check_token(definition)` | The wallet's public and private accounts with native balances; public token holdings under the canonical token program (and earlier deployments); canonical token definition check. All three work in both Names Wallet mode and wallet-folder mode. |
| `list()`, `now()` | `Client::list()` with the roles the wallet holds in each schedule (or canonical scanned schedules read-only when no signer is active); the chain's clock. |
| `pre_claim_summary(id, private_target)` | `Client::pre_claim_summary`: claimable now, the **estimated/simulated fee** of the claim (the wallet's dry run in wallet-folder mode, or head `getFeeState` + paying account balance for public claims in Names Wallet mode when given `""` or `"Public/<payer>"`), fee reserve/shortfall, `fee_covered`, and for private targets the full `disclosure` text. |
| `create(json)`, `create_batch(json)` | `Client::create`, `Client::create_batch` (wallet-folder mode). |
| `claim_public(id)`, `claim_private(id, target)` | `Client::claim_public` / `claim_private` (wallet-folder mode). A private target must be a private account the wallet holds (else code 1001), and a claim whose fee payer cannot cover the simulated fee is not sent. |
| `wallet_send_start(kind, args_json)`, `wallet_send_status(job)` | Non-blocking wallet-folder writes (`create`, `claim`, `cancel`, `make_irrevocable`, `signal_milestone`, `transfer`): starts the write on a background worker thread and returns `{job, kind, state, started_ms}` at once; status returns `running`, `done`, `failed`, or `idle`. |
| `claim_private_start(id, target)`, `claim_private_status(job_id)` | Non-blocking wallet-folder private claim: starts proving in the background and returns `{job, status: "running", started_ms}` at once; status returns `running`, `done` (with `tx` / `tx_hash`), or `failed` (with `error`). Reuses `claim_private`. |
| `cancel(id)`, `make_irrevocable(id)`, `signal_milestone(id, index)`, `transfer_beneficiary(id, to)` | The matching `Client` calls. |
| `import_schedule(account)` | Gives a schedule account made elsewhere a local id, so its beneficiary sees it (the app's "Add a schedule by code", under Unvested). |
| `discover(max_blocks)` | Finds schedules on the chain by itself (the chain has no lookup by beneficiary): reads at most `max_blocks` blocks (text; empty = 2000, at most 10000) after the last one read, from the program's first block (`programs.vesting.floor_block` of the network file, `12604` on the built-in network). One RPC call at a time, at least 1 s apart, and about 10 s per call. Blocks are `common::block::Block` (LEZ v0.4.1); an actor whose program account is Vest's (compared as bytes) is an account to read, and an account holding a schedule is remembered with its last state. Schedules whose current beneficiary (or creator) is one of the wallet's accounts are imported, so `list()` shows them; a schedule touched again later is read again (a transfer to you or away from you). Answer: `{chain_id, from_block, to_block, tip, done, found, new, incoming, known, pending}`; `found` lists the schedules paying you that this call added (base58), `new` the same with their creator. The app calls it again until `done`, then every minute. State: `vesting-discover.json` in the module's folder, per chain id and program (another one starts over). |
| `incoming(accounts_json)` | For another app (Names Wallet): the known schedules paying any of the accounts (a JSON array, base58 or hex), from the scan state only, no new scanning: `{to_block, tip, time, schedules: [{address, creator, beneficiary (hex, with *_base58), total_display, claimed_display, claimable_display (with the unit, e.g. "1,000 LEZ"), next_unlock_ms, status}]}`; status is `unvested` (nothing claimable now, more to come), `claimable` or `closed` (all claimed, or cancelled with nothing left). Times use the computer's clock. |
| `resolve_name(name)` | An LNS name through the network's LNS registry (as the CLI resolves it). The app calls it for an address typed in the payout box, and for a name while the wallet isn't connected; with the wallet connected a name is looked up through the wallet instead (below). |
| `set_accounts(json)`, `claim_call(id)` | Names Wallet mode: the accounts Names granted, and a public LEZ claim built as a Names `propose_call` (program, accounts, instruction, summary). |
| `claim_call_to(id, to)` | The same public claim paid to `to`, another public account Names granted ("Public/<id>"); the beneficiary still signs, and a token holding `to` lacks is set up by `to` first (module 0.8.2). |
| `create_call(params)`, `cancel_call(id)`, `irrevocable_call(id)`, `signal_call(id, index)`, `transfer_call(id, new_beneficiary)` | Names Wallet 0.18+ mode: the same change built as a Names `propose_call` (`{program, accounts_json, instruction_hex, summary, caller}`); the person approves it in Names, choosing `caller`. |

**Two deployments (2026-12-10).** New schedules go to the network's Vest program
(`programs.vesting`: Ag79c on Logos's token program FWX7CE on the testnet). An earlier deployment
listed in `programs.vesting_legacy` (H4BEP7, on its own token program DtFUN7) keeps its schedules:
`list()`, `discover()`, `incoming()` and `import_schedule()` read both, and every call that takes a
schedule id reaches the right program. An earlier deployment's schedules have ids from
1,000,000,000 up (`EARLIER_ID_BASE` × its place in the list + its own id), and their rows carry
`earlier: true`, `number` (its own id), `program` and `token_program` (every row carries the last
two). Each deployment has its own id map and its own scan state (`vesting-discover.json` for the
network's own program, `vesting-discover-<program>.json` for an earlier one; the first deployment's
old scan is kept as its earlier one's). `create_call` builds for the network's own program only; if
Settings name an earlier program, it is refused in words that name the current one. The app marks
those rows "Earlier Vest (VESTTEST)" and refuses a built call whose `program` isn't the row's.

When using **Names Wallet** (the default signer), the app talks to the person's wallet through
the **Names Wallet SDK** 1.1.0: `qml/NamesWallet.qml` and `qml/NamesWalletSDK.mjs`, copied
unchanged from the Names repository's `sdk/qml/` (as the kit is copied; `logic.test.mjs` checks
their hashes, so a new copy is a deliberate change). Vest never names a wallet module: the SDK
finds the wallet among Basecamp's installed packages (`getWallet`: Names, or another wallet that
declares the SDK; with several, the person chooses once and Vest remembers it; Settings shows the
wallet in use and can change it). The SDK makes every wallet call (`get_config`, `request_access`,
`granted_accounts`, `account_balances`, `propose_call`, `propose_private_call`, `request_status`,
`cancel_request`, `drop_access`, `resolve`), retries busy ones on a timer each, never sends a proposal twice, says
each state in plain words, and takes the person to the wallet with Basecamp's navigation intent
(`basecamp.apps.launch`, declared in `metadata.json` `uses`); the wallet brings them back once the
request is answered. With Names Wallet connected, an LNS name typed in the payout box is looked up
through the wallet's own `resolve` (`wallet.resolve`), and the schedule is made for the account
it found.

When using a **LEZ wallet folder** instead (chosen from the top banner or Settings), Vest's core
module opens the local `storage.json` folder directly with an optional password kept in memory
only. Every write shows Vest's own confirmation sheet first (with estimated fee, gas check, and
privacy disclosure for private claims); non-private writes run on a background worker thread via
`wallet_send_start` / `wallet_send_status`, and private claims prove in the background via
`claim_private_start` / `claim_private_status`. **Trade-off:** Names Wallet keeps your keys in its
own app and shows its own approval screen for every transaction; a LEZ wallet folder is opened by
Vest itself so Vest can sign directly without installing another app. Vest keeps only its own words
in `logic.mjs`. The Names SDK reference: Names `docs/wallet/PROVIDER-SDK.md`, "Drop-in SDK for
apps", where Vest is the worked example.

The acting account is never chosen by the view: it is the schedule's beneficiary (claim,
transfer), cancel authority (cancel, make irrevocable) or milestone authority (signal), and the
chosen signer must hold its key. Accounts may be typed as hex, base58 (`Public/…` too) or an LNS
name; the module resolves names and its answer says what each resolved to.

## Network

With no network file, the module uses its built-in profile (`module/core/network/lez-testnet.json`,
format `names-network/1` + v2 keys): the official LEZ v0.4.1 testnet (`https://testnet.lez.logos.co`,
chain `41b5a00a…6300`), this program's deployment there, the canonical token program, and the LNS
registry. A network file (`names-network/1` or `/2`, LEZ 0.4) replaces it;
single fields can be overridden in Settings. Before anything is read or sent the module checks
the RPC's `getChannelId` against the chain id; an RPC other than the network's needs its chain id
unless it is local (`127.0.0.1`).

## Build and test

```sh
node --test miniapp/logic.test.mjs                 # the view's logic
cargo test -p vesting-module-core                  # module core unit tests (JSON ledger + mocked RPC)
cargo build -p vesting-module-core --features lez  # the chain build of the module's core
```

The Basecamp packages build with nix (directly from a git checkout, as the catalog builds them):

```sh
(cd miniapp/module && nix build .#lgx-portable)
(cd miniapp && nix build .#lgx-portable)
```

`miniapp/module/flake.nix` pulls the repository crates (`core`, `sdk`, `program`, `vendor`,
`networks`, `miniapp/module/core`) into `rust-lib/vest/` during the build via its `vest-repo`
input (`path:../..`), and `miniapp/flake.nix` takes `vesting` from `path:./module`. To build from
a copy synced to a machine without git, `miniapp/module/stage.sh <dir>` still produces standalone
`<dir>/module` and `<dir>/app` folders:

```sh
miniapp/module/stage.sh /tmp/vest-stage
(cd /tmp/vest-stage/module && nix build .#lgx-portable)
(cd /tmp/vest-stage/app && nix build .#lgx-portable --override-input vesting path:/tmp/vest-stage/module)
```

`module/rust-lib/Cargo.lock` is the workspace's lock plus the module's own two crates. Loading and
clicking through: [`docs/BASECAMP-TEST.md`](../docs/BASECAMP-TEST.md).

`tools/loadcheck.py <plugin.dylib> <Basecamp Frameworks dir>` checks a built module plugin
loads: it lists every undefined symbol nothing provides (the plugin links with
`-undefined dynamic_lookup`, so a missing library only shows at load) and dlopens it.

`tools/render.py` renders `qml/Main.qml` offscreen at 1250x700 with a stand-in vesting module,
wallet and package list (60 scenarios: first run, connecting, Names missing or on another
network, read-only with no wallet installed, a wallet that speaks another SDK version, two wallets
to choose from and the choice in Settings, the guides, no schedules, a schedule, public claim
confirmation with and without fee estimate, a claim waiting in Names and its result, create, the
payout box's lookup of an address and of a name through Names, the cancel confirmation, settings,
two-deployment and `TKNA` narrow views, a saved wallet folder locked after restart, wallet-folder
setup, wallet-folder public claim confirmation, wallet-folder private claim confirmation covered
and short of gas, wallet-folder proving, and wallet-folder background sending) and fails on any
QML error.

The screen uses the shared kit in `qml/kit/` (Look, Action, PageHeader, Field, DateTimeField,
FactRow, TechDetails, Tick, Link, RunsOn, BackButton), copied unchanged from the Program Registry browser
(jefdiesel/lez-program-registry `guide-ui`, `registry_browser/qml/kit/`): one left-aligned column
at most 680 px wide, 56 px from the window's edge, as in the Names Wallet. Local changes, all in
`DateTimeField` (worth sending back to the registry's kit): since 0.6.3 Done also takes hours and
minutes typed without pressing Return; the calendar fits a narrow field (`room`, `panelRight`), and
its Hours and Minutes boxes line up.

## Known limits

- Do not use the same LEZ wallet folder in another app or CLI at the same time as Vest; concurrent writers to `storage.json` can race or leave stale private state.
- Batch creation (`create_batch`) remains CLI-only; the app creates one schedule per transaction.
- In wallet-folder mode, public claims pay the schedule's beneficiary account directly (`claim_call_to` to another public account is Names Wallet mode only).
- The module answers one call at a time; wallet-folder writes (`wallet_send_start` / `wallet_send_status`) and wallet-folder private proving (`claim_private_start` / `claim_private_status`) run on background worker threads so polling and UI reads stay responsive.
- Schedule ids are local to the module's data folder. Vest discovers schedules automatically from the chain (`discover`); the schedule code (**Unvested**, **Add a schedule by code**) stays as a fallback.
- Display maths use the module's chain time and match `vesting-core` exactly (fixed cases from `core/tests/unit.rs` in the Node tests; a decimal-limb fallback where QML has no BigInt).
- Only the beneficiary address is public at creation (as the RFP specifies); commitment-based anonymous beneficiaries are not offered.
