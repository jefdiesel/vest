# Integrating Vest from a Launchpad or Another LEZ Program

Plain-language guide for launchpad developers (RFP-016) and investor-allocation tools composing
with Vest (`Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` on official LEZ v0.4.1 testnet,
canonical token program `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y`).

## What works today (safe patterns first)

There are two ways to create Vest schedules from a launchpad flow against the **deployed** program
without changing Vest. In **both** patterns, the launchpad should use **its own dedicated
allocator account `A`** as creator/payer — **never ask end-users to grant `(user, V)` to a
launchpad program** (see the authority warning below).

1. **Recommended — Direct batch from the launchpad's own allocator account (safest, simplest):**
   The launchpad holds the native LEZ or canonical token allocation in its **own dedicated public
   account `A`** (an account that holds only the funds for the batch and holds no unrelated Vest
   beneficiary or authority roles) and sends `Instruction::Create { schedules }` directly to
   `(A, V)` in one transaction (up to 120 native or 60 token schedules per transaction). No third
   program ever receives a grant over any user's Vest authority or token balance.
2. **Advanced — Chained call from an immutable launchpad program `L` using the launchpad's own
   dedicated allocator account `A`:**
   If you must run custom launchpad logic (such as collecting your own broker fee) in the same
   atomic transaction as Vest `Create`, have the launchpad's **own dedicated allocator account `A`**
   sign a root transaction addressed to `(A, L)` that also signs for `(A, V)` and `(A, native)` /
   `(A, T)`. Your program `L` runs its logic and forwards `Instruction::Create { schedules }` to
   `(A, V)` with those lent grants in the **same atomic transaction**. See
   [`reference/launchpad-caller/`](../reference/launchpad-caller/src/lib.rs) and
   `vesting_sdk::compose::build_chained_create_sync_message`
   ([`sdk/src/compose.rs`](../sdk/src/compose.rs)). Deploy `L` as **immutable**.

### Security warning: what a grant over `(X, V)` allows (V-03)

On LEZ, Vest's `on_instruction` verifies that the delivery carries a grant over `(X, V)` and
cannot distinguish which program built the instruction. When an account `X` signs a root
transaction addressed to another program `(X, L)` and also signs for `(X, V)` and
`(X, native)` / `(X, T)`, **program `L` receives full authority as `X` for that entire
transaction**:

- **Every Vest right of `X`:** `L` can `ClaimAsOf` on any schedule where `X` is beneficiary and
  route the payout to an account of `L`'s choosing, `TransferBeneficiary` on any transferable
  schedule of `X`, or `Cancel`, `MakeIrrevocable`, and `SignalMilestone` on any schedule where `X`
  holds those roles.
- **Full balance of `X`:** with `(X, native)` or `(X, T)`, `L` can transfer `X`'s entire native
  or token holding, not merely the amount intended for the schedules.

**Rule for integrators:**
- **Never** ask end-users to sign `(user, V)` (or `(user, native)` / `(user, T)`) under a
  launchpad program's root.
- Always fund and create allocations from the **launchpad's own dedicated allocator account `A`**
  that holds no unrelated Vest beneficiary/authority roles and only the funds needed for the batch.
- Keep `L` **immutable** so its behaviour cannot be changed after review.

## Not possible yet

**A caller program's own PDA vault `P = for_public_pda(L, seed_P)` cannot act as the payer/creator
of `Instruction::Create` on the deployed program.**

### What blocks it (exact code references)

1. `vesting_program::handle` (`program/src/lib.rs:327-335`) does accept messages from other
   programs (`input.from == Some(Actor(_, L))` routes to `on_instruction`).
2. `on_instruction` (`program/src/lib.rs:338-342`) checks `input.is_authorized()`, which passes if
   `L` sends `.with_pda_seeds([seed_P])` to `(P, V)`.
3. **The blocker:** `Instruction::Create` (`program/src/lib.rs:381-441`) unconditionally **pulls**
   the escrowed funds from `me = input.receiver.account_id` (`P`) by emitting synchronous
   `Transfer` messages using **`.with_lent_grant(input)`**:
   - Native LEZ: `Actor::native_balance(me)` (`program/src/lib.rs:393-402`, `.with_lent_grant` at
     line 401)
   - Canonical token: `Actor::new(me, t)` (`program/src/lib.rs:416-425`, `.with_lent_grant` at
     line 424)
   - Optional sponsor float: `Actor::native_balance(me)` (`program/src/lib.rs:426-438`,
     `.with_lent_grant` at line 435)
