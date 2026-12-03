# Porting Vest to LEZ v0.4.1 (Official Testnet) — Summary of Changes

Target network and versions applied across `vest/`:

- **Official LEZ testnet RPC:** `https://testnet.lez.logos.co`
- **LEZ version:** `v0.4.1` (`tag = "v0.4.1"`, commit `347821138182b9daf09b5a8472ef003d959f51b2` in `https://github.com/logos-blockchain/logos-execution-zone.git`)
- **Pinned Zone ID:** `52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb`
- **Pinned Channel ID:** `0404040404040404040404040404040404040404040404040404040404040404`
- **RISC Zero:** `risc0-zkvm = "3.1.0"`, `risc0-build = "3.0.7"`, `risc0-binfmt = "3.0.6"` (matching `ref/names-041-Cargo.toml`, with the three `[patch.crates-io]` patches: `keccak`, `curve25519-dalek`, `crypto-bigint`)
- **LNS registry (v8):** `7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U` (`lez_nft` v3: `7vU4ESwYdZC7TjBV6gmyP9TfLZHYm9qRLce5JcfRx3po`)
- **Vesting / Token program IDs on v0.4.1:** intentionally left empty (`""` / `None`) — neither program is deployed on v0.4.1 yet.

---

## 1. Files Created and Modified

### Network Profiles (Item 2)
- **`vest/networks/lez-versions.json`** *(created)*: Copied from `ref/lez-versions.json`; maps LEZ release line `0.4.1` to commit `347821138182b9daf09b5a8472ef003d959f51b2` and RISC Zero `3.1.0` / `r0.1.97.0`.
- **`vest/networks/lez-testnet.json`** *(created)*: Default official v0.4.1 testnet profile (`rpc`, `channel_id`, `zone_id`, LNS v8 `programs.registry`, `programs.nft`, empty `programs.vesting` and `programs.token`).
- **`vest/networks/index.json`** *(created)*: Network profile index naming `lez-testnet` as `"default"`.
- **`vest/miniapp/module/core/network/lez-testnet.json`** *(created)*: Self-contained copy of the v0.4.1 testnet profile embedded as `BUILT_IN` by `vesting-module-core` (for standalone Basecamp Nix builds). `vest/miniapp/module/core/network/rc3-demo.json` is kept untouched as a non-default profile.
- **`vest/web/viewer/network.json`** *(created)*: Network profile loaded at runtime by `web/viewer/index.html`.

### LEZ v0.4.1 & RISC Zero 3.1.0 Dependencies, Build & CI (Item 1)
- **`vest/Cargo.toml`**: Added `curve25519-dalek` (`rev = "385adda1fa3b66d9aaa8b8fcc99ddc324d33ba32"`) and `crypto-bigint` (`rev = "3ab63a6f1048833f7047d5a50532e4a4cc789384"`) to `[patch.crates-io]` alongside existing `keccak`, matching `ref/names-041-Cargo.toml`.
- **`vest/program/Cargo.toml`**: Bumped `lee_core` (deps + dev-deps) to `tag = "v0.4.1"` and `risc0-zkvm` to `"3.1.0"`.
- **`vest/sdk/Cargo.toml`**: Bumped `lee_core`, `lee`, `common`, `wallet`, `sequencer_service_rpc` to `tag = "v0.4.1"`; bumped `risc0-zkvm = "3.1.0"` and `risc0-binfmt = "3.0.6"`; removed the six rc3 exact internal `risc0-*` pins (`risc0-circuit-keccak`, `risc0-circuit-recursion`, `risc0-circuit-rv32im`, `risc0-groth16`, `risc0-zkp`, `risc0-core`) from dependencies and the `lez` feature.
- **`vest/methods/Cargo.toml`**: Bumped `risc0-build` to `"3.0.7"`.
- **`vest/methods/vesting_guest/Cargo.toml`**: Bumped `lee_core` to `tag = "v0.4.1"` and `risc0-zkvm` to `"3.1.0"`.
- **`vest/methods/token_guest/Cargo.toml`**: Bumped `lee_core` to `tag = "v0.4.1"` and `risc0-zkvm` to `"3.1.0"`.
- **`vest/e2e/Cargo.toml`**: Bumped `lee_core`, `sequencer_service`, `sequencer_storage_actor`, `common` to `tag = "v0.4.1"`.
- **`vest/idl-check/Cargo.toml`**: Bumped `lee_core` to `tag = "v0.4.1"`.
- **`vest/miniapp/module/core/Cargo.toml`**: Bumped `lee_core` and `common` to `tag = "v0.4.1"`.
- **`vest/miniapp/module/rust-lib/Cargo.toml`**: Added the three LEZ v0.4.1 `[patch.crates-io]` entries (`keccak`, `curve25519-dalek`, `crypto-bigint`) to the standalone Basecamp module workspace.
- **`vest/vendor/logos-sdk/accounts/Cargo.toml`**: Bumped `lee_core` to `tag = "v0.4.1"`.
- **`vest/.github/workflows/e2e.yml`**: Updated `LEZ_TAG: v0.4.1`, `LEZ_COMMIT: "34782113"`, and `rzup install cargo-risczero 3.1.0`.
- **`vest/miniapp/module/flake.nix`**: Updated `lezSrc.rev` to `347821138182b9daf09b5a8472ef003d959f51b2` (`v0.4.1`) and renamed `lez-rc3-artifacts` to `lez-v041-artifacts`.
- **`vest/miniapp/module/stage.sh`**: Added `networks` to the staged directories list so `vesting-sdk` `include_str!("../../networks/...")` works in staged Basecamp builds.
- **`vest/program/src/lib.rs`** & **`vest/idl/vesting.json`**: Updated documentation strings from LEZ 0.4 rc3 to LEZ v0.4.1.

