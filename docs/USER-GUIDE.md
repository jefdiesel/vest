# Vest: the guide

Vest pays tokens out over time. Someone **paying out** locks tokens in a schedule for another
person; the person **receiving** claims them as they unlock. LEZ is the coin; Logos is the
network.

Vest opens on a working read-only view even with no wallet installed: it reads schedules directly
from the chain and lets you open them, check balances and dates, and add schedules by code. When
you want to claim, create, cancel, or manage a schedule, choose one of two signers from the top
banner or **Settings**:

- **Names Wallet** (the default when installed): you choose which accounts Vest may see, and you
  approve every payment and claim in the Names app. (Another wallet that implements the Names
  Wallet SDK works the same way; with more than one installed, Vest asks once which to use, and
  Settings can change it.)
- **A LEZ wallet folder**: point Vest at a local wallet folder (such as `~/.lee/wallet`) and enter
  its password if it is encrypted. Vest signs directly after showing its own confirmation sheet for
  every action.

**Choosing between them:** Names Wallet keeps your keys in its own app and shows its own approval
screen for every transaction; Vest never sees a key when you use Names Wallet. A LEZ wallet folder
is opened by Vest itself, so you can run Vest alone without installing another app, with the
trade-off that Vest holds the unlocked wallet in memory while you use it. Never use the same wallet
folder in another app or CLI at the same time as Vest.

This guide follows the app. The same steps are on Vest's first screen, and one click away under
**Steps**, top right.

## Before you start

### Loading Vest from the git repository (no other app needed)

Vest `0.11.0` (`vesting` `0.10.0`) is unreleased in this tree and built from source below (the last
published release with downloadable `.lgx` assets is `0.10.6`):

```sh
git clone https://github.com/jefdiesel/vest.git
cd vest
(cd miniapp/module && nix build .#lgx-portable)
(cd miniapp && nix build .#lgx-portable)
```

In Basecamp, open **Package Manager → Install Local Package** and install
`miniapp/module/result/vesting-0.10.0.lgx` first, then `miniapp/result/vesting_ui-0.11.0.lgx`.
Open **Vest** from the sidebar. No other app is required: Vest opens on the official LEZ testnet
(**lez-testnet**, `https://testnet.lez.logos.co`) in read-only mode right away.

**Two deployments on `lez-testnet`:** Every new schedule is created on the current Vest program
`Ag79c…` (using Logos's official token program `FWX7CE…`). Schedules created earlier on the first
deployment `H4BEP7…` (on its own token program `DtFUN7…`, VESTTEST) still appear in Vest marked
**Earlier Vest** so you can read, claim, and cancel them.

### Connecting a signer

- **Option A — Names Wallet (default):** Install **Names** in Basecamp, open it once so it has a
  wallet, and make sure Names Wallet is on **lez-testnet** (`https://testnet.lez.logos.co`, in
  Names Wallet: Settings, Network). Press **Connect Names Wallet** in Vest's banner (or in
  Settings). Vest opens Names with the request, you tick the accounts you use for vesting and
  approve, and Names brings you back to Vest. You can take this back in Names at any time.
- **Option B — LEZ wallet folder:** Press **Use a LEZ wallet folder** in Vest's banner (or in
  Settings). Enter the folder path (hint: `~/.lee/wallet`), enter the password if the folder is
  encrypted, and press **Open**. The password is kept in memory only — it is never written to
  settings, logs, or error text. After restarting Basecamp or Vest, a saved wallet folder shows as
  **locked**; enter its password to unlock it again. Press **Stop using this folder** in Settings at
  any time to drop the opened wallet and clear the password from memory.

Amounts are in LEZ, or in the token's own units for a token schedule. Dates are set in a calendar:
press **Starts**, **Cliff** or **Fully unlocked** and pick the day, hour and minute in your local
time.

---

## Where tokens come from and go to

This is how the chain works. It is the token program's rule on Logos:

- **One token per account.** Each public token account holds only one kind of token.
- **One fixed account per owner and token.** Each owner has one fixed account for each token. Its address is fixed by the owner and the token.
- **Public claims.** When you claim a token publicly, Vest sends it to an account in your open wallet that already holds that token. If none holds it yet, Vest uses the beneficiary's fixed account for that token. With the CLI or a wallet folder, if the payer and the beneficiary are accounts in the same wallet folder, that existing holding can be the payer's account — the destination is always printed before sending; give the beneficiary its own token account first (`vesting token-account <definition> --owner <beneficiary> --create` or `vesting token-init`) to keep them apart.
- **One-time set-up.** If the beneficiary's fixed account does not exist yet, Vest sets it up once with one approval (about 471,000 LEZ) before your first claim (about 770,000 LEZ). Later claims for that token go straight to it.
- **Paying out.** The payer funds token schedules from an ordinary token account — a normal wallet account that holds the token. A fixed account has no key of its own, so it cannot sign a create.

