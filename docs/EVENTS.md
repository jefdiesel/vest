# Vest — events (RFP-017 Functionality 6)

Every state transition of the vesting program emits one LEZ `ProgramEvent` from the schedule
actor `(S, V)` (`program/src/lib.rs`, `Response::event`):

| Part | Value |
|---|---|
| emitter | the vesting program's id (`TransactionEvent.account_id`) |
| `selector` | first 8 bytes of `SHA256("vesting::<Variant>")`, e.g. `vesting::Claimed` |
| `data` | borsh `VestingEvent { schedule: AccountId [32], event: vesting_core::Event }` |

So `data` is the 32-byte schedule account followed by the core event below (tag byte included).
The core events are defined in `core/src/event.rs`; `borsh_roundtrips_state_and_events` in
`core/tests/unit.rs` checks every variant, and `program/tests/events.rs` checks that each
transition emits exactly one event with the right selector and payload. Every event carries `at`, the program's effective ("as-of") time (`max(t, last_time)`) of the
transition — **not** the timestamp of the block that included the transaction. In the 2026-12-14
live read-back ([`docs/live/events-ag79c-20261214.md`](live/events-ag79c-20261214.md)), `at` was
1 to 19 minutes before the block's own timestamp.

**Where to read them.** The public sequencer endpoint (`https://testnet.lez.logos.co`) does **not**
serve `getEvents` — it answers with JSON-RPC error `-32601` (`"Method not found"`). On LEZ v0.4.1,
events come from `indexer_service` (`getEvents`, filtering by `program_account_id`, a block range
of at most 1,000 blocks, or `tx_hash`), which replays the LEZ channel from a Logos Blockchain
(Bedrock) node and serves only **finalized** blocks. Finality lagged block production by about
**9 hours** on 2026-12-14 (~9 h 20 min at 16:30 UTC; ~7 h on 2026-12-07). A standalone sequencer
(mock Bedrock) stores no program events past genesis (`lez/sequencer/core/src/lib.rs`,
`Ok((_events, tx_reverted))` in the produce path).

**Live read-backs:**
- Current deployment `Ag79c…`: [`docs/live/events-ag79c-20261214.md`](live/events-ag79c-20261214.md)
  — 269/269 events in 89 transactions read back from `indexer_service` across all seven event kinds
  (including `ConfigInitialized` and a private claim with `to_private: true`), 32/32 listed
  2026-12-13 transactions matched, 0 missing, 0 mismatched.
- Earlier deployment `H4BEP7…`: [`docs/live/events-041-20261207.md`](live/events-041-20261207.md) —
  25/25 transactions verified.

Decoder kit: `tools/indexer/query-vest-events.py` (dispatches by selector so `ConfigInitialized`
decodes as `{config, token_program}` rather than a schedule event) and
`tools/indexer/run-indexer.sh` (queries the Ag79c lists `txs-ag79c-20261213.tsv` and
`txs-ag79c-20261214.tsv` by default).

## Borsh byte layout (used throughout)

| Type | Bytes | Encoding |
| --- | --- | --- |
| enum variant tag | 1 | `u8`, the index in declaration order |
| `AccountId`, `TokenId` | 32 | raw bytes |
| `Amount` (`u128`) | 16 | little endian |
| `Timestamp` (`u64`) | 8 | little endian |
| `u16` | 2 | little endian |
| `bool` | 1 | `0` = false, `1` = true |
| `Vec<T>` | 4 + n × size(T) | `u32` little-endian element count, then elements |
| `Option<T>` | 1 + size(T) | `u8` tag (`0` = None, `1` = Some), then payload |

All integers are little endian, as required by borsh 1.x.

## Event variants

### 0 — `Created`

