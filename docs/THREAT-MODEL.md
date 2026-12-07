# Vest — Threat Model (RFP-017)

Audit-ready threat model for the Vest vesting program (`program/`), pure rules crate (`core/`),
Rust SDK (`sdk/`), CLI (`cli/`), Basecamp module (`miniapp/module/core/`), and reproducible guest
builds (`methods/`, `deploy/`), targeting LEZ v0.4.1.

## 1. Scope and System Overview

Vest locks native LEZ or LEZ 0.4 fungible tokens inside per-schedule Program Derived Accounts
(`S = PDA(V, SHA256("/RFP017/vesting/schedule/v1" || creator || nonce))`) governed by a single
on-chain program `V`. All vesting arithmetic and state-transition rules live in `vesting-core`
(`core/src/`); `vesting-program` (`program/src/lib.rs`) is a thin shell that authenticates callers,
reads the on-chain clock actor, stores `ScheduleState` in `(S, V)`, emits one `ProgramEvent` per
transition, and performs custody transfers from `(S, native)` or `(S, T)`.

Recipients may claim vested funds either to their public account or directly to a one-time blinded
alias `P.blinded(opening)` of a private (shielded) account via `Instruction::ClaimAsOf`.

## 2. Assets

| Asset | Where it lives | Security property required |
| --- | --- | --- |
| **Escrowed native LEZ** | `(S, native)` per schedule | Conservation (`claimed + refund + remaining == total`); released only to the current beneficiary (vested portion) or creator (unvested cancel refund). |
| **Escrowed 0.4 tokens** | Token holding `(S, T)` per schedule | Same conservation and release rules as native LEZ, via the token program `T`. |
| **Sponsor floats** | `(S, native)` on token schedules | Conservation (`drawn + refunded + float == deposit`); non-negative; unused remainder refunded to creator exactly once when nothing more can be claimed. |
| **Schedule terms & state** | `(S, V)` (`ScheduleState` / `core::Schedule`) | Integrity and immutability of fixed terms (`total`, `kind`, `transferable`, `creator`, `token`, authorities), one-way `cancelable` (`true -> false`), monotonic `claimed` and `last_time`, idempotent milestone bitmap. |
| **Privacy of claim destination** | Off-chain wallet opening `o` & blinded alias `P.blinded(o)` | Neither the creator nor chain observers learn which private account `P` received a private claim or trace post-claim movements. Schedule terms, beneficiary address, claim amounts, and timestamps are intentionally public (RFP-017 Privacy Architecture). |

## 3. Actors

| Actor | Capabilities | Trust assumption |
| --- | --- | --- |
| **Creator** | Funds escrow (and optional sponsor float), sets schedule terms and optional distinct authorities, receives cancel refunds and unused sponsor float; may call `MakeIrrevocable`. | Untrusted after creation: may try to claw back vested tokens, cancel irrevocable schedules, point to a malicious token program, or spam dust schedules. |
| **Beneficiary** | Claims vested funds (public or private); transfers beneficiary rights if `transferable == true`. | Untrusted: may try to claim before cliff/signal, over-claim, double-claim in the same block, drain sponsor float via fake private claims, or front-run an OTC transfer with a claim. |
| **Cancel authority** | Defaults to creator; may be delegated. Calls `Cancel` and `MakeIrrevocable`. | Trusted only with cancellation power while `cancelable == true`; must not revoke already-vested tokens or re-cancel. |
| **Milestone authority** | Defaults to creator; may be delegated. Calls `SignalMilestone`. | Trusted with qualitative milestone approval; must not double-unlock a tranche or signal after cancellation. |
| **Sponsor** | Creator funding `(S, native)` float for token schedule private-claim fees (`Sponsor { deposit, per_claim }`). | Untrusted beyond initial deposit; cannot claw back float early except via schedule completion or cancellation. |
| **Sequencer** | Orders transactions within blocks, sets block timestamps, includes or omits transactions. | Semi-trusted for liveness and honest timestamp bounds per LEZ consensus; untrusted for state integrity (cannot forge signatures, clock replies, or zk proofs). |
| **Upgrade-key holder** | Holds the LEZ program-loader header key on updatable deployments (loader flag 0). | **Fully trusted while updatable**: can replace the guest ELF at `V` and arbitrarily rewrite custody rules. |
| **Malicious token program** | Arbitrary program account supplied as `Asset::Token { program, definition }` by a creator. | Untrusted / adversarial: may misreport balances, revert claims/cancels, or abuse any grant forwarded to it. |

