# Claiming without Vest or Basecamp

You do **not** need Basecamp, the Vest mini-app, Names Wallet, or any server operated by us to
claim your vested tokens:

- **Schedules never expire.** Once tokens have vested (including tokens that vested before a
  cancellation), they remain locked in the schedule's on-chain escrow account until you claim them.
- **Only the beneficiary's key can claim.** Every claim requires authorization from the schedule's
  current beneficiary account `(beneficiary, V)`. Neither the creator nor Vest's authors can claim
  your tokens for you (subject on `lez-testnet` to the temporary testnet updatability note in
  [`docs/USER-GUIDE.md`](USER-GUIDE.md#who-you-trust)).
- **Nothing of ours has to be running.** All schedule state and escrowed funds live on the LEZ
  chain. As long as you have your beneficiary key (or recovery phrase), the schedule address `S`,
  and any LEZ RPC endpoint serving that chain, you can claim directly.

Below are two ways to claim: (a) with the standalone `vesting` CLI and a LEZ wallet folder, and
(b) with any other LEZ tool using the published IDL (`idl/vesting.spel.json`).

---

## (a) Claiming with the `vesting` CLI and a LEZ wallet folder

Everything below is verified against `cli/src/main.rs`, `cli/src/args.rs`, and `sdk/src/lez.rs`.

### 1. Build the CLI with the LEZ backend

Requires the Rust + RISC Zero toolchain (`rzup install rust`, `rzup install cargo-risczero 3.1.0`):

```sh
cargo build --release -p vesting-cli --features lez
```

### 2. Prepare your wallet folder

Point `--wallet` at your existing LEZ v0.4.1 wallet folder (for example `~/.lee/wallet`) that holds
your beneficiary public account (and, for private claims, your private account).

If you are restoring on a fresh machine from a secret key (not verified end-to-end with a BIP39
seed restore command — **not verified** for `wallet account import` with a mnemonic; `account import
public --secret <hex>` is verified in `scripts/e2e.sh:56`):

```sh
V="target/release/vesting --profile lez-testnet --wallet ./my-wallet"
$V wallet init                                       # prints recovery phrase once; asks for password
$V wallet account import public --secret <64-hex>    # imports an existing public key
```

Make sure your public beneficiary account holds enough native LEZ to pay the transaction fee
(~0.5M–0.9M LEZ for a public claim, ~5.6M–6.4M LEZ reserve for a private claim; see
[`docs/COSTS.md`](COSTS.md)).

### 3. Import the schedule by address and inspect it

```sh
V="target/release/vesting --profile lez-testnet --wallet ./my-wallet --lez-map ./my-ids.json"

# Import the schedule account S (base58 or 64-char hex). Prints its local id (e.g. 0).
$V import <schedule-address>

# Check state, vested amount, next unlock, and simulated fee (sends nothing):
$V show 0
$V summary 0
```

> **Earlier testnet deployment (`H4BEP7…`):** if the schedule was created on Vest's first testnet
> deployment, add `--program H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` to every command above
> and below (the CLI automatically uses its pinned token program `DtFUN7…`).

### 4. For token schedules (public claim only): ensure a receive holding exists

On LEZ, each public account holds at most one token definition. If your beneficiary account (or
another account in your wallet folder) does not already hold the schedule's token, create your
fixed receive account (ATA) once:

```sh
# Check whether your fixed receive account already exists:
$V token-account <token-definition> --owner <beneficiary-address>

# If `exists false`, create it once (dry-runs the fee first):
$V token-account <token-definition> --owner <beneficiary-address> --create
```

(Private claims do **not** require a pre-existing token holding; the Vest program initializes the
one-time alias holding during `ClaimAsOf`.)

### 5. Claim

**Public claim** (prints the destination before sending):

```sh
# Default destination: beneficiary holding -> fixed ATA -> existing wallet holding
$V claim 0

# Or send to a specific public account that already holds the token (or any public account for LEZ):
$V claim 0 --to <public-destination-address>
```

**Private claim** (proves locally on your machine; shows simulated fee, fee check, and privacy
disclosure before asking `[y/N]`):

```sh
$V summary 0 --to-private <private-account-address>
$V claim 0 --to-private <private-account-address>
```

Add `--dry-run` before `claim` to simulate cycles, wire bytes, and fee without sending anything.

### 6. Verify confirmation

```sh
$V show-tx <tx-hash>        # checks inclusion and 6-block finality
$V show 0                   # reads updated `claimed` from chain
$V balance <account>        # checks native LEZ (and token balance with --profile)
```

---

## (b) Claiming with any other tool, from `idl/vesting.spel.json`

Every byte offset, tag, PDA seed, and actor requirement below is verified from
`idl/vesting.spel.json`, `program/src/lib.rs`, `sdk/src/lez.rs`, and `networks/lez-testnet.json`.
Building and signing a raw transaction in a third-party wallet or custom LEZ client outside
`vesting` / `sdk` was **not verified** live here.

### 1. Network and program IDs (`lez-testnet`)

| Item | Value |
|---|---|
| RPC | `https://testnet.lez.logos.co` |
| Zone ID | `52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb` |
| Current Vest program `V` | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` |
| Canonical token program `T` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` |
| Earlier Vest program (read/claim/cancel only) | `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` (token program `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD`) |
| Config PDA `C` | `AccountId::for_public_pda(V, PdaSeed::new(SHA256("/RFP017/vesting/config/v1")))` (`program/src/lib.rs:215, 230-237`) |
| Native token program | LEZ built-in `NATIVE_TOKEN_PROGRAM_ID` |
| Clock actor | `(CLOCK_PROGRAM_ACCOUNT_ID, clock_account_id())` (LEZ built-in `/LEZ/ClockProgramAccount/0000000`) |

If you know `(V, creator, nonce)` instead of `S`, derive the schedule address offline:

```text
S = AccountId::for_public_pda(V, PdaSeed::new(SHA256("/RFP017/vesting/schedule/v1" || creator || nonce)))
```

You can inspect the schedule's current state without any wallet by calling JSON-RPC
`getAccountView` with `[{"account_id": "<S>", "program_account_id": "<V>"}]` and Borsh-decoding
`ScheduleState` (layout in `idl/vesting.spel.json`).

### 2. Claim message layout (Borsh, 74 bytes)

The published IDL (`idl/vesting.spel.json:21-65`) defines two claim instructions. Both are sent as
the root message to the beneficiary's own actor **`(beneficiary, V)`**:

#### Option 1: `Instruction::ClaimAsOf` (recommended; works for public and private claims, no clock read)

| Byte offset | Length | Field | Type (Borsh) | Value |
|---:|---:|---|---|---|
| `0` | 1 | variant tag | `u8` | `0x02` (`ClaimAsOf`) |
| `1..33` | 32 | `schedule` | `AccountId` (`[u8; 32]`) | Schedule account `S` (raw 32 bytes) |
| `33..65` | 32 | `to` | `AccountId` (`[u8; 32]`) | Destination account (public account, or blinded alias `P.blinded(opening)` for private; **never** `S` or all-zeros) |
| `65` | 1 | `to_private` | `bool` (`u8`) | `0x00` (public) or `0x01` (private) |
| `66..74` | 8 | `as_of` | `u64` (little-endian) | Unix timestamp in **milliseconds** (`<=` the including block's timestamp; e.g. the last block timestamp from the clock actor, or `end` once fully vested) |

The program sets `validity.timestamps.start() = Some(as_of)`, so the transaction is valid in any
block whose timestamp is `>= as_of` and pays `vested_at(max(as_of, last_time)) - claimed`.

#### Option 2: `Instruction::Claim` (public claims only; reads the LEZ clock actor)

| Byte offset | Length | Field | Type (Borsh) | Value |
|---:|---:|---|---|---|
| `0` | 1 | variant tag | `u8` | `0x01` (`Claim`) |
| `1..33` | 32 | `schedule` | `AccountId` (`[u8; 32]`) | Schedule account `S` |
| `33..65` | 32 | `to` | `AccountId` (`[u8; 32]`) | Public destination account (**never** `S` or all-zeros) |
| `65` | 1 | `to_private` | `bool` (`u8`) | **Must be `0x00`** (`true` panics: `"vesting: private claims must use ClaimAsOf"`) |
| `66..74` | 8 | `granularity` | `u64` (little-endian) | Clock rounding granularity in ms (use `1`; values `< 1` are clamped to `1`) |

### 3. Accounts in order and who signs

Declare each `(account, program)` actor once (deduplicated) in the transaction, in this order
(verified against `sdk/src/lez.rs:2745-2883` and `program/src/lib.rs:444-475, 700-822`). Let
`escrow` be `NATIVE_TOKEN_PROGRAM_ID` for native LEZ schedules or `T` for canonical token schedules.

#### Public claim (`to_private = false`)

| # | Actor `(account, program)` | Signs? | When needed | Role |
|---:|---|---|---|---|
| 1 | `(beneficiary, V)` | **Yes** | Always | Root call target; proves caller is `schedule.beneficiary` and pays tx gas |
| 2 | `(S, V)` | No | Always | Schedule state PDA |
| 3 | `(S, escrow)` | No | Always | Schedule escrow balance / holding |
| 4 | `(C, V)` | No | Token schedules only | Write-once canonical token config PDA |
| 5 | `(to, escrow)` | No\* | Always | Recipient balance / holding. **Must be declared** so LEZ credits atomically in the same transaction (V-06). For token schedules, `(to, T)` must already exist for definition `D`. |
| 6 | `(CLOCK_PROGRAM_ACCOUNT_ID, clock_account_id())` | No | `Claim` (tag 1) only | LEZ clock actor (`ReadTimestamp`); omit for `ClaimAsOf` |
| 7 | `(S, native)` | No | Token schedules with `float > 0` | Fee float source (refunded to creator when the final claim empties `claimable_ever`) |
| 8 | `(creator, native)` | No | Token schedules with `float > 0` | Receives unused fee float refund on the final claim |

\*Note on row 5: `program/src/lib.rs` does not require a signature on `(to, escrow)` for a public
claim, and `sdk/src/lez.rs` declares `(to, escrow)` without signing when `to != beneficiary`. When
`to == beneficiary`, `sdk/src/lez.rs:2821` currently passes `(beneficiary, escrow)` with signing
(see V-12); omitting that signature when `to == beneficiary` has **not been verified** on chain.

#### Private claim (`ClaimAsOf`, tag 2, `to_private = true`)

Choose a fresh 32-byte random `opening`, compute the one-time blinded alias
`alias = private_account.blinded(&opening)`, and supply `opening` in the private witness:

| # | Actor `(account, program)` | Signs / authorizes? | When needed | Role |
|---:|---|---|---|---|
| 1 | `(beneficiary, V)` | **Yes** (public signer) | Always | Root call target; authorizes claim as `schedule.beneficiary` |
| 2 | `(S, V)` | No | Always | Schedule state PDA |
| 3 | `(S, escrow)` | No | Always | Schedule escrow balance / holding |
| 4 | `(C, V)` | No | Token schedules only | Write-once canonical token config PDA |
| 5 | `(alias, escrow)` | **Authorizes** (token) / No (native) | Always (with `opening` in witness) | Blinded recipient note; token claims call `InitializeHolding` on `(alias, T)` |
| 6 | `(D, T)` | No | Token schedules only | Token definition account read by `InitializeHolding` |
| 7 | `(alias, native)` | **Authorizes** (with `opening` in witness) | Token schedules only | Receives optional sponsor fee-float draw |
| 8 | `(S, native)` | No | Token schedules only | Schedule native balance holding sponsor float |
| 9 | `(beneficiary, native)` | **Yes** (public signer) | When public beneficiary pays tx gas | Public fee payer balance (required if no pre-funded private account pays the fee) |
| 10 | `(creator, native)` | No | Token schedules with `float > 0` | Receives unused fee float refund on the final claim |

**Program catalog:** include `V` (plus `T` for token schedules, and the LEZ clock program if using
`Claim` tag 1).

**Safety checks when building by hand:**
- Never set `to = S` or `to = 0x00..00` (the deployed program does not reject `to == S`, which
  would consume the claim and lock the tokens in escrow; see V-05).
- Always declare `(to, escrow)` in the transaction (see V-06).
- Submitting a raw claim transaction using a third-party LEZ tool outside `vesting` was **not
  verified** in this document.
