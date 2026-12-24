# Vest 0.11.0 in Basecamp: install and click-through test

What this checks:
1. Loading Vest (`vesting 0.10.0` + `vesting_ui 0.11.0`) from the git repository with **no other app installed**, opening on a working read-only view against the official LEZ testnet (`lez-testnet`, `https://testnet.lez.logos.co`).
2. **Names Wallet** (the default signer): connecting, public & private claims, payout LNS name lookup, creating, cancelling, and unlocking a milestone — identical to 0.10.6.
3. **LEZ wallet folder** (the built-in folder signer): opening a local folder, error messages (missing folder, wrong password, wrong network), locked state after restart, confirmation sheets before every write (public claim, private claim with fee/gas check/disclosure and 5–10 min background proving, create, cancel, permanent, milestone, transfer), and **Stop using this folder**.

**Choosing between signers:** Names Wallet keeps your keys in its own app and shows its own approval screen for every transaction; Vest never sees a key when using Names Wallet. A LEZ wallet folder is opened by Vest itself so you can run Vest standalone without installing another app, with the trade-off that Vest holds the unlocked wallet in memory while you use it. Never use the same wallet folder in another app or CLI at the same time as Vest.

Every write below is a real transaction on the official LEZ testnet (`lez-testnet`, `https://testnet.lez.logos.co`) with small amounts. Run it on a test Basecamp with nothing else at stake.

Recorded runs:
- **Current program (`Ag79c…`, LEZ v0.4.1 testnet, Vest 0.11.0 wallet-folder signer, 2026-12-13):** `docs/live/basecamp-wallet-folder-20261213.md`.
- **Earlier program (`H4BEP7…`, LEZ v0.4.1 testnet, Vest 0.8.1–0.9.4 + Names Wallet, 2026-12-07 to 2026-12-09):** `docs/live/basecamp-private-claim-20261207.md` and `docs/live/basecamp-app-tests-041.md`.
- **Historical rc3 run (2026-11-20):** `docs/live/basecamp-clickthrough-20261120.md`.

## 0. Build and install from the git repository (no other app needed)

```sh
git clone https://github.com/jefdiesel/vest.git   # or use your local checkout
cd vest
(cd miniapp/module && nix build .#lgx-portable)
(cd miniapp && nix build .#lgx-portable)
```

1. In Basecamp, open **Package Manager → Install Local Package**:
   - Install `miniapp/module/result/vesting-0.10.0.lgx` first.
   - Then install `miniapp/result/vesting_ui-0.11.0.lgx`.
2. Open **Vest** from the sidebar (orange icon with a white **v**).
3. If it says the Vest module isn't installed, the core module didn't load: stop and collect Basecamp's log.

(To build from a copy synced to a machine without git, `miniapp/module/stage.sh <dir>` still produces standalone `<dir>/module` and `<dir>/app` folders; see [`miniapp/README.md`](../miniapp/README.md).)

## 1. Read-only view (with no wallet installed)

1. Open **Vest** with no wallet installed (or without connecting one).
   - Expected: no blocking `"Vest needs Names Wallet"` card. The header shows `Runs on LEZ testnet`, and a compact top banner offers **Connect Names Wallet** and **Use a LEZ wallet folder**.
   - Schedules start scanning from the chain right away (a quiet progress line shows `Looking for schedules on the chain… block X of Y`).
2. Open any schedule (or add one by schedule code under **Unvested → Add a schedule by code**).
   - Expected: schedule details, claimable amount, dates, and **Copy schedule code** all work.
3. Look at actions that require signing (Claim, Transfer, Create schedule, Cancel / Make permanent / Unlock milestone).
   - Expected: every write action is visible and says plainly that a signer is needed, with **Connect Names Wallet** and **Use a LEZ wallet folder** choices. Nothing sends or errors silently.

## 2. Names Wallet (default signer — regression check)

Requires **Names** installed, opened once, on **lez-testnet** (`https://testnet.lez.logos.co` in Names: Settings → Network), with a public account holding enough integer LEZ for fees (`native_decimals: 0` on `lez-testnet`: ~500,000–750,000 LEZ per public write/claim; ~6,200,000 LEZ reserve for a private claim). Names `0.18+` supports native LEZ writes; `0.20+` adds private claims; `0.21+` adds canonical token schedules; `0.22+` pre-ticks the signing account (`call_prefer`).

1. **Connect:** Press **Connect Names Wallet** in the banner (or Settings). Basecamp switches to Names; tick your public account and press **Approve**. Basecamp returns to Vest; the banner disappears and your schedules load.
   - Negative check: Settings → **Disconnect Names Wallet**, then **Connect** and **Reject** in Names. Expected: `"You declined the connection in Names Wallet. Nothing was sent."` Connect again and approve.
2. **Receive (public claim):** Open a claimable schedule, choose **My public account**, press **Check claim**. Verify the sheet shows the claimable amount, numeric estimated fee (plus the Names Wallet approval note, or the non-blocking fallback if estimation fails), and fee check line. Then press **Claim in Names Wallet** and approve in Names.
   - Expected: `"Waiting for you to approve…"` → `"Claimed … LEZ · tx …"`, and Claimed goes up.
   - Negative check: paste an LNS name under **Add a schedule by code**; expected plain message saying it is a person's LNS name, not a schedule.
