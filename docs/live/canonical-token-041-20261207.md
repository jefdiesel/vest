# Canonical token restriction, live on the official LEZ v0.4.1 testnet (2026-12-07, RFP-017 milestone 3)

Vest 0.9.0 now runs on `https://testnet.lez.logos.co`. Its program only accepts token schedules from the network's canonical token program. Which program that is gets recorded once, on chain, and can never be changed: there is no admin key. The program was updated in place, keeping the same program id, so existing schedules carried over. The design is in [`docs/CANONICAL-TOKEN-DESIGN.md`](../CANONICAL-TOKEN-DESIGN.md), option (b).

| | |
|---|---|
| Program | `H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` (same id as before) |
| New image | `1335ec31e2d9cfea39dedfd6a97444cc72bd6aa020d88b99c7c06a652ab553f0` (was `2358eeff…9a44`) |
| ELF sha256 | `821cd33a79a22c3b37b196eb71d0668b7007e1781bce3b92054c631b24e07c17` |
| Built from | commit `657e2f3`, reproducible Docker build: two runners, same bytes ([run 47921398803](https://github.com/jefdiesel/vest/actions/runs/47921398803)) |
| Config account | `DXRt3cg6WVk6yf9ngVWhSmPPdG8DQ6QTS6LRfGPppFG3` |
| Canonical token program | `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD` |

## What was sent

| Step | Transaction | Block | Result |
|---|---|---|---|
| Fund the program account (it pays InitConfig's fee) | `5a911542…50c1` | 8949 | 2,000,000 LEZ |
| Program update: 4 new segments, then the header | `8696b45e…88c2`, `a5923d13…95a3`, `179b2568…b31d`, `a411f15d…676d`, `6f374ab7…2960` | 9004–9009 | header reads image `1335ec31…` |
| `init-config --token-program DtFUN7…` | `4620fa8f6886039109aae4694867d18956336b34e15f7e36e005df6517c3ec23` | 9010 | `status: initialized`, token program `DtFUN7…` |
| `init-config` again | refused in simulation, not sent | – | `vesting: config already initialized`; no fee paid |
| Public claim of token schedule 5 (created before the update) | `4efec59fc6e2c698a4bc3317ac938e2caee5835d0c0147adf3497a983da41370` | 9012 | 101,103,000 VESTTEST paid; total claimed 300,000,000 |
| New token schedule after the config | `dfd6d0fe305843bdc4872263a309599ade2dc4ef78c29246d7453c22cf46d83f` | 9013 | schedule 6, 1,000,000 VESTTEST |

After the update, `vesting list` shows the existing token schedules as `token program: DtFUN7… (canonical)`.

## What is tested before going live

- The local LEZ v0.4.1 e2e passes 54 of 54 steps, including:
  - `create-token-before-config`: refused while no config exists;
  - `init-config-unfunded`: refused, with the funding command;
  - `init-config-non-header`: refused by the program, because only the program's own key may set it;
  - `init-config` and a refused `init-config-again`;
  - a token schedule from a second, rogue token program: refused.
- 194 Rust unit tests pass, including the program's config and token-program checks.
- 296 JavaScript tests pass, including the app's refusal line: "Vest only accepts tokens made with the network's token program."

## A thing to know

On LEZ v0.4.1, a public transaction's fee is paid by its signer. InitConfig is signed by the program's own account, so that account has to hold some LEZ first (the fee reserve seen was 412,520). `init-config` checks this and prints the exact send command if the account holds too little. The deploy kit and `deploy/RUNBOOK.md` fund the program account with 1M LEZ before this step.