### Zone-Bound Signing, Account-ID Derivation & Wallet CLI Flags (Items 2, 3, 5)
- **`vest/vendor/logos-sdk/accounts/src/lib.rs`**: Added `account_id_for_initial_key` implementing the LEZ v0.4.1 `AccountId::for_initial_key` derivation (`SHA256("/LEE/v0.3/AccountId/Public/\0\0\0\0\0" || SHA256("/LEE/v0.3/AccountId/Public/Schn/" || key))`), accepting either 32-byte Schnorr keys or 33-byte `InitialKey::Schnorr` (`0x00 || key`), with unit test.
- **`vest/sdk/src/network.rs`** *(created)*: Added `NetworkProfile` loader supporting both `ref/lez-testnet.json` (`lez_version`, `channel_id`, `zone_id`, string-or-object `programs`) and `names-network/1`/`2` profiles; embeds `networks/lez-testnet.json` and `networks/lez-versions.json`; provides `parse_hex32`, `fetch_channel_id`, and `fetch_zone_id` (`getZoneId`), with unit tests.
- **`vest/sdk/src/time_window.rs`** *(created)*: Added public-call time-window helpers for 60 s testnet blocks (`PUBLIC_TIME_WINDOW_MS = 60_000`, `PUBLIC_CLAIM_OFFSET_MS = 30_000`, `LATE_BLOCK_AGE_MS = 40_000`, `public_claim_time`, `block_is_late`, `wait_for_fresh_block_with`, `wait_for_fresh_block`) with unit tests. Note: Vest's own `ClaimAsOf` instruction uses an open-ended lower-bound `timestamp_window(as_of..)` (`program/src/lib.rs:452`) and its other instructions read the on-chain clock actor directly rather than claiming a 1-minute window, so `ClaimAsOf` keeps `as_of = chain_now` while `time_window` provides the reusable +30 s / ≥40 s wait primitive for any 1-minute-window public call.
- **`vest/sdk/src/lib.rs`**: Exported `pub mod network` (under `#[cfg(feature = "names")]`) and `pub mod time_window`.
- **`vest/sdk/src/lez.rs`**:
  - Added `fetch_zone_id(rpc_url)` calling `getZoneId`.
  - Added `zone_id: Option<[u8; 32]>` to `LezBackend`, `set_zone_id`, and `verify_zone()` (checked before `send()` and `deploy()`).
  - Populated `zone_id: self.zone_id.map(Into::into)` and `seq_tx_poll_max_blocks: Some(60)` in `WalletConfigOverrides` inside both `LezBackend::wallet()` and `wallet_cli()` (per `ref/review.md:59,61,248,298`).
