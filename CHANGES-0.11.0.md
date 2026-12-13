# Vest 0.11.0 (app) / 0.10.0 (module) *(unreleased; last published release is 0.10.6)*: read-only without a wallet, and a signer picker

Vest now opens directly on a working read-only view even when no wallet is installed, and lets you choose between **Names Wallet** (default when installed) and a local **LEZ wallet folder**.

## What you notice

- **Opens without a wallet (read-only view).** If no wallet is installed, Vest no longer stops on a full-screen "Vest needs Names Wallet" card. Schedules load and open directly from the chain, and scans start as soon as the chain is readable. A compact banner at the top offers **Connect Names Wallet** and **Use a LEZ wallet folder**. Every action that needs a signer says plainly that a signer is needed, with the same two choices.
- **Names Wallet stays the default and now shows a numeric fee estimate on public claims (RFP U4).** When Names Wallet is installed and connected, every Names flow behaves as in Vest 0.10.6, and the public-claim confirmation sheet now also quotes the estimated network fee as a number (via `pre_claim_summary` using head `getFeeState` and the paying account's balance), followed by the Names Wallet approval sentence and the fee check line (enough LEZ or exact shortfall). If the quote fails or times out, it shows `"Couldn't estimate the fee just now. Names Wallet shows it before you approve."` without blocking the claim.
- **Use a LEZ wallet folder (banner and Settings).** Enter a folder path (hint `~/.lee/wallet`) and an optional password, then press **Open**. The password is kept in memory inside the `vesting` module only: never in settings, never in logs, never in errors, and never in QML storage. Missing folder, wrong password, locked folder, and wrong network each give one plain sentence. A one-line warning reminds you not to use the same wallet folder in another app at the same time. **Stop using this folder** (and switching back to Names Wallet) drops the opened wallet and wipes the password from memory.
- **Restarting with a saved wallet folder.** Vest no longer resets a saved wallet folder on startup. After a restart with no password in memory, an encrypted wallet folder shows as "Wallet folder locked: enter the password to use it." (not an error), while schedules stay readable from the chain.
- **Confirmation sheets before every wallet-folder write.** Nothing is signed on one click:
  - Public claims run `pre_claim_summary` and show the claimable amount and estimated fee before calling `claim_public`.
  - Private claims run `pre_claim_summary` with the private target and show the amount, estimated fee, gas check (blocked with the exact shortfall if uncovered), and the full privacy disclosure from the module before proving starts.
  - Create, cancel, make permanent, unlock milestone, and transfer each show a confirmation sheet stating what will be sent and from which account before sending.
- **Non-blocking private-claim proving in wallet-folder mode.** Module 0.10.0 adds `claim_private_start` (returns a job id at once) and `claim_private_status` (returns `running`, `done` with tx hash, or `failed` with the reason). While proving runs, Vest shows "Proving on this computer; this takes 5–10 minutes. Keep Vest open." with live elapsed time.
- **Background wallet-folder sends (`wallet_send_start` / `wallet_send_status`).** Every wallet-folder send (create, public claim, cancel, make permanent, unlock milestone, transfer) now runs in a background worker thread instead of blocking the module's main thread while waiting for block inclusion. Vest polls every 5 s, shows `"Sending… waiting for the network to include it. This can take a few minutes. Elapsed: …"` (and `"Still sending; checking again…"` if a status poll times out, without dropping the job), keeps reads (`list`, `accounts`, `now`, `discover`, `settings`) responsive from the chain and cached accounts, refuses concurrent wallet writes and signer/folder/network changes while a send runs, resumes an active send on reopen, and immediately refreshes accounts and schedules once a send or private claim finishes.
- **Live testnet responsiveness fixes.** The read-only view now opens after 3 s if Names Wallet does not answer; the background scan pauses while the wallet folder is writing; wallet write waits were raised before moving sends to background polling; and if the payee address check times out while the module is busy, Vest says `"Couldn't check this just now. Vest will check again when you create."` (allowing a valid address to proceed and validate on create) and `"Couldn't look up this name just now. Try again in a moment."` for an LNS name instead of claiming the address is invalid.
- **Token parity in wallet-folder mode.** Module 0.10.0 enables `check_token` and `token_holdings` in wallet-folder mode (including earlier deployments), and adds `close_wallet`.

## Known limits

- **Concurrent wallet folder use:** Do not open the same LEZ wallet folder (`storage.json`) in another app or CLI while Vest is writing to it; concurrent writers can race or leave stale private state.
- **Security trade-off:** Names Wallet keeps keys in its own app and shows its own approval screen before signing. A LEZ wallet folder is opened directly by Vest's `vesting` core module, with confirmation shown inside Vest.
- **Public claims to another public account:** Claiming to a different public account (`claim_call_to`) is available in Names Wallet mode; in wallet-folder mode public claims pay the schedule's beneficiary account directly.
- **Batch create:** Batch schedule creation remains CLI-only (`vesting create-batch`).
- **Wallet-folder send wait time:** A send through a wallet folder waits for the network to include it (which can take several minutes on the testnet); Vest stays usable meanwhile and shows the elapsed time.
- **Local proving time:** Private claims prove on this computer (5–10 minutes on a recent Mac). Keep Vest open until the result appears.
- **Closing Vest during a private claim's proof:** Closing Vest during a private claim's proof stops it; if that lands after the network accepted the claim but before the wallet saved, the wallet folder may not record the private note until it syncs again.
- **Background scan while proving:** While a private claim proves, schedules found by the background scan are saved after the proof ends.

## Tests

- `miniapp/logic.test.mjs`: 432 pass (including read-only visibility, signer banner, wallet-folder errors, public/private fee checks, Names-mode public fee estimate & non-blocking fallback, proving progress, background wallet-folder send polling/status/locks, busy payee checks, confirmation sheets, QML/module/render invariants).
- `sdk/qml/VestSDK.test.mjs`: 22 pass (now run in CI via `.github/workflows/e2e.yml`).
- `web/viewer/test/logic.test.mjs`: 16 pass.
- `miniapp/tools/render.py`: 60 offscreen QML scenarios (local; requires Qt 6 `qml` + `Logos.Theme`).
- Rust unit & program tests: 13 new tests in `miniapp/module/core` (including `NamesBackend` public-claim fee quoting), plus new PR3 (`sdk/src/lez.rs`), R2, and R3 (`program/tests/events.rs`) tests; live wallet-folder round on current program `Ag79c…` recorded in [`docs/live/basecamp-wallet-folder-20261213.md`](docs/live/basecamp-wallet-folder-20261213.md).
