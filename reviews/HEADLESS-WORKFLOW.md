# Headless Basecamp rounds: how we run them (dim factory, correct and continue)

For every headless test round and every fix job that follows one (Vest, Names Wallet, any Basecamp app).
The conductor session pastes or links this file in each brief. Started 2026-12-13.

Source of the idea: https://www.technologyreview.com/2026/12/11/1152208/why-dim-software-factories-are-the-way-forward/
(sponsored content by Sonar; builds on https://addyosmani.com/blog/software-factories/).
Jef's change to it, 2026-12-13: "dont hard stop, but instead correct job and continue or resume with new best practice".

## The loop

1. **Brief.** The conductor writes the job: what must work, what the worker may change, what it must not touch.
2. **Build.** The worker (Neon) writes the code and runs its own format, tests and checks.
3. **Check, out of the worker's reach.** The conductor reruns the tests on another machine, builds the packages
   on the Mini, and a separate tester drives the real app in a test copy against the real testnet.
4. **Correct and continue.** Every failed check becomes a line in the next brief and the work resumes from
   the last good commit. No waiting, no restart from zero.
5. **Record.** Brief, report, commit, test counts, transaction ids, screenshots.

## Rules

**People only at the points that matter.** Jef decides: what to build, anything fixed forever at deploy,
real-wallet funds, keys, breaking changes for other apps, and anything public (push, release, install on his
Basecamps, posts). Everything else runs without asking him.

**Correct and continue, never a hard stop.** A failure does not stop the round:
- A check fails -> write the finding and the new rule into the brief, resume from the last good commit.
- A tool or machine fails (drive not mounted, connection dropped, laptop asleep) -> carry on with what does
  not need it, list the commands still owed, and run them on another machine.
- One step of a live round is stuck -> record it, run the rest, come back to it.
- Only the "people" list above waits. For those, prepare both sides of the decision while waiting.

**Checks the worker cannot reach.**
- The worker that writes code never runs the round that judges it and never edits the live round script.
- Its tests are run again by the conductor on a different machine before any commit.
- The chain has the last word: balances and transactions read from the network, not the app's own report.
- A second model reviews only intent and wording; each of its findings is checked against the source before
  anyone acts on it (about half hold up).

**Plain pass or fail first.** Format, unit tests, Qt render, installed-code check (`refused=0 qml_errors=0`,
package hashes), on-chain balances, fees equal to the quote. Opinions come after these, not instead of them.

**A fix is done when the same live step passes.** Not when the code changed, not when unit tests pass. The
tester's next brief lists each earlier problem as "before -> now" and must report each one.

**Every correction becomes a standing rule.** Add it to the list below, so the next job starts with it and
the same mistake is caught by a check, not by a person.

## The tools (~/logos/factory)

- `status.sh loop` keeps `~/logos/factory/STATUS.md` current every minute: what waits on Jef, each job's
  stage, the worker, the last check, the Mini build, the last commits, the live rounds. Read it with
  `cat ~/logos/factory/STATUS.md`.
- `drive.sh <job> "<commit subject>"` takes a worker job from "building" to "packages ready for the live
  round": waits for the worker, runs `check.sh` on the check machine, sends failures back to the worker as a
  correction (2 tries), brings the code back, scans for secrets, commits locally, builds on the Mini. It
  never pushes, releases or installs.
- `current.env` names the project, worktree, machines and test lines. `WAITING-ON-JEF.md`,
  `LIVE-ROUNDS.md` and `NEEDS-CONDUCTOR.md` are the board's three lists.
- **Corrections while a worker builds:** every brief ends with "Before each numbered item and before you
  finish, read `neon-job/CORRECTIONS.md` again and follow any new line in it." The conductor (or Jef, through
  the conductor) appends dated lines there. Keep jobs to about 10–15 minutes of work so a correction never
  waits long.

## What a brief must contain

- The goal in one paragraph, and how the chain or app works where it matters (facts, not preferences).
- What passed already and must be left alone.
- Each finding: what was seen (exact text, timing), what it should do, how it will be tested.
- The commands the worker may run on that machine, and the folders it may read.
- The report file to write early and keep updated: what changed (file:line), tests, what was not done and why.

## What a tester's report must contain

- Per step: pass / fail / not done, the exact on-screen text, transaction ids, timings, screenshot paths.
- Every problem seen, most serious first; what could not be checked, said plainly.
- End state: what is still running, what files it left behind.

## Standing rules learned in rounds (add to this list)

- 2026-12-13 Workers run their own cargo build, test and format. A brief that bans them hides format and
  compile errors until late.
- 2026-12-13 A headless worker dies with no output if it tries one command that is not allowed. Name the
  allowed commands in the brief; no pipes; never run a built binary.
- 2026-12-13 If the laptop drive is not mounted, the worker keeps working and lists the cargo commands still
  owed; the conductor runs them on the MacBook Pro.
- 2026-12-13 Long jobs on a remote machine start with `nohup` (and `caffeinate`) so a dropped connection or a
  sleeping laptop cannot kill them. Keep the laptop awake during a round.
- 2026-12-13 Never report a cause without the record: read the log (sleep log, build log, chain) first.
- 2026-12-13 A test wallet that already holds a token cannot test "no account for this token". Pick the
  wallet for the case being tested, and say which case a run did not exercise.
- 2026-12-13 Screen pollers start after the wallet is open: a poller that reads all text can write a
  password field into a log. Passwords go from a file or an environment variable, never a command line.
- 2026-12-13 On this testnet a transaction can take 10+ minutes to be included and a CLI can report failure
  for one that landed. Check the chain before any resend; never send twice.
- 2026-12-13 A package build is offline: a new git dependency must be vendored and added to the module's own
  lock file before the Mini build.
- 2026-12-13 A test that scripts an exact sequence of network reads breaks when a read is removed. Update the
  script to the new order; do not put the read back.
- 2026-12-13 Stale docs are not evidence. Re-verify requirement claims against the code and a live run.
- 2026-12-13 (Names) Test the signed, merged release files, installed through Package Manager; never test unsigned
  per-platform files and publish others. Then test from the outside: from the package repository, a fresh install
  and an upgrade from the previous release (unsigned and signed). Steps: logos-names PUBLISHING.md.
- 2026-12-13 (Names) Package Manager reads its rows before the catalog loads: wait until the catalog lists the
  package before asking (an early ask says "not installed: skipped"). Scripts on the Mini:
  basecamp-041-upgrade/pm-install.mjs, repoinstall.sh, repotest.sh, repoup.sh.
- 2026-12-13 (Names) A check is about the screen, not a field: read the Assets row itself (a QML property can stay
  stale while the row is right, or the other way round). After every on-chain step, compare each row the step
  touched with the chain, including accounts the job moved money through on the way (a pool's token account).
- 2026-12-13 (Names) A step that can't be triggered (a send that lands inside the tool's wait, a shortfall case on
  a well-funded wallet) is written "not exercised", never "works".
- 2026-12-13 (Names) A guard is the real Basecamp's pid and the real tool's sha, recorded before and after; the
  tool lives at ~/.config/logos-names/bin/names-lez04 on the Mini.
