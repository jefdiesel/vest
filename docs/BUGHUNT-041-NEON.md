# Vest on LEZ v0.4.1 — Bug Hunt Findings

Read-only review of `vest/` (`jefdiesel/vest`, branch `vest-041`) against LEZ v0.4.1, LNS v8 (`7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U`), Names Wallet 0.19.5 (`propose_call` / Provider SDK 1.0.0), and cross-component consistency across `core/`, `program/`, `sdk/`, `cli/`, `miniapp/`, and `web/viewer/`.

Ranked: **Money lost / misdirected / stuck** > **Blocked flow** > **Wrong screen / minor drift**.

---

## Tier 1 — Money Lost / Misdirected / Stuck

### 1. LNS `forward` is ignored by `sdk/src/names.rs` (and raced against Names Wallet in `Main.qml`), sending schedules to the wrong account

- **Where**:
  - `vest/sdk/src/names.rs:158-203` (`resolve`)
  - `vest/miniapp/qml/Main.qml:588-610` (`checkPayee`), `vest/miniapp/qml/Main.qml:618-621` (`doCreate`), `vest/miniapp/qml/Main.qml:529-536` (`doTransfer`)
  - `vest/miniapp/qml/logic.mjs:668-671` (`payeeAccount`), `vest/miniapp/qml/logic.mjs:678-684` (`payeePick`)
  - `vest/web/viewer/viewer.mjs:137` (`run`)
  - Disagrees with: `vest/miniapp/qml/NamesWalletSDK.mjs:517-526` (`wallet.resolve`), `vest/web/viewer/logos-sdk/lns.js:302-316` (`resolveUsing`).
- **What's wrong**:
  - LNS supports a one-hop `forward` text entry (`SPEC.md §7`), which `NamesWalletSDK.mjs:521` and `web/viewer/logos-sdk/lns.js:309-316` both follow.
  - `sdk/src/names.rs:179-203` decodes `NameRecord` and directly returns `profile.account` without ever checking `profile.text("forward")`.
  - In `Main.qml:596-609`, `checkPayee()` races `wallet.resolve(t)` (follows `forward`) against `call("resolve_name", [t])` (calls `sdk/src/names.rs`, ignores `forward`), and `payeePick` (`logic.mjs:680`) lets whichever returns `ok: true` first win. When `resolve_name` wins, `Logic.payeeAccount` returns `""` (`logic.mjs:670`, only accepts `via === "names"`), so `doCreate` sends the raw name to `create_call`, which resolves it again via `sdk/src/names.rs` without following `forward`.
  - `doTransfer` / `transfer_call` (`miniapp/module/core/src/lib.rs:1285`), `cancel_authority` / `milestone_authority` (`lib.rs:595-625`), the CLI (`cli/src/main.rs:116`), and the web viewer (`web/viewer/viewer.mjs:137`, calls `lns.resolveName` instead of `lns.resolveUsing`) all skip `forward` unconditionally.
  - Similarly, LNS v8 subnames (`a.b`) are rejected by `sdk/src/names.rs:170` (`is_valid_name` rejects `.`) and `web/viewer/logos-sdk/lns.js:45` despite both vendored SDKs implementing `subname_record_address`.
- **Triggering input**:
  - An LNS name `alice` whose record has `texts["forward"] = "bob"` and still retains an older `account` (or has `account: None`).
- **Effect**:
  - **Money misdirected / stuck**: If `alice` still has an old `account` alongside `forward = "bob"`, CLI `create`/`transfer`, miniapp `transfer_call`/authorities, and (non-deterministically whenever `resolve_name` beats `wallet.resolve`) miniapp `create_call` lock funds or transfer beneficiary rights to `alice`'s **old account** instead of `bob`.
  - **Blocked flow**: If `alice` has `account: None` and only `forward = "bob"`, `sdk/src/names.rs:198-200` fails with `NameError::NoOwner` ("publishes no account to pay").
- **Fix**:
  - In `vest/sdk/src/names.rs:158-203`, inspect `profile.text("forward")` (normalize + validate, reject self-forward) and follow one hop to the target record, matching `NamesWalletSDK.mjs:521` and `lns.js:309-316`.
  - In `vest/web/viewer/viewer.mjs:137`, call `lns.resolveUsing(client, lnsProgram, input)` instead of `lns.resolveName`.

---

### 2. Private-claim fee estimation (`LezBackend::fee_estimate`) and `Sponsor` float contradict LEZ v0.4.1 private-fee rules — wrong fee payer, false refusals, and false passes

