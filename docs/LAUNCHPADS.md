# Vest — Launchpad Integration Guide (RFP-015 & RFP-016)

How token launchpads on LEZ v0.4.1 — the bonding-curve launchpad (**RFP-015**) and the Liquidity Bootstrapping Pool launchpad (**RFP-016**) — integrate with Vest (**RFP-017**) without changing Vest's on-chain program (`program/src/lib.rs`).

## 1. Where RFP-015 and RFP-016 need vesting

Neither RFP-015 nor RFP-016 makes on-chain vesting a hard requirement inside the launchpad program itself. Instead, the vesting touchpoints come from three places across RFP-015, RFP-016, and RFP-017:

### 1.1 Post-sale buyer / investor vesting (preventing unlock front-running)

- **RFP-016 (Resources):**
  > `[RFP-017: Privacy-Preserving Token Vesting](./RFP-017-token-vesting.md) (soft requirement: post-sale vesting integration)`
- **RFP-016 (Why This Matters):**
  > `Early investors and community members can be identified, targeted for social engineering, or front-run at the unlock date.`
- **RFP-016 (Design Rationale — Optional allowlist):**
  > `When projects do need access control (e.g., geographic restrictions, community-only sales, pre-selected investor lists), the creator can commit an eligibility set at creation time and restrict buys to participants who can prove inclusion.`
- **RFP-017 (Why This Matters):**
  > `Vesting is also a composition primitive. A launchpad (see [RFP-016](./RFP-016-lbp-launchpad.md)) or investor round on LEZ needs vesting to be in place before tokens can be distributed to contributors and early backers.`

**With Vest today:** Lock post-sale allocations in `cliff-linear` (e.g., TGE cliff + linear release) or `linear` token schedules (`transferable: true` if investor positions may be assigned; `cancelable: false` for credible investor commitment). Recipients claim vested tranches privately with `ClaimAsOf { to_private: true }` to a one-time blinded alias `P.blinded(o)` so post-claim holdings and movements are untraceable.

