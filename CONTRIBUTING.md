# Contributing to careerbrew

Thank you for using careerbrew. Start with [`AGENTS.md`](AGENTS.md) for the
commands, the gate (`scripts/check.sh`), and the privacy rules
([`docs/privacy.md`](docs/privacy.md)). Every pull request runs that gate
on hosted runners, and a pull request merges when those checks are green
([`docs/ci.md`](docs/ci.md)). You do not need a full local gate.
To work on the move to Rust, read [`docs/rust-migration.md`](docs/rust-migration.md) first.

## Native open work report (#303)

Run `cargo run -p careerbrew-xtask --bin open-work` at the root to
list local changes, branches and open PRs. It fetches origin and leaves
branches intact. A likely match still appears for review. A matching
`archive/<branch>` tag hides a tip until the branch changes.

- **Hypothesis**: The Rust report will preserve unfinished branches and PRs while recognizing archived tips, patch-equivalent changes and likely landed work. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test open_work` on temporary Git histories and a fake GitHub CLI comparing exact output and status for uncommitted, archived, landed, reverted and unpushed changes plus open drafts.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/open-work.sh`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

## Report problems and ideas

**Fyodor, the author of careerbrew, is glad to get every report.** If something in
careerbrew did not work as expected, or could work better, please say so. A short
report from a real user is the most useful contribution there is, and it is
always welcome, even when you are not sure it is a bug.

### Your agent will offer to do it for you

