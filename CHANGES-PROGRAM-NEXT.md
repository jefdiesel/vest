# Vest — Program Version Next (`PROGRAM-1`..`PROGRAM-4`, not deployed yet)

In-place upgrade planned for the updatable Vest program (`Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` on official LEZ v0.4.1 testnet). Keeps the **same program id** and **100% compatible on-chain state**: every schedule `(S, V)` and config `(C, V)` written by the deployed build (`657e2f3`) decodes and runs with zero migration, and every client speaking instruction tags `0..=7` continues working unchanged.

## 1. What changes on chain

### State and wire compatibility
- **Zero state schema changes:** `ScheduleState`, `vesting_core::Schedule`, and `ConfigState` keep the exact same Borsh field order, types, tags (`ConfigState.tag = 0xC0`), and versions (`1`).
- **Append-only wire format:** Existing `Instruction` tags `0..=7`, `Internal` tags `0..=4`, `Op` tags `0..=4`, `Event` tags `0..=5`, and `VestingError` codes `1..=25` are completely unchanged. New instruction variants (`TopUpFloat` tag `8`, `WithdrawFloat` tag `9`), new `Op` variants (`WithdrawFloat` tag `5`, `TopUpFloat` tag `6`), new event variants (`FloatToppedUp` tag `6`, `FloatWithdrawn` tag `7`, `FloatDrawn` tag `8`, `FloatRefunded` tag `9`), and new error codes (`26..=36`) are strictly appended.
- **`MAX_BATCH` kept at `140` on chain (V-14, P-07):** `vesting_core::MAX_BATCH` stays **`140`**, matching the deployed `Ag79c…` (`657e2f3`) guest so the upgrade does **not** shrink batches (`121..=129` native) that already apply on chain under the 10,000,000-cycle cap (129 native creates use 9,950,161 cycles on the new program vs 9,938,125 on the old program; 130 reverts on both). The SDK and CLI continue to enforce the tighter client-side safe limits (**`MAX_NATIVE_BATCH = 120`** native, code `1004`; **`MAX_TOKEN_BATCH = 60`** token, code `1003`) before simulating (`docs/COSTS.md`).

### Security-review fixes (`V-04`, `V-05`, and `P-01`..`P-10`)
1. **`Instruction::TopUpFloat { schedule, amount }` (tag `8`, V-04, P-02, P-03):**
   - Anyone may add native LEZ (`amount >= per_claim`) to an active sponsored token schedule's fee float (`per_claim > 0`).
   - Payer signs `(payer, V)` and `(payer, native)` and must declare `(S, V)`, `(S, native)`, and the LEZ clock actor. Reads the clock at `FIXED_GRANULARITY = 1` ms to check withdrawability without mutating `core::Schedule` (including `last_time`). Transfers `amount` from `(payer, native)` to `(S, native)` and performs checked addition `float += amount`.
   - Refuses `amount == 0` (`ZeroFloatAmount`, code `26`), native schedules or schedules with `per_claim == 0` (`NoFloatSponsor`, code `27`), dust top-ups `amount < per_claim` (`FloatTopUpBelowPerClaim`, code `33`), cancelled schedules (`FloatTopUpCancelled`, code `34`), fully claimed schedules (`FloatTopUpFullyClaimed`, code `35`), schedules whose float is already withdrawable by the creator (`FloatTopUpAlreadyWithdrawable`, code `36`), and `u128` overflow (`ArithmeticOverflow`, code `22`).
   - Top-ups are non-refundable to the payer; any unused remainder belongs to `schedule.creator`. Anything added can be drawn by the beneficiary via `to_private` claims just like the initial deposit (P-10).
   - Emits `VestingEvent { schedule, event: Event::FloatToppedUp { payer, amount, float_total } }` (`selector = sha256("vesting::FloatToppedUp")[..8] = ace921d650f07cfe`).