## 4. Trust Boundaries

1. **Client / SDK / Wallet <-> LEZ RPC & Sequencer**:
   Clients construct transactions, enforce local pre-checks (`vesting-core`), verify `getZoneId`
   against a pinned `zone_id`, check private-vs-public account kinds against local wallet keys, and
   display pre-claim fee summaries and privacy disclosures. A malicious RPC can lie about reads or
   drop transactions, but cannot forge signatures or bypass on-chain program checks.
2. **External Caller `(X, V)` <-> Schedule Actor `(S, V)`**:
   Root calls enter `on_instruction` on `(X, V)`, which asserts `input.is_authorized()` and forwards
   `Internal` to `(S, V)`. `(S, V)` takes the authenticated caller strictly from `input.from`
   (executor-populated), never from untrusted payload fields.
3. **Schedule Actor `(S, V)` <-> LEZ Clock Actor**:
   Clock-reading operations persist `Pending` in `(S, V)` and send `ReadTimestamp`. `handle` routes
   to `on_clock` only when `input.from == Some(clock::clock_actor())`; `Pending` is consumed in the
   same transaction.
4. **Schedule Actor `(S, V)` <-> External Token Program `T` & Native Token Program**:
   `(S, V)` authorizes escrow transfers out of `S` solely by attaching `schedule_seed(&creator, &nonce)`
   to targeted `SyncMessage`s. On private token claims, `grants_over` forwards only the caller's
   grant over `Actor::new(to, T)` to `InitializeHolding`, never grants over `S` or native LEZ.
5. **Client <-> LNS Registry**:
   LNS names are resolved client-side (`sdk/src/names.rs`) to 32-byte addresses before signing; the
   on-chain vesting program sees only raw `AccountId`s.

## 5. Threat Analysis

### Summary Matrix

| ID | Threat | Status |
| --- | --- | --- |
| T1 | Upgrade-key compromise / unilateral program upgrade | **open** |
| T2 | Non-canonical / malicious token program | **open** |
| T3 | Clock manipulation and timestamp drift | **partly** |
| T4 | Griefing via dust schedules | **partly** |
| T5 | Sponsor float exhaustion and public-alias drain | **partly** |
| T6 | Private-claim linkability (amount, timing, beneficiary correlation) | **partly** |
| T7 | Front-running a beneficiary transfer / claim-vs-cancel race | **partly** |
| T8 | Transaction and state-transition replay | **mitigated** |
| T9 | Unauthorized caller / privilege escalation | **mitigated** |
| T10 | Forged clock reply or pending-state hijacking | **mitigated** |
| T11 | Integer overflow, underflow, or rounding overpay | **mitigated** |
| T12 | Public/private account confusion on claim or role assignment | **mitigated** |
| T13 | LNS name spoofing / stale resolution | **partly** |
| T14 | Prover / zkVM soundness (RISC Zero version) | **mitigated** |

---

### T1 — Upgrade-key compromise / unilateral program upgrade
- **Description:** Current testnet (`H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN`) and demo
  deployments are updatable (program-loader header flag 0). Whoever controls the header key in the
  deploying wallet can replace `vesting_guest` with arbitrary code.
- **Impact:** Critical — total theft or permanent freeze of all escrowed native LEZ, tokens, and
  sponsor floats across every schedule under `V`.
- **Mitigation in code:**
  - `sdk/src/lez.rs:LezBackend::deploy` supports `--immutable` to lock the program loader header at
    deploy time.
  - `deploy/repro-build.sh` builds `vesting_guest` inside a digest-pinned RISC Zero Docker builder
    and outputs `expected-image-ids.txt`; `cli/src/main.rs:execute_with` (`Command::ImageId`) and
    `sdk/src/lez.rs:image_id` verify guest ELF image IDs offline against the on-chain header.