4. Under LEZ v0.4.1's explicit-grant model (`vendor/lez-programs-token/program/src/initialize_holding.rs:4-6`:
   *"a seed grant authorizes only the actor it is addressed to... authority passes only by explicit
   grants"*; `program/src/lib.rs:700-701`: *"a handler may hand on a grant it holds, nothing
   more"*):
   - `.with_pda_seeds([seed_P])` on a message addressed to `(P, V)` authorizes **only `(P, V)`** —
     not `(P, T)` and not `(P, native)`.
   - Because `P` is a PDA with no signing key, no root signature places `(P, T)` or `(P, native)`
     in `L`'s `input.grants`, so `L` cannot forward them via `.with_grants(...)`.
   - Consequently, `.with_lent_grant(input)` attaches an empty grant set to the escrow `Transfer`,
     and `token_program::transfer` (`vendor/lez-programs-token/program/src/transfer.rs:18-21`:
     `"sender holding must authorize the transfer"`) or the native token program reverts the
     transaction atomically.
   - Nor can `L` pre-transfer tokens to `(S, T)` beforehand: `(S, T)` is not initialized until
     Vest calls `InitializeHolding` with `S`'s PDA seed (`program/src/lib.rs:408-415`), and
     `Instruction::Create` still emits the failing pull transfer.

Proved directly by `pda_vault_caller_reverts_on_escrow_transfer_because_seed_grants_only_addressed_actor`
in `reference/launchpad-caller/tests/vesting_compose.rs` and
`chained_create_from_pda_vault_without_escrow_grant_emits_unauthorized_transfer` in
`program/tests/compose.rs`.

### Smallest change that would allow PDA-funded creates (future upgrade)

Append two instructions to `Instruction` (preserving existing tags `0..=9` and `ScheduleState`
compatibility) for a push-funded single-transaction flow:

1. **`Instruction::OpenEscrow { schedules }`** (tag `10`, authorized on `(P, V)` via `seed_P`):
   checks `(C, V)` for tokens, creates each `(S, V)` in `Pending::Funding`, and initializes
   `(S, T)` with `S`'s PDA seed — **without** pulling funds from `(P, T)` or `(P, native)`.
2. In the **same transaction**, caller program `L` pushes the funds directly from `(P, T)` to
   `(S, T)` (or `(P, native)` to `(S, native)`) using `.with_pda_seeds([seed_P])` — which succeeds
   because the message is addressed directly to `(P, T)` / `(P, native)`.
3. **`Instruction::FinalizeFunded { nonces }`** (tag `11`, authorized on `(P, V)` via `seed_P`):
   `(S, V)` verifies its own escrow balance via `token_core::Message::ReadState` (already
   supported by `vendor/lez-programs-token/program/src/read_state.rs`) or native balance check
   (`balance >= total`, and float `>= sponsor.deposit`), reads the clock, commits `Schedule`, and
   emits `Event::Created` (or panics and reverts the whole transaction if underfunded).

The same append-only flow would also allow a regular user to fund a token schedule directly from
their fixed ATA via `ata_core::Message::Transfer`.

---

## The message

Send Borsh-encoded `vesting_program::Instruction::Create` (tag `0`) to `(creator, V)`:

```rust
Instruction::Create {
    schedules: Vec<NewSchedule>, // 1..=120 native, or 1..=60 token
}
```

Each `NewSchedule` contains:

| Field | Type | Meaning |
|---|---|---|
| `nonce` | `[u8; 32]` | Caller-chosen unique 32-byte value per `(creator, nonce)` schedule PDA |
| `beneficiary` | `AccountId` | Public beneficiary address (receives claim rights) |
| `asset` | `Asset` | `Asset::Native` or `Asset::Token { program, definition }` |
| `total` | `u128` | Total base units locked in escrow (`> 0`) |
| `kind` | `ScheduleKind` | `CliffLinear { start, cliff, end }`, `Linear { start, end }`, or `Milestone { tranches }` (times in Unix ms) |
| `cancelable` | `Option<bool>` | `None` defaults to `true`; set `Some(false)` for irrevocable investor allocations |
| `transferable` | `Option<bool>` | `None` defaults to `false`; fixed permanently at creation |
| `cancel_authority` | `Option<AccountId>` | `None` defaults to `creator` |
| `milestone_authority` | `Option<AccountId>` | `None` defaults to `creator` |
| `sponsor` | `Option<Sponsor>` | Token schedules only: optional native LEZ float `{ deposit, per_claim }` for private claims |

