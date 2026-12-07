# Vest app tests in Basecamp on the official LEZ v0.4.1 testnet (RFP-017)

Vest is tested the way a user meets it: the `vesting_ui` app running inside a real Basecamp, signing through Names Wallet, against `https://testnet.lez.logos.co`. Each round works like this:

- testers drive a separate test copy of Basecamp with the headless kit ([basecamp-headless-kit](https://github.com/xAlisher/basecamp-headless-kit)), with its own profile and port;
- they take screenshots at 1280, 700 and 390 px widths and make real sends with funded test accounts;
- a reviewer checks every reported problem against the screenshots and the source, and keeps only the confirmed ones;
- the fixes go into the next version, and the next round checks them.

Scripted journeys repeat the parts that need no send. They must pass three runs in a row.

## Round 3: Vest 0.8.1

| Flow | Result |
|---|---|
| Public claim | Landed on chain, but reported as failed: Names stopped its signing tool after 120 s and dropped the submitted hash (P1) |
| Token private claim | **Pass.** 606,001 units arrived in about 9.5 min, and the fee matched the quote |
| Milestone unlock + claim | Both landed, but were reported as failed (same 120 s cause) |
| Create schedule | **Pass** |
| Cancel schedule | **Pass.** The refund went to the creator, but the confirm text said "back to you" (P2) |
| Lists, detail, check sheet, Don't claim | **Pass**, journeys 3 of 3 runs |

The reviewer confirmed 19 problems, P1–P19 (1 high, 6 medium, 12 low), split between Vest and Names. Vest 0.8.2 and Names 0.20.1 fix them.

## Round 4: Vest 0.8.2

| Flow | Result |
|---|---|
| Public claim | **Pass.** 179,664 LEZ, tx `50fff5…ed28`, about 2 min; Claimed rose by exactly that amount |
| Token private claim | **Pass.** 8,816,817 VESTTEST to a private account, tx `d97151…9e28`, about 8 min (proof about 5.5 min) |
| Create schedule | **Pass.** Schedule 5, 50,000 LEZ over 1 h, tx `3a2590…7719`, about 1.5 min |
| Cancel schedule | **Not completed.** The test account held too little LEZ for Names' fee hold, so Names refused before sending. No fee was paid |
| Lists and detail at 1280, 700, 390 | **Pass.** Nothing cut off |
| Private-claim check sheet, Don't claim | **Pass** |
| Create form validation | **Pass.** Every error names its field or milestone |
| Journeys | All 8 passed 3 runs in a row |

**Round 3 fixes, as checked in round 4:**
- Fixed: P3, P5, P7, P9, P11, P13, P14, P16–P19.
- Partly fixed: P10, P12, P15.
- Not exercised: P1, P2, P8, because no send landed late and no one cancelled someone else's schedule.

The reviewer confirmed 9 new problems, N1–N9 (2 medium, 7 low). The two medium ones are both in Names:
- the approval sheet let the user approve a call the account couldn't pay for, and its fee figure was a fixed guess about 2.6× the real fee;
- private claims made from apps were missing from Names' history.

Fixed in Names 0.20.2 and Vest 0.8.4. Vest 0.9.0 carries them.

## What the rounds taught

- **A send that lands must never be reported as failed.** The wallet now reports "sent, waiting for its block", and Vest checks the chain itself.
- **Fees on LEZ v0.4.1:**
  - Fees are high next to small claims. A private claim's fee can be bigger than the claim, so Vest shows it before you agree.
  - A public transaction's fee is paid by its signer. The same rule made Vest's program account fund its own `init-config` (see [canonical-token-041-20261207.md](canonical-token-041-20261207.md)).
- **Results belong next to their button.** Confirms and results now sit under the schedule they belong to, at every width.
- **Test accounts must hold the wallet's fee hold, not only the fee.** Round 4's cancel failed on this, not on Vest.

## Round 5: Vest 0.9.0

Planned, with real sends:
- a cancel;
- a native LEZ private claim;
- a milestone unlock and claim;
- a token schedule created from the canonical token program, and a token from another program refused;
- the fee-reserve message.

Results will be added here.
