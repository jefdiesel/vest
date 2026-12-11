# Vest 0.10.5 (app): Names Wallet ticks the account that signs

In the 2026-12-10 tests, a claim's sheet in Names Wallet opened on the main account. Its trial run failed in red ("Only the current beneficiary may claim") until the person picked the beneficiary account. Vest now tells Names Wallet which account has to sign, and Names Wallet 0.22 ticks it. The person still chooses. This release includes 0.10.4.

## New
- **Vest says which account signs (`prefer`).** Each public call Vest asks Names Wallet to sign carries `{"prefer": "Public/<id>"}`:
  - a claim: the beneficiary, the account shown as "fee paid from";
  - a token holding set-up before a claim: the account that receives the claim, which owns the holding;
  - a cancel: the cancel authority; making a schedule permanent: the cancel authority or creator;
  - a new schedule: the creator account the person chose;
  - a milestone unlock: the milestone authority; a transfer: the beneficiary.
- The account is the one the `vesting` module already chose (`caller` on the built call; `to` for a holding set-up), so the module is unchanged (still 0.9.2).
- Only a public account written `Public/<base58>` (32 bytes) is passed. Names refuses a call whose `prefer` is private or malformed, so anything else is left out and the person picks, as before. Private claims (`proposePrivateCall`) are unchanged.

## Names Wallet SDK
- `miniapp/qml/NamesWalletSDK.mjs` is Names' copy from `names-swap-tokens` `d7ee6977`. It differs from Vest's 0.10.4 copy only in `proposeCall`, which takes `options.prefer`. With Names Wallet 0.22 (`call_prefer` in `get_config().features`) it calls `propose_call_with`; with an older wallet it calls `propose_call`, as before. `NamesWallet.qml` is unchanged (Names' copy differs only in how a comment is wrapped).
- `sdk/qml/VestSDK.mjs` 1.1.0 passes the built call's `caller` the same way (`callOptions`).

## Tests
- `miniapp/logic.test.mjs`: 392 pass (385 before). `callOptions` passes a public account and leaves out private, hex, short and empty ones; through the SDK, `propose_call_with` with `call_prefer` and `propose_call` without it; the three `proposeCall` calls in `Main.qml` each name their signer.
- `sdk/qml/VestSDK.test.mjs`: 22 pass (18 before).
