# Vest — vesting program IDL

The interface of the vesting program for LEZ v0.4.0-rc3 (`program/src/lib.rs`, crate
`vesting-program`). Every rule is `vesting-core`'s (`core/`); the program only routes messages,
reads the clock, keeps state and moves tokens. The SDK's LEZ backend (`sdk/src/lez.rs`) and the
CLI use these types directly.

The machine-readable IDL is **`idl/vesting.spel.json`**, generated with **SPEL v0.8.1** via
`scripts/generate-idl.sh` from `idl-source/` in SPEL's IDL v2 format (`version`, `name`,
`messages` with positional Borsh tags, `state_types`, `events` with `sha256("vesting::<Event>")[..8]`
selectors, and `types`). It covers all eight messages (including `InitConfig`), the schedule and
config states (`ScheduleState`, `ConfigState`), and all seven events (including
`ConfigInitialized`), and `idl-check` verifies it byte for byte against the program's own Borsh
encoding (`cargo test -p idl-check` or `cargo run -p idl-check -- idl/vesting.spel.json`). The
earlier hand-written **`idl/vesting.json`** is kept as a reference and remains byte-checked
alongside `idl/vesting.spel.json`. Details on how SPEL v0.8.1 generates and checks the IDL are in
`docs/SPEL-GAP.md`.

## Deployments

