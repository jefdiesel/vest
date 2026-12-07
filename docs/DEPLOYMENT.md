# Deploying Vest on LEZ v0.4.1

This guide covers the official testnet deployment, how to build and deploy your own copy of Vest, how to verify what is running on chain, and how to read Vest events back through LEZ's indexer.

## Official LEZ v0.4.1 testnet addresses

These values come from [`networks/lez-testnet.json`](../networks/lez-testnet.json), [`deploy/expected-image-ids.txt`](../deploy/expected-image-ids.txt), and [`docs/IDL.md`](IDL.md). Passing `--profile lez-testnet` to the `vesting` CLI loads this profile automatically.

| Item | Value |
| --- | --- |
| Network profile | `lez-testnet` (`networks/lez-testnet.json`) |
| LEZ version | `0.4.1` (tag `v0.4.1`, commit `3478211`) |
| Network RPC | `https://testnet.lez.logos.co` |
| Channel ID | `0404040404040404040404040404040404040404040404040404040404040404` |
| Zone ID | `52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb` |
| Vest program ID (base58) | `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` |
| Vest program ID (hex) | `041ce26ec3b0f4075dea37fb67ee99b720240bf4702a5bc4d24586618b6834e9` |
| Vest image ID | `2358eeff8892b8a5f612da9a7c0821c177689b8665c3413f946ecfc489999a44` |
| Vest ELF SHA-256 | `8116f44fe62e1dd5e68c0d9215330a5ebd4cb158f1287f1c89bb3c7e789e99ed` |
| Vest floor block | `2690` |
| Token program ID (0.4 fungible token) | `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD` |
| Token image ID | `54f2860c965d0251c0a86cb6608a111a47a3ca694237bcb59c0e93645fc6c8c7` |
| Token ELF SHA-256 | `8b1623898dd9aed305eeb0af672318b53c1c0607b6abf40c018ccf10bdbfc264` |
| LNS registry ID | `7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U` |
| NFT program ID | `7vU4ESwYdZC7TjBV6gmyP9TfLZHYm9qRLce5JcfRx3po` |