| Field | Type | Meaning |
| --- | --- | --- |
| `creator` | `AccountId` | Account that created and funded the schedule. |
| `beneficiary` | `AccountId` | Account holding the beneficiary rights at creation. |
| `token` | `TokenId` | Token definition account held in escrow. |
| `total` | `Amount` | Total locked amount. |
| `kind` | `ScheduleKind` | Start/cliff/end, or the milestone tranche amounts. |
| `cancelable` | `bool` | Whether the schedule may be cancelled (default `true`). |
| `transferable` | `bool` | Whether the position may be transferred (default `false`). |
| `cancel_authority` | `AccountId` | Who may cancel / make irrevocable. |
| `milestone_authority` | `AccountId` | Who may signal milestones. |
| `at` | `Timestamp` | Effective creation time. |

`kind` is itself a borsh enum: 1 tag byte plus 24 bytes for `CliffLinear`
(three `u64`s), 16 bytes for `Linear` (two `u64`s), or `4 + n × 16` bytes for
`Milestone` (`Vec<u128>`). Together with the other fields this makes the event
**204 bytes** for `Linear`, **212 bytes** for `CliffLinear`, and `192 + 16 × n`
bytes for `Milestone` (704 bytes at the 32-tranche maximum). A dashboard can
rebuild the whole schedule from this event alone.

### 1 — `Claimed`

| Field | Type | Meaning |
| --- | --- | --- |
| `amount` | `Amount` | Tokens released by this claim. |
| `to_private` | `bool` | Claimant-declared flag from `ClaimAsOf` (intended to be `true` for a private destination; the program cannot prove whether the 32-byte destination is a blinded private alias or a public account, so indexers must not treat this flag as proof of shielding, and on native schedules it has no on-chain effect). |
| `claimed_total` | `Amount` | Running total claimed from this schedule after the claim. |
| `at` | `Timestamp` | Effective time of the claim. |

Total size: 1 + 16 + 1 + 16 + 8 = **42 bytes**.

