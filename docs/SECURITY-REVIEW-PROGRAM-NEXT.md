# Vest "program next" — security review of commit 51db325

## 1. Scope and status of this document

- **Change reviewed:** the single commit `51db325` on branch `vest-program-next` (parent `8ab29e5`): `TopUpFloat`, `WithdrawFloat`, on-chain sink guards, with their SDK/CLI builders, events, IDL and tests.
- **Baseline for upgrade safety:** `657e2f3` (stated to be the deployed build). `program/src`, `core/src` and `methods` were diffed `657e2f3..51db325`.
- **What this is:** an automated review by an AI reviewer that is independent of the session that wrote the change. It is **not** a third-party firm's audit, and nobody has signed it off.
- **Read only.** Nothing was built, no binary or test was run, no transaction was sent, the chain was not queried. Every statement below comes from reading source.
- **Platform source read:** `logos-execution-zone` tag `v0.4.1`, revision `3478211` (the revision `Cargo.lock` pins for `lee_core` and `clock_core`). Cited below as `LEZ:<path>`.
- The author's design and report were read as claims to check, not as evidence.

## 2. Method

For each handler the change touches: accounts in, who signs, checks, state written, transfers, events; then attacks along the seven areas asked for (upgrade safety, float accounting, the 30-day rule and clock, sink guards, events/IDL, SDK/CLI, tests). Executor behaviour (message order, async credits, validity windows, private/public boundary) was taken from the LEZ source, not from the repository's test harness.

### Handler summary (at 51db325)

