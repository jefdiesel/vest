# Deploying Vest on the official LEZ v0.4.1 testnet

The kit: `deploy/deploy.sh` (resumable deploy with an image gate and a dry run), `deploy/lib.py`
(chain reads, the gate, params checks; `lib.py self-test`), `deploy/repro-build.sh` (the
reproducible Docker build of both guests), `deploy/rehearse.sh` (the whole kit on a fresh local
v0.4.1 chain, then a create + claim smoke) and `deploy/params.toml` (the template).

## What is fixed at deploy, what is not

- The program is **updatable**: its id is its header account, whose key (in the deployer wallet)
  can `program-loader update` it. Back the wallet folder up right after the deploy.
- **Canonical token program (write-once):** Vest pins exactly one canonical 0.4 token program in
  the write-once config PDA `(C, V)`, initialized once by the program's own header key `(V, V)` via
  `vesting init-config --token-program <id>`. There is **no admin key, no rotation, and no freeze
  path**. Until `init-config` runs, native LEZ schedules work normally while all token schedule
  operations (`Create`, `Claim`, `ClaimAsOf`, `Cancel`) fail closed with error code `24`.
- Nothing else is fixed at deploy: Vest has no fee or mutable admin. Schedules carry their own
  rules.
- The image is the reproducible Docker build of this commit's `methods/vesting_guest`. Its id
  changes with every LEZ tag (the ELF embeds the LEZ checkout path and crate hashes), so it is
  re-pinned per LEZ version.

## Steps (on the deploy machine; never the laptop disk)

1. **Pin the image ids.** Run the reproducible-build workflow on the branch to deploy:
   ```
   gh workflow run reproducible.yml -R jefdiesel/vest --ref <branch>
   ```
   Both runners must agree (its compare job). Copy the run's `expected-image-ids.txt` content to
   `deploy/expected-image-ids.txt`, commit it, and download the ELFs:
   ```
   gh run download <run id> -R jefdiesel/vest -n vest-guests-a -D <dir>
   ```
   (`SHA256SUMS` in the artifact must equal the pinned sha256.)
2. **Build the CLI** with the LEZ backend: `cargo build --release -p vesting-cli --features lez`.
3. **Rehearse** on a local v0.4.1 chain (`vest-local-chain`: a standalone sequencer in process,
   `cargo build --release -p vesting-e2e --bin vest-local-chain`; dev-mode execution):
   ```
   CHAIN_BIN=target/release/vest-local-chain LOCAL_JSON=<LEZ v0.4.1>/lez/sequencer/service/networks/local.json VESTING_CLI=... VESTING_ELF=... deploy/rehearse.sh <dir>
   ```
   It checks the dry run sends nothing, the image gate refuses a wrong id, the deploy, a rerun that
   skips everything, the deploy's cost, and a create + claim through the deployed program.
4. **The deployer wallet** (a new folder, mode 700, with its password in a mode-600 file next to
   it; never printed):
   ```
   LEE_WALLET_PASSWORD="$(cat <dir>/wallet-password)" LEE_WALLET_HOME_DIR=<dir>/wallet vesting --network https://testnet.lez.logos.co --wallet <dir>/wallet wallet init
   LEE_WALLET_PASSWORD="$(cat <dir>/wallet-password)" LEE_WALLET_HOME_DIR=<dir>/wallet vesting --network https://testnet.lez.logos.co --wallet <dir>/wallet wallet account new public
   ```
   `wallet init` prints the new wallet's recovery phrase **once** with a warning to write it down
   and store it safely offline; Vest never creates a wallet implicitly. Fund the payer it prints (an
   unseen account is paid with `--to-initial-key <its initial key>`).
5. **Params:** copy `deploy/params.toml` next to the wallet, fill `[accounts].payer`,
   `[artifacts]` (the Docker ELFs; `token_elf` too to deploy the token program),
   `[config].token_program` (to pin an existing token program; leave empty to pin the one deployed
   by `token_elf`), and `[tooling].vesting_cli`.
6. **Dry run** (sends nothing, makes no account):
   ```
   LEE_WALLET_HOME_DIR=<dir>/wallet LEE_WALLET_PASSWORD_FILE=<dir>/wallet-password deploy/deploy.sh --params <dir>/params.toml
   ```
7. **Deploy and initialize config** (resumable: runs `accounts`, `deploy-vesting`, `deploy-token`,
   `init-config`, `verify`; rerun the same command after any stop):
   ```
   LEE_WALLET_HOME_DIR=<dir>/wallet LEE_WALLET_PASSWORD_FILE=<dir>/wallet-password deploy/deploy.sh --params <dir>/params.toml --send
   ```
   Output: `state/deployed-ids.env` and `state/network.json` next to the params.
