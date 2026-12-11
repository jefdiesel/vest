# Vest: two deployments

Branch `vest-two-deploy`, from f54e459. Not pushed. Not compiled here: no cargo or nix was run on
the laptop. Only the two `node` test files were run.

New schedules go to Vest `Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE` (floor 12604) on Logos's
token program `FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y`. The first deployment,
`H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN` (floor 2690), on `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD`,
stays readable: its schedules can be listed, claimed and cancelled, and no new schedule is made there.

## Commits

| Commit | What it changes |
|---|---|
| c4481f6 | Profiles. `networks/lez-testnet.json` and `miniapp/module/core/network/lez-testnet.json` are identical (checked with `cmp`): `programs.vesting = {Ag79c…, floor_block 12604}`, and `vesting_legacy` is kept. `web/viewer/network.json` sets `programs.vesting` to Ag79c and `programs.token` to FWX7CE, and adds `programs.vesting_legacy` with a `label` ("Earlier Vest (VESTTEST)"). The tests that pinned the old default are updated: the SDK default-profile test, the module `network.rs` built-in test, the `tests.rs` settings test and the viewer profile test. |
| 1169a5a | SDK. Parses `programs.vesting_legacy` into `NetworkProfile.vesting_legacy`, and resolves the token program per Vest program. |
| 15b07aa | CLI. `--program H4BEP7…` reads, claims and cancels with DtFUN7. `create` and `create-batch` on it are refused with a plain sentence that names Ag79c. With no `--program` the CLI uses the new program, also on the official RPC without `--profile`. |
| f6f71f8 | Vest module (`miniapp/module/core`). `list`, `discover`, `incoming` and `import_schedule` cover both deployments. Every by-id call reaches the schedule's own program and token program. Create goes to the new program only. |
| 8e561b6 | Vest app (`miniapp/qml`). Schedules from both deployments are in one list, and the earlier one's are marked "Earlier Vest (VESTTEST)". Claim, cancel and the other changes send the schedule's own id. A built call whose `program` is not the row's is refused, and nothing is sent. No new colours. |
| d7a00af | Web viewer. A schedule is looked up in both deployments, each checked against its own token program. A schedule found in the earlier deployment is marked. |
| 0031fcd | `miniapp/README.md`: a section on the two deployments. |
| 328843c | `miniapp/tools/render.py`: two render scenarios, `two-deployments` and `two-deployments-detail`, for the Mini. |

## How it works

- **Profile shape.** `programs.vesting_legacy` is `[{id, floor_block, token}]`. An entry that
  repeats `programs.vesting` is dropped.
- **SDK** (`sdk/src/network.rs`).
  - A legacy program resolves to its entry's `token`. The new program, no program, or an
    unlisted program resolves to `programs.token`.
  - On the official RPC without a profile, the built-in profile's legacy list still applies, so
    `--network <official> --program H4BEP7` gets DtFUN7.
- **Module ids.** An earlier deployment's schedule has id `1_000_000_000 × (its place in
  vesting_legacy, from 1) + its own id map's id` (`EARLIER_ID_BASE`). Ids stay JSON numbers below
  2^53.
  - Every by-id method (15 of them) is a wrapper: `self.routed(id, |m, id| m.<name>_here(…))`.
    Ids below the base run exactly as before.
  - For an id at or above the base, the earlier deployment's own client and `Network` stand in for
    the module's while the call runs (`on_earlier`).
  - `rust-lib` and the trait are unchanged, so no `.lidl` change is needed.
- **Earlier deployments and their files.**
  - An earlier deployment uses its existing id map (the path hash is zone, chain and program, as
    before). Schedules an existing install already imported under H4BEP7 therefore show up at once.
  - Discover state: `vesting-discover.json` stays the current program's file. An earlier
    deployment uses `vesting-discover-<program base58>.json`.
  - On the first `discover`, an old `vesting-discover.json` that belongs to H4BEP7 is copied to
    H4BEP7's file, so its progress, imports and announcements carry over. The new program then
    starts from block 12604.
