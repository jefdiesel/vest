# Vest 0.11.4 (app): fees said before you pay them, a form that stays still, a calendar that fits

App-only release (`vesting_ui` 0.11.4). The core module (`vesting` 0.10.2, requirement `>=0.10.1`)
and on-chain program are unchanged. The changes come from a test by four testers.

## What changes

1. **A claim that costs more than it pays says so**
   - Check claim said "Fee check: ok" when the network fee was far above the amount. It now says in red
     what you would pay and what you would get, and whether more will unlock. You can still claim.
   - A private claim no longer suggests claiming publicly when that would cost more than the claim too.

2. **Paying out says what creating costs**
   - For LEZ schedules, the form shows about what the network fee is, above Create.
   - It warns when claiming costs the receiver more than you are giving, and when the paying account
     can't cover the amount and the fee. Create is never blocked by this.

3. **The Paying out form stays still.** It dropped by 31 pixels for a few seconds at every refresh, so
   clicks missed.

4. **The date picker fits narrow windows.** At 390 pixels wide, Sunday and the next-month arrow were cut off.

5. Settings no longer names a "Receiving" tab, which doesn't exist.

## Known limits

- The create fee is a past measurement on the LEZ testnet (about 734,968 LEZ; Names Wallet quoted 703,976
  on 2026-12-24). Names Wallet shows its own estimate before you approve. On other networks there is no figure.
- Token schedules show a plain note about the fee, with no comparison.
- Names Wallet's approval sheet doesn't show a schedule's dates.
- Not tested in this version: a real create or claim (requests were opened and rejected), and the app on Linux.