Use `vesting_sdk::compose::encode_create_message` or `vesting_sdk::compose::build_create_plan`
(`sdk/src/compose.rs`) to validate batch limits, check nonces, encode the exact Borsh bytes, and
build the deduplicated actor list.

---

## The accounts

Every `(account, program)` actor touched in a `Create` transaction must be declared once
(deduplicated):

| Actor `(account, program)` | Signs? | When needed | Role |
|---|---|---|---|
| `(X, V)` | **Yes** | Always | Target creator actor receiving `Instruction::Create` |
| `(X, native)` | **Yes** | Native schedules, or token schedules with `sponsor.deposit > 0` | Creator's native LEZ balance (escrow / sponsor source, plus tx gas) |
| `(X, T)` | **Yes** | Token schedules | Creator's **ordinary** token holding of definition `D` |
| `(S_i, V)` | No | Every schedule `i` | New schedule state PDA: `for_public_pda(V, SHA256("/RFP017/vesting/schedule/v1" ‖ X ‖ nonce_i))` |
| `(S_i, native)` | No | Native schedules, or sponsored token schedules | Per-schedule native escrow (or native fee float) |
| `(S_i, T)` | No | Token schedules | Per-schedule token escrow holding (initialized by Vest) |
| `(D, T)` | No | Token schedules | Token definition account (read by `InitializeHolding`) |
| `(C, V)` | No | Token schedules | Write-once canonical token config PDA: `for_public_pda(V, SHA256("/RFP017/vesting/config/v1"))` |
| `(CLOCK_ACCOUNT, clock)` | No | Always | LEZ system clock actor (`ReadTimestamp`) |

If you chain through your own program `L`, also include `(X, L)` (signed, as root target) and any
actors your own program touches (for example `(fee_recipient, T)` for a broker fee).

`ProgramCatalog` must include `V` (and `T` for token schedules, plus `L` when chaining through
your program).

**Hand-built `Claim`, `ClaimAsOf`, and `Cancel` transactions (V-06):** native and token transfers
debit the escrow in the handler and credit the recipient via an async message. Always declare the
destination's escrow actor (`(to, native)` or `(to, T)` for claims; `(creator, native)` /
`(creator, T)` for cancels and float refunds) in the transaction so LEZ executes the credit
atomically inside the same transaction (and reverts the whole transaction if the destination
holding is missing or holds another token). Vest's SDK always declares these actors.

---

## What the caller must hold

- **Native LEZ for gas:** the signing public account `X` pays the public transaction fee (and the
  escrow amount for native schedules, or `sponsor.deposit` for sponsored token schedules). For
  large batches near the 10M-cycle cap, raise `--gas-limit 10000000` (the wallet default is
  2,000,000) and hold at least ~80,000,000 LEZ for fees.
- **Canonical token holding (token schedules):**
  - The token must live on the network's canonical token program pinned in `(C, V)` (`FWX7CE…` on
    `lez-testnet`). Any other token program fails closed on chain with `vesting error 24`.
  - **One token per public account:** each public token holding holds at most one token
    definition.
  - **Ordinary holding, NOT a fixed ATA:** `X` must hold the tokens in an **ordinary public
    account** `(X, T)` whose private key signs the transaction. A fixed Associated Token Account
    (ATA under `CvZx4r…`) is a PDA with no signing key and cannot sign `Create`.
  - **Beneficiaries need no token setup before `Create`:** beneficiaries do not need a holding or
    ATA when schedules are created; when they later claim publicly, Vest routes to an existing
    holding or creates their fixed ATA once (~471,000 LEZ).

---

## Costs per schedule and batch limit

Measured on official LEZ v0.4.1 testnet (`Ag79c…` / `FWX7CE…`, 2026-12-13; single source of truth
in [`docs/COSTS.md`](COSTS.md)):

| Metric | Native LEZ | Canonical token (`FWX7CE…`) |
|---|---:|---:|
| Single schedule create (linear) | 90,997 cycles · 874 B · 734,968 LEZ | 189,164 cycles |
| Single schedule create (cliff + linear) | 91,329 cycles · 882 B · 737,688 LEZ | 189,509 cycles |
| Single schedule create (milestone, 3 tranches) | 93,355 cycles · 910 B · 754,120 LEZ | 191,554 cycles |
| Marginal cost per schedule in a batch | 77,047 cycles | 158,189 cycles |
| Measured chain maximum under 10,000,000-cycle cap | 129 schedules (9,939,042 cycles, ~79.8M LEZ) | 63 schedules (9,965,887 cycles, ~79.9M LEZ) |
| **SDK / CLI safe batch limit** | **`MAX_NATIVE_BATCH = 120`** *(on-chain `vesting_core::MAX_BATCH = 140`, matching deployed `657e2f3`; chain cycle cap stops at 129)* | **`MAX_TOKEN_BATCH = 60`** *(chain cycle cap stops at 63)* |

