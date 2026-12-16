# Live Vest account fixtures (official LEZ v0.4.1 testnet)

Raw stored bytes of live accounts of the deployed Vest program, for tests that prove a new program version still decodes what the deployed version wrote.

- Network: `https://testnet.lez.logos.co` (LEZ v0.4.1), read-only JSON-RPC. Nothing was sent.
- Program (owner of every account below): `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE`
- Captured at the block and time in each row (`getLastBlockId` gave the same value before and after each read). All accounts were read again at block 17850 and were byte-identical.
- Each `<name>.hex` file: the account's Vest state as lowercase hex on one line, followed by one newline (`\n`). Trim it before decoding.

## How to fetch an account again

Request (replace `<account>` with the address from the table):

```sh
curl -s https://testnet.lez.logos.co -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"getAccountView","params":[{"account_id":"<account>","program_account_id":"Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE"}]}'
```

Answer: `{"jsonrpc":"2.0","id":1,"result":{"nonce":0,"data":{"actor_states":{"Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE":[1,98,…]}}}}`.

- The bytes are the JSON array of numbers (0-255) at `result.data.actor_states["<program>"]`. The hex file is those bytes in order.
- There is no separate owner field: the key of `actor_states` is the program that owns that state. This request returns only the entry of the program named in `program_account_id`.
- `getAccount` with params `["<account>"]` returns the same shape with every program's state on the account. For every account below its Vest entry was byte-identical to the file. A schedule that still holds funds has one more entry there, the escrow itself (see "Escrow state on the same accounts").
- An account with no Vest state answers with an empty array under the program key (`"actor_states":{"<program>":[]}`), or with `"result":null` if nothing ever wrote to it. Neither is an error.
- Block height: `{"jsonrpc":"2.0","id":1,"method":"getLastBlockId","params":[]}`. These requests read the current state only, so a schedule that is used again later will no longer match its file; a claim, cancel, signal, transfer or make-irrevocable changes it. On this testnet a block can still change within about 6 blocks of the tip.

## Files

