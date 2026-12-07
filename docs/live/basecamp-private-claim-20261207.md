# Private claim from the Basecamp app, official LEZ v0.4.1 testnet, 2026-12-07 (RFP-017 milestone 4)

Vest 0.8.1 (module 0.7.1) and Names Wallet 0.20.0 in Logos Basecamp 0.4.1, on the official testnet
(`https://testnet.lez.logos.co`), program `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN`. A test wallet, test LEZ only.
The claim was made in the app: Vest built the call, Names Wallet proved, signed and sent it after the person approved.

## Result

| | |
|---|---|
| Transaction | `5a823c748daa6da10ffbb20eddb0ab6856c5ab98817acc8de204eea015725643` |
| Block | 8134 |
| Claimed | 158,223 LEZ from schedule 0 into the wallet's private account |
| Schedule after | claimed 32,243 → 190,466 of 1,000,000 |
| Proof | made on a Mac mini M4 (16 GB) in about 4–4.5 minutes; approval to confirmed block under 6 minutes |

## What the person saw, in order

1. **Destination choice** on the claim card: "My public account" or the private account shared with Vest; picking the private one explains the one-time address and the local proof.
2. **Before anything is sent** (Vest's check):
   - Network fee: "About 5,559,408 LEZ (at most 8,867,196 LEZ)".
   - Gas check: "Fee check: ok (holds 7,200,675 LEZ; reserves 5,657,976 LEZ)". An earlier check, with the account short, was refused before sending with the exact action: "Add at least 257,301 LEZ to 4gqTip… (it holds 5,400,675 LEZ; the fee reserves 5,657,976 LEZ), then Check claim again."
   - Privacy disclosure: the claim amount, the beneficiary address and the schedule address are visible on chain; the fee is paid in public from the beneficiary; the destination private account and later movements are not traceable; a one-time address receives it and only the wallet can link it.
3. **Names Wallet's approval sheet:** who signs and pays (the public beneficiary), where it lands (the private account, "Nothing leaves your private account"), the fee with its cap and reserve, the public changes (the schedule's escrow goes down by the amount), the privacy lines (the one-time address is public, "Nobody can tell it is yours"; the account's id appears nowhere in the public state or events), then "Approve, prove and send".
4. **Phases in Vest:** "Names Wallet is proving the claim on this computer: N min so far…", then "Sent; waiting for a block…", then "Claimed 158,223 LEZ privately · transaction 5a823c…5643".

## Notes

- The fee for a private claim (about 5.6M LEZ here) is paid by the claiming public account; a native public claim costs about 0.47M (docs/COSTS.md).
- On a clean computer Names Wallet first offers a one-time, SHA-256-pinned download of its proving tool; for this run the proving build was already in place.
- Open items found in this run: Vest says a proof takes "about 5 minutes" and Names "about 11 minutes" (measured 4–4.5 on this Mac); both should use the measured figure.

## Second run: token private claim and other actions (round 3, same day)

The same app and wallet, with a funded test wallet, on the official testnet:

| Action in the app | Result | Transaction |
|---|---|---|
| Claim schedule 3 (a sponsored test-token schedule) **privately** to the shared private account | landed, about 9.5 min from approval to block | `c6d0f19e74c8aae77e14d88d64173773b09a69ce1fbcfccf6935cfc8832d3e3a` |
| Create a 100,000 LEZ linear schedule | landed, about 2 min | `df4658d0e09e7c8aec590d52cbeaeda2979b4f16a4f1c3cc859fc51c4b23d644` |
| Cancel schedule 2 as its cancel authority | landed; Vest showed no hash for it (fixed in the next build) | – |

A public claim and a milestone unlock in this round **landed but were shown as failed**. Names
Wallet stopped waiting after 120 s and reported an error even though the transaction had been
sent. That fix (keep the sent hash and wait for its block) is in Names Wallet 0.20.1 and Vest 0.8.2.