Observers can see the claim amount and timestamp, but when the claimant uses a
one-time blinded alias (as Vest's SDK does when `to_private` is `true`),
observers cannot tell which private account received the tokens.

### 2 — `Cancelled`

| Field | Type | Meaning |
| --- | --- | --- |
| `vested_at_cancel` | `Amount` | Vested amount frozen at cancellation; still claimable by the beneficiary. |
| `refund` | `Amount` | Unvested amount returned to the creator (`total - vested_at_cancel`). |
| `at` | `Timestamp` | Effective time of the cancellation. |

Total size: 1 + 16 + 16 + 8 = **41 bytes**.

### 3 — `MilestoneSignalled`

| Field | Type | Meaning |
| --- | --- | --- |
| `index` | `u16` | Index of the tranche that was signalled. |
| `amount` | `Amount` | Fixed amount unlocked by this tranche. |
| `at` | `Timestamp` | Effective time of the signal. |

Total size: 1 + 2 + 16 + 8 = **27 bytes**.

### 4 — `BeneficiaryTransferred`

| Field | Type | Meaning |
| --- | --- | --- |
| `old` | `AccountId` | Previous beneficiary. |
| `new` | `AccountId` | New beneficiary. |
| `at` | `Timestamp` | Effective time of the transfer. |

Total size: 1 + 32 + 32 + 8 = **73 bytes**.

### 5 — `MadeIrrevocable`

| Field | Type | Meaning |
| --- | --- | --- |
| `at` | `Timestamp` | Effective time of the change. |

Total size: 1 + 8 = **9 bytes**.

### 6 — `FloatToppedUp` *(program version next)*

Emitted from `(S, V)` when anyone tops up an active sponsored token schedule's native LEZ fee float
via `Instruction::TopUpFloat` (`amount >= per_claim`). `TopUpFloat` reads the clock at 1 ms to
refuse schedules whose float is already withdrawable, without mutating `Schedule.last_time`, and
this variant carries no `at` field. Selector: `ace921d650f07cfe`.

| Field | Type | Meaning |
| --- | --- | --- |
| `payer` | `AccountId` | Account that funded the native LEZ top-up. |
| `amount` | `Amount` | Native LEZ added to the fee float (`>= per_claim`). |
| `float_total` | `Amount` | Running fee float balance on the schedule after the top-up. |

Total size: 1 + 32 + 16 + 16 = **65 bytes**.

### 7 — `FloatWithdrawn` *(program version next)*

Emitted from `(S, V)` when the schedule's creator withdraws the remaining native LEZ fee float via
`Instruction::WithdrawFloat` (once fully claimed, cancelled with everything vested claimed, more
than 365 days past `end` for time-based schedules or `CancelRecord.at` if cancelled with unclaimed
vested tokens, or — for uncancelled milestone schedules — more than 365 days after
`Schedule.last_time`). Selector: `935719c82b800577`.

| Field | Type | Meaning |
| --- | --- | --- |
| `recipient` | `AccountId` | Schedule creator who received the remaining fee float. |
| `amount` | `Amount` | Native LEZ returned to the creator (whole remaining float; `float` becomes `0`). |
| `at` | `Timestamp` | Effective time of the withdrawal (`max(now, last_time)`). |

Total size: 1 + 32 + 16 + 8 = **57 bytes**.

### 8 — `FloatDrawn` *(program version next)*

Emitted from `(S, V)` alongside `Claimed` whenever a private token claim (`to_private: true`) draws
a non-zero fee sponsorship `min(per_claim, float)` from the schedule's native LEZ float (P-09).
Selector: `4e0342583ed00ce2`.

| Field | Type | Meaning |
| --- | --- | --- |
| `recipient` | `AccountId` | Destination address (one-time alias) credited with the native LEZ draw. |
| `amount` | `Amount` | Native LEZ drawn from the float (`> 0`, at most `per_claim`). |
| `float_remaining` | `Amount` | Remaining fee float balance on the schedule immediately after the draw (before any automatic end-of-schedule refund). |
| `at` | `Timestamp` | Effective time of the claim. |

Total size: 1 + 32 + 16 + 16 + 8 = **73 bytes**.

### 9 — `FloatRefunded` *(program version next)*

Emitted from `(S, V)` alongside `Claimed` or `Cancelled` whenever nothing more can ever be claimed
(`claimed >= claimable_ever`) and the remaining fee float is automatically returned to the creator
in the same transaction (P-09). Selector: `74ca136cae293329`.

| Field | Type | Meaning |
| --- | --- | --- |
| `recipient` | `AccountId` | Schedule creator who received the automatic float refund. |
| `amount` | `Amount` | Native LEZ automatically returned to the creator (`float` becomes `0`). |
| `at` | `Timestamp` | Effective time of the operation that triggered the refund. |

Total size: 1 + 32 + 16 + 8 = **57 bytes**.

### Program config event — `ConfigInitialized`

Emitted once from `(C, V)` when `Instruction::InitConfig` initializes the write-once canonical token
program config PDA:

| Part | Value |
|---|---|
| emitter | the vesting program's id (`TransactionEvent.account_id`) |
| `selector` | first 8 bytes of `SHA256("vesting::ConfigInitialized")` |
| `data` | borsh `ConfigInitializedEvent { config: AccountId [32], token_program: AccountId [32] }` |

Total size: 32 + 32 = **64 bytes**.

## State layout (for reference)

`Schedule` in `core/src/types.rs` is borsh-serialised as:

`creator [32] · beneficiary [32] · token [32] · total [16] · claimed [16] ·
kind [1 tag + payload] · cancelable [1] · transferable [1] ·
cancel_authority [32] · milestone_authority [32] · signalled [4 + words × 8] ·
cancelled [1 + optional 24] · last_time [8] · version [1]`

The `kind` payload is 24 bytes for `CliffLinear` (three `u64`s), 16 bytes for
`Linear` (two `u64`s), and `4 + n × 16` bytes for `Milestone` (`Vec<u128>`).
`signalled` is a packed bitmap: one bit per milestone tranche in 64-bit words.
`cancelled` is one tag byte plus 24 bytes when `Some` (`at` 8 + `vested_at_cancel` 16).
