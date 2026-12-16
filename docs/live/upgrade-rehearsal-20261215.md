# Vest program update rehearsal on a private LEZ v0.4.1 chain

Date: 2026-12-15. Everything below ran on a private, loopback-only LEZ v0.4.1 chain that was started for this test and stopped at the end. Nothing was sent to the official testnet; it was only read (one read of the program header).

## Verdict

**SAFE TO LOAD OVER `Ag79c…` ON THE OFFICIAL TESTNET: not until the new guest is built reproducibly, its image id is pinned, and the update smoke (including the 129 batch) is repeated on that exact ELF.** The new code itself passed every check that could be run here: existing schedules keep their bytes and keep working with old and new clients, and the new float instructions and guards behave as described. What is missing is the release artifact: the rehearsal ran on a native (non-reproducible) build of the new guest, because the reproducible Docker build could not run on the build host.

Before the load:

1. Build the new guest with the reproducible workflow, pin its image id, and repeat the short smoke (update, byte diff, one claim, one top-up, the 129 batch dry run) on that exact ELF.
2. Commit the regenerated `idl/vesting.spel.json` (step 7).
3. Read the three findings below.

## Findings to read first

1. **The new image id is not pinned.** The reproducible build needs RISC Zero's `linux/amd64` builder image. On the arm64 build host it runs under emulation and was killed during `cargo fetch` with `cannot allocate memory` (the Docker VM had 10 GiB). The old guest was therefore not rebuilt either: the existing CI artifact of the reproducible build of `657e2f3` was used, and its image id was recomputed locally.
2. **`WithdrawFloat` "after full claim" and "after cancel once the vested part is claimed" cannot be reached as separate withdrawals.** The transaction that makes the last claim already returns the whole remaining float to the creator (the automatic refund, present in the old program too, now with a `FloatRefunded` event). A withdrawal sent afterwards answers code 29 (no float left). Three cases were observed on chain (full claim, cancel then claim before the update, cancel then claim after it). That an explicit `WithdrawFloat` can therefore only succeed through the 365-day branches is a conclusion from reading the refund block at the end of `run_op` in `program/src/lib.rs`, not something every path was run for. The money ends up in the same place (the creator), so this is not a safety problem, but the help text and docs describe two withdrawal cases that never happen.
3. **A top-up that does not declare the schedule's native account is refused by the chain, but the client-side simulation says it applies.** The dry run of the malformed transaction reported `action: applies` (86,965 cycles). Sent for real, it was included and marked `reverted`, with no state change and only the fee charged. The reviewer's assumption holds on the executor; the wallet simulation is not a reliable check for this shape. The JSON-RPC gave no revert reason, only the status; the fee charged shows the guest ran to its end and the transaction was rejected afterwards (step 5e).

Smaller notes:

- A transaction that is forced through after its simulation reverts is charged at the full declared gas (about 80,006,000 native at base fee 8), because the wallet declares the 10,000,000 cap. Ordinary clients never send these.
- A native batch of 129 fits on the new program with 49,839 cycles to spare (9,950,161 of 10,000,000; the old program used 9,938,125). 130 reverts on both. The margin was measured on the native build and should be re-read on the pinned ELF.
- The sequencer used here has no `getEvents` method and no indexer was run, so the new float events could not be read back from a chain (step 6).

## Image ids

| Guest | Image id | ELF sha256 | Build |
|---|---|---|---|
| OLD Vest (`657e2f3`) | `1335ec31e2d9cfea39dedfd6a97444cc72bd6aa020d88b99c7c06a652ab553f0` | `821cd33a79a22c3b37b196eb71d0668b7007e1781bce3b92054c631b24e07c17` | CI artifact of the reproducible Docker build (not rebuilt here); 346,060 bytes, 4 segments |
| NEW Vest (program next) | `123d92e89e4edf64153a42596ff40bd98351cc63f5c6fbb8ad03cd3033829b70` | `57a9117552d1cadecfef2a84972a1389be2caca4507439ac3982d9c04e13d0fb` | **native build, not reproducible, not the id a release will have**; 360,924 bytes, 4 segments |
| Token program used | `54f2860c965d0251c0a86cb6608a111a47a3ca694237bcb59c0e93645fc6c8c7` | `8b1623898dd9aed305eeb0af672318b53c1c0607b6abf40c018ccf10bdbfc264` | CI artifact of the same reproducible build |

The old image id `1335ec31…53f0` equals `deploy/expected-image-ids.txt` and the README's deployment table in the new tree, and the image id read today from the header account of `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` on the official testnet (read-only `getAccountView`). The `657e2f3` tree's own copies of those two files are older: they still name the build before it (`2358eeff…`, commit `b0e284e`), because the id of a commit's build can only be recorded after that commit.

## Result per step

| # | Step | Result |
|---|---|---|
| 1 | Build both guests reproducibly, record image ids, confirm the old id | **FAIL for the reproducible builds** (Docker builder out of memory); old id confirmed from the CI artifact and the live header; new guest built natively |
| 2 | Private chain, token program, OLD Vest deployed updatable, config initialized | PASS |
| 3 | Schedules of each kind and state with the old client, raw bytes dumped | PASS (31 schedules, 19 state changes, 1 private claim, 1 batch of 129) |
| 4 | `program-loader update` to the NEW guest at the same program id | PASS |
| 5a | Raw bytes unchanged; everything decodes with the new client | PASS |
| 5b | Old clients still claim, cancel, signal, transfer | PASS |
| 5c | New client on old schedules; float top-up and withdraw | PASS, with finding 2 (two withdraw cases are unreachable) |
| 5d | Sink guards: zero account, the schedule's own account, the config account | PASS (codes 31 and 32) |
| 5e | Top-up that does not declare the schedule's native account | PASS on chain (reverted as a whole, no state change), with finding 3 |
| 5f | New schedules after the update; native batches of 121 to 129 | PASS |
| 6 | Float events read back with `tools/indexer/query-vest-events.py` | NOT RUN (no indexer and no event store on this chain); the tool's own 6 decoder tests pass |
| 7 | SPEL IDL regenerated, `--check` | `--check` against the committed file FAILS as expected (the committed file predates the change); the regenerated file passes `idl-check` and `--check`; additions only |
| 8 | Chain and Docker stopped | PASS |

## Environment

- Chain: the repository's own `vest-local-chain` (the e2e crate's standalone LEZ v0.4.1 sequencer, tag `v0.4.1`, commit `3478211`, Bedrock mocked), 3 s blocks, loopback only, `RISC0_DEV_MODE=1` (dev-mode receipts; private claims here carry no real proof). Zone `d73e3267b7a2ef457f1e5b82176d328d967aa9ad41a710efa56d1e7c742a1a65`. Blocks 1 to 984.
- Clients:
  - `old`: the CLI built from `657e2f3` (`--features lez`).
  - `old011`: the 0.11.0 CLI binary used for the 2026-12-14 live testnet round, sha256 `9fbff7815f015e6e9e814f3bc6400d8f59b3c2f8c6f1f8ea95c883cb3b1bbcc6` (built from the 0.11.0 working tree, which carried no commit id; it predates the program change).
  - `new`: the CLI built from the new tree, unmodified.
  - `probe`: the new CLI with test-only environment switches, built from a separate copy: skip the client-side checks, send although the simulation reverts, leave the schedule's native account out of a top-up, print the next schedule address, and a client batch limit of 200. It is not part of the release.
- Wallets: new throwaway wallets made for this run. The payer is LEZ's published local-test genesis account.

| Role | Public account |
|---|---|
| Creator, payer, holder of the program header key | `7VDm7YRPvimbZgCzuFqCGf6RwPsTV3XY5W9DzT71oain` |
| Beneficiary | `B6ndMHsoCszuGfMLvSM2DHW38SnBj9u3zxAYppopeEUw` |
| Second beneficiary (transfer target) | `B9voDeEz2o71PXrapEyUvdJ2AEoJgN8jtCfwvb4Ayacn` |
| Stranger (pays top-ups) | `HC2xAmtUtbcvPWnSNi9vy2vNCuhNw3kkPmXExwJw4ghr` |
| Vest program (header account) | `9Jgsk7tH7WszsT6s9CpGJC4BjN4koyLfZQabc14njmbp` (`7b6574b2234e1ce7e1a5f079bd1820e716b8a453203d1fd43581502c71e5c8d3`) |
| Vest config account | `BdsLuMpJshiyaFsWsURYHyvtfyZMeAUbGYFK2wdyfiyu` (`9e06b39a3be823dc819a997da4af76fe66e7baf1d2de4c106a5ea12941d05d98`) |
| Token program | `48F8U427488DrerrqLVjerE3iwMrqhZdz2U4MZex1p3q` |
| Token definition | `9fb55d1f0531347a2f39f21a4f9da9ed81100c73962be069ff834fbc5f832532` |

## Step 1. Guest builds

- `deploy/repro-build.sh` on the `657e2f3` tree: the builder image `risczero/risc0-guest-builder:r0.1.97.0@sha256:7ae0a27f…4468` was pulled and verified, then `cargo +risc0 fetch` inside it was killed after 53 s: `ResourceExhausted … cannot allocate memory`. The builder image has no `git`, so fetching with the git CLI is not an option. The VM settings were left as they were. The new tree was not tried in Docker after that.
- OLD: the CI artifact of the reproducible build (`vesting_guest.bin`, sha256 `821cd33a…7c17`). `vesting image-id` on it gives `1335ec31…53f0`, 4 segments.
- NEW: `cargo build --release --locked -p vesting-methods` with the RISC Zero Rust toolchain 1.97.0 (the path the e2e workflow uses). Image id `123d92e8…9b70`. A reproducible build of the same source will have a different id.

## Step 2. Chain and old deployment

- Token program and old Vest deployed with `vesting deploy` (updatable: no `--immutable`). Vest header image read back: `1335ec31…53f0`.
- Token created (supply 1,000,000,000,000), holdings initialized for both beneficiaries.
- Program account funded, `init-config` sent: tx `7888890e9e667f3a4ab6e9b36c50df88afe29ad67d1d6354c6b1faf2b00db9bb`, block 84. `show-config`: initialized, token program `48F8U4…1p3q`.

## Step 3. Schedules before the update

Made with the 0.11.0 client on the old program (Appendix A and B):

- Native linear: untouched (2), partly claimed (2), fully claimed, cancelled without a later claim (2), cancelled then claimed.
- Native cliff + linear: untouched, partly claimed.
- Native milestone, two tranches, tranche 0 signalled (2).
- Made irrevocable; transferred to the second beneficiary; transferable and not yet transferred.
- Token linear, not sponsored: untouched (2), partly claimed (2), cancelled.
- Token, sponsored (float 30,000,000, 10,000,000 per private claim), eleven schedules: active (3), partly claimed, cancelled with vested tokens unclaimed, cancelled with nothing vested (the old program refunded its float at once), ending within minutes, ended more than 365 days ago (2), milestone with tranche 0 signalled, and one with a private claim already made (float 20,000,000).
- A native batch of 129 with the `657e2f3` client: dry run 9,938,125 cycles, sent, tx `dbd2c72b9188…`, block 576. 130 reverts in the dry run (cycle budget).

Raw bytes of all 31 schedule accounts (Vest state, native account, token escrow), the config account and four wallet accounts were read with `getAccountView` at block 580.

## Step 4. Update

