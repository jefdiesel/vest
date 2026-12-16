# Vest — threat model

Who can do what in Vest, what they cannot do, and which code or test backs each claim.
Applies to Vest `0.11.0` / module `0.10.0` on LEZ v0.4.1 (current program `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`, official token program `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y`, ATA program `CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ`).

## 0. Who you trust

On the current `lez-testnet` deployment, **Vest is updatable by one key** — the program header key of `V` (which is also the `InitConfig` authority). That is deliberate on testnet so fixes can ship without abandoning test schedules. **Consequence:** the holder of that key (or anyone who obtains the deploying wallet folder) can send `program-loader update` with replacement code and move every escrowed native LEZ balance, token escrow, and fee float under every schedule (because LEZ seed grants bind to the program id, not the code hash), and can spend the whole native or token balance of any user who subsequently signs a `Create` or `Claim` naming those actors. **Before any deployment that holds real value**, `V` must be locked immutable in `program_loader` after `InitConfig`, and the pinned token program and ATA program headers must be verified immutable on chain (`deploy/RUNBOOK.md`, "Before mainnet").

Programs and keys a user trusts today on `lez-testnet`:

1. **Vest program (`Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`) & its deployer header key** (and earlier deployment `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` & its deployer header key): currently updatable.
2. **Canonical token program (`FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y`) & its header key** (and `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD` for earlier Vest): holds every token escrow. Its on-chain immutability flag has not yet been verified; if updatable, its header key holder has the same power over all token escrows, and Vest cannot detect a code change.
3. **ATA program (`CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ`) & its header key**: owns every fixed receive account (ATA) receiving public token claims. Same immutability requirement before real value is held.
4. **LEZ system clock program & LEZ block producers (sequencers)**: Vest trusts the chain's block time, like any program on LEZ; not a Vest defect; no question is open with the LEZ team.
5. **RPC endpoint (`https://testnet.lez.logos.co`) & LNS registry (`7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U`)**: unauthenticated JSON-RPC serves account views and LNS name resolutions.

## 1. Actors: who can do what

### Creator

