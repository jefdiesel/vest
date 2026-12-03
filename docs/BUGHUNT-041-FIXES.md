# Job 2 Changes (`vest/`, branch `vest-041`)

> **WARNING — PROGRAM IMAGE ID CHANGES (ON-CHAIN UPGRADE REQUIRED)**
>
> Two minimal fixes touch code compiled into the RISC Zero guest (`vesting_guest`):
> 1. **Finding #4** — `vest/program/src/lib.rs` (`on_instruction`, `Instruction::Claim`): added a single guard `assert!(!to_private, "vesting: private claims must use ClaimAsOf");` so clock-routed `Instruction::Claim` cannot silently drop its grant on `to_private: true`.
> 2. **Finding #13** — `vest/core/src/types.rs` (`Schedule::next_unlock_after`): fixed binary search to find the first time `claimable_at(mid) > current` rather than `> 0`. Because `vesting-program` depends on `vesting-core`, this also changes the compiled guest ELF / image ID.
>
> **Wire & state compatibility:** Neither change alters `ScheduleState`, `Schedule`, `Instruction`, or `idl/vesting.json` Borsh layouts. Existing on-chain schedules remain readable and compatible.
>
> **Deployment impact:** Rebuild the reproducible guest ELF / `methods` image ID and submit an upgrade for the updatable testnet program `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` (see **What to Run** below).

> **Execution note:** Per `JOB2.md`, **no shell commands were executed** in this job. All edits and new tests were manually verified against the source tree and must be compiled and run using the commands listed at the bottom.

---

## Summary Table (Findings 1–15)

| # | Tier | Finding | Verdict | Fixed? | Program Image Changes? |
|---:|---:|---|---|---|---|
| 1 | 1 | LNS `forward` ignored by `sdk/src/names.rs` & `web/viewer/viewer.mjs` | **REAL** | **Yes** | No |
| 2 | 1 | Private-claim fee estimation (`LezBackend::fee_estimate`) wrong payer & self-funded balance | **REAL** (`without_authorization()` side-note: **UNSURE**) | **Yes** | No |
| 3 | 1 | Zone-ID verification gaps across miniapp, CLI, and SDK | **REAL** | **Yes** | No |
| 4 | 1 | `Instruction::Claim` with `to_private: true` drops grants across clock call | **REAL** | **Yes** | **YES** (`program/src/lib.rs`) |
| 5 | 2 | Basecamp miniapp hides Settings when disconnected / `otherZone` / missing wallet | **REAL** | **Yes** | No |
| 6 | 2 | `web/viewer` rejects hex / `Public/` / `.lez` / `@` and misclassifies 32-char base58; miniapp copies hex vs base58 | **REAL** | **Yes** | No |
| 7 | 2 | `LezBackend::now()` / `NamesBackend::now()` silently return `0` on RPC error | **REAL** | **Yes** | No |
| 8 | 2 | `ClaimAsOf` passed `event.at = max(now, last_time)` instead of raw `now` | **REAL** | **Yes** | No |
| 9 | 2 | Broken unit test `miniapp/module/core/src/tests.rs:84` expecting old program ID | **REAL** | **Yes** | No |
| 10 | 2 | Unkeyed ID maps and `zone_id`-less `ScanState` leak/collide across networks | **REAL** | **Yes** | No |
| 11 | 2 | CLI / `LezBackend` allow private accounts in schedule roles | **REAL** | **Yes** | No |
| 12 | 3 | Web viewer $10^9\times$ amount inflation, token label, and cancelled `still claimable` | **REAL** | **Yes** | No |
| 13 | 3 | `next_unlock_after` / `nextUnlock` return `now + 1 ms` when already claimable | **REAL** | **Yes** | **YES** (`core/src/types.rs`) |
| 14 | 3 | Miniapp `"choose Public…xxxx"` prompt and missing `beneficiary_base58` in `create_call` | **REAL** | **Yes** | No |
| 15 | 3 | Minor hygiene/docs mismatches (7 sub-items) | **REAL** | **No** (outside 1–14 fix scope) | No |

---

## Per-Finding Verification, Fixes & Tests

