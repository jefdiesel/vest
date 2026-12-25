# Vest 0.11.5 (app): the right figure in the fee warning, and reasons said at once

App-only release (`vesting_ui` 0.11.5). The core module (`vesting` 0.10.2, requirement `>=0.10.1`)
and on-chain program are unchanged. The changes come from a real create and two real claims on the
LEZ testnet (2026-12-24).

## What changes

1. **The fee warning no longer says more is left than the schedule holds**
   - When a block or two passed between the list being read and Check claim, "everything left in this
     schedule" counted what unlocked in between twice: 5,055 LEZ for a 5,000 LEZ schedule. What is left
     is now the schedule's total minus what was claimed, which doesn't move as more unlocks. No money
     was ever affected: it was only the figure in the warning.

2. **A request Names Wallet has already sent is no longer called open**
   - After sending, Vest said "A request is still open in Names Wallet. Finish or withdraw it", with
     "Sent" right below it. It now says a transaction is still being sent and to wait for it.

3. **Grey buttons say why at once**
   - With a request open in Names Wallet, Check claim and Add schedule were grey and said why only when
     pressed. They now show the reason beside them, as Create on Paying out already did.
   - With a claim of one schedule open, another schedule's claim part was hidden with no reason. It now
     says why.

4. **Names Wallet's page is called Activity.** A refused send pointed to its "History".

## Known limits

- What is left comes from the list, so a claim that lands between the list being read and Check claim
  makes it too large until the list is read again (Vest refuses a second claim while one is on its way).
- Names Wallet's approval sheet doesn't show a schedule's dates, names the app "vesting_ui", and says
  "This call isn't tried first" beside a fee from a dry run (Names Wallet).
- Vest can open on "Connect Names Wallet" for a few seconds although connected, and the steps on the
  Paying out guide can be ticked for a payment that was rejected.
- Not tested in this version: a real create or claim, and the app on Linux.