**Can do:**
- Create one schedule or a batch of schedules (client-side safe limits `MAX_NATIVE_BATCH = 120` native, `MAX_TOKEN_BATCH = 60` token; on-chain bound `MAX_BATCH = 140` matching deployed `657e2f3`) by locking native LEZ or canonical tokens in a per-schedule escrow PDA `(S, native)` or `(S, T)`.
- Set all schedule terms at creation: beneficiary, total, kind (linear, cliff+linear, milestone), cancelable (default `true`), transferable (default `false`), separate `cancel_authority`, separate `milestone_authority`, and optional native LEZ fee float (`Sponsor { deposit, per_claim }`) for token schedules.
- Cancel when `cancel_authority` was left at the default (`creator`), and receive the unvested refund (and unused fee float once nothing more can be claimed).
- Make a cancelable schedule irrevocable — **even when a separate `cancel_authority` was nominated** (`core/src/ops.rs:256`, V-10). Because refunds always go to the creator, the creator only gives up its own refund, but a design that relies on a third-party compliance/escrow authority retaining unilateral cancel power cannot rely on this rule without a program change.
- Signal milestones when `milestone_authority` was left at the default (`creator`).
- *(Program version next, not deployed yet)* Receive any remaining fee float automatically with the last claim (or on a cancel when nothing has vested), and withdraw remaining float via `WithdrawFloat` for the one case the automatic refund cannot cover: tokens left unclaimed for more than 365 days (`FLOAT_WITHDRAW_DELAY_MS`) after `end` (uncancelled time-based schedules), after `CancelRecord.at` (cancelled schedules with unclaimed vested tokens), or after `Schedule.last_time` (uncancelled milestone schedules with no state change) — never touching the vesting escrow (owner's P-01 rule; a later `WithdrawFloat` after the automatic refund returns code `29`).

**Cannot do:**
- Claim vested tokens, or transfer the beneficiary position.
- Cancel an irrevocable schedule, or turn an irrevocable schedule back into a cancelable one.
- Take back tokens that already vested before a cancel.
- Change `transferable` after creation.
- Cancel or signal a milestone when a separate `cancel_authority` or `milestone_authority` was nominated.
- Use a non-canonical token program or a zero token definition.
- Learn which private account a beneficiary used for a private claim.
- Overwrite an existing schedule at the same `(creator, nonce)` PDA.

**Backed by:** `core/src/ops.rs` (`create`, `claim`, `cancel`, `make_irrevocable`, `signal_milestone`, `transfer_beneficiary`), `program/src/lib.rs` (`on_instruction`, `Internal::Create`, `run_op`), `core/tests/unit.rs` (`create_defaults_and_rejects_bad_params`, `cancel_refunds_unvested_and_keeps_vested_claimable`, `cancel_twice_and_irrevocable_are_rejected`, `transfer_is_frozen_at_creation_and_authorised`), `program/tests/config.rs` (`token_create_with_rogue_program_fails_with_code_24`, `token_create_rejects_zero_definition`).

---

### Beneficiary

**Can do:**
- Claim vested, unclaimed tokens to a public account or to a private (shielded) account using a one-time blinded alias.
- Claim tokens that already vested before a schedule was cancelled.
- Transfer the beneficiary right to a new public account if and only if `transferable == true` was set at creation.
- Choose a public token receive account (or use the default: existing wallet holding or the deterministic fixed account / ATA).

**Cannot do:**
- Claim before the cliff, before a milestone is signalled, or more than `vested_at(t) - claimed`.
- Claim twice for the same unlocked amount, or claim after transferring beneficiary rights to someone else.
- Cancel the schedule, make it irrevocable, signal milestones, or change `transferable`.
- Rewind the schedule clock (`last_time` high-water mark moves forward only).
- Pass a public account to `claim --to-private` through the SDK or LEZ backend (refused before submission by `AccountKind::Private` and wallet lookup).
- Drain more native LEZ from a token schedule's sponsor fee float than the creator's `deposit` plus any amounts later added via `TopUpFloat` (see [The fee float limit](#2-the-fee-float-limit)).

**Backed by:** `core/src/types.rs` (`effective_time`, `vested_at`, `claimable_at`), `core/src/ops.rs` (`claim`, `transfer_beneficiary`), `program/src/lib.rs` (`Instruction::ClaimAsOf`, `run_op`), `sdk/src/client.rs` (`claim_private`), `sdk/src/lez.rs` (`resolve_claim_destination`), `core/tests/unit.rs` (`claim_requires_beneficiary_and_reports_next_unlock`, `time_backwards_uses_a_high_water_mark`, `failed_operations_leave_no_new_state`), `sdk/tests/client.rs` (`claim_private_refuses_a_public_target`), `sdk/src/lez.rs` (`pr3_lez_rejects_private_claim_target_not_in_wallet_private_accounts`, `pr3_lez_client_claim_private_refuses_public_target_via_wallet_lookup`).

---

### Cancel authority

**Can do:**
- Cancel a cancelable schedule once. Unvested tokens (`total - vested_at_cancel`) return to the **creator** (never to the cancel authority).
- Convert a cancelable schedule to irrevocable (one-way).

**Cannot do:**
- **Cannot stop the creator from making the schedule irrevocable (V-10):** `MakeIrrevocable` accepts either `cancel_authority` or `creator`.
- Redirect the unvested refund or unused fee float to itself; the program always pays `state.creator`.
- Cancel an irrevocable schedule, cancel twice, or claw back tokens already vested at cancellation.
- Claim tokens, signal milestones, or transfer the beneficiary.
- Use a coarse clock granularity to round `now` down and take back already-vested tokens (`FIXED_GRANULARITY = 1` ms).

**Backed by:** `core/src/ops.rs` (`cancel`, `make_irrevocable`), `program/src/lib.rs` (`FIXED_GRANULARITY`, `Op::Cancel`, `pay`), `core/tests/unit.rs` (`cancel_twice_and_irrevocable_are_rejected`), `cli/tests/lifecycle.rs` (`create_batch_and_authorities`), `scripts/e2e.sh` (`cancel-by-creator`, `cancel-by-authority`).

---

### Milestone authority

**Can do:**
- Signal each milestone tranche index `0..tranches.len()` at most once, unlocking that tranche's fixed amount for the beneficiary.

**Cannot do:**
- Signal the same tranche twice (deterministic error `MilestoneAlreadySignalled`, code `18`).
- Signal an out-of-range index, signal on a non-milestone schedule, or signal after the schedule was cancelled.
- Claim, cancel, make irrevocable, or transfer the beneficiary.

**Backed by:** `core/src/types.rs` (`signalled` bitmap), `core/src/ops.rs` (`signal_milestone`), `core/tests/unit.rs` (`milestone_is_idempotent_and_authorised`), `core/tests/property.rs` (`a_second_milestone_signal_never_unlocks_twice`), `program/tests/events.rs` (`a_repeated_milestone_signal_is_refused`), `sdk/tests/reliability.rs` (`r4_signalling_a_milestone_twice_is_a_deterministic_error_and_never_unlocks_twice`).

---

### Any other account

**Can do:**
- Read all public on-chain schedule state `(S, V)`, config state `(C, V)`, and emitted `ProgramEvent` logs.
- Create new schedules for any beneficiary using its own funds (which appear in discovery only if backed by the canonical token program or native LEZ).
- *(Program version next, not deployed yet)* Top up an active sponsored token schedule's native LEZ fee float (`per_claim > 0`, `amount >= per_claim`) using its own LEZ via `TopUpFloat` while the schedule is not cancelled, not fully claimed, and not yet float-withdrawable by the creator (without mutating `Schedule` or `last_time`; top-ups are non-refundable to the payer and any residual float remains withdrawable by `schedule.creator`).

**Cannot do:**
- Claim, cancel, make irrevocable, signal a milestone, or transfer any schedule it has no role in (`NotBeneficiary` code 10, `NotCancelAuthority` code 11, `NotMilestoneAuthority` code 12).
- Forge a clock reply or internal message (`on_instruction` requires `input.is_authorized()`, `on_internal` requires `input.from_own_program()`, and `on_clock` requires `input.from == Some(clock::clock_actor())`).
- Initialize or overwrite `(C, V)` (requires `(V, V)` header-key authorization and empty pre-state).
- Spoof a token schedule with a fake token program (blocked on-chain by `AssertTokenProgram` code `24` and filtered out by all clients).
- Corrupt another schedule by sending concurrent claims (every schedule lives in its own PDA `(S, V)` with no mutable shared state).

**Backed by:** `program/src/lib.rs` (`handle`, `on_instruction`, `on_internal`, `on_clock`), `core/tests/unit.rs` (`failed_operations_leave_no_new_state`), `program/tests/events.rs` (`a_forged_clock_reply_as_a_root_call_is_refused`, `only_the_beneficiary_claims`, `r3_same_block_concurrent_claims_on_independent_schedules_preserve_states_and_balances`), `program/tests/config.rs` (`init_config_from_non_header_account_panics`, `init_config_second_call_panics`, `schedule_op_targeting_config_account_panics`, `assert_token_program_targeting_schedule_account_panics`).

---

### The sequencer

**Can do:**
- Order transactions, delay or censor inclusion, and include a transaction in a block that the network later un-does (reorgs).
- Stamp block header timestamps (V-02): Vest trusts the chain's block time, like any program on LEZ; not a Vest defect; no question is open with the LEZ team. A forward-stamped block lets a beneficiary unlock and claim a whole time-based schedule early via `ClaimAsOf` (and permanently raises `last_time` so a later `Cancel` refunds 0); a backward-stamped block makes the clock actor return a low value in the following block, so a `Cancel` runs at `max(low, last_time) = last_time` and claws back tokens that vested since the last operation.
- Observe all public transaction data: sender, schedule id, claim amount, timestamp, `to_private` flag, and one-time blinded alias.
- Execute a public transaction that reverts and still charge its gas fee.

**Cannot do:**
- Forge a user signature or alter schedule rules inside the zkVM program (every state change is checked by the vesting guest ELF).
- Steal funds from `(S, native)` or `(S, T)` without a valid authorized transition from `(S, V)`.
- Learn which private account owns a private claim's one-time alias `P.blinded(o)` or trace private moves after the claim.
- Trick Vest into accepting a wrong chain or zone: clients verify `getZoneId` against the pinned profile `zone_id` before signing.
- Trick a schedule into double-paying on a backward clock step: `Schedule.last_time` is a monotonic high-water mark so already-claimed tokens are never paid twice (note: this prevents double payment only; it does not prevent an under-timed `Cancel` from reclaiming vested-but-unclaimed tokens, see V-02).

**Backed by:** `core/src/types.rs` (`effective_time`), `program/src/lib.rs` (`Internal::ClaimAsOf` `.timestamp_window(as_of..)`), `sdk/src/lez.rs` (`verify_zone`, `check_batch_simulation_revert`, `poll_for_tx_finality`, `TX_FINALITY_DEPTH`), `core/tests/unit.rs` (`time_backwards_uses_a_high_water_mark`), `sdk/src/lez.rs` (`poll_for_tx_finality_handles_included_gone_re_included_and_final_at_6_blocks`, `batch_simulation_revert_refuses_submission_with_clear_message`).

---

### An indexer

**Can do:**
- Read and index all public on-chain schedule parameters, public claim amounts, timestamps, cancellations, milestone signals, and transfers (`getEvents` / `getAccountView`).
- Link every schedule and every claim event to the schedule's public beneficiary address.
- Lag behind chain head by finality, drop events (as a standalone sequencer with mocked Bedrock does), or go offline.

**Cannot do:**
- Modify chain state or authorize any transaction.
- Determine which private account holds privately claimed tokens or trace post-claim private transfers.
- Fool Vest clients into hiding or faking schedule state: Vest reads schedule state directly from `(S, V)` via `getAccountView` and verifies canonical token config `(C, V)` on chain.

**Backed by:** `program/src/lib.rs` (`VestingEvent` never carries a private address), `sdk/src/lez.rs` (`fetch_on_chain_config_with_client`, `list_checked`), `docs/EVENTS.md`, `program/tests/events.rs` (`f6_every_transition_emits_its_response_event_covering_all_event_kinds`).

---

### A hostile wallet folder on disk

**Can do:**
- Supply corrupted or tampered `storage.json` / `wallet_config.json`, point to a wrong chain or zone, or hold keys controlled by an attacker if the user knowingly opens an untrusted folder.
- Cause a wrong-password or malformed-storage error when opened.
- Corrupt wallet state if another app or CLI writes to the exact same folder at the same time as Vest (Vest warns never to share an open wallet folder concurrently).

**Cannot do:**
- Cause Vest to save the user's password to `settings.json`, logs, or error text (the password lives in memory only inside the `vesting` module, is stripped/redacted from error text, and is dropped on restart, `close_wallet`, or switching signers).
- Bypass Vest's zone check or canonical token program check: Vest checks `getZoneId` against the profile and checks `(C, V)` before sending token transactions.
- Send a transaction without showing Vest's confirmation sheet first (in wallet-folder mode, every write is confirmed in Vest UI before `wallet_send_start` or `claim_private_start` runs).
- Force a private claim to a public account: `LezBackend` checks `resolve_claim_destination` against the wallet's own private accounts before building or sending the transaction.

**Backed by:** `miniapp/module/core/src/lib.rs` (`configure`, `close_wallet`, `classify_wallet_error`, `classify_wallet_decrypt_error`), `sdk/src/lez.rs` (`verify_zone`, `resolve_claim_destination`), `miniapp/module/core/src/tests.rs` (`close_wallet_and_switch_to_names_drop_password_and_wallet`, `wallet_error_classification_and_home_expansion`, `pr3_lez_rejects_private_claim_target_not_in_wallet_private_accounts`).

---

### Another app in Basecamp

**Can do:**
- Read public on-chain schedule state from the network, like any public observer.
- If another app implements the Names Wallet SDK, offer itself as a signer (when more than one wallet module is installed, Vest asks the user once which wallet to use).
- Call exported remote methods on Basecamp's module bus if Basecamp grants IPC access to another module.

**Cannot do:**
- Read private keys from Names Wallet through Vest: when Vest uses Names Wallet, keys stay inside Names Wallet and every signature requires the user's approval on Names Wallet's own screen.
- Read a wallet-folder password from Vest's `settings.json` on disk (it is never persisted) or from Vest's `settings()` JSON response (it returns only `has_password: bool`, never the password string).
- Make Vest import or display a spoofed non-canonical token schedule or push an untrusted token ELF into Names Wallet: `discover.rs`, `NamesBackend`, and `LezBackend` verify `asset.program == canonical_token_program` and `(C, V)` before importing or building any call.

**Backed by:** `miniapp/module/core/src/lib.rs` (`settings`, `close_wallet`), `miniapp/module/core/src/discover.rs`, `miniapp/module/core/src/names_backend.rs`, `miniapp/module/core/src/tests.rs` (`close_wallet_and_switch_to_names_drop_password_and_wallet`, `check_token_names_the_earlier_token_program_for_an_earlier_token`).

---

## 2. The fee float limit

Token schedules may include an optional native LEZ fee float (`Sponsor { deposit, per_claim }`) held in `(S, native)` to help pay for private token claims (`program/src/lib.rs`, `docs/IDL.md`).

- On LEZ v0.4.1, the vesting program cannot tell a one-time blinded alias of a private account from a public account the beneficiary signs for (both are 32-byte account ids).
- Because `to_private` is stated by the claimant, a beneficiary can send a `ClaimAsOf { to_private: true }` to a public account they control and draw `min(per_claim, float)` as plain native LEZ, repeating this with small claims.
- **Bound on loss (P-10):** the creator's maximum loss is strictly capped by the `deposit` the creator chose at schedule creation; anything others later add via `TopUpFloat` can be drawn the same way (total drawable is `deposit + top-ups`). Size `deposit` as `expected_private_claims × fee`.
- **Refund of remainder, top-up, and stuck-float fix (V-04, P-01, P-02, P-03, P-09):** once nothing more can ever be claimed (`claimed >= total`, or `claimed >= vested_at_cancel` after cancel), any unused float in `(S, native)` returns automatically to the creator in the same transaction (`program/src/lib.rs`, emitting `FloatRefunded` in program version next). On the currently deployed `Ag79c…` binary, if a schedule is cancelled with vested tokens left unclaimed or if the beneficiary never makes the final claim, no instruction lets the creator withdraw the float or top it up. **In program version next (not deployed yet):**
  - `Instruction::TopUpFloat { schedule, amount }` lets any payer add native LEZ (`amount >= per_claim`, refusing dust top-ups under `per_claim`, code `33`) to an active sponsored token schedule (`per_claim > 0`) with checked addition (`FloatToppedUp` event), reading the clock at 1 ms to refuse cancelled (`34`), fully claimed (`35`), or already float-withdrawable (`36`) schedules, while never mutating `core::Schedule` (including `last_time`) or touching native vesting escrows. Top-ups are non-refundable to the payer; any unused remainder belongs to `schedule.creator`.
  - `Instruction::WithdrawFloat { schedule }` lets `schedule.creator` (the float's initial funder and sole recorded creator authority) withdraw the entire remaining float for the one case the automatic refund on the last claim cannot cover: tokens left unclaimed for more than 365 days (`FLOAT_WITHDRAW_DELAY_MS = 31,536,000,000` ms, owner's P-01 rule):
    1. uncancelled time-based schedule (`Linear`, `CliffLinear`) with effective time strictly more than 365 days past `end`, whatever is unclaimed, OR
    2. cancelled schedule with unclaimed vested tokens and effective time strictly more than 365 days after `CancelRecord.at`, OR
    3. uncancelled `Milestone` schedule (which has no `end`) with effective time strictly more than 365 days after `Schedule.last_time` (the last state change recorded on the schedule: creation, milestone signal, claim, transfer, or make-irrevocable; `TopUpFloat` does not advance `last_time`).
    *(The float already goes back to the creator automatically in the final claim's own transaction — and immediately on a zero-vested cancel — so "withdraw after full claim" and "withdraw after cancel once the vested part is claimed" never happen as separate withdrawals; a `WithdrawFloat` sent afterwards gets `NoFloatToWithdraw`, code `29`. The on-chain predicate keeps the finished-schedule arms unchanged as defensive bounds.)*
    It emits `FloatWithdrawn`, zeroes `float`, never touches `(S, T)` token escrow or `core::Schedule`, never runs on native schedules, and preserves the existing automatic refund on final claim and zero-vested cancel.
  - **Consequence for beneficiaries & existing schedules (P-01 — fixed by owner's rule):** the creator can no longer sweep the fee float right after cancelling a schedule while vested tokens are unclaimed, nor 30 days after `end`. The beneficiary retains fee sponsorship for their remaining vested tokens for a full 365 days after `end` (or after `CancelRecord.at` on a cancelled schedule, or after the last schedule state change on a milestone schedule). Only if tokens remain unclaimed after that full 365-day window can the creator reclaim the unused float (vested tokens themselves stay claimable forever, with 0 float draw). Because the upgraded program loads in place at the same program id, this rule applies uniformly to existing and new sponsored token schedules.
  - **In-flight private claim race (P-02):** because LEZ v0.4.1 requires every public-to-private cross-boundary message at inclusion to match the message the private claim's proof predicted, a creator's `WithdrawFloat` or a `TopUpFloat` landing while a private claim proof is in flight (when `float < per_claim` at proving time) can make that claim fail once (`CrossMessageMismatch`). No funds move and the claim is retried with a fresh proof. Refusing top-ups below `per_claim` prevents 1-unit dust griefing and ensures any top-up moves `float` immediately to `>= per_claim`, where further top-ups cannot change `draw = min(per_claim, float) = per_claim`.
  - **Float event completeness (P-09):** in program version next, every float change after creation emits a dedicated event: `FloatToppedUp` (tag `6`), `FloatWithdrawn` (tag `7`), `FloatDrawn` (tag `8`, emitted alongside `Claimed` whenever a private token claim draws `draw > 0`), and `FloatRefunded` (tag `9`, emitted alongside `Claimed` or `Cancelled` whenever the automatic remainder refund runs).
- **`to_private` event flag (V-04):** `Event::Claimed { to_private, .. }` records what the claimant declared, not cryptographic proof that the destination is shielded. Indexers must not treat `to_private: true` as proof of a private claim (and on native schedules the flag has no on-chain effect).

---

## 3. The write-once config

Token schedules are restricted to one canonical token program pinned on chain in the singleton config PDA `(C, V)`, where `C = PDA(V, SHA256("/RFP017/vesting/config/v1"))` (`program/src/lib.rs:12-15, 215, 235-237`; design in [`docs/CANONICAL-TOKEN-DESIGN.md`](CANONICAL-TOKEN-DESIGN.md)).

- **Clock lag between clock-read operations and `ClaimAsOf` (V-11):** the LEZ clock actor holds the **previous** block's timestamp, whereas `ClaimAsOf`'s validity window (`as_of`) is checked against the **including** block's timestamp. A `Cancel` (which reads the clock actor) is therefore timed up to one block interval behind a hand-built `ClaimAsOf` in the same block, in the creator's favour (Vest's SDK sets `as_of` from the clock actor and does not use the lead).
- **Write-once bootstrap and `InitConfig` pin limits (V-13):** only the program's own header key `(V, V)` can call `Instruction::InitConfig { token_program }`, and only while `(C, V)` is empty. A second call panics (`"vesting: config already initialized"`). Zero, self, native, and clock addresses are rejected, but `InitConfig` cannot inspect the target program's loader header on chain to confirm it is a deployed, immutable token program; a wrong id permanently disables token schedules on that deployment (failing closed). Operators must verify the target token program's header (image id and immutability flag) on chain before and after `InitConfig` (`deploy/RUNBOOK.md`, "Before mainnet").
- **No front-running:** nobody without `V`'s signing key can authorize `(V, V)`.
- **Fail closed:** every token `Create`, `Claim`, `ClaimAsOf`, and `Cancel` sends a read-only `Internal::AssertTokenProgram` message to `(C, V)` before any external token CPI. If `(C, V)` is uninitialized or does not match, the transaction panics with `vesting error 24` and reverts atomically.
- **Read-only during normal use:** `AssertTokenProgram` returns `Response::keep_state()`, so `(C, V)` adds zero mutable shared state. Native LEZ schedules never touch `(C, V)`.
- **Type separation:** `ConfigState.tag = 0xC0` cannot collide with `ScheduleState.version = 1`, and `load` / `load_config` check the receiver address against `config_address(&V)`.
- **Current testnet pin:** `Ag79c…` is pinned to `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` (`init-config` tx `c19bbbee…d611`, block `12614`). All clients (SDK, CLI, Basecamp module/UI, web viewer) also pin `programs.token` in `networks/lez-testnet.json` and fail closed on mismatch.
- **Updatability note (V-01, V-12):** while `V` remains updatable in `program_loader`, the holder of `V`'s upgrade key could replace the guest binary itself and move every escrowed balance and fee float. In addition, the SDK currently mentions `(caller, escrow)` as a signer on self-directed public claims and `(creator, escrow)` / `(creator, native)` as signers on cancels when the creator's key is in the wallet (`sdk/src/lez.rs`, V-12); the deployed program does not use those extra grants, but while `V` is updatable they widen what a hostile replacement could spend. Locking `V` immutable in `program_loader` freezes both the program and `(C, V)` permanently.

**Backed by:** `program/tests/config.rs` (all 19 tests), `sdk/src/lez.rs` (`fetch_on_chain_config_with_client` tests), `scripts/e2e.sh` (`init-config-*`, `create-token-rogue`).

---

## 4. A block the network un-does (6-block wait)

On LEZ v0.4.1 testnet, a transaction can appear in a block that the network later un-does (a chain reorg) before it is re-included in a later block.

- **6-block finality wait:** `sdk/src/lez.rs` defines `TX_FINALITY_DEPTH = 6` and `poll_for_tx_finality`. After a transaction is seen in block `B`, Vest keeps checking until chain tip reaches `B + 6` (`confirmations >= 6`).
- **Reorg handling:** if a previously included transaction disappears from blocks (`NotInBlock`), Vest moves its status back to `Pending` instead of treating it as confirmed, and keeps watching until it is re-included and reaches 6 confirmations. Transient RPC errors do not falsely flip an included transaction back to `Pending`.
- **Never send twice:** `rpc_guard` (`tx_hash_hook`) checks `getTransaction` before retrying a write, and Vest's background senders track the submitted transaction hash so a slow block never causes a duplicate send.
- **Time high-water mark:** if a reorg or clock jitter causes a timestamp to move backwards, `Schedule.effective_time(t) = t.max(self.last_time)` (`core/src/types.rs:97-99`) prevents double-vesting or rewinding.

**Backed by:** `sdk/src/lez.rs` (`TX_FINALITY_DEPTH`, `poll_for_tx_finality`, test `poll_for_tx_finality_handles_included_gone_re_included_and_final_at_6_blocks`), `core/tests/unit.rs` (`time_backwards_uses_a_high_water_mark`).

---

## 5. What is public on a private claim

When a beneficiary claims to a private account (`ClaimAsOf { to_private: true }`), privacy covers the destination account and post-claim activity, not the schedule itself (`docs/RFP-017.md`, `sdk/src/words.rs`).

**Visible on-chain (public):**
- All schedule parameters: creator, beneficiary address, token, total amount, schedule kind, cliff/start/end dates or milestone tranches, cancelable/transferable flags, authorities.
- Every claim event: claim amount, effective timestamp, running `claimed_total`, `to_private: true` flag, and schedule address.
- The public account that signed the claim and paid the network fee (and any native LEZ fee draw from a sponsor float).

**Not recorded in public on-chain state:**
- Which private account holds the claimed tokens (the program credits a one-time blinded alias `P.blinded(o)` whose opening `o` stays inside the claimant's local ZK proof; only the beneficiary's wallet can link it to `P`).
- Any subsequent movements of the claimed tokens after they reach the private account.

Before every private claim, the CLI (`cli/src/main.rs`) and Basecamp mini-app (`miniapp/module/core/src/lib.rs`, `miniapp/qml/Main.qml`) display this disclosure from `sdk/src/words.rs` (`privacy_disclosure`) and require explicit confirmation.

**Backed by:** `sdk/src/words.rs` (`privacy_disclosure_names_public_fee_and_one_time_address`), `cli/tests/lifecycle.rs` (`private_claim_needs_confirmation_and_prints_disclosure`), `miniapp/module/core/src/tests.rs` (`pre_claim_summary_includes_privacy_disclosure_for_private_target`).

---

## 6. The two signers

Vest opens in read-only mode with no wallet required. To sign transactions, the user chooses one of two signers:

1. **Names Wallet (default when installed):**
   - Keys stay inside the separate Names Wallet app. Vest never sees a private key or password.
   - Every transaction opens Names Wallet's own independent approval screen showing what will be signed and the network fee.
   - Private claims are proven inside Names Wallet (`0.20+`).
2. **LEZ wallet folder (built-in, no other app needed):**
   - Vest's `vesting` core module opens a local LEZ v0.4.1 wallet folder (for example `~/.lee/wallet`) directly.
   - The folder's password stays in memory only inside the `vesting` module. It is never written to `settings.json`, logs, or error messages.
   - Restarting Basecamp or Vest locks the folder again; pressing **Stop using this folder** (`close_wallet`) or switching back to Names Wallet drops the opened wallet and clears the password from memory.
   - Every write shows Vest's own confirmation sheet first (with simulated fee, gas check, and privacy disclosure for private claims) and runs on a background thread (`wallet_send_start` / `claim_private_start`).
   - **Operational rule:** never use the same wallet folder in another app or CLI at the same time as Vest, or concurrent writes to `storage.json` can corrupt wallet state.

**Backed by:** `miniapp/module/core/src/lib.rs`, `miniapp/module/core/src/names_backend.rs`, `miniapp/module/core/src/tests.rs` (`close_wallet_and_switch_to_names_drop_password_and_wallet`, `wallet_error_classification_and_home_expansion`).

---

## 7. One token per account and the fixed account per owner and token

These rules come from Logos's official 0.4 token program (`FWX7CE…`) and ATA program (`CvZx4r…`), not from Vest alone:

- **One token per account:** each public token holding account holds at most one token definition. Sending a different token to an account that already holds another token fails on chain.
- **One fixed account per owner and token:** each `(owner, token)` pair has one deterministic Associated Token Account (ATA) derived under `programs.ata` (`CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ`) via `ata_core::compute_ata_seed(token_program, owner, definition)`.
- **Public claims:** Vest resolves the destination with `resolve_token_account` (`sdk/src/lez.rs`): (a) the beneficiary account if it already holds that token, (b) the beneficiary's fixed account (ATA) if it exists, (c) another ordinary wallet account holding that token, else (d) the beneficiary's fixed account (created once via `ata_core::Message::Create` before the first claim).
- **Paying out (`Create`):** a fixed account (ATA) is a PDA with no signing key of its own, so it cannot sign a token `Transfer` directly inside `Instruction::Create`. Creators fund token schedules from an ordinary wallet account that holds the token.

**Backed by:** `sdk/src/lez.rs` (`derive_token_account`, `encode_ata_create`, `resolve_token_account`), `sdk/src/lez.rs` tests (`resolve_token_account_uses_owner_else_ata_else_wallet_holding_else_fixed_ata`, `derive_token_account_is_deterministic_and_encodes_ata_create`), `sdk/tests/client.rs` (`client_token_account_for_routes_default_public_token_claims_and_creates_ata`).

---

## 8. Sink addresses and locked funds (V-05)

None of these lets a third party steal funds, but mistakes can lock funds permanently on the deployed program:

- **Claim to the schedule itself (`to == S`):** the deployed program does not check `to != S`. A claim whose destination is `S` debits and credits the same escrow while advancing `claimed`, locking those tokens in escrow permanently.
- **Unsignable beneficiary:** the deployed program does not reject a zero beneficiary, `S` itself, or a derived account with no signing key (such as a fixed token account / ATA or program/config account). On an irrevocable schedule, the entire total is locked permanently. The same applies to `TransferBeneficiary`.
- **Stray deposits:** anyone can transfer native LEZ to `(S, native)` or canonical tokens to `(S, T)` outside `Create`. Vest pays out strictly by its own counters (`total`, `claimed`, `float`), so stray deposits can never be withdrawn (they do not harm the schedule).
- **Unsignalled irrevocable milestone:** the escrowed tokens are locked by design if the milestone authority never signals. In program version next, any remaining fee float on a milestone schedule becomes withdrawable by the creator once more than 365 days (`FLOAT_WITHDRAW_DELAY_MS`) have elapsed since the schedule's last recorded state change (`Schedule.last_time`).

**SDK, CLI, and on-chain guards:**
- **SDK and CLI (active now):** `sdk/src/lez.rs` (`check_sink_beneficiary`, `check_sink_claim_destination`), `sdk/src/client.rs`, and `cli/src/main.rs` refuse `beneficiary == 0`, `beneficiary == S`, `beneficiary` equal to Vest's own program/config/token/ATA/system accounts, and any claim with `destination == S` or `0`, and warn when creating an irrevocable schedule.
- **Program version next (not deployed yet):** `core/src/ops.rs` and `program/src/lib.rs` enforce on-chain sink guards at `Create`, `TransferBeneficiary`, `Claim`, and `ClaimAsOf`: refusing a beneficiary or destination equal to the zero address, the schedule's own account `S` (covering `(S, V)`, `(S, native)`, and `(S, T)`), or the program's config PDA `C` with `SinkBeneficiary` (code `31`) and `SinkDestination` (code `32`).
- **Documented on-chain limit:** on LEZ v0.4.1 an arbitrary 32-byte `AccountId` carries no signability metadata, so the program intentionally does **not** attempt to detect general "unsignable" accounts (such as another program's PDA, another schedule `S' != S`, a token definition, or a key nobody holds; moreover, an ATA is a valid public claim destination even though it has no signing key). Clients and wallets remain responsible for verifying human-supplied addresses.