`vesting wallet program-loader update --elf <new ELF> --header Public/9Jgsk7…jmbp --segments <4 new accounts> --payer Public/7VDm7Y…oain`

| Transaction | Block |
|---|---|
| `d911c3b00cd3d1e1cb62fd7cebe4b8d1831fd6ccb211e24f669458a72aad0b55` | 588 |
| `da110235196ddc55a959ccb2f75df0ff38344ce273c0074b606322478b824f42` | 592 |
| `244435b731b0bee9440eb4fa24d71e2e4d6342c253e0a346658d07ad47edb741` | 596 |
| `2f0cdc46dce70dd4695569dcdf2061f8081a914c8faf8ebe03314d28a1b0c5de` | 600 |
| `891e904efef302e53ae30dea3b7ded30ea3eda718f2a3d43460721e714a784e7` | 604 |

Header image before: `1335ec31…53f0`. After: `123d92e8…9b70`. Program id unchanged: `9Jgsk7tH7WszsT6s9CpGJC4BjN4koyLfZQabc14njmbp` (`7b6574b2…c8d3`). Config still initialized with the same token program. The update cost the payer 7,128,120 native (base fee 8).

## Step 5

### 5a. Bytes and decoding

Second raw read at block 608, straight after the update and before any other transaction: 35 of 36 accounts byte-identical. The one difference is the payer's native balance (the update fee). Every schedule's Vest state, native account and token escrow, and the config account, are unchanged. `show` on all 31 schedules passes with the new client, the `657e2f3` client and the 0.11.0 client (93 of 93); `list` and `show-config` pass.

### 5b. Old clients on old schedules, new program

All pass (Appendix C, section 5b): claim (untouched, partly claimed, cliff, after cancel, by the new beneficiary of a transferred schedule), cancel, signal a milestone, transfer, on native and token schedules. Refusals keep their codes: 9 (nothing to claim), 10 (old beneficiary after a transfer), 14 (cancel on irrevocable), 15 (cancel twice), 18 (signal twice). A private sponsored claim sent by the `657e2f3` client drew 10,000,000 from the float (30,000,000 to 20,000,000; tx `668ace6d4069…`, block 722).

### 5c. New client; float top-up and withdraw

Old schedules with the new client: claim, cancel, signal, transfer, claim after a cancel made by the old client and the reverse, all pass.

Float results. "Client" is what the unmodified new client says. "Chain" is the guest's answer when the client checks are skipped: where no transaction is named, it is the wallet's local simulation of the program read from the chain (the same ELF the chain runs), not an included transaction; where a forced send is named, the transaction was included and reverted.