- **One discover call.**
  - Chain id, zone id and tip are read once per call.
  - When an earlier deployment exists, the current scan gets 2/3 of the time budget and the
    earlier one gets the rest. Its blocks are read again for the earlier program, starting at its
    own floor.
  - The answer's `from_block`, `to_block` and `floor` belong to the current scan. `done` covers
    all scans, `known`, `pending` and `incoming` are sums, and `earlier: [...]` gives each earlier
    scan's progress.
- **JSON test ledger** (no `lez`, signer "wallet"). It has one deployment and never opens an
  earlier one.

## Rust files and functions to compile

Build both cfg arms of the module: `cargo test -p vesting-module-core` (without `lez`; the tests
are compiled only there) and `cargo build -p vesting-module-core --features lez`. Also run:

- `cargo test -p vesting-sdk --features names` (`network.rs` is behind `names`)
- `cargo test -p vesting-cli`, and `cargo build -p vesting-cli --features lez`
- the module's `rust-lib` and the nix packages as usual

Files and functions:

- `sdk/src/network.rs`
  - `NetworkProfile.vesting_legacy`, new `LegacyVesting`, `NetworkProfile::{legacy, is_legacy, token_for}`
  - new `parse_legacy`, and `parse_profile` changed
  - `resolve_token_program` now delegates to the new `resolve_token_program_for(…, program)`
  - tests: `default_profile_lists_the_first_deployment_as_legacy`, `vesting_legacy_parses_and_refuses_bad_entries`, `token_program_is_resolved_per_vest_program`
- `cli/src/main.rs`
  - `resolve_token_program_for_cli` has a new `program` argument
  - new `same_rpc`, `deployments_profile`, `default_vesting_program`, `refuse_new_schedules_on_legacy`
  - `execute_with`: default program, the refusal, and the token program per program
  - the test `NetworkProfile` literal gains `vesting_legacy`
  - tests: `the_earlier_deployment_refuses_new_schedules_and_names_the_current_program`, `the_earlier_deployment_uses_its_own_token_program`, `with_no_program_the_default_is_the_new_deployment`
- `miniapp/module/core/src/network.rs`
  - `Network.{legacy, earlier_than}`, new `Legacy`, `Network::earlier`
  - new `legacy()`, and `parse` changed
  - tests: `the_built_in_profile_keeps_the_first_deployment_as_an_earlier_one`, `vesting_legacy_entries_and_refusals`
- `miniapp/module/core/src/discover.rs`: `earlier_state_file`, and `ScanState::{load_from, save_to}` (`load` and `save` delegate to them).
- `miniapp/module/core/src/lib.rs`
  - **New items.**
    - `EARLIER_ID_BASE`, `earlier_id`
    - `Module` fields `earlier` and `earlier_chain_client`, plus `set_earlier_chain_client`
    - `open_client` (taken out of `open`), `earlier_networks`, `earlier_of`, `on_earlier`, `refuse_create_on_earlier`, `routed`
    - `list_here`, `mark_deployment`
    - `adopt_earlier_scans`, `scan_deployment`, structs `ScanChain` and `DeploymentScan`
  - **Changed.** `effective_network`, `open`, `settings` (`network.earlier`, `network.earlier_than`), `configure`, `list`, `set_accounts`, `import_schedule`, `create`, `create_batch`, `create_call`, `discover` (its body moved into `scan_deployment`), `incoming`.
  - **Split into a routed wrapper plus `*_here`.** `pre_claim_summary`, `claim_public`, `claim_private`, `cancel`, `make_irrevocable`, `signal_milestone`, `transfer_beneficiary`, `claim_call`, `claim_call_to`, `private_claim_call`, `private_claim_check`, `cancel_call`, `irrevocable_call`, `signal_call`, `transfer_call`.
- `miniapp/module/core/src/tests.rs`: `two_deployments_module`, `an_earlier_deployment_is_listed_claimed_and_cancelled_with_its_own_program_and_token`, `settings_pointing_at_an_earlier_deployment_refuse_new_schedules`, `the_json_ledger_has_one_deployment_even_with_the_built_in_earlier_one`.
- `miniapp/module/core/src/tests_discover.rs`: `two_deployments_file`, `use_two_deployments`, `discover_reads_both_deployments_and_finds_the_earlier_one_s_schedules`, `the_first_deployment_s_scan_and_ids_carry_over_when_it_becomes_the_earlier_one`. These use the real H4BEP7 fixtures as the earlier program.