- **Covering tests / evidence:** `deploy/repro-build.sh` (two independent CI runners verified the
  same image ID in `docs/live/testnet-041-20261206.md`).
- **Status:** **open** — the current testnet deployment remains updatable while milestone 3 audit
  review is in progress; finality (immutable deployment or multisig/governance upgrade key) is a
  milestone 3 release decision.

### T2 — Non-canonical / malicious token program
- **Description:** `Instruction::Create` accepts any `Asset::Token { program, definition }` chosen
  by the creator without checking `program` against an on-chain or client allowlist. A malicious
  token program could fake balances at creation, revert claims or cancels, or abuse the `holding`
  actor grant forwarded during a private token claim (`InitializeHolding`).
- **Impact:** High for token-schedule recipients — forged/unclaimable schedules, denial of claim, or
  unwanted state mutation on `Actor::new(alias, malicious_program)` during `InitializeHolding`.
  Native LEZ escrows of other schedules remain isolated because `program/src/lib.rs:grants_over`
  only forwards grants matching `Actor::new(to, program)` and never forwards `S`'s PDA seed to the
  malicious program except for `Actor::new(S, program)`.
- **Mitigation in code:**
  - Partial isolation: `program/src/lib.rs:grants_over` and `program/src/lib.rs:run_op` restrict
    forwarded grants strictly to `Actor::new(to, program)`.
  - `sdk/src/network.rs:default_profile` pins the canonical testnet token program in network
    profiles, but neither `program/src/lib.rs:on_instruction` nor `sdk/src/lez.rs:LezBackend::load`
    yet refuses schedules whose `Asset::Token.program` differs from the canonical token program.
- **Covering tests:** `program/tests/events.rs:claim_as_of_private_token_forwards_holding_grant`
  verifies grant scoping to the single holding actor. No allowlist-rejection test yet.
- **Status:** **open** — canonical token-program restriction is planned for milestone 3 and not yet
  implemented in program or clients.

### T3 — Clock manipulation and timestamp drift
- **Description:** The sequencer supplies block timestamps, and LEZ canonical time can step
  backwards between blocks. An attacker or colluding sequencer could try to exploit backwards clock
  steps (to double-claim or inflate a cancel refund), coarse clock read granularity (rounding "now"
  down on cancel to claw back vested tokens), future `ClaimAsOf` timestamps, or forged clock
  replies.
- **Impact:** Medium to High — early unlock, underpayment on cancel, or over-claim if unmitigated.
- **Mitigation in code:**
  - Monotonic high-water mark: `core/src/types.rs:Schedule::effective_time` computes
    `t.max(self.last_time)` on every transition (`core/src/ops.rs:claim`, `cancel`,
    `make_irrevocable`, `signal_milestone`, `transfer_beneficiary`), so backwards clock steps never
    reduce `vested_at` or re-enable claimed tranches.
  - Fixed 1 ms granularity: `program/src/lib.rs:on_instruction` uses `FIXED_GRANULARITY = 1` for
    `Create`, `Cancel`, `MakeIrrevocable`, `SignalMilestone`, and `TransferBeneficiary`, preventing
    cancel from rounding "now" downwards.
  - Consensus lower bound on `ClaimAsOf`: `program/src/lib.rs:on_internal` attaches
    `.timestamp_window(as_of..)` so blocks with `timestamp < as_of` cannot include the claim.
  - Backwards-clock liveness: `sdk/src/lez.rs:LezBackend::send_op` passes `raw_now.min(event.at)`
    as `as_of` so `.timestamp_window(as_of..)` remains immediately valid while on-chain `claim`
    still applies `effective_time`.
  - Clock sender authentication: `program/src/lib.rs:handle` accepts clock replies only when
    `input.from == Some(clock::clock_actor())`.
- **Covering tests:**
  - `core/tests/unit.rs:time_backwards_uses_a_high_water_mark`
  - `core/tests/property.rs:time_backwards_never_lowers_claimable`
  - `core/tests/property.rs:clock_boundaries_and_u64_extremes_never_panic_or_overpay`
  - `sdk/tests/client.rs:claim_passes_raw_clock_as_of_when_clock_steps_backwards`
  - `program/tests/events.rs:a_forged_clock_reply_as_a_root_call_is_refused`