3. **Receive (private claim, Names 0.20+):** Choose **A private account** (share one if prompted), press **Check claim**, verify estimated fee, gas reserve check, and privacy disclosure, then press **Claim privately** and approve in Names.
4. **Payout LNS lookup:** On **Paying out**, type a registered LNS name (`Pays <name> · <address>`), an unregistered name (`No one holds the LNS name …`, red, Create stops), and a raw address (`Pays the address …`).
5. **Paying out (Create / Milestone / Cancel) & two-deployment split:**
   - Create an **Evenly** schedule with whole-integer LEZ (e.g. `1000` LEZ, start yesterday, end in 2 days) to your Names account. Verify balance pre-check, Names approval, and receipt card with **Copy schedule code**. Verify it is created under current program `Ag79c…` (while any existing `H4BEP7…` schedules stay marked **Earlier Vest** and allow read/claim/cancel only).
   - Create a two-milestone schedule (`300` and `700` LEZ), press **Unlock milestone 1**, then **Cancel schedule**. Confirm both in Names and check status lines.
6. **Settings check:** Settings shows **Names Wallet** active and names the wallet in use.

## 3. LEZ wallet folder signer

Prepare a **dedicated** test LEZ wallet folder (e.g. `~/.lee/vest-test-wallet`, not open in any other app or CLI at the same time) with a public account holding enough integer LEZ for small schedules + fees (e.g. `20,000,000`–`30,000,000` test LEZ), and a private account for the private claim test.

1. **Setup & error checks:** Press **Use a LEZ wallet folder** in the banner (or Settings).
   - Check the one-line warning is visible: do not use the same wallet folder in another app at the same time.
   - Enter a missing path (e.g. `/tmp/does-not-exist-vest`) and press **Open**. Expected: `"No LEZ wallet folder found at that path."`
   - Enter an encrypted folder path with the wrong password (`"pw"`) and press **Open**. Expected: `"Wrong password for this wallet folder."` and the password does not appear in the message or logs.
   - Enter the valid test folder path and real password, press **Open**. Expected: folder opens, banner clears, accounts and schedules load, and Settings shows the wallet folder active.
2. **Locked after restart:** Quit and reopen Basecamp (or reload Vest).
   - Expected: Vest remembers the wallet folder path and shows a **locked** banner (`Wallet folder locked: enter the password to use it.`) — not a red error — while schedules stay readable. Enter the password and press **Unlock** to resume signing.
3. **Public claim (confirmation sheet & background send):** Open a claimable schedule for your folder's beneficiary, choose **My public account**, press **Check claim**.
   - Expected: `"Checking…"` at once, then Vest's own confirmation sheet showing the claimable amount, beneficiary account, estimated fee, and `"Fee check: ok (holds …)"` (or, for a LEZ claim smaller than its fee, `"The fee is more than this claim: …"` with **Claim** still on; or an exact shortfall blocking the **Claim** button when the paying account holds too little LEZ). Nothing is signed until you press **Claim**.
   - Press **Claim**; verify the background progress line (`"Sending… waiting for the network to include it. This can take a few minutes. Elapsed: …"`) while the UI stays responsive, then the tx hash and updated Claimed amount.
4. **Private claim (gas check, disclosure, non-blocking proving):**
   - **Short of gas:** On an account with too little LEZ for the private claim fee reserve, choose **A private account** and press **Check claim**. Expected: sheet shows exact shortfall and blocks claiming.
   - **Covered:** On a funded beneficiary account, choose **A private account** and press **Check claim**. Expected: sheet shows claimable amount, estimated fee, leftover balance, and the full privacy disclosure from the module.
   - Press **Claim privately**. Expected: UI stays responsive (does not freeze), shows `"Proving on this computer; this takes 5–10 minutes. Keep Vest open."` with ticking elapsed time, and ends with the transaction hash (or plain failure reason).
5. **Create, milestone, cancel, make permanent, transfer (confirmation sheets & background sends):**
   - On **Paying out**, fill a small **Evenly** schedule (whole-integer LEZ, e.g. `1000`, or a canonical token schedule) and press **Create schedule**. Expected: Vest shows its own confirmation sheet naming what will be sent and from which account before signing; after confirming, shows `"Sending… waiting for the network to include it. This can take a few minutes. Elapsed: …"` without freezing, then the receipt card (on current program `Ag79c…`).
   - Under *Schedules you manage*, test **Unlock milestone**, **Cancel schedule**, **Make permanent**, and (on a transferable schedule) **Transfer beneficiary**: each opens Vest's confirmation sheet first before sending in the background.
6. **Stop using this folder:** Open **Settings → Stop using this folder**.
   - Expected: Vest drops the opened wallet and in-memory password and returns cleanly to read-only (or Names Wallet if you choose to connect it).

## 4. What to send back

The result lines and tx hashes of sections 2 and 3, a screenshot of the read-only banner (section 1), the wallet-folder confirmation sheet and proving progress (section 3), and anything red the steps don't expect. If a call never answers, include Basecamp's log for the `vesting` module.
