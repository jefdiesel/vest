# Vest 0.11.3 (app): failure feedback, read-only wording, and concise decimals

App-only release (`vesting_ui` 0.11.3). The core module (`vesting` 0.10.2, requirement `>=0.10.1`)
and on-chain program are unchanged.

## What changes

1. **Failed or cancelled claims in Names Wallet now show why in Vest**
   - Post-failure refreshes no longer wipe a red result line (`refresh(true)` keeps the error on
     screen until the person dismisses it with **Close** or starts another action).
   - Failed and refused Names Wallet requests show Names' own reason in red (trimmed cleanly to
     two lines, preserving `"Nothing was sent."` when Names includes it).
   - Cancelling or declining a request in Names Wallet shows a plain grey
     `"Cancelled in Names Wallet. Nothing was sent."` line.

2. **Read-only view (no signer connected) no longer implies other people's schedules are yours to claim**
   - Without a signer, the Claimable section heading reads **"Schedules on the network"** with the
     one-line note **"Connect Names Wallet to see the ones paying you."**
   - Row amounts read **`unlocked`** instead of **`to claim`**, rows have no radio circle or claim
     affordance, and the side-menu count badges are hidden.
   - With a signer connected, nothing changes.

3. **Concise token amounts with exact BigInt-free string arithmetic**
   - Human-facing amounts cap long fractional decimals (such as 18-decimal repeating linear vesting
     fractions like `3.274029166666666667 TKNA`) to at most `min(token decimals, 6)` fractional
     digits, floored with trailing zeros trimmed (e.g. `3.274029 TKNA`), while keeping whole units
     for LEZ and tokens without decimals and showing tiny positive amounts as `< 0.000001`.
   - Exact base-unit amounts remain intact in Technical details and on-chain payloads, using pure
     string/limb arithmetic with no floating point and no `BigInt` literals.