The existing module tests should be unaffected. Their network files have no `vesting_legacy`, so
`discover`, `list` and `open` make the same RPC calls in the same order (MockRpc answers each
method's calls in order). `names_module` overrides the RPC, which clears the legacy list.

## JS tests (run here)

- `node --test miniapp/logic.test.mjs`: **336 pass, 0 fail** (325 before; 11 new).
- `node --test web/viewer/test/logic.test.mjs`: **15 pass, 0 fail** (14 before; 1 new).
- `viewer.mjs` `run()` was also driven once in node, with a stubbed `fetch` and DOM (a throwaway
  script, not committed). Four cases:
  - an address only under H4BEP7: one card marked "Earlier Vest (VESTTEST)", in the status too
  - an address only under Ag79c: one card, "Current Vest"
  - an address under neither: "No schedule found…"
  - a creator + label with a schedule in both: two cards

## Unsure / for Jef

1. **"UI passes the schedule's program."** The program travels inside the schedule id (an earlier
   deployment's ids are 1,000,000,000 and up), not as an extra argument. The reasons are no change
   to the module's call signatures or the `.lidl`, unique ids in the list, and JSON numbers that
   QML keeps exact. The app also checks the built call's `program` against the row's `program`
   before it asks Names Wallet, and refuses on a mismatch. If you want an explicit program
   argument instead, it is a trait change in `rust-lib`.
2. **Transfer, make irrevocable and signal milestone** also work on earlier schedules (they change
   an existing schedule, they don't make one). Only create is refused there.
3. **The first `discover` after the update.** The new program is scanned from 12604 to the tip,
   with about 2/3 of each 10 s call. On a high tip that takes several minutes of the app's
   discover loop before `done`. Schedules already imported under H4BEP7 show at once.
4. **CLI.**
   - `--network https://testnet.lez.logos.co` with no `--profile` and no `--program` used to be an
     error. It now uses Ag79c.
   - `--lez-map` is one file for whatever `--program` is given. Schedules of the other program in
     it are skipped silently by `list`, so use a separate `--lez-map` per program.
   - `init-config` on H4BEP7 is not refused.
5. **Settings `program`.** If it names an earlier deployment, that deployment's token program (pinned)
   and floor apply, its rows come back `earlier: true`, and `create_call` is refused, naming the
   current program. Any other override drops the earlier list. The earlier-rows marking in this
   case has no test of its own.
6. **Not changed.**
   - `README.md`'s deployment table still names H4BEP7/DtFUN7 as "the" program.
   - `tools/indexer/query-vest-events.py` hard-codes H4BEP7.
   - `docs/`, `deploy/` and `lezreg/` history.
7. **QML render** was not run (no Qt here). `render.py two-deployments two-deployments-detail` on
   the Mini shows the mark.
8. **Not tested here.**
   - Only the Names Wallet signer is tested with two deployments. The wallet-folder signer (`lez`)
     opens a second `LezBackend` on the same wallet folder for the earlier program. That has no
     test.
   - The CLI tests cover the refusal and the token resolution only. An actual claim or cancel with
     `--program H4BEP7…` needs the `lez` build and a wallet.
9. **Mark wording.** An earlier native-LEZ schedule is marked "Earlier Vest", with no
   "(VESTTEST)", because it has no token name. The viewer uses its profile label,
   "Earlier Vest (VESTTEST)", for every earlier schedule.
10. **Version.** Nothing was bumped (module, app, metadata). Pick the numbers when you release.

## 0.10.1: fixes from the journey round (vt1)

Vest module 0.9.1 and app 0.10.1, which needs module >=0.9.1. Nothing was compiled or rendered
here.

| Commit | What it changes |
|---|---|
| 295704f | Module. `token_holdings` adds `earlier: [{program, token_program, holdings, error}]`, each earlier deployment's holdings under its own token program; a failed read is that entry's `error`. `check_token` names the earlier token program for one of its tokens (fields `earlier_token_program`, `token_program`, `name`, `definition`). No trait or `.lidl` change. |
| 1894324 | App, items 1–9. Holdings per schedule. "Earlier schedule N", with the mark on a line of its own. A claim answer is dropped when the selection moved. Settings name the earlier Vest, with short hints. The token check runs again and names the earlier program. Cancel is hidden when nothing is locked. "The LEZ is in your account". "Found N earlier schedules". The Next line counts down. |
| 039ece6 | `render.py`: `settings-earlier-390` and `settings-earlier-390-boxes`. The stand-in `settings` carries `network.earlier`. |
| c873bee | Versions and the version tests. |
| db7020c | App follow-ups. The countdown's anchor moves only when the chain's time changes. With Settings naming the earlier program, the top-level holdings are used. A card left for another schedule no longer hides Check claim. |

**Rust to compile:**
- `miniapp/module/core/src/lib.rs`: `token_holdings` (changed), new `holdings_here`, `check_token` (changed), new `earlier_token_refusal`.
- `miniapp/module/core/src/tests.rs`: `token_holdings_also_reads_each_earlier_deployment_s_own_token_program`, `check_token_names_the_earlier_token_program_for_an_earlier_token`.
- Run `cargo fmt`; the new code wasn't formatted.

**JS tests:** `miniapp/logic.test.mjs` 355 pass (336 before), `web/viewer/test/logic.test.mjs` 15 pass.

**Open points:**
- Item 8 is fixed in the app's wording only: the module still reports an adopted earlier schedule in `new`. The app now says "Found 12 earlier schedules from …" for those rows. The cause in `scan_deployment` was not traced.
- `token_holdings` now makes, for each earlier deployment, one config read plus one read per shared public account and per token definition, on every `readChain`.
- Settings name the earlier token (VESTTEST) only from an earlier token schedule in the list, since the profile has no name.
- "Make it permanent" is still offered on a fully unlocked schedule.
- While a claim of schedule A waits in Names, choosing schedule B shows neither A's card nor B's Check claim until A is chosen again.
- Result lines (cancel, transfer, permanent, milestone, wrong program) still say "Schedule N" for an earlier schedule. Only the rows and headings say "Earlier schedule N", and the cancel sheet says "in Earlier Vest (VESTTEST)".
- The cancel sheet needed no change for item 3: it is set at the press and drawn under its own row's id.
- The countdown adds at most 5 min of local time and stops at "in 1 s" until a read shows the unlock.

## 0.10.2: fixes from the 0.10.1 recheck (vt2)

App 0.10.2. The module is unchanged (0.9.1), so the dependency stays `>=0.9.1`. No Rust changed.
Nothing was compiled or rendered here.

| Commit | What it changes |
|---|---|
| 50c024e | Item 3. `dateText` gives the local date (it was the UTC date), like the form. This changes the Next line, "Cancelled on …", the Unvested rows' "until …" and the Network time row. `parseDate` and the web viewer's ISO times are unchanged. |
| 93d7524 | Item 4. A code of another kind of account says "That code isn't a Vest schedule (it's another kind of account). Check the code and paste it again." The raw decode error goes only to the console, not to the Detail row. |
| 414c2b5 | Item 6. "Make it permanent" is hidden when nothing is locked, using the same test as Cancel. One line says why, whichever button is hidden. An open sheet closes once a read shows nothing locked, `doGrave` refuses at the last step, and `askGrave` reads the chain before either sheet. |
| 469006d | Item 7. Once the current Vest is at the tip and an entry of discover's `earlier` list isn't done, the scan line says "Still looking for schedules on the chain… in the earlier Vest (block X of Y)". |
| 367a23d | Item 5. Every Copy link (Settings, detail, receipt, managed rows) changes to "… copied" itself, for example "Program copied". `copy()` no longer writes a line at the page's bottom. |
| 99bcf45 | Item 1. A send's result (claim, cancel, permanent, milestone, create, transfer: `Logic.resultKept`) stays across tab switches until another action or Close, a new link under the line. It shows in its own section, or at the page's end when that section isn't on screen; create was added to the page-end case. A destination or selection change that Vest makes by itself (`pickQuietly`) no longer drops the claim's line. |
| 4958d91 | Item 2. A timer reads the chain time (`now`) every 60 s while all of these hold: a schedule on screen still has a start, cliff or end ahead; Vest is connected; and it is visible (`root.visible`, application not hidden or suspended). It also reads once on becoming visible again. When a read passes such a moment, the schedules are read again. `readChain`'s own `now` goes through the same `readClock`. |
| cb3935a | App 0.10.2, version test. |
| 4197a0d | Item 1, narrowed. A red line about a press that sent nothing goes on a tab switch, as in 0.10.1 (for example "Choose which of your accounts pays."). A failed send is kept: `failedAction` is set. |

**JS tests:**
- `miniapp/logic.test.mjs`: 367 pass (355 before). It also passes under `TZ=UTC`, `America/New_York` and `Pacific/Kiritimati`.
- The item 3 test sets `process.env.TZ` while it runs. Node applies that at run time (checked on v24; CI uses v22). The CI command (`node --test` on all three files) gives 383 pass.
- `web/viewer/test/logic.test.mjs`: 15 pass.

**Open points:**
- Whether `root.visible` turns false when Basecamp shows another app, and what `Qt.application.state` reports for a minimised window, can't be checked here. If neither changes, the 60 s `now` read also runs while Vest is in the background, but only while something on screen is still unlocking.
- After an unlock, the Next line can stay at "in 1 s" for up to a minute, until the next 60 s read.
- A failed holding set-up (before a token claim) doesn't set `failedAction`, so its red line still goes on a tab switch.
- The root `README.md` still says "Vest app 0.10.1" (lines 22 and 279).
- A kept claim result shows at the page's end on another tab, or when the claimed schedule left Claimable (fully claimed). That end can be below the fold on a long page.
- Result lines still say "Schedule N" for an earlier schedule (from 0.10.1).
- QML not rendered. Worth a look on the Mini:
  - The item 1 flow itself, which no node test covers: claim, switch to Pay while it lands, come back, and check the line is in the claim card. Run it once with "Another of my accounts" as the destination.
  - The Close link and "… copied" links at 390 px, the scan card during the earlier Vest scan, and a managed row of a fully unlocked schedule (no buttons, one line).

## 0.10.3: token decimals and names (vt3)

Vest module 0.9.2 and app 0.10.3, which needs module >=0.9.2. Nothing was compiled or rendered
here.

TKNA (`HmECYn…`) has 18 decimals. Vest read every token amount as base units, so "100" made a
schedule of 100 base units and the app called it "100 Token A".

| Commit | What it changes |
|---|---|
| 41573e9 | Profiles. Top-level `tokens: [{symbol, name, definitionId, decimals}]`, Logos's AMM registry shape as Names Wallet 0.22 reads it, in `networks/lez-testnet.json`, its module copy (still identical) and `web/viewer/network.json`. TKNA, TKNB and COLLATERAL have 18 decimals. VESTTEST has 0, with `token_program` DtFUN7 to mark the earlier token program. |
| d9eb12f | Module. `display.rs` keeps the open network's token list, set next to the native decimals in `open` and `discover`. `amount_of_named` shows a listed token in whole tokens with its symbol ("100 TKNA"). Any other token shows as "N base units of <name>", or "N base units" when the name is unknown. Every `*_display` and every summary sent to Names goes through it: create, claim, holding set-up, cancel and the others, the private claim, and the "needs / holds" refusal. Schedule rows, `incoming` rows, holdings and `check_token` carry `symbol` and `decimals`. `token_name` is the listed symbol. |
| e771143 | App. Create asks "How much (TKNA)" and reads "1.5" with `toBase(text, decimals)`. More decimals than the token has are refused in plain words. The decimals come from the payer's holding, else from the typed address's `check_token`, and Create waits until that check has answered. `fromBase`, `tokenInfo`, `tokenUnit` and `tokenAmountOf` format token amounts, and `lezText` is now `fromBase` plus "LEZ". Small items: the beneficiary's own claim row says "needs a TKNA holding first"; "Set up: <acct> can now receive TKNA." shows above the claim card after a set-up lands; a claim that takes the rest says "Everything is claimed.". |
| 3d05b79 | Web viewer. `tokensOf(profile)`; `amountText` and `describeSchedule` show listed tokens in whole tokens, and other tokens in base units. The tokens are used only on the profile's own node. |
| 3c1f9a3 | Versions (app 0.10.3, module 0.9.2, dependency >=0.9.2), the JS tests, and README's "app 0.10.3". |
| 9c6373a | `render.py`: `tkna-detail-390` and `tkna-create-390`. |
| fc55243 | App. The "Set up:" line is cleared with its claim card (`onConfirmChanged`), so it never comes back on a later card of the same schedule. |

**Rust to compile** (`cargo test -p vesting-module-core`, `cargo build -p vesting-module-core --features lez`):
- `miniapp/module/core/src/display.rs`:
  - **New:** `Listed`, `TOKENS`, `set_tokens`, `listed`, `token_label`, `whole_tokens`, `amount_of_token`.
  - **Changed:** `amount_with_decimals` (uses `whole_tokens`) and `amount_of_named`. The unlisted wording is now "base units".
  - **New test:** `listed_tokens_show_whole_tokens_with_their_symbol`.
- `miniapp/module/core/src/network.rs`:
  - `Network.tokens` and new `tokens()`; `parse` sets it.
  - **New tests:** `the_built_in_profile_lists_the_testnet_tokens_with_their_decimals` and `token_entries_and_refusals`.
- `miniapp/module/core/src/lib.rs`:
  - `effective_network`: another RPC drops the list, and the official RPC gets the built-in one.
  - `open` and `discover` call `set_tokens`.
  - `token_name` returns the listed symbol first, with no read.
  - `check_token` and `holdings_here` gain `symbol` and `decimals`.
  - `create_call`'s `token_name` is the label.
- `miniapp/module/core/src/wire.rs`: `schedule_json_named` (`symbol`, `decimals`, `token_name` as the label).
- `miniapp/module/core/src/discover.rs`: `incoming_row_named`, same as `schedule_json_named`.
- **Test assertions changed** only for the unlisted wording, in `tests.rs` ("units" → "base units", "N Acme"/"N VESTTEST" → "N base units of Acme/VESTTEST" for the tests' made-up token ids): lines 1002, 1003, 1203, 1252, 1256, 1561–1564, 1577, 1663, 1690, 1691, 1761, 1871, 1997, 2444, 2449, 2884. Five more are in `display.rs`'s `formats_whole_lez_decimals_and_tokens`.
- Run `cargo fmt`. The new code wasn't formatted.

**JS tests:**
- `miniapp/logic.test.mjs`: 377 pass (367 before). It also passes under `TZ=UTC`, `America/New_York` and `Pacific/Kiritimati`.
- `web/viewer/test/logic.test.mjs`: 16 pass (15 before).
- All three files together: 411 pass.

**Open points:**
- The token list is module-wide (like the native decimals), so a cargo test that opens another network can replace it while another runs. For that reason the listed-token formatting is tested only through the pure `amount_of_token`, not through a module call. No module test shows a TKNA row or summary end to end.
- A typed token address that is listed but has no holding in the paying account gets its decimals from `check_token`. Until that answers, Create says "Vest is still checking the token."
- A token the profile doesn't list is shown in base units of its on-chain name, and its amounts are typed in base units (as before 0.10.3).
- Settings doesn't show the token list.
- "Set up: … can now receive TKNA." shows only when the set-up's request ends `done`. One that ends "sent, waiting for a block" says so, as before, and the later claim card has no "Set up:" line.
- "Everything is claimed." for a public claim is judged from the row at Check claim (nothing locked then). The private and the pending-poll paths judge it from the row when the claim lands.
- Tranche amounts are not shown anywhere in the app (only "Unlock milestone N"), so they needed no change.
- QML not rendered. On the Mini: `render.py … tkna-detail-390 tkna-create-390`, and a TKNA claim that needs a holding set-up, to see the "Set up:" line above the card.
