# Vest 0.11.1 (app) / 0.10.1 (module): fixes from the Basecamp 0.4.2 round and the security review

## What you notice

- **A Names Wallet claim keeps its "k of 6 blocks" line through a restart.** Before, restarting Vest while such a claim was included but not yet 6 blocks deep could show "Fully claimed." early.
- **Schedule numbers are the chain's.** "Schedule 785" is the same number in every wallet and in the CLI. Before, the app showed a local number that followed the order your wallet learned of schedules. While the chain's number is not known yet, Vest shows only the short code.
- **A sent transaction that the network has not included no longer locks Vest without a word.** Every press that has to wait says why. After 3 minutes, "Stop waiting here" unlocks the app; Vest keeps the transaction's id and shows the result if it lands, and the same action stays blocked for that schedule until then, so nothing is sent twice.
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

- The known limits of 0.11.0 that are not listed above as fixed still apply (see `CHANGES-0.11.0.md`).
- Open from the security review, need a program version: a fee float cannot be topped up and can stay locked if the last claim is never made; no on-chain guard against a claim to an account that cannot sign. Open, needs an answer from LEZ: bounds on a block's timestamp.
