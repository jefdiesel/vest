# How Vest versions treat existing schedules

A schedule's tokens belong to its beneficiary and its creator, never to the Vest team. No Vest release can move a
schedule: only the people named in it can act on it. This page says what each kind of upgrade does to schedules
that already exist.

## 1. The app, the SDK and the CLI

A new app, SDK or CLI version changes nothing on chain. It reads the same schedules. Every release keeps the list
of every Vest program ever deployed on a network and shows their schedules: the current program first, earlier
ones under "Earlier Vest". Claims, cancels and the other actions keep working on all of them.

## 2. The same program, updated in place (testnet)

On the testnet the Vest program is deployed updatable, so a fix can be loaded at the same program id.

- Existing schedules are not touched or copied. The new code must read every existing schedule record as it is.
- Rules for a program change: no field of the stored state is removed or reordered; existing instructions keep
  their selectors and layouts, so apps and integrations in the field keep working; new behaviour arrives as new
  instructions.
- Before an update is sent: a test loads schedule records written by the deployed version and claims, cancels
  and reads them under the new code; an independent review covers the change; the update runs on a private chain
  that was first populated by the old program.
- After the update: the live run and the events read-back are repeated, and the costs are re-measured.

## 3. A new program at a new address

Once a program is locked (immutable), a change means a new program id. This is the plan for mainnet, where the
program is locked before it holds real value.

- **Old schedules stay valid forever.** A locked program cannot be switched off or changed by anyone, us included.
  Its schedules keep vesting and can be claimed, cancelled (where the creator kept that right), signalled and
  transferred exactly as on the day they were created.
- **Vest shows both.** The app, the web viewer, the SDK and the CLI list the schedules of every earlier program
  beside the current one. A beneficiary never has to do anything because a newer program exists.
- **New schedules go to the newest program only.**
- **Moving a schedule is the creator's choice.** A creator who kept the right to cancel can cancel an old schedule
  (the vested part stays claimable by the beneficiary, the unvested part returns to the creator) and create the
  remainder on the new program with the same dates. A one-step "move to the current program" action that does
  both is planned; it is not built yet. A schedule made permanent cannot be moved and stays on its program until
  it has paid out.
- **Each deployment is listed** in the README with its program id, its token program, its image id and the date,
  and stays listed.

## What exists today

| Deployment (official LEZ v0.4.1 testnet) | Status |
|---|---|
| `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` | current; updatable; new schedules go here |
| the first deployment (`H4BEP7…`, test token) | earlier; claims and cancels only; shown as "Earlier Vest" |