2. **`Instruction::WithdrawFloat { schedule }` (tag `9`, V-04, P-01, P-09 — owner's rule):**
   - The float goes back to `schedule.creator` **automatically in the final claim's own transaction** (emitting `FloatRefunded`, and immediately on `Cancel` when nothing has vested). Because of that automatic refund, "withdraw after full claim" and "withdraw after cancel once the vested part is claimed" never occur as separate withdrawals — a `WithdrawFloat` sent afterwards always receives `NoFloatToWithdraw` (code `29`).
   - `WithdrawFloat` (`vesting float-withdraw`) exists for the one case the automatic refund cannot cover: tokens left unclaimed for more than 365 days (`FLOAT_WITHDRAW_DELAY_MS = 31,536,000,000` ms):
     1. for uncancelled time-based schedules (`Linear`, `CliffLinear`), current effective time is strictly more than 365 days past `end`, whatever is unclaimed, OR
     2. for cancelled schedules with unclaimed vested tokens, current effective time is strictly more than 365 days after `CancelRecord.at`, OR
     3. for uncancelled milestone schedules (`Milestone`, no `end`), current effective time is strictly more than 365 days after `Schedule.last_time` (the last state change recorded on the schedule: creation, milestone signal, claim, transfer, or make-irrevocable; `TopUpFloat` does not advance `last_time`) — giving irrevocable milestone schedules with an unsignalled tranche a float exit using only existing fields (P-09).
     *(The on-chain predicate keeps the finished-schedule arms unchanged as defensive bounds.)*
   - Reads the clock at `FIXED_GRANULARITY = 1` ms. Never touches the token escrow `(S, T)`, never touches `core::Schedule`, and never runs on native schedules.
   - Preserves existing automatic float refunds on final claim and on cancel when `claimed >= vested_at_cancel`.
   - Refuses non-creator (`NotCreator`, code `28`), native schedules or `float == 0` — including after the automatic refund (`NoFloatToWithdraw`, code `29`), and schedules not yet eligible (`FloatNotWithdrawable`, code `30`).
   - Emits `VestingEvent { schedule, event: Event::FloatWithdrawn { recipient, amount, at } }` (`selector = sha256("vesting::FloatWithdrawn")[..8] = 935719c82b800577`).
   - **Owner's decision on P-01:** the earlier 30-day rule and immediate post-cancel withdrawal were removed everywhere. Beneficiaries keep their fee sponsorship while vested tokens remain unclaimed, for a full 365 days after `end` (or after `cancel.at` if cancelled, or after `last_time` for milestones). Only after that 365-day window can the creator reclaim unused float via `WithdrawFloat` (vested tokens themselves remain claimable forever with 0 float draw). Because this upgrade loads in place at the same program id, this rule applies uniformly to existing and new sponsored token schedules.
3. **Complete float change events (P-09):**
   - `Event::FloatDrawn { recipient, amount, float_remaining, at }` (tag `8`, `selector = 4e0342583ed00ce2`): emitted alongside `Claimed` whenever a private token claim draws `draw > 0` from the float.
   - `Event::FloatRefunded { recipient, amount, at }` (tag `9`, `selector = 74ca136cae293329`): emitted alongside `Claimed` or `Cancelled` whenever the automatic end-of-schedule float refund returns remaining float to `creator`.
4. **In-flight private claims and float changes (P-02):**
   - A creator's `WithdrawFloat` or a `TopUpFloat` landing between proof generation and block inclusion (when `float < per_claim` at proving time) can make an in-flight private claim fail once (`CrossMessageMismatch`); no funds move and the beneficiary retries with a fresh proof.
   - Refusing dust top-ups below `per_claim` (code `33`) prevents cheap 1-unit griefing and guarantees any valid top-up moves `float` immediately to `>= per_claim`, where further top-ups leave `draw = min(per_claim, float) = per_claim` unchanged. Making `ClaimAsOf` (tag `2`) robust across a `0 -> >= per_claim` growth is not possible without changing stored state or existing instruction layouts (it would require an `expected_draw` wire field on the claim instruction).
5. **On-chain sink guards (V-05):**
   - `Create` and `TransferBeneficiary` refuse `beneficiary` / `new_beneficiary` equal to `0`, the schedule's own account `S` (state, native, token holding), or the config PDA `C` (`SinkBeneficiary`, code `31`).
   - `Claim` and `ClaimAsOf` refuse destination `to` equal to `0`, `S`, or `C` (`SinkDestination`, code `32`).
   - Documented limit: general "unsignable" account detection is intentionally not attempted on chain because arbitrary 32-byte LEZ account ids carry no signability metadata (and an ATA is a valid claim destination despite having no signing key). Existing SDK/CLI checks remain in place.

### SDK, CLI, indexer tools, and IDL
- SDK builders in `sdk/src/compose.rs` (`encode_top_up_float_message`, `encode_withdraw_float_message`, `build_top_up_float_plan*`, `build_withdraw_float_plan*`, with clock declared for both `TopUpFloat` and `WithdrawFloat`) and client/backend checks (`Client::top_up_float`, `LezBackend::top_up_float`, `withdraw_float`) refusing cancelled, fully claimed, native, and already-withdrawable schedules before building.
- **SDK/CLI dry-run and pre-send credit declaration check (`sdk/src/lez.rs`):** reproduces the LEZ v0.4.1 executor's rule that every `(account, program)` actor credited by a native LEZ or token transfer (`Create`, `Claim`/`ClaimAsOf` payout + private claim reimbursement + automatic float refund, `Cancel` refund + automatic float refund, `TopUpFloat`, `WithdrawFloat`) must be declared in the transaction's account list — refusing with a plain message before sending and rewriting `--dry-run` so it never answers `action: applies` when the chain would revert.
- CLI command `vesting float-top-up <id> <amount> --payer <account> [--yes]`: requires `--payer` explicitly (never defaults silently to creator), checks eligibility before building, prints a summary naming the paying account, non-refundability to the payer, and that unused float returns to `creator` automatically with the last claim (or via `float-withdraw` after 365 days unclaimed), and asks for confirmation (or `--yes` non-interactively) just like `create`; supports `--dry-run`. `vesting float-withdraw <id> [--as-account <account>]` also supports `--dry-run`.
- `tools/indexer/query-vest-events.py` and `tools/indexer/verify-events.py` decode all 11 events (tags `0..=9` plus `ConfigInitialized`) and safely skip the tail on unknown future tags instead of misreading `at`; covered by `tools/indexer/test_query_vest_events.py`.
- `idl-source/` and hand-written `idl/vesting.json` updated to 10 messages (`0..=9`: `TopUpFloat` tag `8`, `WithdrawFloat` tag `9`, nothing renumbered) and 11 events (four float events appended, nothing renumbered); `idl/vesting.spel.json` must be regenerated by the conductor with `scripts/generate-idl.sh` before release.

---

## 2. Testing limits & mandatory local v0.4.1 chain rehearsal (P-04, P-05)

**Important honesty note on what the repository tests do and do NOT cover (P-05):**
All new program tests (`program/tests/program_next.rs`, `program/tests/compat_fixtures.rs`, `program/tests/compat_live.rs`) run on an **in-process ledger (`MiniLedger`) or direct `handle()` calls**, NOT on the real LEZ v0.4.1 `lee` executor. They verify Vest's own state rules, arithmetic, sink guards, event encoding, and message ordering, and `compat_fixtures.rs` uses **synthetic** fixtures written by this tree. They do **not** exercise real LEZ transaction admission, grant forwarding, async credit promotion, recovery-binding checks (`UnboundAsyncDestination`), privacy proofs, or guest cycle counts.

**Exact rehearsal the conductor MUST run on a local LEZ v0.4.1 chain before any testnet load:**
1. **Real live testnet account fixtures (P-04 — verified for 36 live accounts):** `program/tests/fixtures/live/` holds 36 raw accounts captured at blocks `17840`/`17850` from `Ag79c…` (`1` config account + `35` schedules across native/token, linear/cliff-linear/milestone, CLI/SDK/app/Names Wallet nonces, and untouched/partial/full/cancelled/transferred/irrevocable/separate-authority states), and `cargo test -p vesting-program --test compat_live -- --nocapture` verifies all 36 decode, re-encode byte-for-byte, pass read-only maths, exercise the new handlers' refusal paths (`TopUpFloat`/`WithdrawFloat`), and execute allowed old operations (`ClaimAsOf`, `Cancel`, `SignalMilestone`) in the in-process ledger. Because none of the 337 live schedules on chain currently has a fee float (`float == 0`, `per_claim == 0`), sponsored schedules must still be exercised in step 2 below.
2. **Start a local v0.4.1 chain and deploy the OLD ELF (`657e2f3` / currently deployed `Ag79c…` image):**
   - Run `init-config` to initialize `(C, V)` with the canonical token program.
   - Create pre-upgrade schedules covering **every kind and state**:
     - Native `Linear` (active, partially claimed)
     - Token `CliffLinear` (unsponsored and sponsored)
     - Token `Linear` sponsored (active, partially claimed, cancelled with unclaimed vested tokens, and fully claimed)
     - Token `Milestone` sponsored (one cancelable with a signalled tranche, and one irrevocable with an unsignalled tranche)
3. **Upgrade in place to the NEW ELF** via `program-loader update` at the **same program id** (do NOT re-run `init-config`).
4. **Exercise every upgraded path against the pre-upgrade schedules on the real executor:**
   - **Config & state read-back:** `show-config` unchanged; every pre-upgrade schedule reads back identically.
   - **Claim:** public and private `ClaimAsOf` on pre-upgrade schedules (confirm `FloatDrawn` on private draw and `FloatRefunded` on final claim auto-refund).
   - **Cancel:** cancel a pre-upgrade sponsored schedule before start (confirm `FloatRefunded` auto-refund) and after partial vesting (confirm float stays until `WithdrawFloat` or final claim).
   - **Top up (`TopUpFloat`):**
     - valid third-party top-up with `amount >= per_claim` succeeds and credits `(S, native)`;
     - dust top-up `amount < per_claim` reverts with code `33`;
     - top-up on cancelled (`34`), fully claimed (`35`), and already-withdrawable (> 365 days past `end` or > 365 days inactive on milestones) (`36`) schedules reverts;
     - **critical atomicity check (P-05 / V-06):** send a hand-built `TopUpFloat` transaction that **omits `(S, native)` from its declared actors** — the **entire transaction MUST revert** (`UnboundAsyncDestination`), leaving both `ScheduleState.float` and `(payer, native)` unchanged.
   - **Withdraw (`WithdrawFloat`):**
     - the final claim (on an ended schedule or after a cancel) automatically returns the whole remaining float to the creator (and a subsequent `WithdrawFloat` reverts with code `29`); `WithdrawFloat` on a cancelled schedule with unclaimed vested tokens reverts with code `30` until > 365 days after `cancel.at`, and succeeds for tokens left unclaimed > 365 days past `end`, > 365 days after `cancel.at`, or > 365 days inactive on an uncancelled milestone schedule; non-creator (including separate `cancel_authority`) reverts with code `28`; beneficiary can still claim remaining vested tokens afterward with 0 float draw.
   - **Sink guards:** `Create`, `ClaimAsOf`, and `TransferBeneficiary` targeting `0`, `S`, or `C` revert with codes `31` / `32`.
   - **P-02 race check (recommended):** build a private claim proof while `float < per_claim`, land a `TopUpFloat`, submit the stale proof, confirm it fails with no funds moved, and re-prove + succeed.

---

## 2b. Rehearsed in-place upgrade procedure (same program id)

The in-place upgrade was rehearsed on **2026-12-15** against a private LEZ v0.4.1 chain (`vest-local-chain`, blocks 1–984); full evidence and transaction log in [`docs/live/upgrade-rehearsal-20261215.md`](docs/live/upgrade-rehearsal-20261215.md).

### Rehearsed procedure
1. **Confirm the currently deployed header image id** (`getAccountView` on the program header account matches `1335ec31…53f0` in `deploy/expected-image-ids.txt`) and dump raw bytes of representative pre-upgrade schedules and `(C, V)`.
2. **Load the new ELF at the same program id** (4 fresh segment accounts for the ~361 KiB / 4-segment ELF; **do not** deploy a new program id and **do not** re-run `init-config`):
   ```sh
   vesting --profile lez-testnet --wallet <deployer-wallet> wallet program-loader update \
     --elf <pinned-reproducible-vesting_guest.bin> \
     --header Public/<program-id> \
     --segments Public/<seg1> Public/<seg2> Public/<seg3> Public/<seg4> \
     --payer Public/<payer>
   ```
   *(In the rehearsal, the 5-transaction update landed across blocks 588–604 and cost 7,128,120 native LEZ at base fee 8.)*
3. **Verify header, config, and existing schedule bytes immediately after the update:**
   - Confirm the program header image id equals the pinned new release id while the program id is unchanged.
   - Run `vesting show-config` and confirm `status: initialized` with the same canonical token program.
   - Re-read raw schedule bytes and run `vesting show` / `vesting list` across old and new clients.

### What the rehearsal proved
- **Stored bytes unchanged:** immediately after `program-loader update` (block 608), **35 of 36** captured accounts were byte-for-byte identical — all 31 pre-upgrade schedules (Vest state, native account, token escrow) and `(C, V)` were untouched; the sole difference was the payer's native balance by the update fee.
- **Old clients keep working:** `show` passed **93 of 93** across the new client, the `657e2f3` client, and the `0.11.0` client. Pre-upgrade schedules continued to be claimed (public and private), cancelled, milestone-signalled, and transferred using old clients (`657e2f3` and `0.11.0`) as well as the new client, with all existing refusal codes (`9`, `10`, `14`, `15`, `18`) preserved; old clients also created and claimed new schedules on the upgraded program.
- **New behaviour verified on chain:** `TopUpFloat` (including third-party top-ups and refusal codes `26`, `27`, `33`, `34`, `35`, `36`), automatic float refund on the last claim followed by code `29` on `WithdrawFloat`, 365-day unclaimed `WithdrawFloat` returning the float to the creator while leaving token escrow intact (and code `28`/`29`/`30` refusals), sink guards (`31`/`32`), whole-transaction atomic revert of a malformed `TopUpFloat` omitting `(S, native)` (tx `03684d41…`, block 875, state unchanged), and native batch of **129** applying at **9,950,161** of 10,000,000 cycles (old program: 9,938,125; 130 reverts on both).
- **Remaining gate before loading over `Ag79c…`:** the rehearsal used a native (non-reproducible) build of the new guest because the Docker builder ran out of memory under emulation on the build host. Before loading on official testnet: build `vesting_guest.bin` with the reproducible workflow, pin its image id, commit the regenerated `idl/vesting.spel.json`, and repeat the short smoke (update, byte diff, one claim, one top-up, 129 batch dry run) on that exact pinned ELF.

---

## 3. Upgrade steps (from `deploy/RUNBOOK.md`)

Because `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` is already deployed and its write-once config PDA `(C, V)` is already initialized (`FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y`, block `12614`), **do NOT re-run `init-config`** and **do NOT deploy a new program id**.

Applicable steps from `deploy/RUNBOOK.md`:
1. **Regenerate SPEL IDL & verify:** run `scripts/generate-idl.sh` and commit the updated `idl/vesting.spel.json` (which passes `idl-check -- --require-config-state`).
2. **Pin the new reproducible guest image id** (RUNBOOK step 1): run the `reproducible.yml` GitHub Actions workflow on the release branch, confirm both runners produce the identical `vesting_guest.bin` image id and SHA-256, update `deploy/expected-image-ids.txt`, and download the artifact.
3. **Build the updated CLI** (RUNBOOK step 2): `cargo build --release -p vesting-cli --features lez`.
4. **Complete the local v0.4.1 chain rehearsal in §2 above** (including real live testnet fixtures in `program/tests/fixtures/live/` and the undeclared-`(S, native)` `TopUpFloat` revert test).
5. **Update the live program ELF in place** (RUNBOOK "Upgrading an existing deployment" step 2) using the deployer wallet holding the header key of `Ag79c…`:
   ```sh
   vesting --profile lez-testnet --wallet <deployer-wallet> wallet program-loader update \
     --elf <dir>/vesting_guest.bin \
     --header Public/Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE \
     --segments Public/<seg1> ... --payer Public/<payer>
   ```
6. **Verify config & existing schedules unchanged** (RUNBOOK step 4):
   ```sh
   vesting --profile lez-testnet show-config
   ```
   Confirm `status: initialized` and `token_program: FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y`, and read back pre-upgrade schedules (`vesting show <id>`).
7. **Update deployment records:** update the image id in `docs/IDL.md`, `deploy/expected-image-ids.txt`, and `README.md`.
8. **Before mainnet (V-01, V-13):** once testnet verification is complete and a deployment is intended to hold real value, follow `deploy/RUNBOOK.md` "Before mainnet" (verify token & ATA program headers immutable on chain, then lock Vest immutable in `program_loader`).

---

## 4. What to re-measure after deploy

Run dry runs and real sends against the upgraded `Ag79c…` program on testnet (`--gas-limit 10000000` for batches) and update `docs/COSTS.md` (and `sdk/src/client.rs` constants if any chain ceiling changes):

1. **New operations (per-operation table in `docs/COSTS.md`):**
   - `TopUpFloat` (dry run + real send; now includes a 1 ms clock read — expected ~80k–90k cycles).
   - `WithdrawFloat` (dry run + real send — for a schedule > 365 days unclaimed past `end`, `cancel.at`, or milestone `last_time`; expected ~80k–88k cycles).
2. **Existing single operations touched by sink guards / float events:**
   - `Create` (1 native linear, 1 token linear, 1 token with sponsor — expected +~2k cycles).
   - `ClaimAsOf` (public native, public token, private token with float draw + `FloatDrawn` event — expected +~2k–5k cycles).
   - `TransferBeneficiary` (native & token — expected +~2k–4k cycles).
3. **Batch `Create` ceilings under the 10,000,000-cycle cap:**
   - Native batch at `120` (`MAX_NATIVE_BATCH`), plus binary-search chain max around `128–129` (confirm `121..=129` still pass the `MAX_BATCH = 140` on-chain bound and fit under 10M cycles).
   - Token batch at `60` (`MAX_TOKEN_BATCH`), plus confirm chain max (`62–63`).
4. **Live smoke & event read-back:**
   - Verify a pre-upgrade schedule on `Ag79c…` can be claimed, topped up, cancelled, and have its float withdrawn.
   - Read back `vesting::FloatToppedUp` (`ace921d650f07cfe`), `vesting::FloatWithdrawn` (`935719c82b800577`), `vesting::FloatDrawn` (`4e0342583ed00ce2`), and `vesting::FloatRefunded` (`74ca136cae293329`) from `indexer_service` with `tools/indexer/query-vest-events.py` once finalized.
   - Verify on-chain sink refusals (`Create` / `ClaimAsOf` / `TransferBeneficiary` to `S`, `C`, `0`) revert with codes `31` and `32`.