## Receiving tokens

1. **Open Vest (read-only by default) and choose a signer when ready to claim.** You can browse
   schedules right away with no wallet; to claim or transfer, pick **Connect Names Wallet** or
   **Use a LEZ wallet folder** from the top banner or **Settings**.
2. **Your schedules appear here by themselves**. Once connected (or while reading the chain), Vest
   looks on the chain for schedules paying your accounts. While it reads, a quiet line says "Looking for schedules on
   the chain… block X of Y"; when one arrives it says "New: 1 schedule from alice". The menu on the
   left sorts them:
   - **Claimable**: schedules with something to claim now (the number is how many).
   - **Unvested**: schedules paying you later, with the total, who pays and "Nothing to claim
     until <date>". Finished ones (fully claimed, or cancelled with nothing left) are listed
     there too, under *Finished*.
   - **Paying out**: schedules you created, and **New schedule**.
   - **Settings**.
   In a narrow window the menu is a row at the top. A schedule missing? Ask the person paying you
   for its **schedule code** and paste it under **Unvested**, **Add a schedule by code**. If you
   paste something else, Vest says why in plain words. Any token schedule made with a token program
   other than the network's canonical token program is hidden and never imported; Vest shows a plain
   notice (`"Hid N schedule(s): Vest only accepts tokens made with the network's token program."`,
   never a silent drop).
3. **See what you can claim now and when the rest unlocks**. Choose a schedule: Vest shows what you
   can claim now, what you have claimed, what is still locked, and when the rest unlocks. A
   cancelled schedule says when it
   was cancelled and what went back; what had unlocked before the cancel is still yours to claim.

   **From** shows who made the schedule. **Show** reveals the full address, **Copy** copies it, and
   **Open in Names** opens that name or address in Names Wallet when it is connected. For a token
   schedule, the **Token** row shows `<name> · <id>` with **Copy token id**. The **Schedule code**
   row has **Copy schedule code** (which carries the token id for token schedules, while old bare
   schedule codes remain readable).
4. **Claim to your public or private account**.
   - **Receiving a token publicly (one fixed account per owner and token):** On LEZ each account
     holds at most one token under the network's token program, so Vest never asks you to choose a
     public account for a token. The rule is the same on **all wallets** (Names Wallet and LEZ
     wallet folder):
     - If your beneficiary account, its fixed receive account (ATA, derived from the network's
       `programs.ata` program), or an existing ordinary account in your wallet already holds that
       token, public claims go straight to it automatically (signed by the schedule's beneficiary
       account).
     - If you do not have an account for that token yet, pressing **Check claim** opens one sheet:
       **"Set up your account for `<token>`"**, showing the token id (with **Copy**), your fixed
       receive address (with **Copy**), and the set-up fee. One approval creates your fixed account
       in a single transaction (`ata_core::Message::Create`), and the claim follows. If the set-up
       lands and the claim does not, pressing **Check claim** again sees the fixed account on chain
       and runs only the claim. (In Names Wallet mode, if the connected Names module cannot sign an
       ATA Create call, the sheet shows `"Open Names Wallet > Tokens and add <token> once, then
       claim here"` with the token id and **Copy**.)
     - You can also set up a token's fixed account ahead of time with **Add token** in **Settings →
       Tokens** or **Paying out**.
   - **My public account** (LEZ schedules): pays your own public account in the open. Anyone can see
     the amount and where it went; inclusion can take 10+ minutes on this network. In both
     wallet-folder mode and Names Wallet mode, Vest estimates the network fee and checks whether the
     paying account covers it (if the estimate is unavailable in Names Wallet mode, Vest says so
     without blocking and Names Wallet shows the fee on its approval screen).
   - **A private account** (for both LEZ and token schedules): keeps its private-account choice and
     pays a one-time address that only your wallet can link to your private account (no pre-existing
     holding is needed for a private token claim). Your public beneficiary account still signs the
     claim and pays the network fee. Before you confirm, Vest simulates the claim (through Names
     Wallet `0.20+` in Names mode, or directly inside the `vesting` module in wallet-folder mode)
     and shows the estimated network fee (`About … (at most …)`), whether your public account holds
     enough LEZ for the fee reserve (and the exact amount to add if it is short, blocking the claim),
     what will be left in the paying account (`Leaves about …`), a note that a private claim costs
     about that much whatever the amount because it pays for the proof (for LEZ schedules, comparing
     against ~500,000 LEZ for a public claim, and noting `"For a claim this small, claiming publicly
     is cheaper."` when the claim is smaller than the fee), and the privacy disclosure.
     In Names Wallet mode, if you have not shared a private account with Vest yet, press **Share a
     private account** to tick one in Names Wallet.
