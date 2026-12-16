# Vest (RFP-017 token vesting on LEZ v0.4.1): security review

## 1. What this is

This is an **automated review by an AI reviewer that is independent of the session that wrote the
code**. It is **not** a third-party firm's audit, and it should not be presented as one. Nothing was
built, run, proven or sent: every result below comes from reading source. "Traced" means a message
sequence followed line by line through the program and the LEZ executor source. "Suspected, not
demonstrated" means the sequence depends on behaviour that was not read to the end or cannot be
settled without running something; each such item says what would settle it.

- **Repository commit reviewed:** `5603ef8f5cc2b756670c7cf106d11c07ecdc14f1`
- **Deployed program:** `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` (official LEZ v0.4.1 testnet).
  `deploy/expected-image-ids.txt` and `README.md` tie its image
  (`1335ec31…53f0`) to a guest build at commit `657e2f3`. Between `657e2f3` and the reviewed commit,
  `program/src`, `methods` and `vendor/lez-programs-token` are unchanged; `core/src` differs only in
  `MAX_BATCH` (140 at `657e2f3`, 120 now, `core/src/types.rs:28`) and one comment; the crate
  manifests of `program` and `core` and `rust-toolchain.toml` are unchanged; the root `Cargo.toml`
  (one line) and `Cargo.lock` differ. So the "in the deployed program?" column is "yes" for every program finding, with one
  exception noted in V-14. The image id was **not** recomputed and the chain was **not** queried.
- **LEZ source read:** `logos-execution-zone` tag `v0.4.1` (commit `3478211`), cited below as
  `LEZ:<path>`; the token program and ATA interface as vendored in `vendor/`.

### Scope

In scope: `core/`, `program/`, `methods/` wiring, the vendored token program and ATA interface,
`sdk/src/{client,lez,names,words,compose}.rs`, `cli/src/main.rs`, and the docs as claims to check.
Of the docs, `THREAT-MODEL.md` and `INTEGRATING.md` were read in full; `IDL.md`, `EVENTS.md`,
`CANONICAL-TOKEN-DESIGN.md`, `REQUIREMENTS-MAP.md` and the RFP text were searched for the passages
on the fee float, the event fields, immutability, R1-R3 and PR1-PR3, not read end to end. Milestone scope: escrow custody, clock handling, authorities, the
private path. Out of scope: the Basecamp mini-app UI and module, the web viewer.

### Method

1. Read `program/src/lib.rs` and `core/src/{types,math,ops}.rs` in full, before any doc.
2. Read the parts of LEZ the program's safety rests on: grants and PDA seeds
   (`LEZ:lee/state_machine/core/src/execution_state.rs`), messages and validity windows
   (`…/core/src/program/mod.rs`), the native token (`…/core/src/native_token.rs`), the clock
   (`LEZ:lez/programs/clock`), where validity windows and block timestamps are checked
   (`LEZ:lee/state_machine/src/validated_state_diff/mod.rs`, `LEZ:lez/chain_state/src/apply.rs`,
   `LEZ:lez/sequencer/core/src/lib.rs`), and the token program (`vendor/lez-programs-token/program/src`).
3. Wrote the handler table (section 2) and attacked each handler.
4. Read the SDK and CLI by topic (destination choice, alias, queued state, names, units, dry run,
   secrets), not line by line.
5. Only then looked at the headings of the project's earlier bug-hunt and review notes, to mark what
   was already known. Their bodies were not read.

## 2. Handlers: what each one takes, checks, writes and pays

`V` is the vesting program, `S` a schedule account, `C` the config account, `T` the pinned token
program, `X` the calling account. Dispatch is in `handle` (`program/src/lib.rs:327-335`): a message
from the clock actor goes to `on_clock`, a message from any actor of `V` goes to `on_internal`,
everything else goes to `on_instruction`.

| Message | Receiver | Who must hold authority | Checks | State written | Transfers | Event |
|---|---|---|---|---|---|---|
| `Create` | `(X, V)` | a grant over `(X, V)` (`:338-342`); grants over `(X, native)` / `(X, T)` are lent on (`:401, 424, 435`) | 1..=`MAX_BATCH` items; one token program per batch; definition not zero; `AssertTokenProgram` to `(C, V)` sent first (`:351-380`); sponsor only on token schedules (`:389-392`) | none at `(X, V)` | per item: `total` from `X` to `S` (native or token), `sponsor.deposit` native | none here |
| `Internal::Create` | `(S, V)` | sender is an actor of `V`; `S == PDA(V, sha256(tag ‖ sender ‖ nonce))` (`:566-570`) | `S` not the config; `(S, V)` empty (`:560-565`) | `ScheduleState` with `pending = Create`, then clock read | none | `Created` in the clock reply, after `core::create` (`:669-687`) |
| `Claim` | `(X, V)` → `(S, V)` via clock | grant over `(X, V)`; `X == beneficiary` (`core/src/ops.rs:180`) | `to_private` must be false (`:450`); granularity at least 1 | `claimed`, `last_time` | vested − claimed to `to` | `Claimed` |
| `ClaimAsOf` | `(X, V)` → `(S, V)` | same | no pending read (`:608`); transaction valid only at block timestamp ≥ `as_of` (`:618`) | `claimed`, `last_time`, `float` | payout to `to`; for a token and `to_private`: `InitializeHolding` on `(to, T)`, `min(per_claim, float)` native to `to` (`:740-756`) | `Claimed` |
| `Cancel` | via clock, granularity 1 | `X == cancel_authority`, cancelable, not cancelled (`ops.rs:216-224`) | `AssertTokenProgram` for tokens | `cancelled`, `last_time` | `total − vested` to the **creator** (`:777-779`) | `Cancelled` |
| `MakeIrrevocable` | via clock | `X == cancel_authority` **or** `X == creator` (`ops.rs:256`) | not cancelled, still cancelable | `cancelable = false` | none | `MadeIrrevocable` |
| `SignalMilestone` | via clock | `X == milestone_authority` | milestone kind, index in range, not signalled, not cancelled | bitmap | none | `MilestoneSignalled` |
| `TransferBeneficiary` | via clock | `X == beneficiary`, `transferable` | new ≠ old | `beneficiary` | none | `BeneficiaryTransferred` |
| `InitConfig` | `(V, V)` → `(C, V)` | grant over `(V, V)`: the program's own account key (`:492-495`) | `(C, V)` empty; token program not zero, native, `V`, clock (`:299-324, 631-635`) | `ConfigState` | none | `ConfigInitialized` |
| any op that ends the schedule | | | `claimed >= claimable_ever` (`:796-804`) | `float = 0` | remaining float to the creator | |

