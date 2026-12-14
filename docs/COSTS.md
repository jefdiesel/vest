# Vest — costs on LEZ v0.4.1

Measured **2026-12-13** by dry run (`scripts/live-round.sh`, `--dry-run`, which runs the wallet's
simulation and prints its report; `--gas-limit 10000000` for batch measurements) on the official
LEZ v0.4.1 testnet (`https://testnet.lez.logos.co`), current program
`Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` (`Ag79c…`), pinned to official token program
`FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` (`FWX7CE…`).

The figures are the wallet's: "metered cycles" is the execution of the public part, which the
transaction declares as gas (cycles + 25%), and "fee at head" is in native LEZ units at the
testnet's head base fees. LEZ has no separate "compute unit": gas is metered zkVM cycles.

Cells that still need a live measurement on `Ag79c…` are marked **`to be measured on Ag79c`**;
the earlier 2026-12-06 pre-0.9.0 figures from `H4BEP7…` are kept in the reference table at the
bottom (full log in [docs/live/testnet-041-20261206.md](live/testnet-041-20261206.md)).

## Per operation (program `Ag79c…`)

| Operation | Cycles (public part) | Wire bytes | Fee at head | Measured |
|---|---:|---:|---:|---|
| Create, native, 1 schedule (linear) | 90,997 | 874 | 734,968 | 2026-12-13, program `Ag79c…` |
| Create, native, 1 schedule (cliff + linear) | 91,329 | 882 | 737,688 | 2026-12-13, program `Ag79c…` |
| Create, native, 1 schedule (milestone, 3 tranches) | 93,355 | 910 | 754,120 | 2026-12-13, program `Ag79c…` |
| Create, token (0.4 token program `FWX7CE…`) | 189,164 *(cliff 189,509; milestone 3: 191,554)* | to be measured on Ag79c | to be measured on Ag79c | 2026-12-13 cycles on `Ag79c…`; wire bytes and fee to be measured on Ag79c |
| Create, token, with fee sponsor | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Claim to a public account, native | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Claim to a public account, milestone | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Claim to a public account, token | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Claim to a private account, native (real proof) | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Claim to a private account, token (holding init + sponsor draw, real proof) | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Cancel, native | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Cancel, token | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Signal milestone | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Transfer beneficiary | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Make irrevocable | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c | to be measured on Ag79c |
| Create fixed token account (`ata_core::Message::Create`, `CvZx4r…`) | ~58,200–58,300 *(rounds 8–9)* | ~680 | ~471,200–471,800 *(~588,000 reserve)* | 2026-12-13, `Ag79c…` rounds 8–9; live charges vary slightly per call at base fee 8 (471,224 in round 8, 471,744 in round 9); `names_backend::estimate_ata_create_fee` is only an approximate fallback; CLI `--create` and wallet-folder `token_setup_plan` (`simulate: true`) quote the exact fee via live dry run (`LezBackend::estimate_create_token_account_fee`) |

Notes:
- **ATA Create (`ata_core::Message::Create`):** One-time public transaction per `(owner, token)`
  creating the deterministic receive account under `programs.ata` (`CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ`).
  The fee payer is an ordinary public account with LEZ (no separate transfer step is needed).
  `vesting token-account <def> --create` and the Basecamp wallet-folder confirmation sheet always
  dry-run the exact transaction first and show the simulated fee before sending.
- Cancel, signal, transfer, make irrevocable and create read the clock (a call to the clock and
  its reply), which is most of the difference to a claim, which is sent "as of" a time and reads no
  clock.
- A private claim is a privacy-preserving transaction: the private part is proven locally by the
  claimant. On LEZ v0.4.1, a private transaction's fee must come from a pre-existing balance (a
  pre-funded private account in the wallet or the claiming public account), never from what the
  claim itself brings.

## Batch create (2026-12-13, program `Ag79c…`)

Single source of truth guarded by `sdk/tests/docs_guards.rs` (`f5_max_batch_fits_under_cycle_cap_and_matches_costs_doc`):