- **`vest/cli/src/args.rs`** & **`vest/cli/src/main.rs`**: Added `--profile <PATH>` and `--zone-id <HEX>` flags; automatically pins the official testnet `zone_id` when `--network` targets `https://testnet.lez.logos.co` (or loads it from `--profile`); forwards `zone_id` into `LezBackend::set_zone_id` and `wallet_cli`.
- **`vest/e2e/tests/chain.rs`**: Removed `config["cross_zone"] = Value::Null` (now `obj.remove("cross_zone")`, since LEZ v0.4.0+ removed `cross_zone` from sequencer config) and updated comments to v0.4.1.
- **`vest/scripts/e2e.sh`**: Updated wallet CLI invocations to v0.4.1 flags (`--private-key` → `--secret`, `--to-pk` → `--to-initial-key`), parsed the 66-hex initial key (`grep -oE '[0-9a-fA-F]{66}' | head -1`) for funding unseen accounts, and updated comments to v0.4.1.
- **`vest/scripts/lez-test-key.sh`**: Updated `COMMIT` to `347821138182b9daf09b5a8472ef003d959f51b2`.

### Vendored `logos-lns` Upgrade to LNS v8 Reads (Item 4)
- **`vest/vendor/logos-sdk/lns/src/lib.rs`**:
  - Added v7/v8 tiered slot derivation (`PRICE_TIERS`, `PRICE_TIER_5`, `PRICE_TIER_6_7`, `PRICE_TIER_8_PLUS`, `price_tier_for_len`, `tiered_id` with domain `logos-names/v7/tier/`, `slot_id`, `tiered_record_address`, `subname_record_address`).
  - Added `SubnameSale` and `Listing` structs and extended `NameRecord` and `decode_record` to decode LNS v8 records (`price_tier`, `generation`, `subname_sale`, `nft_token_id`, `nft_shielded`, `listing`, `listing_nonce`, `site_listed`) alongside v1–v7 compatibility.
  - Updated `resolve` to query `tiered_record_address(lns, &name, &derived.id)`.
  - Fixed `open_profile` to decode the Borsh `ProfileWire` directly without stripping trailing `0x00` bytes (which would corrupt profiles ending in `0x00`, such as an empty `texts` map or `None` fields) and surfaced `Profile.account: Option<[u8; 32]>`.
  - Updated `is_valid_name` to reject `--` (reserved for subname gateway encoding in LNS v8) and `normalize_name` to strip `lns://` as well as `lns:`.
  - Updated existing tests and added tests for tiered slot IDs, v8 `NameRecord` decoding (with/without `SubnameSale`, `Listing`, `site_listed`), and `--` rejection.
- **`vest/sdk/src/names.rs`**: Updated `resolve` to query `logos_lns::tiered_record_address` and updated `mock_record_answer` and unit tests to encode LNS v8 records.

### Basecamp Mini-App (`miniapp/`) Profile Migration (Items 2, 3, 6)
- **`vest/miniapp/module/core/src/network.rs`**:
  - Switched `BUILT_IN` from `../network/rc3-demo.json` to `../network/lez-testnet.json`.
  - Updated `WIRES` from `&["rc3"]` to `&["0.4.1"]` so rc3 network files are refused by v0.4.1 builds.
  - Added `zone_id` and `lez_version` to `Network`; updated `parse()` to accept both `lez-testnet.json` (`lez_version`, `channel_id`, `zone_id`, string/object `programs.{vesting,token,registry,lns_registry}`) and `names-network/1`/`2`.
  - Added `zone_id(&RpcClient)` calling `getZoneId` and updated unit tests to assert official v0.4.1 testnet values (`program == None`, LNS v8 registry `7UDc3BkL...TB3U`, pinned channel/zone).
- **`vest/miniapp/module/core/src/lib.rs`**:
  - Added `zone_id: String` to `Settings`; cleared `net.zone_id` on `rpc` override and applied `zone_id` override in `effective_network()`.
  - Updated `check_chain()` and `discover()` to verify `getZoneId` whenever `net.zone_id` is pinned (and `getChannelId` when `net.chain_id` is pinned).
  - Passed `net.zone_id` into `LezBackend::set_zone_id(...)` in `open()` (`#[cfg(feature = "lez")]`).
  - Exposed `zone_id` and `lez_version` in `settings()` JSON output.
- **`vest/miniapp/module/core/src/tests.rs`**: Updated `settings_persist_and_name_the_built_in_network` for `lez-testnet`, extended `a_network_file_and_overrides` for `zone_id`, and passed an explicit test `"program"` in `names_module()` (since the built-in v0.4.1 profile has `program: None`).
- **`vest/miniapp/qml/logic.mjs`**: Replaced hard-coded `"bridge test network"` in `OTHER_ZONE` with `"Vest's network"`, added `otherZoneMessage(networkName)`, and wired `zoneProblem(config, chainId, networkName)` to use the active profile's name. (`NamesWalletSDK.mjs` and `NamesWallet.qml` were intentionally left untouched so their SHA-256 checks in `miniapp/logic.test.mjs` remain valid.)
- **`vest/miniapp/qml/Main.qml`**: Wired `namesProblem` and the wrong-zone card heading to `root.networkName` (no hard-coded `"bridge test network"`), added `LEZ` and `Zone` `FactRow`s plus a `Zone id` override field (`zoneField`) in Settings, wired into `fillSettings()` and `saveNetwork()`.
- **`vest/miniapp/logic.test.mjs`**: Updated the `zone check` assertion for the profile-driven wording.
- **`vest/miniapp/tools/render.py`**: Loaded `SETTINGS["network"]` from `miniapp/module/core/network/lez-testnet.json` instead of hard-coded rc3 constants.

