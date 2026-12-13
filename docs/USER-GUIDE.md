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

```sh
git clone https://github.com/jefdiesel/vest-signer.git   # or use your local checkout
cd vest-signer
(cd miniapp/module && nix build .#lgx-portable)
(cd miniapp && nix build .#lgx-portable)
```

In Basecamp, open **Package Manager → Install Local Package** and install
`miniapp/module/result/vesting-0.10.0.lgx` first, then `miniapp/result/vesting_ui-0.11.0.lgx`.
Open **Vest** from the sidebar. No other app is required: Vest opens on the official LEZ testnet
(**lez-testnet**, `https://testnet.lez.logos.co`) in read-only mode right away.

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

## Receiving tokens

1. **Connect Names Wallet**
2. **Your schedules appear here by themselves**. Once you are connected, Vest looks on the chain
   for schedules paying your accounts. While it reads, a quiet line says "Looking for schedules on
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
   **Open in Names** opens that name or address in Names Wallet when it is connected. The
   **Schedule code** row has **Copy schedule code**.
4. **Claim to your public or private account**. Choose where the claim goes, then press **Check
   claim**. Vest shows the amount and where it goes before anything is sent.
   - **My public account**: pays your own public account in the open. Anyone can see the amount and
     where it went; it lands in a few seconds.
   - **A private account** (for both LEZ and token schedules): pays a one-time address that only
     your wallet can link to your private account. Your public beneficiary account still signs the
     claim and pays the network fee. Before you approve, Vest asks Names Wallet to check the exact
     transaction and shows the estimated network fee (`About … (at most …)`), whether your public
     account holds enough LEZ for the fee reserve (and the exact amount to add if it is short), what
     will be left in the paying account (`Leaves about …`), a note that a private claim costs about
     that much whatever the amount because it pays for the proof (for LEZ schedules, comparing
     against ~500,000 LEZ for a public claim, and noting `"For a claim this small, claiming publicly
     is cheaper."` when the claim is smaller than the fee), and the privacy disclosure.
     If you have not shared a private account with Vest yet, press **Share a private account** to
     tick one in Names Wallet.
5. **Confirm and send.**
   - **With Names Wallet:** Press **Claim in Names Wallet** (or **Claim privately**); Vest opens
     Names, which shows what will be signed and the network fee. Approve it there; Names brings you
     back to Vest.
     - For a **public claim**, it lands in a few seconds (or shows `"Sent; waiting for its block."`
       while Vest waits for confirmation).
     - For a **private claim**, Names Wallet proves the claim on this computer first: about 5 to 10
       minutes on a recent Mac. Vest shows how long proving has run and you can keep using Basecamp
       while it works. On the first private claim on a computer, Names Wallet may ask to approve a
       one-time ~100 MB download for its proving tool; Vest shows a line and an **Open Names
       Wallet** button until that finishes.
     You can withdraw a pending request (and a private claim until it is being sent).
   - **With a LEZ wallet folder:** Nothing is signed on one click. Vest shows its own confirmation
     sheet first:
     - For a **public claim**, the sheet shows the claimable amount, beneficiary account, and
       estimated fee before you press **Confirm claim**.
     - For a **private claim**, the sheet shows the claimable amount, estimated fee, whether your
       public account covers the fee (blocking the claim with the exact shortfall if it is short),
       and the full privacy disclosure from the module. After you press **Confirm private claim**,
       Vest proves the claim in the background and shows `"Proving on this computer; this takes
       5–10 minutes. Keep Vest open."` with elapsed time until the transaction lands.

**They can hand it to someone else.** If the schedule was made transferable, you can hand what is
still to unlock to another account. Names Wallet 0.18 or later approves it for a LEZ schedule; a
LEZ wallet folder supports both LEZ and token schedules after showing Vest's confirmation sheet.

## Paying out