- **Status:** **partly** — backwards time, granularity abuse, forged clock replies, and future
  `as_of` are mitigated; residual sequencer forward-timestamp drift within LEZ consensus bounds
  remains a platform trust assumption.

### T4 — Griefing via dust schedules
- **Description:** Any funded account can call `Instruction::Create` (in batches of up to
  `MAX_BATCH = 140`) with `total = 1` targeting a victim's `beneficiary` address, flooding
  off-chain schedule discovery (`miniapp/module/core/src/discover.rs`) and UI lists with worthless
  schedules.
- **Impact:** Low to Medium — UI clutter and slower client discovery scans; no loss of funds and
  no interference with legitimate schedules on chain.
- **Mitigation in code:**
  - Per-schedule PDA isolation: `program/src/lib.rs:schedule_address` isolates every schedule into
    its own `(S, V)` account with zero shared global state.
  - Bounded state and batch size: `core/src/ops.rs:validate` enforces `total > 0` and
    `tranches.len() <= MAX_TRANCHES` (32); `program/src/lib.rs:on_instruction` and
    `core/src/ops.rs:create_batch` enforce `schedules.len() <= MAX_BATCH` (140).
  - Economic deterrence: every dust schedule pays LEZ execution + storage fees (~709k units per
    single native schedule on v0.4.1 testnet, `docs/COSTS.md`).
- **Covering tests:**
  - `sdk/tests/reliability.rs:r3_interleaved_claims_on_two_schedules_do_not_cross_effect`
  - `program/tests/derivation.rs:r3_schedule_derivation_never_collides_for_one_creator`
  - `sdk/tests/adversarial.rs:refusal_code_01_zero_total`, `refusal_code_04_too_many_tranches`,
    `refusal_code_07_batch_too_large`
- **Status:** **partly** — on-chain isolation and transaction fees prevent protocol DoS; client-side
  dust-filtering / hiding in Basecamp UI and `discover.rs` is not yet implemented.

### T5 — Sponsor float exhaustion and public-alias drain
- **Description:** On token schedules, a creator can deposit a native-LEZ fee float (`Sponsor {
  deposit, per_claim }`) held in `(S, native)`. Two risks exist:
  1. Accounting bugs could underflow `float`, strand leftover LEZ after completion/cancel, or refund
     the float twice.
  2. Because `to_private` is caller-declared and LEZ v0.4.1 does not let a program distinguish a
     blinded private alias from a public account the beneficiary authorizes, a malicious beneficiary
     can send repeated small claims with `to_private = true` to a public account they control and
     extract the entire `deposit` as plain LEZ (exhausting the float early).
