# Canonical Token Restriction — Design (RFP-017 Milestone 3)

**Status:** Design only (no code changed).  
**Baseline:** `jefdiesel/vest` at `538e644` (LEZ v0.4.1).  
**Milestone 3 target:** *"restricting token schedules to the canonical token program in both the program and clients"* — acceptance: *"canonical token restriction is enforced."*

**Constraints governing this design:**
1. **Network-agnostic code:** Chain/channel ID, zone ID, LEZ version, and program IDs come from one editable network profile (`networks/*.json`). LEZ versions keep changing; code must not hard-code network deployments.
2. **Deploy-time permanence requires explicit sign-off:** Anything fixed forever at deploy must be put to the maintainer as its own question before it is chosen.
3. **Updatable today, audited soon:** The official testnet deployment (`H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN`) is updatable via its header key and will be reviewed by an outside auditor before any immutability decision.

**Workspace availability notes:**
- `docs/THREAT-MODEL.md` and the grant proposal text are not present in this checkout (`538e644`); the Milestone 3 risk summary is recorded in `docs/REQUIREMENTS-MAP.md` (line 91) and `docs/RFP-017.md`.
- The pinned LEZ v0.4.1 dependency sources (`logos-execution-zone` tag `v0.4.1`, commit `347821138182b9daf09b5a8472ef003d959f51b2`) are fetched via Cargo git dependencies and are **not** vendored in `vendor/` (only `vendor/logos-sdk/` and `vendor/lez-programs-token/` are vendored). Findings about LEZ v0.4.1 system programs in §3(c) are therefore verified from `Cargo.lock`, `networks/lez-versions.json`, `program/src/lib.rs`, `sdk/src/lez.rs`, and `deploy/lib.py`, and one unverified `program_loader` detail is flagged explicitly.

---

## 1. The Threat

Today, a token schedule's on-chain state records whichever 32-byte `program` account ID its creator supplied inside `Asset::Token { program, definition }` (`program/src/lib.rs:45-52`), and neither the vesting program nor any client restricts `program` to the network's canonical 0.4 fungible token program (`vendor/lez-programs-token`). Worse, `vesting_core::Schedule` (`core/src/types.rs:75`) and `vesting_core::Event::Created` (`docs/EVENTS.md:50`) record **only** `definition`, dropping `program` altogether (`program/src/lib.rs:475-478`).

In plain words, an attacker can deploy any program `M`—a no-op stub, a backdoored token, a cycle-burning trap, or even the address of a completely unrelated legitimate program—and pass `Asset::Token { program: M, definition: D }` when creating a schedule. Vest will accept it, store it, emit normal events for `D`, and later invoke `M` with Vest's PDA seeds and callers' grants.

### 1.1 What a non-canonical token program can do to a **beneficiary**