The binding limit is LEZ's `10,000,000`-cycle public transaction execution cap, not wire size.
A reverted public transaction still pays its fee, so split larger investor lists into chunks of at
most **120** (native) or **60** (token) schedules — or slightly smaller if your own wrapper
program `L` adds cycles in the same transaction.

---

## Fee-float management instructions *(program version next, P-10)*

Program version next appends two instructions (tags `8` and `9`) for managing the optional native
LEZ fee float on sponsored token schedules (`per_claim > 0`). Both read the LEZ clock at 1 ms and
preserve all existing instruction tags `0..=7`. SDK builders live in `sdk/src/compose.rs`
(`encode_top_up_float_message`, `encode_withdraw_float_message`, `build_top_up_float_plan*`,
`build_withdraw_float_plan*`).

### `Instruction::TopUpFloat { schedule: AccountId, amount: u128 }` (tag `8`)

Adds `amount` native LEZ from any paying public account `X` into an active sponsored token
schedule's fee float `(S, native)`. Does not mutate `Schedule` (including `last_time`) and never
touches `(S, T)` or `(C, V)`. **Top-ups are non-refundable to the payer**; any unused remainder
belongs to `schedule.creator`, who can withdraw it once eligible (and anything added can be drawn
by the beneficiary via `to_private` claims just like the initial deposit).

| Actor `(account, program)` | Signs? | Role |
|---|---|---|
| `(X, V)` | **Yes** | Target payer actor receiving `Instruction::TopUpFloat` |
| `(X, native)` | **Yes** | Payer's native LEZ balance (debited by `amount`, plus tx gas) |
| `(S, V)` | No | Schedule state PDA (`float += amount`, emits `FloatToppedUp`) |
| `(S, native)` | No | Schedule native fee float (must be declared so the async credit applies atomically; omitting it reverts the whole transaction) |
| `(CLOCK_ACCOUNT, clock)` | No | LEZ system clock actor (`ReadTimestamp`, 1 ms) |

`ProgramCatalog`: `[V]`.

**When `TopUpFloat` refuses (reverts atomically):**
- `(X, V)` not authorized, or `(X, native)` grant missing / insufficient native LEZ;
- `schedule == C` (config PDA is not a schedule) or `S` is not an initialized schedule, or a clock read is pending;
- `amount == 0` (`ZeroFloatAmount`, code `26`);
- native schedule or token schedule created without a fee float (`per_claim == 0`) (`NoFloatSponsor`, code `27`);
- `amount < per_claim` — dust top-ups are refused (`FloatTopUpBelowPerClaim`, code `33`);
- schedule is cancelled (`FloatTopUpCancelled`, code `34`);
- schedule is fully claimed (`FloatTopUpFullyClaimed`, code `35`);
- schedule's float is already withdrawable by the creator (> 365 days past `end` for uncancelled time-based schedules, or > 365 days since `last_time` for uncancelled milestone schedules) (`FloatTopUpAlreadyWithdrawable`, code `36`);
- `float + amount` overflows `u128` (`ArithmeticOverflow`, code `22`).

### `Instruction::WithdrawFloat { schedule: AccountId }` (tag `9`)

Lets the schedule's stored `creator` withdraw the **entire** remaining native LEZ float from
`(S, native)` to `(creator, native)`, setting `float = 0` and emitting `FloatWithdrawn`. Never
touches `(S, T)` token escrow or `Schedule` (including `last_time`). A launchpad that creates
schedules from its own signing allocator account `A` is `schedule.creator` and can call
`WithdrawFloat` directly from `A`.

**When `WithdrawFloat` is actually used:** the float already goes back to `creator`
**automatically in the final claim's own transaction** (emitting `FloatRefunded`, and immediately on
`Cancel` when nothing has vested). Because of that automatic refund, "withdraw after full claim"
and "withdraw after cancel once the vested part is claimed" never occur as separate withdrawals — a
`WithdrawFloat` sent afterwards always receives `NoFloatToWithdraw` (code `29`). `WithdrawFloat`
(`vesting float-withdraw`) exists for the one case the automatic refund cannot cover: tokens left
unclaimed for more than 365 days after `end` (or after cancellation; or, for an uncancelled
milestone schedule, 365 days with no state change).

