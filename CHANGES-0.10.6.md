# Vest 0.10.6 (app): progress after approval, clearer failures, wrapping schedule rows

Five small fixes in `vesting_ui` from the 2026-12-11 user-journey review. The `vesting` module stays at 0.9.3.

## Fixes
- **Progress updates after you approve in Names Wallet.** Creating, cancelling, making permanent, unlocking a milestone, or transferring a schedule now says "Names Wallet is sending …" and then "Sent; waiting for its block." (with "It usually lands in one to three minutes. Vest shows the result here.") instead of staying on "In Names Wallet, choose … and approve." until the block lands.
- **Failed sends no longer guess a fee shortfall.** When Names Wallet says it couldn't send a request, Vest points you to Names Wallet's notice and History and stops there instead of guessing that the paying account couldn't cover the amount plus fee.
- **"Nothing was sent." clears when you switch tabs.** Only an actual send result or a send failure stays across tabs; clicking "Don't claim" or declining/withdrawing/expiring a request no longer follows you to Unvested or under "Save network settings".
- **Schedule rows wrap cleanly at 700 and 1280 px.** Long schedule labels now wrap up to two lines instead of cutting off the kind, amount, and payer with an ellipsis, while keeping the right-hand amount column in place.
- **Removing a milestone no longer logs a QML error.** Removing a milestone row now runs on the root item and updates the row count last, avoiding `ReferenceError: root is not defined` after the row tears down.

## Tests
- `miniapp/logic.test.mjs`: 401 pass (`writeProgress`, `namesWrite` update handling, `sendFailedLine`, `resultKept`, `Choice` wrapping, `removeTranche`).
- `sdk/qml/VestSDK.test.mjs`: 22 pass.
- `web/viewer/test/logic.test.mjs`: 16 pass.