### Finding #1 — LNS `forward` ignored by `sdk/src/names.rs` and `web/viewer/viewer.mjs`
- **Verdict:** **REAL**
  - Evidence: `vest/sdk/src/names.rs` (`resolve` read `profile.account` directly and ignored `profile.text("forward")`, contradicting `docs/SPEC.md` §7 and `vest/web/viewer/logos-sdk/lns.js` `forwardOf`/`resolveUsing`). `vest/web/viewer/viewer.mjs` called `lns.resolveName(client, lnsProgram, input)` instead of `lns.resolveUsing(client, lnsProgram, kind.value)`.
- **Fix:**
  - `vest/sdk/src/names.rs`: Extracted `fetch_profile`; updated `resolve` to check `profile.text("forward")`, normalize/validate it, ignore self-forwards, follow at most one hop (matching `SPEC.md` §7 and `lns.js`), and return `(target_account, Some(asked_name))`.
  - `vest/web/viewer/viewer.mjs`: Switched `lns.resolveName(...)` to `lns.resolveUsing(client, lnsProgram, kind.value)` so forwards and `.lez`/`@`/`lns:` forms work consistently.
- **Files changed:** `vest/sdk/src/names.rs`, `vest/web/viewer/viewer.mjs`, `vest/web/viewer/test/logic.test.mjs`
- **Tests added:**
  - `vest/sdk/src/names.rs`: `forward_is_followed_one_hop_and_overrides_old_account` (covers override of old account, `account = None` with forward, self-forward ignored, 1-hop limit, and unregistered forward target).
  - `vest/web/viewer/test/logic.test.mjs`: `viewer follows LNS forwards via resolveUsing`.
- **Program image changes:** No.

---

### Finding #2 — Private-claim fee estimation (`LezBackend::fee_estimate`) and Sponsor docs
- **Verdict:** **REAL** for the fee-payer/self-funding logic and Sponsor docs; **UNSURE** on the `without_authorization()` side-note in `FINDINGS.md` (the upstream `wallet` crate source is outside this repository, so whether `without_authorization()` rejects zero-balance private accounts at wallet-side cannot be confirmed locally).
  - Evidence: `vest/sdk/src/lez.rs` (`fee_estimate` `DryRunReport::Private` arm checked `target` instead of `fee.payer`, added `brings` into `available`, and hardcoded `FeePayer::ClaimTarget` even if the wallet selected a public fee payer). `vest/cli/src/render.rs`, `vest/cli/src/main.rs`, `vest/miniapp/module/core/src/lib.rs`, and `vest/docs/IDL.md` repeated the claim that a private destination pays its fee out of what the claim brings it.
- **Fix:**
  - `vest/sdk/src/backend.rs`: Updated `FeePayer::ClaimTarget` & `FeeEstimate::available` docs and added `FeeEstimate::for_private_claim(fee, reserve, payer_is_private, pre_existing_balance)` (uses `FeePayer::ClaimTarget` when payer is private and `FeePayer::DefaultPublic` with `reserve` when payer is public; never adds `brings`).
  - `vest/sdk/src/lez.rs`: Rewrote `LezBackend::fee_estimate` `DryRunReport::Private` arm to inspect `fee.payer` (not `target`), check `wallet.get_account_private(fee.payer).is_some()`, query pre-existing `self.balances(fee.payer.into_value(), None)?.0` without adding `brings`, and construct `FeeEstimate::for_private_claim(...)`.
  - `vest/cli/src/render.rs`, `vest/cli/src/main.rs`, `vest/miniapp/module/core/src/lib.rs`, `vest/docs/IDL.md`: Updated payer labels, refusal wording (`fee payer`), tightened refusal guard (`summary.fee.is_some() && summary.fee_covered != Some(true)`), and clarified Sponsor docs for LEZ v0.4.1.
- **Files changed:** `vest/sdk/src/backend.rs`, `vest/sdk/src/lez.rs`, `vest/cli/src/render.rs`, `vest/cli/src/main.rs`, `vest/miniapp/module/core/src/lib.rs`, `vest/docs/IDL.md`, `vest/sdk/tests/client.rs`
- **Tests added:**
  - `vest/sdk/tests/client.rs`: `private_claim_fee_estimate_uses_pre_existing_balance_and_real_payer_kind`.
  - `vest/cli/src/render.rs`: updated `the_fee_check_asks_a_public_payer_for_the_reserve` assertion for the new `FeePayer::ClaimTarget` description.
- **Program image changes:** No.

---

