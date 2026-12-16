# Vest — costs on LEZ v0.4.1

Measured **2026-12-14** on the official LEZ v0.4.1 testnet (`https://testnet.lez.logos.co`, base
fees execution 8 / storage 8), current program
`Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` (`Ag79c…`), pinned to official token program
`FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` (`FWX7CE…`). Dry-run figures are from the
`vesting` CLI (`--dry-run`, `--gas-limit 10000000` for batch measurements); every operation marked
"sent" was also sent as a real transaction. Where the same command was dry-run right before it was
sent (creates, token steps, batches, the private claim) the chain charged exactly the dry run's fee
at head; where a row gives a separate charged figure, the dry run was made on another schedule or
at another moment. Full log:
[docs/live/testnet-ag79c-20261214.md](live/testnet-ag79c-20261214.md).

The figures are the wallet's: "metered cycles" is the execution of the public part, which the
transaction declares as gas (cycles + 25%), and "fee at head" is in native LEZ units at the
testnet's head base fees. LEZ has no separate "compute unit": gas is metered zkVM cycles.

The earlier 2026-12-06 pre-0.9.0 figures from `H4BEP7…` are kept in the reference table at the
bottom (full log in [docs/live/testnet-041-20261206.md](live/testnet-041-20261206.md)).

## Per operation (program `Ag79c…`)

| Operation | Cycles (public part) | Wire bytes | Fee at head | Measured |
|---|---:|---:|---:|---|
| Create, native, 1 schedule (linear) | 90,990 | 874 | 734,912 | 2026-12-14, program `Ag79c…`, sent |
| Create, native, 1 schedule (cliff + linear) | 91,322 | 882 | 737,632 | 2026-12-14, program `Ag79c…`, sent |
| Create, native, 1 schedule (milestone, 3 tranches) | 93,348 | 910 | 754,064 | 2026-12-14, program `Ag79c…`, sent |
| Create, token, 1 schedule (linear) | 189,164 | 1,068 | 1,521,856 | 2026-12-14, program `Ag79c…`, Names on `FWX7CE…`, sent |
| Create, token, 1 schedule (cliff + linear) | 189,509 | 1,076 | 1,524,680 | 2026-12-14, program `Ag79c…`, sent |
| Create, token, 1 schedule (milestone, 3 tranches) | 191,554 | 1,104 | 1,541,264 | 2026-12-14, program `Ag79c…`, sent |
| Create, token, with fee sponsor (deposit 1,000, 500 per claim) | 196,744 | 1,230 | 1,583,792 | 2026-12-14, program `Ag79c…`, dry run only |
| Claim to a public account, native | 59,011 | 742 | 478,024 | 2026-12-14, program `Ag79c…`; 10 real claims charged 468,168 to 478,752 |
| Claim to a public account, milestone | 58,214 | 709 | 471,384 | 2026-12-14, program `Ag79c…`; one sent, charged 473,384 |
| Claim to a public account, token, milestone | 107,123 | 774 | 863,176 | 2026-12-14, program `Ag79c…`; one sent, charged 863,536 |
| Claim to a public account, token (to the claimant's own holding) | 106,425 to 107,287 | 774 | 857,592 to 864,488 | 2026-12-14, program `Ag79c…`, 4 sent |
| Claim to a public account, token (to another existing holding) | 96,790 | 774 | 780,512 | 2026-12-14, program `Ag79c…`, sent |
| Claim to a private account, native | 50,976 | 235,914 | 5,573,232 | 2026-12-14, program `Ag79c…`, dry run only |
| Claim to a private account, token (real proof) | 115,290 | 237,035 | 6,096,712 *(477 s proof on Mac mini M4, 4 threads, 9.4 GB peak)* | 2026-12-14, program `Ag79c…`, sent, no sponsor; reserve 6,327,296 |
| Cancel, native | 84,581 | 733 | 682,512 | 2026-12-14, program `Ag79c…`; 2 sent, charged 684,488 and 676,768 |
| Cancel, token | 134,397 | 798 | 1,081,560 | 2026-12-14, program `Ag79c…`, sent |
| Cancel, token, by a separate cancel authority | 133,411 | 1,011 | 1,075,376 | 2026-12-14, program `Ag79c…`, sent |
| Signal milestone, native | 79,238 | 672 | 639,280 | 2026-12-14, program `Ag79c…`; 2 sent, charged 639,280 and 634,432 |
| Signal milestone, token | 81,279 to 81,918 | 672 | 655,608 to 660,720 | 2026-12-14, program `Ag79c…`, 2 sent |
| Transfer beneficiary, native | 79,560 | 733 | 642,344 | 2026-12-14, program `Ag79c…`; sent, charged 642,080 |
| Transfer beneficiary, token | 82,240 | 700 | 663,520 | 2026-12-14, program `Ag79c…`, sent |
| Make irrevocable, native | 76,957 | 668 | 621,000 | 2026-12-14, program `Ag79c…`; sent on a milestone schedule, charged 634,560 |
| Make irrevocable, token | 79,903 | 668 | 644,568 | 2026-12-14, program `Ag79c…`, sent |
| Set up a token holding on an account (`vesting token-init`) | 41,378 | 538 to 571 | 335,328 to 335,592 | 2026-12-14, program `Ag79c…`, 3 sent |
| Create fixed token account (`ata_core::Message::Create`, `CvZx4r…`) | ~58,200–58,300 *(rounds 8–9)* | ~680 | ~471,200–471,800 *(~588,000 reserve)* | 2026-12-13, `Ag79c…` rounds 8–9; live charges vary slightly per call at base fee 8 (471,224 in round 8, 471,744 in round 9); `names_backend::estimate_ata_create_fee` is only an approximate fallback; CLI `--create` and wallet-folder `token_setup_plan` (`simulate: true`) quote the exact fee via live dry run (`LezBackend::estimate_create_token_account_fee`) |

Notes:
- **Fee reserve:** The payer must hold the fee **reserve** (`reserve at head` in the dry run), not
  only the fee, or the sequencer refuses the transaction (`Incorrect fee: payer … holds 46642631
  but the fee reserve is 57180552`, nothing charged). The reserve is about 125% of the fee at head
  for ordinary transactions (45,606,712 for 59 native schedules) and 80,291,640 for a batch of 120
  native schedules. The CLI `--dry-run` and SDK fee check compare the payer's balance with the
  reserve and report any shortfall in plain words.
- **Token claim destination cost:** A token claim costs about 10% more when it goes to the
  claimant's own holding (106,425 to 107,287 cycles) than to another existing holding (96,790).
- **Since the V-06 fix (deployed 2026-12-16, image `7c29037c…`):** a claim of a token to a public
  account first reads the recipient's holding, which adds about 46,000 cycles (about 370,000 LEZ
  at a base fee of 8). Measured side by side on a local LEZ v0.4.1 sequencer: 99,868 → 145,851
  (own holding), 96,392 → 142,391 (another holding), clock `Claim` 133,801 → 180,352. The
  testnet rows above were measured before the fix. Native and private claims, cancels and
  creates change by under 1%.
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