- **Where**:
  - `vest/sdk/src/lez.rs:819-848` (`fee_estimate`, `DryRunReport::Private`)
  - `vest/sdk/src/lez.rs:877, 922-934` (`send_op`)
  - `vest/sdk/src/backend.rs:60-68` (`FeeEstimate::needed`)
  - `vest/cli/src/main.rs:557-568` (`Command::Claim --to-private`)
  - `vest/miniapp/module/core/src/lib.rs:976-987` (`Module::claim_private`)
  - `vest/program/src/lib.rs:23-28, 537-541` (`Sponsor` float draw)
- **What's wrong**:
  - On LEZ v0.4.1, a private transaction's fee must come from a pre-existing balance/note held **before** the transaction — it cannot be paid out of tokens/LEZ received by the claim itself (as `sdk/src/lez.rs:922-927` acknowledges). Therefore `send_op` sets `fee_payer = None` (`lez.rs:877`) and mentions `(caller, NATIVE_TOKEN_PROGRAM_ID)` (`lez.rs:929-934`) so `WalletCore` picks a pre-funded private account in the wallet or falls back to the public beneficiary `caller`.
  - However, `fee_estimate` (`lez.rs:819-847`) still implements the rc3 self-funding model:
    1. `let payer = target.unwrap_or(fee.payer);` (`lez.rs:822`) ignores the actual `fee.payer` chosen by `WalletCore` and inspects the destination `target`.
    2. `available: Some(held.saturating_add(brings))` (`lez.rs:844`) adds `*amount` (native) or `per_claim.min(float)` (token) even though LEZ v0.4.1 cannot spend `brings` to pay that transaction's fee.
    3. Hardcodes `payer: FeePayer::ClaimTarget` (`lez.rs:843`), so `FeeEstimate::needed()` (`backend.rs:66`) checks `self.fee` instead of `self.reserve.max(self.fee)` even when `fee.payer` is the public `caller`, and `cli/src/render.rs:44` tells the user the fee is `"paid by the private destination, from what the claim brings it"`.
  - Consequently, `Sponsor { deposit, per_claim }` in `program/src/lib.rs:537-541` cannot sponsor a zero-balance beneficiary's first private token claim on LEZ v0.4.1 (and `scripts/e2e.sh:66, 82, 137` masked this by funding `B` with `50_000_000` LEZ while also setting `amount` / `sponsor-per-claim` > fee).
  - **UNSURE (side note)**: For native private claims, `sdk/src/lez.rs:903-907` marks `(target, NATIVE_TOKEN_PROGRAM_ID)` with `.without_authorization()`. Because the upstream `wallet` crate source is not in `vest/`, it is `UNSURE` whether `WalletCore` (with `fee_payer = None`) can still select a pre-funded `target` as fee payer despite `.without_authorization()`, or skips `target` and charges `caller` / another private account.
- **Triggering input**:
  - *False refusal*: Beneficiary `B` holds `50_000_000` LEZ (ample for gas), fresh private destination `P` holds `0` LEZ, and `B` runs `vesting claim <id> --to-private <P>` on an unsponsored token schedule (`brings = 0`) or a small native claim (`claimable < fee`).
  - *False pass / wrong payer*: `B` has `0` LEZ (or has an unrelated funded private account `P_other` in the wallet), `P` has `0` LEZ, and `brings >= fee`.
- **Effect**:
  - **Blocked flow**: Valid private claims of unsponsored token schedules or small native amounts are refused by `cli/src/main.rs:562` and `miniapp/module/core/src/lib.rs:981` (`"the private destination could not pay the claim's fee; nothing was sent"`) even though `fee.payer` (`B`) can pay.
  - **Unexpected spend / privacy surprise / unusable sponsorship**: `WalletCore` silently charges `B` or an unrelated private account in the wallet while `summary` claims `P` pays from `brings`; creator `sponsor` deposits cannot fund a zero-balance claimant's first private claim and are sent as extra native LEZ to the alias after the fee is paid elsewhere.
- **Fix**:
  - In `sdk/src/lez.rs:819-847`, use `fee.payer` (not `target`) to look up `available` **without** adding `brings`, distinguish whether `fee.payer` is public (`FeePayer::Caller`, requiring `reserve.max(fee)`) vs private, and display the actual fee payer in `cli/src/render.rs:42-49`.
  - Allow specifying an explicit fee payer for private claims (or document that LEZ v0.4.1 requires pre-funded `caller` / private account) and update `Sponsor` documentation/behaviour accordingly.

---

### 3. Zone-ID verification gaps in Basecamp miniapp (`Main.qml` / `NamesWalletSDK.mjs`), CLI (`resolve_zone_id`), and `sdk/src/lez.rs`

- **Where**:
  - `vest/miniapp/qml/Main.qml:175` (`readNames`)
  - `vest/miniapp/qml/NamesWalletSDK.mjs:177-182, 361` (`zoneMatches`, `check`)
  - `vest/miniapp/qml/logic.mjs:641-643` (`zoneProblem`)
  - `vest/cli/src/main.rs:183` (`resolve_zone_id`)
  - `vest/sdk/src/lez.rs:314-329, 398-400, 1185-1195, 1206` (`verify_zone`, `wallet`, `wallet_cli`)
