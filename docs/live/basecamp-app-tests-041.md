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
- **Fund test accounts well before every round.** Round 4's cancel failed only because we left the test account short of Names' fee hold; since round 5 every test account is topped up first.

## Round 5: Vest 0.9.0 (with Names Wallet 0.20.4)

Test accounts were topped up to 410M and 180M LEZ first, so no step could fail for lack of funds.

| Flow | Result |
|---|---|
| Create a milestone schedule, 2 × 200,000 LEZ | **Pass.** tx `6039c4…ea7c`, under 1 min |
| Unlock milestone 1, then claim it publicly | **Pass.** Unlock `279d17…4aec`, claim of 200,000 LEZ `f6e213…8593`, about 2 min each |
| Unlock milestone 2, then claim it **privately** (native LEZ) | **Pass.** Unlock `576051…741e`. Claim `f83339…62fd`: proof 5–6 min, about 8 min in all. The fee (5,566,872 LEZ) was explained before sending, and the public balance afterwards matched the "Leaves about" figure exactly. Names Wallet's history lists the private claim with its fee |
| Create a 300,000 LEZ schedule, then cancel it | **Pass.** Create `60bcf5…ed6c`, cancel `276587…b30e`. The confirm sat under its schedule. Names' fee estimate (about 672,304) matched the real fee (669,904) |
| A token from another program | **Pass.** "Vest only accepts tokens made with the network's token program." Nothing reached Names Wallet |
| Lists, detail and check sheets at 1280, 700 and 390 | **Pass** |
| Public claim of a token schedule | **Fail.** Vest offers it, then refuses it after the check: Names Wallet's app calls can't reach the token program's accounts yet. Nothing was sent |
| Create a token schedule from the picker | **Fail.** The picker shows VESTTEST and its balance, but Names Wallet refuses the call before its sheet opens, for the same reason. Nothing was sent |
| Fee-reserve message | Not reached: no test account held less than the fee |

Round-4 problems:
- Fixed: N1–N8.
- Looks fixed: P1. No send that landed was shown as failed, including a create that took over 2 minutes.
- Not exercised: N9, P2, P8.

Journeys: 9 journeys, 3 runs each, scored 8/9, 7/9 and 9/9. All 5 misses were the chain scan timing out on testnet RPC errors, not a failed check. The new journey proves the other-program refusal without sending.

The CLI makes the same token operations live today. During this round, from the main test account:
- it set up the account's VESTTEST holding (`150a68318be5042d7f4b2a2bc8851bbd860130a5027b6f82b09d309be30f478a`, block 9223);
- it publicly claimed 32,581,543 VESTTEST from the token schedule (`46f77a4d6fab8a139eb9ee6d9254b0960fd68d31f379bdcd44aedc79b71e494b`, block 9225).

Without the holding, the claim fails in simulation with "recipient has no token holding; initialize it first", and nothing is sent.

**Next:**
- Names Wallet 0.21.0 lets an app's call reach holdings of the network's token program, and only that program. Its sheet shows every token balance the call changes.
- Vest 0.9.1 uses this for token creates, public token claims, cancels and unlocks, and offers to set up a missing holding first.
- The round also found smaller fixes for 390 px layouts, stale receipts and fee wording; they go into the same release.
- Round 6 retests token schedules live, and the fee-reserve message with an account that holds less than the fee.

## Round 6: Vest 0.9.1 (with Names Wallet 0.21.0)

Both builds passed every test before install: Vest 198 Rust, 311 JavaScript, render 43/43, end-to-end 54/54; Names 669 module tests, 199 CLI tests, all JavaScript.

| Flow | Result |
|---|---|
| Create a 100,000 LEZ schedule over 5 min to a third account | **Pass.** tx `ab2927e4…f758`, about 2 min 20 s. The fee (700,648) was close to the sheet's estimate (about 702,528) |
| Fee-reserve message: private claim from an account holding 2M LEZ | **Pass.** "Add at least 3,659,480 LEZ … the fee reserves 5,659,480 LEZ". Claim privately stays greyed. Nothing was sent |
| Check sheets (public, private, Don't claim) at 1280, 700 and 390 | **Pass.** One fee line; the buttons fit at 390; the private fee step shows "(N s so far)" |
| Lists, Names Wallet page, Vest Settings at all widths | **Pass** |
| A token from another program | **Pass.** The refusal shows while typing and Create stays greyed |
| Public claim of a token schedule (7,995,639 VESTTEST) | **Fail, safely.** Vest builds the call and Names accepts its shape, but the sheet keeps Approve grey: the proving tool Names pins is still the 0.20.3 one, which can't report token movements. Nothing was sent |
| Create a 2,000,000 VESTTEST schedule | **Fail, safely.** Same block. Nothing was sent |
| Token cancel, holding set-up for a second account | Not reached (needs a token schedule) |

Journeys: 9 journeys passed 9/9 in 3 runs in a row, with no scan timeouts.

Round-5 fixes: R5-2 to R5-9 confirmed fixed. R5-1 (token calls) is partly confirmed; it waits for the proving-tool fix below.

**Found and being fixed (Names 0.21.0):**
- The proving tool pin moves to a 0.21.0 build that reports token movements. Names only adopts an installed tool that matches the pin or says it reports tokens, and the sheet offers the one-time download when it doesn't.
- Security: the network's token program is now refused as a call's root on every network setting, not only on the profile's own chain. Only a checked holding set-up is exempt.
- Names Wallet's Assets list shows holdings of the network's token program by default.
- Smaller wording fixes in Names and Vest (a repeated reason line, a stale "Nothing was sent.", one withdraw control, "Still looking…" during the scan, and "Acting for …" after switching accounts).

Round 7 retests the token flows end to end: create, public claim, holding set-up and first claim for a second account, and cancel, with each sheet's token lines compared against the balances on chain.