5. **Confirm and send.**
   - **With Names Wallet:** Press **Claim in Names Wallet** (or **Claim privately**); Vest opens
     Names, which shows what will be signed and the network fee. Approve it there; Names brings you
     back to Vest.
     - For a **public claim**, it lands once included (or shows `"Sent; waiting for its block."`
       while Vest waits for confirmation).
     - For a **private claim**, Names Wallet proves the claim on this computer first: about 5 to 10
       minutes on a recent Mac. Vest shows how long proving has run and you can keep using Basecamp
       while it works. On the first private claim on a computer, Names Wallet may ask to approve a
       one-time ~100 MB download for its proving tool; Vest shows a line and an **Open Names
       Wallet** button until that finishes.
     You can withdraw a pending request (and a private claim until it is being sent).
   - **With a LEZ wallet folder:** Nothing is signed on one click. Vest shows its own confirmation
     sheet first, and every wallet-folder write runs in the background with a progress card so the
     UI never freezes:
     - For a **public claim**, the sheet shows the claimable amount, beneficiary account, estimated
       fee, and fee check before you press **Claim**. While preparing and waiting for block
       inclusion, Vest shows `"Preparing and signing… (about 30 s)"` and then `"Sent · transaction …
       · waiting for the network to include it (10+ minutes on this network)"`.
     - For a **private claim**, the sheet shows the claimable amount, estimated fee, whether your
       public account covers the fee (blocking the claim with the exact shortfall if it is short),
       and the full privacy disclosure from the module. After you press **Claim privately**, Vest
       proves the claim in the background and shows `"Proving on this computer; this takes 5–10
       minutes. Keep Vest open."` with elapsed time until the transaction lands.

**They can hand it to someone else.** If the schedule was made transferable, you can hand what is
still to unlock to another account. Names Wallet approves it for native LEZ schedules (0.18+) and
canonical token schedules (0.21+); a LEZ wallet folder supports both LEZ and canonical token
schedules after showing Vest's confirmation sheet.

## Paying out