| Chain | Program id (hex) | Image id | Updatable |
|---|---|---|---|
| Official LEZ v0.4.1 testnet (testnet.lez.logos.co), deployed 2026-12-03, updated in place 2026-12-06 to the reproducible build of `b0e284e` ([run](https://github.com/jefdiesel/vest/actions/runs/47709430750)); evidence: docs/live/testnet-041-20261206.md | `041ce26ec3b0f4075dea37fb67ee99b720240bf4702a5bc4d24586618b6834e9` (`H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN`) | `2358eeff8892b8a5f612da9a7c0821c177689b8665c3413f946ecfc489999a44` | yes |
| Public rc3 demo chain (lez.nameswallet.app), 2026-11-20, updated in place 2026-11-26 to the reproducible Docker build | `1a0cd691626eed61f82296bfd9d89609453a8fa8c947994a70dd1cbaa661327d` | `6840821cf8104b4d027b97f52d2cf3d2adcf84d95a052e4e5704fe7fd299b81e` | yes (loader header flag 0) |

Token schedules use the 0.4 fungible token program of logos-blockchain/lez-programs (`cad71fc`,
`programs/token`), deployed wherever the token lives.

## Message model (LEZ 0.4 actors)

A program's state lives in *actors*: `(account, program)` pairs. Every operation is a **root call
to the caller's own actor `(X, V)`** of this program `V`; it must be authorized (X signed the
transaction, or a program holding X's PDA seed called it). That actor forwards an internal message
to the schedule actor `(S, V)`, which identifies the caller by `input.from` (set by the executor,
not by the caller). Operations other than an "as of" claim then read the clock: `(S, V)` stores the
request (`pending`), sends `ReadTimestamp` to the clock, and finishes in the clock's reply, which it
accepts only from `clock_actor()`. All of this is one transaction; any error reverts all of it.

## Accounts

| Account | Actors used | Derivation |
|---|---|---|
| Schedule `S` | `(S, V)`: [`ScheduleState`](#state); `(S, native)`: native escrow, or the token fee float; `(S, T)`: token escrow holding | `S = AccountId::for_public_pda(V, SHA256("/RFP017/vesting/schedule/v1" ‖ creator ‖ nonce))`; `nonce` is 32 bytes chosen by the creator (the SDK uses a random 8-byte map tag + the local id) |
| Config `C` | `(C, V)`: [`ConfigState`](#state) (write-once canonical token program id) | `C = AccountId::for_public_pda(V, SHA256("/RFP017/vesting/config/v1"))`; initialized once by `(V, V)` via `InitConfig`; read by every token `Create`, `Claim`, `ClaimAsOf`, and `Cancel` |
| Caller `X` (creator, beneficiary, an authority) | `(X, V)` (no state), `(X, native)` or `(X, T)` when it pays | its own account; signs |
| Destination | `(to, native)` or `(to, T)` | a public account, or a one-time alias `P.blinded(o)` of a private account `P`, whose opening `o` stays in the claimant's proof |
| Clock | `(CLOCK_PROGRAM_ACCOUNT_ID, clock)` | LEZ builtin, `/LEZ/ClockProgramAccount/0000000` |
| Token definition | `(D, T)` | needed when a token holding is initialized |

Only deliveries from `(S, V)` carrying `S`'s seed are authorized on `S`: nobody holds a key for it.

## Types

| Name | Borsh | Meaning |
|---|---|---|
| `AccountId` | `[u8; 32]` | LEZ account id |
| `Amount` | `u128` | token amount |
| `Timestamp` | `u64` | milliseconds (the LEZ clock's unit) |
| `Asset` | enum: `0 Native`, `1 Token { program: AccountId, definition: AccountId }` | what the schedule escrows |
| `Sponsor` | `{ deposit: u128, per_claim: u128 }` | token schedules: native LEZ the creator deposits, and what each private claim draws |
| `ScheduleKind` | core enum: `0 CliffLinear { start, cliff, end }`, `1 Linear { start, end }`, `2 Milestone { tranches: Vec<u128> }` | |
| `NewSchedule` | `{ nonce: [u8;32], beneficiary, asset: Asset, total: u128, kind: ScheduleKind, cancelable: Option<bool>, transferable: Option<bool>, cancel_authority: Option<AccountId>, milestone_authority: Option<AccountId>, sponsor: Option<Sponsor> }` | `None` = the RFP defaults (cancelable, not transferable, authorities = creator) |

## Instructions

The root message is the borsh enum `Instruction`, sent to the caller's own actor `(X, V)`.

| Tag | Instruction | Caller `X` | Accounts besides `(X, V)` | Clock |
|---|---|---|---|---|
| 0 | `Create { schedules: Vec<NewSchedule> }` | creator (pays) | per schedule `(S, V)`, `(S, native|T)` (+ `(S, native)` with a sponsor); `(X, native|T)`; `(D, T)` and `(C, V)` for tokens | yes |
| 1 | `Claim { schedule, to, to_private: bool, granularity: u64 }` | beneficiary | `(S, V)`, `(S, escrow)`, destination (+ `(C, V)` for tokens) | yes, rounded down to `granularity` ms (≥ 1); public claims only (`to_private = false`; private claims must use `ClaimAsOf`) |
| 2 | `ClaimAsOf { schedule, to, to_private: bool, as_of: u64 }` | beneficiary | as `Claim` | no: pays what vested by `as_of`; the transaction is valid only in blocks with timestamp ≥ `as_of` |
| 3 | `Cancel { schedule }` | cancel authority | `(S, V)`, `(S, escrow)`, creator's escrow actor (refund) (+ `(C, V)` for tokens) | yes, 1 ms (fixed) |
| 4 | `MakeIrrevocable { schedule }` | cancel authority or creator | `(S, V)` | yes |
| 5 | `SignalMilestone { schedule, index: u32 }` | milestone authority | `(S, V)` | yes |
| 6 | `TransferBeneficiary { schedule, new_beneficiary }` | beneficiary (transferable schedules) | `(S, V)` | yes |
| 7 | `InitConfig { token_program: AccountId }` | program header key `V` (`(V, V)` only, write-once) | `(C, V)` | no |
| 8 | `TopUpFloat { schedule, amount: u128 }` *(program version next)* | anyone (payer signs) | `(X, native)`, `(S, V)`, `(S, native)` | no |
| 9 | `WithdrawFloat { schedule }` *(program version next)* | creator | `(S, V)`, `(S, native)`, `(creator, native)` | yes, 1 ms (fixed) |

Notes:
- **Create** sends, per schedule, the seeded `Create` to `(S, V)` (which admits the new account `S`
  and stores the schedule) and then the escrow transfer from the creator: a native `Transfer`, or
  `InitializeHolding` on `(S, T)` (seeded) + token `Transfer`, and the sponsor deposit. At most
  `MAX_BATCH` = 120 schedules (measured limit on LEZ v0.4.1, see `docs/COSTS.md`).
- **Claims to a private account** (`to_private = true`) must use `ClaimAsOf` and go to a one-time
  alias. For a token, the program first sends `InitializeHolding` to `(to, T)` (a no-op when the
  holding exists; the transaction authorizes the private account), then draws `min(per_claim, float)`
  native LEZ from `(S, native)` to the same alias. Note: on LEZ v0.4.1, a private transaction's fee
  must come from a pre-existing balance (a pre-funded private account in the wallet or the public
  beneficiary caller), not from native LEZ received inside the claim itself; the sponsor draw tops
  up the alias after the claim rather than self-funding a zero-balance first claim.
- When nothing more can ever be claimed (claimed = total, or = vested at cancellation), the unused
  float goes back to the creator in the same transaction. In program version next: anyone may also
  add native LEZ to a sponsored schedule's float (`per_claim > 0`) via `TopUpFloat`, and the creator
  may withdraw the entire remaining float via `WithdrawFloat` once the schedule is cancelled, fully
  claimed, or more than `FLOAT_WITHDRAW_GRACE_MS` (30 days = 2,592,000,000 ms) past `end` (without
  touching the vesting escrow).
- **Cancel** refunds `total − vested_at_cancel` to the creator; what vested stays claimable.
- **MakeIrrevocable (V-10)** accepts either `cancel_authority` **or** `creator` (`core/src/ops.rs:256`). When a separate `cancel_authority` was nominated, the creator can still end that authority's right to cancel (giving up its own potential refund).
- **Sink guards (V-05, program version next):** `Create`, `TransferBeneficiary`, `Claim`, and
  `ClaimAsOf` refuse a beneficiary or claim destination equal to the zero address, the schedule's
  own account `S` (covering `(S, V)`, `(S, native)`, and `(S, T)`), or the program's config PDA `C`
  (error codes `31` and `32`). General "unsignable" account detection is not possible on chain
  because arbitrary 32-byte account ids carry no signability metadata.

## State

`(S, V)` holds `ScheduleState`:

`version u8 (= 1) · nonce [32] · asset Asset · schedule Option<vesting_core::Schedule> ·
float u128 · per_claim u128 · pending Option<Pending>`

`schedule` is `vesting-core`'s `Schedule` verbatim (layout in `docs/EVENTS.md`, "State layout"):
times, claimed, authorities, milestone bitmap and the cancel record (`at`, `vested_at_cancel`)
survive a cancel. It is `None` only inside the creating transaction, between the `Create` and the
clock's reply; `pending` is set and cleared within one transaction.

`(C, V)` holds `ConfigState` (write-once, 34 bytes):

`tag u8 (= 0xC0) · version u8 (= 1) · token_program AccountId [32]`

The leading tag `0xC0` cannot collide with `ScheduleState.version` (`1`), and `load`/`load_config`
also check the receiver address against `config_address(&V)` so `(C, V)` and `(S, V)` can never be
confused. Native LEZ schedules and non-asset operations (`MakeIrrevocable`, `SignalMilestone`,
`TransferBeneficiary`) never touch `(C, V)`. Every token `Create`, `Claim`, `ClaimAsOf`, and
`Cancel` sends read-only `Internal::AssertTokenProgram` to `(C, V)`, failing closed with error code
`24` if `(C, V)` is uninitialized or does not match.

## Errors

A refused operation panics, which reverts the whole transaction; the wallet's simulation shows the
text before anything is sent. Core errors read `vesting error <code>: <message>` with the stable
codes of `core/src/error.rs`:

| Code | Name | Plain message (short form) |
| --- | --- | --- |
| 1 | `ZeroTotal` | Total must be greater than zero. |
| 2 | `InvalidTimes` | Check start, cliff and end. |
| 3 | `EmptyTranches` | A milestone schedule needs at least one tranche. |
| 4 | `TooManyTranches` | Reduce the tranche count. |
| 5 | `ZeroTranche` | Give the tranche a positive amount. |
| 6 | `TrancheSumMismatch` | Tranche amounts must sum to the total. |
| 7 | `BatchTooLarge` | Split the batch (more than `MAX_BATCH`). |
| 8 | `BatchItemFailed` | See the indexed item error (client side). |
| 9 | `NothingClaimable` | See the `WaitingFor` reason and the next unlock time. |
| 10 | `NotBeneficiary` | Only the current beneficiary may claim or transfer. |
| 11 | `NotCancelAuthority` | Only the cancellation authority may cancel or make irrevocable. |
| 12 | `NotMilestoneAuthority` | Only the milestone authority may signal. |
| 13 | `NotMilestoneSchedule` | Milestones need a milestone schedule. |
| 14 | `NotCancelable` | The schedule is irrevocable. |
| 15 | `AlreadyCancelled` | The schedule was already cancelled. |
| 16 | `AlreadyIrrevocable` | The change is one-way. |
| 17 | `CancelledSchedule` | Operation not allowed after cancellation. |
| 18 | `MilestoneAlreadySignalled` | A milestone cannot unlock twice. |
| 19 | `MilestoneOutOfRange` | Check the tranche count. |
| 20 | `NotTransferable` | Transferability was fixed at creation. |
| 21 | `SameBeneficiary` | Choose a different beneficiary. |
| 22 | `ArithmeticOverflow` | Check the amounts. |
| 23 | `VersionMismatch` | Unsupported state version. |
| 24 | `NonCanonicalTokenProgram` | Token program is not the canonical one pinned in `(C, V)` (or `(C, V)` is uninitialized). |
| 25 | `InvalidTokenDefinition` | Token schedule requires a non-zero token definition address. |
| 26 | `ZeroFloatAmount` | Fee float top-up amount must be greater than zero. |
| 27 | `NoFloatSponsor` | Schedule was not created with a fee float (`per_claim == 0`) and cannot be topped up. |
| 28 | `NotCreator` | Only the schedule's creator may withdraw the fee float. |
| 29 | `NoFloatToWithdraw` | Schedule has no remaining fee float to withdraw. |
| 30 | `FloatNotWithdrawable` | Float is withdrawable only once cancelled, fully claimed, or more than 30 days past `end`. |
| 31 | `SinkBeneficiary` | Beneficiary cannot be zero, the schedule's own account `S`, or the config PDA `C`. |
| 32 | `SinkDestination` | Claim destination cannot be zero, the schedule's own account `S`, or the config PDA `C`. |
| 1000 | SDK `Backend` error | Backend/chain failure (client only). |
| 1001 | SDK `TargetNotPrivate` | Private claim target is not a private account of the wallet (client only). |
| 1002 | SDK `NonCanonicalTokenProgram` | Token schedule or operation uses a non-canonical token program (client only). |

Program-level refusals without a core code: `vesting: <X> did not authorize this call` (an
unsigned root call, e.g. a forged clock reply sent to a schedule), `vesting: schedule <S> exists`,
`vesting: address does not match creator and nonce`, `vesting: a clock read is already pending`.

## Events

One `ProgramEvent` per transition, emitted by `(S, V)`: `selector` = the first 8 bytes of
`SHA256("vesting::<Variant>")`, `data` = borsh `VestingEvent { schedule: AccountId, event:
vesting_core::Event }`. Layouts and the storage caveat are in `docs/EVENTS.md`.

## Read-only queries

There are no view calls: clients read `(S, V)` (`getAccountView` / `getAccount`) and evaluate
`claimable` and `next_unlock` with `vesting-core` at the chain clock's time, as the SDK does
(`Client::claimable`, `Client::pre_claim_summary`).

## Known limit: the token fee float

`to_private` is the claimant's statement: the program cannot tell a one-time alias of a private
account from a public account the beneficiary controls (both are 32-byte ids, and the holding
initialization succeeds for any account the transaction authorizes). So a beneficiary can send a
"private" token claim to a public account they sign for and receive the `per_claim` draw as plain
LEZ, and can repeat it with small claims. The creator's loss is capped by the sponsor `deposit`,
which is meant for that beneficiary's fees anyway; size it as (expected private claims × fee). The
unused rest returns to the creator when the schedule is fully claimed. A sound check needs the
runtime to tell a program that a destination is private, which LEZ rc3 does not.