### Static Web Viewer (`web/viewer/`) Profile, LNS v8 & Account-ID Migration (Items 2, 3, 4, 6)
- **`vest/web/viewer/index.html`**: Removed hard-coded `https://lez.nameswallet.app/` and rc3 program ID `2kgxMAue...`; loads `./network.json` via `loadProfile()` on startup to populate `#rpc`, `#program`, profile note, LNS registry, and pinned `zone_id`/`channel_id`.
- **`vest/web/viewer/viewer.mjs`**: Exported `loadProfile()`, accepted `lnsProgram`, `zoneId`, and `channelId` from the profile (instead of hard-coded `labels.LNS_PROGRAM`), added `verifyChain()` (`getChannelId` + `getZoneId`) before chain reads, and added clear errors when `program` or `lnsProgram` is empty.
- **`vest/web/viewer/logic.mjs`**: Removed hard-coded rc3 `DEFAULT_PROGRAM`; updated `classifyInput()` to reject `--` and leading/trailing hyphens matching LNS v8.
- **`vest/web/viewer/test/logic.test.mjs`**: Replaced `DEFAULT_PROGRAM` import with a local test vector constant for `scheduleAddress` and added a test asserting `web/viewer/network.json` matches the v0.4.1 testnet profile.
- **`vest/web/viewer/logos-sdk/accounts.js`**: Removed hard-coded rc3 `REGISTRY_PROGRAM`; added `SCHNORR_ID_PREFIX` and `accountOfInitialKey` (aliased by `accountOfKey`) implementing LEZ v0.4.1 `for_initial_key`.
- **`vest/web/viewer/logos-sdk/labels.js`**: Removed hard-coded rc3 `REGISTRY_PROGRAM` (`7sGWX1JT...`) and rc3 `LNS_PROGRAM` (`6Yxj5k8A...`), leaving only built-in LEZ programs.
- **`vest/web/viewer/logos-sdk/lns.js`**: Upgraded to LNS v8 reads (`priceTierForLen`, `tieredId`, `slotId`, `tieredRecordAddress`, `tieredPageAddress`, `subnameRecordAddress`, v8 `decodeNameRecord`, `resolveName`/`resolvePage`/`reverseLookup` using tiered slot IDs, `--` rejection, `lns://` stripping); removed hard-coded rc3 `DEED_NFT_PROGRAM` (now passed via `readDeed(client, deed, nftProgram)`).
- **`vest/web/viewer/logos-sdk/clock.js`**: Updated header comment to `LEZ v0.4.1 clock_core`.

---

## 2. What Must Be Regenerated / Rebuilt

1. **Cargo lockfiles** (not hand-edited):
   - `vest/Cargo.lock`: run `cargo update` / `cargo check --workspace --all-features` (and `cargo check -p vesting-methods` with RISC Zero 3.1.0 installed).
   - `vest/miniapp/module/rust-lib/Cargo.lock`: regenerate after running `vest/miniapp/module/stage.sh` against the updated workspace and LEZ v0.4.1.
2. **RISC Zero guest binaries & image IDs**:
   - Install RISC Zero **3.1.0** (`rzup install cargo-risczero 3.1.0`, `r0.1.97.0` toolchain per `networks/lez-versions.json`).
   - Rebuild `vesting-methods` (`vesting_guest` and `token_guest`) to produce fresh v0.4.1 / risc0 3.1.0 guest ELFs and new image IDs.
3. **Program deployment & profile population**:
   - Deploy the rebuilt `vesting` program (and `token` program if needed) to `https://testnet.lez.logos.co`.
   - Record the deployed base58 program ID(s) (and `floor_block` if desired) in:
     - `vest/networks/lez-testnet.json`
     - `vest/miniapp/module/core/network/lez-testnet.json`
     - `vest/web/viewer/network.json`