1. **Choose a signer** (**Connect Names Wallet** or **Use a LEZ wallet folder**).
2. **Choose who, how much and the schedule** on **Paying out**:
   - **Evenly**: it unlocks a little every moment, evenly, from the start date to the end date.
   - **Cliff, then evenly**: nothing unlocks before the cliff date; at the cliff, everything
     earned so far unlocks at once; after that it keeps unlocking until the end date.
   - **Milestones**: each part unlocks when you (or the person you name) say a milestone was
     reached, not on a date.

   Example: 1,000 LEZ, nothing for a year, then unlocking evenly over the next three years: choose
   *Cliff, then evenly*, pick today in the calendar for **Starts**, one year on for **Cliff** and
   four years on for **Fully unlocked**.

   - **What to pay**: lists **LEZ** and your tokens (every canonical token held across your wallet's
     ordinary accounts and fixed receive accounts plus any token remembered with **Add token**, even
     at zero balance) — never an account picker for tokens. Press **Add token** (here or in
     **Settings → Tokens**) to paste a token definition address; Vest reads its name and total
     supply from the chain, refuses anything not made with the network's token program (*"Vest only
     accepts tokens made with the network's token program."*), sets up your fixed receive account in
     one transaction if it does not exist yet, and remembers the token id in settings. (In Settings,
     **Token program** is locked on pinned networks.)
     - **Paying out a token:** Vest's on-chain `Create` instruction spends from an ordinary account
       holding the token (it cannot spend directly from a fixed receive account / ATA without
       changing the on-chain program). If multiple ordinary accounts hold the same token, Vest picks
       the one with the larger balance automatically and checks its LEZ balance for the create fee
       (plus any sponsor float deposit) in wallet-folder mode, or lets Names Wallet check the exact
       fee on its approval screen. If your tokens sit only in your fixed receive account, Vest shows
       a plain line telling you to move the amount to an ordinary token account first, then create.
   - **Paid from**: for LEZ schedules, choose which public account pays LEZ. For token schedules,
     **Paid from** is a plain read-only line showing which ordinary account will pay (not a choice).
   - **How much**: enter the amount in whole LEZ, in whole units for a listed token (such as `TKNA`),
     or in base units for an unlisted token.
   - **Pay the beneficiary's claim fees from a float you deposit** (token schedules only): tick
     this if you want to fund a LEZ float that pays part or all of the beneficiary's private claim
     fees. Enter the **Float deposit** and **Paid per private claim** amounts in LEZ; Vest shows
     the measured testnet private token claim cost (~5,967,500 LEZ) as a hint. Any unused LEZ in
     the float goes back to you automatically with the last claim (or on a cancel when nothing has
     vested). In program version next, `float-withdraw` (`WithdrawFloat`) exists for the one case
     the automatic refund cannot cover: tokens left unclaimed for more than 365 days after `end`
     (or after cancellation; or, for a milestone schedule, 365 days with no state change; see
     *Known limits* below).
   - **You can cancel it later**: until you make it permanent, you can stop it. What hasn't
     unlocked comes back to you; what has stays theirs. Making it permanent can't be undone.
   - **They can hand it to someone else**: the person receiving can pass the rest of the schedule
     to another account. This is fixed when you create it.
   - **More options**: someone else who may cancel, or who says when a milestone is reached (a
     board, a lawyer). By default that is you.
   - **Who receives it**: their address or LNS name. Vest looks the name up as you type and
     shows who it pays (`Pays alice · 2BhK…fGrD`), or says plainly that no one holds that name.
     With Names Wallet connected, the name is looked up through Names, and the schedule is made
     for the account Names found. Create won't go ahead with a name it can't find; in wallet-folder
     mode, if the address check is busy or times out while you enter a raw valid address, Vest lets
     you proceed and re-checks the address when you create.
   - One person per schedule: batch creation isn't offered in the app yet (see below).
   Before Names opens, Vest checks the paying account's balance (its LEZ balance for a LEZ
   schedule, or its token holding — plus its LEZ balance when sponsoring claim fees — for a token
   schedule). If it cannot cover the schedule, Vest stops with a plain message naming what is
   needed and what the account holds.
3. **Approve it** (in Names Wallet, or on Vest's confirmation sheet when using a LEZ wallet folder
   — the sheet shows what will be sent and from which account before anything is signed).
4. **It reaches them by itself**. Their Vest finds the schedule on the chain and lists it under
   **Unvested** or **Claimable**. If it doesn't show up, press **Copy schedule code** and send it to
   them: they add it under **Unvested**, **Add a schedule by code**.
5. **Later:** on **Paying out**, under *Schedules you manage*: cancel a schedule, make it permanent,
   or unlock a milestone. Every action asks you to confirm first; cancelling and making permanent
   cannot be undone.

**The receipt and sharing the token id.** After a create, a card shows what was made: **Amount**
(plus **Token: `<name> · <id>`** with **Copy** and **Claim fee float** for token schedules),
**From** (who pays), **Receives** (who gets it), **Plan**, **Rules**, **Transaction** and
**Schedule code**. For token schedules, both the receipt and every row in *Schedules you manage*
show `Token: <name> · <id>` with a **Copy** button and the line *"The receiver adds this token in
Vest (Add token) to claim it."* **Copy schedule code** includes the token id
(`<schedule> token:<token_id>`) so the receiver gets both in one paste (old bare schedule codes
remain readable). The card ends with a **Done** button and **Copy schedule code**.

## What each signer supports

With **Names Wallet** 0.18 or later, Names Wallet approves every step of a **LEZ schedule**:
creating, public claims, cancelling, making permanent, unlocking a milestone and transferring.
(Those steps read the network's clock, another program's account, which Names Wallet's program
calls carry since 0.18; Names says "Reads the network clock" when it asks you.) With Names Wallet
0.20 or later (SDK 1.1, `private_call_signer`), Names Wallet approves **private claims** for both
**LEZ and token schedules**. With Names Wallet 0.21 or later (`call_reaches_tokens`), Names Wallet
also approves creating, publicly claiming, cancelling, making permanent, unlocking a milestone, and
transferring **canonical token schedules** (and 0.22+ pre-ticks the signing account).