- **Impact:** Low to Medium — financial exposure is strictly bounded by the creator's `deposit`
  (already budgeted for that beneficiary's fees); schedule token escrow is never affected.
- **Mitigation in code:**
  - Bounded draw and exact settlement: `program/src/lib.rs:run_op` computes
    `let draw = s.per_claim.min(s.float); s.float -= draw;` (never underflows, gracefully handles
    exhausted float) and refunds `s.float` to `creator` then sets `s.float = 0` once
    `next.claimed >= claimable_ever` (never refunds twice, never strands unused float).
  - Native schedules cannot attach a sponsor: `program/src/lib.rs:on_instruction` asserts
    `sponsor.is_none()` on `Asset::Native`.
  - Documented guidance in `docs/IDL.md` ("Known limit: the token fee float"): size `deposit` as
    `expected_private_claims * per_claim`.
- **Covering tests:**
  - `core/tests/property.rs:token_sponsor_float_conserves_deposit_never_underflows_or_refunds_twice`
  - `scripts/e2e.sh` (`create-token`, `claim-token-private`, `cancel-token`, `claim-token-rest`)
- **Status:** **partly** — float conservation, non-negativity, and single-refund settlement are
  mitigated; preventing public-alias extraction of the float requires a LEZ runtime primitive
  distinguishing private destinations (open platform limitation, loss capped at `deposit`).

### T6 — Private-claim linkability (amount, timing, beneficiary correlation)
- **Description:** Schedule parameters and `Event::Claimed { amount, to_private, claimed_total, at }`
  are public on chain, and the public beneficiary account authorizes `ClaimAsOf`. Observers can
  correlate a claim's exact amount and timestamp with downstream public activity if the recipient
  immediately unshields or moves an identical amount, and can always see that the beneficiary
  claimed from that schedule.
- **Impact:** Medium (privacy degradation) — does not expose the private account address directly,
  but statistical amount/timing correlation can weaken post-claim anonymity if users are unaware.
- **Mitigation in code:**
  - One-time blinded alias: `sdk/src/lez.rs:LezBackend::send_op` derives a fresh 32-byte random
    `opening` per private claim and sends funds to `target.blinded(&opening)` while keeping the
    opening inside the claimant's zk proof.
  - Mandatory privacy disclosure in CLI: `cli/src/render.rs:privacy_disclosure` and
    `cli/src/main.rs:run` (`Command::Claim`) explicitly print what is visible on chain (amount,
    beneficiary, schedule) vs untraceable (private destination, subsequent movements) and require
    confirmation unless `--yes` is passed.
  - Target validation: `sdk/src/client.rs:Client::claim_private` and `sdk/src/lez.rs:send_op`
    refuse non-private destinations before sending.
- **Covering tests:**
  - `cli/tests/lifecycle.rs:private_claim_needs_confirmation_and_prints_disclosure`
  - `sdk/tests/adversarial.rs:private_claim_refuses_public_account_ref_before_anything_is_sent`
  - `sdk/tests/adversarial.rs:private_claim_refuses_public_account_disguised_as_private_before_send`
- **Status:** **partly** — destination hiding and CLI disclosure are mitigated; amount/timing
  correlation is inherent to RFP-017's public-schedule architecture (full beneficiary anonymity is
  deferred to a future commitment-based RFP), and Basecamp mini-app private claims + disclosure are
  pending milestone 4.

### T7 — Front-running a beneficiary transfer / claim-vs-cancel race
- **Description:**
  1. *OTC transfer front-running:* When a transferable schedule is sold off-chain, the seller
     (current beneficiary) can submit a `Claim` ahead of `TransferBeneficiary` (even in the same
     block), draining currently vested tokens so the buyer receives less than expected. Similarly,
     a cancel authority can race a transfer with `Cancel` if `cancelable == true`.
  2. *Claim racing Cancel / double-claim in same block:* Two claims or a claim and a cancel on the
     same schedule may be submitted in the same block without waiting for confirmation.
- **Impact:** Medium — on-chain escrow accounting is never broken, and already-vested tokens stay
  claimable by the beneficiary after cancel; however, an unprotected off-chain buyer of a
  transferable schedule could lose accrued-but-unclaimed value if the seller front-runs.
- **Mitigation in code:**
  - Exact conservation under any transaction ordering: `core/src/ops.rs:claim`, `cancel`,
    `transfer_beneficiary`, and `core/src/types.rs:Schedule::vested_at` guarantee
    `claimed + refund + remaining_claimable == total` and `claimed <= vested_at_cancel` regardless
    of whether claim or cancel executes first.
  - One-way irrevocability: `core/src/ops.rs:make_irrevocable` lets parties eliminate cancel risk
    permanently before a secondary transfer.
  - No on-chain expected-`claimed` precondition exists on `TransferBeneficiary`; OTC buyers must
    settle via an atomic escrow/swap or after transfer confirmation.
- **Covering tests:**
  - `core/tests/property.rs:all_kinds_conservation_under_random_actions`
  - `core/tests/property.rs:cancel_splits_exact_unvested_refund_and_vested_remainder`
  - `core/tests/property.rs:claims_after_cancel_never_exceed_vested_at_cancel`
  - `core/tests/property.rs:authorities_enforce_exact_caller_and_transfer_redirects_claims`
  - `scripts/adversarial-live.sh` (`race-two-claims`, `race-claim-vs-cancel` — live same-block
    harness, ready to run).
- **Status:** **partly** — escrow conservation and post-transfer/post-cancel invariants are
  mitigated; OTC seller claim-front-running requires off-chain escrow or a future precondition field.