4. **IDL check & Basecamp `.lgx` packages**:
   - Run `cargo test -p vesting-idl-check` to verify `vest/idl/vesting.json` still matches `vesting-program` under v0.4.1 `lee_core`.
   - Re-stage and rebuild the Basecamp module & UI packages (`vest/miniapp/module/stage.sh` + `nix build`).
5. **Captured chain fixtures for `discover` tests** (if `common::block::Block` wire layout changed in v0.4.1):
   - `vest/miniapp/module/core/fixtures/getBlockRange-*.json`, `getAccountView-*.json`, and `getChannelId.json` were captured from rc3 (`2026-11-21`). If `common::block::Block` serialization changed between rc3 and v0.4.1, `miniapp/module/core/src/tests_discover.rs` will fail to decode them and fresh v0.4.1 fixtures will need to be captured.

---

## 3. What Could Not Be Verified Without Compiling / Running Tests

Because no shell commands or builds were run in this job, the following must be checked on the first compile/test pass:

1. **`wallet` v0.4.1 Rust API surface (`vest/sdk/src/lez.rs`)**:
   - Exact field type of `WalletConfigOverrides.zone_id` (wired as `self.zone_id.map(Into::into)` assuming `Option<ZoneId>` or `Option<[u8; 32]>`; if v0.4.1 expects `Option<String>` hex or another wrapper, adjust the conversion).
   - Exact field name/type of `WalletConfigOverrides.seq_tx_poll_max_blocks` (`Some(60)` per `ref/review.md:298`).
   - Any signature changes in `WalletCore` (`get_account_public_signing_key`, `create_new_account_public`, `send_tx_with_pre_check`, `KeyChain::public_account_ids`, `follow_transaction`), `ProgramLoader::deploy`, or `program_loader_core::MAX_SEGMENT_DATA_LEN` between rc3 and v0.4.1.
2. **`token_core` / `token_program` revision (`lez-programs`)**:
   - `vest/program/Cargo.toml`, `vest/sdk/Cargo.toml`, and `vest/methods/token_guest/Cargo.toml` still pin `https://github.com/logos-blockchain/lez-programs.git` at `rev = "cad71fc67d75ec9f6a07fc908f687678de7f7ed6"` (an rc3-era commit, because no v0.4.1 `lez-programs` commit was provided in `JOB.md` or `ref/`). If that rev depends on an older `lee_core`, it must be updated to a v0.4.1-compatible `lez-programs` rev/tag.
3. **Vendored `clock` module in `vest/program/src/lib.rs`**:
   - `program/src/lib.rs` vendors `CLOCK_PROGRAM_ACCOUNT_ID`, `clock_account_id()`, and `ClockAccountData` directly rather than depending on `clock_core`. Verify on v0.4.1 that neither the built-in clock IDs nor `ClockAccountData` changed (also checked by `miniapp/module/core/src/tests.rs::the_clock_entry_names_the_rc3_clock`).
4. **Borsh encoding of `InitialKey::Schnorr` (`account_id_for_initial_key` / `accountOfInitialKey`)**:
   - Verified prefix constants (`/LEE/v0.3/AccountId/Public/` and `/LEE/v0.3/AccountId/Public/Schn/`) from `ref/review.md:57` and `vendor/logos-sdk/accounts`. Confirm on v0.4.1 that `InitialKey::Schnorr` uses discriminant byte `0x00` and that `AccountId::for_initial_key` hashes the 32-byte key directly under the `Schn/` prefix.
5. **E2E harness & scripts**:
   - `vest/e2e/tests/chain.rs`: verify whether `sequencer_service setup --funding-public-key` in v0.4.1 expects a 33-byte (66-hex) initial key or 32-byte (64-hex) key, and whether `sequencer_storage_actor` / `sequencer_service` types changed.
   - `vest/scripts/e2e.sh`: verify the exact stdout format of `wallet account new public` in v0.4.1 so the 66-hex initial-key grep extracts the right value.
   - `vest/scripts/lez-test-key.sh`: verify that `PRIVATE_KEY_PUB_ACC_A` in `integration_tests/src/lib.rs` at `347821138182b9daf09b5a8472ef003d959f51b2` still matches `WANT` sha256.
