# Vest — reliability tests (RFP-017)

The tests below are in `sdk/tests/reliability.rs`, `program/tests/derivation.rs`, and
`program/tests/events.rs`. The SDK tests drive an in-memory `Backend` through `Client`, the
same shape as `sdk/tests/client.rs`; the program tests call `vesting_program::handle` and the
program's own derivation and encoders directly. On chain, the same properties ran in
`scripts/e2e.sh` (dev-mode receipts) and the public smoke (see `docs/REQUIREMENTS-MAP.md`).

| Row | Test | What it proves |
| --- | --- | --- |
| R1 | `r1_failed_or_refused_claim_changes_nothing_and_a_retry_succeeds` | A claim that fails (nothing vested), is refused (wrong caller), or is rejected by SDK validation (public target for a private claim) stores no new state and emits no event: `total`, `claimed`, the escrow remainder and the event count are unchanged. The same claim by the beneficiary then succeeds once, moving the right amount. |
| R2 | `r2_cancel_is_all_or_nothing_and_refund_plus_vested_equals_escrow` | A cancel by the wrong caller, or on an irrevocable schedule, changes nothing. A successful cancel emits exactly one `Cancelled` event whose `vested_at_cancel + refund` equals the whole escrow; a second cancel is refused with no further change. The beneficiary's vested part stays claimable and `claimed + refund` equals the original escrow. |
| R2 | `r2_cancel_with_short_or_missing_escrow_holding_rolls_back_state_and_balances` (`program/tests/events.rs`) | Decodes real `token_core::Message::Transfer` and `native_token::Message::Transfer` sync messages emitted by `Cancel` against a full transactional `BlockLedger`: missing escrow holding, short escrow holding, missing creator holding, mid-cancel second-transfer failure (token refund succeeds in working state, then unused native sponsor float refund fails because `(S, native)` is short), and short native escrow all roll back completely, leaving schedule state and every native/token balance byte-for-byte unchanged. |
| R2 | `r2_cancel_with_failing_downstream_transfer_leaves_schedule_unchanged` (`program/tests/events.rs`) | Verifies that `Cancel` emits its downstream refund transfer (and `AssertTokenProgram` for token schedules) solely as synchronous `sync_messages` in the same transaction; under a snapshot-and-commit synchronous dispatcher, a failing downstream transfer or a real `AssertTokenProgram` panic on `(C, V)` leaves the schedule state byte-for-byte unchanged so a subsequent valid cancel succeeds. |
| R3 | `r3_same_block_concurrent_claims_on_independent_schedules_preserve_states_and_balances` (`program/tests/events.rs`) | Runs claims on four independent schedules (2 native LEZ + 2 canonical token, incl. cliff-linear and milestone) concurrently across OS threads into the SAME block against `BlockLedger`, proving disjoint write-sets, read-only `(C, V)`, order-invariant commits, and exact final schedule states and escrow/beneficiary balances. |
| R3 | `run_r3_concurrent_claims` (`e2e/tests/chain.rs`) | Creates three independent fully-vested native schedules for three distinct funded beneficiaries on the live in-process LEZ v0.4.1 standalone sequencer, submits all three claims simultaneously from three OS threads synchronized on a `Barrier`, and checks every schedule's on-chain state and every escrow and beneficiary balance directly via `getAccountView`. |
| R3 | `r3_interleaved_claims_on_two_schedules_do_not_cross_effect` | Claims on two schedules of different totals, interleaved at three clock times, pay only from their own schedule: after each claim the other schedule's state is byte-for-byte unchanged. Both finish fully claimed with the expected totals and only `Created`/`Claimed` events. |
| R3 | `r3_independent_schedule_claims_are_order_and_interleaving_invariant` (`program/tests/events.rs`) | Runs `Instruction::ClaimAsOf` (and interleaved clock-pending `Internal::AtClock` replies) on two independent schedules in `A→B`, `B→A`, interleaved, and reverse-interleaved order through `vesting_program::handle`, verifying identical final actor states and events to applying each schedule's claims alone. |
| R3 | `r3_schedule_derivation_never_collides_for_one_creator` (`program/tests/derivation.rs`) | For one creator and program, 256 successive nonces, seeds and PDA accounts are all distinct and deterministic; the same nonce under another creator or program gives another account. A single `Create` instruction carrying 64 schedules wires 64 distinct nonces into the bytes. |
| R4 | `r4_signalling_a_milestone_twice_is_a_deterministic_error_and_never_unlocks_twice` | Signalling index 0 twice on the same state returns an identical `MilestoneAlreadySignalled` (code 18) error; through the Client it stores no state or event and claimable stays at 40, not 80. After the second tranche is signalled, re-signalling index 0 is still refused, and one claim pays the full 100 exactly once. |

## Limits

- The in-memory ledger stores schedules and events, not token balances.
  "Escrow balance" in these tests means a schedule's unclaimed remainder,
  `schedule.total - schedule.claimed` (see `escrow()` in the test file). The
  helper does not subtract a creator's cancel refund, so R2 checks the refund
  against the event's `vested_at_cancel` instead. No real tokens move.
- Transaction rollback of a failing downstream native/token transfer is owned by the LEZ runtime:
  `program/tests/events.rs` invokes `vesting_program::handle` directly without the LEZ sequencer or
  token-program guest, so `r2_cancel_with_failing_downstream_transfer_leaves_schedule_unchanged`
  verifies synchronous-message emission, real in-process `AssertTokenProgram` panic rollback, and a
  modeled failing downstream transfer rather than executing the token guest inside a live sequencer.
  On chain, the e2e run's refusals (pre-cliff claim, repeated signal, cancel of an irrevocable
  schedule, a non-beneficiary claim) left state unchanged, and a claim sent anyway before the cliff
  was included and reverted with the escrow untouched.
- R3 same-block execution is verified in `program/tests/events.rs` (`r3_same_block_concurrent_claims_on_independent_schedules_preserve_states_and_balances`) and truly concurrent multi-threaded submission against the live standalone sequencer is verified in `e2e/tests/chain.rs` (`run_r3_concurrent_claims`); on the sequencer, exact same-block inclusion depends on block timing (3 s block interval).
- `LezBackend` (`sdk/src/lez.rs`) is exercised by `e2e/tests/chain.rs` against a sequencer, not
  here.
