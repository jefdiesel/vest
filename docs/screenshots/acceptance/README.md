# Milestone 4 acceptance run: one clean Basecamp, LEZ testnet 0.4 (2026-12-17)

RFP-017 milestone 4: on a clean Basecamp, the app installs from the catalog and runs create, a public claim, a private
claim with a real proof after showing the fee, gas check and disclosure, cancel and milestone signal on testnet 0.4.
All in one blank Logos Basecamp 0.4.2 (macOS, Apple silicon), through the app's own screens, program
`Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`. Result: **7 of 7 pass.**

| Item | Result | Transaction | Block |
|---|---|---|---|
| Installs from the catalog (Vest 0.11.2 + module 0.10.2, Names Wallet 0.24.3, all signed by LNS) | Pass | – | – |
| Create (1,000 LEZ, cliff then evenly, cancelable) | Pass | `9a078d0ad4af01969c352545e836fdb9c002141ae4a021ceb3bba4792d0206fe` | 20,966 |
| Public claim (239 LEZ) | Pass | `f3321b246d9ad742b326e8e2e357039771ee0ecfd4a92db5253420b02ffa9246` | 20,970 |
| Fee, gas check and privacy disclosure shown before approving | Pass | – | – |
| Private claim with a real proof (600 LEZ; proof made on the Mac in about 5 minutes) | Pass | `70a588bcdceffd62feea432d99b678db227cde7f965a5f9f6d0e5fc528ce26c5` | 20,981 |
| Milestone signal (create 2 × 100 LEZ, then unlock milestone 1) | Pass | create `f73a484c2388b82a342d874bd2e173094e0408592bfcfb69900ac5cda9400900`, signal `858e4285972dde54ff927b5a4ee5aded458296a9fc15c5657a4fc286eb59c4b9` | 20,984, 20,986 |
| Cancel (1,000 LEZ evenly over 1 hour; 974 LEZ back to the creator) | Pass | create `6d11a845c4919463585cd7c5d3c2de9aae65a10c0eaa915240f81b9889f89d08`, cancel `c7cfb659663f735ebe02b8e556894a52ba6b2eecd20a1e7bcf519213ba838a9c` | 20,988, 20,990 |

The private account went from 421 to 1,021 LEZ. Proofs were real: `RISC0_DEV_MODE` and `RISC0_PROVER` were unset in
every process, and the proof ran in `r0vm` on the Mac. Network fees for the seven transactions came to about 9.5 million
test LEZ, about 5.6 million of it the private claim. An earlier run the same day passed 6 of 7: its private claim
failed in Names Wallet 0.24.2, which Names Wallet 0.24.3 fixes.

## Step by step

This walkthrough records the complete RFP-017 Milestone 4 acceptance run inside a single clean Logos Basecamp 0.4.2: installing Vest (`0.11.2` / `0.10.2`) and Names Wallet (`0.24.3`) from their catalogs, connecting Names Wallet, creating a cliff-then-evenly schedule, claiming publicly, reviewing the private-claim fee/gas/disclosure summary and completing a real-proof private claim, creating and signaling a milestone schedule, and canceling a schedule.

1. Start a blank Logos Basecamp 0.4.2 workspace with no apps installed yet.

![Blank Logos Basecamp workspace](shots/01-blank.png)

2. Open **Applications → Manage Repositories** and add the Vest repository (`https://raw.githubusercontent.com/jefdiesel/vest/refs/heads/main/logos-repo.json`).

![Vest repository added in Basecamp](shots/02-vest-repo.png)

3. Select **Vest** under **Finance**, click **Install**, and confirm **Trust & install** for publisher **LNS** (key `5CFB 7A8B D7B9 F914`) to install `vesting_ui 0.11.2` and `vesting 0.10.2`.

![Trust and install Vest signed by LNS](shots/03-vest-trust.png)

4. Wait for Vest (`v0.11.2` + `v0.10.2`) to finish installing; both required packages show **INSTALLED** and the Vest icon appears in the sidebar.

![Vest installed in App Manager](shots/04-vest-installed.png)

5. Add the LNS repository (`https://logos-names.wrapit.workers.dev/basecamp/logos-repo.json`) and install **Names Wallet** (`names_ui 0.24.3` and `names 0.24.3` with its required modules).

![Names Wallet 0.24.3 installed in App Manager](shots/05-names-installed.png)