If you use careerbrew with an AI coding agent (Claude Code, Codex, and others),
the agent is told to offer a report when careerbrew fails, surprises it, or could
clearly work better. This holds in every setup: a clone or a fork of this repo
(this repo's `AGENTS.md` says so), or careerbrew installed through agentbrew
(the always-loaded agent rules and the `report-upstream` skill say so).

The agent never posts anything on its own. It works in these steps:

1. It writes a short draft: what ran, what was expected, what happened, the
   version, and a suggested fix.
2. It runs `agentbrew report --title "<title>" --body-file <draft.md> --repo fyodoriv/careerbrew`.
   This posts nothing. It replaces private details with placeholders: your
   home folder path, your user name, email addresses, tokens and API keys,
   private keys, IP addresses, internal host names, and the private patterns
   of your local leak gate, if you have one. Then it re-scans the result and
   prints a checklist like this:

   ```
   Safety check (nothing has been posted):
     ✓ none found: tokens, API keys, and private keys
     ✓ 1 replaced with a placeholder: your home folder path
     ✓ none found: email addresses
     ✓ re-scan of the final text: nothing private left
   ```

3. It shows you the exact title and body, and any similar issue that already
   exists, and asks: "Post this issue to github.com/fyodoriv/careerbrew? It is public.
   (yes / edit / no)".
4. Only after your yes does it post (`agentbrew report ... --yes`). A refused
   or failed re-scan (`✗`) is never posted.
5. If the fix looks small, it asks a second question: "Want me to make a PR
   that fixes it?" Only after that second yes does it make the change, push the
   branch so the hosted checks run the tests, and open the PR with `agentbrew contribute`
   (it forks the repo for you).

A run with nobody at the keyboard only saves the draft
(`~/.local/state/agentbrew/reports/`) and names it in the run report.

### careerbrew-specific safety

- A report never includes anything from `private/` (your career, job, or work
  data), not even scrubbed. It describes the careerbrew command and its error
  only.
- If you cannot open issues on `fyodoriv/careerbrew`, the agent saves the
  draft and tells you where it is; send it to the author another way.

### Do it by hand

Open an issue at https://github.com/fyodoriv/careerbrew/issues/new with the same
content: what you ran, what you expected, what happened, and the version.
Please leave out secrets, tokens, and private paths.

### Turn the offers off

Run `agentbrew report --off`. Agents then stop offering reports on this
machine. `agentbrew report --on` turns them back on.

## Labels

### `work-blocker`

- **Meaning:** the issue was filed from the work Mac, and it stops `/work` there.
- **Who adds it:** the work Mac, when it files an issue that stops `/work`
  (`agentbrew report --label work-blocker`). The owner may add it too.
- **What it does:** the `/watch-issues` loop on the other Mac lists these issues
  before all other work, above P0. It does not wait for the `triaged` label.
- **Who removes it:** the worker, when the fix is on the default branch.

## Native repository checks (#303)

- **Hypothesis**: Rust can preserve the pre-commit ignored-source check and policy I/O diagnostics while needing no Python process. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test repository_checks` on temporary ignored and tracked Rust paths including wildcard, Unicode and control filenames, the actual policy library, comments, strings, planted I/O, dependencies and build scripts (compare exact stdout, stderr and status).
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/check-xtask-sources.py` and `scripts/policy-no-io.py`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

Run `cargo xtask check-xtask-sources` from the checkout root before
committing Rust changes. It suggests literal allowlist entries or asks
you to rename a file with non-printable characters.
`cargo xtask policy-no-io` checks policy library sources and dependencies.
The driver under `src/bin/` may read fixtures. The hook uses the Rust source checker on a match.
The gate runs the policy check directly.

### Retire the Python source guard (#303, #1236)

**Hypothesis.** Both pre-commit routes can reject ignored Rust sources
without Python. A clean index should need only Git. A violation should
produce the same diagnostics as the pinned Python guard.

**Measurement.** Record the clean and violating cases at
`f089346d4c2b3e044e4d1a4137a6fef2e1fa46d0`. Compare exit status and
both streams. Run the checks below and replay the source cases in UTC
and Asia/Tokyo with no Python on PATH and no virtual environment.

```sh
heavy-run cargo test --locked -p careerbrew-xtask --test repository_checks --test hook_checks --test portable_hooks
git ls-files '*.py' | wc -l
```

**Success.** One fewer tracked Python file. One fewer Rust suite starts
Python. Zero changed diagnostics, missed rejections or clean-path Cargo
builds. **Pivot.** Retain the Python guard for any mismatch, skipped
check, or failure that allows a commit through.

**Anchor.** [Original source guard](https://github.com/fyodoriv/careerbrew/blob/f089346d4c2b3e044e4d1a4137a6fef2e1fa46d0/scripts/check-xtask-sources.py) (2026).

To renew the source guard's two synthetic observations, run
`heavy-run env CB_RECORD_SOURCE_GUARD=1 cargo test --locked -p careerbrew-xtask --test repository_checks ignored_paths`.
Only the recorder loads the old script from the pinned commit. Replay
with `heavy-run scripts/replay-source-guard.sh` in a clean checkout.

## Portable hook checks (#303)

- **Hypothesis**: A Rust fixture can verify the same setup and pre-commit routes as the Python suite. Compare command sequences, exit codes and process cleanup for U01 through U08.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test portable_hooks` and `git ls-files '*.py' | wc -l`.
- **Success**: All 8 cases agree, with 0 missed refusals and 0 surviving process groups. Retire one Python test file (480 to 479 at 367ad734c).
- **Pivot**: Keep the Python checks if even 1 sequence, status or cleanup check differs.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Each case creates a temporary Git repository with its own hooks, home and
process sessions. Look under `.metrics/issue327-portable/retained/` for its
command journal and file comparisons. The Lefthook stub verifies dispatch
only. Keep the native hook qualification in `tests/safety/` separate.

## PM browser proof metadata (#303)

- **Hypothesis**: Rust can record and verify the browser proof for all seven modes while preserving the current refusal paths. Compare the JSON evidence and exit codes on synthetic runs.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test pm_proof`. Compare against `9a3c179bc` using generated tool files and server records. Normalize clock and process identifiers, temporary paths and the list of migrated sources. Count `git ls-files '*.py' | wc -l`.
- **Success**: 7 of 7 modes agree, all three portability checks pass and 0 planted defects are accepted. Retire two Python files (468 to 466).
- **Pivot**: Keep the Python path for 1 missed refusal, exit mismatch or unexplained evidence difference.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The PM browser runner builds `pm-proof` offline before isolating the tool
environment. Each invocation owns its launch header, startup records and
terminal report. The tool compares source hashes and matches server and
browser shutdown records. Playwright still owns the processes.
The unit fixture forbids child processes, so it checks the public part of
`tests/safety/issue373-sources.txt` in process. The browser proof also checks
the installed files. These hashes describe the observed checkout only.

## Live source-health fixture (#303)

- **Hypothesis**: Rust can keep each synthetic incident on the current local day while the browser observes real source expiry. Compare the incident timestamp and fixture day across all UTC hours, then verify readiness and cleanup.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --bin live-health-fixture --test live_health_fixture` and `git ls-files '*.py' | wc -l`. Hosted browser coverage uses `web/e2e/live-source-health.spec.ts`.
- **Success**: 24 of 24 hours land at noon with the original instant, the retained midnight case stays on the same day after seven minutes, and 0 roots or server processes remain after shutdown. Retire two Python files (465 to 463 at `520db407d`).
- **Pivot**: Keep Python for 1 boundary mismatch, incorrect readiness announcement, missing record or failed cleanup.
- **Anchor**: [PEP 615, Support for the IANA Time Zone Database in the Standard Library](https://peps.python.org/pep-0615/) (2020).

A story builds `live-health-fixture` before it starts Playwright (`browser_story`); a direct `npx playwright test` builds it offline from the repository root.
Each invocation owns a temporary client home, vault and application server.
The fixture calls the application CLI for initialization, settings and serving.
It stores an encrypted standup row from 61 minutes ago and writes two synthetic
incident files. It announces the port only after the server binds. The app
keeps its real clock so the browser can observe expiry without another write.

## CLI process checks (#303)

- **Hypothesis**: Rust can verify interruption and exit behavior on the real drill and watcher processes. Compare status, completed attempts, cycle completion and process priority with the Python contracts.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test synthetic_fixtures cli_sessions` and `git ls-files '*.py' | wc -l`.
- **Success**: All five drill inputs agree. At requested nice levels 3 and 20 the watcher finishes a cycle, runs at nice 10 or higher and never lowers its starting value. Use the platform ceiling and inherited priority when the host forbids a lower value. Zero leaked children. Retire two Python tests (463 to 461 at `c8371a4a0`).
- **Pivot**: Keep the affected Python test on one exit mismatch, lost or partial attempt, priority regression, timeout or unreaped child.
- **Anchor**: [The Open Group, POSIX getpriority](https://pubs.opengroup.org/onlinepubs/9799919799/functions/getpriority.html) (2024).

Each case owns its temporary home, encrypted records and child processes.
The interrupt test holds stdin open so the application can only stop on
the signal. The watcher test waits for one cycle before reading its nice
value and requesting shutdown. Both groups run against the existing
application in the checkout's virtual environment.