## 3. Findings

No finding lets a party who is not the rightful one take escrowed funds from the deployed program
by sending messages. The findings are about trust that is placed outside the program (the upgrade
key, the block producer's clock, a calling program), funds that can be stranded, and client
behaviour.

Counts: 1 high, 1 medium, 7 low, 6 informational. Release view: nothing found here needs to stop a
testnet release of the app or SDK. V-01 must be closed before any deployment that holds real value,
and V-02 needs an answer from the chain side before the same.

| Id | Severity | Title | Where | In the deployed program? | Status |
|---|---|---|---|---|---|
| V-01 | high | One key can replace the program and take every escrow; the pinned token program and the ATA program carry the same question | `deploy/deploy.sh:156`; `program/src/lib.rs:491-501` | yes (deployment property) | documented; lock is a deployment decision for mainnet |
| V-02 | medium | Vesting time is whatever the block producer writes: one forward-stamped block vests everything, a backward-stamped one lets a cancel take back vested tokens | `program/src/lib.rs:602-619, 656-698`; `core/src/types.rs:97-99` | yes | open, needs an answer from LEZ |
| V-03 | low | A grant over `(X, V)` is full authority for every instruction; the integration guide tells users to hand it to another program without saying so | `program/src/lib.rs:337-342`; `docs/INTEGRATING.md:14-21` | yes (by design); fix is docs | documented in `docs/INTEGRATING.md` |
| V-04 | low | Fee float: drain bound confirmed as documented, but the float is stuck for good when the beneficiary never makes the last claim, and the `to_private` event flag proves nothing | `program/src/lib.rs:740-756, 795-804` | yes | documented; open, needs a program version |
| V-05 | low | No sink checks: a claim to the schedule's own account, a beneficiary nobody can sign for, and stray deposits are locked for good | `program/src/lib.rs:727-765`; `core/src/ops.rs:70-106, 314-342` | yes | fixed in SDK/CLI (`sdk/src/lez.rs`, `sdk/src/client.rs`, `cli/src/main.rs`); program side open, needs a program version |
| V-06 | low | Payouts are debited at once and credited by an async message: a hand-built claim that left the recipient out lost the claim when it went to a private account holding another token (demonstrated, then fixed) | `program/src/lib.rs` (`run_op`, `on_token_state_reply`); `vendor/lez-programs-token/program/src/transfer.rs:17-32` | yes | fixed and deployed 2026-12-16 (`7c29037c…`); `e2e/tests/v06.rs`, `e2e/tests/update_in_place.rs` |
| V-07 | low | SDK: a queued public claim destination can survive a failed fee check and steer a later claim | `sdk/src/client.rs:139-151, 268-305`; `sdk/src/lez.rs:2727-2729, 3547-3557` | no (SDK) | fixed in `sdk/src/lez.rs`, `sdk/src/client.rs` |
| V-08 | low | CLI `create`: no confirmation, no check on times (seconds given as milliseconds vest at once), and a name's address comes from the same unauthenticated RPC | `cli/src/main.rs:53-80, 127-137, 927-970` | no (CLI) | fixed in `cli/src/main.rs`, `cli/src/args.rs`, `cli/src/render.rs` |
| V-09 | low | CLI `wallet`: a missing wallet is created implicitly, with an empty password unless a variable is set, and its recovery phrase is thrown away | `sdk/src/lez.rs:3385-3396` | no (CLI/SDK) | fixed in `sdk/src/lez.rs` |
| V-10 | informational | The creator can make a schedule irrevocable over the head of a separately nominated cancel authority | `core/src/ops.rs:250-270` | yes | documented in `docs/THREAT-MODEL.md`, `docs/IDL.md` |
| V-11 | informational | Clock lag: clock-read operations see the previous block's time, `ClaimAsOf` may use the including block's time | `program/src/lib.rs:444-476, 602-619`; `LEZ:lez/programs/clock/core/src/lib.rs` | yes | documented in `docs/THREAT-MODEL.md` |
| V-12 | informational | SDK signs for more actors than the operation needs | `sdk/src/lez.rs:2821-2824, 2840-2848` | no (SDK) | documented in `docs/THREAT-MODEL.md` |
| V-13 | informational | `InitConfig` cannot check that the pinned id is a deployed, immutable token program; a wrong id is permanent | `program/src/lib.rs:299-324, 620-643` | yes | documented in `docs/THREAT-MODEL.md`, `deploy/RUNBOOK.md` |
| V-14 | informational | The deployed build enforces `MAX_BATCH = 140`, the docs and SDK say 120 | `core/src/types.rs:28`; `program/src/lib.rs:352-356` | yes (deployed value is 140) | documented in `docs/COSTS.md`, `docs/INTEGRATING.md` |
| V-15 | informational | Test gaps for security-relevant behaviour | `program/tests/*.rs`, `e2e/tests/chain.rs` | n/a | partially closed in `program/tests/events.rs`, `program/tests/compose.rs`, `sdk/src/client.rs`, `sdk/src/lez.rs` |

### V-01 (high): one key can replace the program and take every escrow

**What.** The deployed program is updatable. `deploy/deploy.sh:156` says so in a comment
("Updatable on testnet: no --immutable; the header key in this wallet can `program-loader update`"),
`README.md:17, 307-316` lists the deployment as "updatable", and `docs/THREAT-MODEL.md` section 3 has an
"Updatability note". The key of the program's own account `V` is at once the upgrade key and the only
authority for `InitConfig` (`program/src/lib.rs:491-501`).

**Sequence.** The holder of that key (or anyone who obtains the deploying wallet folder) sends a
`program-loader update` with a guest that answers any message to `(S, V)` with seeded transfers.
Seeds authorize `V` on every schedule account, for the native balance and for the token holding
(`LEZ:lee/state_machine/core/src/execution_state.rs:1553-1599`: a seed grant is tied to the sending
program's account id, not to its code). Every native escrow, token escrow and fee float under every
schedule can then be moved. In addition, every later transaction that signs for `(X, native)` or
`(X, T)` and calls `V` (every `Create`, and a claim to the signer's own account, see V-12) hands those
grants to the new code, which can spend the signer's whole balance and not only the schedule total.

**Why existing checks do not stop it.** The write-once config and all program checks live in the code
that is replaced.

**Related, not verified.**
- The pinned token program `FWX7CE…` holds every token escrow. Whether its header is immutable was
  not checked here (no chain query). `docs/CANONICAL-TOKEN-DESIGN.md:275` records that the earlier
  token program was deployed updatable. If the pinned one is updatable, its key holder has the same
  power over all token escrows, and Vest cannot detect a change.
- The ATA program (`programs.ata` in the network profile) holds every token claimed to a fixed
  account. Same question.
- The clock is a system program replaced through the system upgrader. This is chain governance and
  is expected, but it belongs in the trust list.

**Gain.** All funds in all schedules; balances of users who create or claim after a hostile update.

**Already documented?** Partly. The README and threat model say the program is updatable. The user
guide does not. No document states the consequence ("the key holder can take all escrowed funds"),
and none covers the token and ATA programs.

**Fix.** Before any deployment that holds value: lock `V` immutable (after `InitConfig`), confirm on
chain that the pinned token program and the ATA program are immutable or name their key holders, and
state the trust list in the user guide. For the current testnet deployment: say plainly in the user
guide and the app's first screen that the program is updatable by its deployer. Locking needs one
loader transaction, no redeploy. Until then, keep the header key off shared machines.

### V-02 (medium): vesting time is whatever the block producer writes

**What.** Both time sources end at the block header timestamp, which the producing sequencer takes
from its own wall clock (`LEZ:lez/sequencer/core/src/lib.rs:1342`).
- `ClaimAsOf` accepts any `as_of` for which the including block's timestamp is ≥ `as_of`
  (`program/src/lib.rs:618`; checked in `LEZ:lee/state_machine/src/validated_state_diff/mod.rs:388-391, 625-628`).
- Clock-read operations get the previous block's timestamp from the clock actor.
- The schedule then stores `last_time = max(t, last_time)` (`core/src/types.rs:97-99`, every op in
  `core/src/ops.rs`), a high-water mark that never comes down.

In the block application code of LEZ v0.4.1 the only check found on the header timestamp is that the
clock tick carries the same value (`LEZ:lez/chain_state/src/apply.rs:171`). No check against the
parent block's timestamp or against wall time was found. **The chain-level part is therefore
"suspected, not demonstrated"**: a bound may exist in the consensus layer below LEZ, which was not
read. The Vest-level consequence is traced.

**Sequence, forward.** A sequencer in the rotation (or one with a wrong system clock, for example
seconds and milliseconds confused) produces a block stamped at or after a schedule's `end`. The
beneficiary's `ClaimAsOf { as_of: end }` is valid in that block: `core::claim` pays
`vested_at(end) − claimed = total − claimed` and sets `last_time = end`. In the next block the clock
actor still holds that timestamp, so plain `Claim` works for any other beneficiary too. For each
schedule touched, the result is permanent: a later `Cancel` computes `vested = total` and refunds 0.

**Sequence, backward.** A block stamped far in the past makes the clock actor return a low value in
the following block. A `Cancel` there runs at `max(low, last_time) = last_time`, the time of the last
operation on that schedule (often its creation), so `refund = total − vested_at(last_time)`: tokens
that vested since then go back to the creator. The threat model's claim that the high-water mark
handles time going backwards is true for double payment only; it does not protect the beneficiary
from an under-timed cancel. The program's own comment at `program/src/lib.rs:217-219` describes this
exact harm for a coarse granularity.

**Gain.** A beneficiary who also produces blocks (or colludes with a producer) unlocks the whole of
any time-based schedule at once, cancelable or not. A creator in the same position claws back vested
tokens.

**Why existing checks do not stop it.** The program has no independent notion of time and no bound
on how far `as_of` or a clock reading may be from the previous one.

**Fix.** At the program level little can be done without another time source. One option, a
redeploy: bound `as_of` to the clock actor's value plus a fixed drift (this costs the private path
its non-expiring proof). Refusing a `Cancel` whose clock value is below `last_time` is **not** a fix:
a claimant can set `last_time` to the including block's time just before each cancel and stall it.
Without a redeploy: state in the threat model that sequencers are trusted for time in both
directions, and settle the chain question (does anything bound a block timestamp against its parent
or wall time?) with the LEZ team or with one test block on a standalone sequencer.

### V-03 (low): a grant over `(X, V)` is full authority for every instruction

**What.** `on_instruction` accepts an instruction when the delivery carries a grant over the
receiver (`program/src/lib.rs:338-342`, `LEZ:…/core/src/program/mod.rs:450-452`). It does not, and
cannot, tell who wrote the instruction. A transaction's root call receives the grants of **every**
declared signer actor (`LEZ:…/execution_state.rs:1125-1157`), and a handler may attach any grant it
holds to a message of its own choosing (`:1318-1337`).

**Sequence.** `docs/INTEGRATING.md:14-21` describes the supported launchpad path: the user's account
`X` signs a root transaction to `(X, L)` "that also signs for `(X, V)` and `(X, native)` / `(X, T)`".
Program `L` then holds those grants. The reference caller forwards only `Create`
(`reference/launchpad-caller/src/lib.rs`), but nothing binds `L` to that. A hostile or updatable `L`
can, in the same transaction, send to `(X, V)`:
- `ClaimAsOf` on any schedule where `X` is beneficiary, to an account of its choosing;
- `TransferBeneficiary` on any transferable schedule of `X`;
- `Cancel` / `MakeIrrevocable` / `SignalMilestone` where `X` holds those roles.
It can also spend `X`'s native and token balance directly with the other two grants.

**Gain.** `X`'s vested claims and schedule roles, beyond the amounts `X` meant to commit.

**Why existing checks do not stop it.** This is the LEZ authority model, and Vest follows it
correctly. The gap is that the guide recommends the pattern with no warning.

**Fix (docs only).** In `docs/INTEGRATING.md` and `sdk/src/compose.rs`: state that signing for
`(X, V)` under another program's root gives that program every Vest right `X` has for that
transaction; recommend a dedicated allocator account that holds no beneficiary or authority roles
and only the funds for the batch; recommend an immutable `L`.

### V-04 (low): fee float

**Checked against the documented limit.** A token claim with `to_private: true` sends
`InitializeHolding` to `(to, T)` (`program/src/lib.rs:743-750`), which asserts authorization even when
the holding exists (`vendor/lez-programs-token/program/src/initialize_holding.rs:17-21`). So the
destination must be an account whose `(to, T)` grant is in the transaction: a private account's alias,
**or a public account the claimant signs for**. The program cannot tell them apart. Each such claim
draws `min(per_claim, float)` (`:751-755`). A claim needs an amount above zero, but `as_of` values one
millisecond apart are enough on a linear schedule, and several fit in one block. The total drawn can
never exceed `float`, which starts at `deposit` and only goes down. **The documented bound (the
deposit) holds; nothing exceeds it.**

**Open points.**
1. *Stuck float.* The float returns to the creator only inside an operation after which
   `claimed >= claimable_ever` (`:796-804`). After a cancel with vested but unclaimed tokens, or on a
   schedule whose beneficiary stops claiming, no message lets the creator take the float back. The
   docs say the float returns "once nothing more can be claimed"; they do not say it can be locked
   for good by the beneficiary doing nothing.
2. *The `to_private` flag in `Claimed` is the claimant's word.* `docs/EVENTS.md:86` describes it as
   "true when claimed to a private (shielded) account", which the program cannot know. An indexer
   must not count such events as private claims. For a native schedule the flag has no effect on
   chain at all.
3. *The float cannot be topped up* (documented).

**Fix.** Docs now. In a later program version: a creator-callable float withdrawal once the schedule
is cancelled, and no draw unless the claim is proven private (not possible on v0.4.1, as documented).
Needs a redeploy.

### V-05 (low): no sink checks

All self-inflicted or creator-inflicted, none lets a third party gain.

- **Claim to the schedule itself.** `to` is not compared with `S`. A token claim with `to = S` debits
  and credits the same holding; `claimed` grows; the tokens stay in escrow above what the state will
  ever pay out. The same holds for a native claim to `S`, and for a claim to another schedule's
  account or any account nobody can sign for (`program/src/lib.rs:727-765`).
- **Beneficiary nobody can sign for.** `core::create` does not reject a zero beneficiary, the
  schedule's own address, or a derived account with no key such as a fixed token account
  (`core/src/ops.rs:70-106`). With `cancelable = false` the total is locked for good.
  `transfer_beneficiary` has the same gap for the new beneficiary (`:314-342`).
- **Stray deposits.** Anyone can credit `(S, native)`, and anyone holding the token can credit
  `(S, T)`. The program pays out by its own counters only, so the excess can never leave. Harmless to
  the schedule.
- **Milestone schedule that is irrevocable and never signalled:** locked by design.

**Fix.** SDK and CLI: refuse `to == schedule`, a zero beneficiary and a beneficiary equal to a known
derived address; warn when an irrevocable schedule names a beneficiary the wallet cannot verify. A
program check (`to != S`, beneficiary not zero) needs a redeploy.

### V-06 (low; demonstrated on a sequencer, fixed and deployed 2026-12-16): payouts credit asynchronously

**What.** The native program and the token program debit the sender in the handler and credit the
recipient with an async message (`LEZ:…/core/src/native_token.rs:68-70`,
`vendor/lez-programs-token/program/src/transfer.rs:17-32`). The executor runs that credit inside the
same transaction only when the recipient actor is declared in the transaction or the message is
listed for promotion (`LEZ:…/execution_state.rs:1503-1529`). Otherwise the message is published. A
published clear message needs a recovery binding on its destination, or the whole transaction fails
(`LEZ:lee/state_machine/src/validated_state_diff/mod.rs:598-607`).

**Consequence.** Vest's state change (`claimed`, `cancelled`, `float`) and the escrow debit are
atomic. The **credit** is atomic with them only for a transaction built the way the SDK builds it:
`sdk/src/lez.rs:2821-2826` declares the destination's escrow actor, `:2840-2848` the creator's for a
cancel, `:2786-2796` the private account for a private claim (the wallet promotes messages to
witnessed accounts by default, `LEZ:lez/wallet/src/lib.rs:127-135`). For those, a destination with no
holding or another token reverts everything, and R1/R2 hold.

**Settled on a sequencer (2026-12-15).** `e2e/tests/v06.rs` sends hand-built transactions that leave
the recipient out, on an in-process LEZ v0.4.1 sequencer:
- To public accounts, every case reverts on chain and only the fee is paid: native and token
  `ClaimAsOf` to an account with no holding, token `ClaimAsOf` to an account holding another token,
  and native and token `Cancel` to the creator. A public account has no recovery binding, so the
  credit can't be published (`UnboundAsyncDestination`).
- To a private account with a recovery binding, the claim goes through and the credit is published
  to that account's mailbox. A native credit, or a token credit to an account with no holding yet,
  can be received later. A token credit to a private account that already holds another token can
  never be received ("recipient holds another token"): the claimed amount is lost.

Who can do this: only the beneficiary, to themselves, since only the beneficiary picks where a claim
goes. Vest's SDK, CLI and app never build such a claim: they declare the recipient, refuse private
destinations on public claims, and set up the holding on private claims. Read from the executor code
but not run in the test: a `Create` that leaves out the new schedule's address reverts the same way
(it is a public address), and a cancel refund can only be published when the creator is itself a
bound private account, and then it stays receivable.

**Fix (deployed 2026-12-16).** On a public token claim (`Claim` or `ClaimAsOf` with
`to_private: false`), the program first sends `AssertTokenProgram` and then a synchronous token
`ReadState` to `(to, T)`, and runs the claim only in the reply, refusing unless `(to, T)` holds the
schedule's token and the balance cannot overflow. Leaving `(to, T)` out now fails in the executor
(the read needs a declared actor), so cases 2b and 2c revert with `claimed` and the escrow unchanged.
Native claims, private claims, cancels and creates are unchanged. A public token claim costs about
46k more cycles (`docs/COSTS.md`). `Pending` gains one appended variant and `STATE_VERSION` stays 1,
so existing schedules keep working; `e2e/tests/update_in_place.rs` rehearses the in-place update
from the old code against Logos's real token program (the `FWX7CE` ELF read from the chain) and
claims, cancels and signals on schedules made before it.
Both testnet programs were updated in place to the reproducible build `7c29037c…` (commit
`4280876`, CI run 49697395556): `Ag79c…` in blocks 19102–19108 and `H4BEP7…` in blocks
19110–19117. The update also brings `MAX_BATCH` 120 (V-14) into the program.

**Fix.** Docs: state the assumption next to the R1/R2 claims in `docs/REQUIREMENTS-MAP.md` and
`docs/INTEGRATING.md` ("declare the destination's escrow actor"). A program-side fix (read the
destination holding before paying) costs a round trip and a redeploy.

### V-07 (low): a queued public destination can steer a later claim

**What.** The backend keeps `public_claim_target`, `claim_target`, `claim_as_of` and `caller` as
fields set by one call and consumed by the next send (`sdk/src/lez.rs:3503-3521`), taken at the top
of `send_op` (`:2727-2729`).

**Sequence.** `pre_claim_summary(id, caller, public destination D ≠ caller)` sets the public target
(`sdk/src/client.rs:142-143`) and calls `estimate_fee`. `estimate_fee` opens the wallet first
(`sdk/src/lez.rs:3557`, `wallet_for_dry_run()?`); if that fails (locked or busy wallet, RPC error) it
returns before `send_op` runs, and the target stays set. A later `Client::claim(id2, caller, false)`
goes through `claim_to` (`client.rs:279-305`), which does not clear the public target, and the claim
for `id2` is sent to `D`. The private target has the same path
(`client.rs:139-141`), then `Client::claim(.., true)` with no target.

The same early return leaves `dry_run` set to true (`sdk/src/lez.rs:3553-3557`: it is set before the
wallet is opened and restored only after `send_op`), so on a backend that lives on, the next send
is simulated and not sent. That fails safe, but it reports a dry run where the caller asked for a
send.

**Gain.** None for an outsider: `D` is an account the same user named earlier. The user's claim lands
somewhere other than where this call said. A token mismatch reverts; a native claim does not.

**Already known?** The project's own review E lists a stale `public_claim_target` as finding 2;
`claim_public` and the CLI paths now clear it. This is the remaining path.

**Fix (SDK only).** Pass the destination as an argument to the send, or clear all four fields at the
start of `claim_to`, and on every error path of `estimate_fee`; restore `dry_run` on every path.

### V-08 (low): CLI `create` sends without a second look

- **No confirmation.** `create` and `create-batch` resolve, build and send
  (`cli/src/main.rs:927-1000`). Only a private claim asks (`:1209`).
- **Times are raw milliseconds with no sanity check** (`:53-80`). A Unix time in seconds is read as
  January 1970: `start < end` passes, the schedule is fully vested at creation, and the beneficiary
  can claim the total at once. The program accepts any window (`core/src/ops.rs:20-31`), including
  one that ended long ago. On an irrevocable schedule this cannot be undone.
- **Names.** A name's address is printed before the send (`:127-137`) but not confirmed, and the
  record is read from the same RPC endpoint the transaction goes to (`sdk/src/names.rs:187-224`),
  with no proof. A hostile endpoint can point a name at any address. The `forward` hop is followed
  and the line printed names the original name.
- **Public claims.** The destination line is part of the result printed after the send
  (`:1225-1234`); I found no line before it for a public claim, although the 0.11.0 notes say the
  destination "is always printed before sending".

**Fix (CLI only).** Print a summary (resolved addresses in full, dates in UTC, cancelable or not) and
ask before `create`; refuse or warn when `end` is in the past or any time is below a plausible
millisecond value; print the public claim destination before sending.

### V-09 (low): `vesting wallet` creates an unrecoverable wallet implicitly

`wallet_cli` (`sdk/src/lez.rs:3385-3396`): when no wallet storage exists it creates one, takes the
password from the environment variable or uses an **empty** one, discards the recovery phrase
(`_mnemonic`) and prints "created a new wallet (recovery phrase not shown)". Accounts made in it can
become creators, beneficiaries or authorities; losing the folder loses them, and a schedule role
cannot be recovered any other way.

**Fix (SDK/CLI).** Refuse to create implicitly; or show the phrase once and require a password.

### V-10 (informational): creator can remove a nominated cancel authority's power

`make_irrevocable` accepts the creator as well as the cancel authority (`core/src/ops.rs:256`). When
the two differ, the creator can end the authority's right to cancel. Refunds go to the creator in
any case, so the creator only gives up its own refund; a design that relied on a third party being
able to cancel (for example a compliance role) is defeated. The RFP marks this as a soft
requirement.

**Fix.** Docs: state it in the IDL notes and the threat model. Changing the rule needs a redeploy.

### V-11 (informational): clock lag and granularity

- The clock actor holds the previous block's timestamp
  (`LEZ:lez/programs/clock/core/src/lib.rs`, comment on `Message`), while a `ClaimAsOf` window is
  checked against the including block's timestamp. A hand-built `ClaimAsOf` can therefore run up to
  one block interval ahead of a `Cancel` in the same block; a `Cancel` computes vesting one block
  interval late in the creator's favour. Both are bounded by the block interval (long on this
  testnet). The SDK does not use the lead (`sdk/src/lez.rs:2831`).
- `Claim` takes a caller-chosen granularity (`program/src/lib.rs:444-459`). It only rounds the
  claimant's own time down. Sound. `Cancel` and the rest are fixed at 1 ms (`:219, 476-490`).

**Fix.** Docs only: say in the threat model that a cancel is timed at the previous block.

### V-12 (informational): SDK signs for more than it needs

- A claim whose destination is the caller mentions `(caller, escrow)` as a signer
  (`sdk/src/lez.rs:2821-2824`), and `ClaimAsOf` forwards every grant over the destination account to
  `(S, V)` (`program/src/lib.rs:474, 702-709`).
- A cancel mentions the creator's escrow and native actors with signing whenever the creator's key
  is in the wallet (`sdk/src/lez.rs:2840-2848`), although a refund needs no authorization from the
  recipient; the claim path uses `.without_signing()` for the same purpose (`:2878-2881`).

The current program does not use these grants. Combined with V-01 they widen what a replaced program
could spend.

**Fix.** SDK only: mention recipients without signing.

### V-13 (informational): `InitConfig` pins an id, not a program

The checks exclude four addresses (`program/src/lib.rs:299-324`). They cannot show that the id is a
deployed token program or that it is immutable. The config is write-once, so a wrong id disables
token schedules on that deployment for good (it fails closed). The threat model states the live pin
(`FWX7CE…`, block 12614); this was not verified on chain here.

**Fix.** Deploy procedure and docs: read the pinned program's header (image id, immutable flag) on
chain before and after `InitConfig` and record it. A program-side header check needs a redeploy and
is discussed in `docs/CANONICAL-TOKEN-DESIGN.md`.

### V-14 (informational): batch bound differs between the deployed build and the docs

The deployed guest was built at `657e2f3` with `MAX_BATCH = 140`; the tree, the SDK and
`docs/INTEGRATING.md` say 120. *(Closed 2026-12-16: the in-place update to `7c29037c…` brings
`MAX_BATCH = 120` into the deployed program.)* A hand-built batch of 121 to 140 is accepted by the deployed check at
`program/src/lib.rs:352-356` and then stopped, if at all, by the cycle cap. No security effect. The
docs should not call 120 the program's limit for the deployed image, and a rebuild from the current
tree will not reproduce the deployed image id.

**Fix.** Docs only (or accept the new image id at the next deploy).

### V-15 (informational): test gaps

`program/tests/*.rs` call `handle()` with hand-built `ReceiveInput` values and a local stand-in for
the executor (`program/tests/events.rs`, `simulate_tx`). They test the program's decisions well.
They do not exercise LEZ's own rules for grants, admission and async promotion; those are covered
only by the happy paths in `scripts/e2e.sh` / `e2e/tests/chain.rs`. The list below comes from test
names and from searching the test files for `float`, `per_claim`, `as_of` and `MakeIrrevocable`, not
from reading every test body. Not found:

1. A claim or cancel transaction that leaves the recipient actor undeclared (V-06), on a real
   executor. *(Added since: `e2e/tests/v06.rs`, 2026-12-15.)*
2. A public token claim to an account holding another token, on a real executor, asserting that
   `claimed` is unchanged afterwards. *(Added since: `e2e/tests/v06.rs`, case 1d.)*
3. `ClaimAsOf` with `as_of` above the block timestamp refused by the chain (the program tests cannot
   see validity windows); `ClaimAsOf` at exactly the block timestamp accepted.
4. `ClaimAsOf` with an `as_of` lower than `last_time` after a cancel, and a second claim at the same
   `as_of` (double claim), at program level.
5. A clock reply while no read is pending, and an `Internal::*` message as a root call, on a real
   executor (the unit test `a_forged_clock_reply_as_a_root_call_is_refused` builds the input by hand).
6. The fee float is exercised only in `program/tests/events.rs`; no test by name shows that repeated
   `to_private` claims to a signed public account never draw more than the deposit, or that the
   float stays put after a cancel with unclaimed vested tokens (V-04). `scripts/e2e.sh` creates one
   sponsored schedule and does not check the float.
7. Claim with `to == S` (V-05), to document the behaviour.
8. `MakeIrrevocable` by the creator when a separate cancel authority exists (V-10).
9. A chained call where the calling program forwards an instruction other than `Create` (V-03).
10. SDK: the stale-target path in V-07.
11. Property tests cover conservation in `core` (`core/tests/property.rs`); none covers the program's
    float accounting (`float` + draws + refund == deposit).

## 4. Checked and found sound

Escrow custody
- **Schedule address.** `S = PDA(V, sha256(tag ‖ creator ‖ nonce))` with a fixed-length tag and two
  32-byte fields: no ambiguous concatenation, no overlap with the config seed
  (`program/src/lib.rs:214-247`). `Internal::Create` recomputes the address from the **sender** and
  refuses a mismatch and a non-empty state (`:560-570`). An attacker cannot create at someone else's
  address, overwrite a schedule, or front-run a create; a repeated nonce in one batch reverts.
- **Only `V` moves escrow.** Every transfer out of `S` carries the seed recomputed from the stored
  creator and nonce (`:722-724, 731, 754, 757-763, 802, 813-822`); LEZ grants a seed only to the
  program that issued it (`LEZ:…/execution_state.rs:1553-1599`). The seeds `on_instruction` attaches
  cover only addresses derived from the caller's own id (`:381-386, 408-415`).
- **Who pays in.** Funding is pulled from the caller's own actors with the grants the caller lent
  (`:393-438`); a `Create` cannot pull from a third account.
- **Internal messages.** Decoded only when the sender is an actor of `V`
  (`:331-333`, `LEZ:…/program/mod.rs:456-459`); `V` emits them only from `on_instruction` after the
  authorization check, and from `run_op` to the config. A public transaction's root is always a
  plain call with no sender (`LEZ:lee/state_machine/src/validated_state_diff/mod.rs:300-306`). A
  private transaction may deliver a received async message with a sender, but that message is
  spent against the commitment of its whole body, sender included
  (`LEZ:lee/state_machine/core/src/circuit_io.rs:251-260`), and neither `V` nor the clock ever emits
  an async message. So nothing can pose as an internal message or a clock reply. (The commitment
  check inside the circuit was read at its entry point only.)
- **State type confusion.** `load` refuses the config address and empty state; `load_config` accepts
  only the config address; tag `0xC0` vs version `1` (`:505-538`). Every internal variant sent to
  the wrong kind of account panics.
- **Conservation.** `claim` pays `vested − claimed`; `cancel` refunds `total − vested` and freezes
  `vested_at_cancel`; later claims pay up to the frozen value (`core/src/ops.rs:173-244`,
  `core/src/types.rs:136-167`). In every path `claimed + refund + remaining == total`, including
  cancel after a partial claim and milestone schedules (signals are refused after a cancel,
  `ops.rs:285-287`). Transfer of beneficiary changes no amount.
- **Arithmetic.** `mul_div_floor` is exact over 192 bits with `b <= c` guaranteed by the callers
  (`core/src/math.rs:12-45`, `types.rs:154-162`); additions are checked or bounded by the validated
  tranche sum (`ops.rs:39-53, 194-197`). Rounding is down, in the escrow's favour, and the last
  claim at or after `end` pays the exact remainder.
- **Float accounting.** `float` starts at the deposit actually transferred, decreases by each draw,
  and is zeroed when refunded (`:576-585, 751-755, 800-804`). Native schedules cannot carry a
  sponsor (`:389-392`).
- **No hostile code runs mid-operation.** Sends go to the config, the native program and the pinned
  token program only; the canonical check is the first message of a token create, claim and cancel
  (`:375-380, 736-739, 771-776`) and the executor runs sync messages depth-first in order
  (`LEZ:…/execution_state.rs:1530-1531`), so a non-canonical token program never receives a message.

Clock
- **Reply source.** `on_clock` runs only for a sender equal to the clock actor (account and program
  id, `:328-330`); the clock program refuses to run on any other account and replies only to the
  actor that asked (`LEZ:lez/programs/clock/src/main.rs`). A reply with no read pending panics
  (`:664-667`); a block-id reply panics (`:658-662`). The pending marker is set and cleared within
  one transaction.
- **`as_of` in the future** is refused by the chain for public and private transactions alike
  (see V-02 for the trust this places in the block timestamp).
- **`as_of` in the past** cannot double-claim: time is clamped to `last_time` and the payout is
  `vested − claimed`. After a cancel every `as_of` sees the frozen amount. A cliff cannot be
  bypassed: `t < cliff` vests 0 (`types.rs:143-149`).
- **Units.** Milliseconds everywhere in the program, the clock and the validity window.
- **Boundaries.** `start >= end` and `cliff >= end` or `start > cliff` are refused; `t <= start`
  vests 0; `t >= end` vests the total.

Authorities
- Every instruction requires a grant over the receiving actor (`:338-342`); the caller forwarded to
  the schedule is the executor-set sender (`:553-556`), not a field of the message.
- Role checks are on the right field in every operation (`ops.rs:180, 216, 256, 282, 321`).
- Irrevocable is one-way; `transferable` never changes; cancel twice and signal twice are errors.
- `InitConfig` needs the program's own account to authorize and an empty config
  (`:491-501, 620-643`); it cannot be re-run. It can be front-run only by a holder of that key.
- Refunds and the unused float always go to the stored creator (`:777-779, 800-803`).

Private path
- The program sees a 32-byte destination. The SDK derives it as a blinding of the private account
  with 32 fresh bytes from the system random source per claim (`sdk/src/lez.rs:2775-2776,
  3436-3443`); the opening goes into the private witness only (`:2784, 2794`). The creator or an
  observer cannot recompute the alias. The claim amount, the schedule, the signer and the float draw
  are public, as the disclosure text says.
- The SDK refuses a private claim whose target is not a private account of the open wallet
  (`sdk/src/lez.rs:265-284, 2767-2772`).
- A failed private claim does not consume the claim. The alias's holding is initialized before the
  transfer in the same transaction. If the public part of a private transaction fails after the
  proof verified, LEZ settles only the fee: with an in-proof fee, the fee note's nullifier and
  change commitment; with a declared public fee, the signers' nonce advances. The schedule's state,
  the escrow and the claimant's other private notes are not touched
  (`LEZ:lee/state_machine/src/validated_state_diff/mod.rs`, the `(result, fallback)` match in
  `from_privacy_preserving_transaction_metered`). The claimant pays a fee for the failed attempt and
  can retry.
- A clock-read `Claim` refuses `to_private` (`:450`).

Token program
- The pinned program is asserted on create, claim and cancel; an uninitialized config fails closed
  (`:521-538, 644-652`).
- A hostile definition under the pinned program has no power over holdings: the token program has no
  freeze or clawback, burn needs the holder, mint only adds supply (`vendor/lez-programs-token/program/src`).
- The escrow holding is initialized for the stated definition before funding; a funding holding of
  another definition makes the credit panic in the same transaction
  (`transfer.rs:37-53`), so `Schedule.token` always matches what is escrowed.
- **Public claim destination.** `resolve_token_account` picks the beneficiary's own account if it
  holds the token, else the fixed account if it exists, else another account **of the open wallet**
  that holds the token, else the fixed account (`sdk/src/lez.rs:329-380, 3088-3166`). All four are
  accounts whose keys are in the open wallet or the beneficiary's own derived account. In a wallet
  folder that holds several owners' keys, the third branch can pick another owner's account, for
  example the payer's; `CHANGES-0.11.0.md` ("Shared wallet folders and public token claims") lists
  this as a known limit. An outsider can change which of them is chosen (by creating the fixed account or by
  sending tokens to one of the user's accounts) but cannot insert an account of their own. The fixed
  account's address commits to token program, owner and definition
  (`vendor/lez-programs-ata/core/src/lib.rs:12-34`). Two assumptions: the wallet's public account list
  holds only accounts it has keys for, and the RPC answers honestly.

Reliability claims
- **R1, atomic claim.** A core error panics and the whole transaction reverts; the core functions
  borrow and return new state. Holds for every claim to a public account, hand-built or not, and for
  every claim Vest's SDK builds. Since the V-06 fix (deployed 2026-12-16), a hand-built public
  token claim that leaves out the recipient reverts too, whatever the recipient is.
- **R2, atomic cancel.** Holds for every cancel to a public creator, hand-built or not (V-06
  sequencer test).
- **R3, independent schedules.** Each schedule's state and escrow live under its own address; the
  config is read-only after initialization. Holds.

Panics relied on (a panic in the guest reverts the transaction)
- Every `expect`/`assert`/`fail` in `program/src/lib.rs` is a deliberate refusal: bad borsh
  (`:349, 516, 534, 557, 659`), missing authorization (`:338`), wrong account kind (`:506-518,
  523-527`), every core error (`:295-297`). No `unsafe` in `core`, `program`, `sdk/src` or `cli/src`.
  Oversized vectors in a `Create` are bounded by the transaction's cycle cap, not by the program.

SDK and CLI
- Zone id is checked before every send (`sdk/src/lez.rs:2066`); a token schedule is refused unless
  its program equals the on-chain pin (`:2751-2755, 3471-3473`).
- The dry run and the send build the transaction with the same function
  (`:3547-3583`), apart from the per-claim random alias.
- A search of every `println!` / `eprintln!` in `sdk/src` and `cli/src` (13 lines) for password,
  key, phrase, opening and secret found none that prints one; the send path logs the transaction
  hash, the signer's public id and nonce (`:2109-2115`). Error strings built with `format!` were
  not all read. The wallet password is kept in memory as a plain string.

## 5. Not reviewed, and limits of this review

- Nothing was compiled, executed, proven or sent. No chain state was read: the live config pin, the
  immutability of the Vest, token and ATA program headers, and the deployed image id are taken from
  the repository's documents.
- LEZ itself was read only where Vest depends on it. The privacy circuit, the recovery-binding
  rules, the mailbox, the loader, the fee market and the consensus layer below LEZ were not
  reviewed. V-02 depends on parts not read to the end and is marked accordingly; V-06 has since been settled
  by a sequencer test.
- The ATA program's code is not in the tree (only its message types). Its behaviour is assumed from
  those and from the docs.
- The Basecamp module and UI, the web viewer, the Names Wallet path and the QML helper are out of
  scope. Findings about what a user sees before signing cover the CLI only.
- `sdk/src/lez.rs` (4,600 lines) and `cli/src/main.rs` (2,700 lines) were read by topic. Create-side
  transaction building, fee estimation, finality polling, the id map and the legacy-deployment
  routing were not reviewed for correctness.
- Cryptographic assumptions (SHA-256 collision resistance, the RISC Zero proof system, the wallet's
  key handling) are taken as given.
- An automated reviewer can miss things a human auditor with a running testbed would catch. This
  document is one input to a release decision, not a certificate.

## 6. Resolutions

| Id | Status | Resolution / notes |
|---|---|---|
| V-01 | documented; lock is a deployment decision for mainnet | Documented plainly in "Who you trust" in `docs/USER-GUIDE.md`, `README.md`, and `docs/THREAT-MODEL.md` (consequence of updatability + full list of trusted programs and keys today), plus a "Before mainnet" checklist in `deploy/RUNBOOK.md` (lock `V` immutable after `InitConfig`, verify pinned token and ATA program headers immutable on chain, record image id). No live deployment was changed. |
| V-02 | open, needs an answer from LEZ | Documented in `docs/THREAT-MODEL.md` and `docs/USER-GUIDE.md` ("Known limits"). **Question for the LEZ team:** *In LEZ v0.4.1 / Logos consensus, what validity bounds (if any) are enforced on a block header's `timestamp` relative to the parent block's timestamp (monotonicity / maximum backward step) and relative to honest validators' wall-clock time (maximum forward drift), and can a single sequencer in rotation produce an accepted block stamped arbitrarily far forward or backward?* |
| V-03 | documented in `docs/INTEGRATING.md` | Rewrote `docs/INTEGRATING.md` and `sdk/src/compose.rs`: shows the safe pattern first (launchpad uses its own dedicated allocator account `A` directly, never asks end-users to sign `(user, V)` under another program's root), states plainly that a grant over `(X, V)` grants full Vest authority as `X` (`ClaimAsOf`, `Cancel`, `TransferBeneficiary`, `MakeIrrevocable`, `SignalMilestone`) plus full balance spending on `(X, native)` / `(X, T)`, and recommends deploying `L` immutable. |
| V-04 | documented; open, needs a program version | Documented stuck-float behaviour after cancel / abandoned final claim and non-authoritative `to_private` event flag in `docs/THREAT-MODEL.md`, `docs/USER-GUIDE.md` ("Known limits"), and `docs/EVENTS.md`; added program-level float conservation and stuck-float tests in `program/tests/events.rs`. A creator-callable float withdrawal after cancel requires a future program version. |
| V-05 | fixed in SDK/CLI (`sdk/src/lez.rs`, `sdk/src/client.rs`, `cli/src/main.rs`); program side open, needs a program version | SDK and CLI refuse zero beneficiary, beneficiary equal to the schedule's own account or Vest/config/token/ATA/system program accounts, and claims whose destination is the schedule's own account or zero, and warn on irrevocable schedules (`cli/src/render.rs`); documented in `docs/THREAT-MODEL.md` and `docs/USER-GUIDE.md` ("Known limits"). Enforcing `to != S` and `beneficiary != 0` on chain requires a future program version. |
| V-06 | fixed and deployed 2026-12-16 (`7c29037c…` on `Ag79c…` and `H4BEP7…`) | `e2e/tests/v06.rs` runs the hand-built cases on an in-process LEZ v0.4.1 sequencer: every case that left the recipient out now reverts (2c used to lose the claim). The program reads the recipient's holding before the claim; `program/tests/token_recipient_check.rs` (14 tests) and `e2e/tests/update_in_place.rs`. |
| V-07 | fixed in `sdk/src/lez.rs`, `sdk/src/client.rs` | `EstimateFeeGuard` (`Drop` guard in `LezBackend::estimate_fee`) restores `dry_run` and clears `public_claim_target`, `claim_target`, `claim_as_of`, `caller`, `dry_report`, and `dry_estimate` on every exit path; `pre_claim_summary` and `Client::claim_to` also clear queued targets. Covered by tests in `sdk/src/client.rs` (`failed_estimate_does_not_steer_later_claim_destination`) and `sdk/src/lez.rs` (`estimate_fee_error_resets_dry_run_and_clears_queued_targets`). |
| V-08 | fixed in `cli/src/main.rs`, `cli/src/args.rs`, `cli/src/render.rs` | CLI `create` (and `create-batch`) prints a full-address UTC summary with vested-now amount before sending; refuses with a plain message and `--yes-really` override when any time is before year 2001 as ms (looks like Unix seconds), when `end <= now`, or when >90% is vested at creation; prints `"<name> resolves to <address>"` for LNS names and requires interactive `y/N` in a terminal or `--yes` non-interactively; public `claim` prints its destination before sending. Covered by tests in `cli/src/main.rs` and `cli/tests/lifecycle.rs`. |
| V-09 | fixed in `sdk/src/lez.rs` | `wallet_cli` never creates a wallet implicitly; when missing, it refuses and prints the explicit `vesting --network <url> --wallet <dir> wallet init` command. `wallet init` requires a password (empty allowed only with `--allow-empty-password`) and prints the recovery phrase once with a clear warning to write it down. Covered by tests in `sdk/src/lez.rs`. |
| V-10 | documented in `docs/THREAT-MODEL.md`, `docs/IDL.md` | Documented that `MakeIrrevocable` accepts either `cancel_authority` or `creator` even when a separate `cancel_authority` was nominated, plus program-level test in `program/tests/events.rs`. Changing the rule requires a future program version. |
| V-11 | documented in `docs/THREAT-MODEL.md` | Documented that clock-read operations (including `Cancel`) see the previous block's timestamp while `ClaimAsOf` validates against the including block's timestamp (and Vest's SDK does not use the lead). |
| V-12 | documented in `docs/THREAT-MODEL.md` | Documented the extra signer mentions in `sdk/src/lez.rs` and their interaction with testnet updatability (V-01) in `docs/THREAT-MODEL.md` §3. |
| V-13 | documented in `docs/THREAT-MODEL.md`, `deploy/RUNBOOK.md` | Documented in `docs/THREAT-MODEL.md` §3 that `InitConfig` cannot inspect the target program header and fails closed permanently on a wrong id; added pre/post `InitConfig` on-chain header verification to `deploy/RUNBOOK.md` ("Before mainnet"). |
| V-14 | closed 2026-12-16 (the deployed program enforces 120 since the V-06 update); documented in `docs/COSTS.md`, `docs/INTEGRATING.md` | Documented in `docs/COSTS.md` and `docs/INTEGRATING.md` that the deployed `Ag79c…` image (`657e2f3`) enforces `MAX_BATCH = 140` in core, while the current tree / CLI caps batches at `120` native / `60` token and the chain's 10M-cycle cap gives `129` / `63`. |
| V-15 | partially closed in `program/tests/events.rs`, `program/tests/compose.rs`, `sdk/src/client.rs`, `sdk/src/lez.rs` | Added cheap program/SDK tests covering V-15 items #4 (`ClaimAsOf` double-claim and post-cancel low `as_of`), #6 & #11 (fee float conservation and post-cancel stuck float), #7 (program-level `to == S`), #8 (`MakeIrrevocable` by creator over separate cancel authority), #9 (chained call forwarding `ClaimAsOf`), and #10 (V-07 stale target). Sequencer-level items #1 (V-06, added as `#[ignore]`), #2 (mismatched-token public claim on real executor), #3 (chain-enforced `as_of` validity window), and #5 (real-executor root `Internal::*` / unsolicited clock reply) remain open for live sequencer tests. |
