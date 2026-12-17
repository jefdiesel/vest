# Installing Vest in Logos Basecamp (RFP-017 U2: "loadable in Basecamp via git repo")

Recorded 2026-12-17 on a MacBook Pro (Apple chip): Logos Basecamp **0.4.2** (portable build, `logos-basecamp` 12e3506,
`logos-package-manager` 88fd48e), a **blank** profile each time, no wallet and no node. Both ways passed with no retries.
Vest (`vesting_ui` 0.11.2, `vesting` 0.10.2, both signed by the LNS key) opens read-only and reads live schedules from
the LEZ testnet (`testnet.lez.logos.co`).

| Way | Repository added in Basecamp | Install press → Vest open | Open → first chain data |
|---|---|---|---|
| A. From this git repo | `https://raw.githubusercontent.com/jefdiesel/vest/refs/heads/main/logos-repo.json` ([`logos-repo.json`](../../../logos-repo.json), [`basecamp/index.json`](../../../basecamp/index.json)) | 59 s (21 s download + install) | 22 s |
| B. From the Program Registry app | `https://logos-names.wrapit.workers.dev/basecamp/logos-repo.json` (serves the Registry app; Vest's registry listing #28 names it) | 53 s (31 s download + install) | 11 s (first schedules at 26 s) |

The registry listing (step B6) is the on-chain catalog entry: published by the LNS name `vest`, program
`Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`, and its three checks (LNS record, repository `metadata.json`, release
files) all passed.

---

## Option A: Install directly from the Vest Git repository

1. Start from a blank Logos Basecamp (no apps installed, no wallet set up).

![Blank Logos Basecamp workspace](shots/a01-blank.png)

2. Open **Applications**, click **Manage Repositories**, and paste `https://raw.githubusercontent.com/jefdiesel/vest/refs/heads/main/logos-repo.json` into **Add a repository**.

![Paste the Vest repository URL](shots/a02-add-repo.png)

3. Click **Add** so the **Vest** repository appears in the list and is enabled.

![Vest repository added and enabled](shots/a03-repo-added.png)

4. Go back to **Applications**, choose **Finance**, and click **Vest** to view its details (version `0.11.2` and its required `vesting` module `0.10.2`).

![Vest listed in App Manager](shots/a04-vest-listed.png)

5. Click **Install**; Basecamp asks you to confirm the dependency (`vesting v0.10.2`) and trust the signer (`LNS`, key `5CFB 7A8B D7B9 F914`). Click **Trust & install**.

![Trust signer and confirm install](shots/a03b-trust.png)

6. Basecamp downloads the `vesting` core module and the `vesting_ui` app from the GitHub releases referenced by the repository.

![Downloading Vest and its module](shots/a05-install.png)

7. When installation finishes, both packages show **INSTALLED** and signed by **LNS**, and the Vest icon appears in the sidebar. Click **Open**.

![Vest installed in App Manager](shots/a06-installed.png)

8. Vest opens in read-only mode (no wallet needed to browse), connected to `lez-testnet` (`testnet.lez.logos.co`).

![Vest open in read-only mode](shots/a07-vest-open.png)

9. Vest scans the chain and displays live vesting schedules and status from the network.

![Vest reading live schedules from LEZ testnet](shots/a08-vest-read.png)

---

## Option B: Verify and install from the Program Registry app

1. Start from a blank Logos Basecamp (no apps installed, no wallet set up).

![Blank Logos Basecamp workspace](shots/b01-blank.png)

2. Open **Applications**, click **Manage Repositories**, and paste `https://logos-names.wrapit.workers.dev/basecamp/logos-repo.json` into **Add a repository**.

![Paste the LNS repository URL](shots/b02-add-repo.png)

3. Click **Add** so the **LNS** repository appears and is enabled.

![LNS repository added and enabled](shots/b03-repo-added.png)

4. Open **Applications -> Developer**, select **Program Registry**, and install it (`registry_browser` 0.4.0 with `program_registry` 0.5.2), trusting **LNS** when prompted.

![Program Registry installed in App Manager](shots/b04-registry-installed.png)

5. Open **Program Registry** and search for `vest` to find the on-chain Vest listing (`#28`, `Vest v0.11.2`).

![Searching for Vest in Program Registry](shots/b05-vest-listing.png)

6. Open the **Vest** entry to run its three checks: LNS name record (`lns://vest`), repository `metadata.json`, and release files all pass (**Verified (digest)**).

![Vest entry verified in Program Registry](shots/b06-verified.png)

7. Scroll down to review **What should open** (`vesting_ui v0.11.2`, repository URL, file root `e2e3…3538`, `lns://vest`, and program `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`), then click **Install in App Manager**.

![What should open comparison and Install button](shots/b06b-what-should-open.png)

8. Confirm the Basecamp handoff prompt (**Use this app?** -> **App Manager**) by clicking **Open**.

![Basecamp intent chooser handing off to App Manager](shots/b07-install.png)

9. App Manager opens directly to **Vest** (`0.11.2`, **Signed by LNS**) with its required packages ready; click **Install** and confirm.

![App Manager opened to Vest details](shots/b07b-app-manager.png)

10. Once installed, both packages show **INSTALLED** and the Vest icon appears in the sidebar; click **Open**.

![Vest installed after Registry handoff](shots/b08-installed.png)

11. Vest opens in read-only mode on `lez-testnet` (`testnet.lez.logos.co`).

![Vest open in read-only mode](shots/b09-vest-open.png)

12. Vest scans the chain and lists live vesting schedules from the network.

![Vest reading live schedules from LEZ testnet](shots/b10-vest-read.png)

---

## Seen while recording

1. Way A showed a placeholder icon (`VE`) in App Manager: the icon file the index points at was missing from this repo.
   Added after the recording (`basecamp/6cdfed6a….png`); the installed app's own icon was right.
2. While the module downloads, App Manager briefly shows "Couldn't check who signed it" and the app's size alone, then
   "Signed by LNS" again once installed (Basecamp 0.4.2's App Manager, both ways).
3. Read-only Vest (no wallet) lists schedules it finds on the network under **Ready to claim** and **Claimable**. With no
   account connected none of them are the viewer's, so that heading is wrong in read-only mode. To fix in the next app
   version.
4. In the Program Registry 0.4.0, the small pill next to the listing still says "Listed (unchecked)" after its three
   checks passed. To fix in the next Registry app version.