- **What's wrong**:
  - On LEZ v0.4.1, signatures bind to `zone_id` (`52a0e231...1bcb` on official testnet), while `channel_id` is `04040404...04`.
  - `Main.qml:175` calls `wallet.check({ chain: info && info.network ? info.network.chain_id : "" })` — passing only `channel_id`, never `zone_id`. If a user configures only `zone_id` (empty `chain_id`), `zoneMatches` returns `true` unconditionally (`NamesWalletSDK.mjs:180`); and if Names Wallet is on another v0.4.1 zone sharing channel `0404...04`, Vest treats it as matching. (`UNSURE` whether Names 0.19.5's `get_config().zone` exposes a `zone_id` field, because `vest/miniapp/lidl/names.lidl` is from Names 0.17.0 and `NamesWalletSDK.mjs` 1.0.0 only inspects `config.zone.channel`.)
  - `cli/src/main.rs:183` checks `cli.network.as_deref() == Some(profile.rpc.as_str())` without normalizing trailing slashes (unlike line 189), silently dropping `profile.zone_id` if one URL ends with `/` and the other does not.
  - `sdk/src/lez.rs:315, 1185` gates `verify_zone()` behind `#[cfg(feature = "guard")]`, but `sdk/Cargo.toml:10-14` does not enable `guard` in feature `lez`; any caller building `vesting-sdk` with `--features lez` alone gets a silent no-op `verify_zone()`. Also, `WalletConfigOverrides.zone_id` is `None` (`lez.rs:398, 1206`) when `self.zone_id` is `None`, leaving any stale `zone_id` in `wallet_config.json` active when switching networks on a shared wallet directory.
- **Triggering input**:
  - Miniapp: Names Wallet on another LEZ v0.4.1 zone with channel `0404...04`, or Vest Settings with `zone_id` pinned and `chain_id` blank.
  - CLI: `vesting --profile custom.json --network https://rpc.example --wallet ~/w ...` where `custom.json` has `"rpc": "https://rpc.example/"`.
  - SDK: `cargo build -p vesting-sdk --features lez` (without `guard`).
- **Effect**:
  - **Wrong-zone signing / blocked or wasted submissions**: Miniapp sends testnet program calls (`H4BEP7p...`) to a wallet on a different zone; CLI drops the profile's zone pin or signs against a stale `wallet_config.json` zone ID.
- **Fix**:
  - Check `wallet.config.zone.zone_id` (when present in Names 0.19.5) and/or `wallet.config.sequencer` against `info.network.zone_id` / `info.network.rpc` in `Main.qml` / `logic.mjs`.
  - Normalize `.trim_end_matches('/')` on both sides in `cli/src/main.rs:183`.
  - Query `getZoneId` via `SequencerClient` (or include `guard` in `lez`) so `verify_zone()` is always enforced under `--features lez`.

---

## Tier 2 — Blocked Flows

### 4. `program/src/lib.rs`: `Instruction::Claim` with `to_private: true` always reverts on token schedules (grants dropped across clock call)

- **Where**:
  - `vest/program/src/lib.rs:251-253, 326-338` (`on_instruction` -> `Instruction::Claim`)
  - `vest/program/src/lib.rs:426-434` (`Internal::AtClock`)
  - `vest/program/src/lib.rs:487` (`on_clock` -> `run_op(me, s, caller, op, now, &[])`)
  - `vest/program/src/lib.rs:526-536` (`run_op` -> `InitializeHolding`)
  - `vest/vendor/lez-programs-token/program/src/initialize_holding.rs:18-21` (`assert!(input.is_authorized())`)
- **What's wrong**:
  - LEZ v0.4.1 propagates authorization exclusively via explicit `grants`. `Instruction::ClaimAsOf` passes `grants_over(input, dest)` through `Internal::ClaimAsOf` (`program/src/lib.rs:353, 448`) into `run_op`, which attaches the grant to `token_core::Message::InitializeHolding` (`lib.rs:535`).
  - `Instruction::Claim` forwards `Internal::AtClock` without any grants (`lib.rs:331`), and `on_clock` calls `run_op(..., &[])` (`lib.rs:487`).
  - When `to_private == true` on `Asset::Token`, `run_op` always sends `InitializeHolding` with an empty grant set, and `initialize_holding` asserts `input.is_authorized()` **before** checking if the holding already exists (`initialize_holding.rs:18-22`).
- **Triggering input**:
  - Any caller following `idl/vesting.json` / `docs/IDL.md` that sends `Instruction::Claim { schedule, to, to_private: true, granularity }` on a token schedule (even if `to` already has a holding). Vest's own SDK avoided this only because `LezBackend` uses `ClaimAsOf`.
- **Effect**:
  - **Blocked flow** (and burned gas on public revert): `Instruction::Claim` with `to_private: true` on any token schedule unconditionally panics with `"holding account must authorize its initialization"`.
- **Fix**:
  - Reject `to_private: true` on `Instruction::Claim` (requiring `ClaimAsOf` for private claims, which also avoids clock-read proof expiry), and update `idl/vesting.json` and `docs/IDL.md` accordingly.

---

### 5. Basecamp miniapp hides the Settings tab whenever disconnected or failing to open the chain — users are locked out of fixing network settings

- **Where**:
  - `vest/miniapp/qml/Main.qml:46, 62, 123` (`connected`, `tab`, `menuShown`)
  - `vest/miniapp/qml/Main.qml:689, 844` (side and top navigation menus)
  - `vest/miniapp/qml/Main.qml:742-769` (`missing`/`none`/`unsupported`/`choose`/`otherZone` cards)
- **What's wrong**:
  - `readonly property bool menuShown: connected || tab === "settings"` (`Main.qml:123`), with default `tab: "claimable"` (`Main.qml:62`) and `connected: namesState === "connected" && chainOpen` (`Main.qml:46`).
  - Nowhere in `Main.qml` is there a button or link to switch to `tab = "settings"` when `menuShown` is `false`.
- **Triggering input**:
  - Opening Vest when Names Wallet is on another network (`otherZone`), or when `settings.json` holds an unreachable RPC, wrong zone/chain ID, or an rc3 `network_file` refused on upgrade (`miniapp/module/core/src/network.rs:100`), or before connecting a wallet.
- **Effect**:
  - **Blocked flow**: The user cannot reach Settings to change the RPC, network file, zone ID, or program ID without manually editing `settings.json` on disk.
- **Fix**:
  - Expose a Settings link in the header row (`Main.qml:727-739`) and on the `otherZone` / disconnected / error cards, or keep `Settings` visible in the menu regardless of `connected`.

---

### 6. `web/viewer/logic.mjs` rejects 64-char hex schedule codes (which Vest's own CLI and miniapp copy), `Public/…` prefixes, and `.lez` / `@` names, and misclassifies 32-char lowercase/digit base58 IDs

- **Where**:
  - `vest/web/viewer/logic.mjs:225-230` (`classifyInput`)
  - Disagrees with: `vest/cli/src/main.rs:347` (`vesting address` prints 64-char hex), `vest/miniapp/module/core/src/lib.rs:795` + `vest/miniapp/qml/Main.qml:989, 1052, 1246` ("Copy schedule code" copies 64-char hex, whereas create receipt at `Main.qml:1112` copies base58 from `names_backend.rs:249`), `vest/sdk/src/names.rs:121-141`, and `vest/web/viewer/logos-sdk/lns.js:35-44`.
- **What's wrong**:
  1. `classifyInput` rejects 64-char hex addresses, `Public/<base58>`, `alice.lez`, `@alice`, `lns:alice`, and uppercase names like `Alice`.
  2. The name regex (`/^(?!-)[a-z0-9-]{1,32}(?<!-)$/`) runs **before** `base58Decode(value)?.length === 32`, so any 32-char base58 account containing only lowercase/digits (e.g. `11111111111111111111111111111111`) is misclassified as an LNS name.
  3. Miniapp inconsistently copies base58 from the create receipt (`Main.qml:1112`) vs 64-char hex from schedule detail and managed schedules (`Main.qml:989, 1246`).
- **Triggering input**:
  - Pasting a schedule code copied from `Main.qml:989`/`1246` or `vesting address 0`, pasting `Public/<base58>` from Names Wallet, or typing `alice.lez` into `web/viewer/index.html`.
- **Effect**:
  - **Blocked flow**: The web viewer throws `"Enter an address or an LNS name."` on valid schedule codes produced by Vest's own CLI and miniapp.
- **Fix**:
  - In `web/viewer/logic.mjs:225-230`: strip optional `Public/` prefix; accept 64-char hex (converting to base58); check 32-byte base58 accounts **before** LNS names; normalize names via `lns.normalizeName` before `isValidName`.
  - In `miniapp/module/core/src/lib.rs:795` / `Main.qml:989, 1246`, copy base58 schedule codes consistently with the create receipt (`Main.qml:1112`).

---

### 7. `LezBackend::now()` returns `0` on RPC error — bypasses private-claim fee check and corrupts `Client` calls

- **Where**:
  - `vest/sdk/src/lez.rs:1295-1310` (`LezBackend::now`)
  - `vest/sdk/src/client.rs:73-93` (`pre_claim_summary`), `vest/sdk/src/client.rs:143, 155, 218, 261, 277, 290, 303`
  - `vest/cli/src/main.rs:557-568` (`Command::Claim --to-private`)
  - `vest/miniapp/module/core/src/lib.rs:976-987` (`claim_private`)
- **What's wrong**:
  - `LezBackend::now()` collapses any RPC or decode error to `0` (`.unwrap_or_default()`).
  - While `cli/src/main.rs:362`, `miniapp/module/core/src/lib.rs:769, 815`, and `names_backend.rs:161, 205, 278` check `if now == 0`, `sdk/src/client.rs` does not.
  - In `cli/src/main.rs:557-568`, `summary_of` calls `pre_claim_summary` which calls `backend.now()` a second time (`client.rs:73`). If that clock read transiently fails, `now == 0` falls back to `state.last_time`; when everything up to `last_time` was already claimed, `claimable_now == 0`, so `pre_claim_summary` skips `estimate_fee` and returns `fee: None, fee_covered: None`. Line 562 checks `summary.fee_covered == Some(false)` (false!), so the CLI skips the fee check and proceeds to prove and submit the private claim.
  - In direct `Client::claim_public` / `claim_private` calls, a failed `now()` submits `ClaimAsOf { as_of: state.last_time }` (claiming less than vested or failing with `NothingClaimable`).
- **Triggering input**:
  - A transient RPC error / 429 on the clock read inside `pre_claim_summary` or `Client::claim_*`.
- **Effect**:
  - **Blocked flow / bypassed guard**: Fee check silently skipped on private claims; `Client::claim_*` claims stale or zero amounts.
- **Fix**:
  - Make `Backend::now` return `Result<Timestamp, BackendError>` (or fail when `now == 0` on chain backends inside `Client`), and refuse to proceed when a fee-charging backend returns `fee_covered: None` for a non-zero claim.

---

### 8. `ClaimAsOf` sets `timestamp_window(as_of..)` with `as_of = max(clock, last_time)` — reverts and burns public gas if canonical clock steps backwards

- **Where**:
  - `vest/program/src/lib.rs:442-450` (`Internal::ClaimAsOf`)
  - `vest/core/src/ops.rs:183, 203` (`core::claim` sets `Event::Claimed { at: state.effective_time(t) }`)
  - `vest/sdk/src/lez.rs:879, 944-949` (`Instruction::ClaimAsOf { as_of: *at }`)
  - `vest/miniapp/module/core/src/names_backend.rs:164-174` (`Instruction::ClaimAsOf { as_of: at }`)
- **What's wrong**:
  - `vesting-core` stores `last_time` specifically because canonical block timestamps can step backwards (`core/src/types.rs:88-90`).
  - When `clock < schedule.last_time`, `core::claim` returns `Event::Claimed { at: schedule.last_time, .. }`. Both `LezBackend` and `NamesBackend` pass that `at` as `as_of` in `Instruction::ClaimAsOf`.
  - On chain, `program/src/lib.rs:450` attaches `.timestamp_window(as_of..)`, requiring `block.timestamp >= schedule.last_time`.
- **Triggering input**:
  - Clock jitter / backwards block timestamp where `current_block_ts < schedule.last_time`, while the beneficiary claims vested/cancelled/milestone tokens.
- **Effect**:
  - **Blocked flow + burned gas**: A public `ClaimAsOf` transaction reverts outside its timestamp window (burning the full gas limit on LEZ v0.4.1) instead of succeeding via the high-water mark.
- **Fix**:
  - Pass `as_of = now` (the chain's last block timestamp) instead of `event.at` (`max(now, last_time)`): `program/src/lib.rs:442` already runs `core::claim`, which applies `state.effective_time(as_of)` on chain, while `.timestamp_window(now..)` stays immediately valid.

---

### 9. Broken unit test `miniapp/module/core/src/tests.rs:84` after v0.4.1 testnet deploy

- **Where**:
  - `vest/miniapp/module/core/src/tests.rs:84` (`settings_persist_and_name_the_built_in_network`)
  - Disagrees with: `vest/miniapp/module/core/network/lez-testnet.json:9-12` and `vest/miniapp/module/core/src/network.rs:256-259`.
- **What's wrong**:
  - `tests.rs:84` still asserts `assert_eq!(settings["network"]["program"], Value::Null);`, whereas `lez-testnet.json` now sets `programs.vesting.id = "H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN"`.
- **Triggering input**:
  - Running `cargo test -p vesting-module-core` (`README.md:35`).
- **Effect**:
  - **Blocked test suite / CI**: Unit test fails immediately.
- **Fix**:
  - Update `tests.rs:84` to assert `settings["network"]["program"] == "H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN"`.

---

### 10. Unkeyed ID maps (`vesting-names-ids.json` / `vesting-lez-ids.json`) and `zone_id`-less `ScanState` leak dead schedules across network upgrades

- **Where**:
  - `vest/miniapp/module/core/src/lib.rs:461, 490` (`Module::open`)
  - `vest/miniapp/module/core/src/names_backend.rs:368-374` (`NamesBackend::list`)
  - `vest/miniapp/module/core/src/lib.rs:1368-1375` (`discover` `ScanState` match)
- **What's wrong**:
  - Unlike `discover` (which resets `vesting-discover.json` when `chain_id` or `program` changes), `NamesBackend` and `LezBackend` always open a single `vesting-names-ids.json` / `vesting-lez-ids.json`.
  - After upgrading from rc3 (`2kgxMAue...`) to v0.4.1 (`H4BEP7p...`) or switching networks in Settings, `list()` still queries `getAccountView` for every old-network schedule on every refresh and never prunes missing entries.
  - Also, `ScanState` (`discover.rs:64-70`, `lib.rs:1369`) keys on `(chain_id, program)` without `zone_id`.
- **Triggering input**:
  - Upgrading an existing Basecamp Vest install from rc3 to v0.4.1 (or switching networks in Settings) with previously saved schedules.
- **Effect**:
  - **Degraded / rate-limited flow**: Every `list()` wastes `N` RPC calls against the rate-limited testnet endpoint (`429` risk) for dead old-chain schedule IDs.
- **Fix**:
  - Key ID map files (or JSON maps) by `(zone_id, chain_id, program)` and include `zone_id` in `ScanState`'s cache key.

---

### 11. CLI / `LezBackend` allow private accounts as `creator` / authorities (producing unlandable 1 ms clock-read proofs), disagreeing with `miniapp`

- **Where**:
  - `vest/sdk/src/lez.rs:444-452, 704, 871` (`identity`, `send_create`, `send_op`)
  - `vest/cli/src/main.rs:445-459, 611, 636, 651, 670`
  - Contrast with: `vest/miniapp/module/core/src/lib.rs:553-559, 613-615, 1282-1284` (`PRIVATE_ROLE`).
- **What's wrong**:
  - `miniapp/module/core` refuses private accounts as `creator`, `beneficiary`, `cancel_authority`, `milestone_authority`, and `new_beneficiary` because those operations call `ReadTimestamp { granularity: 1 }` and must be public.
  - `cli/src/main.rs` and `sdk/src/lez.rs` do not reject private accounts in those roles; `LezBackend::identity` resolves them as private (`resolve_private_account`), turning `Create`/`Cancel`/`MakeIrrevocable`/`SignalMilestone`/`TransferBeneficiary` into a multi-minute privacy-preserving proof whose 1 ms clock state is guaranteed to be stale before inclusion.
- **Triggering input**:
  - Passing a wallet private account to CLI `create --creator/--beneficiary/--cancel-authority/--milestone-authority` or `transfer`.
- **Effect**:
  - **Blocked flow / wasted proving time**: Transactions fail to land (or lock beneficiary rights to a private account that cannot easily sign clock-reading ops).
- **Fix**:
  - Refuse private accounts in schedule roles in `LezBackend` (or CLI) before proving/sending, matching `miniapp/module/core/src/lib.rs:114`.

---

## Tier 3 — Wrong Screen / Display / Minor Discrepancies

### 12. Web viewer shows amounts $10^9\times$ too large (raw base units as `"LEZ"`), mislabels token schedules as `"LEZ"`, and displays `vestedAtCancel` as `"still claimable"`

- **Where**:
  - `vest/web/viewer/logic.mjs:203, 205-221` (`amountText`, `describeSchedule`)
  - Disagrees with: `vest/miniapp/module/core/src/display.rs:9-62`.
- **What's wrong**:
  1. `amountText(value)` prints `${grouped(value)} LEZ` on raw `u128` base units without applying LEZ's 9 decimals (`1_000_000_000` displays as `"1,000,000,000 LEZ"` instead of `"1 LEZ"`).
  2. Token schedules (`schedule.token !== "00..00"`) are also labelled `"LEZ"` instead of `"units"`.
  3. Line 216 prints `(${amountText(schedule.cancelled.vestedAtCancel)} still claimable)` instead of `claimableAt(schedule, now)` (`vestedAtCancel - claimed`).
- **Triggering input**:
  - Opening any schedule created in Basecamp/miniapp, any token schedule, or any cancelled schedule where part or all of `vestedAtCancel` has already been claimed.
- **Effect**:
  - **Wrong screen**: Amounts inflated by $10^9$, wrong unit on token schedules, and cancelled schedules falsely showing already-claimed tokens as `"still claimable"`.
- **Fix**:
  - Format native LEZ (`token === "00".repeat(32)`) with 9 decimals via exact `BigInt` division (matching `display.rs:32-53`) and non-native tokens as `"… units"`; replace `schedule.cancelled.vestedAtCancel` with `claimableAt(schedule, now)` at `logic.mjs:216`.

---

### 13. `Schedule::next_unlock_after` (core) and `nextUnlock` (web viewer) return `now + 1 ms` whenever anything is already claimable; web viewer also ignores `lastTime` and `claimed >= total`

- **Where**:
  - `vest/core/src/types.rs:171-207` (`Schedule::next_unlock_after`)
  - `vest/web/viewer/logic.mjs:171-194` (`nextUnlock`)
  - Surfaces in: `vest/cli/src/render.rs:76-83`, `vest/miniapp/module/core/src/wire.rs:152`, `vest/miniapp/module/core/src/discover.rs:287` (`incoming_row`).
- **What's wrong**:
  - `core/src/types.rs:200` binary-searches `[t + 1, end]` for `self.claimable_at(mid) > 0` rather than `self.claimable_at(mid) > self.claimable_at(t)` (when claimable actually *grows*, as `core/src/ops.rs:143` and `wire.rs:150` specify). Whenever `claimable_at(t) > 0` and `t < end`, `claimable_at(t + 1) > 0` is already true, so it always returns `Some(t + 1)`.
  - `web/viewer/logic.mjs:182-193` repeats that bug and additionally omits `schedule.lastTime` and `schedule.claimed >= schedule.total`, so when `now < lastTime` after the cliff or after full claim it displays a past cliff or `"unlocking evenly"` for a fully claimed schedule.
- **Triggering input**:
  - Inspecting any active linear/cliff-linear schedule with `claimable > 0` and `now < end` (e.g., `total = 10` over 10 days at day 5, where the next token actually unlocks 24 hours later).
- **Effect**:
  - **Wrong screen**: CLI prints `"next unlock in 0 seconds (...)"`, `incoming()` returns `next_unlock_ms = now + 1`, and web viewer prints `"unlocking evenly at <now + 1ms>"`.
- **Fix**:
  - Compare `self.claimable_at(mid) > current_claimable` in `core/src/types.rs:200` (returning `None` if `self.vested_at(end) <= self.vested_at(t)`), and mirror the `lastTime` / `claimed >= total` / `> current_claimable` checks in `web/viewer/logic.mjs:182-193`.

---

### 14. Miniapp `Main.qml:570` shows `"choose Public…xxxx"` instead of LNS name / address prefix, and `createSummary` drops the resolved address (`beneficiary_base58` never returned)

- **Where**:
  - `vest/miniapp/qml/Main.qml:570` (`namesWrite`)
  - `vest/miniapp/qml/logic.mjs:46-49, 424-434` (`short`, `nameOf`, `labelled`)
  - `vest/miniapp/module/core/src/names_backend.rs:248, 332` (`"caller": format!("Public/{}", base58(&caller))`)
  - `vest/miniapp/qml/logic.mjs:846-851` (`createSummary`)
  - `vest/miniapp/module/core/src/lib.rs:1178-1208` (`create_call`)
- **What's wrong**:
  1. `Main.qml:570` calls `Logic.labelled(r.caller, root.names)` where `r.caller` is `"Public/<base58>"`. `nameOf` looks up 64-char lowercase hex keys in `root.names` (always misses), and `short("Public/2BhKj...fGrD")` slices `substr(0, 6) + "…" + substr(-4)` -> **`"Public…fGrD"`**, hiding both the LNS name and the start of the address.
  2. `Logic.createSummary(built, typed)` (`logic.mjs:850`) checks `built.beneficiary_base58`, which `create_call` (`lib.rs:1201-1207`, `names_backend.rs:243-251`) never includes. When creating a schedule for an LNS name, the summary sent to Names Wallet drops the resolved destination address.
- **Triggering input**:
  - Any create, cancel, make-irrevocable, signal-milestone, or transfer in the Basecamp miniapp (1); creating a schedule to an LNS name in the miniapp (2).
- **Effect**:
  - **Wrong screen**: Users with multiple Names Wallet accounts are told `"choose Public…fGrD"` (no name, no address prefix), and the Names Wallet create approval sheet omits the resolved beneficiary address.
- **Fix**:
  - Strip `"Public/"` (or return `caller_hex` alongside `caller`) before calling `Logic.labelled` in `Main.qml:570`.
  - Add `"beneficiary_base58": b58(&beneficiary)` to `create_call`'s JSON response in `miniapp/module/core/src/lib.rs:1201`.

---

### 15. Smaller UI / helper / stale-rc3 discrepancies

- **`vest/miniapp/qml/logic.mjs:276` (`vested`)**: Checks `typeof s.vestedAtCancel === "string"`, whereas `miniapp/module/core/src/wire.rs:145` emits snake_case `"vested_at_cancel"`, and `vested` also ignores `s.last_time` (not currently visible in `Main.qml` only because `Main.qml` renders `wire.rs`'s precomputed `*_display` strings). **Fix**: Read `s.vested_at_cancel ?? s.vestedAtCancel` and apply `max(t, s.last_time || 0)`.
- **`vest/miniapp/qml/logic.mjs:581` (`confirmText`)**: Says `"The locked amount … goes back to you."` on cancel even when `cancel_authority != creator` (`!s.mine.creator`), whereas `program/src/lib.rs:558` always refunds `creator`. **Fix**: Say `"goes back to the creator"` when `!s.mine.creator`.
- **`vest/miniapp/qml/Main.qml:137` (`payAt`)**: Omits `approving: writeRequest !== null`, even though `logic.mjs:792` checks `if (s.approving) return 2` (so the guide step doesn't advance to step 3 while approving a create). **Fix**: Pass `approving: writeRequest !== null`.
- **`vest/miniapp/module/core/src/lib.rs:1275` (`signal_call`)**: Names Wallet summary shows 0-based `"Signal milestone {index}"` while `Main.qml:1270, 678` show 1-based `"Unlock milestone 1"`. **Fix**: Use `index + 1` in the summary text.
- **`vest/sdk/src/lez.rs:953-960` (`send_op` for `Event::Cancelled`)**: Mentions `Self::identity(&wallet, creator)` without `.without_signing()` (unlike line 991), causing `creator` to sign unnecessarily if a separate `cancel_authority`'s wallet also contains `creator`. **Fix**: Add `.without_signing()` when `creator != caller`.
- **`vest/web/viewer/logos-sdk/accounts.js:74-77` (`builtinProgram`)**: Exported helper still computes rc3's `sha256('/LEE-BuiltinProgram/v1/AccountId' || name)` instead of v0.4.1's system-program PDA `PDA([0xFD; 32], sha256("/LEE/SystemUpgrader/v1/Name" || name))` (unused by `viewer.mjs`, which imports `CLOCK_PROGRAM` directly). **Fix**: Update `builtinProgram` or add `systemProgram` using the v0.4.1 derivation.
- **Stale rc3 profile & docs**: `vest/miniapp/module/core/network/rc3-demo.json` (with rc3 IDs `2kgxMAue...`, `FCvRhHFs...`, `6Yxj5k8A...`) remains checked in alongside `lez-testnet.json`, and `vest/README.md:238`, `vest/docs/IDL.md:18`, `vest/miniapp/README.md:56-60`, and `vest/docs/BASECAMP-TEST.md:7` still reference rc3 IDs.

---

## Checked & Clean (Verified Against LEZ v0.4.1)

- **v0.4.1 IDs in active network profiles & code**: `networks/lez-testnet.json`, `miniapp/module/core/network/lez-testnet.json`, and `web/viewer/network.json` all pin the v0.4.1 testnet (`H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN`, token `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD`, LNS v8 `7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U`, zone `52a0e231...1bcb`). Clock actor IDs match v0.4.1 (`7timEoFDdtDAjQdKWNB5GFAHBAtZy6j1hfu6UKvjoki2` / `4BdcjoXkq786TMWcBGGHqcxeLYMZmn17rL4eM9ZyRWNT`) in `program`, `sdk/src/lez.rs`, `miniapp/module/core/src/names_backend.rs`, and `web/viewer/logos-sdk/accounts.js`.
- **Core vesting math & state transitions**: `core/src/math.rs::mul_div_floor` is exact 192-bit floor division without overflow for `b <= c`; cliff lump, milestone bitmap idempotency, cancel refund (`total - vested_at_cancel`), post-cancel claims up to `vested_at_cancel`, and double-claim prevention are sound in `core/src/ops.rs` and `program/src/lib.rs`.
- **1-minute time windows on 60 s blocks**: Vest's `Create`/`Cancel`/`MakeIrrevocable`/`SignalMilestone`/`TransferBeneficiary` read the on-chain clock actor directly (`ReadTimestamp { granularity: 1 }`), and `ClaimAsOf` uses an open-ended `.timestamp_window(as_of..)` with no 1-minute upper bound (only Finding #8 applies when `clock < last_time`). `sdk/src/time_window.rs` is currently unused helper code.
- **Names Wallet 0.19.5 `propose_call` shapes**: `claim_call`, `create_call`, `cancel_call`, `irrevocable_call`, `signal_call`, and `transfer_call` in `miniapp/module/core/src/names_backend.rs` stay within `propose_call`'s limits (<= 16 accounts, <= 2,048-byte instruction, <= 280-char summary) and send the v0.4.1 clock entry.
