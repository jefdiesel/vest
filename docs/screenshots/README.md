# Vest in Basecamp: screenshots

Captured on 2026-12-15 and 2026-12-16 (38 screenshots) in a test Basecamp 0.4.2 (a disposable test wallet, testnet only) with **Vest 0.11.1** (`vesting_ui` 0.11.1, `vesting` module 0.10.1) and **Names Wallet 0.24.0** as the signer, on the current program `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` (official LEZ v0.4.1 testnet). Every transaction below is on that network. The token claim in section 10 ran after the in-place V-06 update of 2026-12-16, so it went through the program's new check that the receiving account holds the token.


**Installing Vest:** a blank Basecamp 0.4.2, then Vest installed from this git repo and from the Program Registry app, step by step: [install/README.md](install/README.md) (U2).

## 1. Recipient view (U2)

[`01-recipient-view.png`](01-recipient-view.png): a 5 LEZ linear schedule (`3Wpe3V…rk2y`) partly vested: 1 LEZ claimable, 0 of 5 claimed, 4 still locked, the next unlock, the destination picker and **Check claim**. Created in `e7935d…1e32`.

## 2. Creator view, create form (U2, F1)

- [`02-create-form-cliff-linear.png`](02-create-form-cliff-linear.png): the three schedule kinds (cliff then evenly, evenly, milestones), the vesting curve, start / cliff / fully unlocked dates, beneficiary, amount, and the cancelable and transferable switches.
- [`02-create-form-linear.png`](02-create-form-linear.png): **Evenly** (linear), not cancelable, transferable.
- [`02-create-form-milestones-1.png`](02-create-form-milestones-1.png), [`02-create-form-milestones-2.png`](02-create-form-milestones-2.png): **Milestones**, with **More options** open: who may cancel and who says a milestone is reached.

## 3. Creator view, list (U2)

[`03-creator-list.png`](03-creator-list.png): **Schedules you manage**, with a linear, a cliff + linear and a milestone schedule and their actions.

## 4. Cancel (F3, U2)

- [`04-cancel-confirm.png`](04-cancel-confirm.png): the confirmation: the unvested amount goes back to the creator, and cancelling cannot be undone.
- [`04-cancel-result.png`](04-cancel-result.png): after the cancel: 1 LEZ unvested returned, nothing more unlocks. Transaction `94f05599ad471e78695bfda94cf883fbc4fd7e72b40c50ba802965a243a26670`.
- [`04-cancel-vested-claimable.png`](04-cancel-vested-claimable.png): the recipient's view of the same schedule: the 3 LEZ vested before the cancel stay claimable.

## 5. Signal a milestone (F1, U2)

- [`05-milestone-before.png`](05-milestone-before.png): a 2 LEZ milestone schedule (`R6QgMV…Dboz`, created in `333087a37e2fcf5f6a44ab57df3622a8b5e69aeaf722d471b928168a83f4b716`) before the signal.
- [`05-milestone-names-confirm.png`](05-milestone-names-confirm.png): the Names Wallet approval sheet: "Unlock milestone 1 … 1 LEZ becomes claimable by its beneficiary", with the network fee.
- [`05-milestone-after-pay.png`](05-milestone-after-pay.png), [`05-milestone-claimable.png`](05-milestone-claimable.png): after it landed: milestone 1 unlocked; the recipient sees 1 LEZ claimable and 1 LEZ still locked.

## 6. Nothing claimable yet (U7)

[`06-nothing-claimable-yet.png`](06-nothing-claimable-yet.png): a cliff + linear schedule before its cliff: "Nothing to claim until …" and the next unlock with a countdown. Created in `a5c900d8e987545c1789d274046b493a3c25802ba4fa8ed3d3145ddee9241cd6`.

## 7. Pre-claim summary, public claim (U4, PR1)

- [`07-public-claim-confirm.png`](07-public-claim-confirm.png): Vest's summary before a public claim of 3 LEZ: amount, destination, estimated fee and the fee check.
- [`07-public-claim-names-sheet.png`](07-public-claim-names-sheet.png): the Names Wallet sheet for the same claim on `Ag79c…`: the dry-run network fee and the balance change.
- [`07-public-claim-result.png`](07-public-claim-result.png): after 6 blocks: "Claimed 3 LEZ". Transaction `1f47d7416b48a77f1ce7b125203a9d0c2cc6cd6ab8ce4943a2e66a32bf1ff2a1`.

## 8. Private claim (U4, U5, PR1, PR2)

- [`08-private-claim-dest.png`](08-private-claim-dest.png): a private account chosen as the destination, with the one-time address note.
- [`08-private-claim-confirm.png`](08-private-claim-confirm.png): "Claim 1 LEZ privately?": the fee and the private gas check ("Fee check: ok (holds …; reserves …)"), then the **privacy disclosure**: what is visible on chain and what is not traceable.
- [`08-private-claim-names-sheet.png`](08-private-claim-names-sheet.png): the Names Wallet sheet: the simulated result, the network fee, the public state change, the one-time address, and **Approve, prove and send**.
- [`08-private-claim-result.png`](08-private-claim-result.png): after proving on the computer and 6 blocks: "Claimed 1 LEZ privately". Transaction `fd2b6e33dca7fbdb14edeb44878b68a8278c4e295455121d039ee8eeaa6f3323`.

## 10. A token schedule, end to end (U2, F1, PR1)