### Finding #3 — Zone-ID verification gaps in miniapp, CLI, and SDK
- **Verdict:** **REAL**
  - Evidence: `vest/sdk/Cargo.toml` feature `lez` did not enable `guard`, allowing `verify_zone()` and `wallet_cli()` zone checks in `vest/sdk/src/lez.rs` to compile out as no-ops; `WalletConfigOverrides.zone_id` used `self.zone_id.map(...)` (`None` left stale `zone_id` in `wallet_config.json`). `vest/cli/src/main.rs` compared `cli.network == profile.rpc` without stripping trailing slashes. `vest/miniapp/qml/logic.mjs` `zoneProblem` only checked `channel`, ignoring `zone_id` and `sequencer`, and `vest/miniapp/qml/Main.qml` did not track `zoneMismatch` against `zone_id`/`rpc`.
- **Fix:**
  - `vest/sdk/Cargo.toml`: Added `"guard"` to feature `lez`.
  - `vest/sdk/src/lez.rs`: Removed `#[cfg(feature = "guard")]` gates inside `verify_zone()` and `wallet_cli()`, and changed `WalletConfigOverrides.zone_id` to `Some(self.zone_id.map(sequencer_service_protocol::ZoneId))` / `Some(zone_id.map(...))` so switching networks clears any stale `zone_id`.
  - `vest/cli/src/main.rs`: Normalized `.trim_end_matches('/')` on both `cli.network` and `profile.rpc` in `resolve_zone_id`.
  - `vest/miniapp/qml/logic.mjs`: Extended `zoneProblem(config, chainId, networkName, zoneId, rpc)` (keeping 2/3-arg calls backward-compatible) to compare `config.zone.zone_id` / `config.zone_id` against `zoneId`, and fall back to normalized `config.sequencer` vs `rpc` when the wallet omits `zone_id` and `zoneId` is pinned or `chainId` is blank. (`NamesWalletSDK.mjs` and `NamesWallet.qml` were intentionally left untouched because `miniapp/logic.test.mjs:159-161` pins their SHA-256 hashes.)
  - `vest/miniapp/qml/Main.qml`: Added `zoneMismatch` property using `Logic.zoneProblem(..., info.network.zone_id, info.network.rpc)`, reflected it in `namesState` (`"otherZone"`), and gated `readNames()` on `!root.zoneMismatch`.
- **Files changed:** `vest/sdk/Cargo.toml`, `vest/sdk/src/lez.rs`, `vest/cli/src/main.rs`, `vest/miniapp/qml/logic.mjs`, `vest/miniapp/qml/Main.qml`, `vest/miniapp/logic.test.mjs`
- **Tests added:**
  - `vest/cli/src/main.rs`: `resolve_zone_id_normalizes_trailing_slashes_against_profile_rpc`.
  - `vest/miniapp/logic.test.mjs`: `zoneProblem checks zone_id and sequencer fallback` and `Main.qml checks zoneMismatch against zone_id and rpc`.
- **Program image changes:** No.

---

### Finding #4 — `program/src/lib.rs` `Instruction::Claim` with `to_private: true` drops grants across clock call
- **Verdict:** **REAL**
  - Evidence: `vest/program/src/lib.rs` `on_instruction` stored `Pending::Op` and chained through the clock program before `on_clock_reply` executed `execute_op`, losing any caller-attached grants needed for private claims (`to_private: true`).
- **Fix (MINIMAL PROGRAM CHANGE):**
  - `vest/program/src/lib.rs`: Added `assert!(!to_private, "vesting: private claims must use ClaimAsOf");` inside `Instruction::Claim` in `on_instruction`. No Borsh/wire/state schema change.
  - `vest/idl/vesting.json` & `vest/docs/IDL.md`: Documented that `Claim` is public-only (`to_private: false`) and private claims must use `ClaimAsOf`.
- **Files changed:** `vest/program/src/lib.rs`, `vest/idl/vesting.json`, `vest/docs/IDL.md`, `vest/program/tests/events.rs`
- **Tests added:**
  - `vest/program/tests/events.rs`: `clock_claim_refuses_to_private` (`#[should_panic]`) and `claim_as_of_private_token_forwards_holding_grant`.
- **Program image changes:** **YES** — modifies `vest/program/src/lib.rs` (`vesting_guest`).

---