1. **Connect Names Wallet**
2. **Choose who, how much and the schedule** on **Paying out**:
   - **Evenly**: it unlocks a little every moment, evenly, from the start date to the end date.
   - **Cliff, then evenly**: nothing unlocks before the cliff date; at the cliff, everything
     earned so far unlocks at once; after that it keeps unlocking until the end date.
   - **Milestones**: each part unlocks when you (or the person you name) say a milestone was
     reached, not on a date.

   Example: 1,000 LEZ, nothing for a year, then unlocking evenly over the next three years: choose
   *Cliff, then evenly*, pick today in the calendar for **Starts**, one year on for **Cliff** and
   four years on for **Fully unlocked**.

   - **What to pay**: choose **LEZ**, one of the tokens the paying account holds from the network's
     canonical token program (shown with its name and balance), or **Another token by its definition
     address** to paste a token definition address directly (the box notes *"Must be a token made
     with the network's token program."*). Only tokens made with the network's canonical token
     program are accepted; pasting a token from another program is refused with *"Vest only accepts
     tokens made with the network's token program."* (In Settings, **Token program** is locked on
     pinned networks.)
   - **How much**: enter the amount in LEZ, or in whole units of the chosen token.
   - **Pay the beneficiary's claim fees from a float you deposit** (token schedules only): tick
     this if you want to fund a LEZ float that pays part or all of the beneficiary's private claim
     fees. Enter the **Float deposit** and **Paid per private claim** amounts in LEZ; Vest shows
     the measured testnet private token claim cost (~5,967,500 LEZ) as a hint. Any unused LEZ in
     the float returns to you when the schedule finishes.
   - **You can cancel it later**: until you make it permanent, you can stop it. What hasn't
     unlocked comes back to you; what has stays theirs. Making it permanent can't be undone.
   - **They can hand it to someone else**: the person receiving can pass the rest of the schedule
     to another account. This is fixed when you create it.
   - **More options**: someone else who may cancel, or who says when a milestone is reached (a
     board, a lawyer). By default that is you.
   - **Who receives it**: their address or LNS name. Vest looks the name up as you type and
     shows who it pays (`Pays alice · 2BhK…fGrD`), or says plainly that no one holds that name.
     With Names Wallet connected, the name is looked up through Names, and the schedule is made
     for the account Names found. Create won't go ahead with a name it can't find.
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

**The receipt.** After a create, a card shows what was made: **Amount** (plus **Token** and
**Claim fee float** for token schedules), **From** (who pays), **Receives** (who gets it),
**Plan**, **Rules**, **Transaction** and **Schedule code**. Each row with a full address has
**Show** and **Copy**. The card ends with the same sharing line, a **Done** button and **Copy
schedule code**.

## What each signer supports

With **Names Wallet** 0.18 or later, Names Wallet approves every step of a **LEZ schedule**:
creating, public claims, cancelling, making permanent, unlocking a milestone and transferring.
(Those steps read the network's clock, another program's account, which Names Wallet's program
calls carry since 0.18; Names says "Reads the network clock" when it asks you.) With Names Wallet
0.20 or later (SDK 1.1, `private_call_signer`), Names Wallet also approves **private claims** for
both **LEZ and token schedules**. Vest also builds **token schedule creation** (including optional
claim-fee sponsorship) through Names Wallet's program call review and enforces the network's
canonical token program.

With a **LEZ wallet folder**, Vest signs creating, public claims, private claims, cancelling,
making permanent, unlocking a milestone, and transferring directly for both LEZ and canonical token
schedules (always after showing Vest's own confirmation sheet).

Two things still have limits in the app:

- **Managing or publicly claiming token schedules in Names Wallet mode**: cancelling, making
  permanent, unlocking a milestone, transferring, or publicly claiming a token schedule through Names
  Wallet still awaits wallet support for those token-program calls. (A LEZ wallet folder or the CLI
  can sign those today.)
- **Several schedules in one transaction (batch create)**: the app makes one schedule per
  transaction. Use the `vesting` CLI for batch creation.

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
- **"Wallet folder is locked. Enter the password to use it."**: Vest does not store your wallet
  folder password across restarts; enter it in the top banner or Settings to unlock.
- **"Wrong password for this wallet folder."**: check the password and press **Open** again. The
  password is never saved or logged.
- **"That wallet folder doesn't exist, or has no wallet file in it."**: check the path (for
  example `~/.lee/wallet`) and make sure `storage.json` is inside it.
- **"That wallet folder is on another network."**: the wallet folder belongs to a different chain
  than Vest's network setting.
- **"Names Wallet is busy."**: Vest waits and tries again a few times; nothing was sent twice.
- **"The network is busy. Trying again in a few seconds."** / **"Still busy. Try again in a
  minute."**: the network's public entry point limits how often one home can ask; Vest waits and
  retries for you. Nothing was sent twice.
- **"Nothing claimable yet"**: the line says when the next part unlocks.
- **"You declined the claim in Names Wallet. Nothing was sent."**: the request was rejected (or
  expired after 10 minutes); press **Check claim** again when you're ready.
- **"The paying account can't cover the network fee Names Wallet holds while it sends. Add LEZ to it
  and try again."**: Names Wallet holds back a fee reserve when sending a payment or public claim;
  the paying account needs enough LEZ for both the schedule amount and that reserve. Add LEZ to it
  in Names Wallet and try again.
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