## Batch create (2026-12-14, program `Ag79c…`)

Single source of truth guarded by `sdk/tests/docs_guards.rs` (`f5_max_batch_fits_under_cycle_cap_and_matches_costs_doc`):

| Constant | Crate | Value | Meaning |
|---|---|---:|---|
| `LEZ_PUBLIC_TX_CYCLE_CAP` | `vesting-sdk` (`sdk/src/client.rs`) | 10,000,000 | Public transaction execution cap (cycles) on LEZ v0.4.1 |
| `MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE` | `vesting-sdk` (`sdk/src/client.rs`) | 77,040 | `ceil(9,938,125 / 129)` cycles per native schedule (`10,000,000 / 77,040 = 129`) |
| `MEASURED_NATIVE_BATCH_CHAIN_MAX` | `vesting-sdk` (`sdk/src/client.rs`) | 129 | Native schedules that apply on chain in one transaction (130 revert) |
| `MAX_BATCH` | `vesting-core` (`core/src/types.rs`) | 120 | CLI/code ceiling for native batches (margin under 129; refused before simulating, code 7) |
| `MEASURED_NATIVE_MAX_BATCH_FEE` | `vesting-sdk` (`sdk/src/client.rs`) | 74,151,920 | Measured fee at head (LEZ) for a batch of 120 native schedules |
| `MEASURED_NATIVE_MAX_BATCH_RESERVE` | `vesting-sdk` (`sdk/src/client.rs`) | 80,291,640 | Fee reserve (LEZ) the paying account must hold for a batch of 120 native schedules |
| `MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE` | `vesting-sdk` (`sdk/src/client.rs`) | 158,189 | `ceil(9,965,887 / 63)` cycles per token schedule (`10,000,000 / 158,189 = 63`) |
| `MEASURED_TOKEN_BATCH_CHAIN_MAX` | `vesting-sdk` (`sdk/src/client.rs`) | 63 | Token schedules that apply on chain in one transaction (64 revert) |
| `MAX_TOKEN_BATCH` | `vesting-sdk` (`sdk/src/client.rs`) | 60 | CLI/code ceiling for token batches (margin under 63; refused before simulating, code 7) |