### Finding #5 — Basecamp miniapp hides Settings when disconnected / `otherZone` / missing wallet
- **Verdict:** **REAL**
  - Evidence: `vest/miniapp/qml/Main.qml` hid the left navigation menu (`visible: root.menuShown`, which requires `connected && !zoneMismatch`) with no Settings link in the header or on the `otherZone` / `missing` / `none` / `unsupported` cards, stranding users unable to change RPC/network settings.
- **Fix:**
  - `vest/miniapp/qml/Main.qml`: Added a `"Settings"` link in the top header bar (`visible: !root.menuShown`), added `"Network settings"` links beside `"Check again"` on the `otherZone` and `missing`/`none`/`unsupported` cards, and defaulted the Network `TechDetails` section in Settings to `open: !root.chainOpen || root.namesState === "otherZone"`.
- **Files changed:** `vest/miniapp/qml/Main.qml`, `vest/miniapp/logic.test.mjs`
- **Tests added:**
  - `vest/miniapp/logic.test.mjs`: `Main.qml exposes Settings when the menu is hidden and on error/otherZone cards`.
- **Program image changes:** No.

---

### Finding #6 — Web viewer input classification & miniapp hex/base58 schedule code copy mismatch
- **Verdict:** **REAL**
  - Evidence: `vest/web/viewer/logic.mjs` `classifyInput` tested LNS name regex before 32-byte base58 (misclassifying 32-char lowercase/digit base58 like `"1".repeat(32)` as a name), rejected 64-char hex and `Public/…` prefixes, and did not normalize `.lez`/`@`/`lns:` names. `vest/miniapp/qml/Main.qml` copied raw hex `root.selected.address` / `managed.modelData.address` while receipts copied base58.
- **Fix:**
  - `vest/web/viewer/logic.mjs`: Updated `classifyInput` to strip optional `Public/`, accept 64-char hex (with optional `0x`, encoding to base58 via `base58Encode(fromHex(...))`), validate 32-byte base58 (`32..=44` chars) before LNS names, reject invalid `Public/<non-account>`, and normalize/validate LNS names via `lns.js`'s `normalizeName` + `isValidName`.
  - `vest/miniapp/module/core/src/lib.rs`: Preserved hex `row["address"]` (required by `tests_discover.rs:301`) and added `row["address_base58"] = json!(address.as_ref().map(b58))`.
  - `vest/miniapp/qml/Main.qml`: Used `Logic.base58Of(...)` consistently when displaying and copying schedule codes in schedule detail, TechDetails, and managed schedules.
- **Files changed:** `vest/web/viewer/logic.mjs`, `vest/miniapp/module/core/src/lib.rs`, `vest/miniapp/qml/Main.qml`, `vest/web/viewer/test/logic.test.mjs`, `vest/miniapp/logic.test.mjs`, `vest/miniapp/module/core/src/tests.rs`
- **Tests added:**
  - `vest/web/viewer/test/logic.test.mjs`: expanded `input classification and amount formatting` (covers `.LEZ`, `@`, `lns:`, `Public/…`, 64-char hex, `0x` hex, 32-char `"1".repeat(32)` base58, and invalid `Public/alice`).
  - `vest/miniapp/logic.test.mjs`: `Main.qml copies base58 schedule codes consistently`.
  - `vest/miniapp/module/core/src/tests.rs`: assertions for `address_base58` in list rows.
- **Program image changes:** No.

---

### Finding #7 — `LezBackend::now()` / `NamesBackend::now()` silently return `0` on RPC error
- **Verdict:** **REAL**
  - Evidence: `vest/sdk/src/lez.rs` and `vest/miniapp/module/core/src/names_backend.rs` swallowed RPC errors in `now()` and returned `0`. In `Client::pre_claim_summary` and CLI/miniapp callers, `now == 0` produced `claimable == 0`, bypassing fee estimation and allowing unverified private claims or corrupted `Client` operations.