> **Privacy interaction with RFP-015 / RFP-016 private buys:** Both launchpads route private buys through a fresh, single-use ephemeral public account `A` (`deshield → buy → re-shield`; RFP-015 +Privacy #4, RFP-016 +Privacy #4: *"must never be reused across operations"*). In Vest, a schedule's `beneficiary` must be a **public** account (`program/src/lib.rs` / `docs/IDL.md`). A launchpad therefore cannot name a buyer's hidden private account as `beneficiary`, and naming `A` would force reuse of `A` at claim time. Post-sale vesting therefore applies to public-path buyers, allowlisted investor tables, or buyers who provide a dedicated public claim key (which later claims privately into their shielded wallet).

### 1.2 Creator collateral vesting (buyer protection after sale close)

- **RFP-017 (Soft Requirements):**
  > `Creator-controlled milestone authority is appropriate for team vesting, but creates a conflict of interest when vesting is used for buyer protection (e.g., creator collateral vesting from a token launch per [RFP-015](./RFP-015-bonding-curve-launchpad.md) or [RFP-016](./RFP-016-lbp-launchpad.md)): the creator could approve milestones and drain funds immediately. Delegating milestone authority to a governance body or multisig that excludes the creator prevents this.`
- **RFP-015 (Functionality 5):**
  > `After the sale closes, the creator can withdraw: - The full real collateral reserve, which never included protocol fees; no deduction occurs at withdrawal. ... - The DEX seed reserve R tokens (if not used for auto-graduation).`
- **RFP-016 (Functionality 5):**
  > `After the sale end timestamp passes, the creator can withdraw: - The collateral raised, net of the accrued protocol fee ... - Any unsold project tokens remaining in the pool.`

**With Vest today:** Lock the withdrawn collateral (native LEZ or collateral 0.4 token) in a `milestone` (or `cliff-linear`) schedule with:
- `beneficiary` = the project creator's public account,
- `milestone_authority` = a governance body or multisig excluding the creator,
- `cancelable = false` (or `cancel_authority` = that governance/multisig, so unvested collateral can be clawed back to the launchpad treasury/escrow creator if milestones fail),
- `transferable = false`.

### 1.3 Team, founder, advisor, and ecosystem allocations alongside a launch

- **RFP-017 (Overview & Design Rationale — Batch creation):**
  > `Token vesting is a prerequisite for credible token launches. Every protocol that issues a token must lock some allocation for founders, early contributors, or ecosystem reserves.`
  > `Token launches routinely create vesting schedules for many recipients simultaneously (co-founders, advisors, early contributors, investor tranches). Creating them one by one is gas-expensive and error-prone. Batch creation is a practical necessity, not a nice-to-have, for any real-world launch.`
- **RFP-015 (Functionality 2) / RFP-016 (Functionality 2):**
  > `Sale quantity D: the number of tokens available for purchase. All D tokens must be transferred from the creator at sale creation.` (RFP-015) / `Initial token deposit amount.` (RFP-016)

**With Vest today:** At launch, the project deposits the sale supply (`D + R` on RFP-015, initial pool supply on RFP-016) into the launchpad and locks the remaining team, advisor, investor, and ecosystem allocations in Vest via one or more batch transactions using the allocation-table hook (`vesting_sdk::allocations` / `vesting allocate`).

### 1.4 Post-graduation DEX seed / LP locks and unsold-token treasury locks

- **RFP-015 (Functionality 2 & Soft Requirements — Auto-graduation to DEX):**
  > `Optional: DEX seed quantity R: tokens reserved for post-graduation DEX seeding (may be zero).`
  > `Auto-graduation to DEX: when the supply target is reached and the sale auto-closes, the program can automatically deploy the accumulated real collateral reserve and the DEX seed reserve R tokens as liquidity into a LEZ DEX pool`
- **RFP-016 (Functionality 5):**
  > `Any unsold project tokens remaining in the pool.`

**With Vest today:**
- **Unsold project tokens** withdrawn after an LBP ends (or an ungraduated bonding curve closes) are 0.4 `token_core` tokens and can be locked directly in a Vest `cliff-linear`, `linear`, or `milestone` treasury schedule (`cancelable: false`).
- **DEX LP locks:** If the target LEZ DEX (RFP-004) represents LP shares as a fungible 0.4 `token_core` token, Vest can lock those LP tokens on an irrevocable `cliff-linear` schedule (single cliff at lock expiry, `cancelable: false`, `transferable: false`). If the DEX stores LP shares only as internal DEX-program state rather than a `token_core` token, Vest cannot escrow them (see §4.4).

### 1.5 Namespace protocol fee treasury schedules

- **RFP-015 (Functionality 8):**
  > `A collect instruction, callable by any account at any time, transfers the accrued amount to the treasury of the sale's namespace as configured at collection time and resets the counter`
- **RFP-016 (Functionality 10):**
  > `A collect instruction, callable by any account once the sale end timestamp has passed, transfers the accrued amount to the treasury of the sale's namespace as configured at collection time and resets the counter`

**With Vest today:** A namespace operator can distribute collected protocol fees (native LEZ or collateral token) from its namespace treasury into partner, referrer, or operator vesting schedules via the SDK or CLI.

---

## 2. Measured costs and batch limits

All figures below come from `docs/COSTS.md` and `docs/live/testnet-041-20261206.md`, measured with `--dry-run` against the deployed Vest program on the official LEZ v0.4.1 testnet (`testnet.lez.logos.co`, program `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN`, token program `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD`, base fee 8):

### Per-operation cost (official LEZ v0.4.1 testnet, 2026-12-06)

| Operation | Cycles (public part) | Wire bytes | Fee at head (native LEZ) |
|---|---:|---:|---:|
| Create, linear (native LEZ) | 87,764 | 874 | 709,104 |
| Create, milestone (native LEZ) | 89,214 | 894 | 720,864 |
| Create, token (`token_core`) | 164,572 | 1,003 | 1,324,600 |
| Create, token, with fee sponsor | 171,382 | 1,165 | 1,380,376 |
| Claim, public (native LEZ) | 57,565 | 709 | 466,192 |
| Claim, public (token) | 87,159 | 839 | 703,984 |
| Claim, private (token, holding init + sponsor draw) | – (+ proof, ~503 s on M4) | – | 5,967,472–5,967,504 |
| Cancel (native / token) | 77,228 / 115,541 | 733 / 863 | 623,688 / 931,232 |
| Signal milestone | 75,610 | 672 | 610,256 |
| Make irrevocable | 75,236 | 668 | 607,232 |
| Transfer beneficiary | 77,839 | 700 | 628,312 |

### Batch limits

- **Measured per-transaction limit (official LEZ v0.4.1 testnet):** **64 schedules per transaction** (`vesting_sdk::MEASURED_BATCH_LIMIT = 64`):
  - **64 native schedules:** 4,721,478 cycles, fee `37,929,512` native LEZ.
  - **64 token schedules:** 9,684,299 cycles — right at the **10,000,000-cycle** public transaction execution cap.
- **Program hard cap:** `vesting_core::MAX_BATCH = 140` (measured on rc3 at 146 native / 74 token cycles cap; on v0.4.1 keep batches at `≤ 64`, especially for token schedules).
- **Wallet default gas limit:** The LEZ wallet defaults to **2,000,000 gas**, which fits roughly **29 native** or **14 token** schedules. Any larger batch requires `--gas-limit 10000000` (a full 10M-gas batch reserves up to ~80,000,000 native LEZ at base fee 8).

---

## 3. Path A — Off-chain / app integration through the SDK and CLI (works today)

This is the recommended integration path for launchpad front-ends, backend workers, and TGE operators. The creator is a public account controlled by the launchpad treasury or the launching project; every schedule in a batch shares one creator and can fund an optional native LEZ sponsor float.

### 3.1 Allocation table format (JSON and CSV)

Both JSON and CSV tables are supported by `vesting_sdk::allocations` (CSV is parsed with a built-in comma/quote parser; no `csv` crate is required).

**CSV (`allocations.csv`):**

```csv
recipient,amount,kind,start,cliff,end,tranches,cancelable,transferable,cancel_authority,milestone_authority
alice.lez,1000000,cliff,1767225600000,1798761600000,1893456000000,,false,false,,
Public/5T7Az...,500000,linear,1767225600000,,1798761600000,,true,true,dao.lez,
Public/8kPq...,2000000,milestone,,,,"500000;1500000",false,false,,dao.lez
```

**JSON (`allocations.json`):** accepts a top-level array or `{"allocations": [...]}`; each row supports flat fields (`"kind": "linear" | "cliff" | "cliff-linear" | "milestone"`) or nested `{"type": ...}` objects (matching `create-batch`).

```json
{
  "allocations": [
    {
      "recipient": "alice.lez",
      "amount": "1000000",
      "kind": "cliff-linear",
      "start": 1767225600000,
      "cliff": 1798761600000,
      "end": 1893456000000,
      "cancelable": false
    },
    {
      "recipient": "Public/8kPq...",
      "amount": "2000000",
      "kind": "milestone",
      "tranches": ["500000", "1500000"],
      "cancelable": false,
      "milestone_authority": "dao.lez"
    }
  ]
}
```

### 3.2 Token sponsor floats

For token schedules (`token != [0u8; 32]`), the creator can attach a `Sponsor { deposit, per_claim }` float per schedule:
- At creation, Vest transfers `deposit` native LEZ from `(creator, native)` into each schedule's `(S, native)`.
- On each private token claim (`ClaimAsOf { to_private: true }`), Vest initializes the destination alias's token holding and transfers `min(per_claim, float)` native LEZ from `(S, native)` to that alias.
- Once nothing more can ever be claimed (`claimed >= total`, or `claimed >= vested_at_cancel` after a cancel), Vest returns any unused float to `creator` in the same transaction.
- **v0.4.1 caveat (`docs/IDL.md`):** On LEZ v0.4.1, a private transaction's fee must come from a pre-existing balance (either a pre-funded private account in the wallet or the claiming public beneficiary account), not from native LEZ received inside the claim itself. The sponsor draw therefore reimburses/tops up the alias on each private claim rather than self-funding a completely zero-balance first claim. Size `deposit = expected_private_claims × per_claim` (at ~6,000,000 native LEZ per private token claim on v0.4.1 testnet); note also the known limit in `docs/IDL.md` that a beneficiary can draw the float to a public account, capped by `deposit`.

### 3.3 Rust SDK (`vesting_sdk::allocations`)

```rust,ignore
use vesting_sdk::{
    parse_allocations, parse_public_address, plan_allocations, AllocationConfig, Client,
    SponsorConfig, TableFormat, MEASURED_BATCH_LIMIT,
};

let text = std::fs::read_to_string("allocations.csv")?;
let rows = parse_allocations(&text, TableFormat::Csv)?;

let mut config = AllocationConfig::new(creator_id, token_definition_id);
config.batch_size = MEASURED_BATCH_LIMIT; // 64
config.sponsor = SponsorConfig {
    deposit: 12_000_000,   // e.g. 2 private claims of 6M native LEZ
    per_claim: 6_000_000,
};

// Pass `vesting_sdk::names::resolve` (feature `names`) to resolve LNS names,
// or `parse_public_address` when all entries are Public/<base58> / base58 / 64-hex.
let plan = plan_allocations(&rows, &config, parse_public_address)?;

println!("rows: {}, batches: {}", plan.summary.total_rows, plan.summary.batch_count);
println!("total escrow: {}", plan.summary.total_escrow);
println!("total sponsor float: {}", plan.summary.total_sponsor_float);
println!("estimated fee: {} (reserve {})",
    plan.summary.total_estimated_fee.fee,
    plan.summary.total_estimated_fee.reserve);

// Submit each batch (<= 64 schedules per LEZ transaction):
let mut client = Client::new(backend);
let allocated = plan.execute(&mut client)?;
for item in allocated {
    println!("row {} -> schedule {}", item.row, item.schedule_id);
}
```

### 3.4 CLI (`vesting allocate`)

```sh
# 1. Validate every row and inspect the batch plan, escrow, sponsor float and fees (sends nothing):
vesting --profile lez-testnet --wallet ~/launchpad-wallet \
  allocate allocations.csv \
  --creator Public/<treasury> \
  --token <token-definition> \
  --sponsor-deposit 12000000 --sponsor-per-claim 6000000 \
  --dry-run

# 2. Send all batches sequentially and write row -> schedule_id mapping to results.json:
vesting --profile lez-testnet --wallet ~/launchpad-wallet \
  --gas-limit 10000000 \
  allocate allocations.csv \
  --creator Public/<treasury> \
  --token <token-definition> \
  --sponsor-deposit 12000000 --sponsor-per-claim 6000000 \
  --out results.json
```

If a later batch fails mid-run, any earlier batches' `row -> schedule_id` mappings are flushed to `--out` before exiting so already-created schedules are never lost.

---

## 4. Path B — On-chain composition (chained call from another LEZ program)

In LEZ v0.4.1's actor model, a launchpad program `L` can compose with Vest (`V`) inside a single atomic transaction by emitting a synchronous message (`SyncMessage`) to `Actor::new(X, V)`.

### 4.1 How Vest dispatches a chained call

In `program/src/lib.rs` (`handle`):

```rust,ignore
if input.from == Some(clock::clock_actor()) {
    return on_clock(input);
}
if input.from_own_program() {
    return on_internal(input);
}
on_instruction(input)
```

A `SyncMessage` sent by launchpad program `L` has `input.from = Some(Actor::new(caller_acct, L))`. Because `L != clock` and `L != V`, Vest routes it straight into `on_instruction(input)`.

The launchpad sends Borsh-serialized `vesting_program::Instruction::Create { schedules: Vec<NewSchedule> }` (enum tag `0`, IDL `idl/vesting.json`) to `Actor::new(X, V)`, where `X` is the schedule creator account.

For each `NewSchedule` `n` in `schedules`, Vest derives:

```text
seed = PdaSeed::new(SHA256("/RFP017/vesting/schedule/v1" || X || n.nonce))
S    = AccountId::for_public_pda(V, seed)
```

and emits:
1. `SyncMessage` to `(S, V)` with `Internal::Create(n)` and `.with_pda_seeds([seed])`.
   - `(S, V)` stores `Pending::Create` and calls `clock::clock_actor()` (`ReadTimestamp { granularity: 1 }`).
   - In the clock's reply, `(S, V)` runs `vesting_core::create`, stores `ScheduleState`, and emits `ProgramEvent` (`vesting::Created`).
2. Escrow funding from `X`:
   - **Native (`Asset::Native`):** `native_token::Message::Transfer { to: S, amount: n.total }` to `Actor::native_balance(X)` with `.with_lent_grant(input)`.
   - **Token (`Asset::Token { program: T, definition: D }`):**
     - `token_core::Message::InitializeHolding { definition: D }` to `Actor::new(S, T)` with `.with_pda_seeds([seed])`.
     - `token_core::Message::Transfer { to: S, amount: n.total }` to `Actor::new(X, T)` with `.with_lent_grant(input)`.
     - If `sponsor` has `deposit > 0`: `native_token::Message::Transfer { to: S, amount: sp.deposit }` to `Actor::native_balance(X)` with `.with_lent_grant(input)`.

### 4.2 Accounts and authorities the caller MUST pass

Every actor touched anywhere in the transaction must be declared up front in the outer transaction's `AccountMention` list, and every program in the transaction's `ProgramCatalog` (`[L, V, clock]` plus `T` for tokens):

| Actor | Role | Authority / Grant needed |
|---|---|---|
| `(X, V)` | Creator's Vest actor (receiver of `Instruction::Create`) | Must be authorized (`input.is_authorized()` on `(X, V)`) |
| `(X, native)` | Creator's native LEZ balance (if `Asset::Native` or `sponsor.deposit > 0`) | Grant over `(X, native)` must be present in `input.grants` delivered to `(X, V)` so `.with_lent_grant(input)` can debit it |
| `(X, T)` | Creator's token holding (if `Asset::Token`) | Grant over `(X, T)` must be present in `input.grants` delivered to `(X, V)` so `.with_lent_grant(input)` can debit it |
| `(D, T)` | Token definition actor (if `Asset::Token`) | Read-only (`PublicNoSign`) |
| `(S_i, V)` for each schedule `i` | New schedule state PDA | `PublicNoSign` (Vest authorizes via its own `.with_pda_seeds([seed_i])`) |
| `(S_i, native)` for each native or sponsored schedule `i` | Schedule native escrow / sponsor float | `PublicNoSign` |
| `(S_i, T)` for each token schedule `i` | Schedule token escrow holding | `PublicNoSign` (Vest authorizes `InitializeHolding` via `.with_pda_seeds([seed_i])`) |
| `(CLOCK_PROGRAM_ACCOUNT_ID, clock)` | LEZ system clock actor | `PublicNoSign` |

When `X` is the transaction's signing public account (e.g., the project creator or launchpad operator calling `L::close_and_vest`), the wallet authorizes `(X, L)`, `(X, V)`, `(X, T)`, and `(X, native)` in the transaction, and `L` forwards the grants over `(X, V)`, `(X, T)`, and `(X, native)` on its `SyncMessage` to `(X, V)` via `.with_grants(...)`.

### 4.3 What Vest checks on chain

Any violation panics inside Vest and reverts the **entire** chained transaction atomically:
- `input.is_authorized()` on `(X, V)` (`"vesting: <X> did not authorize this call"`).
- `!schedules.is_empty()` (`"vesting: empty batch"`) and `schedules.len() <= 140` (`"vesting error 7"`).
- `Asset::Native` refuses any `Some(sponsor)` (`"vesting: a fee sponsor is for token schedules"`).
- `(S_i, V)` must have empty pre-state (`"vesting: schedule <S> exists"` — duplicate `(X, nonce)` reverts) and match `schedule_address(V, X, nonce)`.
- Clock reply must come strictly from `clock::clock_actor()`.
- All `vesting-core::create` rules: `total > 0` (code 1), `start < end` / `start <= cliff < end` (code 2), milestone tranches non-empty (code 3), `<= 32` tranches (code 4), no zero tranche (code 5), `sum(tranches) == total` (code 6), no overflow (code 22).
- Underlying `native_token` / `token_core` balance and holding checks when transferring escrow and sponsor deposits.

### 4.4 What is NOT possible yet (plain limits)

Without changing Vest's on-chain program (or LEZ runtime capabilities), the following are **not** possible today:

1. **Direct single-hop debit from a launchpad vault PDA `P` without multi-actor grants:** Vest's `on_instruction` debits `(X, T)` and `(X, native)` using `.with_lent_grant(input)` (re-lending grants that `input` already holds over `X`). In LEZ v0.4.1, a launchpad program `L` holding PDA seed for its vault `P` can authorize `(P, V)` via `.with_pda_seeds([vault_seed])`, but if `L` cannot simultaneously grant `(P, T)` and `(P, native)` into `(P, V)` in one hop, `L` must either withdraw funds to a signing public account `X` first (in the same or a prior step) or wait for a future Vest program revision that accepts pre-transferred/pull-style deposits from a calling program.
2. **Automatic vesting of private-path buys (`deshield → ephemeral A → buy → re-shield`):** Vest requires a public `beneficiary` account (private accounts cannot hold schedule roles because clock-reading operations must be public). An RFP-015/016 buy from a single-use ephemeral account `A` cannot name the buyer's private account as `beneficiary`, and naming `A` breaks single-use ephemerality (`+Privacy #4`). Buyers who want vested tokens must supply a dedicated public beneficiary key (and can still claim privately from Vest via `ClaimAsOf { to_private: true }`).
3. **Dynamic / unbounded schedule lists in a chained call:** LEZ requires every touched actor `(S_i, V)`, `(S_i, T)`, `(S_i, native)` to be pre-declared in the transaction. A launchpad program cannot dynamically create schedules for unknown addresses or nonces unless the submitting client pre-computes every `S_i` and includes it in the transaction's `AccountMention`s.
4. **Escrowing non-`token_core` LP positions:** Vest only escrows `Asset::Native` and `Asset::Token { program, definition }` implementing `token_core::Message` (`InitializeHolding`, `Transfer`). If a LEZ DEX does not issue fungible `token_core` LP tokens, Vest cannot lock those LP positions.
5. **Large batches inside a chained transaction:** A single LEZ public transaction is capped at 10,000,000 cycles. Because 64 token schedules alone use 9.68M cycles, chaining Vest `Create` inside a launchpad `close`/`withdraw`/`graduate` transaction only fits a small number of schedules (e.g., 1 creator-collateral lock or 1 LP lock). Multi-recipient allocation tables (team/investors) should use Path A's dedicated batch transactions.
6. **Zero-balance first private token claim:** On LEZ v0.4.1, private transaction fees must come from a pre-existing balance; Vest's `Sponsor` float tops up the alias after the claim rather than self-funding an unfunded account's first claim (`docs/IDL.md`).
7. **Synchronous on-chain schedule queries & integrator fees:** Vest has no on-chain view call (off-chain clients read `(S, V)` state directly and evaluate `vesting-core`), charges zero protocol fee with no broker/integrator fee-split hook, and does not enforce a canonical token-program allowlist on chain (launchpads must pin the canonical token program id in their own configuration).