6. Open **Names Wallet** and verify the funded TEST account (`9B89xScz…bcCi`, `295,276,605 LEZ`) and private account (`8ygXg33j…nHat`, `421 LEZ`) on LEZ testnet 0.4.

![Names Wallet main account and balance](shots/06-names.png)

7. Open **Vest**, click **Connect**, and approve sharing the wallet's accounts in Names Wallet; Vest returns connected with both public and private accounts available.

![Vest connected to Names Wallet](shots/07-connected.png)

8. Go to **Paying out** and fill out a new schedule: `1,000 LEZ`, **Cliff, then evenly** (3-minute cliff, 15-minute end), cancelable, to `9B89xScz…bcCi`.

![Create cliff-then-evenly schedule form](shots/08-create-form.png)

9. Click **Create schedule** and review the program call, dry-run fee estimate (`about 706,712 LEZ`), and summary in Names Wallet before approving.

![Names Wallet approval sheet for create schedule](shots/09-create-approve.png)

10. After approval, schedule `2rcF8L…FEBd` lands in block `20,966` (`tx 9a078d…06fe`) and appears under **Schedules you manage**.

![Schedule created on-chain in block 20,966](shots/10-create-result.png)

11. Once the cliff passes, open **Claimable**, select schedule `2rcF8L…FEBd` with destination **My public account**, and click **Check claim** to review the claimable amount (`239 LEZ`), estimated fee (`About 473,368 LEZ`), and fee check before approving.

![Public pre-claim summary with amount and fee check](shots/11-public-claim-summary.png)

12. Approve the claim in Names Wallet; the public claim (`239 LEZ`) lands in block `20,970` (`tx f3321b…9246`).

![Public claim included in block 20,970](shots/12-public-claim-result.png)

13. After finality, select **Private account · `8ygXg3…nHat`** on the same schedule and click **Check claim** to inspect the sized fee (`About 5,578,552 LEZ`), gas check (`Fee check: ok`), and full privacy disclosure shown before approval.

![Private pre-claim summary showing fee, gas check, and privacy disclosure](shots/13-private-claim-summary.png)

14. Approve **Approve, prove and send** in Names Wallet; local RISC Zero proving completes in ~5 minutes and the private claim (`600 LEZ`) lands in block `20,981` (`tx 70a588…26c5`), increasing `Private/8ygXg3…nHat` from `421 LEZ` to `1,021 LEZ`.

![Private claim included in block 20,981](shots/14-private-claim-result.png)

15. In **Paying out**, create a second schedule using **Milestones** with 2 tranches of `100 LEZ` (`Total: 200 LEZ`) to the same beneficiary (`tx f73a48…0900`, block `20,984`, schedule `dgsHgd…jkW8`).

![Create 2-tranche milestone schedule form](shots/15-milestone-create.png)

16. Click **Unlock milestone 1** on schedule `dgsHgd…jkW8` in **Paying out** and review the program call (`about 644,656 LEZ` fee) in Names Wallet before approving.

![Names Wallet approval sheet for unlocking milestone 1](shots/16-milestone-signal-confirm.png)

17. Milestone 1 unlock lands in block `20,986` (`tx 858e42…c4b9`), leaving only **Unlock milestone 2** on schedule `dgsHgd…jkW8`.

![Milestone 1 unlocked in block 20,986](shots/17-milestone-signal-result.png)

18. Under **Claimable**, schedule `dgsHgd…jkW8` now shows `100 LEZ` ready to claim (`100 LEZ` still locked for milestone 2).

![Milestone 1 amount now claimable under Claimable](shots/18-milestone-claimable.png)

19. Because schedule 1 has fully unlocked, create a third cancelable schedule (`8QAbfU…sWpi`, `1,000 LEZ` evenly over 1 hour, block `20,988`, `tx 6d11a8…9d08`) and click **Cancel schedule** to review the confirmation showing `974 LEZ` returning to the creator while vested tokens stay claimable.

![Cancel schedule confirmation showing refund to creator](shots/19-cancel-confirm.png)

20. Approve the cancellation in Names Wallet; the cancel transaction lands in block `20,990` (`tx c7cfb6…8a9c`) and marks schedule `8QAbfU…sWpi` as `cancelled`.

![Schedule cancelled on-chain in block 20,990](shots/20-cancel-result.png)