### T8 — Transaction and state-transition replay
- **Description:** An attacker replays a previously signed Vest transaction on the same chain,
  replays it on another LEZ zone/network, or replays an already-applied operation (create, claim,
  cancel, milestone signal, make irrevocable, transfer).
- **Impact:** High if unmitigated (duplicate schedule drain, cross-zone fund theft, double unlock).
- **Mitigation in code:**
  - *Cross-zone replay:* LEZ v0.4.1 zone-bound signing; `sdk/src/lez.rs:LezBackend::verify_zone`,
    `cli/src/main.rs:resolve_zone_id`, and `miniapp/module/core/src/lib.rs:Module::check_chain`
    verify `getZoneId` against the pinned `zone_id` before signing.
  - *Same-chain tx replay:* Enforced by LEZ account nonces / private nullifiers.
  - *State-level idempotency / replay guards:*
    - `Create`: `program/src/lib.rs:on_internal` asserts `input.pre_state.is_empty()` and PDA
      address matches `schedule_address(program, creator, nonce)`.
    - `Claim` / `ClaimAsOf`: `claimed` increases monotonically (`core/src/ops.rs:claim`); replaying
      at the same `as_of` yields `NothingClaimable` (code 9).
    - `Cancel`: `state.cancelled.is_some()` rejects with `AlreadyCancelled` (code 15).
    - `SignalMilestone`: packed bitmap `state.is_signalled(index)` rejects with
      `MilestoneAlreadySignalled` (code 18).
    - `MakeIrrevocable`: `!state.cancelable` rejects with `AlreadyIrrevocable` (code 16).
    - `TransferBeneficiary`: `old` is no longer `state.beneficiary`, rejecting with
      `NotBeneficiary` (code 10).
- **Covering tests:**
  - `sdk/tests/adversarial.rs:refusal_code_09_nothing_claimable`,
    `refusal_code_10_not_beneficiary`, `refusal_code_15_already_cancelled`,
    `refusal_code_16_already_irrevocable`, `refusal_code_18_milestone_already_signalled`
  - `sdk/tests/reliability.rs:r2_cancel_is_all_or_nothing_and_refund_plus_vested_equals_escrow`,
    `r4_signalling_a_milestone_twice_is_a_deterministic_error_and_never_unlocks_twice`
  - `core/tests/property.rs:a_second_milestone_signal_never_unlocks_twice`
  - `cli/src/main.rs:tests::resolve_zone_id_normalizes_trailing_slashes_against_profile_rpc`
  - `scripts/adversarial-live.sh` (`revert-double-signal`)
- **Status:** **mitigated**.

### T9 — Unauthorized caller / privilege escalation
- **Description:** A non-beneficiary attempts to claim or transfer; a non-cancel-authority (including
  the creator when a separate cancel authority is set) attempts to cancel; a non-milestone-authority
  attempts to signal a tranche; or an unsigned root call targets `(X, V)`.
- **Impact:** Critical if unmitigated — theft of escrowed funds or unauthorized schedule mutation.
- **Mitigation in code:**
  - Root authorization: `program/src/lib.rs:on_instruction` asserts `input.is_authorized()`, and
    `program/src/lib.rs:on_internal` derives `caller` from executor-verified `input.from`.
  - Role checks in `core/src/ops.rs`: `claim` & `transfer_beneficiary` check `caller == state.beneficiary`
    (code 10); `cancel` checks `caller == state.cancel_authority` (code 11); `make_irrevocable`
    checks `caller == state.cancel_authority || caller == state.creator` (code 11);
    `signal_milestone` checks `caller == state.milestone_authority` (code 12).
- **Covering tests:**
  - `core/tests/property.rs:authorities_enforce_exact_caller_and_transfer_redirects_claims`
  - `sdk/tests/adversarial.rs:refusal_code_10_not_beneficiary`,
    `refusal_code_11_not_cancel_authority`, `refusal_code_12_not_milestone_authority`
  - `program/tests/events.rs:only_the_beneficiary_claims`
  - `scripts/adversarial-live.sh` (`revert-claim-non-beneficiary`, `revert-cancel-wrong-authority`,
    `revert-signal-wrong-authority`, `revert-transfer-wrong-authority`)
- **Status:** **mitigated**.