6. **Nix module build (`vest/miniapp/module/flake.nix` & `rust-lib/Cargo.toml`)**:
   - `RECURSION_SRC_PATH` (`risc0-circuit-recursion-v4.0.5` zkr zip + sha256) and `circuitsTarball` (`v0.2.0-rc.1` + sha256) in `flake.nix` may need updating for RISC Zero 3.1.0 / LEZ v0.4.1 on Linux builds.
   - `rust-rapidsnark` in `miniapp/module/rust-lib/Cargo.toml` (`rev = "e91187f8..."`) should be checked against LEZ v0.4.1's `Cargo.lock` so Cargo does not resolve two versions.
7. **Automated test suites** (not executed):
   - `cargo test --workspace`
   - `cargo test --workspace --features lez`
   - `cargo test -p vesting-module-core`
   - `node vest/miniapp/logic.test.mjs`
   - `node --test vest/web/viewer/test/logic.test.mjs`

---

## 4. Open Questions

1. **`lez-programs` revision for v0.4.1:** Which tag or commit of `https://github.com/logos-blockchain/lez-programs.git` should `token_core` and `token_program` pin for LEZ v0.4.1?
2. **LNS v8 subname resolution (`label.parent`):** `logos-lns` and `web/viewer/logos-sdk/lns.js` now expose `subname_record_address` / `subnameRecordAddress` and handle v8 top-level names (tiered slot IDs + v8 `NameRecord`), while `resolve` currently resolves top-level names only because `sub_id` derivation lives in `names_seal` (not included in `ref/`). Should Vest also resolve one-level subnames (`label.parent`), and if so, what is the exact `sub_id` derivation?
3. **Basecamp package versions & Names Wallet minimum version:** Should `vest/miniapp/metadata.json` (`0.6.3`) and `vest/miniapp/module/metadata.json` (`0.5.3`) be bumped for the v0.4.1 release, and should `NamesWalletSDK.mjs` / `NamesWallet.qml` be updated from the v0.4.1 Names repo (updating their SHA-256 pins in `miniapp/logic.test.mjs`) if Names Wallet 0.19+ adds zone-ID checks alongside channel-ID checks?
4. **Docs & prose cleanup:** Should `vest/README.md` and `vest/docs/` be updated now or after the v0.4.1 vesting program is deployed and its address is filled into `lez-testnet.json`?

---

## 5. Resolved on the first compile (branch `vest-041`, 2026-12-02)

Checked against the real sources: LEZ v0.4.1 at 3478211 (cargo checkout) and the official testnet.

1. **lez-programs for v0.4.1:** no lez-programs commit builds on v0.4.1. Logos's LEZ 0.4 port is
   PR #494 (`refactor/lez-v0.4.x`, newest 472ea41, pins v0.4.0-rc6 + risc0 3.1.0); every newer
   0.4 branch (`ata`, `token-mint-authority`, `stablecoin`) leaves `programs/token` as it is there.
   Cargo cannot patch one tag of a git repository with another of the same repository, so
   `token_core` / `token_program` are vendored from 472ea41 into `vendor/lez-programs-token/`
   (sources unchanged, manifests on v0.4.1). Its `Message` and state encoding are the rc3 pin's
   (`cad71fc`); the program changed (explicit grants, below).
2. **Clock:** the vendored rc3 clock was wrong on v0.4.1: the clock is now a *system* program
   (`AccountId::from_system_program_name("clock")` = `7timEoFD…ki2`, account `4Bdcj…RWNT`, read live
   on the official testnet), no longer `from_builtin_program_name` (`2hwaRW8s…`). The program uses
   `clock_core` v0.4.1; the web viewer's clock read and labels were fixed the same way.
3. **Authority is explicit grants in v0.4.1:** `ReceiveInput.is_authorized` is a method over
   `grants`, and a sync message carries only the grants its sender attaches. The program now lends
   the caller's grant on every transfer out of the caller (`with_lent_grant`), and a private token
   claim's alias grant travels root → schedule → holding (`grants_over`). PDA seeds still grant
   the schedule's own escrow.
4. **`WalletConfigOverrides`:** `zone_id` is `Option<Option<ZoneId>>` (`ZoneId([u8; 32])` from
   `sequencer_service_protocol`); `seq_tx_poll_max_blocks` / `seq_poll_max_retries` are set to 15
   (`SEQ_TX_POLL_MAX_BLOCKS`, `SEQ_POLL_MAX_RETRIES`), enough for 60 s blocks with sequencers taking
   turns. Wallet renames: `get_account_public_signing_key` → `get_account_initial_key`,
   `AccountMention::receiving` → `without_authorization`; `public_context.actors` is a map.
5. **Lockfile:** every `risc0-*` crate resolves to the version in LEZ v0.4.1's own `Cargo.lock`.