With a **LEZ wallet folder**, Vest signs creating, public claims, private claims, cancelling,
making permanent, unlocking a milestone, and transferring directly for both LEZ and canonical token
schedules (always after showing Vest's own confirmation sheet, and always in the background with a
progress card so Basecamp stays responsive).

One thing remains CLI-only:

- **Several schedules in one transaction (batch create)**: the app makes one schedule per
  transaction. Use the `vesting` CLI for batch creation.

## Who you trust

On the current `lez-testnet` deployment, **Vest is updatable by its deployer key**: the holder of
that single key can replace the on-chain Vest program code with `program-loader update`, and a
replacement program could move every escrowed native LEZ balance, token escrow, and fee float (as
well as spend balances of users who sign new transactions against it afterwards). This is
deliberate on testnet so fixes can ship. **Before any deployment that holds real value**, the Vest
program must be locked immutable in `program_loader` (after `InitConfig`), and the pinned token
program and ATA program headers must be verified immutable on chain.

Exactly which programs and keys you trust today on `lez-testnet`:

- **Vest program (`Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`) and its deployer header key**
  (same key that ran `InitConfig`; and earlier Vest `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN`
  with its deployer header key): currently updatable; its key holder can replace the program and
  take all escrowed funds.
- **Canonical token program (`FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y`) and its header key**
  (and `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD` on earlier Vest): holds every token escrow.
  Its on-chain immutability flag must be verified before real value is held; if updatable, its
  upgrade key holder has the same power over all token escrows.
- **ATA program (`CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ`) and its header key**: owns every
  fixed receive account (ATA) that receives public token claims. Same immutability requirement
  before real value is held.
- **LEZ system clock program and block producers (sequencers)**: the clock is a system program
  governed by chain upgrades, and block producers supply the block timestamps Vest uses for vesting
  time.
- **RPC endpoint (`https://testnet.lez.logos.co`) and LNS registry
  (`7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U`)**: clients read schedule state and LNS name
  resolutions over unauthenticated JSON-RPC; verify full resolved addresses before confirming.

## Known limits

- **Chain clock trust (V-02).** Vest trusts the chain's block time, like any program on LEZ; not a Vest defect; no question is open with the LEZ team. A wrongly stamped or manipulated block could unlock a time-based schedule early (if stamped forward) or let a `Cancel` take back tokens that had already vested since the last operation (if stamped backward).
- **Shared wallet folders (CLI or LEZ wallet folder).** A public token claim goes to an account in the same wallet that already holds the token. If the payer and the beneficiary are accounts of the same wallet folder, that can be the payer's account — the destination is always printed before sending. Give the beneficiary its own token account first (`vesting token-account <definition> --owner <beneficiary> --create` or `vesting token-init`) to keep them apart.
- **Claims right after a cliff.** The chain's clock runs behind the wall clock (by up to about a block), so a claim made within about a minute after a cliff can still be refused; try again a minute later.
- **Moving claim fees and fee floats (V-04, P-01, P-02).** Fees are paid by the claimer at the price on the day of the claim, and the network's price per step moves over time. On the currently deployed program (`657e2f3`), a fee float set at creation cannot be topped up and returns to the creator only once nothing more can be claimed (so a cancelled schedule with unclaimed vested tokens or an abandoned final claim leaves the unused float locked). **In program version next (not deployed yet):**
  - Anyone can top up an active sponsored schedule's float (`TopUpFloat`, minimum `per_claim`, non-refundable to the payer; any remainder belongs to the creator).
  - The float goes back to the creator **automatically with the last claim** (and immediately on a cancel when nothing has vested), so separate withdrawals "after full claim" or "after cancel once the vested part is claimed" never happen (a later `float-withdraw` / `WithdrawFloat` returns code `29`, no float left). `float-withdraw` (`WithdrawFloat`) exists for the one case the automatic refund cannot cover: tokens left unclaimed for **more than 365 days** after `end` (for linear / cliff-linear schedules), more than 365 days after the recorded cancellation time (for a cancelled schedule with unclaimed vested tokens), or more than 365 days with no schedule state change (for an uncancelled milestone schedule).
  - **Protection for beneficiaries (P-01):** a creator cannot remove the fee float right after cancelling a schedule while vested tokens are still unclaimed — the beneficiary keeps fee sponsorship for a full year after `end` (or after cancellation / last milestone state change). After that 365-day window, the creator can reclaim the unused float; any unclaimed vested tokens remain claimable forever, though the beneficiary would pay their own claim fee (or claim publicly) once the float is withdrawn. Because program version next loads in place at the same program id, this rule applies uniformly to existing and new sponsored token schedules.
  - **In-flight private claims (P-02):** a creator's `WithdrawFloat` or a `TopUpFloat` that lands between proving a private claim and block inclusion (when `float < per_claim`) can cause that in-flight private claim to fail once because the float draw changes; no funds move and the beneficiary simply retries with a fresh proof.