| File | Account | What it is | Owner program | Data length (bytes) | Block | Captured (UTC) |
|---|---|---|---|---:|---:|---|
| `config.hex` | `3AZ2rjYYJrazVFktQusheaBXHs4k9XwkBfsPHJrABds1` | config: tag 0xc0, version 1, token program FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y. Config account C = config_address(V); status initialized | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 34 | 17840 | 2026-12-15 02:43:46 |
| `native-linear-untouched-a.hex` | `8ZMbG8vQNApmXSF47kimsZsx2fsHvLSS8oQANm9Nfo3g` | native, linear; total 100, claimed 0; cancelable yes, transferable no. From the batch of 120 (block 16186) | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17840 | 2026-12-15 02:43:48 |
| `native-linear-untouched-b.hex` | `Bez39999ca7MJkZuPYhxJDCp69QkJUJiqW4tqsxyGSzT` | native, linear; total 100, claimed 0; cancelable yes, transferable no. From the batch of 59 (block 17247) | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17840 | 2026-12-15 02:43:50 |
| `native-linear-partly-claimed-a.hex` | `EmqfzBBqo4CAgd7QmKmf8Uf7g4Q9ELVKVb1iuRQsgyXm` | native, linear; total 600000, claimed 337364; cancelable yes, transferable no | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17840 | 2026-12-15 02:43:52 |
| `native-linear-partly-claimed-b.hex` | `BMHKS9saQKdMaa1KdfD2zzmNxxazVCiCNrViEUzYATN5` | native, linear; total 600000, claimed 442940; cancelable yes, transferable no | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17840 | 2026-12-15 02:43:55 |
| `native-linear-fully-claimed-a.hex` | `EMAZAac5qxyR6ktVpQLNaLF87vFgkyftZxXTCmbWz1Tn` | native, linear; total 1000, claimed 1000; cancelable yes, transferable no; beneficiary = creator. Created from the Vest app in Basecamp with a LEZ wallet folder (block 15936); claimed in one public claim (415) and one private claim (585) | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17840 | 2026-12-15 02:43:57 |
| `native-linear-fully-claimed-b.hex` | `huJa8YSR7AgFwpZ8BUhUQPQrbRFfC7gUeZobWj4AcgR` | native, linear; total 150000, claimed 150000; cancelable yes, transferable no | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17840 | 2026-12-15 02:43:59 |
| `native-linear-fully-claimed-app.hex` | `2uH8CVyR8EzkteMmLHWsc8tTxv2hS2qfk428odHe2r6M` | native, linear; total 1000, claimed 1000; cancelable yes, transferable no; beneficiary = creator. Created from the Vest app in Basecamp with a LEZ wallet folder (block 16099) | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17840 | 2026-12-15 02:44:01 |
| `native-linear-cancelled-unclaimed.hex` | `9ftZD1whzgxoFLiKbsUe5RocvdSgzmLRf81p7EuGYQWx` | native, linear; total 2000, claimed 0; cancelable yes, transferable no; cancelled, vested at cancellation 923. Created and cancelled from the Vest app in Basecamp with a LEZ wallet folder; nothing claimed after | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 317 | 17840 | 2026-12-15 02:44:03 |
| `native-linear-cancelled-unclaimed-app.hex` | `2LHKFPeoMtgsDMhsYN1UxQRHDNbxMuKaXcqjHJBpReXZ` | native, linear; total 3000, claimed 0; cancelable yes, transferable no; cancelled, vested at cancellation 41. Created and cancelled from the Vest app in Basecamp with a LEZ wallet folder (blocks 16094, 16097) | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 317 | 17840 | 2026-12-15 02:44:06 |
| `native-linear-cancelled-by-authority.hex` | `8JioecmghaDZ1g6pQ11M8ykinUJ4NaS4nMiH9ej9F3j5` | native, linear; total 200000, claimed 0; cancelable yes, transferable no; cancelled, vested at cancellation 176170. Cancel authority is not the creator; cancelled by it; nothing claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 317 | 17840 | 2026-12-15 02:44:08 |
| `native-linear-transferable-cancelled.hex` | `CUvSvgy36umb9nKEB5iej5WHrwApZsTZf9mdxZ5QtTPh` | native, linear; total 1000, claimed 0; cancelable yes, transferable yes; cancelled, vested at cancellation 13. Transferable, cancelled, nothing claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 317 | 17840 | 2026-12-15 02:44:10 |
| `native-cliff-cancelled-then-claimed-a.hex` | `EzdnFv33krEeJwD3eqpKNS8pXjU7xudt1fZzsDULphce` | native, cliff + linear; total 400000, claimed 102817; cancelable yes, transferable no; cancelled, vested at cancellation 102817. Claimed, cancelled, then the vested rest claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 325 | 17840 | 2026-12-15 02:44:12 |
| `native-cliff-cancelled-then-claimed-b.hex` | `2vzvzrP56Rb1MbNPyqoN4rcAmnceaC38rJeuHPARQvPU` | native, cliff + linear; total 400000, claimed 292512; cancelable yes, transferable no; cancelled, vested at cancellation 292512. Claimed, cancelled, then the vested rest claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 325 | 17840 | 2026-12-15 02:44:14 |
| `native-milestone-signalled-claimed-irrevocable.hex` | `6UhCyZQ82uqbNjvu2hze6HmWCAYHDedY7LP2WG7eWHJo` | native, milestone 3 tranches, signalled bitmap ['0x1']; total 300000, claimed 100000; cancelable no, transferable no. Tranche 0 signalled and claimed, tranches 1-2 not signalled; then made irrevocable | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 337 | 17840 | 2026-12-15 02:44:16 |
| `native-milestone-unsignalled.hex` | `4sKXY1z8dNdTBUqGTmV3ZcDB3mFoJpoUD2iADWRrWLo1` | native, milestone 2 tranches, signalled bitmap ['0x0']; total 100000, claimed 0; cancelable yes, transferable no; beneficiary = creator. No tranche signalled | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 321 | 17840 | 2026-12-15 02:44:18 |
| `native-milestone-signalled-unclaimed.hex` | `AY33Sm426xo8Z6QEvY7gdfkYf3vkBEuwfmWunnUb9qoT` | native, milestone 2 tranches, signalled bitmap ['0x1']; total 200000, claimed 0; cancelable yes, transferable no. Milestone authority is not the creator; tranche 0 signalled, not claimed; tranche 1 not signalled | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 321 | 17840 | 2026-12-15 02:44:20 |
| `native-milestone-made-irrevocable.hex` | `7Z5QMGeL9xWhjsmBDjmywdienY9X87xn7vSGBYEc6Q5i` | native, milestone 3 tranches, signalled bitmap ['0x0']; total 300000, claimed 0; cancelable no, transferable no. Made irrevocable (block 16209); no tranche signalled | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 337 | 17840 | 2026-12-15 02:44:23 |
| `native-linear-created-not-cancelable.hex` | `4PVs5QvTkoqy88PHCwnpGAaNgsLe7TFjcHccnW1yykpV` | native, linear; total 100000, claimed 0; cancelable no, transferable no. Created with cancelable = false | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17840 | 2026-12-15 02:44:25 |
| `native-linear-transferred-claimed.hex` | `3XS39mDRwosP4B4nUhx6mfvppiBVc74ZokAnzLGccmoa` | native, linear; total 200000, claimed 126990; cancelable yes, transferable yes. Transferred to a new beneficiary, who then claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17840 | 2026-12-15 02:44:27 |
| `token-linear-untouched.hex` | `2puxKXgMB53ZpQ75e6unEBCe2mWA8RTGkcmb5httU4pj` | token F21heg…, linear; total 1, claimed 0; cancelable yes, transferable no. From the token batch of 60 (block 16191) | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 357 | 17840 | 2026-12-15 02:44:29 |
| `token-linear-partly-claimed-transferred.hex` | `FuMt4fbW7wFzqGZBKvsL72WT6DgGH7udkk91j6VHVt7Y` | token F21heg…, linear; total 360, claimed 161; cancelable yes, transferable yes. Transferred to a new beneficiary, who then claimed part | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 357 | 17840 | 2026-12-15 02:44:32 |
| `token-linear-fully-claimed.hex` | `FvnRT6U8hfpHrtVHwq4966kxgXyZMzZQWTR4VZjeF5c7` | token F21heg…, linear; total 1000, claimed 1000; cancelable yes, transferable no. Public claim | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 357 | 17840 | 2026-12-15 02:44:34 |
| `token-linear-fully-claimed-private.hex` | `7jdKh5kBfZFU3Ry4A1D3KkFmBaxw6dsJ1SX1Pd9Qajr5` | token F21heg…, linear; total 500, claimed 500; cancelable yes, transferable no. Claimed in one private claim | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 357 | 17840 | 2026-12-15 02:44:36 |
| `token-linear-cancelled-then-claimed.hex` | `9HVNt1zShUwxMutJArTowr2d9Z1NLrfJmsjLD9v9g62q` | token F21heg…, linear; total 3600, claimed 2645; cancelable yes, transferable no; cancelled, vested at cancellation 2645. Claimed, cancelled, then the vested rest claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 381 | 17840 | 2026-12-15 02:44:39 |
| `token-linear-cancelled-by-authority.hex` | `2QEtjdy3CgKXzJfTQPL2YTN3FGnrG6w5QvzNPSFGjKmR` | token F21heg…, linear; total 360, claimed 0; cancelable yes, transferable no; cancelled, vested at cancellation 104. Cancel authority is not the creator; cancelled by it; nothing claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 381 | 17840 | 2026-12-15 02:44:41 |
| `token-cliff-made-irrevocable-partly-claimed.hex` | `8eAB7nfJqRvMC4uRJzE28CZiyRUsWzpAfgwscST1EKeU` | token F21heg…, cliff + linear; total 2400, claimed 239; cancelable no, transferable no. Made irrevocable (block 17243), partly claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 365 | 17840 | 2026-12-15 02:44:43 |
| `token-milestone-signalled-claimed.hex` | `FRUkzrzFCabsEaLHkHLa7qXf2t2SopDGRJMf83pb2nJZ` | token F21heg…, milestone 3 tranches, signalled bitmap ['0x1']; total 300, claimed 100; cancelable yes, transferable no. Tranche 0 signalled and claimed, tranches 1-2 not signalled | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 401 | 17840 | 2026-12-15 02:44:45 |
| `token-milestone-signalled-unclaimed.hex` | `EHFFXUkYxFjd4d6x6nE8JNoEGdkKJzWtGF9Qt3JL4aAV` | token F21heg…, milestone 2 tranches, signalled bitmap ['0x1']; total 200, claimed 0; cancelable yes, transferable no. Milestone authority is not the creator; tranche 0 signalled, not claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 385 | 17840 | 2026-12-15 02:44:47 |
| `names-native-linear-untouched.hex` | `7VZTQDfAWrEA1FY2oQ3s1bDKQfufGnd3KmuwsrvBEDaM` | native, linear; total 2, claimed 0; cancelable yes, transferable no; beneficiary = creator. Random 32-byte nonce, the form the Names Wallet path writes | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17850 | 2026-12-15 02:54:47 |
| `names-native-linear-fully-claimed.hex` | `8Nxrr7o3rTa3BDpi6ZzMC8XEGZqcNASEuXiC78steAun` | native, linear; total 1000000, claimed 1000000; cancelable yes, transferable no. Random 32-byte nonce, the form the Names Wallet path writes | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 293 | 17850 | 2026-12-15 02:54:49 |
| `names-native-linear-cancelled-unclaimed-a.hex` | `9m37bsAE4AjbzvigX3ycumEmt3Rf8VpbN2BGwQVMKnuM` | native, linear; total 100000, claimed 0; cancelable yes, transferable no; cancelled, vested at cancellation 0. Random 32-byte nonce, the form the Names Wallet path writes; cancelled, nothing claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 317 | 17850 | 2026-12-15 02:54:51 |
| `names-native-linear-cancelled-unclaimed-b.hex` | `9a5rnavCF2oWcZcZhxWRC3kND9jtxGeg6quy2wrJLoKh` | native, linear; total 2, claimed 0; cancelable yes, transferable no; cancelled, vested at cancellation 0; beneficiary = creator. Random 32-byte nonce, the form the Names Wallet path writes; cancelled, nothing claimed | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 317 | 17850 | 2026-12-15 02:54:53 |
| `names-token-linear-untouched.hex` | `34nrrMPERWuB42Nq4t7XRS9qBASJZsyfhoM8aPZGR73n` | token HmECYn…, linear; total 1500000000000000000, claimed 0; cancelable yes, transferable no. Random 32-byte nonce, the form the Names Wallet path writes | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 357 | 17850 | 2026-12-15 02:54:56 |
| `names-token-linear-fully-claimed-a.hex` | `CRvaEmHSXgAj8HELaX8soo1awLdfBZpYnTu9ihnq43xv` | token HmECYn…, linear; total 100000000000000000000, claimed 100000000000000000000; cancelable yes, transferable no. Random 32-byte nonce, the form the Names Wallet path writes | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 357 | 17850 | 2026-12-15 02:54:58 |
| `names-token-linear-fully-claimed-b.hex` | `AEpMQ3KTag6SDRn5rVsWeeq2Wd3Wgd9aiFD9G1JkN7Rs` | token HmECYn…, linear; total 250000000000000000, claimed 250000000000000000; cancelable yes, transferable no. Random 32-byte nonce, the form the Names Wallet path writes | `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | 357 | 17850 | 2026-12-15 02:55:00 |

## Escrow state on the same accounts

Not part of the `.hex` files. Read with `getAccount` at block 17848 to 17848. A native schedule's escrow is the account's native balance (key `11111111111111111111111111111111`, a little-endian u128); a token schedule's escrow is a holding of the token program on the same account. Accounts not listed (the config and some schedules with nothing left to pay out) had only the Vest entry.

| File | Other program on the account | Its state (hex) | Length |
|---|---|---|---:|
| `native-linear-untouched-a.hex` | `11111111111111111111111111111111` | `64000000000000000000000000000000` | 16 |
| `native-linear-untouched-b.hex` | `11111111111111111111111111111111` | `64000000000000000000000000000000` | 16 |
| `native-linear-partly-claimed-a.hex` | `11111111111111111111111111111111` | `ec010400000000000000000000000000` | 16 |
| `native-linear-partly-claimed-b.hex` | `11111111111111111111111111111111` | `84650200000000000000000000000000` | 16 |
| `native-linear-cancelled-unclaimed.hex` | `11111111111111111111111111111111` | `9b030000000000000000000000000000` | 16 |
| `native-linear-cancelled-unclaimed-app.hex` | `11111111111111111111111111111111` | `29000000000000000000000000000000` | 16 |
| `native-linear-cancelled-by-authority.hex` | `11111111111111111111111111111111` | `2ab00200000000000000000000000000` | 16 |
| `native-linear-transferable-cancelled.hex` | `11111111111111111111111111111111` | `0d000000000000000000000000000000` | 16 |
| `native-milestone-signalled-claimed-irrevocable.hex` | `11111111111111111111111111111111` | `400d0300000000000000000000000000` | 16 |
| `native-milestone-unsignalled.hex` | `11111111111111111111111111111111` | `a0860100000000000000000000000000` | 16 |
| `native-milestone-signalled-unclaimed.hex` | `11111111111111111111111111111111` | `400d0300000000000000000000000000` | 16 |
| `native-milestone-made-irrevocable.hex` | `11111111111111111111111111111111` | `e0930400000000000000000000000000` | 16 |
| `native-linear-created-not-cancelable.hex` | `11111111111111111111111111111111` | `a0860100000000000000000000000000` | 16 |
| `native-linear-transferred-claimed.hex` | `11111111111111111111111111111111` | `321d0100000000000000000000000000` | 16 |
| `token-linear-untouched.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01d045fd806efcdc24a7be64808bb3432e44a8b8ea0f4782e615818d66a71d260101000000000000000000000000000000` | 49 |
| `token-linear-partly-claimed-transferred.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01d045fd806efcdc24a7be64808bb3432e44a8b8ea0f4782e615818d66a71d2601c7000000000000000000000000000000` | 49 |
| `token-linear-fully-claimed.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01d045fd806efcdc24a7be64808bb3432e44a8b8ea0f4782e615818d66a71d260100000000000000000000000000000000` | 49 |
| `token-linear-fully-claimed-private.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01d045fd806efcdc24a7be64808bb3432e44a8b8ea0f4782e615818d66a71d260100000000000000000000000000000000` | 49 |
| `token-linear-cancelled-then-claimed.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01d045fd806efcdc24a7be64808bb3432e44a8b8ea0f4782e615818d66a71d260100000000000000000000000000000000` | 49 |
| `token-linear-cancelled-by-authority.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01d045fd806efcdc24a7be64808bb3432e44a8b8ea0f4782e615818d66a71d260168000000000000000000000000000000` | 49 |
| `token-cliff-made-irrevocable-partly-claimed.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01d045fd806efcdc24a7be64808bb3432e44a8b8ea0f4782e615818d66a71d260171080000000000000000000000000000` | 49 |
| `token-milestone-signalled-claimed.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01d045fd806efcdc24a7be64808bb3432e44a8b8ea0f4782e615818d66a71d2601c8000000000000000000000000000000` | 49 |
| `token-milestone-signalled-unclaimed.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01d045fd806efcdc24a7be64808bb3432e44a8b8ea0f4782e615818d66a71d2601c8000000000000000000000000000000` | 49 |
| `names-native-linear-untouched.hex` | `11111111111111111111111111111111` | `02000000000000000000000000000000` | 16 |
| `names-token-linear-untouched.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01044b4d1cae0af8fc3ab2adf709be6159f40e01bd2ebb04ffd6befb509fc537a80000167b0d12d1140000000000000000` | 49 |
| `names-token-linear-fully-claimed-a.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01044b4d1cae0af8fc3ab2adf709be6159f40e01bd2ebb04ffd6befb509fc537a800000000000000000000000000000000` | 49 |
| `names-token-linear-fully-claimed-b.hex` | `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y` | `01044b4d1cae0af8fc3ab2adf709be6159f40e01bd2ebb04ffd6befb509fc537a800000000000000000000000000000000` | 49 |

## Layout the bytes were checked against

Borsh, as defined by the deployed version's source: `ScheduleState` and `ConfigState` in `program/src/lib.rs`, `Schedule`, `ScheduleKind` and `CancelRecord` in `core/src/types.rs`.

```
ConfigState   = tag u8 (0xc0) | version u8 (1) | token_program [32]                       = 34 bytes
ScheduleState = version u8 (1) | nonce [32] | asset | schedule Option<Schedule> | float u128 | per_claim u128 | pending Option<Pending>
asset         = 0x00 (native)  or  0x01 | token program [32] | token definition [32]
Schedule      = creator [32] | beneficiary [32] | token [32] | total u128 | claimed u128 | kind
                | cancelable bool | transferable bool | cancel_authority [32] | milestone_authority [32]
                | signalled Vec<u64> | cancelled Option<{at u64, vested_at_cancel u128}> | last_time u64 | version u8 (1)