### T10 — Forged clock reply or pending-state hijacking
- **Description:** An attacker directly sends a borsh-encoded `clock::Reply::Timestamp(u64::MAX)` to
  `(S, V)` to unlock all tokens immediately, or tries to interleave a second operation while a clock
  read is pending.
- **Impact:** Critical if unmitigated — instant full drain of time-locked schedules.
- **Mitigation in code:**
  - `program/src/lib.rs:handle` dispatches `on_clock` strictly when
    `input.from == Some(clock::clock_actor())`. Any root call to `(S, V)` falls through to
    `on_instruction`, where `input.is_authorized()` panics because nobody holds a key for PDA `S`.
  - `program/src/lib.rs:on_internal` asserts `s.pending.is_none()` before starting any clock read or
    `ClaimAsOf`, and `on_clock` atomically consumes `s.pending.take()` within the same transaction.
- **Covering tests:**
  - `program/tests/events.rs:a_forged_clock_reply_as_a_root_call_is_refused`
  - `fuzz/fuzz_targets/decode_instruction.rs`
- **Status:** **mitigated**.

### T11 — Integer overflow, underflow, or rounding overpay
- **Description:** Large `u128` totals (`u128::MAX`) multiplied by `u64` elapsed times, overflowing
  milestone tranche sums, or extreme `u64` timestamps (`0`, `u64::MAX`) could panic, wrap, or
  overpay across repeated partial claims.
- **Impact:** High — frozen escrows (panic DoS) or over-claiming beyond `total`.
- **Mitigation in code:**
  - `core/src/math.rs:mul_div_floor` computes exact 192-bit-by-64-bit floor division with zero
    intermediate overflow and zero floating point; always rounds down (`<= total`).
  - `core/src/ops.rs:validate` checks tranche sums with `checked_add` (code 22); `claim` and
    `cancel` use `checked_add` / `checked_sub` (code 22); `claimable_at` uses `saturating_sub`.
  - `core/src/types.rs:Schedule::next_unlock_after` uses `saturating_add` and overflow-free binary
    search midpoint `lo + (hi - lo) / 2`.
- **Covering tests:**
  - `core/src/math.rs:tests::matches_bigint_reference`, `result_never_exceeds_a_when_b_le_c`
  - `core/tests/property.rs:vested_is_monotone_and_bounded`,
    `clock_boundaries_and_u64_extremes_never_panic_or_overpay`
  - `sdk/tests/adversarial.rs:refusal_code_22_arithmetic_overflow`
  - `fuzz/fuzz_targets/core_ops.rs`
- **Status:** **mitigated**.

### T12 — Public/private account confusion on claim or role assignment
- **Description:** A beneficiary accidentally passes a public account to `claim_private` (leaking
  the destination on chain), or a creator names a private account as beneficiary/authority (locking
  the schedule permanently because private accounts cannot authorize public clock-reading calls).
- **Impact:** Medium to High — loss of privacy or permanently unclaimable/unmanageable schedule.
- **Mitigation in code:**
  - Private claim target: `sdk/src/client.rs:Client::claim_private` rejects `AccountKind::Public`
    with `SdkError::TargetNotPrivate` (code 1001) before touching the backend; `sdk/src/lez.rs:send_op`
    additionally queries `wallet.resolve_private_account(target)` and refuses unknown/public targets
    before sending.
  - Public schedule roles: `sdk/src/lez.rs:LezBackend::ensure_public_role`,
    `cli/src/main.rs:NamesCtx::resolve_public_role`, and
    `miniapp/module/core/src/lib.rs:Module::is_private_text` reject private accounts in creator,
    beneficiary, authority, caller, and transfer-target roles before sending.
  - On-chain clock claim guard: `program/src/lib.rs:on_instruction` refuses `Instruction::Claim`
    with `to_private == true` (`private claims must use ClaimAsOf`).
- **Covering tests:**
  - `sdk/tests/adversarial.rs:private_claim_refuses_public_account_ref_before_anything_is_sent`,
    `private_claim_refuses_public_account_disguised_as_private_before_send`,
    `public_path_refuses_private_account_before_anything_is_sent`
  - `cli/src/main.rs:tests::private_accounts_are_refused_in_schedule_roles_but_allowed_for_to_private`
  - `program/tests/events.rs:clock_claim_refuses_to_private`
