# Vest — reliability tests (RFP-017)

The baseline reliability tests below are in `sdk/tests/reliability.rs`, except the derivation half
of R3, which is in `program/tests/derivation.rs`. Milestone 3 groundwork extends them with:

- **Adversarial refusal & private-path suite** (`sdk/tests/adversarial.rs`): one test per core
  error code (1–23) proving every refusal changes nothing and returns that exact code, plus both
  directions of private/public target validation before anything is sent.
- **Property tests** (`core/tests/property.rs`, proptest): random schedules, clocks, and action
  sequences proving conservation across all three kinds, exact cancel splits, post-cancel claim
  caps, authority & transfer isolation, one-way irrevocability, `u64` clock extremes, sponsor float
  maths, and batch creation equivalence.
- **Fuzzing harness** (`fuzz/`): standalone `cargo-fuzz` workspace targeting borsh `Instruction`
  decoding, arbitrary `core` validation + ops, and `VestingEvent`/`Event` decoding (`fuzz/README.md`).
- **Live adversarial & same-block concurrency script** (`scripts/adversarial-live.sh`): sends real
  refusals with `--allow-revert` and same-block races against a live sequencer RPC.

Security analysis mapping these tests to threats lives in [`docs/THREAT-MODEL.md`](THREAT-MODEL.md).
On chain, the baseline lifecycle properties also ran in `scripts/e2e.sh` (dev-mode receipts) and
the public smoke (see `docs/REQUIREMENTS-MAP.md`).

| Row | Test | What it proves |
| --- | --- | --- |
| R1 | `r1_failed_or_refused_claim_changes_nothing_and_a_retry_succeeds` | A claim that fails (nothing vested), is refused (wrong caller), or is rejected by SDK validation (public target for a private claim) stores no new state and emits no event: `total`, `claimed`, the escrow remainder and the event count are unchanged. The same claim by the beneficiary then succeeds once, moving the right amount. |
| R1 / U7 / PR3 | `sdk/tests/adversarial.rs` (`refusal_code_01_zero_total` .. `refusal_code_23_version_mismatch`, `private_claim_refuses_*`, `public_path_refuses_*`) | Every core refusal code (1–23) leaves stored schedules, events, `next_id`, `claim_target`, and sent-tx count unchanged and returns that exact error code. A public target passed to `claim_private` (either declared public via `AccountRef::public`, code 1001, or disguised as `AccountRef::private`) and a private account passed to public roles/claims are refused before anything is sent. |
| R2 | `r2_cancel_is_all_or_nothing_and_refund_plus_vested_equals_escrow` | A cancel by the wrong caller, or on an irrevocable schedule, changes nothing. A successful cancel emits exactly one `Cancelled` event whose `vested_at_cancel + refund` equals the whole escrow; a second cancel is refused with no further change. The beneficiary's vested part stays claimable and `claimed + refund` equals the original escrow. |
| R1 / R2 / F1–F5 | `core/tests/property.rs` (14 proptest properties) | Across random schedules (`Linear`, `CliffLinear`, `Milestone`), clocks (including `0`, `start`, `cliff`, `end`, and `u64::MAX`), and action sequences: escrow conservation holds; cancel splits exact `refund + vested_at_cancel == total`; claims after cancel never exceed `vested_at_cancel`; only designated authorities can cancel/signal/transfer and transfers redirect claims exclusively to the new beneficiary; irrevocable is one-way and uncancellable; token sponsor float accounting never underflows or refunds twice; and `create_batch` matches N single `create` calls. |
| R3 | `r3_interleaved_claims_on_two_schedules_do_not_cross_effect` | Claims on two schedules of different totals, interleaved at three clock times, pay only from their own schedule: after each claim the other schedule's state is byte-for-byte unchanged. Both finish fully claimed with the expected totals and only `Created`/`Claimed` events. |
| R3 | `r3_schedule_derivation_never_collides_for_one_creator` (program crate) | For one creator and program, 256 successive nonces, seeds and PDA accounts are all distinct and deterministic; the same nonce under another creator or program gives another account. A single `Create` instruction carrying 64 schedules wires 64 distinct nonces into the bytes. |
| R4 | `r4_signalling_a_milestone_twice_is_a_deterministic_error_and_never_unlocks_twice` | Signalling index 0 twice on the same state returns an identical `MilestoneAlreadySignalled` (code 18) error; through the Client it stores no state or event and claimable stays at 40, not 80. After the second tranche is signalled, re-signalling index 0 is still refused, and one claim pays the full 100 exactly once. |
| R1 / R2 / R3 / R4 (live) | `scripts/adversarial-live.sh` (written, not yet run on a live chain) | Sends real on-chain refusals with `--allow-revert` (pre-cliff claim, non-beneficiary claim, wrong-authority cancel/signal/transfer, cancel of irrevocable, double signal) and checks each reverts on chain with escrow and schedule state unchanged; sends two claims back to back and a claim racing a cancel without waiting and checks exact escrow totals. |
| Fuzzing | `fuzz/fuzz_targets/{decode_instruction,core_ops,decode_event}.rs` | Arbitrary bytes through borsh `Instruction`/`Internal`/`ScheduleState` and `VestingEvent`/`Event` decoders (canonical round-trip, never panics) and arbitrary schedules/ops through `vesting-core` (never panics, invariants hold). |

## Limits

- The in-memory ledger in `sdk/tests/reliability.rs` and `sdk/tests/adversarial.rs` stores schedules
  and events, not token balances. "Escrow balance" in these tests means a schedule's unclaimed
  remainder, `schedule.total - schedule.claimed` (see `escrow()` in `reliability.rs`). No real
  tokens move.
- Transaction rollback is owned by the chain: a refused operation panics in the program and the
  whole transaction reverts. The SDK tests show that a failed or refused operation stores no new
  state and emits no event locally; `scripts/adversarial-live.sh` is written to force each refusal
  on chain via `--allow-revert` and check the reverted tx and escrow balance, but has not yet been
  executed against a live network.
- R3 on-chain same-block concurrency is scripted in `scripts/adversarial-live.sh` (`race-two-claims`
  and `race-claim-vs-cancel`), not yet executed against a live sequencer.
- `fuzz/` is a standalone `cargo-fuzz` workspace (nightly toolchain) and is not run by default CI.
- `LezBackend` (`sdk/src/lez.rs`) is exercised by `e2e/tests/chain.rs` against a sequencer, not
  here.