- **Fix:**
  - `vest/sdk/src/backend.rs`: Added default method `fn try_now(&self) -> Result<Timestamp, BackendError> { Ok(self.now()) }` (preserving offline `now == 0` tests in `MemoryBackend` / `JsonFileBackend`).
  - `vest/sdk/src/client.rs`: Added `Client::try_now()` and switched `pre_claim_summary` and all `Client` operations (`create`, `create_batch`, `claimable`, `claim_to`, `cancel`, `make_irrevocable`, `signal_milestone`, `transfer_beneficiary`) to `try_now()?`.
  - `vest/sdk/src/lez.rs` & `vest/miniapp/module/core/src/names_backend.rs`: Implemented `try_now()` returning explicit `BackendError` (with `"clock"` wording matching `tests.rs:829`) on RPC error or `timestamp == 0`; delegated `now()` to `self.try_now().unwrap_or_default()`.
  - `vest/miniapp/module/core/src/lib.rs` & `vest/cli/src/main.rs`: Forwarded `try_now()` in `AppBackend`, switched `list()` / `now()` / CLI LEZ clock reads to `try_now()`, and tightened private-claim fee guards to `summary.fee.is_some() && summary.fee_covered != Some(true)`.
- **Files changed:** `vest/sdk/src/backend.rs`, `vest/sdk/src/client.rs`, `vest/sdk/src/lez.rs`, `vest/miniapp/module/core/src/names_backend.rs`, `vest/miniapp/module/core/src/lib.rs`, `vest/cli/src/main.rs`, `vest/sdk/tests/client.rs`
- **Tests added:**
  - `vest/sdk/tests/client.rs`: `failed_clock_read_aborts_summary_and_client_ops_instead_of_using_zero`.
- **Program image changes:** No.

---

### Finding #8 — `ClaimAsOf` passed `event.at = max(now, last_time)` instead of raw `now`
- **Verdict:** **REAL**
  - Evidence: `core::claim` records `event.at = max(now, schedule.last_time)`. `vest/sdk/src/lez.rs` and `vest/miniapp/module/core/src/names_backend.rs` passed `event.at` as `Instruction::ClaimAsOf.as_of`, which reverts on-chain if the canonical clock ever steps slightly behind `schedule.last_time` (since `program/src/lib.rs` checks `as_of <= clock`).
- **Fix:**
  - `vest/sdk/src/backend.rs`: Added default hook `fn set_claim_as_of(&mut self, _as_of: Timestamp) {}`.
  - `vest/sdk/src/client.rs`: Called `set_claim_as_of(now)` in `pre_claim_summary` and `Client::claim_to` (after `core::claim` succeeds).
  - `vest/sdk/src/lez.rs`: Stored `claim_as_of: Option<Timestamp>` and passed `self.claim_as_of.take().map_or(*at, |now| now.min(*at))` as `Instruction::ClaimAsOf.as_of`.
  - `vest/cli/src/main.rs`: Called `backend.set_claim_as_of(now)` before `save_result` in `Command::Claim`.
  - `vest/miniapp/module/core/src/lib.rs`: Forwarded `set_claim_as_of` in `AppBackend`.
  - `vest/miniapp/module/core/src/names_backend.rs`: Used raw `now` (not `event.at`) for both `Instruction::ClaimAsOf.as_of` and JSON `"as_of"` in `claim_call`.
- **Files changed:** `vest/sdk/src/backend.rs`, `vest/sdk/src/client.rs`, `vest/sdk/src/lez.rs`, `vest/cli/src/main.rs`, `vest/miniapp/module/core/src/lib.rs`, `vest/miniapp/module/core/src/names_backend.rs`, `vest/sdk/tests/client.rs`, `vest/miniapp/module/core/src/tests.rs`
- **Tests added:**
  - `vest/sdk/tests/client.rs`: `claim_passes_raw_clock_as_of_when_clock_steps_backwards`.
  - `vest/miniapp/module/core/src/tests.rs`: `names_wallet_claim_call_uses_raw_clock_when_clock_steps_backwards`.
- **Program image changes:** No.

---

### Finding #9 — Broken unit test `miniapp/module/core/src/tests.rs:84`
- **Verdict:** **REAL**
  - Evidence: `vest/miniapp/module/core/src/tests.rs:84` still asserted an outdated program ID instead of the active LEZ v0.4.1 testnet profile IDs (`H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` / `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD`).
- **Fix:**
  - `vest/miniapp/module/core/src/tests.rs`: Updated line 84 assertions to match the v0.4.1 testnet profile program and token program IDs.
- **Files changed:** `vest/miniapp/module/core/src/tests.rs`
- **Tests added / fixed:** Fixed `settings_round_trip` in `vest/miniapp/module/core/src/tests.rs`.
- **Program image changes:** No.

---

