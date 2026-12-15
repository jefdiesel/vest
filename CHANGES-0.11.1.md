# Vest 0.11.1 (app) / 0.10.1 (module): fixes from the Basecamp 0.4.2 round and the security review

## What you notice

- **A Names Wallet claim keeps polling its "k of 6 blocks" line through a restart — even before Names Wallet reconnects.** Restored sent or included claims immediately resume the live finality poll on startup and on every signer or connection change, follow the scan tip cleanly (never sticking at "0 of 6" or freezing after restart), re-verify block inclusion before finishing at 6 blocks deep, and offer "Stop waiting here" after 3 minutes for both unincluded and included-but-not-final transactions so a slow block never locks Vest.
- **Schedule numbers are read from the chain record for every row, not only ones acted on this session.** "Schedule 785 · <code>" is the same number across wallet folder, Names Wallet, and read-only views, including in Technical details, the cancel sheet, and the New banner. Older cached scans lazily backfill missing numbers in the background, newest first, without blocking clicks.
- **A sent transaction that the network has not included (or that is taking more than 3 minutes to reach finality) no longer locks Vest without a word.** Every press that has to wait says why. After 3 minutes, "Stop waiting here" unlocks the app; Vest keeps the transaction's id and shows the result if it lands, and the same action stays blocked for that schedule until then, so nothing is sent twice.
- **Claim button matches its disabled state during "Estimating the fee…".** The button now looks disabled in exact lockstep with when it is disabled while the fee estimate runs.
- **Start date in the past:** the form now says what happens ("the part already unlocked can be claimed at once").

## SDK and CLI (from the independent security review, `docs/SECURITY-REVIEW.md`)

- **A failed fee check no longer leaves an earlier destination queued** for a later claim (V-07).
- **`vesting create` shows a summary and refuses obvious mistakes** (end already in the past, mostly vested at creation, times that look like seconds instead of milliseconds) unless told otherwise; an LNS name is shown with the address it points to before sending (V-08).
- **`vesting wallet` never creates a wallet silently.** Creating one is an explicit command that shows the recovery phrase once (V-09).
- **Creates and claims that would lock funds are refused** by the SDK and CLI: a beneficiary or destination that is the schedule's own account (V-05).
- Confirmation questions never wait for typed input unless a person is at a terminal.

## Docs

- `docs/CLAIM-WITHOUT-VEST.md`: how a beneficiary claims with no Basecamp and no app.
- "Who you trust" in the user guide and README; a "Before mainnet" checklist in `deploy/RUNBOOK.md`.
- `docs/INTEGRATING.md`: what a grant over your Vest authority allows, and the safe pattern for launchpads.
- `docs/SECURITY-REVIEW.md` section 6: the resolution of every finding.

## Known limits

- **Installing over an earlier Vest:** install the app package (`vesting_ui`) first, then the module (`vesting`). Basecamp 0.4.2 can refuse the module with "Basecamp is still checking who signed it." for several minutes after it starts; try again, nothing is changed by a refused install.
- **The number in "Schedule 785 · B75Xxo…Xkte" is the creator's own counter**, stored in the schedule. It is the same in every wallet, but two creators can both have a schedule 5, and schedules made through Names Wallet have no number. The short code is the schedule's identifier.
- **Read-only view:** a claim that becomes final after you disconnect shows on its row ("fully claimed") but without the "Claimed … · transaction …" line.
- The known limits of 0.11.0 that are not listed above as fixed still apply (see `CHANGES-0.11.0.md`).
- Open from the security review, need a program version: a fee float cannot be topped up and can stay locked if the last claim is never made; no on-chain guard against a claim to an account that cannot sign. Open, needs an answer from LEZ: bounds on a block's timestamp.