| Handler | Accounts | Signer | Checks | State written | Transfers | Event |
|---|---|---|---|---|---|---|
| `Instruction::TopUpFloat` at `(X, V)` (`program/src/lib.rs:536-559`) | `(X,V)`, `(X,native)`, `(S,V)`, `(S,native)` | X (root authorization, `:366-370`; native debit needs X's grant over `(X,native)`) | `amount > 0`; `S != C` | none | `(X,native) → S`, sent **after** the internal message | none |
| `Internal::TopUpFloat` at `(S, V)` (`:712-724`) | `(S,V)` | sender must be an actor of V (`:359`) | schedule exists, no pending read, `Asset::Token`, `per_claim > 0`, `amount > 0`, checked add (`core/src/ops.rs:381-406`) | `float += amount` | none | `FloatToppedUp { payer = X, amount, float_total }` |
| `Instruction::WithdrawFloat` at `(X, V)` (`:560-562`) | `(X,V)`, `(S,V)`, clock, `(S,native)`, `(creator,native)` | X | none here; forwards `Op::WithdrawFloat` at 1 ms | pending read | none | none |
| `Op::WithdrawFloat` in `run_op` (`:869-878`) | as above | caller taken from `input.from` | `Asset::Token`; `caller == creator`; `float > 0`; cancelled, or `claimed >= total`, or `effective_time(now) - end > 30 days` (`core/src/ops.rs:412-437`, `core/src/types.rs:176-187`) | `float = 0`; `Schedule` untouched (`last_time` not written) | `(S,native) → creator`, whole float, seeded | `FloatWithdrawn { recipient = creator, amount, at }` |
| Sink guards | — | — | `0`, `S`, `C` refused: `Create` (`:410`, `:629`), `Claim` (`:478`, `:801`), `ClaimAsOf` (`:494`, `:801`), `TransferBeneficiary` (`:518`, `:865`); zero also in core (`core/src/ops.rs:43`, `:358`) | none | none | none |

## 3. Result in one paragraph

No way was found for the change to move, strand or expose vesting escrow, native or token, and no way was found for an existing schedule to become unclaimable or uncancellable. The stored layouts and the existing wire encodings are unchanged between `657e2f3` and `51db325` by direct diff. The findings are about what the new float rules allow the **creator** and a **stranger** to do to a beneficiary's fee sponsorship, about weak evidence for the compatibility claim, and about things that were not run. No critical, high or medium finding.

| Severity | Count |
|---|---|
| Critical | 0 |
| High | 0 |
| Medium | 0 |
| Low | 4 |
| Informational | 6 |

## 4. Findings

| Id | Severity | Title | Where (51db325) | Status |
|---|---|---|---|---|
| P-01 | low | The creator can take the float the moment a schedule is cancelled (or 30 days after `end`) while vested tokens are unclaimed; this also changes the rule for schedules that already exist | `core/src/types.rs:176-187`; `program/src/lib.rs:869-878`; `docs/THREAT-MODEL.md:188-190` | fixed: owner's rule |
| P-02 | low | A float change between proof and inclusion breaks an in-flight private claim: a stranger's 1-unit top-up when `float < per_claim`, or the creator's withdrawal (suspected, not demonstrated) | `program/src/lib.rs:712-724`, `:825-829`, `:869-878`; `LEZ:lee/state_machine/core/src/execution_state.rs:920-940` | mitigated (min `per_claim`) & documented |
| P-03 | low | `TopUpFloat` has no eligibility check and the clients give no warning: a top-up on a cancelled, finished or past-grace schedule is the creator's at once; a payer can never get it back | `program/src/lib.rs:712-724`; `core/src/ops.rs:381-406`; `sdk/src/lez.rs:3551-3602`; `cli/src/main.rs:1598-1620` | fixed in program-next, SDK & CLI |
| P-04 | low | The compatibility fixtures do not show what the report says they show: one synthetic schedule, added in this same commit, no bytes from the chain | `program/tests/compat_fixtures.rs:49-70`, `:158-218` | fixed (`compat_live.rs` passes 36 live testnet fixtures) |
| P-05 | informational | The new behaviour is tested only on a hand-written ledger, not on the LEZ executor | `program/tests/program_next.rs:40-227` | documented; rehearsal specified |
| P-06 | informational | `tools/indexer/query-vest-events.py` was not updated: it misreads events 6 and 7, and anyone can now put event 6 on a sponsored schedule | `tools/indexer/query-vest-events.py:75-76`, `:130-149` | fixed in `tools/indexer/` |
| P-07 | informational | `MAX_BATCH` 140 → 120 on chain: a native batch of 121–129 that works today is refused after the load; guard cost is an estimate | `core/src/types.rs:28`; `program/src/lib.rs:380-384` | fixed (`MAX_BATCH = 140` restored on chain) |
| P-08 | informational | The sink guards cover `0`, `S`, `C` only; the program id, the token program, the token definition, the clock and other schedules are still accepted on chain | `core/src/ops.rs:17-39` | documented (accepted limit) |
| P-09 | informational | Float exits remain incomplete and the float cannot be rebuilt from events: irrevocable milestone with an unsignalled tranche; stray native deposits; draws and automatic refunds emit no float event | `core/src/types.rs:185`; `program/src/lib.rs:825-829`, `:881-889` | fixed (365d milestone exit + `FloatDrawn`/`FloatRefunded`) |
| P-10 | informational | Docs not brought in line: `docs/INTEGRATING.md` has nothing on instructions 8 and 9; "loss capped by the deposit" no longer bounds what a beneficiary can draw once others top up | `docs/INTEGRATING.md`; `docs/THREAT-MODEL.md:186-187`; `docs/IDL.md:190-196` | fixed in docs |

### P-01 (low) — the creator can sweep the float right after cancel, or 30 days after `end`, with vested tokens still unclaimed

**Where.** `Schedule::can_withdraw_float` returns `true` as soon as `cancelled.is_some()` (`core/src/types.rs:177-179`); `Op::WithdrawFloat` then pays the whole float to the creator (`program/src/lib.rs:869-878`).

**Sequence.** Sponsored token schedule, default authorities (creator is the cancel authority), beneficiary has vested tokens not yet claimed.
1. Creator sends `Cancel`. `claimed < vested_at_cancel`, so the automatic refund does not run and the float stays (`:881-889`).
2. Creator sends `WithdrawFloat` in the next transaction. `float = 0`.
3. The beneficiary's later private claims draw `min(per_claim, 0) = 0` (`:825`).

The same happens with no cancel once `now - end > 30 days`, including on a schedule that was made irrevocable.

**What is lost.** No tokens: the vested amount stays claimable. What is lost is the fee sponsorship the float existed for. A beneficiary who planned to claim into a fresh private account, which pays its in-proof fee from the draw (`program/src/lib.rs:28-33`), now has to fund that account another way or claim publicly. Under the deployed code the float stayed in place until the last claim, so the creator could not do this.

**Why nothing stops it.** It is the designed rule. The float is the creator's own deposit, so this is a low finding, but two things are not said anywhere in the docs:
- the consequence for the beneficiary of a cancelled schedule (the docs state the rule, `docs/THREAT-MODEL.md:190`, not what it removes);
- that loading this version **changes the terms of sponsored schedules that already exist**: their beneficiaries were told the float returns only "once nothing more can ever be claimed".

**Recommended fix.** Either (a) keep the rule and state both points plainly in `docs/THREAT-MODEL.md` and the release note, or (b) after a cancel with unclaimed vested tokens, hold the float for a grace period measured from `cancelled.at` (the same 30 days) before `WithdrawFloat` is allowed. Option (b) needs no new state: `CancelRecord.at` is already stored.

### P-02 (low; suspected, not demonstrated) — a float change invalidates an in-flight private claim

**Where.** A private token claim draws `min(per_claim, float)` and sends it to the claim's one-time alias (`program/src/lib.rs:825-829`). On LEZ v0.4.1 the public part of a privacy-preserving transaction is executed live at inclusion, and every message that crosses from a public actor to a private one must equal the message the proof predicted (`LEZ:lee/state_machine/core/src/execution_state.rs:920-940`, `CrossMessageMismatch`); async messages to undeclared destinations are also numbered for promotion (`:1503-1528`), so adding or removing one shifts the numbering.

**Sequence A (stranger).** The float is below `per_claim` (for example 0, the state in which a top-up is wanted).
1. The beneficiary builds a private claim; its proof fixes the native credit to the alias at `min(per_claim, float)` (or no credit at all when the float is 0).
2. Before it is included, anyone sends `TopUpFloat { amount: 1 }` (`:536-559`). Cost: 1 unit plus a fee.
3. At inclusion the draw is different, the crossing message does not match, the claim fails. The beneficiary must prove again; the stranger can repeat.

Before this change only the beneficiary, the authorities and the creator could change what a claim draws. `TopUpFloat` opens it to everyone, for sponsored schedules only. When `float >= per_claim` before and after, the draw does not change and nothing breaks.

**Sequence B (creator).** After a cancel or after the grace period, the creator's `WithdrawFloat` landing before a pending private claim changes its draw from `per_claim` to 0 with the same effect, and removes the fee funding as in P-01.

**What is lost.** Liveness and proving time for the beneficiary, possibly a fee per failed attempt. No funds move to the attacker; the dust goes to the beneficiary or the creator.

**Why "not demonstrated".** The conclusion rests on reading the executor source. It was not run, and the wallet's exact promotion choices for the alias credit were not traced.

**What would settle it.** On a local v0.4.1 chain: build a private claim against a sponsored schedule with `float < per_claim`, send a 1-unit top-up, then submit the claim.

**Recommended fix.** Document it as a known limit, and consider a minimum top-up of `per_claim` (a top-up then always moves the float from "below" to "at or above", so only the first one can disturb a pending claim, and dust spam costs real money). A stronger fix would let the claimant state the draw it expects and have the program pay exactly that or fail, which keeps a proof valid across top-ups; that is a wire change and belongs in a later version.

### P-03 (low) — top-ups are accepted in every schedule state and the clients do not warn

**Where.** `Internal::TopUpFloat` checks only that the schedule exists, is a token schedule and has `per_claim > 0` (`program/src/lib.rs:712-724`, `core/src/ops.rs:381-406`). It does not look at `cancelled`, `claimed` or the time.

**Sequences.**
- Schedule cancelled, or fully claimed, or past `end + 30 days`: a third party tops up; the creator can send `WithdrawFloat` at once and keep it. The payer has no way to take it back in any state (`WithdrawFloat` is creator-only, `core/src/ops.rs:419-421`).
- Schedule finished and float already refunded: a top-up puts a positive float on a dead schedule. It leaves only through the creator's `WithdrawFloat`, or through the automatic refund if some later operation runs. If the creator's key is gone it is stuck.
- Irrevocable milestone schedule with a tranche never signalled: `can_withdraw_float` is `false` for good (`core/src/types.rs:185`); a top-up there can only leave through private claims that may never be possible.

**Clients.** `LezBackend::top_up_float` (`sdk/src/lez.rs:3551-3602`) and `Client::top_up_float` (`sdk/src/client.rs:490-503`) run the same checks as the program and nothing more. `vesting float-top-up` (`cli/src/main.rs:1598-1620`) prints the amount, the payer and a float total computed from the state read before sending. Nothing tells a payer that the money is not refundable to them, that the residue belongs to the creator, or that this schedule is already cancelled, finished or past its grace period. When `--payer` is left out the CLI pays from the schedule's creator (`cli/src/main.rs:1604-1607`, `cli/src/args.rs:241-243`); that only works for a wallet that holds the creator, so it is a surprise, not a loss.

**Recommended fix.** In the program, refuse a top-up when the schedule is cancelled or fully claimed, with a new appended error code; both are read from stored state and need no clock. Refusing the past-grace case as well would need a clock read, which the author left out of `TopUpFloat` on purpose; leaving that case to the clients is reasonable. At the least, in the SDK/CLI: refuse or require a confirmation flag in those states, and always print "not refundable to the payer; any remainder goes to the schedule's creator".

### P-04 (low) — the compatibility fixtures are weaker evidence than the report claims

**Where.** `program/tests/compat_fixtures.rs`.

**What was found.**
- The file first appears in `51db325`, the same commit as the change. Repository history cannot show that the hex constants were produced by the old encoder; the header comment says so, nothing proves it.
- `golden_old_schedule_state_and_config_state_bytes_match_encoder` (`:158-218`) compares the constant with the output of the **new** code. On its own that is circular.
- There is one schedule fixture: a sponsored token schedule, `Linear`, never cancelled, empty milestone bitmap, with made-up ids (`0x01…`, `0x42…`). No native schedule, no `CliffLinear`, no milestone schedule with signalled bits, no cancelled record, and no account bytes read from the live program.

**What this review did instead.** The constants at `:49-70` and the eight instruction constants were decoded by hand against the struct definitions at `657e2f3`; they agree field by field (schedule: version `01`, nonce, asset tag `01` + program + definition, `Some` tag, creator, beneficiary, token, total `1027…` = 10,000, claimed 0, kind tag `01` = `Linear` with start `e803…` = 1,000 and end `f82a…` = 11,000, the two flags, both authorities, empty bitmap, `cancelled = None`, `last_time` 1,000, version `01`, float 1,000, per_claim `2c01…` = 300, `pending = None`; instructions: tags `00`–`07`, `Claim` granularity `60ea…` = 60,000, `ClaimAsOf` as_of `8813…` = 5,000). Separately, `git diff 657e2f3 51db325` on `program/src/lib.rs`, `core/src/types.rs` and `core/src/event.rs` shows no field, order or type change in `ScheduleState`, `ConfigState`, `Schedule`, `ScheduleKind`, `CancelRecord`, `Asset`, `NewSchedule` or `Sponsor`, only appended enum variants. The `Cargo.lock` difference over the same range adds three workspace packages and bumps one workspace version; `borsh`, `lee_core`, `clock_core` and `risc0-zkvm` are unchanged. That diff, not the fixture test, is the real evidence, and it holds only if the deployed image was in fact built from `657e2f3`, which was not checked here.

**Recommended fix.** Before the load: read the stored bytes of the config account and of several live schedules of different kinds and states from the testnet, add them as fixtures, and decode them with the new code. Run the runbook rehearsal (old ELF, create schedules, update in place, then claim, cancel, top up, withdraw) on a local chain. Reword the report's claim.

### P-05 (informational) — tests use a hand-written ledger

`MiniLedger` (`program/tests/program_next.rs:40-227`) calls the real Vest handler but replaces the platform: a native transfer debits and credits in one step, there are no declared actors, no admission, no async promotion, a simplified grant rule and a stand-in token program. The conservation and atomicity tests therefore show that Vest's own arithmetic and message order are right, not that the transactions behave this way on the executor. From the LEZ source the two points the tests cannot show do hold: sync messages run depth-first in send order (`LEZ:…/execution_state.rs:1202-1215`, `:1529-1531`), and a native credit to a public account the transaction did not declare makes the whole transaction fail (`LEZ:lee/state_machine/src/validated_state_diff/mod.rs:598-610`, `:650-653`: `UnboundAsyncDestination`), so a top-up cannot raise `float` without the money arriving. Both readings are from source and were not run.

**Why the second point matters.** The statement "this change cannot strand escrow" depends on the counter `float` never being larger than the balance of `(S, native)`. If a top-up could be recorded while its credit did not land, the last claim would try to refund more than the account holds (`program/src/lib.rs:886-888`), the native transfer would fail, and the whole final claim would revert: the last part of the token escrow would be stuck until someone sent native LEZ straight to `S` to cover the gap. Under the deployed code only the creator could reach that path, at `Create`, against their own schedule. `TopUpFloat` lets any stranger aim it at any sponsored schedule for the price of the top-up. The source says the transaction fails instead (both the public path and the privacy-preserving path go through `settle`, which refuses to publish a credit to an unbound public account). This bears on the earlier finding V-06 without closing it, and it must be shown on a real executor before the load.

**Recommended fix.** Add executor-level tests for `TopUpFloat` and `WithdrawFloat` to the rehearsal, including a top-up whose transaction leaves `(S, native)` undeclared, which must revert as a whole. As defence in depth, consider making the automatic refund unable to block a final claim (for example by leaving the refund of the remainder to `WithdrawFloat` alone).

### P-06 (informational) — the indexer query tool misreads the new events

`tools/indexer/query-vest-events.py` knows six variants (`:75-76`). For tag 6 or 7 it labels the event `?6`/`?7` and then reads the next 8 bytes as the `at` time (`:130-149`), which for `FloatToppedUp` are the first bytes of the payer id; the date conversion will usually fail or print nonsense. Because `TopUpFloat` is open to anyone, a stranger can place such an event on any sponsored schedule after the load. The SDK, the CLI and the app core (`miniapp/module/core/src/lib.rs`) use `Event` only for operations they build locally and read schedules from state; no decoder of chain events was found in them, so installed clients are not expected to be affected (found by search; the app's QML side was not read in full). `tools/indexer/verify-events.py` compares selectors with the known kinds and will report the new events as problems. Selectors and tags 0–5 are unchanged.

**Recommended fix.** Add decoders and selectors for tags 6 and 7 and make unknown tags skip the tail instead of reading `at`.

### P-07 (informational) — `MAX_BATCH` 140 → 120

Nothing stored depends on it. After the load a `Create` with 121–129 native schedules, which fits under the cycle cap today, is refused with error 7 (`program/src/lib.rs:380-384`); it fails as a whole and nothing is lost. The SDK and CLI already stop at 120. The added guard cost per schedule is an estimate; the batch ceilings (120 native, 60 token) must be measured on the new image.

**Recommended fix.** None in code. Say in the release note that the on-chain bound drops to 120, and measure both ceilings on the built image before the load.

### P-08 (informational) — guard coverage

The guards do what they claim: one comparison on the account id covers `(S, V)`, `(S, native)` and `(S, T)` together; `C` and zero likewise; every guard runs before any send, and any panic reverts the whole transaction. A private claim's destination is the one-time alias, which is compared the same way. Not covered on chain: the program's own id, the token program, the token definition account, the clock account, another schedule. The SDK/CLI refuse several of these; the limit is documented (`docs/THREAT-MODEL.md`). No existing legitimate schedule is blocked: a schedule whose beneficiary is already `0`, `S` or `C` could not be claimed or transferred before either, and `Cancel` does not look at the beneficiary.

**Recommended fix.** Optional: add the program id, the pinned token program and the clock to the on-chain list.

### P-09 (informational) — remaining float gaps

- An irrevocable milestone schedule with a tranche that is never signalled has no float exit (`core/src/types.rs:185`). The schedule being locked is documented; the float part is in the design only.
- Native LEZ sent straight to `(S, native)` is still not counted and cannot be withdrawn (documented).
- Per-claim draws and the automatic refund emit no float event; a client cannot rebuild the float from events alone and must read the state.

**Recommended fix.** Document the milestone float case next to the existing "locked by design" note. In a later version, consider a float exit for milestone schedules and a float figure on `Claimed`, or a separate event for the automatic refund; these are wire additions and not needed for this load.

### P-10 (informational) — docs

`docs/INTEGRATING.md` does not describe instructions 8 and 9 or the accounts they need. The statement that the creator's loss is capped by the deposit stays true for the creator, but a beneficiary can draw third-party top-ups as plain LEZ by the documented `to_private` route, so the total that can be drawn is deposit plus top-ups. A launchpad that follows the guide creates from its own signing allocator account, which is the `creator` and can call `WithdrawFloat`; a program-owned vault cannot create schedules at all on the deployed design, so no schedule has an unsignable creator through that route.

**Recommended fix.** Add instructions 8 and 9 with their account lists to `docs/INTEGRATING.md`; reword the loss bound as "the creator's loss is capped by the deposit; anything others add can be drawn the same way".

## 5. Answers to the questions asked

**A. Upgrade safety.** Stored state, seeds (`SEED_TAG`, `CONFIG_SEED_TAG`), versions and the config tag are unchanged. `Instruction` 0–7, `Internal` 0–4, `Op` 0–4, `Event` 0–5 and error codes 1–25 are unchanged; new variants are appended (`program/src/lib.rs:123-132`, `:143`, `:168-171`; `core/src/event.rs:51-63`; `core/src/error.rs:72-78`). `Pending` embeds `Op`, but it is `None` at rest. No existing schedule becomes unclaimable or uncancellable; none becomes drainable beyond its own float (P-01). `MAX_BATCH`: P-07. Fixtures: P-04. Vest is never the target of an async message, so no pending message can meet changed code.

**B. Float accounting.** Float and escrow never share an actor: a token program equal to the native program is refused at config time (`:333-337`) and every token create and claim asserts the pinned program (`:404-406`, `:810-813`); a native schedule cannot have a sponsor (`:416-419`, also present at `657e2f3`), and both new handlers refuse a non-token schedule (`:716-718`, `:870-872`). `WithdrawFloat` pays exactly the counter `float`, which only ever grows by amounts whose transfer is in the same transaction. Overflow is checked; double withdraw fails on `float == 0`; a zero top-up is refused; dust top-ups: P-02. Same-transaction order: each sync message is delivered depth-first with its promoted credit, so a withdrawal cannot run between a top-up's record and its credit. A stranger's top-up changes neither who may withdraw nor when. The authority is the stored creator after `TransferBeneficiary` and after a cancel by a separate cancel authority, who is refused (tested).

**C. The 30-day rule and clock.** "Now" is the clock program's reply at 1 ms, accepted only from the clock actor (`:356`, `:728-734`) into a pending read set in the same transaction; times are milliseconds. The boundary is strict (`>`), saturating, and uses the high-water mark; `WithdrawFloat` has no caller-named time. The only caller-named time, `ClaimAsOf`, is bounded by the block timestamp through the validity window, which the validator enforces. Milestone schedules: cancel or full claim only. Early withdrawal by the creator: P-01.

**D. Sink guards.** P-08.

**E. Events and IDL.** Appended, selectors recomputed here and equal to the documented values (`ace921d650f07cfe`, `935719c82b800577`); `idl/vesting.json` has no removed lines. Old decoders: P-06. `idl/vesting.spel.json` is not regenerated yet.

**F. SDK and CLI.** The message bytes are built from the same `Instruction` type the program decodes; the hand-rolled encoders in `sdk/src/compose.rs` use the right tags and field order. Declared accounts are sufficient for both commands (`sdk/src/lez.rs:3577-3583`, `:3631-3637`). Dry run and real send share one path up to the send decision. The amount typed is passed unchanged into the instruction and printed back as the same number with the label "LEZ", the convention the CLI's one other native-amount message already uses (`cli/src/main.rs:755`); what is shown equals what is signed. The two new client methods call the backend directly, so the new events never reach the generic `submit` path, whose match arm for them is unreachable (`sdk/src/lez.rs:3091`). Missing warnings: P-03.

**G. Tests missing.**
1. Any run on the real executor (P-05), including a top-up whose transaction does not declare `(S, native)`.
2. A private claim racing a top-up or a withdrawal (P-02).
3. A top-up on a cancelled-but-not-finished schedule and on a past-grace schedule (P-03); only "after full claim" is tested.
4. `WithdrawFloat` after `TransferBeneficiary`, and after `MakeIrrevocable`.
5. `TopUpFloat` or `WithdrawFloat` sent while a clock read is pending, and sent by a program-held account.
6. Old-format bytes for native, cliff, milestone and cancelled schedules, and real chain bytes (P-04).
7. A 121-schedule batch against the new bound; measured cycle counts.
8. An old-layout event stream containing tags 6 and 7 through the indexer tool (P-06).

## 6. Checked and found sound

- Layout and wire stability by diff against `657e2f3` (section 5 A; P-04 for the evidence).
- Root authorization for every instruction (`program/src/lib.rs:366-370`); internal messages only from actors of the same program (`:359-361`), whose only source is `on_instruction`; `Internal::TopUpFloat` is emitted only together with the transfer (`:547-558`).
- The top-up debits only the caller's own native actor under the caller's own grant (`:551-557`; `LEZ:…/program/mod.rs:376-381`, `LEZ:…/native_token.rs:91-100`).
- `WithdrawFloat`: creator only, token schedules only, whole float, `float` zeroed before the send, automatic refund cannot pay a second time (`:869-889`).
- `TopUpFloat` does not read the clock and does not write `Schedule` or `last_time`.
- Guards run before any state change; duplicated at the schedule actor so a direct internal delivery is also refused (`:629`, `:801`, `:865`).
- Claim message order for token schedules is unchanged, so existing private-claim proofs' predictions are not disturbed by the new code itself.
- Clock unit and rounding (`LEZ:lez/programs/clock/core/src/lib.rs:58-60`, `LEZ:lez/programs/clock/src/main.rs:42-60`); grace constant = 2,592,000,000 ms.
- Validity window enforcement for `ClaimAsOf` (`LEZ:lee/state_machine/src/validated_state_diff/mod.rs:624-627`).

## 7. Limits

- Nothing was compiled or executed. The guest image for this commit does not exist yet: its image id, its cycle costs and the in-place loader update over existing accounts are unverified.
- That the deployed image equals `657e2f3` was taken from the repository's own records.
- LEZ behaviour was read from source at the pinned revision; the wallet and sequencer were not read end to end. P-02 and the "cannot strand escrow" statement (P-05) depend on that reading.
- The vendored token program, the app (`miniapp/`) and `idl-source` were not reviewed beyond what is cited. The change to `idl-check/src/lib.rs`, which according to the report now accepts the not-yet-regenerated `idl/vesting.spel.json` with 8 messages and 7 events, was **not read**; whether that loosening is safe is not covered here.
- This review covers one commit. It does not re-examine the earlier findings (V-01 to V-15) except where the change touches them.

## 8. Verdict

**SAFE TO LOAD OVER THE DEPLOYED PROGRAM: not until** (1) the guest is built reproducibly and its image id pinned, (2) the upgrade is rehearsed on a local v0.4.1 chain from the old ELF over schedules of each kind and state, with real bytes of live testnet schedules and the config account decoded by the new code, and with a top-up that leaves `(S, native)` undeclared shown to revert as a whole (P-04, P-05), and (3) the owner has decided P-01 and P-03 (accept and document, or change the rule) — both are cheap to change now and awkward after beneficiaries rely on the new terms. Nothing found in the code itself blocks the load: escrow is not at risk from this change.

## Resolutions

| Id | Status | Resolution / notes |
|---|---|---|
| P-01 | fixed: owner's rule | Replaced the 30-day / immediate-post-cancel rule everywhere (`core/src/types.rs`, `core/src/ops.rs`, `core/src/error.rs`, `program/`, `sdk/`, `cli/`, `idl-source/`, `idl/vesting.json`, and all docs) with the owner's rule (`FLOAT_WITHDRAW_DELAY_MS = 365 days = 31,536,000,000 ms`, zero state/wire change): the float returns to the creator automatically in the final claim's own transaction (and on a zero-vested cancel), so separate withdrawals "after full claim" or "after cancel once the vested part is claimed" never occur (a later `WithdrawFloat` gets code `29`); `WithdrawFloat` (`float-withdraw`) exists for the one case the automatic refund cannot cover: tokens left unclaimed for > 365 days past `end` (uncancelled time-based kinds), > 365 days after `cancel.at` (cancelled with unclaimed vested tokens), or > 365 days with no state change after `last_time` (uncancelled milestones). The on-chain predicate keeps the finished-schedule arms unchanged as defensive bounds; `TopUpFloat` refusal (`FloatTopUpAlreadyWithdrawable`, code `36`) follows the same rule. Covered by boundary tests for every bullet and automatic-refund + code `29` tests in `core/tests/unit.rs` and `program/tests/program_next.rs`. |
| P-02 | mitigated & documented (`core/src/ops.rs`, `program/src/lib.rs`, docs) | `TopUpFloat` refuses dust top-ups below `per_claim` with `FloatTopUpBelowPerClaim` (code `33`), preventing cheap 1-unit griefing and ensuring any valid top-up brings `float >= per_claim` immediately (where further top-ups leave the private claim draw and cross-boundary messages byte-for-byte identical, proven in `program/tests/program_next.rs`). Documented in `docs/USER-GUIDE.md`, `docs/THREAT-MODEL.md`, `docs/INTEGRATING.md`, and `CHANGES-PROGRAM-NEXT.md` that a creator withdrawal or a top-up from `float < per_claim` can cause an in-flight private claim to fail once (retry with a fresh proof; no funds move). Making `ClaimAsOf` (tag `2`) robust across a `0 -> >= per_claim` float jump is not possible without changing stored state or existing instruction layouts (it would require an `expected_draw` wire field on the claim instruction). |
| P-03 | fixed (`core/`, `program/`, `sdk/`, `cli/`) | `TopUpFloat` now reads the clock at 1 ms (without mutating `Schedule` or `last_time`) and refuses cancelled (`FloatTopUpCancelled`, code `34`), fully claimed (`FloatTopUpFullyClaimed`, code `35`), and already float-withdrawable schedules (`FloatTopUpAlreadyWithdrawable`, code `36`). `Client::top_up_float`, `LezBackend::top_up_float`, and CLI `float-top-up` enforce the same before building; CLI requires `--payer` explicitly (never defaults silently to creator), prints a summary naming the paying account, non-refundability to the payer, who can withdraw (`creator`), and when, and prompts for confirmation (or `--yes` non-interactively) just like `create`. Covered by core, program, SDK, and CLI tests. |
| P-04 | fixed (`program/tests/compat_live.rs` + 36 live fixtures in `program/tests/fixtures/live/`) | Updated `program/tests/compat_live.rs` to assert `>= 36` live fixtures, decode every `program/tests/fixtures/live/*.hex` file (`ConfigState` and `ScheduleState`), assert byte-for-byte Borsh re-encoding, run read-only maths (`vested_at`, `claimable_at`, `next_unlock_after`, `can_withdraw_float`, `signalled_total`), and replay each fixture in the in-process ledger across the new handlers' refusal paths (`TopUpFloat`/`WithdrawFloat`) and state-allowed old operations (`ClaimAsOf`, `Cancel`, `SignalMilestone`). Verified against all **36 real live testnet account fixtures** captured at blocks `17840`/`17850` (`35` schedules across native/token, linear/cliff-linear/milestone, CLI/SDK/app/Names Wallet nonces, untouched/partial/full/cancelled/transferred/irrevocable/separate-authority states + `1` config account; note no live schedule among all 337 on chain has a fee float — all have `float == 0, per_claim == 0`, so sponsored live schedules remain covered by the local rehearsal). Kept `program/tests/compat_fixtures.rs` and relabeled it honestly as synthetic fixtures written by this tree. |
| P-05 | documented; exact rehearsal specified (`CHANGES-PROGRAM-NEXT.md`) | `CHANGES-PROGRAM-NEXT.md` §2 states plainly that the new tests run on the in-process `MiniLedger` / direct `handle()` calls (not the real LEZ `lee` executor) and lists the exact local v0.4.1 chain rehearsal the conductor must run before any load (old ELF → schedules of each kind and state → new ELF → claim, cancel, top up, withdraw, and a hand-built `TopUpFloat` leaving `(S, native)` undeclared which must revert as a whole). |
| P-06 | fixed (`tools/indexer/`) | Updated `tools/indexer/query-vest-events.py` and `tools/indexer/verify-events.py` with selectors, decoders, and sizes for events 6–9 (`FloatToppedUp` without `at`, `FloatWithdrawn`, `FloatDrawn`, `FloatRefunded`) and made unknown future tags skip their tail cleanly instead of misreading `at`. Extended `tools/indexer/test_query_vest_events.py` (6/6 tests pass). |
| P-07 | fixed (`core/src/types.rs`, `sdk/src/client.rs`, `sdk/src/compose.rs`, `docs/COSTS.md`, `docs/SECURITY-REVIEW.md`) | Restored `vesting_core::MAX_BATCH = 140` on chain (matching deployed `657e2f3` so batches of 121–129 native schedules are not shrunk) while keeping client-side safe limits `MAX_NATIVE_BATCH = 120` (code `1004`) and `MAX_TOKEN_BATCH = 60` (code `1003`) in SDK/CLI. Updated `docs/COSTS.md`, `sdk/tests/docs_guards.rs`, and `V-14`'s row in `docs/SECURITY-REVIEW.md`. Cycle costs remain to be re-measured on the built guest image (`CHANGES-PROGRAM-NEXT.md` §4). |
| P-08 | documented (accepted limit) | On-chain sink guards intentionally cover `0`, `S`, and `C` (codes `31`/`32`); SDK and CLI refuse additional known program/system accounts; documented in `docs/THREAT-MODEL.md` §8 and `docs/IDL.md`. |
| P-09 | fixed (`core/`, `program/`, `idl/`, `idl-source/`, `idl-check/`, `docs/EVENTS.md`) | Added a 365-day inactivity float exit (`FLOAT_WITHDRAW_DELAY_MS`) for uncancelled milestone schedules using only the existing `Schedule.last_time` field (never mutated by `TopUpFloat`), giving irrevocable milestone schedules with unsignalled tranches a float exit with zero schema change. Appended `Event::FloatDrawn` (tag `8`, selector `4e0342583ed00ce2`) on private claim draws and `Event::FloatRefunded` (tag `9`, selector `74ca136cae293329`) on automatic float refunds without renumbering existing events. Stray direct native deposits remain unrecoverable by design (documented). |
| P-10 | fixed (`docs/INTEGRATING.md`, `docs/THREAT-MODEL.md`, `docs/IDL.md`) | Added `Instruction::TopUpFloat` (tag `8`) and `Instruction::WithdrawFloat` (tag `9`) to `docs/INTEGRATING.md` with accounts, signers, and refusal conditions. Reworded the float loss bound in `docs/THREAT-MODEL.md` and `docs/IDL.md` to state that the creator's loss is capped by the deposit and anything others add via `TopUpFloat` can be drawn the same way. |
