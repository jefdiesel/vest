# Live round, 2026-12-13: Vest 0.11.0 with a LEZ wallet folder (no Names Wallet installed)

- **Network:** official LEZ v0.4.1 testnet (`https://testnet.lez.logos.co`, `lez-testnet`)
- **Vest program id:** `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`
- **Host:** a separate test Basecamp 0.4.1 instance (headless kit), with only `vesting` 0.10.0 and `vesting_ui` 0.11.0 installed (`names` and `names_ui` not installed). Driven through the kit's QML inspector (real clicks on the app's own buttons; folder switching through the app's own functions).
- **Signer:** a fresh unencrypted LEZ wallet folder (creator `4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME`, funded with 30,000,000 test LEZ in block 15931), second account `C9AWKV37TC5Nq9LJp961Yv31qY6qBxhyZQsbutsa7aQm` (0 LEZ), private account `DNmUktwQLZvpE85TMDKWZwuyQXtu29aiaPTGZEBiK97y`. A second, password-protected folder was used for the password checks. All amounts are test LEZ.

## Build 1 (commit `bef5109`, packages `c0dae732…` / `be41e0ad…`), 08:13–09:33 EST

| Step | Result |
|---|---|
| Open with no wallet | Chain view opened only after about 4 min (Names check retried until it gave up). Then listed 10 schedules read-only. **Fixed in `9488047`** (read-only chain read starts after 3 s if Names does not answer). |
| Wrong folder path | `"No LEZ wallet folder found at that path."` Read-only list kept. |
| Open folder | 5 accounts (3 public, 2 private) with balances. |
| Create 1,000 LEZ, linear 10 min, to self | Landed (creator balance `30,000,000 → 29,263,768`), but the app timed out and said `"No answer yet. Check the list before sending again."` Schedule `EMAZAac5qxyR6ktVpQLNaLF87vFgkyftZxXTCmbWz1Tn`. |
| Public claim 415 LEZ | Sheet: fee `473,368 LEZ`, `"Fee check: ok"`. Landed in 2 min 12 s: `"Claimed 415 LEZ · transaction 41a1de…2a8e"`. Balance `28,790,815 = 29,263,768 − 473,368 + 415`. |
| Private claim to `DNmUkt…K97y` | Sheet: fee about `5,569,072` (at most `5,670,056`), reserve shown, privacy disclosure shown. Real proof, about 10 min: `"Claimed 585 LEZ privately · transaction 318fcf…7e8b"`. Creator `23,230,359`; private account `585 LEZ` after refresh. |
| Create 2,000 LEZ, linear 1 h, to `C9AWKV…` | `"No answer yet"` again; landed more than 10 min later (schedule `9ftZD1…YQWx`). Module was blocked by sends and the scan; 27 timed-out calls in the session. |
| Cancel that schedule | Sheet: `"locked amount 1,594 LEZ … goes back to you"`. Landed about 5 min after confirm; app said `"No answer yet"`. |

**Root cause of build 1 timeouts and fix:** a synchronous wallet-folder send blocked the single-threaded module until the network included the transaction (2–5 min on the testnet that morning). Fixed by moving all wallet-folder sends to background worker jobs (`wallet_send_start` / `wallet_send_status`, commits `536feef` and `46aae29`).

## Build 2 (commit `46aae29`, packages `a3000226…` / `90316887…`), 11:35–11:54 EST

| Step | Result |
|---|---|
| Open with no wallet | Chain view open within seconds of loading the app; 8–10 schedules listed read-only. |
| Password-protected folder, wrong password | `"Wrong password for this wallet folder."` Read-only list kept; password field cleared. |
| Same folder, right password | Opened. The password appears in no line of Basecamp's log, in no file under the test copy, and not in the module's `settings` answer. |
| Create 3,000 LEZ, linear 1 h, to `C9AWKV…` | Background job `ws-1`: 125 s. `"Created schedule 0 · 2LHKFP…ReXZ · 3,000 LEZ · transaction 993484…8c5b"`. 0 timed-out calls. Creator `21,815,356 → 21,077,388`. |
| Cancel it | Status line: `"Sending… waiting for the network to include it. This can take a few minutes. Elapsed: 5 s."` Job `ws-2`: 67 s. `"Cancelled schedule 0 · 2LHKFP…ReXZ. 2,959 LEZ went back to the creator · transaction 91b1a2…5104"`. Creator `20,403,219`. |
| Create 1,000 LEZ, linear 3 min, to self | Job `ws-3`: 83 s. `"Created schedule 1 · 2uH8CV…2r6M · 1,000 LEZ · transaction 79c052…c46e"`. Creator `19,667,251`. |
| Public claim where the beneficiary holds 0 LEZ (`C9AWKV…`, 41 LEZ claimable) | Refused before sending: `"Not enough LEZ for the fee: add at least 583,400 LEZ (holds 0 LEZ; needs 583,400 LEZ), then Check claim again."` Claim button disabled; nothing sent. |
| Public claim 1,000 LEZ | `"Fee check: ok (holds 19,667,251 LEZ)"`. Job `ws-4`: 73 s. `"Claimed 1,000 LEZ · transaction 247e19…5e21"`. Creator `19,203,003`. |

## Coverage notes

- **Not repeated on build 2:** the private claim (its code path did not change; it passed with a real proof on build 1).
- **Not yet run in this round:** the same journeys with Names Wallet installed (regression check), make permanent, unlock milestone, transfer, token schedules in wallet-folder mode, and resuming an active send after closing the app mid-send.
- **Other observations:** the chain scan once reported `getBlockRange: RPC error -32008: Response is too big` and retried by itself; right after opening a folder the account count line can read `"Open (0 accounts)"` for a few seconds until the first account refresh completes.