- **Status:** **mitigated**.

### T13 — LNS name spoofing / stale resolution
- **Description:** A typo, expired LNS name, malicious forward chain, or compromised RPC could
  resolve a human-readable name to an unintended recipient address.
- **Impact:** High (misdirected funds on schedule creation or transfer).
- **Mitigation in code:**
  - `sdk/src/names.rs:resolve` enforces expiry/grace checks (`NameError::ExpiredName`), rejects
    ownerless names (`NameError::NoOwner`), and follows `forward` text records at most one hop
    (preventing cycles and deep indirection).
  - `cli/src/main.rs:NamesCtx::resolve_text` prints `<name> resolves to <base58>` before executing,
    and the Basecamp UI displays the resolved address before wallet approval.
- **Covering tests:**
  - `sdk/src/names.rs:tests::a_name_resolves_and_is_remembered`,
    `unknown_expired_and_ownerless_names_fail_clearly`,
    `forward_is_followed_one_hop_and_overrides_old_account`
- **Status:** **partly** — expiry, single-hop forwarding, and address display are implemented;
  clients still trust the configured RPC endpoint to serve authentic LNS state and the user to
  verify the displayed address.

### T14 — Prover / zkVM soundness (RISC Zero version)
- **Description:** Earlier LEZ v0.4.0-rc3 builds pinned RISC Zero `3.0.5`, which fell inside
  advisory `GHSA-g6qg-9j8p-7j87`.
- **Impact:** Critical if running on an affected verifier/prover (forged zk receipts).
- **Mitigation in code:** LEZ v0.4.1 and this repository (`program/Cargo.toml`, `sdk/Cargo.toml`,
  `methods/`) upgraded to RISC Zero `3.1.0`, and `sdk/src/network.rs:parse_profile` refuses rc3
  network profiles (`wire 'rc3'`).
- **Covering tests:** `sdk/src/network.rs:tests::refuses_rc3_wire_and_wrong_lez_version`.
- **Status:** **mitigated** (on LEZ v0.4.1; zkVM soundness remains an upstream platform assumption).

---

## 6. How to Audit

All automated offline checks are deterministic and require no network or risc0 toolchain:

```sh
# 1. Formatting check (matches CI)
cargo fmt --all -- --check

# 2. Full workspace unit, property, adversarial, program-event, derivation, and IDL suites
cargo test -p vesting-core -p vesting-sdk -p vesting-cli -p vesting-program -p idl-check \
  -p vesting-module-core -p logos-lns -p logos-rpc -p logos-accounts

# 3. Targeted security & invariant suites
cargo test -p vesting-core --test property -- --nocapture
cargo test -p vesting-sdk --test adversarial -- --nocapture
cargo test -p vesting-sdk --test reliability -- --nocapture
cargo test -p vesting-program -- --nocapture
cargo test -p idl-check -- --nocapture

# 4. Fuzzing harness (requires nightly + cargo-fuzz; standalone workspace under fuzz/)
cargo +nightly fuzz run decode_instruction -- -max_total_time=60
cargo +nightly fuzz run core_ops -- -max_total_time=60
cargo +nightly fuzz run decode_event -- -max_total_time=60

# 5. Reproducible guest ELF build & image-ID verification against the deployed header
deploy/repro-build.sh --out /tmp/vest-repro
cargo run -p vesting-cli --features lez -- image-id /tmp/vest-repro/vesting_guest.bin

# 6. End-to-end against an in-process standalone LEZ v0.4.1 sequencer (dev-mode proofs)
LOCAL_JSON=... VESTING_BIN=target/release/vesting VESTING_ELF=... TOKEN_ELF=... \
  RISC0_DEV_MODE=1 cargo test --release -p vesting-e2e -- --ignored --nocapture

# 7. Live adversarial reverts (--allow-revert) & same-block concurrency against a target RPC
V=target/release/vesting W=/tmp/vest-adv WC=... C=... WB=... B=... B2=... VP=... \
  scripts/adversarial-live.sh https://testnet.lez.logos.co
```