Measured 2026-12-14 on `https://testnet.lez.logos.co`, program `Ag79c…`, with `--gas-limit 10000000`:

| Schedules | Token | Cycles | Wire bytes | Fee at head | Result |
|---:|---|---:|---:|---:|---|
| 3 | native | 243,889 | 1,472 | 1,962,888 | a like batch sent in block 17212, charged 1,974,576 |
| 4 | native | 320,296 | 1,771 | 2,576,536 | sent, block 17235 |
| 59 | native | 4,546,098 | 18,216 | 36,514,512 | sent, block 17247 (reserve 45,606,712) |
| 74 | native | 5,699,894 | 22,701 | 45,780,760 | dry run applies; reserve 57,180,552 |
| 120 | native | 9,232,535 | 36,455 | 74,151,920 | dry run applies (the CLI's limit); reserve 80,291,640 |
| 121 | native | 9,308,684 | 36,754 | 74,763,504 | dry run applies with the client check lifted; the CLI refuses it before simulating (code 7) |
| 129 | native | 9,938,125 | 39,146 | 79,818,168 | dry run applies with the client check lifted (the chain's limit) |
| 130 | native | over 10M cap | 39,445 | *(80,315,560 charged on revert)* | REVERTS (`Execution exceeded its cycle budget`) |
| 60 | token | 9,470,457 | 22,485 | 75,943,536 | dry run applies (the CLI's limit) |
| 61 | token | 9,638,300 | 22,848 | 77,289,184 | dry run applies with the client check lifted; the CLI refuses it before simulating (code 7) |
| 63 | token | 9,965,887 | 23,574 | 79,915,688 | dry run applies with the client check lifted (the chain's limit) |
| 64 | token | over 10M cap | 23,937 | *(80,191,496 charged on revert)* | REVERTS (`Execution exceeded its cycle budget`) |

- **Chain limits vs CLI limits vs deployed image bound (V-14):** On the chain, **129 native** and
  **63 token** schedules apply in one transaction; **130 native** and **64 token** revert
  (`Execution exceeded its cycle budget`, and a reverted public transaction still pays its fee).
  Until 2026-12-16 the deployed `Ag79c…` image (commit `657e2f3`) enforced `MAX_BATCH = 140`
  (hand-built batches of 121–140 were bounded only by the chain's cycle cap); since the in-place
  update to `7c29037c…` the program itself refuses more than **`MAX_BATCH = 120`** (`vesting error 7`). **120 native** (`MAX_BATCH`) and
  **60 token** (`MAX_TOKEN_BATCH`) are the current tree / SDK / CLI limits — refused before
  simulating (exit code 7) to leave margin for heavier schedule kinds (cliff, milestone).
- **Native batch cost & real send:** A batch of **120 native** schedules costs **74,151,920 LEZ**
  at head and requires **80,291,640 LEZ** held on the paying account for the fee reserve. In the
  2026-12-14 run, a real batch of **59 native** schedules was sent (`9a970e30…`, block 17247,
  36,514,512 LEZ charged, reserve 45,606,712).
- **Token batch limit: 63 schedules** (measured on `Ag79c…` with the Names token on `FWX7CE…`,
  `--gas-limit 10000000`): 63 token schedules apply (9,965,887 cycles, 23,574 bytes, fee
  79,915,688); 64 revert (`Execution exceeded its cycle budget`). One token create is 189,164
  cycles (linear), 189,509 (cliff) or 191,554 (3 milestones), about twice a native one, because
  each schedule also calls the token program to move its tokens into escrow. `MAX_TOKEN_BATCH = 60`
  leaves margin under 63, and the wallet's simulation refuses any batch over the cap before anything
  is sent or paid.
- **What sets these limits:** LEZ runs a public transaction for at most `LEZ_PUBLIC_TX_CYCLE_CAP`
  (10,000,000) cycles. Each schedule in a batch costs `MEASURED_NATIVE_BATCH_CYCLES_PER_SCHEDULE`
  (77,040) cycles for native or `MEASURED_TOKEN_BATCH_CYCLES_PER_SCHEDULE` (158,189) cycles for
  token, so the cycle cap is reached long before the transaction's size matters (39 KB at 129
  native schedules).
- **Gas limit:** The wallet declares at most 2,000,000 gas by default; larger batches need
  `--gas-limit 10000000`. A batch of 120 native schedules needs 80,291,640 LEZ held on the paying
  account (fee 74,151,920 LEZ at head).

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