- **Fake escrow and token-definition spoofing:** A creator deploys a stub program `M` whose `InitializeHolding` and `Transfer` handlers succeed as no-ops, and creates a schedule with `Asset::Token { program: M, definition: D_real }` where `D_real` is a legitimate canonical token definition (e.g., a wrapped asset or project token on the canonical program `T`). `on_instruction` (`program/src/lib.rs:286-307`) sends `InitializeHolding` and `Transfer` to `M`—both succeed without moving any real tokens—and `on_clock` (`program/src/lib.rs:471-489`) stores `Schedule.token = D_real` and emits `Event::Created { token: D_real, total }`. Every tool reading `Schedule` sees a funded, even irrevocable, schedule for `D_real` while nothing of value is escrowed. When the beneficiary claims, `M` either reverts permanently or returns success while Vest increments `claimed` and emits `Event::Claimed` without delivering any real token.
- **Clawback, censorship, and broken irrevocability:** If `M` is updatable by the creator or implements a blacklist, pause, or admin clawback, the creator can revoke or freeze tokens after marking a schedule irrevocable (`MakeIrrevocable`) or after cancelling it—violating RFP-017 Functionality 3 (*already-vested tokens remain claimable after cancellation* and *irrevocable is one-way*).
- **Arbitrary code execution, proving-cost DoS, and fee drain:** On LEZ v0.4.1, claiming a token schedule requires the beneficiary's wallet to fetch `asset.program`'s ELF via `ProgramLoader` and execute (and for private claims, locally ZK-prove in RISC Zero) that ELF (`sdk/src/lez.rs:533-568, 873, 1011`; `miniapp/module/core/src/names_backend.rs:245-264`). A malicious `M` can burn up to the 10M-cycle public cap and then revert (draining the beneficiary's native LEZ fee, which is paid even on revert) or consume massive private proving cycles to stall the beneficiary's machine.
- **Confused-deputy authorization:** On a public claim (`sdk/src/lez.rs:949-951`), `LezBackend` attaches the beneficiary's authorization for `Actor::new(beneficiary, M)` (`select_program_actor_state(escrow)`). On a private claim (`program/src/lib.rs:356, 532-539`), `ClaimAsOf` forwards the beneficiary's grant over `Actor::new(alias, M)` directly into `M`. If `M` is another program on chain (or a malicious program sharing Borsh message tags `1`/`2`), the beneficiary authorizes calls to an unintended program while believing they are merely claiming vested tokens.

### 1.2 What a non-canonical token program can do to a **sponsor / creator**

- **Confused-deputy authorization on `Create`:** In `on_instruction` (`program/src/lib.rs:298-307`), Vest sends `token_core::Message::Transfer { to: s, amount: total }` (Borsh tag `2` + 32-byte account + `u128`) to `Actor::new(creator, M)` with `.with_lent_grant(input)`. `LezBackend::send_create` (`sdk/src/lez.rs:742-743`) signs authorization for `(creator, M)`. If a creator/sponsor is tricked (e.g., via a spoofed `--token-program` flag, UI override, or batch workflow) into creating a schedule with `M` pointing to another protocol where the creator holds state or assets, Vest invokes `M` with the creator's own grant.
- **Native LEZ fee-float trapping and drain:** Token schedules can attach a real native LEZ `Sponsor { deposit, per_claim }` escrowed in `(S, native)` (`program/src/lib.rs:308-320`). On `Op::Claim` with `to_private = true` (`program/src/lib.rs:540-544`), Vest transfers `min(per_claim, float)` of real native LEZ before/alongside calling `M::Transfer`. If `M` is a no-op or fee-on-transfer/rebasing token:
  - A malicious beneficiary or creator-side mismatch can draw real native LEZ out of `float` against fake/worthless token claims.
  - A fee-on-transfer or downward-rebasing `M` leaves `(S, M)` holding less than `total`, causing later `Claim` or `Cancel` calls to fail with insufficient balance; `done` (`next.claimed >= claimable_ever`, `program/src/lib.rs:583-587`) is never reached and the sponsor's unused native LEZ `float` is trapped forever.
- **Cancel-refund griefing or redirection:** On `Op::Cancel` (`program/src/lib.rs:557-564`, `pay` at `596-605`), Vest computes `refund = total - vested_at_cancel` and sends `Transfer { to: creator, amount: refund }` to `(S, M)` with `S`'s PDA seed. A malicious `M` can revert on `Cancel` (making a cancelable schedule un-cancelable, breaking RFP Reliability 2) or silently divert the refunded balance elsewhere while Vest marks the schedule `Cancelled` and emits `Event::Cancelled { refund }`.

### 1.3 What a non-canonical token program can do to an **indexer**

- **Zero-cost TVL and unlock-calendar spoofing:** `Event::Created` (`core/src/event.rs`; `docs/EVENTS.md:44-64`) carries `token: TokenId` (the `definition` account only) and **does not include `asset.program`**. Every downstream event (`Claimed`, `Cancelled`, `MilestoneSignalled`, `BeneficiaryTransferred`, `MadeIrrevocable`) likewise omits `asset.program`.
- An attacker can create huge schedules (e.g., `total = 1_000_000_000_000`) naming a real token's `definition` ID under a no-op program `M`, paying only transaction gas (~1.3M native LEZ, zero real tokens). Any indexer subscribing to Vest's `ProgramEvent` stream (`getEvents`) cannot distinguish fake schedules from canonical ones and will report inflated locked TVL and bogus upcoming unlock events—directly undermining the market-integrity goals in `docs/RFP-017.md` (*"Why This Matters"*).
- Even an indexer that fetches `ScheduleState` via `getAccountView` must independently know each network's canonical token program and filter out non-canonical `Asset::Token.program` entries.

### 1.4 What a non-canonical token program can do to a **UI**

- **Unsolicited spam schedules auto-imported into the recipient's inbox:** `miniapp/module/core/src/discover.rs` scans all accounts touched by the Vest program and automatically imports any schedule whose `beneficiary` matches a wallet account (`miniapp/module/core/src/lib.rs:1836-1911`). `discover::Known` (`discover.rs:45-52, 303-310`) collapses `ScheduleState.asset` to a boolean `native: bool`, discarding `asset.program`. `wire::schedule_json` (`miniapp/module/core/src/wire.rs:100-154`) exposes only `s.token` (`definition`). A spammer can create fake-token schedules paying any public address; they silently appear in the beneficiary's **"Ready to claim"** / **"Unvested"** lists looking identical to real token schedules.
- **Untrusted ELF pushed into Names Wallet:** When a recipient attempts a private claim on a discovered token schedule, `NamesBackend::private_claim_call` (`miniapp/module/core/src/names_backend.rs:245-280`) copies `state.asset`'s arbitrary `program` verbatim into `call.programs` and `call.accounts`, asking Names Wallet to fetch, simulate, authorize, and ZK-prove an attacker-chosen program.
- **Deceptive read-only verification:** `web/viewer/logic.mjs:28-33` decodes `asset.program`, but `web/viewer/viewer.mjs:89-119, 159` ignores it completely and renders only `describeSchedule(state.schedule, ...)`. A victim inspecting a schedule in the static viewer sees no indication that its escrow is backed by a non-canonical program.
- **Silent CLI acceptance:** `cli/src/main.rs:287-293` accepts any `--token-program` override; `import` (`366-374`, `sdk/src/lez.rs:364-381`) accepts any `ScheduleState` without checking `asset.program`; `cli/src/render.rs:75-113` prints only `token: <definition>`, hiding `asset.program`; `claim` and `cancel` blindly execute `chain.asset.program` (`sdk/src/lez.rs:873, 1011`).

### 1.5 Related sentinel edge case (`definition == [0; 32]`)

While inspecting these paths, one adjacent bug stands out: `core::Schedule.token` uses `[0u8; 32]` (`NATIVE_TOKEN_PROGRAM_ID`) as the sentinel for native LEZ (`sdk/src/lez.rs:471`, `miniapp/qml/logic.mjs:17, 393-396`, `web/viewer/logic.mjs:205-210`). Today, `program/src/lib.rs` does **not** reject `Asset::Token { program: T, definition: [0u8; 32] }`. Although the canonical token program would reject `InitializeHolding` for `[0; 32]` (assuming `[0; 32]` is not a token definition), a non-canonical program would accept it—making clients render a fake token schedule as `"LEZ"`. Rejecting `definition == AccountId::default()` on-chain alongside the canonical-program check closes this cleanly.

### 1.6 Summary of affected code paths

| Layer | File & symbol | Current gap |
|---|---|---|
| On-chain create | `program/src/lib.rs` `on_instruction` (`Instruction::Create`, L286–321), `on_internal` (`Internal::Create`, L405–428) | Accepts any `Asset::Token { program, definition }`; sends `InitializeHolding` (with `S` PDA seed) and `Transfer` (with creator's lent grant) to arbitrary `program`. |
| On-chain state/events | `program/src/lib.rs` `on_clock` (L471–489); `core/src/types.rs` `Schedule.token` (L75) | Drops `asset.program` when populating `core::Schedule` and `Event::Created`. |
| On-chain claim/cancel | `program/src/lib.rs` `run_op` (`Op::Claim` L523–554, `Op::Cancel` L557–564), `pay` (L596–605) | Calls arbitrary `s.asset.program` with `S`'s PDA seed and (on private claim) the alias's lent grant + real native LEZ `float` draw. |
| SDK | `sdk/src/lez.rs` `import` (L364–381), `asset_of` (L470–481), `catalog` (L533–568), `send_create` (L738–777), `send_op` (L873–966, L1011) | No canonical pin; imports any schedule; downloads/executes/proves whatever `chain.asset.program` is on chain. |
| CLI | `cli/src/main.rs` (L287–293, L366–374), `cli/src/render.rs` `show` (L75–113) | Arbitrary `--token-program` accepted even under `--profile`; `show` hides `asset.program`. |
| Basecamp module | `miniapp/module/core/src/discover.rs` (`Known`, `known_of` L45–52, L303–310), `names_backend.rs` (`private_claim_call` L245–280, `import_account` L532–550), `lib.rs` (`effective_network` L366–368) | Auto-imports any token schedule; drops `asset.program`; passes untrusted `program` into Names Wallet `propose_private_call`; allows unrestricted `settings.token_program` override. |
| Basecamp app & viewer | `miniapp/qml/Main.qml` (L467, L516, L784–818), `miniapp/qml/logic.mjs` (`fromModule` L375–390), `web/viewer/viewer.mjs` (`showSchedule` L89–119, L159) | Never validates or displays `asset.program`; viewer renders spoofed schedules normally. |

---

## 2. Client-Side Enforcement Contract (Shared Across All Options)

Milestone 3 requires enforcement *"in both the program and clients."* Regardless of which program-side mechanism (§3) is chosen, every client enforces the same fail-closed contract anchored in the single editable network profile (`networks/*.json`, `miniapp/module/core/network/lez-testnet.json`, `web/viewer/network.json`):

1. **Single source of truth:** `programs.token` in the active network profile is the canonical token program for that network.
2. **Fail closed on overrides (mirroring `resolve_zone_id` in `cli/src/main.rs:186-208`):**
   - When a network profile is active (or when targeting the built-in official testnet RPC `https://testnet.lez.logos.co`), overriding `--token-program` (CLI) or `settings.token_program` (mini-app) to a different address is **refused**. Custom token program addresses are accepted only with a custom network profile file or a loopback/unpinned local RPC.
   - Where the program stores on-chain config (Options b and d), clients also read the on-chain config account and **fail closed** if it is uninitialized or disagrees with `profile.token` (analogous to `verify_zone()` checking `getZoneId`).
3. **Never import, execute, prove, or surface non-canonical schedules:**
   - `LezBackend::import`, `LezBackend::send_op`, `LezBackend::estimate_fee`, `NamesBackend::import_account`, `NamesBackend::private_claim_call`, and `discover()` all inspect `ScheduleState.asset` and reject any `Asset::Token { program, .. }` that does not match the canonical token program **before** calling `ProgramLoader::program()` or building a Names Wallet call.
   - `discover.rs` records `token_program: Option<String>` in `Known` and skips non-canonical schedules (never auto-importing or announcing them in `incoming()`).
   - `web/viewer/viewer.mjs` compares `state.asset.program` against `profile.programs.token` and displays a prominent refusal/warning banner instead of presenting a non-canonical schedule as valid.

---

## 3. Program-Side Design Options

### Comparison Matrix

| Criterion | (a) Compile-time constant | (b) Write-once Config PDA | (c) Chain-derived / `program_loader` | (d) Governed Config PDA + one-way freeze |
|---|---|---|---|---|
| **Works on LEZ v0.4.1 today?** | Yes | Yes | **c1: No** (no system token program). **c2: Unverified** (`program_loader` on-chain `ReadState` not verifiable without vendored LEZ source; fails on updatable token programs) | Yes |
| **Network-agnostic guest code?** | **No** (token ID baked into ELF per chain) | **Yes** | c1: Yes (future LEZ). c2: Partially (image ID still changes per LEZ/token release) | **Yes** |
| **Single reproducible `vesting_image_id` across all chains?** | **No** (different ELF & image ID per network + every e2e run) | **Yes** | c1: Yes. c2: Yes per LEZ+token tag, breaks on token rebuild | **Yes** |
| **Extra per-tx cost (native / token)** | 0 / 0 | 0 / 1 read-only sync msg (~5–10k cycles) | c2: 0 / 1 loader sync msg + loader in proof context | 0 / 1 read-only sync msg (~5–10k cycles) |
| **Can rotate canonical token program without bricking live schedules?** | Only via program upgrade + allowlist rebuild | No (permanently fixed after `InitConfig` unless program upgraded) | c2: Only via program upgrade | **Yes** (`retired` allowlist), until `FreezeConfig` |
| **Immutable once deployed?** | Until `program_loader` locks `V` | Config PDA write-once immediately; binary until `program_loader` locks `V` | c2: Until `program_loader` locks `V` (but updatable `T'` can still rug unless `immutable==1` enforced) | Mutable by `admin` until one-way `FreezeConfig`, then permanent |
| **Audit surface** | Minimal (1 `const` check), but auditor must reproduce per-network Docker builds | Very small (~60 lines; no admin/update paths; 1-time init by header key `V`) | c2: Complex (cross-program loader dependency + clone/updatability subtleties) | Small (~110 lines; `admin`, `UpdateTokenProgram`, `retired` allowlist, one-way `FreezeConfig`) |

---

### Option (a): Compile-time constant per network build

#### Mechanism
At build time, `program/build.rs` reads a network profile path or environment variable (e.g., `VESTING_TOKEN_PROGRAM=<base58-or-hex>`) and emits `pub const CANONICAL_TOKEN_PROGRAM: [u8; 32] = ...;` into `OUT_DIR`. In `program/src/lib.rs`:
- `Instruction::Create` (and `Internal::Create` for defense-in-depth) asserts `t == AccountId::new(CANONICAL_TOKEN_PROGRAM)` and `definition != AccountId::default()`.
- `run_op` (`Op::Claim`, `Op::Cancel`) asserts `program == AccountId::new(CANONICAL_TOKEN_PROGRAM)` (same check on every token CPI).

Because the constant lives in the RISC-V ELF's `.rodata`, checking it costs virtually zero cycles, adds no extra accounts, and requires no new instructions.

#### Exact changes by component
- **`program/`:** Add `program/build.rs` reading `VESTING_TOKEN_PROGRAM` (panicking on missing/malformed ID in release builds, or defaulting to a test sentinel only under `#[cfg(test)]`). Add `assert_canonical_token(t, definition)` called in `Instruction::Create`, `Internal::Create`, and `run_op` (`Claim`/`Cancel`). Add `methods/build.rs` plumbing to forward `VESTING_TOKEN_PROGRAM` into `risc0-build`'s Docker container (`DockerOptions` / env forwarding—note `risc0-build` 3.0.7 Docker builds may require writing a generated file inside the Docker context rather than env vars).
- **`core/`:** Optionally add `VestingError::NonCanonicalTokenProgram` (code `24`) and `VestingError::InvalidTokenDefinition` (code `25`) in `core/src/error.rs` so program panics carry stable numeric codes. `core/src/types.rs` and `core/src/ops.rs` are unchanged.
- **`sdk/`:** Add `SdkError::NonCanonicalTokenProgram` (code `1002`) in `sdk/src/error.rs`. Enforce client-side contract (§2) in `sdk/src/lez.rs` (`import`, `asset_of`, `send_create`, `send_op`, `estimate_fee`) against `canonical_token_program` from `NetworkProfile`.
- **`cli/`:** Enforce profile pin on `--token-program` in `cli/src/main.rs` (same pattern as `resolve_zone_id`). Display `asset.program` / canonical check in `cli/src/render.rs`.
- **Basecamp module (`miniapp/module/core/`):** Store `token_program` in `discover::Known`; filter non-canonical schedules in `discover()` and `incoming()`; refuse non-canonical schedules in `NamesBackend::import_account` and `NamesBackend::private_claim_call`; enforce profile pin on `settings.token_program` in `Module::effective_network`.
- **Basecamp app & viewer (`miniapp/qml/`, `web/viewer/`):** Lock `tokenProgramField` in `Main.qml` when a pinned network profile is active; add plain-English non-canonical error copy in `logic.mjs`; add `asset.program !== profile.programs.token` warning banner in `web/viewer/viewer.mjs`.
- **`idl/`, `idl-check/`:** Unchanged wire layout; update `docs/IDL.md` error table and notes.
- **`deploy/`:** `deploy/repro-build.sh` and `.github/workflows/reproducible.yml` must accept a `--profile networks/<name>.json` argument and output per-network `expected-image-ids-<net>.txt` files. **Ordering circularity:** on a fresh chain where `deploy.sh` deploys both Vest and the token program, `TOKEN_HEADER` must be deployed *first*, its address committed or passed into a fresh Docker rebuild of `vesting_guest.bin`, and only then can `VESTING_ELF` be deployed.

#### Migration of existing schedules
- Existing native schedules on `testnet.lez.logos.co` are untouched.
- Existing live token schedules on `testnet.lez.logos.co` (`docs/live/testnet-041-20261206.md`, schedules 3 & 5) already use `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD`, so a testnet-targeted build with `CANONICAL_TOKEN_PROGRAM = DtFUN7...` works with zero state migration.
- Any hypothetical pre-upgrade rogue-token schedule is blocked on `Claim`/`Cancel`.
- If testnet ever switches to a different canonical token program later, migrating requires recompiling a new ELF with a `RETIRED_TOKEN_PROGRAMS` slice baked in and pushing a program upgrade.

#### What is immutable once deployed
- While Vest is updatable in `program_loader`, the constant can be changed by deploying a new ELF via `program-loader update`.
- Once `program_loader` sets `immutable = 1` on `V`, `CANONICAL_TOKEN_PROGRAM` is frozen in bytecode forever.

#### How it stays network-agnostic
- **It does not.** Although source code reads the ID from a profile file at compile time rather than hard-coding it in Rust, the compiled guest artifact is network-specific. This directly conflicts with the maintainer's rule that one network-agnostic program build should work across networks whose IDs live in an editable profile, and it creates severe friction for `scripts/e2e.sh` and `deploy/rehearse.sh` (which deploy a brand-new random `TOKEN_HEADER` on every run and cannot wait for a Docker guest rebuild mid-test without introducing a test-only feature flag that diverges from the audited binary).

#### Reproducible-build and image-id effects
- **Breaks the single-image-ID invariant.** Every network gets a distinct `vesting_guest.bin` and `vesting_image_id`.
- `deploy/expected-image-ids.txt` becomes a per-network matrix; CI (`reproducible.yml`) must build and compare once per network profile; an outside auditor verifying a deployment must run a parameterized Docker build rather than comparing against a single commit-level image ID.

#### Test plan (Option a)
- **Unit (`cargo test`, `node --test`):** `program/tests/` verifying `Create`, `Claim`, `ClaimAsOf`, and `Cancel` succeed for `CANONICAL_TOKEN_PROGRAM`, panic with code `24` for any other `program`, and panic on `definition == [0; 32]`; `sdk`/`cli`/`vesting-module-core` tests verifying client rejection of non-canonical schedules in `import`, `discover`, `private_claim_call`, and profile overrides; `web/viewer` logic tests.
- **E2E (`e2e/tests/chain.rs`, `scripts/e2e.sh`, `deploy/rehearse.sh`):** Problematic—because `TOKEN_ELF` gets a random address at runtime, e2e would either have to pre-generate a deterministic token header key for local tests (baking that test public key into a separate test ELF!) or rebuild the guest mid-run. Tests must deploy a second token program `TP_ROGUE` and verify both CLI refusal and direct raw-tx on-chain panic.
- **Live (`testnet.lez.logos.co`):** Build testnet-specific Docker ELF pinned to `DtFUN7...`, update `H4BEP7p...` in place, verify existing live schedules still claim/cancel, deploy/point to a rogue token program and confirm dry-run/send panics with code `24`.

---

### Option (b): Write-once on-chain Config PDA `(C, V)` authorized by program header `(V, V)`

#### Mechanism
The guest binary contains **no** token program address. Instead, the canonical token program is stored on-chain in a singleton **Config PDA** belonging to the vesting program `V`:

```rust
pub const CONFIG_SEED_TAG: &[u8] = b"/RFP017/vesting/config/v1";
pub const CONFIG_STATE_TAG: u8 = 0xC0; // distinct from ScheduleState::version (1)

pub fn config_seed() -> PdaSeed { PdaSeed::new(sha256(&[CONFIG_SEED_TAG])) }
pub fn config_address(program: &AccountId) -> AccountId {
    AccountId::for_public_pda(program, &config_seed())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ConfigState {
    pub tag: u8,                     // must equal CONFIG_STATE_TAG (0xC0)
    pub version: u8,                 // 1
    pub token_program: AccountId,
}
```

1. **Who sets it (and why it cannot be front-run):**
   - A new appended root instruction `Instruction::InitConfig { token_program: AccountId }` (tag `7`) is sent to **`Actor::new(V, V)`**—the program's own header account `V` (`input.receiver.account_id == input.receiver.program_account_id`).
   - On LEZ v0.4.1, a program's `program_account_id` is its `program_loader` header account, whose signing key lives in the deployer wallet (`deploy/deploy.sh:143, 155-156`; `sdk/src/lez.rs:1041`).
   - `on_instruction` verifies `input.is_authorized()` and `me == program` (only the holder of the program header/upgrade key `V` can authorize `(V, V)`), rejects sentinel/self addresses (`token_program != [0; 32]`, `token_program != program`, `token_program != clock::clock_account_id()`), and forwards a seeded `Internal::InitConfig { token_program }` to `(C, V)`.
   - `(C, V)` asserts `me == config_address(&program)` and `input.pre_state.is_empty()` (**write-once**), writes `ConfigState`, and emits `ProgramEvent` `vesting::ConfigInitialized`.
   - **No front-running:** Even if an attacker observes `program-loader deploy` in the mempool and races to call `InitConfig`, they do not hold `V`'s signing key and cannot authorize `(V, V)`. No deployer address is hard-coded in Rust.
   - **Who can change it:** **Nobody**, through the program's instructions. Once `(C, V)` is non-empty, any second `InitConfig` panics (`"vesting: config already initialized"`). While `V` remains updatable in `program_loader`, the upgrade authority *could* replace the guest binary itself; once `V` is made immutable in `program_loader`, the binding is permanently immutable.

2. **How it is read in each transition (LEZ v0.4.1 actor model):**
   - In LEZ v0.4.1, an actor can only read its own `pre_state`; reading `(C, V)` therefore happens via a `SyncMessage` (`Internal::AssertTokenProgram { program: AccountId }`), handled by `(C, V)` with **`Response::keep_state()`** (strictly read-only—no state mutation, no storage-growth cost, no write contention across schedules).
   - **Native-LEZ schedules (`Asset::Native`) and non-asset ops (`MakeIrrevocable`, `SignalMilestone`, `TransferBeneficiary`):** **Never touch `(C, V)`.** Zero extra accounts, zero extra cycles, zero change to Names Wallet's existing `create_call` / `claim_call` / `op_call`.
   - **`Instruction::Create` with any `Asset::Token`:**
     - `(X, V)` validates every token schedule has `definition != AccountId::default()` and that all token schedules in the batch share the same `program = t` (if two differ, panic immediately—at most one can be canonical).
     - `(X, V)` prepends **one** `SyncMessage` to `(C, V)`: `Internal::AssertTokenProgram { program: t }` **before** any `Internal::Create` or token CPI. A 64-schedule token batch incurs only **1** config check, not 64.
     - `(C, V)` loads `ConfigState` (panicking if empty—**fail closed if unconfigured**—or if `tag != CONFIG_STATE_TAG`) and asserts `config.token_program == t` (else panics with `vesting error 24`, reverting the entire transaction atomically).
   - **`Op::Claim` (both `Claim` and `ClaimAsOf`, public and private) and `Op::Cancel` on `Asset::Token { program: t, .. }`:**
     - `run_op` prepends `SyncMessage::new(Actor::new(config_address(&own_program), own_program), &Internal::AssertTokenProgram { program: t })` to `sends` **before** `InitializeHolding`, native `float` draw, or `Transfer`.
     - If a pre-upgrade rogue schedule existed on chain, `Claim` and `Cancel` panic before any external CPI or native LEZ transfer executes.
   - **Type-confusion guard:** `load()` (used by `AtClock`, `ClaimAsOf`, `on_clock`) and `Internal::Create` explicitly assert `me != config_address(&program)` (and `ScheduleState.version == 1 != CONFIG_STATE_TAG`), while `Internal::InitConfig` and `Internal::AssertTokenProgram` assert `me == config_address(&program)`. `discover.rs` naturally ignores `(C, V)` because `0xC0` fails `ScheduleState` decoding.

3. **What the outside auditor checks:**
   - **Domain separation & type safety:** `CONFIG_SEED_TAG` vs `SEED_TAG` cannot collide; `me == config_address(&program)` and `CONFIG_STATE_TAG` prevent any schedule operation from reading/mutating `(C, V)` and prevent any schedule account from impersonating `(C, V)`.
   - **Bootstrap authorization:** Only `input.receiver == Actor::new(program, program)` with `input.is_authorized()` can send `Internal::InitConfig`; `input.from_own_program()` gates `on_internal`.
   - **Write-once invariant:** `(C, V)` panics if `!input.pre_state.is_empty()` and has no update path.
   - **Fail-closed check ordering:** Every token-touching path (`Create`, `Claim`, `ClaimAsOf`, `Cancel`) queues `AssertTokenProgram` **before** any external CPI (`InitializeHolding`, `Transfer`, `custody_transfer`), and `AssertTokenProgram` panics when `(C, V)` is uninitialized.
   - **Zero-definition rejection:** `Asset::Token { definition: [0; 32], .. }` is rejected on `Create`.
   - **No shared mutable state:** `AssertTokenProgram` always returns `Response::keep_state()`, upholding RFP Reliability 3 (independent schedules cannot corrupt shared state).
   - **Deployment verification:** Auditor reads `(C, V)` via `getAccountView` on the live chain to confirm `ConfigState.token_program` equals the canonical token program, and checks `(V, LOADER)` to confirm `image_id` matches the single reproducible Docker build.

#### Exact changes by component
- **`program/`:**
  - Add `CONFIG_SEED_TAG`, `CONFIG_STATE_TAG`, `CONFIG_VERSION`, `ConfigState`, `config_seed()`, `config_address()`.
  - Append `Instruction::InitConfig { token_program: AccountId }` (tag `7`), `Internal::InitConfig { token_program: AccountId }`, `Internal::AssertTokenProgram { program: AccountId }`, and event `vesting::ConfigInitialized` (with its selector).
  - Add guards in `on_instruction`, `on_internal`, `load`, and `run_op` (note: pass `program: AccountId` into `run_op` so it can compute `config_address(&program)`).
  - Verify on a standalone v0.4.1 sequencer that LEZ permits `(V, V)` to be an authorized actor in `InitConfig` (fallback if `lee` disallows `account_id == program_account_id`: authorize via a dedicated header/deployer check or `program_loader` authority—to be validated in the first e2e test).
- **`core/`:** Add `VestingError::NonCanonicalTokenProgram` (code `24`) and `VestingError::InvalidTokenDefinition` (code `25`) in `core/src/error.rs`. `Schedule`, `CreateParams`, and `ops.rs` remain unchanged and LEZ-free.
- **`idl/`, `idl-check/`:** Append `InitConfig` (tag `7`), `ConfigState`, and `ConfigInitialized` event to `idl/vesting.json`; extend `idl-check/src/lib.rs` to byte-check them; update `docs/IDL.md` and `docs/EVENTS.md`.
- **`sdk/`:**
  - Add `SdkError::NonCanonicalTokenProgram` (code `1002`) in `sdk/src/error.rs`.
  - In `sdk/src/lez.rs`: add `LezBackend::init_config(token_program, payer)`, `LezBackend::on_chain_token_program()` (reads `(C, V)` via `getAccountView`), and `verify_token_program()` (cross-checks `self.token_program` against `(C, V)`).
  - Include `Self::nosign(config_address(&self.program), self.program)` in `accounts` in `send_create` (when any schedule in the batch is `Asset::Token`) and in `send_op` (when `asset` is `Asset::Token` and event is `Claimed` or `Cancelled`).
  - Enforce the client contract (§2) in `import`, `send_create`, `send_op`, and `estimate_fee`.
- **`cli/`:**
  - Add `vesting init-config --token-program <account> --payer <account>` and `vesting show-config` subcommands (`cli/src/args.rs`, `cli/src/main.rs`).
  - Fail closed in `cli/src/main.rs` when `--token-program` conflicts with `--profile` (or built-in official testnet RPC).
  - Display asset kind & canonical status in `cli/src/render.rs`.
- **Basecamp module (`miniapp/module/core/`):**
  - `network.rs` & `lib.rs`: in `check_chain` / `open`, read `(C, V)` when `net.token_program` is set and fail closed on mismatch (or refuse token operations if `(C, V)` is unset); refuse `settings.token_program` overrides against a pinned network profile.
  - `discover.rs`: add `token_program: Option<String>` to `Known`; skip non-canonical schedules during `discover()` and `incoming()`.
  - `names_backend.rs`: store `token_program: Option<[u8; 32]>` on `NamesBackend`; reject non-canonical token schedules in `import_account` and `private_claim_call`; for token `private_claim_call`, append `{ "account": base58(&config_address(&self.program)), "program": prog }` to `accounts`.
- **Basecamp app & viewer (`miniapp/qml/`, `web/viewer/`):**
  - Lock `tokenProgramField` in `Main.qml` Settings when using a pinned network profile; surface clear non-canonical refusal copy in `logic.mjs`.
  - In `web/viewer/viewer.mjs`: pass `profile.programs.token`, cross-check `state.asset.program` (and optionally read `(C, V)`), and render a prominent warning/refusal banner for any non-canonical schedule.
- **`deploy/`:**
  - Add resumable step `init-config` to `deploy/deploy.sh` (runs after `deploy-vesting` and `deploy-token`, reads `(C, V)` first via `deploy/lib.py` so reruns skip if already initialized, and sends `vesting init-config` using `VEST_HEADER` and `PAYER`).
  - Update `deploy/RUNBOOK.md` ("What is fixed at deploy" now documents the one-time `InitConfig` step) and `deploy/rehearse.sh` to exercise `init-config` and verify a rogue token program is rejected.

#### Migration of existing schedules
- **Zero state migration needed.** `ScheduleState` (`version = 1`), `Asset`, `NewSchedule`, and `Instruction` tags `0..=6` are byte-for-byte unchanged.
- On `testnet.lez.logos.co`:
  1. Update `H4BEP7p...` in place via `program-loader update` (keeping the same program ID and `floor_block = 2690`).
  2. Immediately run `vesting init-config --token-program DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD` signed by `VEST_HEADER` (`H4BEP7p...`).
  3. Existing native schedules continue uninterrupted (even during the brief window between update and `InitConfig`, because native paths never read `(C, V)`).
  4. Existing live token schedules (schedules 3 & 5 on `DtFUN7...`) resume seamlessly as soon as `InitConfig` lands (before `InitConfig`, token ops fail closed rather than failing open!).
  5. Any pre-upgrade rogue token schedule is permanently frozen (cannot claim, draw `float`, or cancel through a malicious program).

#### What is immutable once deployed
- **`ConfigState.token_program` is fixed forever once `InitConfig` lands** (while `V` is updatable, changing it would require a code upgrade; once `V` is marked immutable in `program_loader`, it can never change).
- Because this is fixed forever at deploy/init time, it must be explicitly approved by the maintainer (§4).

#### How it stays network-agnostic
- **100% network-agnostic.** The guest binary contains no addresses, chain IDs, zone IDs, or profile paths. Each network's editable profile (`networks/*.json`) supplies `programs.vesting` and `programs.token`, and `deploy/deploy.sh` writes `programs.token` into `(C, V)` once per deployment. Changing LEZ versions requires only the normal dependency bump, never per-network builds.

#### Reproducible-build and image-id effects
- **Preserves the exact existing pipeline.** One git commit produces **one** `vesting_guest.bin` and **one** `vesting_image_id` in `.github/workflows/reproducible.yml` and `deploy/expected-image-ids.txt`.
- Every chain (local e2e, rehearsal, testnet, mainnet) runs the exact same byte-identical ELF with the exact same `vesting_image_id`, so an outside auditor checks one build against all deployments.

#### Test plan (Option b)
- **Unit (`cargo test`, `node --test`):**
  - `program/tests/`: `InitConfig` succeeds from `(V, V)` and emits `ConfigInitialized`; `InitConfig` panics from non-header account `X != V`; second `InitConfig` panics; `InitConfig` panics on zero/self/clock address; token `Create`/`Claim`/`ClaimAsOf`/`Cancel` panic when `(C, V)` is uninitialized; token ops succeed when `program == config.token_program` and panic with code `24` when `program != config.token_program`; mixed-program batch panics; `definition == [0; 32]` panics; type-confusion calls (`Cancel { schedule: C }`, `Create` targeting `C`, `AssertTokenProgram` targeting `S`) all panic; native ops succeed even before `InitConfig` and emit no message to `(C, V)`.
  - `idl-check`: byte-checks `InitConfig`, `ConfigState`, and `ConfigInitialized`.
  - `sdk` / `cli` / `vesting-module-core` / `web/viewer` / `miniapp/logic.test.mjs`: client-side rejection of non-canonical schedules on `import`, `discover`, `incoming`, `private_claim_call`, profile mismatch, and viewer warning rendering.
- **E2E (`e2e/tests/chain.rs`, `scripts/e2e.sh`, `deploy/rehearse.sh`):**
  - Deploy `VESTING_ELF` and **two** token program instances (`TP_CANON` and `TP_ROGUE`) on the standalone v0.4.1 sequencer.
  - Verify token `create` fails closed *before* `init-config` while native `create` + `claim` still work.
  - Run `vesting init-config --token-program $TP_CANON`; verify a second `init-config` fails; verify an `init-config` signed by a non-header account fails.
  - Verify full token lifecycle (`create`, public `claim`, private `claim`, `cancel`, batch) passes with `TP_CANON` and measure new cycle/fee overhead (`docs/COSTS.md`).
  - Verify `create` with `TP_ROGUE` is refused both by the CLI/SDK client check and by a raw/bypassed on-chain transaction (confirming on-chain panic `vesting error 24`).
  - Verify `deploy/rehearse.sh` runs `deploy.sh` including `init-config` and that a rerun skips `init-config` without spending fees.
- **Live (`testnet.lez.logos.co`):**
  - Update `H4BEP7p...` in place to the reproducible Docker build, run `init-config` with `DtFUN7...`, verify `(C, V)` state via `getAccountView`, verify existing live token schedules (`docs/live/testnet-041-20261206.md`) still query/claim/cancel, run a dry-run `Create` against a non-canonical token program ID and confirm on-chain simulation reverts with `vesting error 24`, and run a live native + canonical token smoke (public + private claim).

---

### Option (c): Derive or verify from something the chain itself provides (LEZ v0.4.1 system accounts / `program_loader`)

#### What LEZ v0.4.1 provides (and what is verifiable in this folder)
Because `logos-execution-zone` v0.4.1 is a git dependency rather than vendored in `vendor/`, its Rust source files are not present in this folder. However, `Cargo.lock` (pinned to tag `v0.4.1`, commit `347821138182b9daf09b5a8472ef003d959f51b2`), `program/src/lib.rs`, `networks/lez-versions.json`, and `deploy/lib.py` establish two facts directly:

1. **Sub-option (c1) — System-program derivation (like `clock::clock_account_id()`): NOT AVAILABLE in LEZ v0.4.1.**
   - `Cargo.lock:6743-6756` (`programs`) and `9135-9146` (`system_accounts`) list the complete set of LEZ v0.4.1 system programs: `bridge_core`, `clock_core`, `fee_core`, `sequencer_stake_core`, and `system_upgrader_core` (in addition to `NATIVE_TOKEN_PROGRAM_ID` and `program_loader_core` at `0xFE..FE`).
   - There is **no** system/built-in fungible token program in LEZ v0.4.1. The 0.4 token program (`vendor/lez-programs-token`, from `logos-blockchain/lez-programs`) is deployed as a regular user program to a random public header account (`deploy/deploy.sh:140, 163-166`).
   - *Future LEZ note:* If a later LEZ release promotes the canonical token program to a genesis system program derived via `/LEE/SystemUpgrader/v1/Name` (as LEZ v0.4.1 did for `"clock"`, `program/src/lib.rs:39-40`), Vest could replace its lookup with `token_core::token_account_id()` in a future LEZ upgrade. Today, **(c1) cannot be implemented.**

2. **Sub-option (c2) — Runtime code-hash verification via `program_loader` (`0xFE..FE`):**
   - `deploy/lib.py:27, 144-149` shows that `program_loader` (`LOADER = [0xFE; 32]`) stores a 66-byte `LoaderEntry::Header` at actor `(T, LOADER)`: `tag 0 | image_id [32] | first_segment [32] | immutable [1]`.
   - In theory, Vest could bake in `CANONICAL_TOKEN_IMAGE_ID` (from `deploy/expected-image-ids.txt`: `54f2860c...c8c7`) and, on token `Create` (and `Claim`/`Cancel`), query `(t, LOADER)` to verify `header.image_id == CANONICAL_TOKEN_IMAGE_ID && header.immutable == 1`.
   - **Four critical blockers/drawbacks:**
     1. **Unverified runtime API:** Without vendored LEZ v0.4.1 sources, it is **unverified** whether `program_loader` handles an on-chain `ReadState` / header-query `SyncMessage` from user programs (off-chain tools read `(T, LOADER)` via `getAccountView` RPC, not via cross-program messages). This must be checked in `program_loader_core` before considering (c2).
     2. **Fails on updatable token programs (including live `lez-testnet`):** `DtFUN7...` on `testnet.lez.logos.co` was deployed **updatable** (`immutable == 0`, `deploy/deploy.sh:155`). Requiring `immutable == 1` breaks testnet; *omitting* `immutable == 1` leaves a critical bypass: an attacker deploys an updatable clone `T'` with the canonical `token_guest.bin` image ID, passes `Create`, and then calls `program-loader update` on `T'` to install a malicious ELF and drain `(S, T')`!
     3. **Allows multiple cloned token program instances:** Even with `immutable == 1`, anyone can deploy a second immutable copy `T'` of `token_guest.bin`. While `T'` executes honest token logic (and cannot spoof an existing definition ID without its private key), it still creates a non-canonical token namespace that confuses clients/indexers unless clients *also* pin the canonical address `T`.
     4. **Couples `vesting_image_id` to `token_image_id` and complicates private proofs:** `token_image_id` changes on every LEZ tag or token-program patch (`deploy/RUNBOOK.md:14-16`), forcing a Vest rebuild; and calling `program_loader` inside `ClaimAsOf` would add the built-in loader to private-claim proving contexts (which may not even be supported or may add substantial proving overhead).

#### Exact changes by component (if c2 were feasible after verifying `program_loader`)
- **`program/`:** Depend on `program_loader_core`; embed `CANONICAL_TOKEN_IMAGE_ID: [u8; 32]` (from `deploy/expected-image-ids.txt` or `methods` build); add a pending state / reply handler on `(S, V)` to send a header read to `(t, LOADER)` and inspect `LoaderEntry::Header` (`image_id` and `immutable == 1`) before completing `Create` (and `Claim`/`Cancel`).
- **`core/`:** Add `VestingError::NonCanonicalTokenProgram` (code `24`) and `InvalidTokenDefinition` (code `25`).
- **`sdk/`, `cli/`, module, app, viewer:** Same client-side address pinning against `networks/*.json` (§2), plus mentioning `(t, LOADER)` in every token transaction's `accounts` and adding `LOADER` to `ProgramCatalog` if required for private claims.
- **`idl/`, `idl-check/`:** Update `Pending` enum if `Create`/`Op` waits on a loader reply; update `idl/vesting.json` and `idl-check`.

#### Migration of existing schedules
- Under `immutable == 1`: **breaks** existing live token schedules on `testnet.lez.logos.co` (since `DtFUN7...` is updatable) unless `DtFUN7...` is first locked immutable in `program_loader` (an irreversible testnet step) or grandfathered.
- Under `immutable == 0`: unsafe (updatable-clone rug attack above).

#### What is immutable once deployed
- `CANONICAL_TOKEN_IMAGE_ID` is compiled into the Vest ELF (mutable only via `program-loader update`, frozen forever once `V` is immutable).
- Any legitimate token program verified by (c2) must itself be permanently immutable (`immutable == 1`) before Vest can accept it.

#### How it stays network-agnostic
- **c1:** Fully network-agnostic (if a future LEZ version adds a system token program).
- **c2:** Network-agnostic across chains running the exact same LEZ + `token_guest.bin` release, but breaks if a chain runs a different `token_guest` build (e.g., Logos's own build vs Vest's Docker build with different build paths/flags).

#### Reproducible-build and image-id effects
- **c2** keeps one `vesting_image_id` per commit, **but** makes `vesting_guest.bin` depend on `token_guest.bin`'s image ID (two-stage build in `methods/build.rs` and `deploy/repro-build.sh`), and any patch to `vendor/lez-programs-token` invalidates `vesting_image_id`.

#### Test plan (Option c2, if ever pursued)
- **Unit:** Mock `(t, LOADER)` reply with matching/mismatched `image_id`, `immutable = 0` vs `1`, and forged sender `!= LOADER`.
- **E2E:** Deploy immutable canonical token program, updatable canonical token program (must fail), and immutable rogue program (must fail); test public and private token claims with `LOADER` in accounts.
- **Live:** Requires locking testnet's `DtFUN7...` immutable (or deploying a new immutable token program), which breaks existing updatable-token assumptions.

---

### Option (d): Governed on-chain Config PDA `(C, V)` with `retired` allowlist and one-way `FreezeConfig`

#### Mechanism
Option (d) builds directly on Option (b)'s Config PDA `(C, V)` and header-key `(V, V)` bootstrap, adding a minimal two-stage lifecycle modeled on Vest's own `MakeIrrevocable` and `token_core`'s `SetAuthority(None)`:

```rust
pub const MAX_RETIRED_TOKEN_PROGRAMS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ConfigState {
    pub tag: u8,                               // CONFIG_STATE_TAG (0xC0)
    pub version: u8,                           // 1
    /// Current canonical token program required for all new token schedules.
    pub token_program: AccountId,
    /// Previously canonical token programs: still accepted for Claim/ClaimAsOf/Cancel
    /// so live schedules are never bricked by a rotation, but rejected on Create.
    pub retired: Vec<AccountId>,
    /// Who may rotate `token_program` or call `FreezeConfig` (`None` = frozen forever).
    pub admin: Option<AccountId>,
}
```

1. **Who can set and change it:**
   - **`Instruction::InitConfig { token_program, admin }` (tag `7`):** Sent to `(V, V)` (authorized by the program header key `V`, eliminating front-running). `admin` may be `Some(V)` (or a multisig/governance account) for a rotatable testnet deployment, or **`None` immediately** for a write-once mainnet deployment!
   - **`Instruction::UpdateTokenProgram { new_token_program }` (tag `8`):** Sent to `(admin, V)` (authorized by `admin`). Forwards to `(C, V)` which asserts `config.admin == Some(caller)`, validates `new_token_program` (non-zero, `!= V`, `!= clock`, `!= current`, not already in `retired`, `retired.len() < MAX_RETIRED_TOKEN_PROGRAMS`), pushes old `token_program` into `retired`, sets `token_program = new_token_program`, and emits `vesting::TokenProgramUpdated`.
   - **`Instruction::FreezeConfig` (tag `9`):** Sent to `(admin, V)`. One-way, irreversible: asserts `config.admin == Some(caller)`, sets `config.admin = None`, and emits `vesting::ConfigFrozen`. After this, `ConfigState` behaves identically to Option (b)'s write-once config forever.
   - *(Optional)* `TransferConfigAdmin { new_admin }` can be omitted to keep audit surface tiny (or included only if handoff to an RFP-001 admin multisig is required before freeze).

2. **How it is read in each transition:**
   - Identical 1-hop read-only `SyncMessage` to `(C, V)` as Option (b), with one boolean flag: `Internal::AssertTokenProgram { program: AccountId, for_create: bool }`.
   - **`Create` (`for_create: true`):** Requires `program == config.token_program` (rejects retired and rogue programs alike).
   - **`Claim` / `ClaimAsOf` / `Cancel` (`for_create: false`):** Accepts `program == config.token_program || config.retired.contains(&program)`.
     - **Key advantage over Option (b):** If Logos later deploys an official canonical token program `T_logos` on `testnet.lez.logos.co` (replacing Vest's self-deployed `DtFUN7...`), the maintainer calls `UpdateTokenProgram(T_logos)` in one transaction. All new schedules are restricted to `T_logos`, while existing live schedules escrowed in `DtFUN7...` remain fully claimable and cancelable without stranding funds or deploying a second Vest program.
   - Native schedules and non-asset transitions never touch `(C, V)`.

3. **What the outside auditor checks:**
   - Everything listed in Option (b) (domain separation, `CONFIG_STATE_TAG` type safety, header-key `(V, V)` bootstrap, fail-closed uninitialized check, check-before-CPI ordering, zero-definition rejection, read-only `keep_state()` on `AssertTokenProgram`), **plus**:
   - **Admin authorization & bounded state:** Only `config.admin == Some(caller)` can execute `UpdateTokenProgram` or `FreezeConfig`; `retired` is bounded by `MAX_RETIRED_TOKEN_PROGRAMS` (prevents unbounded state growth / gas griefing) and rejects duplicates.
   - **One-way freeze invariant:** Once `admin == None`, no instruction can ever re-enable `admin` or mutate `token_program` or `retired`.
   - **Retired-set safety:** `retired` programs are strictly rejected on `Create` (`for_create: true`) and never allowed to enter `retired` except by having been a previously approved `token_program`.
   - **Audit sign-off check:** Before mainnet/immutability, auditor verifies on-chain `(C, V)` has `admin == None`, `retired == []`, and `token_program == <official mainnet token program>`.

#### Exact changes by component
- **`program/`:** Same as Option (b), plus `retired` + `admin` fields in `ConfigState`, `for_create: bool` on `Internal::AssertTokenProgram`, and appended instructions `UpdateTokenProgram` (tag `8`) and `FreezeConfig` (tag `9`) with events `vesting::TokenProgramUpdated` and `vesting::ConfigFrozen`.
- **`core/`:** Same as Option (b) (`VestingError::NonCanonicalTokenProgram` code `24`, `InvalidTokenDefinition` code `25`, plus optionally `NotConfigAdmin` / `ConfigAlreadyFrozen` or program-level panics).
- **`idl/`, `idl-check/`:** Append tags `7`, `8`, `9`, `ConfigState`, and the 3 config events to `idl/vesting.json`; byte-check all of them in `idl-check`.
- **`sdk/`:** Same as Option (b), plus `update_token_program` and `freeze_config` methods on `LezBackend`, and reading `(current, retired)` from `(C, V)` so client-side `import`/`send_op` allow claiming/cancelling `retired` schedules while `send_create` strictly requires `current`.
- **`cli/`:** Same as Option (b), plus `init-config [--admin <account>]`, `update-token-program`, `freeze-config`, and `show-config` (printing `current`, `retired`, and `admin` / `"frozen"`).
- **Basecamp module (`miniapp/module/core/`):** Same as Option (b), with `discover()` / `import_account()` / `private_claim_call()` accepting `current` (and `retired` from `(C, V)` for existing schedules, labelled as legacy/retired if desired) while refusing any non-canonical program.
- **Basecamp app & viewer (`miniapp/qml/`, `web/viewer/`):** Same as Option (b); viewer accepts `profile.programs.token` (and optionally retired canonical IDs read from `(C, V)` with a subtle note) and warns loudly on any non-canonical program.
- **`deploy/`:** Same `init-config` step in `deploy/deploy.sh` as Option (b), with `[config].admin` in `deploy/params.toml` (explicitly `"header"`, an address, or `"none"` to deploy pre-frozen).

#### Migration of existing schedules
- Same zero-migration upgrade path on `testnet.lez.logos.co` as Option (b), **plus** a clean zero-breakage migration path if `lez-testnet` later moves from `DtFUN7...` to an official Logos canonical token program (`UpdateTokenProgram` keeps `DtFUN7...` schedules claimable/cancelable in `retired`).

#### What is immutable once deployed
- If initialized with `admin: None`: identical to Option (b)—permanently fixed at `InitConfig`.
- If initialized with `admin: Some(...)`: rotatable until `FreezeConfig` is called; once `FreezeConfig` lands (and `V` is locked in `program_loader`), permanently fixed forever.

#### How it stays network-agnostic
- **100% network-agnostic**, identical to Option (b). One guest ELF serves every network; `networks/*.json` drives deployment and client verification.

#### Reproducible-build and image-id effects
- **Identical to Option (b):** one commit, one `vesting_guest.bin`, one `vesting_image_id` across all chains.

#### Test plan (Option d)
- **Unit:** All unit tests from Option (b), plus: `UpdateTokenProgram` succeeds from `admin` and moves old program to `retired`; `UpdateTokenProgram` panics from non-admin, on duplicate/zero/self/clock, and beyond `MAX_RETIRED_TOKEN_PROGRAMS`; after rotation, `Create` panics for retired program and succeeds for new program, while `Claim`/`ClaimAsOf`/`Cancel` succeed for schedules on both retired and new programs and still panic for rogue programs; `FreezeConfig` succeeds from `admin`, panics from non-admin, and permanently blocks subsequent `UpdateTokenProgram` and `FreezeConfig` calls.
- **E2E:** All e2e tests from Option (b), plus: deploy `TP_V1`, `TP_V2`, and `TP_ROGUE`; init with `TP_V1` + `admin`; create schedule `S1` on `TP_V1`; rotate to `TP_V2`; verify new `create` on `TP_V1` fails, new `create` on `TP_V2` succeeds, `S1` still claims (public + private) and cancels on `TP_V1`, and `TP_ROGUE` fails everywhere; call `freeze-config` and verify another rotation fails.
- **Live (`testnet.lez.logos.co`):** Same live upgrade + smoke as Option (b), confirming `show-config` reports `token_program = DtFUN7...` and `admin` status clearly.

---

## 4. Recommendation and the One Maintainer Question

### Recommendation

**Use an on-chain Config PDA `(C, V)` bootstrapped by the program's own header key `(V, V)`—specifically Option (b) (write-once) as the cleanest default, or Option (d) (rotatable with `retired` allowlist + one-way `FreezeConfig`) if testnet needs in-place canonical-token migration—paired with the fail-closed client contract in §2.**

Why the other two options lose:
- **Option (a)** breaks network-agnosticism and reproducible single-image-ID builds, creates a circular deploy order on fresh chains, and forces `scripts/e2e.sh` / `deploy/rehearse.sh` to diverge from the audited guest ELF.
- **Option (c)** is not viable on LEZ v0.4.1: `Cargo.lock` confirms LEZ v0.4.1 ships no system fungible token program (`c1`), and `program_loader` header verification (`c2`) relies on an unverified cross-program `ReadState` API, breaks on testnet's updatable token program, allows cloned instances, and couples `vesting_image_id` to `token_image_id`.

Why **(b)** is our default recommendation over **(d)**—unless you expect to rotate testnet's token program in place:
- **Option (b)** keeps the audited program as small and simple as possible (~60 lines in `program/src/lib.rs`, zero `admin` key, zero governance surface, zero `retired` vector). Every existing live token schedule on `testnet.lez.logos.co` already uses `DtFUN7...`, so upgrading `H4BEP7p...` in place and calling `InitConfig(DtFUN7...)` works with zero migration. On mainnet, the canonical token program is known before Vest launches and should never change.
- **Option (d)** adds only ~50 lines and still lets mainnet initialize pre-frozen (`admin: None`), while giving testnet a clean in-place migration path (`UpdateTokenProgram` + `retired` allowlist) if Logos later deploys a network-wide canonical token program at a different address than `DtFUN7...`.

---

### The ONE Question the Maintainer Must Answer Before Code Is Written

> **Should `(C, V)`'s canonical token program binding be permanently write-once at `InitConfig` (Option b — no admin key and minimal audit surface; switching to a different canonical token program later on the same chain requires a new Vest deployment or a program upgrade), or rotatable by an explicit admin with a `retired` allowlist for existing schedules and a one-way `FreezeConfig` call (Option d — lets `testnet.lez.logos.co` migrate in place if Logos deploys a different official token program, while mainnet can initialize pre-frozen with `admin: None`)?**