- **Unsignable beneficiaries, claim sinks, and stray deposits (V-05).** Vest's SDK and CLI refuse zero addresses, the schedule's own account, and Vest's program/config accounts as beneficiaries or claim destinations. Naming an irrevocable beneficiary nobody holds a key for, or sending extra tokens directly to a schedule account outside `Create`, locks those funds permanently on the deployed program.

## When something goes wrong

Vest says what happened in one line under the page, and what to do. A few you may see:

- **"Read-only: no signer connected."**: Vest is reading schedules from the chain without a wallet.
  Choose **Connect Names Wallet** or **Use a LEZ wallet folder** from the top banner or Settings
  when you want to claim, create, or manage a schedule.
- **"Names Wallet isn't installed, or isn't open. Install Names from Basecamp's app list, open it
  once, then come back here."**: press *Check again* once Names is open, or choose **Use a LEZ
  wallet folder** instead.
- **"Which wallet should Vest use?"**: more than one wallet is installed; choose one. Vest
  remembers it (Settings, *Use another wallet*, to change it).
- **"Names Wallet is on another network. Switch Names Wallet to lez-testnet (in Names Wallet:
  Settings, Network), then come back."**: change the network in Names Wallet to the official LEZ
  testnet.
- **"Wallet folder locked: enter the password to use it."**: Vest does not store your wallet
  folder password across restarts; enter it in the top banner or Settings to unlock.
- **"Wrong password for this wallet folder."**: check the password and press **Open** again. The
  password is never saved or logged.
- **"No LEZ wallet folder found at that path."**: check the path (for example `~/.lee/wallet`) and
  make sure `storage.json` is inside it.
- **"This network does not match the expected chain or zone. Check Network settings."**: the RPC or
  wallet folder belongs to a different chain or zone than Vest's network setting.
- **"Names Wallet is busy."**: Vest waits and tries again a few times; nothing was sent twice.
- **"The network is busy. Trying again in a few seconds."** / **"Still busy. Try again in a
  minute."**: the network's public entry point limits how often one home can ask; Vest waits and
  retries for you. Nothing was sent twice.
- **"Nothing claimable yet"**: the line says when the next part unlocks.
- **"You declined the claim in Names Wallet. Nothing was sent."**: the request was rejected (or
  expired after 10 minutes); press **Check claim** again when you're ready.
- **"Add at least X LEZ to <account> (it holds Y; the fee reserves Z), then Check claim again."**:
  your public beneficiary account doesn't hold enough LEZ to cover a private claim's fee reserve.
  Add at least that much LEZ to it, then press **Check claim again**.
- **"Names Wallet needs a one-time download to prove private claims on this computer; approve it in
  Names Wallet."**: press **Open Names Wallet** and approve the one-time proving tool download;
  Vest carries on automatically once it is ready.
- **"Vest only accepts tokens made with the network's token program."**: Vest only allows native LEZ
  and tokens issued by the network's canonical token program (pinned once on chain). Custom tokens
  from another token program, or schedules created against another token program, are refused.
- **"That address isn't a Vest schedule. Ask the person paying you for the schedule code (Vest
  shows it after they create it) and paste that here."** An LNS name in **Add a schedule** gets a
  plainer version: it is a person's name, not a schedule. Share the schedule code instead.

The exact details of a failure (for someone helping you) are under **Technical details**, under
the message.

## For developers

The command line (`vesting`, in `cli/`) does everything the app does, against a JSON file for
practice or the network with `--profile lez-testnet` (or `--network`) and `--wallet`; `README.md`
has every command.

**Claiming without Basecamp or the Vest app:** schedules never expire, only the beneficiary's key
can claim, and nothing of ours has to be running. Exact `vesting` CLI commands and raw IDL
instructions (`idl/vesting.spel.json`) for claiming with any other LEZ tool are in
[`docs/CLAIM-WITHOUT-VEST.md`](CLAIM-WITHOUT-VEST.md).

Sending LEZ to a never-used public account with the LEZ wallet CLI needs the receiver's initial key
(`--to-initial-key`), not only the account id. A new receiver should share their account's payment
address or initial key so senders can fund it for the first time.