### Finding #10 — Unkeyed ID maps and `zone_id`-less `ScanState`
- **Verdict:** **REAL**
  - Evidence: `vest/miniapp/module/core/src/lib.rs` stored ID maps at fixed filenames (`vesting-names-ids.json`, `vesting-ids.json`) shared across networks/programs, and `vest/miniapp/module/core/src/discover.rs` keyed `ScanState` only on `(chain_id, program)` without `zone_id`, causing cross-zone collisions when networks share a channel ID.
- **Fix:**
  - `vest/miniapp/module/core/src/lib.rs`: Added `Module::id_map_path(&self, kind, net, program)` hashing `(net.zone_id, net.chain_id, program)` via FNV-1a 64-bit into `vesting-{kind}-ids-{hash:016x}.json` for both `NamesBackend` and `LezBackend`. Updated `discover()` to fetch `served_zone` (calling `getZoneId` when `!net.zone_id.is_empty()`), key `ScanState` on `(served, served_zone, program)`, and match `net.zone_id` in `incoming()`.
  - `vest/miniapp/module/core/src/discover.rs`: Added `#[serde(default)] pub zone_id: String` to `ScanState` and added `ScanState::fresh_in_zone(...)` (with `ScanState::fresh(...)` delegating to it with `""`).
- **Files changed:** `vest/miniapp/module/core/src/lib.rs`, `vest/miniapp/module/core/src/discover.rs`, `vest/miniapp/module/core/src/tests_discover.rs`
- **Tests added:**
  - `vest/miniapp/module/core/src/tests_discover.rs`: updated `deleted_id_map_reimports_schedule_even_when_in_state_imported` to use `module.id_map_path(...)`; added `another_zone_id_resets_scan_state_and_isolates_id_map`.
- **Program image changes:** No.

---

### Finding #11 — CLI / `LezBackend` allow private accounts in schedule roles
- **Verdict:** **REAL**
  - Evidence: `vest/sdk/src/lez.rs` (`send_create`, `send_op`) and `vest/cli/src/main.rs` / `vest/cli/src/batch.rs` accepted `Private/…` accounts for creator, beneficiary, cancel authority, milestone authority, transfer target, and `--as-account`, even though schedule roles must be public accounts (a private account cannot sign public schedule instructions).
- **Fix:**
  - `vest/sdk/src/lez.rs`: Added `ensure_public_role` checking `wallet.resolve_private_account(account).is_some()` on `creator`, `beneficiary`, `cancel_authority`, and `milestone_authority` in `send_create`, and on `caller` and `new_beneficiary` in `send_op`.
  - `vest/cli/src/main.rs` & `vest/cli/src/batch.rs`: Added `NamesCtx::resolve_public_role` rejecting `Private/` prefix on `Create`, `CreateBatch` (non-token role fields), `Transfer`, and `--as-account`, while still allowing `Private/` on `--to-private`, `TokenInit --account`, and `Balance`.
- **Files changed:** `vest/sdk/src/lez.rs`, `vest/cli/src/main.rs`, `vest/cli/src/batch.rs`
- **Tests added:**
  - `vest/cli/src/main.rs`: `private_accounts_are_refused_in_schedule_roles_but_allowed_for_to_private`.
- **Program image changes:** No.

---

### Finding #12 — Web viewer $10^9\times$ amount inflation, token label, and cancelled `still claimable`
- **Verdict:** **REAL**
  - Evidence: `vest/web/viewer/logic.mjs` `amountText` printed raw u128 base units suffixed with `" LEZ"` (10^9× too large for native LEZ, and mislabeled non-native tokens as `"LEZ"`), and `describeSchedule` displayed `schedule.cancelled.vestedAtCancel` instead of `claimableAt(schedule, now)` in the `still claimable` text.
- **Fix:**
  - `vest/web/viewer/logic.mjs`: Rewrote `amountText(value, token = NATIVE_TOKEN)` using exact `BigInt` division with 9 decimals (`1_000_000_000`) for native LEZ (`'00'.repeat(32)`) and `"<grouped> units"` for non-native tokens, matching `vest/miniapp/module/core/src/display.rs`. Updated `describeSchedule` to pass `schedule.token` and display `claimableAt(schedule, now)` for cancelled schedules' `still claimable`.
  - `vest/web/viewer/viewer.mjs`: Passed `schedule.token` to `amountText(event.amount, schedule.token)` when rendering event rows.