| Case | Client | Chain | State and balances |
|---|---|---|---|
| Top-up 10,000,000 by a stranger, active schedule | accepted, tx `85b6fb874847…`, block 792 | applied | float and schedule native 30,000,000 to 40,000,000; stranger down 10,701,976 (amount + fee 701,976) |
| Top-up 9,999,999 (below per-claim) | code 33 | code 33; forced send tx `a2734d323413…`, block 797: included, reverted | schedule state unchanged; sender charged 80,005,992 |
| Top-up 0 | code 26 | code 26 | none |
| Top-up on a native schedule / a token schedule without sponsor | code 27 | code 27 | none |
| Top-up on a cancelled schedule (vested unclaimed, and nothing vested) | code 34 | code 34 | none |
| Top-up on a fully claimed schedule | code 35 | code 35 | none |
| Top-up on a schedule ended more than 365 days ago | code 36 | code 36 | none |
| Top-up on an ended, unclaimed schedule (ended minutes ago) | accepted, tx `1c898fa4e825…`, block 819 | applied | float 30,000,000 to 40,000,000 |
| Withdraw while tokens remain claimable | code 30 (active; ended and unclaimed) | code 30 (active; ended and unclaimed; milestone); forced send tx `332694076c29…`, block 801: included, reverted | schedule state unchanged; sender charged 80,005,864 |
| Withdraw by a non-creator | code 28 | code 28 | none |
| Withdraw on a native or unsponsored schedule | not run | code 29 | none |
| Withdraw on a cancelled schedule with vested tokens unclaimed | code 30 | code 30 | none |
| Cancelled before the update, vested part then claimed (tx `72649f058ba2…`, block 806) | claim sent | applied | that claim returned the float: creator up exactly 30,000,000; schedule native 0, float 0, escrow 0; beneficiary got 104,360 tokens |
| Withdraw after that | code 29 | code 29 | none |
| Cancelled after the update with vested tokens unclaimed (tx `f737815f782d…`, block 810), then claimed (tx `8d920eb6ae21…`, block 814) | cancel and claim sent | applied | float stayed 30,000,000 after the cancel; the claim returned it: creator up exactly 30,000,000; withdraw afterwards: code 29 |
| Full claim of an ended sponsored schedule (tx `c7644d04bd0b…`, block 823) | claim sent | applied | creator up exactly 40,000,000 (float incl. the stranger's top-up); beneficiary got 1,000,000 tokens; schedule native 0, float 0 |
| Withdraw after full claim | code 29 | code 29 | none |
| **Withdraw allowed: ended more than 365 days ago, nothing claimed** (tx `6ce901f1fa0b…`, block 828) | `withdrew 30000000` | applied | schedule native 30,000,000 to 0, float 0; creator up 29,335,304 (30,000,000 less the 664,696 fee); **token escrow unchanged at 1,000,000** |
| Double withdraw | code 29 | code 29; forced send tx `a09cf3540359…`, block 832: included, reverted | schedule state unchanged |
| Beneficiary claims after the creator's withdrawal (tx `46b7f4be5327…`, block 836) | claim sent | applied | beneficiary got all 1,000,000 tokens; escrow 0 |
| Private claim of a whole schedule (tx `0cca3e7082d2…`, block 841) | claim sent | applied | float 30,000,000: 10,000,000 drawn to the private destination, 20,000,000 returned to the creator |
| Private claim, new client, schedule already drawn once before the update (tx `63c73a49e9fd…`, block 850) | claim sent | applied | float and schedule native 20,000,000 to 10,000,000 |

What was asked and what happened:

- Top-up accepted: yes.
- Top-up smaller than per-claim refused: yes, code 33.
- Top-up on cancelled / fully claimed refused: yes, codes 34 / 35.
- Withdraw refused while tokens remain claimable: yes, code 30.
- Withdraw allowed after full claim: **not reachable** (finding 2). The float goes to the creator in the claim's own transaction; a withdrawal afterwards gets code 29.
- Withdraw allowed after cancel once the vested part is claimed: **not reachable**, same reason.
- The float goes to the creator and escrowed tokens are untouched: yes (the 365-day withdrawal, and every automatic refund).
- Double withdraw refused: yes, code 29.

At the end of the run every token schedule's native balance equals its float counter (Appendix D and the final dump); none is below it.

### 5d. Sink guards

- `ClaimAsOf` to the zero account, the schedule's own account, the config account: code 32, native and token schedules. Forced send of a claim to the schedule's own account: tx `e02a80fb88f4…`, block 857, included and reverted, schedule unchanged. The 0.11.0 client, which has no client-side guard, is stopped by its own simulation with the chain's code 32. The new client refuses before simulating.
- `TransferBeneficiary` to the same three: code 31, all from simulations of the on-chain program (the `657e2f3` client, which has no client-side guard, for all three; the probe for the schedule's own account and the config account). No transfer to a sink was force-sent: the probe's attempt at the zero account was refused by its own client code before sending. A transfer to a real account still works afterwards (tx `d3e91bad4495…`, block 866).
- `Create` with the beneficiary set to the zero account (native and token) or the config account (native), and a batch of three with one zero beneficiary: code 31 through the `657e2f3` client. `Create` with the beneficiary set to the schedule's own future account: code 31; forced send tx `2974ed574081…`, block 871, included and reverted, no schedule account created.

### 5e. Top-up without the schedule's native account

The probe client built the same `TopUpFloat` (10,000,000, signed by the stranger) but declared four accounts instead of five: the schedule's native account was left out.

- Dry run (wallet simulation): `action: applies`, 86,965 cycles, fee 701,192.
- Sent: tx `03684d417bb8e684fcae6020d5192a4839f50c82d18786d6b3e27a4a0992d40e`, included in block 875, status `reverted` (`show-tx`: "reverted in block 875"). `getTransaction` returns the transaction; the node gives no revert reason and the sequencer log has none.
- State before and after: schedule native 30,000,000, float 30,000,000, state hash `13dfa1d01253` both times; the stranger paid the fee only (6,887,879,896 to 6,887,178,704, i.e. 701,192); creator unchanged.
- The fee equals the simulated cost exactly: 86,965 cycles x 8 + 684 bytes x 8 = 701,192. The forced sends that revert inside the guest were charged the whole declared 10,000,000 gas instead. So here the guest ran to its end and the executor rejected the transaction afterwards.
- Control: the same top-up with the account declared applied in block 880 (tx `3d4f641a8b6d…`). The schedule then held 40,000,000 native and float 40,000,000, that is 30,000,000 + 10,000,000: nothing from the reverted transaction arrived later.

So the transaction fails as a whole and the float cannot be raised without the native transfer landing.

### 5f. New schedules and batches after the update

- New client: native linear (create, claim, cancel, claim), milestone (create, signal, claim, make irrevocable, transfer), sponsored token (create, top-up 15,000,000 by a stranger, public claim, private claim drawing 10,000,000, withdraw refused with code 30, cancel, last claim returning the remaining 35,000,000 float to the creator). All pass.
- `657e2f3` client: create and claim on the new program pass.
- Batches (native, `--gas-limit 10000000`):

| Batch | Client | Result |
|---|---|---|
| 120 | new | sent, 120 created, tx `8e766005e98d…`, block 956 |
| 121 | new | refused by the client: "A native batch carries at most 120 schedules (the chain fits 129; the on-chain bound is 140)" |
| 121 | old | dry run applies |
| 125 | old | dry run applies; sent, 125 created, tx `f4d080534d7e…`, block 964 |
| 129 | old | dry run applies at 9,950,161 cycles; sent, 129 created, tx `f61d509a4036…`, block 969 |
| 129 | probe (new SDK, limit raised) | dry run applies at 9,950,189 cycles |
| 130 | old | reverts: cycle budget exceeded (same as on the old program) |

## Step 6. Events

Not run. The sequencer used here answers `getEvents` and `getStatus` with `Method not found`, and no indexer was run (the indexer follows a Bedrock node, which this chain mocks). Whether this sequencer keeps the events internally was not checked. `tools/indexer/test_query_vest_events.py` passes (6 tests), which covers the decoders for the four float events but not a read from a chain.

## Step 7. IDL

- `scripts/generate-idl.sh --check` against the committed `idl/vesting.spel.json`: fails, as expected, because the committed file was not regenerated after the change.
- `scripts/generate-idl.sh` (SPEL v0.8.1): succeeds; `idl-check --require-config-state` says the result matches the program byte for byte (messages, tags, state, events, selectors).
- Diff, committed against regenerated: 202 lines added, 0 removed.
  - Messages 8 to 10: `TopUpFloat` (tag 8), `WithdrawFloat` (tag 9). The eight existing entries are unchanged.
  - Events 7 to 11: `FloatToppedUp` (`ace921d650f07cfe`), `FloatWithdrawn` (`935719c82b800577`), `FloatDrawn` (`4e0342583ed00ce2`), `FloatRefunded` (`74ca136cae293329`). The seven existing entries are unchanged.
  - Types 18 to 22: the four event structs; `Event` gains four variants and `Op` two, all appended after the existing ones.
  - Nothing renumbered. This IDL format carries no error table, so the new error codes 26 to 36 do not appear in it.
- `--check` run again on the regenerated file: passes.

## Step 8. Shutdown

The chain process was stopped (its port is closed). The Docker VM that was started for the build attempt was stopped again. Left behind in Docker by the build attempt, nothing deleted: the builder image (about 7 GB, also tagged `risczero/risc0-guest-builder:r0.1.97.0`), and an `alpine:latest` pulled for `linux/amd64`. The Docker context is `default`, as it was before. The work folder was kept.

## Not covered

- A reproducible build of either guest on this host, and therefore the release image id.
- Real proofs: private claims used dev-mode receipts.
- Events read back from a chain.
- The 365-day branches for a cancelled schedule and for a milestone schedule (only the "ended more than 365 days ago" branch could be set up, by creating a schedule whose end lies in the past).
- A private claim racing a top-up or a withdrawal (review item P-02).

## Appendix A. Schedules made before the update (step 3)

All made with the 0.11.0 client on the old program. Amounts in base units. Sponsored = fee float 30,000,000 native, 10,000,000 per private claim.

| Label | Schedule account |
|---|---|
| n-lin-untouched-a | `322dd0c0677fa2cf9a3c2752bfbbc21039921643a3df8bb8f75f4a718226a47b` |
| n-lin-untouched-b | `d371f685115ab110e6aa0af6eaa51b22422bddd59cd83bf6a40d2165297a7bed` |
| n-lin-partly-a | `af8d8325185b8521d67c976d5c179e84cf0db6b826f503b347759125b4cdd68f` |
| n-lin-partly-b | `a6aef3297327dd45ed9ac2389a789db9a4e3863af43209be46d92cfda5f6e33f` |
| n-lin-cancel-noclaim-a | `cce50633b77fdb68a303c717f3e11c118ceeb03b94b6c9e292c91e16d106ee7a` |
| n-lin-cancel-noclaim-b | `ec74d6e015f8aef30b067ec721d45dbbce0b73dc2c4790aab704d364f868ecf6` |
| n-lin-cancel-claimed | `5117ac3762cacf34a30440956708f2fef7dbcee0fa2c8d09e34c07a12cc7bdf7` |
| n-lin-full | `45face599b9f693ace763422c6148672090bfce81537adf02fbfc2b1cbdd45b6` |
| n-cliff-untouched | `ff43f2e4f096636a973f6b2df4e89748db923ef3a1b5476297292314881ada12` |
| n-cliff-partly | `809137a393fdb3dd89ef2d2cc70300630a374558dd1cc1912acfb69028ee84c0` |
| n-ms-a | `93c16d109f6d3537a8e490d0ae840aad82db9fb563b5e746caf5eb5f0f4581ee` |
| n-ms-b | `d5d1e4f3798011c4a8d942d590dc861eef4825648a93142d8404bf95b84f436a` |
| n-irrevocable | `bd383a00a04647629719ad9bd98dd20a755dd6b6d2ca949c40024de972d736b4` |
| n-transferred | `16c4abffc0735fa7ea4eb4bef8f6ab063aa1eddd1c0b1634cbee897f7f3ef70f` |
| n-transferable | `f4a9ac555021e12d03a26c1a8dbd18737a06a96dfc0c5a50b0495ee089097ccc` |
| t-lin-untouched-a | `be36b4add3e6df8856c75c4f239e9bab543a1c4a691ff88e4f9bc16290f1a8d3` |
| t-lin-untouched-b | `7284ece6985f304e8233867c90819020b9d1c2648023711d0180074cd7a07c66` |
| t-lin-partly-a | `d3d293b25a8e8cddb24688eaeff00a93144f5ab92e8876baf080277a35511164` |
| t-lin-partly-b | `27bcf3d8c80ef1ec9c3a061cca2a98771c79077f8176f05f8158360cab396cda` |
| t-lin-cancelled | `49fc3e14f9ad3ddef51a7f586c8e6068db25b494e141dfc821e642b7bbc3b24d` |
| s-long-a | `72ef1de05bcbddcd67ab352a343d451c9153af435ee46c339755195bf6af24c3` |
| s-long-b | `0cbf5c08db078b237cfb136e0a0ebee459dbfc363e45c1508f602e42d78156c5` |
| s-partly-cancel-later | `56ed92c8a6c7a3d432e84eba42d9958343b0990c43877ea2290d487443b8122b` |
| s-cancelled-unclaimed | `d5c573011ddb853461adb147c74fe25965a1329fcc7f5fd94559d66ba073085e` |
| s-spare-e | `4e7f11a99c85815ead32d64b2321f09c075c0c23f361c57bc9f2eaebdd6bd19c` |
| s-private | `5af30a8de05dbff2af5e0071c4500ffa1c51adeb5904ea1ca10089c2c9a3a14f` |
| s-ends-soon | `d6d174f31c8517c3ecf0761f18f3256f78d2c3aa9d899b5836cf4c21099adc49` |
| s-past-365 | `48b0af60fb1c3aecae2de175f1dc257cf3b65e348e21f1c57f1148dc9bcf673e` |
| s-past-365-b | `3a034c8699f6c74d989145b65bc19dd775592836800a8823eda447861c384796` |
| s-ms | `2da526bf38ff6514bc29b9c53360d723acb65b3ab7d6790009d9e852730164ee` |
| s-cancel-zero-vested | `3c6ba65c63e7f298e2d270ef6a575178f3ded3f3af47727d86a6c89a9a916b81` |

## Appendix B. Setup, pre-update and update transactions (steps 2 to 4)

`want`/`got` are the command's exit (ok / fail). The old client built from `657e2f3` exits non-zero after a dry run by design; its dry-run rows show the report text.

| Phase | Step | Client | Want | Got | Transaction(s) | Block(s) | Output |
|---|---|---|---|---|---|---|---|
| setup | fund-B | new | ok | ok | `a541edbec260632bc9f6ce1b240bf863203bf5c5d48f1067af403b280d528e14` | 15 |  |
| setup | fund-B2 | new | ok | ok | `ed8fcaa09383375458550cd797e162dda7ced66b4f611ad546c53dd9608a0074` | 20 |  |
| setup | fund-X | new | ok | ok | `ac8c191fad166829156fdb672e9c98c8a0a4626b7d5860a164ca4dab7fa9b1f5` | 24 |  |
| setup | deploy-vesting-old | new | ok | ok | `5fbdb6b5e2348d61dfd1b58d211812b4e1866254d1702deda196bcbafdf1b2a7` `f4715267a87e72c9450121e6686731567ea006f78829b69c03ede8d6a83337c6` `46859c3f0fbeed8d4a74bde43c06cd5d5b4c86cadc82284832e13fa72d1a22be` `c77e711eab66e9662e5f3ed6a413c404858a6588464097c8bcaa3d545129da8e` `e111c4c6c989efe63ced3171e89556427c5a51f0cb63668a52b981f250555ae1` | 31,35,39,43,47 | program 7b6574b2234e1ce7e1a5f079bd1820e716b8a453203d1fd43581502c71e5c8d3 |
| setup | deploy-token | new | ok | ok | `9e7a1553b837294e4ae6bd0c283d473d4c886cd8f15be1a88d40b94f43691eae` `29d90ac768f7b68a43515c0bec14ef8233c73cc41261af00cdb718b0c217dee3` `3c321f69a8035a5a8f423ad671c5721be47a3257033e29ba5eb63fb0be7329e7` `d27ad0174dab5ea6a7d062368e2dc66129c12aa9c12d8e4d040c1b2bab0b5087` | 51,55,59,63 | program 2e6e1a12d71d6d9df517457d78333daf8887c031975a11e4ca51c7460705ffd0 |
| setup | token-new | new | ok | ok | `d357717aace7cdce6c1ca88f54e9eb7580b6cd809951d1dc3cb328d92df09424` | 67 | definition 9fb55d1f0531347a2f39f21a4f9da9ed81100c73962be069ff834fbc5f832532 |
| setup | token-init-B | new | ok | ok | `daefe75f131bcbd57fa00a621d4fe053b24f517a4d00f4161fbda96df94d0364` | 71 |  |
| setup | token-init-B2 | new | ok | ok | `aa5055e8bf3d30bd79e926f1ba54749842df83fe300a1cec8e996f12209e5c89` | 75 |  |
| setup | show-config-uninit | new | ok | ok |  |  | program: 9Jgsk7tH7WszsT6s9CpGJC4BjN4koyLfZQabc14njmbp (7b6574b2234e1ce7e1a5f079bd1820e716b8a453203d1fd43581502c71e5c8d3) status: uninitialized (token  |
| setup | fund-program | new | ok | ok | `f5876f3ce7bff5c40adf2c10380fb21b76c0579da91abb90c0b9a2910e494b4d` | 79 |  |
| setup | init-config | new | ok | ok | `7888890e9e667f3a4ab6e9b36c50df88afe29ad67d1d6354c6b1faf2b00db9bb` | 84 |  |
| setup | show-config | new | ok | ok |  |  | program: 9Jgsk7tH7WszsT6s9CpGJC4BjN4koyLfZQabc14njmbp (7b6574b2234e1ce7e1a5f079bd1820e716b8a453203d1fd43581502c71e5c8d3) status: initialized |
| pre | mk-n-lin-untouched-a | old011 | ok | ok | `9720f3ebf01b55b9ff4dce827da1c22824b8384447b85a099337ac48594031a4` | 298 | created schedule 0 claimed: 0 |
| pre | mk-n-lin-untouched-b | old011 | ok | ok | `64ae3dd66dc43be2e0b5b19b8b5314cfba13ac1c2ad261c19e7d6ee4827438c4` | 302 | created schedule 1 claimed: 0 |
| pre | mk-n-lin-partly-a | old011 | ok | ok | `633ba80edcc62e6679db0591326237f7db22cc2a50666d1102f9ac64ce8611f1` | 306 | created schedule 2 claimed: 0 |
| pre | mk-n-lin-partly-b | old011 | ok | ok | `7befbaa27751ee29f0ad082845861023fd4bc882f583270a71d1b3e7f7273610` | 310 | created schedule 3 claimed: 0 |
| pre | mk-n-lin-cancel-noclaim-a | old011 | ok | ok | `e72e588fc1e0a36972fbf3806f54aae9bc6e79a97c2eb024993172bc4564d01d` | 314 | created schedule 4 claimed: 0 |
| pre | mk-n-lin-cancel-noclaim-b | old011 | ok | ok | `2792173440a6bccc435843357af24a0158959bf9b161ff796c72245c2599635d` | 319 | created schedule 5 claimed: 0 |
| pre | mk-n-lin-cancel-claimed | old011 | ok | ok | `0afe4f45f96ac4464fea2c61ef0dc3ba3db620052502d976733a3bcd1a4f06d2` | 323 | created schedule 6 claimed: 0 |
| pre | mk-n-lin-full | old011 | ok | ok | `2f8194e80320435ee1fb830bc0f14fe59ebff6cc7302e9a226e6323f6f18a627` | 327 | created schedule 7 claimed: 0 |
| pre | mk-n-cliff-untouched | old011 | ok | ok | `c2964f98904ce64ddd788b81f8750726b240c6c356300b526d2c3b3bff1e167e` | 331 | created schedule 8 claimed: 0 |
| pre | mk-n-cliff-partly | old011 | ok | ok | `6127cd1a9830f0a2936a3a2a3079b2d343e7f599d9143125c783512e92d898dd` | 335 | created schedule 9 claimed: 0 |
| pre | mk-n-ms-a | old011 | ok | ok | `3e0bd12f3847397af38c02273ebd140dba5cd0fdb5a80d430ba0faac2991d042` | 339 | created schedule 10 claimed: 0 |
| pre | mk-n-ms-b | old011 | ok | ok | `5a31c307ad0d79be5fa085f441cf26b950f9d8e4dfdec8f97142b6f6976f6d44` | 343 | created schedule 11 claimed: 0 |
| pre | mk-n-irrevocable | old011 | ok | ok | `6c254a88d14c61f7e59325848acc01182e38e6d92d9ae27964c17801f61bb79a` | 347 | created schedule 12 claimed: 0 |
| pre | mk-n-transferred | old011 | ok | ok | `d7997862ebd6c952c4ca9a8c9a9c90c8732bc9f727e388d182723e9e7f4fa9af` | 351 | created schedule 13 claimed: 0 |
| pre | mk-n-transferable | old011 | ok | ok | `7271813ae53c66b9e1bba93d2b4e7a644dba5f103533cb665f20e80366d0f961` | 356 | created schedule 14 claimed: 0 |
| pre | mk-t-lin-untouched-a | old011 | ok | ok | `5265e9e89175a3dc0d9fdbee39e407278ffe775a67dae699bc1b698539402f73` | 360 | created schedule 15 claimed: 0 |
| pre | mk-t-lin-untouched-b | old011 | ok | ok | `bc2bb0cb5322f68d30ad0915805cc103c6807a7bcee047a45f7f9a217314434e` | 364 | created schedule 16 claimed: 0 |
| pre | mk-t-lin-partly-a | old011 | ok | ok | `255db961b4eb362d77a850979734ea5c6f7ccbcfaf2df84737641ec354f2e482` | 368 | created schedule 17 claimed: 0 |
| pre | mk-t-lin-partly-b | old011 | ok | ok | `c87e98cbe19858e916e82434b17bf905547c000893900a4d5cdedba64e12bc54` | 372 | created schedule 18 claimed: 0 |
| pre | mk-t-lin-cancelled | old011 | ok | ok | `8579c192b3d6c712e1fb642c37aad8721c42da4534d0148b3f584063a213e3b9` | 377 | created schedule 19 claimed: 0 |
| pre | mk-s-long-a | old011 | ok | ok | `e3742f232ef8cb79bcd2d8490c216ce3d6f3e140e1c3aa6d4e1572f798c5bd89` | 381 | created schedule 20 claimed: 0 |
| pre | mk-s-long-b | old011 | ok | ok | `47a99b6c6b7816c81afb45b13722d26ba1faa662d60794bbc8db18f23b9e2a72` | 385 | created schedule 21 claimed: 0 |
| pre | mk-s-partly-cancel-later | old011 | ok | ok | `f2ae7c1455b23784d4b1607ef0ef314880dd5942dbe9ee61d644778870247529` | 390 | created schedule 22 claimed: 0 |
| pre | mk-s-cancelled-unclaimed | old011 | ok | ok | `cee02abd9b2acff13a037f16cca1745d9d2d96723346d92dbecf789f1fc9cf66` | 394 | created schedule 23 claimed: 0 |
| pre | mk-s-spare-e | old011 | ok | ok | `d9a27b130d17adafc238359c1827939aef173f05f53caf9648d735852f429f5d` | 398 | created schedule 24 claimed: 0 |
| pre | mk-s-private | old011 | ok | ok | `0ba879f2d43a88cb4b0ec545e527541491efd12fb032c84df8e4c84378f84331` | 402 | created schedule 25 claimed: 0 |
| pre | mk-s-ends-soon | old011 | ok | ok | `ab7a31e0aff7518e9d3e80c9d6efd1dc43d11fb590ab50ce76404e1645e10174` | 406 | created schedule 26 claimed: 0 |
| pre | mk-s-past-365 | old011 | ok | ok | `19e6e5e59baae37a8ea5fb1a7f10c2e74e99add134d398c3118e447e0cdc03ea` | 410 | created schedule 27 claimed: 0 |
| pre | mk-s-past-365-b | old011 | ok | ok | `2263f56b9ed7ff7a9fab32ef4d87fc3cb08839336a36326a436e7ed9b61eba39` | 414 | created schedule 28 claimed: 0 |
| pre | mk-s-ms | old011 | ok | ok | `894d1c17be1e8421a8067b1cacf937aa68893d04dd55eba292f6dba721f03835` | 418 | created schedule 29 claimed: 0 |
| pre | mk-s-cancel-zero-vested | old011 | ok | ok | `26aaf98802be260ed3e352669c3b21f3833f8e182a100564e629619781a95124` | 423 | created schedule 30 claimed: 0 |
| pre | claim-n-lin-partly-a | old011 | ok | ok | `f5c4bc803ab16559457b7448d570eb697b692b335f351a3a3159c8693e6be661` | 428 | claimed 8699166 claimed in total: 8699166 |
| pre | claim-n-lin-partly-b | old011 | ok | ok | `9c2ac99f3da8176b8b33079a6cbe156f20e58104d7495941c9e92197ecfa55db` | 432 | claimed 8804438 claimed in total: 8804438 |
| pre | claim-n-lin-full | old011 | ok | ok | `6a4f291e667bffcc10e5cb0faedd9409e2902752b0ed7dad5707aa0fcc4f2caa` | 436 | claimed 100000000 claimed in total: 100000000 |
| pre | claim-n-cliff-partly | old011 | ok | ok | `5876857b72ff046e25eaf795c85c78ff75a833ada11ffa2e40047e5042730fa3` | 440 | claimed 9014964 claimed in total: 9014964 |
| pre | signal-n-ms-a-0 | old011 | ok | ok | `aa3877b4e0e9d341e38b38e9019be47301bedce359f701955d3211e2c07429fe` | 445 | signalled milestone 0: unlocked 30000000 |
| pre | signal-n-ms-b-0 | old011 | ok | ok | `55606580c1fd84b6ad887de3bf6775fec655881ccc1ab0712648ad6d90a915c2` | 449 | signalled milestone 0: unlocked 30000000 |
| pre | irrevocable | old011 | ok | ok | `9d53955787b6dd043d1f4716f7f5d344c059d52902430c525c15b869f73598d0` | 453 | schedule 12 is now irrevocable |
| pre | transfer-n-transferred | old011 | ok | ok | `91774b94feadf2f25de399ec1ec0abe505d742d62aa7d55a79bda12d9acf2a31` | 457 | beneficiary of schedule 13 is now B9voDeEz2o71PXrapEyUvdJ2AEoJgN8jtCfwvb4Ayacn |
| pre | cancel-n-noclaim-a | old011 | ok | ok | `565d198ae02e7c35ad0673d7653adcb012950cb74a1435bd29b3a5ab9ab20359` | 461 | cancelled schedule 4 refunded 90432413 to the creator 9567587 remains claimable by the beneficiary |
| pre | cancel-n-noclaim-b | old011 | ok | ok | `c6ee737209ce4040be26a9b84666e2730e0210f9c422c195d4049a4e79c54cdb` | 465 | cancelled schedule 5 refunded 90327167 to the creator 9672833 remains claimable by the beneficiary |
| pre | cancel-n-claimed | old011 | ok | ok | `0abeae81db20432f46562342f4f81fe37c25bd36c5ee5f3d95457ca3d4aec457` | 470 | cancelled schedule 6 refunded 90195571 to the creator 9804429 remains claimable by the beneficiary |
| pre | claim-n-cancel-claimed | old011 | ok | ok | `93d2b755b02ded45ad4c6a0fc85bd4fe8d2d4bd9442e0bf99f0b247147b22fcb` | 474 | claimed 9804429 claimed in total: 9804429 |
| pre | claim-t-partly-a | old011 | ok | ok | `217ac0a405c68fbf1dfb52abaf6fbac49028746712af475c85a5d4c4ebf20cfa` | 478 | claimed 100149 claimed in total: 100149 |
| pre | claim-t-partly-b | old011 | ok | ok | `c3c6593b4b482a7dc7a60a92d7623e1255d7c39954ee0a759c0256fa5b23bd90` | 482 | claimed 101202 claimed in total: 101202 |
| pre | cancel-t-cancelled | old011 | ok | ok | `fb0b4d718844158c7851fb44bdaf3d47767e763b9f87ba7bc91dab1930b16edb` | 486 | cancelled schedule 19 refunded 897746 to the creator 102254 remains claimable by the beneficiary |
| pre | claim-s-partly | old011 | ok | ok | `57818d67b073be6b196529846ddd147fe962571aa420dc62688a786dcd831c9b` | 490 | claimed 103307 claimed in total: 103307 |
| pre | cancel-s-unclaimed | old011 | ok | ok | `c982bc83fac7b83848a4329ea0bbc16de46a9b1904e025521fe2d2380e8696e2` | 494 | cancelled schedule 23 refunded 895640 to the creator 104360 remains claimable by the beneficiary |
| pre | cancel-s-zero-vested | old011 | ok | ok | `12079dd36abadd78c42b98ace632e2dbdca2a4c07b1f00f137e4679287541c67` | 499 | cancelled schedule 30 refunded 1000000 to the creator 0 remains claimable by the beneficiary |
| pre | signal-s-ms-0 | old011 | ok | ok | `e9291105a8d4cb0e2106ae3ff7ae3dcc5ab3b8ab7706d58038f9c0666ad612da` | 503 | signalled milestone 0: unlocked 300000 |
| pre | private-claim-s-private | old011 | ok | ok | `bc915b1df3823ba695d7714c3bd4226fa60f433a15a2c975ecd72dc0e045cc0e` | 511 | claimed 108570 claimed in total: 108570 |
| pre | batch-130-dry-old-program | old | ok | fail |  |  |  |
| pre | batch-129-dry-old-program | old | ok | fail |  |  |  |
| pre | batch-129-old-program | old | ok | ok | `dbd2c72b91885d10f424f277b530cdc3c90bfab9be11e6fb8bbff5f363196a13` | 576 | created schedule 259 created schedule 260 created schedule 261 |
| update | program-loader-update | new | ok | ok | `d911c3b00cd3d1e1cb62fd7cebe4b8d1831fd6ccb211e24f669458a72aad0b55` `da110235196ddc55a959ccb2f75df0ff38344ce273c0074b606322478b824f42` `244435b731b0bee9440eb4fa24d71e2e4d6342c253e0a346658d07ad47edb741` `2f0cdc46dce70dd4695569dcdf2061f8081a914c8faf8ebe03314d28a1b0c5de` `891e904efef302e53ae30dea3b7ded30ea3eda718f2a3d43460721e714a784e7` | 588,592,596,600,604 |  |
| update | show-config-after | new | ok | ok |  |  | program: 9Jgsk7tH7WszsT6s9CpGJC4BjN4koyLfZQabc14njmbp (7b6574b2234e1ce7e1a5f079bd1820e716b8a453203d1fd43581502c71e5c8d3) status: initialized |

## Appendix C. Post-update checks (step 5), every row

Step 5a `show` reads: 93 of 93 pass (31 schedules x 3 clients: new, old `657e2f3`, 0.11.0); not listed one by one.

Client `probe` = the new client with test-only switches (see section 5). `no-checks` = client checks skipped so the on-chain answer is seen; `force-send` = sent even though the simulation reverts; `omit` = the schedule's native account left undeclared. The single FAIL row (`topup-native-client`) is a mistake in the test script (the schedule id was missing from the command); `topup-native-client-rerun` is the same check run correctly.

| Section | Check | Client | Switches | Result | On-chain / client code | Transaction | Block | Answer |
|---|---|---|---|---|---|---|---|---|
| 5a | list-new | new |  | PASS |  |  |  | claimed: 0 claimed: 8699166 claimed: 8804438 claimed: 9804429 claimed: 100000000 |
| 5a | show-config-new | new |  | PASS |  |  |  | status: initialized (exit 0) |
| 5b | claim-untouched-a | old |  | PASS |  | `fecd7a9208bbc37e5ba136e0a4d1f773ed5d9e3dd97477eade2ce71044bf5f20` | 654 | claimed 14620219 claimed in total: 14620219 (exit 0) |
| 5b | claim-partly-a | old |  | PASS |  | `4489fe1fe6ba9cd5370034e70ff6676cfbfb2a0a42365c10fdbbb2a5cf7b7fa3` | 658 | claimed 6052623 claimed in total: 14751789 (exit 0) |
| 5b | cancel-partly-b | old |  | PASS |  | `4c3ed75731859f168c506ae3f043f4211cd706e267b0457feae37082d870dbde` | 663 | refunded 85116641 to the creator (exit 0) |
| 5b | claim-cancel-noclaim-a | old |  | PASS |  | `9ae66d2fd8d991f667d9a2f27b23486fd78b940f9291458c7c1f4b27a285ff56` | 667 | claimed 9567587 claimed in total: 9567587 (exit 0) |
| 5b | claim-cancel-noclaim-a-again | old |  | PASS | 9 |  |  | error: The schedule was cancelled and everything vested at cancellation has been claimed. (code 9) status: cancelled and everything vested at cancellation has been claime |
| 5b | claim-cancel-claimed-nothing | old |  | PASS | 9 |  |  | error: The schedule was cancelled and everything vested at cancellation has been claimed. (code 9) status: cancelled and everything vested at cancellation has been claime |
| 5b | cancel-again-refused | old |  | PASS | 15 |  |  | error: This schedule has already been cancelled. (code 15) (exit 1) |
| 5b | claim-full-nothing | old |  | PASS | 9 |  |  | error: Everything that has vested has already been claimed from this schedule. (code 9) status: everything vested has been claimed (exit 1) |
| 5b | claim-cliff-untouched | old |  | PASS |  | `0f434b239f67682f5744c022e2b8b41e3f73371d28e08394acabaed3b4370302` | 671 | claimed 15093903 claimed in total: 15093903 (exit 0) |
| 5b | signal-ms-a-1 | old |  | PASS |  | `b73858f8890a02648895931ea58340eef535782f09577dc5193e976427c22b45` | 675 | signalled milestone 1: unlocked 70000000 (exit 0) |
| 5b | signal-ms-a-1-again | old |  | PASS | 18 |  |  | error: Milestone 1 was already signalled; it cannot unlock twice. (code 18) (exit 1) |
| 5b | claim-ms-a | old |  | PASS |  | `0aa1edd52c6239a7d9138f74b9812204eb2d3ed1dae53f9ae4996f68d0e53c28` | 680 | claimed 100000000 claimed in total: 100000000 (exit 0) |
| 5b | cancel-irrevocable-refused | old |  | PASS | 14 |  |  | error: This schedule is irrevocable and cannot be cancelled. (code 14) (exit 1) |
| 5b | claim-irrevocable | old |  | PASS |  | `384ffb1059d276abb0458c8ff776f399e6a47e5464ddf285adb121dea0769136` | 684 | claimed 15435991 claimed in total: 15435991 (exit 0) |
| 5b | claim-transferred-old-bene-refused | old |  | PASS | 10 |  |  | error: Only the current beneficiary may claim or transfer this position. (code 10) (exit 1) |
| 5b | claim-transferred-new-bene | old |  | PASS |  | `3b82137bf59649e2f2cd6986648244a2d08a62dd79698301fa3ebe020ac0cf2c` | 688 | claimed 15541271 claimed in total: 15541271 (exit 0) |
| 5b | transfer-transferable | old |  | PASS |  | `7078fb9a1750e801a1d930c9c4a2b05cac30f5b29a6e07e9016a24e37321bf23` | 692 | beneficiary of schedule 402 is now B9voDeEz2o71PXrapEyUvdJ2AEoJgN8jtCfwvb4Ayacn (exit 0) |
| 5b | claim-after-transfer | old |  | PASS |  | `f33e9f30297d2afef836d04b39d2fb1337909b99e5739f384a9e2229e5ac16a3` | 696 | claimed 15751798 claimed in total: 15751798 (exit 0) |
| 5b | claim-token-untouched-a | old |  | PASS |  | `862b9f12add112fe1f3dca8cd130f90461900996198d7dda96fdf16c547a72ae` | 700 | claimed 158570 claimed in total: 158570 (exit 0) |
| 5b | cancel-token-partly-a | old |  | PASS |  | `f352a9526663e6bc2db58c3243e7715e9b1abdc46eba9ef379c770a597a5f3c9` | 705 | refunded 840114 to the creator (exit 0) |
| 5b | claim-token-cancelled | old |  | PASS |  | `907be5799372f83666bf507e793248f11f9ec408385b272f2a145e6597fbbec6` | 709 | claimed 102254 claimed in total: 102254 (exit 0) |
| 5b | claim-011-sponsored-public | old011 |  | PASS |  | `153aa7e96bc9a7aa8c48e0957f01d3c4c4c5a1dfcc58dc3a615bc20ead992e15` | 713 | claimed 161991 claimed in total: 161991 (exit 0) |
| 5b | claim-011-cliff-partly | old011 |  | PASS |  | `d63dc20543748e9fe254829613aef6d0da2e54659d098b12895e5f94899c1941` | 717 | claimed 7289465 claimed in total: 16304429 (exit 0) |
| 5b | private-claim-old-client | old |  | PASS |  | `668ace6d4069347d429c2be5d6992e2e36bca39f28bfe31916ba2a1de173d142` | 722 | claimed 2105 claimed in total: 164096 (exit 0) |
| 5c-old-schedules | claim-untouched-b | new |  | PASS |  | `88ae5b6767482203abc6e334636c07f97bbb4ee902a792e2797a53997dba03e9` | 729 | claimed 16620201 claimed in total: 16620201 (exit 0) |
| 5c-old-schedules | cancel-partly-a | new |  | PASS |  | `f7096dd7a456b24f1119173ab616fd3158e6ade535373c5c826abd66e5153db6` | 734 | refunded 83248202 to the creator (exit 0) |
| 5c-old-schedules | claim-partly-b-after-old-cancel | new |  | PASS |  | `c7df67237a2e68a983b6c15685c1720835abf57f9c39fd8cd3668931f58ab5cc` | 738 | claimed 6078921 claimed in total: 14883359 (exit 0) |
| 5c-old-schedules | claim-cancel-noclaim-b | new |  | PASS |  | `fc0f4f77bd45370b7c7283f1858e2818aec17b422b12d89cf259fa2e96844652` | 742 | claimed 9672833 claimed in total: 9672833 (exit 0) |
| 5c-old-schedules | claim-full-nothing | new |  | PASS | 9 |  |  | error: Everything that has vested has already been claimed from this schedule. (code 9) status: everything vested has been claimed (exit 1) |
| 5c-old-schedules | cancel-cliff-partly | new |  | PASS |  | `85713ec11c3f23a9d1900a6fc9d2bf325c5ada970d0eb6c5c428fd838f664130` | 747 | refunded 82906097 to the creator (exit 0) |
| 5c-old-schedules | claim-cliff-partly | new |  | PASS |  | `49acbc3df875bae7feec3c4fa724fbc396d0d05aed772cd6a83b87427705b3e7` | 751 | claimed 789474 claimed in total: 17093903 (exit 0) |
| 5c-old-schedules | claim-ms-b-tranche-0 | new |  | PASS |  | `fa22888baeb11436c00ce5fed2dba807387ddd603ef462527531b3b198d6ba64` | 755 | claimed 30000000 claimed in total: 30000000 (exit 0) |
| 5c-old-schedules | signal-ms-b-1 | new |  | PASS |  | `4886bedfb62b3e24e107120d99cc011691afa4d8667c806e392c88e45a96dfd8` | 759 | signalled milestone 1: unlocked 70000000 (exit 0) |
| 5c-old-schedules | transfer-ms-b | new |  | PASS |  | `d6b8811a00da4073256772290b5a517a003b50d986b6c2fb56ee9960b98a801b` | 763 | beneficiary of schedule 11 is now B9voDeEz2o71PXrapEyUvdJ2AEoJgN8jtCfwvb4Ayacn (exit 0) |
| 5c-old-schedules | claim-ms-b-new-bene | new |  | PASS |  | `fe76c8de591c2adef28253ef88043916df177c108b7855147eb2f1017e73f7d3` | 767 | claimed 70000000 claimed in total: 100000000 (exit 0) |
| 5c-old-schedules | cancel-irrevocable-refused | new |  | PASS | 14 |  |  | error: This schedule is irrevocable and cannot be cancelled. (code 14) (exit 1) |
| 5c-old-schedules | claim-token-untouched-b | new |  | PASS |  | `c03f3b0902941b02ea9e5c4c5131c5a4e98cefd5e58bcf2724a2637240b74183` | 771 | claimed 177254 claimed in total: 177254 (exit 0) |
| 5c-old-schedules | claim-token-partly-a-after-old-cancel | new |  | PASS |  | `7a8da0c04994511320c2e29b502ed67af12941f68650b7efd8a93fc8b7e03713` | 775 | claimed 59737 claimed in total: 159886 (exit 0) |
| 5c-old-schedules | cancel-token-partly-b | new |  | PASS |  | `1165b7b5a513e8e5992a101031f992fa4448deb8667573e269e2bdab9b96034d` | 780 | refunded 820377 to the creator (exit 0) |
| 5c-old-schedules | claim-token-partly-b-old-client | old |  | PASS |  | `2007119d92c9af24635f63ee8379589d1192cf6e8a897495d2c50e5d772e5340` | 784 | claimed 78421 claimed in total: 179623 (exit 0) |
| 5c-float | fund-stranger | new |  | PASS |  | `cf2816e86e55b288a909801a97c94e6121f85db65270303d1d4bd6a777c5a7b9` | 788 | Transaction hash is cf2816e86e55b288a909801a97c94e6121f85db65270303d1d4bd6a777c5a7b9 Transaction is included in block 788 Transaction data is Public(PublicTransaction { m |
| 5c-float | topup-accepted | new |  | PASS |  | `85b6fb87484720e35a9a48c1daa0bce767433f40cd621698d04f3236d3a7b965` | 792 | topped up fee float on schedule 20 by 10000000 LEZ float total: 40000000 LEZ (exit 0) |
| 5c-float | topup-below-per-claim-client | new |  | PASS | 33 |  |  | backend I/O error: vesting error 33: The fee float top-up amount (9999999) is below per_claim (10000000); top up at least 10000000. (exit 1) |
| 5c-float | topup-below-per-claim-chain-dry | probe | no-checks | PASS | 33 |  |  | vesting error 33: The fee float top-up amount (9999999) is below per_claim (10000000); top up at least 10000000.   action REVERTS:   Failed to execute program: Guest pani |
| 5c-float | topup-below-per-claim-chain-send | probe | no-checks force-send | PASS | 33 | `a2734d323413308c61bd6ef2e3ac4e907cb13f5ebf1019cb7bfab93db581534b` | 797 | vesting error 33: The fee float top-up amount (9999999) is below per_claim (10000000); top up at least 10000000. backend I/O error: transaction a2734d323413308c61bd6ef2e3 |
| 5c-float | topup-zero-client | new |  | PASS | 26 |  |  | error: The fee float top-up amount must be greater than zero. (code 26) (exit 1) |
| 5c-float | topup-zero-chain-dry | probe | no-checks | PASS | 26 |  |  | vesting error 26: The fee float top-up amount must be greater than zero.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 26: The fee float to |
| 5c-float | withdraw-while-claimable-client | new |  | PASS | 30 |  |  | backend I/O error: vesting error 30: The fee float cannot be withdrawn yet: the schedule must be fully claimed, cancelled with everything vested claimed, more than 365 da |
| 5c-float | withdraw-while-claimable-chain-dry | probe | no-checks | PASS | 30 |  |  | vesting error 30: The fee float cannot be withdrawn yet: the schedule must be fully claimed, cancelled with everything vested claimed, more than 365 days past its end tim |
| 5c-float | withdraw-while-claimable-chain-send | probe | no-checks force-send | PASS | 30 | `332694076c29df8a12b8f4201926ea6bcb23aaeb7576e2759be3c87dee4cff18` | 801 | vesting error 30: The fee float cannot be withdrawn yet: the schedule must be fully claimed, cancelled with everything vested claimed, more than 365 days past its end tim |
| 5c-float | withdraw-non-creator-client | new |  | PASS | 28 |  |  | backend I/O error: vesting error 28: Only the schedule's creator may withdraw the fee float. (exit 1) |
| 5c-float | withdraw-non-creator-chain-dry | probe | no-checks | PASS | 28 |  |  | vesting error 28: Only the schedule's creator may withdraw the fee float.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 28: Only the schedu |
| 5c-float | topup-native-client | new |  | FAIL |  |  |  | error: the following required arguments were not provided: Usage: vesting-new float-top-up --payer <PAYER> --yes <SCHEDULE> <AMOUNT> (exit 2) |
| 5c-float | topup-native-chain-dry | probe | no-checks | PASS | 27 |  |  | vesting error 27: This schedule was not created with a fee float (per_claim is 0) and cannot be topped up.   action REVERTS:   Failed to execute program: Guest panicked:  |
| 5c-float | topup-unsponsored-token-chain-dry | probe | no-checks | PASS | 27 |  |  | vesting error 27: This schedule was not created with a fee float (per_claim is 0) and cannot be topped up.   action REVERTS:   Failed to execute program: Guest panicked:  |
| 5c-float | withdraw-native-chain-dry | probe | no-checks | PASS | 29 |  |  | vesting error 29: This schedule has no remaining fee float to withdraw.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 29: This schedule has |
| 5c-float | withdraw-unsponsored-token-chain-dry | probe | no-checks | PASS | 29 |  |  | vesting error 29: This schedule has no remaining fee float to withdraw.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 29: This schedule has |
| 5c-float | cancelled-topup-client | new |  | PASS | 34 |  |  | error: Cannot top up the fee float on a cancelled schedule. (code 34) (exit 1) |
| 5c-float | cancelled-topup-chain-dry | probe | no-checks | PASS | 34 |  |  | vesting error 34: Cannot top up the fee float on a cancelled schedule.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 34: Cannot top up the  |
| 5c-float | cancelled-withdraw-vested-unclaimed-client | new |  | PASS | 30 |  |  | backend I/O error: vesting error 30: The fee float cannot be withdrawn yet: the schedule must be fully claimed, cancelled with everything vested claimed, more than 365 da |
| 5c-float | cancelled-withdraw-vested-unclaimed-chain-dry | probe | no-checks | PASS | 30 |  |  | vesting error 30: The fee float cannot be withdrawn yet: the schedule must be fully claimed, cancelled with everything vested claimed, more than 365 days past its end tim |
| 5c-float | cancelled-claim-vested | new |  | PASS |  | `72649f058ba2ab0612959e18c068f7d9b1d7f246ec628a61d8e900003cb5c03f` | 806 | claimed 104360 claimed in total: 104360 (exit 0) |
| 5c-float | cancelled-withdraw-after-claim-client | new |  | PASS | 29 |  |  | backend I/O error: vesting error 29: This schedule has no remaining fee float to withdraw. (exit 1) |
| 5c-float | cancelled-withdraw-after-claim-chain-dry | probe | no-checks | PASS | 29 |  |  | vesting error 29: This schedule has no remaining fee float to withdraw.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 29: This schedule has |
| 5c-float | partly-cancel | new |  | PASS |  | `f737815f782d4153a78905035879be7a9c98f3fb1756a2067fd95f3403a35a62` | 810 | refunded 812483 to the creator (exit 0) |
| 5c-float | partly-withdraw-after-cancel-chain-dry | probe | no-checks | PASS | 30 |  |  | vesting error 30: The fee float cannot be withdrawn yet: the schedule must be fully claimed, cancelled with everything vested claimed, more than 365 days past its end tim |
| 5c-float | partly-topup-after-cancel-chain-dry | probe | no-checks | PASS | 34 |  |  | vesting error 34: Cannot top up the fee float on a cancelled schedule.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 34: Cannot top up the  |
| 5c-float | partly-claim-vested | new |  | PASS |  | `8d920eb6ae21bed4c37adbb14677e868fc9420374b2f7b4bef74c0dd1f39de45` | 814 | claimed 84210 claimed in total: 187517 (exit 0) |
| 5c-float | partly-withdraw-after-claim-chain-dry | probe | no-checks | PASS | 29 |  |  | vesting error 29: This schedule has no remaining fee float to withdraw.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 29: This schedule has |
| 5c-float | ended-topup-accepted | new |  | PASS |  | `1c898fa4e8250bf3d6153fd9772bfccbf6142035ac3ce149a600a1b7aa3fd49b` | 819 | topped up fee float on schedule 26 by 10000000 LEZ float total: 40000000 LEZ (exit 0) |
| 5c-float | ended-withdraw-while-claimable-client | new |  | PASS | 30 |  |  | backend I/O error: vesting error 30: The fee float cannot be withdrawn yet: the schedule must be fully claimed, cancelled with everything vested claimed, more than 365 da |
| 5c-float | ended-withdraw-while-claimable-chain-dry | probe | no-checks | PASS | 30 |  |  | vesting error 30: The fee float cannot be withdrawn yet: the schedule must be fully claimed, cancelled with everything vested claimed, more than 365 days past its end tim |
| 5c-float | ended-full-claim | new |  | PASS |  | `c7644d04bd0b20a10baa5c49875942d373d966660795f58e088d089ff0731e30` | 823 | claimed 1000000 claimed in total: 1000000 (exit 0) |
| 5c-float | fully-claimed-topup-client | new |  | PASS | 35 |  |  | error: Cannot top up the fee float on a fully claimed schedule (nothing remains to claim). (code 35) (exit 1) |
| 5c-float | fully-claimed-topup-chain-dry | probe | no-checks | PASS | 35 |  |  | vesting error 35: Cannot top up the fee float on a fully claimed schedule (nothing remains to claim).   action REVERTS:   Failed to execute program: Guest panicked: vesti |
| 5c-float | fully-claimed-withdraw-client | new |  | PASS | 29 |  |  | backend I/O error: vesting error 29: This schedule has no remaining fee float to withdraw. (exit 1) |
| 5c-float | fully-claimed-withdraw-chain-dry | probe | no-checks | PASS | 29 |  |  | vesting error 29: This schedule has no remaining fee float to withdraw.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 29: This schedule has |
| 5c-float | past365-topup-client | new |  | PASS | 36 |  |  | error: Cannot top up the fee float: the schedule's float is already withdrawable by the creator. (code 36) (exit 1) |
| 5c-float | past365-topup-chain-dry | probe | no-checks | PASS | 36 |  |  | vesting error 36: Cannot top up the fee float: the schedule's float is already withdrawable by the creator.   action REVERTS:   Failed to execute program: Guest panicked: |
| 5c-float | past365-withdraw-non-creator-chain-dry | probe | no-checks | PASS | 28 |  |  | vesting error 28: Only the schedule's creator may withdraw the fee float.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 28: Only the schedu |
| 5c-float | past365-withdraw-allowed | new |  | PASS |  | `6ce901f1fa0bbfd6e0c742c28a1664dc0a399617447fd4a4eb50e9f846c617ca` | 828 | withdrew 30000000 LEZ fee float from schedule 27 to creator 7VDm7YRPvimbZgCzuFqCGf6RwPsTV3XY5W9DzT71oain float remaining: 0 LEZ (exit 0) |
| 5c-float | past365-double-withdraw-client | new |  | PASS | 29 |  |  | backend I/O error: vesting error 29: This schedule has no remaining fee float to withdraw. (exit 1) |
| 5c-float | past365-double-withdraw-chain-dry | probe | no-checks | PASS | 29 |  |  | vesting error 29: This schedule has no remaining fee float to withdraw.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 29: This schedule has |
| 5c-float | past365-double-withdraw-chain-send | probe | no-checks force-send | PASS | 29 | `a09cf35403597a0bbab65b0a69c91f28b108961170fd0bd6c6f2757ea625ef4b` | 832 | vesting error 29: This schedule has no remaining fee float to withdraw. backend I/O error: transaction a09cf35403597a0bbab65b0a69c91f28b108961170fd0bd6c6f2757ea625ef4b wa |
| 5c-float | past365-claim-all-tokens | new |  | PASS |  | `46b7f4be532778a635044512870a47afe682d2b7be79ead59d79713c6f9a4f23` | 836 | claimed 1000000 claimed in total: 1000000 (exit 0) |
| 5c-float | past365b-private-claim | new |  | PASS |  | `0cca3e7082d250df906748dee8c1942280da5d0287bd7ae6f598bea6a81da6d7` | 841 | claimed 1000000 claimed in total: 1000000 (exit 0) |
| 5c-float | past365b-withdraw | new |  | PASS | 29 |  |  | backend I/O error: vesting error 29: This schedule has no remaining fee float to withdraw. (exit 1) |
| 5c-float | ms-withdraw-chain-dry | probe | no-checks | PASS | 30 |  |  | vesting error 30: The fee float cannot be withdrawn yet: the schedule must be fully claimed, cancelled with everything vested claimed, more than 365 days past its end tim |
| 5c-float | ms-topup-accepted | new |  | PASS |  | `39ce81c4d0bfeb0d35f11ac3c408a9a77335df98d990666a6f59cee7b3218c04` | 845 | topped up fee float on schedule 29 by 10000000 LEZ float total: 40000000 LEZ (exit 0) |
| 5c-float | zero-vested-topup-chain-dry | probe | no-checks | PASS | 34 |  |  | vesting error 34: Cannot top up the fee float on a cancelled schedule.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 34: Cannot top up the  |
| 5c-float | zero-vested-withdraw-chain-dry | probe | no-checks | PASS | 29 |  |  | vesting error 29: This schedule has no remaining fee float to withdraw.   action REVERTS:   Failed to execute program: Guest panicked: vesting error 29: This schedule has |
| 5c-float | private-claim-new-client | new |  | PASS |  | `63c73a49e9fd8c7ff8d4b889f1789f6044f427c173ce4863cbd96c228a90849f` | 850 | claimed 89210 claimed in total: 197780 (exit 0) |
| 5d-claim | claim-to-zero-chain-dry | probe | no-checks | PASS | 32 |  |  | vesting error 32: Invalid claim destination: cannot be the zero address, the schedule's own account, or the vesting config account.   action REVERTS:   Failed to execute  |
| 5d-claim | claim-to-own-schedule-chain-dry | probe | no-checks | PASS | 32 |  |  | vesting error 32: Invalid claim destination: cannot be the zero address, the schedule's own account, or the vesting config account.   action REVERTS:   Failed to execute  |
| 5d-claim | claim-to-config-chain-dry | probe | no-checks | PASS | 32 |  |  | vesting error 32: Invalid claim destination: cannot be the zero address, the schedule's own account, or the vesting config account.   action REVERTS:   Failed to execute  |
| 5d-claim | claim-to-own-schedule-chain-send | probe | no-checks force-send | PASS | 32 | `e02a80fb88f4da395b1a9d77c845c4c0ecc3ed6e90c0327b39a0184f83e5d67e` | 857 | vesting error 32: Invalid claim destination: cannot be the zero address, the schedule's own account, or the vesting config account. backend I/O error: transaction e02a80f |
| 5d-claim | token-claim-to-zero-chain-dry | probe | no-checks | PASS | 32 |  |  | vesting error 32: Invalid claim destination: cannot be the zero address, the schedule's own account, or the vesting config account.   action REVERTS:   Failed to execute  |
| 5d-claim | token-claim-to-own-schedule-chain-dry | probe | no-checks | PASS | 32 |  |  | vesting error 32: Invalid claim destination: cannot be the zero address, the schedule's own account, or the vesting config account.   action REVERTS:   Failed to execute  |
| 5d-claim | token-claim-to-config-chain-dry | probe | no-checks | PASS | 32 |  |  | vesting error 32: Invalid claim destination: cannot be the zero address, the schedule's own account, or the vesting config account.   action REVERTS:   Failed to execute  |
| 5d-claim | claim-to-zero-new-client | new |  | PASS |  |  |  | backend I/O error: claim destination cannot be the zero address: funds would be locked permanently (exit 1) |
| 5d-claim | claim-to-zero-011-client | old011 |  | PASS | 32 |  |  | vesting error 32: Invalid claim destination: cannot be the zero address, the schedule's own account, or the vesting config account. backend I/O error: The transaction rev |
| 5d-transfer | mk-transferable | new |  | PASS |  | `f657a4fecaaa60d13158726a1607c9a96996ce1bab10c8941198f4fd4613591e` | 861 | created schedule 31 claimed: 0 (exit 0) |
| 5d-transfer | transfer-to-zero-old-client | old |  | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account. backend I/O error: The transaction reverts w |
| 5d-transfer | transfer-to-zero-chain-send | probe | no-checks force-send | PASS | 31 |  |  | error: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account. (code 31) (exit 1) |
| 5d-transfer | transfer-to-own-schedule-chain-dry | probe | no-checks | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account.   action REVERTS:   Failed to execute progra |
| 5d-transfer | transfer-to-config-chain-dry | probe | no-checks | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account.   action REVERTS:   Failed to execute progra |
| 5d-transfer | transfer-to-own-schedule-old-client | old |  | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account. backend I/O error: The transaction reverts w |
| 5d-transfer | transfer-to-config-old-client | old |  | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account. backend I/O error: The transaction reverts w |
| 5d-transfer | transfer-to-zero-new-client | new |  | PASS |  |  |  | backend I/O error: beneficiary cannot be the zero address: nobody can sign for it and the funds would be locked permanently (exit 1) |
| 5d-transfer | transfer-to-real-account-still-works | old |  | PASS |  | `d3e91bad4495d9c1b280a0b965e8622076fac630914ea327ee77ee2c6b20171d` | 866 | beneficiary of schedule 419 is now B9voDeEz2o71PXrapEyUvdJ2AEoJgN8jtCfwvb4Ayacn (exit 0) |
| 5d-create | create-zero-beneficiary-old-client | old |  | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account. backend I/O error: The transaction reverts w |
| 5d-create | create-config-beneficiary-old-client | old |  | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account. backend I/O error: The transaction reverts w |
| 5d-create | create-token-zero-beneficiary-old-client | old |  | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account. backend I/O error: The transaction reverts w |
| 5d-create | create-config-beneficiary-chain-dry | probe | no-checks | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account.   action REVERTS:   Failed to execute progra |
| 5d-create | create-learn-next-address | probe | no-checks print-target | PASS |  |  |  | action:           applies (exit 0) |
| 5d-create | create-own-schedule-beneficiary-chain-dry | probe | no-checks print-target | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account.   action REVERTS:   Failed to execute progra |
| 5d-create | create-own-schedule-beneficiary-chain-send | probe | no-checks force-send print-target | PASS | 31 | `2974ed5740814bc364ffb723dfefeeca3371f4213f7a97cae67d29f4e5d53364` | 871 | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account. backend I/O error: transaction 2974ed5740814 |
| 5d-create | create-batch-with-one-zero-beneficiary-old-client | old |  | PASS | 31 |  |  | vesting error 31: Invalid beneficiary: cannot be the zero address, the schedule's own account, or the vesting config account. backend I/O error: The transaction reverts w |
| 5e | topup-undeclared-native-dry | probe | omit | PASS |  |  |  | action:           applies (exit 0) |
| 5e | topup-undeclared-native-send | probe | omit force-send | PASS |  | `03684d417bb8e684fcae6020d5192a4839f50c82d18786d6b3e27a4a0992d40e` | 875 | backend I/O error: transaction 03684d417bb8e684fcae6020d5192a4839f50c82d18786d6b3e27a4a0992d40e was included in block 875 but reverted (exit 1) |
| 5e | topup-undeclared-native-show-tx | new |  | PASS |  |  |  | transaction 03684d417bb8e684fcae6020d5192a4839f50c82d18786d6b3e27a4a0992d40e status: reverted in block 875 (not final yet) (exit 0) |
| 5e | topup-declared-control | probe |  | PASS |  | `3d4f641a8b6d83e6e5642503f61f9c9c7677fbb813b0f6c3545bdb0a179d514c` | 880 | topped up fee float on schedule 24 by 10000000 LEZ float total: 40000000 LEZ (exit 0) |
| 5f | new-native-create | new |  | PASS |  | `a72ac5150ba5a2dfc171c32122475a42c9d3b132147764f957371d59488816cf` | 884 | created schedule 32 claimed: 0 (exit 0) |
| 5f | new-native-claim | new |  | PASS |  | `b8c006ea72968fec4cd9fa90c8fb999ac8f87339ffee4d2b68f076250785c8ba` | 888 | claimed 2682872 claimed in total: 2682872 (exit 0) |
| 5f | new-native-cancel | new |  | PASS |  | `9a18eaa763b7c9389f970f8f04ff17262d45e86ef5e26de10aa9a7715b2d62e2` | 892 | refunded 47264474 to the creator (exit 0) |
| 5f | new-native-claim-after-cancel | new |  | PASS |  | `064db1eea2c525132ba612b921bf49a782018bcd3392b57864dfd92be195ac06` | 896 | claimed 52654 claimed in total: 2735526 (exit 0) |
| 5f | new-milestone-create | new |  | PASS |  | `5d42455d2fd1831a38344952b9894827896c5b35c2f2cf6c014f2be3ca67be13` | 900 | created schedule 33 claimed: 0 (exit 0) |
| 5f | new-milestone-signal | new |  | PASS |  | `42a7718896b2e841004a007dbe09613684a11293bac7701eaa45d3259af71cf3` | 905 | signalled milestone 0: unlocked 3000000 (exit 0) |
| 5f | new-milestone-claim | new |  | PASS |  | `b733039bc4164e3fc50698b2cd2ac97b99354151853206b9a28aa66154d2cb8b` | 909 | claimed 3000000 claimed in total: 3000000 (exit 0) |
| 5f | new-milestone-irrevocable | new |  | PASS |  | `0a9fb1e1c8067477782f2602cb5149eb2f2ecf35ad398cc0540b1960320c838c` | 913 | schedule 33 is now irrevocable (exit 0) |
| 5f | new-milestone-transfer | new |  | PASS |  | `f576ffe6e3ba466bb4bd23a51d692e5969a0258d35a36f090dbec28141d596af` | 917 | beneficiary of schedule 33 is now B9voDeEz2o71PXrapEyUvdJ2AEoJgN8jtCfwvb4Ayacn (exit 0) |
| 5f | new-sponsored-create | new |  | PASS |  | `01b170e8b5f0f5a6769c78949941a3f2fb6696ea4e67f550b5980d0528efbdde` | 921 | created schedule 34 claimed: 0 (exit 0) |
| 5f | new-sponsored-topup | new |  | PASS |  | `4351080fb6777d59cddd1e670207c77969d91364122f7d912242c749d8f06e93` | 925 | topped up fee float on schedule 34 by 15000000 LEZ float total: 45000000 LEZ (exit 0) |
| 5f | new-sponsored-public-claim | new |  | PASS |  | `4d2851ced673cda2cb83704dc895f6896b7f11357a5d2394b5ae9b64204b6606` | 929 | claimed 64446 claimed in total: 64446 (exit 0) |
| 5f | new-sponsored-private-claim | new |  | PASS |  | `45440228530916fc710c6bebbe4d2b0cddb23b675b5670193272128833691647` | 933 | claimed 1053 claimed in total: 65499 (exit 0) |
| 5f | new-sponsored-withdraw-refused | new |  | PASS | 30 |  |  | backend I/O error: vesting error 30: The fee float cannot be withdrawn yet: the schedule must be fully claimed, cancelled with everything vested claimed, more than 365 da |
| 5f | new-sponsored-cancel | new |  | PASS |  | `fe50767b496bde00561fe055176f4f334cb340c8c28407a64476006d0dfbf611` | 938 | refunded 933185 to the creator (exit 0) |
| 5f | new-sponsored-claim-rest | new |  | PASS |  | `997a24a71ba3594d00302c9845837bf28b410e6e239ff743aa88bf1179f02465` | 942 | claimed 1316 claimed in total: 66815 (exit 0) |
| 5f | old-client-create | old |  | PASS |  | `2025d0663bfa83b868c5d936ea9d4d0ffa16ea273aaf736b5bbc91a89bacf0fd` | 946 | created schedule 426 claimed: 0 (exit 0) |
| 5f | old-client-claim-new-schedule | old |  | PASS |  | `cf1b56cd3bcb3462151150ef6118c9202e0a72d780fbe29c6e48ab91953b4764` | 950 | claimed 3498662 claimed in total: 3498662 (exit 0) |
| 5f | batch-121-new-client-refused | new |  | PASS |  |  |  | (exit 1) |
| 5f | batch-120-new-client | new |  | PASS |  | `8e766005e98d20615241a92046b80319a0213f4bb42fab6d5305debc24c4005e` | 956 | created schedule 35 created schedule 36 created schedule 37 created schedule 38 created schedule 39 |
| 5f | batch-121-old-client-dry | old |  | PASS |  |  |  | backend I/O error: dry run:   action:           applies (exit 1) |
| 5f | batch-125-old-client-dry | old |  | PASS |  |  |  | backend I/O error: dry run:   action:           applies (exit 1) |
| 5f | batch-129-old-client-dry | old |  | PASS |  |  |  | backend I/O error: dry run:   action:           applies (exit 1) |
| 5f | batch-130-old-client-dry | old |  | PASS |  |  |  | backend I/O error: dry run:   action REVERTS:   Execution exceeded its cycle budget of 1519 cycles (fee is still charged) (exit 1) |
| 5f | batch-129-probe-dry | probe | no-checks | PASS |  |  |  | action:           applies (exit 0) |
| 5f | batch-125-old-client-send | old |  | PASS |  | `f4d080534d7efd54ab891deaea27b69a2d8bf1f74fcc2384d1450c98558feba7` | 964 | created schedule 932 created schedule 933 created schedule 934 created schedule 935 created schedule 936 |
| 5f | batch-129-old-client-send | old |  | PASS |  | `f61d509a4036a50f516372f1ddedf1808a6a5bace6ec26ba58f4d6be647cb73e` | 969 | created schedule 1057 created schedule 1058 created schedule 1059 created schedule 1060 created schedule 1061 |
| 5c-float | topup-native-client-rerun | new |  | PASS | 27 |  |  | error: This schedule was not created with a fee float (per_claim is 0) and cannot be topped up. (code 27) (exit 1) |
| 5c-float | topup-unsponsored-token-client | new |  | PASS | 27 |  |  | backend I/O error: vesting error 27: This schedule was not created with a fee float (per_claim is 0) and cannot be topped up. (exit 1) |

## Appendix D. Balances and float counters (raw chain reads)

`S` is the schedule account: `native` = its native balance, `token` = its token escrow, `float` / `per_claim` = the counters in its stored state, `state_sha` = first 12 hex of the sha256 of its raw state bytes.

| Block | Point | Values |
|---|---|---|
| 720 | 5b/before-old-private-claim | s-long-b: native=30000000 token=838009 float=30000000 per_claim=10000000 state_sha=96a836f5a1ad |
| 725 | 5b/after-old-private-claim | s-long-b: native=20000000 token=835904 float=20000000 per_claim=10000000 state_sha=a5daf8c97114 |
| 791 | 5c-float/long-a-0 | S: native=30000000 token=1000000 float=30000000 per_claim=10000000 state_sha=1520f156b6f9 / stranger: native=7000000000 token=0 / creator: native=9987569867647 token=999988453877 |
| 795 | 5c-float/long-a-after-topup | S: native=40000000 token=1000000 float=40000000 per_claim=10000000 state_sha=058882cdc22f / stranger: native=6989298024 token=0 / creator: native=9987569867647 token=999988453877 |
| 800 | 5c-float/long-a-after-refused-topup-sent | S: native=40000000 token=1000000 float=40000000 per_claim=10000000 state_sha=058882cdc22f / stranger: native=6909292032 token=0 / creator: native=9987569867647 token=999988453877 |
| 804 | 5c-float/long-a-after-refused-withdraw-sent | S: native=40000000 token=1000000 float=40000000 per_claim=10000000 state_sha=058882cdc22f / stranger: native=6909292032 token=0 / creator: native=9987489861783 token=999988453877 |
| 804 | 5c-float/cancelled-0 | S: native=30000000 token=104360 float=30000000 per_claim=10000000 state_sha=8226c44673cd / creator: native=9987489861783 token=999988453877 / bene: native=2342924358 token=1042885 / stranger: native=6909292032 token=0 |
| 809 | 5c-float/cancelled-after-vested-claimed | S: native=0 token=0 float=0 per_claim=10000000 state_sha=d5560195f8f6 / creator: native=9987519861783 token=999988453877 / bene: native=2342022078 token=1147245 / stranger: native=6909292032 token=0 |
| 809 | 5c-float/partly-0 | S: native=30000000 token=896693 float=30000000 per_claim=10000000 state_sha=1177910c2d2e / creator: native=9987519861783 token=999988453877 / bene: native=2342022078 token=1147245 |
| 813 | 5c-float/partly-after-cancel | S: native=30000000 token=84210 float=30000000 per_claim=10000000 state_sha=45c2830ae447 / creator: native=9987518766855 token=999989266360 / bene: native=2342022078 token=1147245 |
| 817 | 5c-float/partly-after-vested-claimed | S: native=0 token=0 float=0 per_claim=10000000 state_sha=acd0d87137df / creator: native=9987548766855 token=999989266360 / bene: native=2341119798 token=1231455 |
| 817 | 5c-float/ended-0 | S: native=30000000 token=1000000 float=30000000 per_claim=10000000 state_sha=2bdab36f40cf / creator: native=9987548766855 token=999989266360 / bene: native=2341119798 token=1231455 / stranger: native=6909292032 token=0 |
| 822 | 5c-float/ended-after-topup | S: native=40000000 token=1000000 float=40000000 per_claim=10000000 state_sha=81625d437a99 / creator: native=9987548766855 token=999989266360 / bene: native=2341119798 token=1231455 / stranger: native=6898590320 token=0 |
| 826 | 5c-float/ended-after-full-claim | S: native=0 token=0 float=0 per_claim=10000000 state_sha=3440380b3293 / creator: native=9987588766855 token=999989266360 / bene: native=2340219470 token=2231455 / stranger: native=6898590320 token=0 |
| 827 | 5c-float/past365-0 | S: native=30000000 token=1000000 float=30000000 per_claim=10000000 state_sha=bde83a940fe8 / creator: native=9987588766855 token=999989266360 / bene: native=2340219470 token=2231455 / stranger: native=6898590320 token=0 |
| 831 | 5c-float/past365-after-withdraw | S: native=0 token=1000000 float=0 per_claim=10000000 state_sha=fd3333ecb5ea / creator: native=9987618102159 token=999989266360 / bene: native=2340219470 token=2231455 / stranger: native=6898590320 token=0 |
| 835 | 5c-float/past365-after-double-withdraw-sent | S: native=0 token=1000000 float=0 per_claim=10000000 state_sha=fd3333ecb5ea / creator: native=9987538096295 token=999989266360 / bene: native=2340219470 token=2231455 / stranger: native=6898590320 token=0 |
| 840 | 5c-float/past365-after-claim | S: native=0 token=0 float=0 per_claim=10000000 state_sha=20e31c9c1058 / creator: native=9987538096295 token=999989266360 / bene: native=2339358934 token=3231455 / stranger: native=6898590320 token=0 |
| 840 | 5c-float/past365b-0 | S: native=30000000 token=1000000 float=30000000 per_claim=10000000 state_sha=4fb29c7c4f70 / creator: native=9987538096295 token=999989266360 / bene: native=2339358934 token=3231455 |
| 844 | 5c-float/past365b-after-private-claim | S: native=0 token=0 float=0 per_claim=10000000 state_sha=320de4bd5def / creator: native=9987558096295 token=999989266360 / bene: native=2339358934 token=3231455 |
| 844 | 5c-float/past365b-after-withdraw | S: native=0 token=0 float=0 per_claim=10000000 state_sha=320de4bd5def / creator: native=9987558096295 token=999989266360 / bene: native=2339358934 token=3231455 |
| 848 | 5c-float/ms-after-topup | S: native=40000000 token=1000000 float=40000000 per_claim=10000000 state_sha=c3703e25f5d0 / creator: native=9987558096295 token=999989266360 / stranger: native=6887879896 token=0 |
| 848 | 5c-float/zero-vested-0 | S: native=0 token=0 float=0 per_claim=10000000 state_sha=41440bc4fbf7 |
| 848 | 5c-float/private-0 | S: native=20000000 token=891430 float=20000000 per_claim=10000000 state_sha=7b2e27272cd7 |
| 853 | 5c-float/private-after | S: native=10000000 token=802220 float=10000000 per_claim=10000000 state_sha=be13e064d0a4 |
| 855 | 5d-claim/claim-sink-0 | S: native=85379781 token=0 float=0 per_claim=0 state_sha=034e92460c14 / bene: native=2339358934 token=3231455 / config: native=0 token=0 |
| 860 | 5d-claim/claim-sink-after-forced-send | S: native=85379781 token=0 float=0 per_claim=0 state_sha=034e92460c14 / bene: native=2259353782 token=3231455 / config: native=0 token=0 |
| 865 | 5d-transfer/transfer-sink-0 | S: native=1000000 token=0 float=0 per_claim=0 state_sha=fc6f71517f29 |
| 865 | 5d-transfer/transfer-sink-after | S: native=1000000 token=0 float=0 per_claim=0 state_sha=fc6f71517f29 |
| 869 | 5d-create/create-sink-0 | creator: native=9987556349175 token=999989266360 |
| 874 | 5d-create/create-sink-after | creator: native=9987476342183 token=999989266360 / next: native=0 token=0 |
| 874 | 5e/omit-0 | S: native=30000000 token=1000000 float=30000000 per_claim=10000000 state_sha=13dfa1d01253 / stranger: native=6887879896 token=0 / creator: native=9987476342183 token=999989266360 |
| 878 | 5e/omit-after-send | S: native=30000000 token=1000000 float=30000000 per_claim=10000000 state_sha=13dfa1d01253 / stranger: native=6887178704 token=0 / creator: native=9987476342183 token=999989266360 |
| 883 | 5e/omit-after-control | S: native=40000000 token=1000000 float=40000000 per_claim=10000000 state_sha=8719467be045 / stranger: native=6876476992 token=0 / creator: native=9987476342183 token=999989266360 |
| 924 | 5f/new-sponsored-0 | S: native=30000000 token=1000000 float=30000000 per_claim=10000000 state_sha=94c2d3a2c135 / creator: native=9987433597361 token=999988266360 / bene: native=2262242108 token=3231455 / stranger: native=6876476992 token=0 |
| 936 | 5f/new-sponsored-after-private-claim | S: native=35000000 token=934501 float=35000000 per_claim=10000000 state_sha=1e048fcb0362 / creator: native=9987433597361 token=999988266360 / bene: native=2261368468 token=3295901 / stranger: native=6860775280 token=0 |
| 941 | 5f/new-sponsored-after-cancel | S: native=35000000 token=1316 float=35000000 per_claim=10000000 state_sha=cc7d3fc249cf / creator: native=9987432502929 token=999989199545 / bene: native=2261368468 token=3295901 / stranger: native=6860775280 token=0 |
| 945 | 5f/new-sponsored-after-final-claim | S: native=0 token=0 float=0 per_claim=10000000 state_sha=5905d581e4ef / creator: native=9987467502929 token=999989199545 / bene: native=2260466188 token=3297217 / stranger: native=6860775280 token=0 |