Vest was deployed on 2026-12-03 and updated in place on 2026-12-06 from commit `b0e284e` (`b0e284e93ede5c32254471796174c5e385b7fc00`, branch `vest-041-release`, verified across two runners in [reproducible run 47709430750](https://github.com/jefdiesel/vest/actions/runs/47709430750)). The update uploaded 4 new segments in blocks 7766, 7768, 7769, and 7771, and switched the header in block 7773 (tx `fbdf163a…`). See [`docs/live/testnet-041-20261206.md`](live/testnet-041-20261206.md) for the live run of every operation.

## How LEZ program deployment works

LEZ's built-in program loader (account ID `fefefefefefefefefefefefefefefefefefefefefefefefefefefefefefefefe`) stores a deployed program across two kinds of public accounts:

- **Header account:** Its address is the program ID. Its 66-byte state (`LoaderEntry::Header`) holds tag `0` (1 byte), the RISC Zero image ID (32 bytes), the first segment account ID (32 bytes), and the immutable flag (1 byte: `0` = updatable, `1` = immutable).
- **Segment accounts:** Write-once public accounts that hold the user ELF split into chunks of at most 96 KiB (`98,304` bytes). Vest's guest ELF takes 4 segments.

### What the upgrade key controls

When a program is deployed without `--immutable`, the private key of the header account is its **upgrade key**. That key stays in the deployer wallet.

Whoever controls the upgrade key can run `program-loader update` to point the header at new segments and replace the program's code. Because the program controls every schedule escrow created under its program ID, the upgrade key controls all escrowed funds.

The official testnet deployment is **updatable until security review is complete**. Treat it as a test deployment and do not lock real value in it before review finishes and the production program is either deployed with `--immutable` or placed under agreed governance.

Keep the deployer wallet backed up in a mode-600 archive outside the repository. Never put private keys, recovery phrases, or passwords in `params.toml` or in git (`deploy/lib.py` refuses key-like fields in `params.toml`).

## Deploying your own copy

Vest has no initialization transaction, admin account, or protocol fee. Each schedule carries its own rules. The full operator checklist is in [`deploy/RUNBOOK.md`](../deploy/RUNBOOK.md).

### 1. Reproducible guest build (Docker builder)

The guest ELFs (`vesting_guest.bin` and `token_guest.bin`) are built inside RISC Zero's digest-pinned Docker builder so anyone can reproduce the exact same image IDs and SHA-256 hashes:

- Builder image: `risczero/risc0-guest-builder:r0.1.97.0@sha256:7ae0a27fa72b10fb5c1066005bd949ae43dc4ead8a284f2d6572b99c82ab4468`
- Requirements: Docker (`linux/amd64`), Cargo with the toolchain in `rust-toolchain.toml` (`1.98.1`), Python 3.11+, `sha256sum`, and `rzup` with RISC Zero Rust `1.97.0`.

Install the RISC Zero Rust toolchain if you have not already:

```sh
rzup install rust 1.97.0
```

Build both guests in Docker:

```sh
bash deploy/repro-build.sh --out ./build-out --jobs 4
```

This writes `vesting_guest.bin`, `token_guest.bin`, `SHA256SUMS`, and `expected-image-ids.txt` into `./build-out`.

You can also run the reproducible-build workflow in GitHub Actions (`.github/workflows/reproducible.yml`), which builds on two fresh runners (`a` and `b`) and verifies both outputs are byte-for-byte identical:

```sh
gh workflow run reproducible.yml -R jefdiesel/vest --ref <branch>
```

Download the built ELFs from a passing workflow run:

```sh
gh run download <run-id> -R jefdiesel/vest -n vest-guests-a -D ./build-out
```

### 2. Build the CLI and check the image IDs

Build the `vesting` CLI with the LEZ backend:

```sh
cargo build --release -p vesting-cli --features lez
```

Compute each ELF's RISC Zero image ID and segment count offline:

```sh
target/release/vesting image-id ./build-out/vesting_guest.bin ./build-out/token_guest.bin
```

Check both ELFs against the pinned IDs and SHA-256 hashes in [`deploy/expected-image-ids.txt`](../deploy/expected-image-ids.txt):

```sh
python3 deploy/lib.py check-images deploy/expected-image-ids.txt ./build-out/vesting_guest.bin 2358eeff8892b8a5f612da9a7c0821c177689b8665c3413f946ecfc489999a44 ./build-out/token_guest.bin 54f2860c965d0251c0a86cb6608a111a47a3ca694237bcb59c0e93645fc6c8c7
```

Do not deploy if `check-images` fails. Note that image IDs change when the LEZ dependency tag changes, so re-pin `deploy/expected-image-ids.txt` after any LEZ upgrade.

### 3. Deploy with the deploy kit

`deploy/deploy.sh` is resumable and enforces three gates before sending: the RPC must match the pinned channel ID, zone ID, and LEZ version; the ELFs must match `deploy/expected-image-ids.txt`; and live sends to non-loopback RPCs require `rehearsal = false`.

Create a deployer wallet folder (mode 700), store its password in a mode-600 file next to it, and generate a payer account:

```sh
LEE_WALLET_PASSWORD="$(cat ./wallet-password)" LEE_WALLET_HOME_DIR=./deployer-wallet target/release/vesting --profile lez-testnet --wallet ./deployer-wallet wallet account new public
```

Fund the printed payer account (on LEZ v0.4.1, funding an unseen account requires `--to-initial-key <66-hex-initial-key>`).

Copy [`deploy/params.toml`](../deploy/params.toml) next to the wallet (outside git) and fill in `[accounts].payer`, `[artifacts].vesting_elf` (and `token_elf` if you also want your own token program), and `[tooling].vesting_cli`.

Run a dry run first. It checks the chain and the image gate, prints the plan, creates no accounts, and sends nothing:

```sh
LEE_WALLET_HOME_DIR=./deployer-wallet LEE_WALLET_PASSWORD_FILE=./wallet-password deploy/deploy.sh --params ./params.toml
```

Send the deployment (safe to rerun after any interruption; completed steps are skipped):

```sh
LEE_WALLET_HOME_DIR=./deployer-wallet LEE_WALLET_PASSWORD_FILE=./wallet-password deploy/deploy.sh --params ./params.toml --send
```

The script calls `vesting wallet program-loader deploy` for each program, reads the header back from the chain, and writes `state/deployed-ids.env` and `state/network.json`. You can rehearse the full flow on a local standalone chain first using `deploy/rehearse.sh` (see [`deploy/RUNBOOK.md`](../deploy/RUNBOOK.md)).

### Direct CLI deploy (single command)

For quick test deployments without `deploy/deploy.sh`, use `vesting deploy`. It allocates a new header and the required segment accounts in `--wallet` and deploys an updatable program:

```sh
target/release/vesting --profile lez-testnet --wallet ./deployer-wallet deploy --elf ./build-out/vesting_guest.bin --payer <PAYER>
```

Pass `--immutable` to lock the header permanently so it can never be updated:

```sh
target/release/vesting --profile lez-testnet --wallet ./deployer-wallet deploy --elf ./build-out/vesting_guest.bin --payer <PAYER> --immutable
```

### 4. Update an updatable deployment in place

Segment accounts are write-once. Updating a deployed program allocates fresh segment accounts (one per segment reported by `vesting image-id`, 4 for Vest), uploads the new ELF into them, and switches the existing header account using the header key in the deployer wallet.

Allocate each new segment account in the deployer wallet (repeat once per segment):

```sh
target/release/vesting --profile lez-testnet --wallet ./deployer-wallet wallet account new public
```

Then point the header at the new code. This is the command the 2026-12-06 update ran (`<HEADER>` is the program's header account, `<SEG1> …` the new segment accounts, `<PAYER>` a funded account in the deployer wallet):

```sh
target/release/vesting --profile lez-testnet --wallet ./deployer-wallet wallet program-loader update --elf <vesting.bin> --header Public/<HEADER> --segments Public/<SEG1> Public/<SEG2> Public/<SEG3> Public/<SEG4> --payer Public/<PAYER>
```

Do not add `--dry-run` to this command expecting a simulation: on the `wallet` passthrough, the Vest CLI takes `--dry-run` for itself and the update is **sent**. Check the flags with `wallet program-loader update --help` instead.

After the update transaction lands, read the header's image ID back to confirm it matches the new ELF.

## Verifying a deployment yourself

You do not need a wallet or keys to verify what code is deployed at a program ID.

Read the Vest program header's image ID directly from the testnet RPC:

```sh
python3 deploy/lib.py header-image https://testnet.lez.logos.co H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN
```

For the current official testnet deployment, this prints:

```text
2358eeff8892b8a5f612da9a7c0821c177689b8665c3413f946ecfc489999a44
```

Read the token program header's image ID the same way:

```sh
python3 deploy/lib.py header-image https://testnet.lez.logos.co DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD
```

Expected output:

```text
54f2860c965d0251c0a86cb6608a111a47a3ca694237bcb59c0e93645fc6c8c7
```

Verify the testnet's channel ID, zone ID, and LEZ version against the profile:

```sh
python3 deploy/lib.py network-check https://testnet.lez.logos.co 0404040404040404040404040404040404040404040404040404040404040404 52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb 0.4.1
```

Under the hood, `header-image` calls `getAccountView` for `(program_id, program_loader_id)` and extracts bytes `1..33` of the 66-byte `LoaderEntry::Header` (byte `0` is tag `0`; bytes `33..65` are the first segment account; byte `65` is `0` for updatable or `1` for immutable). Compare the printed image ID with [`deploy/expected-image-ids.txt`](../deploy/expected-image-ids.txt) or rebuild from commit `b0e284e` with `deploy/repro-build.sh`.

## Reading events back

Every Vest transition emits one LEZ `ProgramEvent` (documented in [`docs/EVENTS.md`](EVENTS.md)). The LEZ sequencer's JSON-RPC does not serve events; reading them back requires LEZ v0.4.1's `indexer_service` pointed at a Logos Blockchain (Bedrock) node that follows the testnet.

### 1. Build LEZ v0.4.1's indexer

Clone `logos-blockchain/logos-execution-zone` at tag `v0.4.1` (commit `347821138182b9daf09b5a8472ef003d959f51b2`):

```sh
git clone --branch v0.4.1 --depth 1 https://github.com/logos-blockchain/logos-execution-zone.git
```

Build `lez/indexer/service` with `--features prove` (runs guest execution in-process without a separate `r0vm`, matching the upstream Dockerfile default):

```sh
cargo build --release -p indexer_service --features prove
```

### 2. Configure the indexer

Create `indexer_config.json`:

```json
{
  "consensus_info_polling_interval": "5s",
  "bedrock_config": { "addr": "http://127.0.0.1:8081" },
  "channel_id": "0404040404040404040404040404040404040404040404040404040404040404",
  "allow_chain_reset": false,
  "event_filter": "archival"
}
```

Configuration fields:

- `bedrock_config.addr`: HTTP API URL of a Logos Blockchain (Bedrock) node following the official testnet. You can check that it is reachable with `GET <addr>/cryptarchia/info`.
- `channel_id`: The testnet's LEZ channel ID from [`networks/lez-testnet.json`](../networks/lez-testnet.json).
- `event_filter`: `"archival"` indexes every program event.
- `allow_chain_reset`: Keep `false` against a live network.

### 3. Run the indexer and wait for finalization

Start the indexer service:

```sh
./target/release/indexer_service indexer_config.json --port 8779 --data-dir ./indexer-data
```

The indexer replays the LEZ channel from Bedrock genesis and indexes only **Bedrock-finalized** blocks. New transactions appear once Bedrock finalizes their block.

Check the indexer status:

```sh
curl -s http://127.0.0.1:8779 -H 'Content-Type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getStatus","params":[]}'
```

Check the latest finalized LEZ block indexed so far:

```sh
curl -s http://127.0.0.1:8779 -H 'Content-Type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getLastFinalizedBlockId","params":[]}'
```

### 4. Query Vest events with `getEvents`

Query by block range and `program_account_id`:

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "getEvents",
  "params": [
    {
      "from_block": 7775,
      "to_block": 7850,
      "program_account_id": "H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN"
    }
  ]
}
```

Send that request with `curl`:

```sh
curl -s http://127.0.0.1:8779 -H 'Content-Type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getEvents","params":[{"from_block":7775,"to_block":7850,"program_account_id":"H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN"}]}'
```

Query by transaction hash (`tx_hash`):

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "getEvents",
  "params": [
    {
      "tx_hash": "<TX_HASH_HEX>"
    }
  ]
}
```

Send that request with `curl`:

```sh
curl -s http://127.0.0.1:8779 -H 'Content-Type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getEvents","params":[{"tx_hash":"<TX_HASH_HEX>"}]}'
```

Each returned Vest event has an 8-byte `selector` equal to the first 8 bytes of `SHA256("vesting::<Variant>")` and a Borsh `data` payload of `VestingEvent { schedule: AccountId, event: vesting_core::Event }`. See [`docs/EVENTS.md`](EVENTS.md) for every variant and byte layout.
