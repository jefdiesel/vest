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

## Round 7: Vest 0.9.1 (with Names Wallet 0.21.0 and its new proving tool)

Names 0.21.0 is a [prerelease](https://github.com/jefdiesel/logos-names/releases/tag/names-0.21.0). Its proving tool (`names-lez04-prove-macos-arm64`, sha256 `7b489718…17b9`) reports what a call moves in tokens. The test profile started with the old 0.20.3 tool, as a real upgrade would.

| Flow | Result |
|---|---|
| Old proving tool | **Pass.** Names refused it and kept Approve grey: "Names needs its updated proving tool … to show what this call moves". The one-time download (78 MB) took under 20 s, and the token lines appeared |
| Public claim of a token schedule, 7,995,639 VESTTEST | **Pass.** tx `df1155f40223d8ffbd40f995d19d659e6bc65635319b3889f1473c6970796da8`, about 1.5 min. Sheet: "Your VESTTEST: 32,581,543 → 40,577,182". The balance rose by exactly that |
| Create a 2,000,000 VESTTEST schedule (30 days) | **Pass.** tx `4d18f99d4afb22186516a6f090a0c6c14904cc49918c9bfebd3ac19068c1a123`. Sheet: "Your VESTTEST: 40,577,182 → 38,577,182", and the schedule's own new holding receives 2,000,000. Exact |
| Cancel it, unvested tokens come back | **Pass.** tx `a09ad2801065b847257acdc7ae7e6026af60a39e6ba7f19c9b9ae15d76a2a2db`. The sheet showed +1,999,933; +1,999,886 arrived, because vesting ran on for about a minute until the block |
| Create a 1,000,000 VESTTEST schedule to a second account | **Pass.** tx `4724156b19f46597f176fdbe0265fb4f3ee76360ef48250b29dbcb8c9d08a923` |
| Second account: set up its VESTTEST holding, then claim | **Pass.** Vest offered "Set up your VESTTEST holding (one approval in Names Wallet)" first. Set-up `cb92e517c5b8ef31cace9bce10b1086913066b9a621f6ae0f410a36a920f427c`, then claim `23f29d814b56456a32c9db54bf5192172fcdf0efe931792c0b777b3cd68afed9`; the account went from 0 to 1,000,000 VESTTEST |
| Create a 100,000 LEZ schedule | **Pass.** tx `da0d8cd7931353d02c0bf7451ba2b64913173990f7c416b7654ba960a0c2effd`, about 3 min |
| Fee-reserve message, private claim from an account holding 2M LEZ | **Pass.** "Add at least 3,659,480 LEZ …". Nothing was sent |
| Token from another program, check sheets, layout at 1280/700/390 | **Pass** |

**Security check:** every token movement was on the approval sheet beforehand, with the right amounts. LEZ moved only by the fees shown and the LEZ schedule's 100,000.

**Test-setup problem:** the install step counted a same-version reinstall as done without replacing the app screens. The round-6 wording and layout fixes in the Vest and Names Wallet screens weren't installed, so they weren't tested. The install script now waits for the reinstall to be confirmed. The next builds also carry new version numbers (Vest 0.9.2, Names Wallet 0.21.1).

**Found:**
- Names Wallet's Assets list doesn't show VESTTEST (being fixed in 0.21.1).
- Small wording fixes: the proving tool's size, the time a public send waits, and a cancel result that shows the estimate instead of what moved.
- The account-sharing sheet should keep the accounts an app already has ticked.