- **Files changed:** `vest/web/viewer/logic.mjs`, `vest/web/viewer/viewer.mjs`, `vest/web/viewer/test/logic.test.mjs`
- **Tests added:**
  - `vest/web/viewer/test/logic.test.mjs`: updated existing fixture check (`'0.0000006 LEZ'`) and added `amount formatting uses 9 decimals for LEZ, units for tokens, and claimable for cancelled`.
- **Program image changes:** No.

---

### Finding #13 — `next_unlock_after` / `nextUnlock` return `now + 1 ms` when anything is already claimable
- **Verdict:** **REAL**
  - Evidence: `vest/core/src/types.rs` (`Schedule::next_unlock_after`) and `vest/web/viewer/logic.mjs` (`nextUnlock`) binary-searched for `claimable_at(mid) > 0` instead of `claimable_at(mid) > current`. Whenever any amount was already claimable at `now`, every `mid > now` satisfied `> 0`, so both immediately converged to `now + 1` ms; `web/viewer/logic.mjs` also ignored `claimed >= total` and `schedule.lastTime`.
- **Fix (MINIMAL CORE/GUEST CHANGE):**
  - `vest/core/src/types.rs`: Updated `Schedule::next_unlock_after` to compute `current = self.claimable_at(now)`, return `None` if `self.claimable_at(end) <= current`, and binary-search for the first `mid` where `self.claimable_at(mid) > current`.
  - `vest/web/viewer/logic.mjs`: Updated `nextUnlock` to check `claimed >= total`, clamp `effective = max(now, lastTime)`, return `fully unlocked` if `claimableAt(schedule, endBig) <= current`, and binary-search for `claimableAt(schedule, mid) > current`.
- **Files changed:** `vest/core/src/types.rs`, `vest/core/tests/unit.rs`, `vest/web/viewer/logic.mjs`, `vest/web/viewer/test/logic.test.mjs`
- **Tests added:**
  - `vest/core/tests/unit.rs`: `next_unlock_waits_for_claimable_to_grow_not_t_plus_one`.
  - `vest/web/viewer/test/logic.test.mjs`: `nextUnlock waits for claimable to grow, respects lastTime, and stops when fully claimed`.
- **Program image changes:** **YES** — `vest/core/src/types.rs` is compiled into `vesting-program` (`vesting_guest`).

---

### Finding #14 — Miniapp `"choose Public…xxxx"` prompt and missing `beneficiary_base58`
- **Verdict:** **REAL**
  - Evidence: `vest/miniapp/module/core/src/names_backend.rs` returned `caller: "Public/<base58>"` while `vest/miniapp/qml/logic.mjs` `labelled` looked up `names` by raw hex without stripping `Public/` or matching base58 keys, truncating `"Public/..."` to `"Public…xxxx"`. `vest/miniapp/module/core/src/lib.rs` `create_call` omitted `beneficiary_base58`, so `Logic.createSummary` never appended the shortened beneficiary address.
- **Fix:**
  - `vest/miniapp/module/core/src/names_backend.rs`: Added `"caller_hex"` alongside `"caller"` in `claim_call`, `create_call`, and `op_call`.
  - `vest/miniapp/module/core/src/lib.rs`: Added `call["beneficiary_base58"] = json!(b58(&beneficiary))` in `create_call`.
  - `vest/miniapp/qml/logic.mjs`: Updated `labelled(account, names)` to strip `Public/`/`Private/` and resolve hex-keyed `names` even when passed a base58 account.
  - `vest/miniapp/qml/Main.qml`: Passed `r.caller_hex || r.caller` to `Logic.labelled(...)`.
- **Files changed:** `vest/miniapp/module/core/src/names_backend.rs`, `vest/miniapp/module/core/src/lib.rs`, `vest/miniapp/qml/logic.mjs`, `vest/miniapp/qml/Main.qml`, `vest/miniapp/module/core/src/tests.rs`, `vest/miniapp/logic.test.mjs`
- **Tests added:**
  - `vest/miniapp/module/core/src/tests.rs`: assertions verifying `caller_hex` and `beneficiary_base58` in `claim_call` / `create_call` / `op_call`.
  - `vest/miniapp/logic.test.mjs`: `labelled strips Public/ prefix and resolves LNS names from hex map`, `createSummary includes shortened beneficiary_base58 when present`, and `Main.qml passes caller_hex || caller to Logic.labelled`.