- [`10-token-create-form.png`](10-token-create-form.png): a 5 TKNA linear schedule (token `HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb`, a token of the official token program) over 2 hours.
- [`10-token-create-names-sheet.png`](10-token-create-names-sheet.png): the Names Wallet sheet for the create. Transaction `b7af28ceef687eb5d4133d986bf83fbf26926877c83ef54bd4c61ffc26a977ed`, schedule `DkCka9WMM5X3y9cP7G4ZvXjdVBLhPHhdkqt8dCebCTXQ`.
- [`10-token-landed.png`](10-token-landed.png): the schedule in the beneficiary's **Claimable** view.
- [`10-token-setup-sheet.png`](10-token-setup-sheet.png), [`10-token-setup-names-sheet.png`](10-token-setup-names-sheet.png): Vest sets up the beneficiary's TKNA account (its fixed receive address) before the first public claim.
- [`10-token-claim-confirm.png`](10-token-claim-confirm.png), [`10-token-claim-names-sheet.png`](10-token-claim-names-sheet.png): the summary and the Names Wallet sheet for the claim.
- [`10-token-claim-result.png`](10-token-claim-result.png): after 6 blocks: "Claimed 1.725970833333333333 TKNA", now held by the TKNA account. Transaction `65306c…0857`.

In `10-token-claim-confirm.png` the module 0.10.1 estimate (about 783,040 LEZ) is lower than the Names Wallet dry run (about 1,193,024 LEZ) because the V-06 check made public token claims cost more. Module 0.10.2 ([`vest-module-0.10.2`](https://github.com/jefdiesel/vest/releases/tag/vest-module-0.10.2)) raises that estimate; the wallet always charges the real fee.

## 11. Make permanent (F3, U2)

- [`11-make-permanent-confirm.png`](11-make-permanent-confirm.png): Vest's confirmation for a 2 LEZ cancelable schedule (`CWeYEGdLbJVHcP2gaV7QPociBu1HpkmenBXXwGJppUky`, created in `aa2137c6c5ff1c6437aa52a75c13315a1d904d2d21c50867a59877e103c452c7`): nobody can cancel it after this.
- [`11-make-permanent-names-sheet.png`](11-make-permanent-names-sheet.png): the Names Wallet sheet on `Ag79c…`, with the network fee.
- [`11-make-permanent-result.png`](11-make-permanent-result.png): after it landed: "is now permanent · transaction ca0046…1a74", and the Cancel and Make permanent buttons are gone.
- [`11-make-permanent-reloaded.png`](11-make-permanent-reloaded.png): after a fresh start, the schedule still reads "permanent", next to schedules that can still be cancelled.

## 12. Transfer to another beneficiary (F4, U2)

- [`12-transfer-confirm.png`](12-transfer-confirm.png): the beneficiary's view of a transferable 2 LEZ schedule (`7D2a3eKa6gf2Gw14oaJLLREPK4CSSuDzq3na8iKfpWj4`, created in `c41fcfc6208415d5002ea33bfe4d49ffe903f80784ed227ae4fd0829e0292d1e`), with the new beneficiary entered and checked.
- [`12-transfer-names-sheet.png`](12-transfer-names-sheet.png): the Names Wallet sheet for the transfer.
- [`12-transfer-result.png`](12-transfer-result.png): after it landed: "now goes to 7nKjuS…6SSW". Transaction `0a234f0d7be02431f043d54612976961b23a84064e703dc907068e44f35737d3`.
- [`12-transfer-result-managed.png`](12-transfer-result-managed.png): the creator's list now shows the new beneficiary.
- [`12-non-transferable.png`](12-non-transferable.png): a schedule created non-transferable offers no transfer at all.

## Not captured

Item 9, "not enough LEZ for the fee": every public account of the test wallet held more than 400M LEZ, and no funds were moved to make one short. The 0-LEZ shortfall refusal is shown live in [`../live/basecamp-wallet-folder-20261213.md`](../live/basecamp-wallet-folder-20261213.md) and covered by `names_backend_quotes_public_claim_fee_covered_short_and_error` in CI.

## Issues seen while capturing

To fix in the next app versions:

1. The privacy disclosure says "schedule 2" (a number local to the wallet) instead of the schedule code for a schedule created through Names Wallet (`08-private-claim-confirm.png`).
2. On a fresh profile, a private claim check before Names Wallet's updated proving tool is installed fails with a raw RPC error ("Response is too big") instead of offering the install, and Vest shows its error line twice.
3. Names Wallet 0.24.0 shows token amounts in raw base units (`5,000,000,000,000,000,000 Token A`) where Vest shows `5 TKNA`.
4. During the refresh right after a claim, the selected schedule briefly jumps to another one.
5. The page sometimes opens about 40 px scrolled down, clipping the **Vest** heading.
6. Without the Program Registry installed, Names Wallet shows the same address twice as **Program** and **Program ID**.
7. Once a transaction is included in a block, the note under **Stop waiting here** still says it "may still be included".
8. On a small LEZ schedule, "Nothing to claim until 31 Dec" sits above "Next: cliff on 22 Dec" with no word that LEZ has no decimals, so the first whole LEZ comes later than the cliff.
9. After claiming milestone 1, the sentence "You say when milestone 2 is reached …" appears twice.
10. The "Created schedule …" line stays on screen after switching from **Paying out** to **Claimable**.
11. At 1280 × 1400 the tallest sheets are slightly clipped.
12. **Technical details** shows **Receives** and **Creator** in hex instead of base58, and the **Receives** value is clipped by one character (`12-transfer-result.png`).
13. The beneficiary's detail card has no **Receives** row, so with two accounts shared it does not say which one the schedule pays.
14. With Names Wallet, **Transfer schedule** goes straight to the Names Wallet sheet; Vest shows its own confirmation only in wallet-folder mode (Names Wallet still asks before signing).
15. The button and status say "permanent" while the confirmation and the Names Wallet summary say "irrevocable".