| Constant | Crate | Value | Meaning |
|---|---|---:|---|
| `LEZ_PUBLIC_TX_CYCLE_CAP` | `vesting-sdk` (`sdk/src/client.rs`) | 10,000,000 | Public transaction execution cap (cycles) on LEZ v0.4.1 |
| `MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE` | `vesting-sdk` (`sdk/src/client.rs`) | 77,047 | `ceil(9,939,042 / 129)` cycles per native schedule (`10,000,000 / 77,047 = 129`) |
| `MAX_BATCH` | `vesting-core` (`core/src/types.rs`) | 120 | Code ceiling for native batches (margin under 129) |
| `MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE` | `vesting-sdk` (`sdk/src/client.rs`) | 158,189 | `ceil(9,965,887 / 63)` cycles per token schedule (`10,000,000 / 158,189 = 63`) |
| `MAX_TOKEN_BATCH` | `vesting-sdk` (`sdk/src/client.rs`) | 60 | Code ceiling for token batches (margin under 63) |

Measured 2026-12-13 by dry run (`scripts/live-round.sh`, step `dry_batch_bisect_native`) on
`https://testnet.lez.logos.co`, program `Ag79c…`, with `--gas-limit 10000000`:

| Schedules (native linear) | Cycles | Wire bytes | Fee at head | Result |
|---:|---:|---:|---:|---|
| 1 | 90,997 | 874 | 734,968 | applies |
| 129 | 9,939,042 | 39,146 | 79,825,504 | applies |
| 130 | over 10M cap | – | *(charged on revert)* | REVERTS (`Execution exceeded its cycle budget`) |
| 140 | over 10M cap | – | *(charged on revert)* | REVERTS (`Execution exceeded its cycle budget`) |

- **Native batch limit:** The binding limit is `LEZ_PUBLIC_TX_CYCLE_CAP` (10,000,000 cycles) of a
  public transaction, not its wire size (39,146 bytes at 129 schedules). `N = 129` applies
  (9,939,042 cycles, fee 79,825,504) while `N = 130` reverts ("Execution exceeded its cycle
  budget", and a reverted public transaction still pays its fee). Hence `MAX_BATCH = 120` leaves a
  safety margin under 129 for heavier kinds (cliff, milestone).
- **Token batch limit: 63 schedules** (measured 2026-12-13 by dry run on `Ag79c…` with the Names token
  on `FWX7CE…`, `--gas-limit 10000000`): 63 token schedules apply (9,965,887 cycles, 23,574 bytes, fee
  79,915,688); 64 revert ("Execution exceeded its cycle budget"). One token create is 189,164 cycles
  (linear), 189,509 (cliff) or 191,554 (3 milestones), about twice a native one, because each schedule
  also calls the token program to move its tokens into escrow. `MAX_TOKEN_BATCH = 60` leaves margin
  under 63, and the wallet's simulation refuses any batch over the cap before anything is sent or paid.
- **What sets these limits:** LEZ runs a public transaction for at most `LEZ_PUBLIC_TX_CYCLE_CAP`
  (10,000,000) cycles. Each schedule in a batch costs `MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE`
  (77,047) cycles for native or `MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE` (158,189) cycles for
  token, so the cycle cap is reached long before the transaction's size matters (39 KB at 129 native
  schedules).
- **Gas limit:** The wallet declares at most 2,000,000 gas by default; larger batches need
  `--gas-limit 10000000`. A batch near the 10M-cycle cap costs ~80,000,000 LEZ in fees at head.

## Earlier deployment reference (2026-12-06, program `H4BEP7…`, pre-0.9.0)

Historical figures from [docs/live/testnet-041-20261206.md](live/testnet-041-20261206.md) taken on
the earlier program `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` before Vest 0.9.0 added the
`(C, V)` `AssertTokenProgram` check:

| Operation | Cycles (public part) | Wire bytes | Fee at head |
|---|---:|---:|---:|
| Create, token (0.4 token program `DtFUN7…`) | 164,572 | 1,003 | 1,324,600 |
| Create, token, with fee sponsor | 171,382 | 1,165 | 1,380,376 |
| Claim to a public account, native | 57,565 | 709 | 466,192 |
| Claim to a public account, milestone | 56,520 | 709 | 457,832 |
| Claim to a public account, token | 87,159 | 839 | 703,984 |
| Claim to a private account, native (real proof) | – | – | – *(276 s proof on Mac mini M4)* |
| Claim to a private account, token (holding init + sponsor draw, real proof) | – | – | 5,967,472 *(503 s proof on Mac mini M4)* |
| Cancel, native | 77,228 | 733 | 623,688 |
| Cancel, token | 115,541 | 863 | 931,232 |
| Signal milestone | 75,610 | 672 | 610,256 |
| Transfer beneficiary | 77,839 | 700 | 628,312 |
| Make irrevocable | 75,236 | 668 | 607,232 |