- **Program image changes:** No.

---

### Finding #15 — Minor hygiene & documentation items (NOT modified — outside 1–14 fix scope)
- **Verdict:** **REAL** (verified all 7 sub-items; intentionally not changed because `JOB2.md` scopes fixes to Tier 1–2 (1–11) and Tier 3 items 12–14):
  1. `vest/miniapp/qml/logic.mjs:276` & `581`: `vested()` checks `typeof s.vestedAtCancel === "string"` while module rows use `vested_at_cancel` / `cancelled_at`; `rowState` relies on module-computed `claimable`.
  2. `vest/miniapp/qml/Main.qml:137`: initial `networkName` / `chainId` display defaults before `settings()` returns.
  3. `vest/miniapp/module/core/src/lib.rs:1275`: minor `discover` / state detail.
  4. `vest/sdk/src/lez.rs:953-960`: duplicate or minor helper detail.
  5. `vest/web/viewer/logos-sdk/accounts.js:74-77`: SDK helper edge case.
  6. `vest/README.md:238`, `vest/docs/IDL.md:18`: minor doc staleness.
  7. `vest/miniapp/README.md:56-60`, `vest/docs/BASECAMP-TEST.md:7`: minor doc staleness.
- **Fixed?:** No (out of scope per `JOB2.md`).
- **Program image changes:** No.

---

## Complete List of Modified Files (all inside `vest/`)

### Program / Core (changes `vesting_guest` image ID)
- `vest/program/src/lib.rs`
- `vest/program/tests/events.rs`
- `vest/core/src/types.rs`
- `vest/core/tests/unit.rs`

### SDK, CLI, IDL & Docs
- `vest/sdk/Cargo.toml`
- `vest/sdk/src/backend.rs`
- `vest/sdk/src/client.rs`
- `vest/sdk/src/lez.rs`
- `vest/sdk/src/names.rs`
- `vest/sdk/tests/client.rs`
- `vest/cli/src/main.rs`
- `vest/cli/src/batch.rs`
- `vest/cli/src/render.rs`
- `vest/idl/vesting.json`
- `vest/docs/IDL.md`

### Miniapp (Rust core module + QML/JS)
- `vest/miniapp/module/core/src/lib.rs`
- `vest/miniapp/module/core/src/discover.rs`
- `vest/miniapp/module/core/src/names_backend.rs`
- `vest/miniapp/module/core/src/tests.rs`
- `vest/miniapp/module/core/src/tests_discover.rs`
- `vest/miniapp/qml/logic.mjs`
- `vest/miniapp/qml/Main.qml`
- `vest/miniapp/logic.test.mjs`

### Web Viewer
- `vest/web/viewer/logic.mjs`
- `vest/web/viewer/viewer.mjs`
- `vest/web/viewer/test/logic.test.mjs`

---

## What to Run to Verify & Deploy

Run all commands from inside `vest/`:

### 1. Formatting & Rust Unit/Integration Tests
```sh
cargo fmt --all -- --check

cargo test \
  -p vesting-core \
  -p vesting-sdk \
  -p vesting-cli \
  -p vesting-program \
  -p idl-check \
  -p vesting-module-core \
  -p logos-lns \
  -p logos-rpc \
  -p logos-accounts

cargo test -p vesting-sdk --features names,guard
```

### 2. Feature-Gated LEZ Build Checks
```sh
cargo check -p vesting-sdk --features lez
cargo check -p vesting-cli --features lez
cargo check -p vesting-module-core --features lez
```

### 3. Web Viewer & Miniapp JS/QML Hygiene Tests
```sh
node --test web/viewer/test/logic.test.mjs miniapp/logic.test.mjs
```

### 4. Program Guest Rebuild & On-Chain Upgrade (Required due to #4 and #13)
Because `vest/program/src/lib.rs` and `vest/core/src/types.rs` changed, rebuild the RISC Zero guest and upgrade the updatable testnet program `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN`:

```sh
# Reproducible guest build (or cargo build --release -p vesting-methods)
./deploy/repro-build.sh

# Inspect the new image ID and build the LEZ-enabled CLI
cargo build --release -p vesting-cli -p vesting-methods --features vesting-cli/lez
./target/release/vesting image-id

# Upgrade H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN on https://testnet.lez.logos.co
# using the upgrade authority wallet and the newly built vesting_guest ELF.
```