8. **Back up** the wallet folder (it holds the upgrade key): a mode-600 tar outside the folder.
9. **Clients:** put the program id and canonical token program id into `networks/lez-testnet.json`,
   `miniapp/module/core/network/lez-testnet.json` and `web/viewer/network.json` (`programs.vesting`
   and `programs.token`, plus `floor_block`, the deploy's block, for the mini-app's discovery), and
   the deployment row of `docs/IDL.md`.

## Upgrading an existing deployment (0.8.x -> 0.9.0)

When upgrading an existing updatable Vest deployment in place (keeping the same program id, e.g.
`H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` on the official LEZ v0.4.1 testnet):

1. **Before upgrading**, verify whether any live token schedules exist under non-canonical token
   programs (`docs/CANONICAL-TOKEN-DESIGN.md` §3(b) migration). Any existing token schedule created
   with the canonical token program (`DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD` on official
   testnet) continues working seamlessly once `init-config` runs; any schedule created with a
   different token program will be permanently rejected on `Claim` and `Cancel` after the upgrade
   and should be settled or cancelled before upgrading.
2. **Update the program ELF** using the deployer wallet that holds the program header key:
   ```
   vesting --profile lez-testnet --wallet <deployer-wallet> wallet program-loader update \
     --elf <dir>/vesting_guest.bin --header Public/H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN \
     --segments Public/<seg1> ... --payer Public/<payer>
   ```
3. **Initialize the write-once config PDA `(C, V)`** (signed by the program header key `(V, V)`).
   On LEZ v0.4.1 a public transaction's fee is paid by its signer, here the program account itself,
   so send it about 1M LEZ first (the fee reserve seen was 412,520); `init-config` refuses with the
   exact command if it holds too little:
   ```
   vesting --profile lez-testnet --wallet <deployer-wallet> wallet auth-transfer send \
     --from Public/<payer> --to Public/<vesting-header> --amount 1000000
   vesting --profile lez-testnet --wallet <deployer-wallet> init-config \
     --token-program DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD
   ```
4. **Verify read-back** (read-only; works without `--wallet`):
   ```
   vesting --profile lez-testnet show-config
   ```
   Confirm `status: initialized` and `token_program: DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD`.

## Before mainnet

The current `lez-testnet` deployment (`Ag79c…`) is deliberately updatable so fixes can ship.
**Before any deployment that holds real value** (V-01, V-13):

1. **Verify the pinned token program header on chain before and after `init-config`:** read the
   `program_loader` header of the canonical token program (`programs.token`) on chain and confirm it
   is a deployed token program, its image id matches the expected reproducible build, and its header
   is **immutable** (or document its upgrade key holder explicitly). Because `InitConfig` is
   write-once and cannot inspect the target program's header on chain (V-13), a wrong id permanently
   disables token schedules on that deployment.
2. **Verify the ATA program header on chain:** read the `program_loader` header of `programs.ata`
   and confirm its image id and that it is **immutable** (every public token claim to a fixed
   receive account lands in an ATA owned by this program).
3. **Run `init-config` and verify `show-config`:** confirm `(C, V)` is initialized and pins the
   exact verified canonical token program id.
4. **Lock the Vest program immutable:** send the `program-loader` lock transaction (or deploy with
   `--immutable` if `InitConfig` is no longer needed; on LEZ `V`'s key signs `InitConfig`, so
   deploy → `init-config` → verify → lock `V` immutable). Once locked, no key can replace Vest or
   touch escrowed funds outside the audited guest code.
5. **Record the immutable state:** record the Vest program id, its verified reproducible image id
   (and `deploy/expected-image-ids.txt` entry), the immutability confirmation transactions/block
   heights for Vest, the canonical token program, and the ATA program in `networks/<network>.json`
   and the deployment table in `README.md` / `docs/IDL.md`.
6. **Settle chain timestamp bounds (V-02):** confirm with the LEZ team what bounds consensus
   enforces on block header timestamps relative to parent blocks and wall time.

## If something stops

- Rerun the same command: each step reads the chain first and skips what is done.
- "header holds image X, not Y": the ELF is not the pinned one.
- A deploy that wrote segments but no header: segments are write-once; delete the `VEST_SEG*` lines
  from the state file to make new ones, and rerun.
- Inclusion on the official testnet can take several minutes (60 s blocks, sequencers take
  turns); the CLI waits 15 blocks before giving up.