| Actor `(account, program)` | Signs? | Role |
|---|---|---|
| `(creator, V)` | **Yes** | Target creator actor receiving `Instruction::WithdrawFloat` |
| `(S, V)` | No | Schedule state PDA (`float = 0`, emits `FloatWithdrawn`) |
| `(S, native)` | No | Schedule native fee float (debited by whole `float` via PDA seed) |
| `(creator, native)` | No | Creator's native LEZ balance (must be declared so the credit applies atomically) |
| `(CLOCK_ACCOUNT, clock)` | No | LEZ system clock actor (`ReadTimestamp`, 1 ms) |

`ProgramCatalog`: `[V]`.

**When `WithdrawFloat` refuses (reverts atomically):**
- `(creator, V)` not authorized;
- `schedule == C` or `S` is not an initialized schedule, or a clock read is pending;
- caller is not `schedule.creator` — even a separate `cancel_authority` is refused (`NotCreator`, code `28`);
- native schedule or `float == 0` — including after the final claim or zero-vested cancel has already refunded the float automatically (`NoFloatToWithdraw`, code `29`);
- schedule is not yet eligible (`FloatNotWithdrawable`, code `30`). On chain, the eligibility check (`FLOAT_WITHDRAW_DELAY_MS = 365 days = 31,536,000,000 ms`, owner's P-01 rule) accepts a schedule only when:
  - uncancelled `Linear` / `CliffLinear` with `effective_time(now) - end > 365 days`, whatever is unclaimed; OR
  - cancelled with unclaimed vested tokens and `effective_time(now) - cancel.at > 365 days`; OR
  - uncancelled `Milestone` with `effective_time(now) - last_time > 365 days` (no state change for 365 days).
  *(The on-chain predicate also returns true when `claimed >= total` or cancelled with `claimed >= cancel.vested_at_cancel`, but the automatic refund on the final claim already zeroes `float`, so a later `WithdrawFloat` in those states hits code `29`.)*

**Note for integrators on P-01 / P-02:** under the owner's P-01 rule, `WithdrawFloat` never strips
fee sponsorship right after cancellation while vested tokens remain unclaimed; the float returns
automatically with the last claim, or via `WithdrawFloat` only once more than 365 days have passed
after `end` / `cancel.at` / milestone `last_time` with tokens still unclaimed. Both `WithdrawFloat`
(once eligible) and a `TopUpFloat` (when `float < per_claim`) can cause an in-flight private claim
proof to fail once (`CrossMessageMismatch`); no funds move and the beneficiary retries with a fresh
proof.

---

## How beneficiaries find their schedules

1. **Deterministic schedule address (immediate, zero RPC needed):**
   Given `(vesting_program, creator, nonce)`, anyone can compute the schedule account offline:
   `S = AccountId::for_public_pda(&V, &PdaSeed::new(SHA256("/RFP017/vesting/schedule/v1" || creator || nonce)))`.
   A launchpad UI can display `S` directly on the buyer's confirmation screen or receipt.
2. **On-chain events (`getEvents`):**
   Every created schedule emits `vesting::Created` (`selector = ff55b26d55f2793a`) carrying
   `VestingEvent { schedule: S, event: Event::Created { creator, beneficiary, token, total, kind, ... } }`.
   Indexers and launchpad dashboards can filter by Vest's program id and selector.
3. **Vest clients:**
   - **Basecamp Vest mini-app:** automatically discovers canonical schedules on chain for the
     user's wallet accounts (with manual schedule-code import as a fallback).
   - **CLI:** `vesting import <schedule-address>` adds `S` to the beneficiary's local map.
   - **Static web viewer (`web/viewer/`):** opens any schedule by address `S` or by `(creator, nonce)`.

---

## Fees and optional broker fee

- **Vest protocol fee:** **0** (zero). Vest charges nothing beyond LEZ network gas and has **no
  fee switch** or governance fee hook. Every base unit locked in `total` belongs to the schedule
  (claimed by the beneficiary or, if cancelable and cancelled, refunded unvested to `creator`).
- **Optional integrator / broker fee (RFP-017):** if a launchpad or distribution platform charges
  a broker fee, it collects that fee inside **its own program** (as shown in
  [`reference/launchpad-caller/src/lib.rs`](../reference/launchpad-caller/src/lib.rs), where
  `AllocateAndVest` transfers `broker_fee` to `broker_fee.recipient` in the same atomic
  transaction as `Instruction::Create`) or in its own wallet flow before calling Vest.