kind          = 0x00 start u64, cliff u64, end u64 (cliff + linear)  |  0x01 start u64, end u64 (linear)  |  0x02 tranches Vec<u128> (milestone)
```

Lengths that follow from it: native linear 293; native cliff + linear 301; native milestone with n tranches 281 + 16n + 8 per bitmap word (n=2: 321, n=3: 337); a token schedule is 64 bytes longer; a cancelled schedule is 24 bytes longer.

Checks made on every file: it decodes under this layout with no bytes left over; its length equals the length computed from the decoded fields; the first byte is `01` for every schedule and `c0` for the config; the inner `Schedule.version` is 1; `schedule` is present; `pending` is empty; `float` and `per_claim` are 0.

The same checks passed for all 337 schedule accounts found on this program. They were found by reading every block from 1 to 17848 (`getBlockRange`; the program id first appears in block 12610), taking each 32-byte value stored next to the program id, and reading it with the request above. An account the search missed would not be counted.

"Made irrevocable" and "created with cancelable = false" are the same bytes (`cancelable` = 0); which one a file is comes from the transaction history, as does "transferred" (the bytes hold only the current beneficiary).

Nonces come in two forms. 324 schedules have 16 ASCII hex characters, 8 zero bytes, then the schedule number as a little-endian u64 (CLI, SDK and wallet-folder creates). 13 schedules, all created in blocks 12805 to 14450, have 32 random bytes (the form the Names Wallet path writes); the `names-*` files are 7 of them. Four schedules use a second token definition, `HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb`, with totals up to 10^20; the other 113 token schedules use `F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk`.

## Cases that do not exist on chain

- A schedule with a fee float (`float` or `per_claim` not 0, a sponsored token create): none of the 337.
- A native cliff + linear schedule that is not cancelled: none (both that exist are in this folder).
- A schedule cancelled with part of its vested amount still unclaimed after a first claim: none. Cancelled schedules have either claimed 0 or claimed everything vested.
- A milestone schedule with more than one bitmap word or more than one tranche signalled: none.
