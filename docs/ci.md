# Hosted checks (CI)

Every ready pull request and every push to `main` runs the gate on clean GitHub
runners ([`.github/workflows/ci.yml`](../.github/workflows/ci.yml)).
**The hosted checks are the merge gate.** A pull request merges when
they are green. Nobody waits for a full gate on their own machine.

PRs use Linux only. The required check is called `local-gate` for compatibility
with branch protection. GitHub Actions runs it. It requires public readiness
and the selected Linux parts. On a ready PR, `classify` reads the changed
paths first. Public readiness and both selected matrices can then run in
parallel. The summary fails if readiness fails, is cancelled or is skipped,
even when all selected parts pass.

After checkout, Linux gate jobs add the ports in [the test port list](../.github/test-ports.txt)
to `/proc/sys/net/ipv4/ip_local_reserved_ports` so outgoing connections skip them (#3432).
The log shows the value read back or a warning if the runner refuses the change.
The connector still waits up to 30 seconds for a busy port (#3396).

For a PR that only changes Markdown under `docs/` or the root README,
CONTRIBUTING, RECURRING or INSTALL Markdown files, readiness also runs the
documentation, source, story, leak, secret, task and merge checks. Both
matrices skip these PRs. The filter reads the entire NUL-separated diff
from the event base to the tested merge, including both sides of a rename.
A PR whose changed paths are all under `web/` runs `checks` on one machine
and both browser shares on another. A mixed or empty diff runs all nine
parts on five machines. Pushes to `main`, scheduled CI, manual
`part=all` dispatches, and macOS nightly retain full coverage. A missing decision
fails the required check.

**CI is Linux only; macOS coverage is the local gate and the nightly job.**
No job on a `pull_request`, `push` or `merge_group` trigger uses a macOS
runner (issue #880, owner decision 2026-12-13): the account has 5 macOS slots
for all its repos, a macOS minute counts 10 times, and on 2026-12-13 about 300
runs queued for hours behind them.
[`macos-nightly.yml`](../.github/workflows/macos-nightly.yml) runs the full
five-part macOS matrix at 07:23 UTC and
on demand. Its summary, `nightly (macos-15)`, is never a required check. It says
why it failed ([`scripts/nightly-verdict.sh`](../scripts/nightly-verdict.sh)):
`A part failed: <names>.`, or `No free Mac: <names> never started.` For a
change to macOS-specific behavior, run it on the branch before the merge:
`gh workflow run macos-nightly.yml --ref <branch>`.
`xtask/tests/gate_parts.rs` fails when a workflow with a `pull_request`,
`push` or `merge_group` trigger names a macOS runner anywhere: `runs-on`, a
matrix, the `with` inputs of a called workflow, or a remote reusable workflow.

**Stay inside the shared macOS slots.** GitHub Free runs at most 5 macOS jobs
at once for the whole account (GitHub Support, 2026-12-16; [job concurrency
limits](https://docs.github.com/en/actions/reference/limits#job-concurrency-limits-for-github-hosted-runners)).
agentbrew, dotfiles and careerbrew share them, and the owner pays for no
larger runners (issue #1030). So every workflow with a macOS job
(`macos-nightly.yml`) follows
three rules:

- A newer run of the same ref cancels the older one: the concurrency group is
  keyed by `github.ref` with `cancel-in-progress: true`. A release job never
  cancels halfway: `release-on-need.yml` queues (`cancel-in-progress: false`).
  A workflow that only dispatch starts may queue too: `release-program.yml`
  lets its running build finish, and only the newest run waits behind it.
- One run takes at most 2 of the 5 slots: the matrix sets `max-parallel: 2`.
- A scheduled macOS run starts in the repo's own UTC hour at an odd minute:
  agentbrew 05:xx, careerbrew 07:xx, dotfiles 09:xx.

`test_every_macos_workflow_stays_inside_its_share_of_the_slots` in
`xtask/tests/gate_parts.rs` checks all three. It also counts a job whose
runner comes from a matrix built at run time. The nightly with 2 slots takes
about 90 minutes instead of 75; it is never a required check. Every macOS
job left tests macOS behavior: the nightly is the hosted copy of the owner's
macOS gate, and the two measurement workflows record per-OS numbers.
A new PR push cancels the previous run for that PR number, and so does marking
a draft ready. Manual runs cannot cancel PR checks.

## Which event runs which jobs

All public repos of the account share 20 job slots, and one whole run costs
about 90 job minutes (issue #1399). So the whole gate runs only when a merge
can follow.

| Event | Jobs | Reports `local-gate` |
|---|---|---|
| Push to a **draft** pull request | `draft quick` only (`docs`, `leaks`, `format`, `lint`, `handover-ledger`, `unit-test-map`, `release-additions`, `rust-fmt`, `rust-inventory`, then [the suites its text names](#run-suites-in-the-draft-job), then clippy for the changed crates) | No |
| Pull request marked ready, or a push to a ready one | `classify`, then `readiness` alongside the selected parts | Yes |
| Push to `main`, tree already passed the whole gate | `gate marker` and the summary; the parts are skipped | Yes |
| Push to `main`, any other | `gate marker` and every part | Yes |
| Schedule (nightly), or `workflow_dispatch` with `part=all` | every part; the schedule adds the six `broken-inputs` jobs | Yes |
| `workflow_dispatch` with `part=batch` | validation and one shared test job for [several parts](#run-several-parts-together) | No |
| `workflow_dispatch` with one `part` | that part only (`e2e` means both shares, `native-cli` the replay and both shares, `native-cli-census` the settings census alone, `broken-inputs` its six jobs); `native-cli` is a [quick run](#quick-runs) unless `suites` says `all` or [names suites](#run-only-some-suites), and `e2e` takes [story names](#run-only-some-stories) | No |
| `workflow_dispatch` with `part=transport-repeat` | `scripts/transport-repeat.sh`: the transport tests 50 times (issue #1458); `macos-nightly.yml` runs it too, after its parts | No |
| `workflow_dispatch` with `part=record-steps` | [Record named suites on Linux](#record-step-answers-on-linux) | No |
| `workflow_dispatch` with `part=proof` | every story in one job, then the README proof report in the log ([`metrics.md`](metrics.md), "README proof"); no artifact | No |
| `workflow_dispatch` with `part=story-trace` | the named story files (`suites`: names, `all`, or `all i/n`) once plain and once under `strace`; the log lists targets with no inventory row and each Python start (`rust-migration.d/316.md`); no artifact | No |

### Run several parts together

```sh
gh workflow run ci.yml --ref <branch> -f part=batch -f parts="native checks native-cli" -f suites="step_rust28a step_rust20"
```

Choose two or three distinct names from that example. The dispatch job checks
the list before the test machine starts. Empty suites select the quick CLI set.
Name suites only with native-cli. Use a separate native-cli run for `suites=all`
so that replay keeps its own machine. A batch never reports `local-gate`.

### Replacing a manual run

Each manual run has its own concurrency group. The dispatch job can cancel
an older queued, waiting or running dispatch only when the same person
started both on the same non-default branch at different commits. The title includes the part, batch list,
suites and every switch. A different or truncated title prevents cancellation.
Runs on the default branch, tags and the same commit stay independent.
If cancellation fails, the job checks that the run finished in the meantime.
Only the dispatch job has Actions write access. It does no checkout.

### Cold setup story

`E2E_COLD=1 E2E_STORIES=us-01-setup scripts/e2e.sh` installs from a temporary
clone of the current commit. Commit changes first. Fast mode includes local edits.

### Stories without Python

The exercise stories keep direct interpreter calls blocked. Only the isolated
practice grader skips the story's own `python3` guard when searching PATH.
The hosted guard and the second pass's stand-in still apply.

The native build controls in `map_native_build` cover concurrent builders,
abandoned staging folders, failed renames and a failed startup after publication.
They also check the scanner with only GNU SHA-256 available (#3233).

#### Keep /work available during a rebuild (#3166)

- **Hypothesis** — Moving the installed executable aside sends a concurrent
  `work brief` to Python, which rejects it. Keep the last working executable
  at its normal path until the replacement passes its staging check.
- **Measurement** — Run `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites=map_native_build`.
  Call the installed launcher for `day start --update-only` and `work brief`
  from inside the build, then check a failed build and a successful retry.
- **Success** — Both commands reach the previous executable during compilation.
  Zero fallbacks. One failed build keeps it available and marked out of date.
  One successful retry switches to the new executable.
- **Pivot** — At one missed call, premature switch or false freshness result,
  inspect the launcher and publication lock before shipping.
- **Anchor** — [POSIX rename](https://pubs.opengroup.org/onlinepubs/9799919799/functions/rename.html)
  and the existing rollback checks in `map_native_build`.

#### Rebuild failures in the daily update (#3166)

- **Hypothesis** — A long, quoted checkout path can hide the retry command
  after the updater shortens the line. Give the command from the checkout
  root and distinguish an unusable installation from a working one.
- **Measurement** — Run `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites=map_native_build`.
  Check the daily update text and the program and key after an interruption
  and a source change.
- **Success** — One complete retry command after a Rust mismatch. Zero false
  claims that a broken program works. Both interrupted and superseded builds
  leave the prior program and key intact.
- **Pivot** — At one missing command, false claim or changed installation,
  trace the rendered detail and publication step before release.
- **Anchor** — `failure_output` and `RepairDetail::render_with_paths` in
  `crates/setup/src/preflight.rs` hide the home path and limit each line.

Run `shellcheck -ax --severity=warning scripts/build-native.sh` from the repository root (#3286).
The builder assigns variables that `scripts/publish-native.sh` reads.
Checking the helper alone loses those assignments.
The suite checks warnings and errors in both the builder and its sourced files.
Info notices vary by ShellCheck version. SC2015 describes an intentional failure path in the helper.
Either failed directory creation must call `unwritable`.

The build lock records its owner PID and treats a dead owner as stale.
No process listing is required. A waiting builder checks freshness under
the lock before moving any files. A rollback ignores further interrupts.
The builder reports the owner PID and lock path once and waits up to 30 minutes.
If it cannot create the lock and finds no owner, it stops after three attempts.
The scanner launcher builds for the Rust host even when Cargo defaults to a different target.

The nightly run, and a dispatch with `-f no_python=true`, run the stories a second time in each `e2e` job (#2246):

```sh
gh workflow run ci.yml --ref <branch> -f part=e2e -f no_python=true
```

- In that pass a stand-in takes the place of `python3` and `uv`: on PATH, in `.venv`, and over each interpreter in the runner's folders, so a full path is refused too.
- A story that tried to start Python, or that was handed over (listed or not), never counts, also when it drops the exit status.
- It is a report. It never fails the job (`continue-on-error`, 30 minutes of its own), and pushes and pull requests never start it.
- Each share prints `e2e: N of M story file(s) pass without Python`, in the log and in the job summary. Add the two shares.

#### Attribute blocked starts after the environment is cleared (#2246)

Each report worker holds its story's file open on descriptor 198 while the story runs.
The stand-in starts Bash with `-p` so caller startup files cannot run before it records the attempt.
It follows up to 32 parents and checks the descriptor against a hard link for the worker's process ID in this run.
Linux procfs can prove ownership even if a launcher closes its copy of the descriptor.
Without procfs, including on macOS, the stand-in must inherit the matching descriptor.
The story must belong to this share. Any inherited descriptor or story name must agree.
The stand-in records only a count mark and returns 127. If it cannot verify the caller, the whole share counts as zero.

- **Hypothesis** — The practice grader clears the story variable. A per-story file descriptor can identify the caller even then, so a blocked start costs only that story.
- **Measurement** — Run `gh workflow run ci.yml --ref <branch> -f part=xtask` before and after the fix. In `story_batches`, pair a clean story with one that ignores exit 127 in a nested process. Compare serial and parallel counts. Check the real shares with the command above.
- **Success** — Both controls report 1 of 2 and exclude only the caller. Missing, conflicting or unknown identities give 0 of 2. Require zero false credits, zero unrelated failures and an intact `.venv` after every run.
- **Pivot** — Stop after three attempts or one false credit. Keep blocking every start in this report, including learner Python.
- **Anchor** — [Hosted baseline](https://github.com/fyodoriv/careerbrew/actions/runs/53317554873) and the [practice decision](https://github.com/fyodoriv/careerbrew/issues/2633).

The [#3529 review](https://github.com/fyodoriv/careerbrew/pull/3529) adds two cases to the same prediction and pivot.
Isolating shell startup and checking an inherited descriptor without Linux procfs should each preserve the 1 of 2 result.
Run both controls in the hosted `xtask` measurement above. Require 1 of 6 in the existing [macOS nightly](../.github/workflows/macos-nightly.yml) control and zero credit for unverified starts.

A draft skips `readiness` (#2310), so each push to a draft takes one job slot, not two.
`ready_for_review` starts `readiness` and the whole gate, so no pull request merges without it.
The pre-push hook still scans each push for private text and secrets before it leaves the machine.
`public-readiness.yml` still runs on every push to `main` and by hand.
The job times the locked `release-tree` build and the readiness checks separately.

The jobs with `rust-fmt` also check the format of `crates/cbcli/src/steps/*.rs`,
which `cargo fmt` cannot see. Fix a failure with
`rustfmt --edition 2021 crates/cbcli/src/steps/*.rs`.

**Rule for agents.** Open the pull request with `gh pr create --draft` and keep
it a draft while you work. Mark it [ready](#mark-a-pull-request-ready) once, when it is
the pull request that will be merged. A pull request that rides in a merge train
stays a draft. To test your suites on each push, name them in the pull request
text ([below](#run-suites-in-the-draft-job)); do not also start a run by hand.
Before you push a draft, run no clippy, build or leak check on your machine: the
draft job answers for them. Format the files you changed with `rustfmt`. The
pre-push hook still scans.
For one hosted answer without a pull request, or for more than five suites, run
one part, not the whole gate. For `native-cli`, name the suites you changed
([below](#run-only-some-suites)):

```sh
gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites="$(scripts/native-suites.sh changed)"
```

### Mark a pull request ready

Do not run `gh pr ready` right after a push (#3315).
The push starts a draft run, and GitHub can start it after the ready run.
Both are in the group of the pull request, so the late draft run cancels the full gate.
Use the line in [the worker skill](../skills/careerbrew-work-plan/SKILL.md#a-worker-merges-its-own-careerbrew-pr): it waits until the draft job of the head exists.
If it happened anyway, rerun the cancelled run with `gh run rerun <run-id>`.

A group for draft runs would stop this, but then `gh pr ready --undo` and a push would leave the old full gate running.
No group key does both, so the group stays as it is.
A group key sees only its own event, and it cannot compare two commits.
A draft push of a new head, after `gh pr ready --undo`, must share the group of the old full gate to cancel it.
A late draft run of the same head is also a draft run of the same pull request, so it shares that group too.
`cancel-in-progress: false` for drafts would keep the old gate running, and would hold the draft checks behind it.

| Case | Group of each run | Result |
|---|---|---|
| Push, wait, then ready | PR, PR | The ready run cancels the draft run |
| Push, then ready at once, no wait | PR, PR | A late draft run can cancel the full gate |
| Ready, then push | PR, PR | The new full gate cancels the old one |
| Ready, `--undo`, ready, same head | PR, PR | The second full gate cancels the first |
| Ready, `--undo`, push | PR, PR | The draft run cancels the old full gate |
| Merge of `main` into the branch | PR | A push: as the rows above |
| `workflow_dispatch` | Its own run | It never cancels a pull request run |
| Two runs of one head | PR, PR | The later one to start cancels the other |

The group is `ci-pull_request-<number>` for a pull request run, and `ci-workflow_dispatch-<run id>` for a manual run.

#3315 pre-registered a workflow change, with the wait as its Pivot. No group key does both, so the wait is the fix from the start, and the Hypothesis and Pivot below replace those of the issue.

- **Hypothesis**: If a pull request is marked ready only after its draft job exists, no full gate is cancelled by a draft run.
- **Measurement**: Count `ready_for_review` runs of CI that end as cancelled with no newer head.
- **Success**: 0 such runs in 14 days.
- **Pivot**: If 2 or more occur, make `gh pr ready` without the wait fail in a hook.
- **Anchor**: [GitHub Actions concurrency](https://docs.github.com/actions/writing-workflows/choosing-what-your-workflow-does/control-the-concurrency-of-workflows-and-jobs).

### Run suites in the draft job

Put one line in the pull request text, at the start of a line:

```text
Suites: step_rust28a step_rust20
```

- The `draft quick` job runs the quick checks, then these suites, in one job with one build folder.
  It also replays their recorded answers, as a [short run](#run-only-some-suites) does.
- The line holds one to five names. A name that is not a suite fails the job at its start and lists the near names.
- No line means no suites.
- The job then runs `scripts/clippy-changed.sh`: clippy with warnings as errors for each crate under `crates/` or `xtask/` that the branch changes, with all targets. A change to the lock file, the toolchain or a workspace setting lints every crate.
- Every `Suites:` line at the start of a line counts, also inside a code block or an HTML comment. Two such lines fail the job.
- An indented, bold or lowercase form is ignored without a message.
- The job reads the text as it was at the push. A changed line counts from the next push; a job re-run keeps the old text.
- A new push cancels the older job.

One job takes one slot where a push and a hand-started run took two (issue #2322).

### Run the whole part before the review

Run the complete `native-cli` part on the branch when a change touches how many
commands read their input, for example saved settings or the command line:

```sh
gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites=all
```

If you change a settings reader or add a command, also run the settings census on its own:

```sh
gh workflow run ci.yml --ref <branch> -f part=native-cli-census
```

Full gates still run all four CLI parts on ready pull requests, pushes to
`main`, nightly runs and manual runs with `part=all`. Neither one-part
command reports `local-gate`.

The draft job does not replay the recorded answers of other suites. One such
change passed its draft checks and its reviews, and then changed 28 recorded
answers in the full gate of a train.

### Quick runs

A `part=native-cli` run that somebody starts by hand is quick when `suites` is empty or `quick`.
It is one job, `native-cli-1`, and the run name says `quick native-cli`.
`-f suites=all` starts the replay job and both shares, and the run name says `all native-cli`.
A pull request, a push to `main`, the nightly run and `part=all` are never quick.

- [`config/slow-suites.tsv`](../config/slow-suites.tsv) names the slow suites, their seconds and their owner file patterns, 15 rows at most.
- A quick run skips a slow suite when none of its owner files, its test file or its recorded answers changed since `origin/main`.
- The job summary names every skipped suite.
- A missing or damaged list, or an unknown base, runs every suite.
- A quick run also tests the library and the programs of `careerbrew-cli`. It runs no doc tests.
- `scripts/native-suites.sh quick [base]` prints the suites a quick run tests.

Judge it after 40 quick runs and 20 train gates (issue #3047).

- **Success**: the median `native-cli` run falls from 50 to 22 runner minutes or less, and at most 1 of 20 train gates is red only because of a skipped suite.
- **Pivot**: go back to full runs when the median stays above 30 after 10 runs, or when 2 of 20 train gates are red only because of a skipped suite.

### Watcher test timing (#3058)

**Hypothesis.** In the off/on test, the simulated worker records its start before it replaces the state file. The final stop can read a truncated file. Waiting for the second completion marker should keep that last command independent of the simulated write.

**Measurement.** Run `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites=watch_loop` and the full gate. Keep the first off/on pair inside the held turn. Require two starts, two completed writes, one live watcher before the final stop and zero after it. Require a successful stop in both runs. Investigate one failure or a timeout without increasing the wait limit.

**Anchor.** Run 53303048975, job 165073241876, failed at the final stop in [the watcher test](../crates/cbcli/tests/watch_loop.rs).

### Run only some suites

A manual `native-cli` run with `suites=all` starts three jobs in parallel.
An empty value is a quick run, which starts one job.
They cover the replay without Python and two shares of the remaining tests.
`suites` names file suites
of `careerbrew-cli` (files `crates/cbcli/tests/<name>.rs`), separated by
spaces:

```sh
gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites="step_rust28a step_rust20"
```

- A short run is one job, `native-cli-1`. It replays and then tests the named suites.
  Its nextest `Summary [` line is in that job's log.
- The replay without Python runs the named suites that have recorded answers.
  It still fails on a recorded answer that no test of such a suite read.
- The gate part runs only the named modules or standalone suites. It skips doc tests and library
  tests. The YAML emitter comparison runs only with `pyyaml_emitter`.
- A wrong name fails before setup and lists the near names.
- `all` runs the whole part, and an empty value is a [quick run](#quick-runs). Every part but
  `native-cli` and [`e2e`](#run-only-some-stories) ignores `suites`.
- A short run reports no `local-gate`. The whole gate still runs for a ready
  pull request and for each train.

`scripts/native-suites.sh changed [base]` prints the suites of the files that
the branch changes since `origin/main`: a test file, its recorded answers, or
a step module (`src/steps/<name>.rs` gives `step_<name>*`, when no other file
of the crate names the module). A `.rs` change under `crates/*/src` or
`xtask/src` also adds `repository_contracts` and `step_one_reader`, which read
the source tree. No suite reads `.gitignore`. It prints `quick`
for any other code, and `none` when it finds no suite; start no run then. It guesses from file names, so a suite it leaves out can still fail in
the whole gate.

- **Hypothesis**: Most drafts change at most four suites, so a short run ends in under 12 minutes.
- **Measurement**: `gh run list --event workflow_dispatch --workflow CI --limit 40 --json databaseId,startedAt,updatedAt`, and the wait of the first job of each train.
- **Success**: The median short run takes 12 minutes or less in the first 20 runs, and at most 1 of 10 trains turns red in a suite that a short run of a member skipped.
- **Pivot**: Split the part by package if the median is over 15 minutes after 10 runs, or 2 of 10 trains turn red for a skipped suite.
- **Anchor**: [nextest filtersets](https://nexte.st/docs/filtersets/).

### Run only some stories

The PM cut story advances the browser clock to 799 ms, just before autosave.
The comfort walk waits for late page openings before closing its contexts.

Browser stories log `using current release CLI` when the release matches the source key. The story stages that key beside the CLI. A missing or stale release falls back to the debug CLI.

A whole `e2e` part runs every story file in two shares. `suites` can name story
files of `tests/e2e/` without `.sh`, separated by spaces:

```sh
gh workflow run ci.yml --ref <branch> -f part=e2e -f suites="us-62-notifications"
```

- A short run is one job, `e2e-1`. It builds once and runs only the named files.
- A wrong name fails before setup and the build. A name must match
  `^us-[0-9a-z-]+$` and be a file.
- An empty value or `all` runs both shares.
- A short run reports no `local-gate`. A pull request never takes the choice.

- **Hypothesis**: With one named story, a fix is proven before the full gate starts.
- **Measurement**: `gh run view <run> --json jobs --jq '[.jobs[]|{name,startedAt,completedAt}]'`.
- **Success**: A one-story run ends in 8 minutes or less, and a wrong name fails in under 1 minute.
- **Pivot**: If the release build alone takes more than 8 minutes, reuse the binary of the branch's last run, or drop the option.
- **Anchor**: [keep the build fast](https://martinfowler.com/articles/continuousIntegration.html#KeepTheBuildFast).

**A draft cannot pass the required check.** GitHub counts a skipped required
check as passed, so on a draft and on a one-part run the summary job is skipped
and is not named `local-gate`.

**The tree marker.** After a pull request run in which every part passed,
`local-gate` saves a one-byte Actions cache entry `gate-ok-<tree>`, where
`<tree>` is the git tree of the tested merge commit. A docs-only or web-only run
saves none. On a push to `main`, `gate marker` looks the key up through the
caches API (`actions: read`) and accepts only an entry saved by a pull request
run. It runs everything when the entry is missing or unreadable, when the old
tip is unknown, or when the push changed a `Cargo.lock`, `rust-toolchain.toml`
or `web/package-lock.json`: only `main` saves the caches keyed by those files.
The nightly run stays whole and keeps the caches fresh. A marker is a cost
saver, not a security boundary: a pull request that edits the workflow can
write its own, and review of that edit is the guard.

## Native exercise and card checks

The readability test uses the Rust reference runner for binary search.
It passes the result to the grader with two source samples.
A stand-in checks the lint arguments and input, so this test needs no learner interpreter or installed linter.

Run `cargo run --locked --quiet --bin exercise-reference-runner -- --check`
from the repository root to validate the public curriculum. The command
returns an error if it cannot read the catalog or any check fails. The gate reads
the YAML tests, comparison modes and scale sizes. Each reference runs in a
fresh child with CPU, memory and wall limits. Add a Rust reference and a
typed generator for each new scaled exercise. The Python examples remain
available for practice. The gate does not evaluate their source strings.

Run `cargo run --locked --quiet --bin check-card-code` to parse fenced
examples. Ruff parses Python and Oxc parses JavaScript and TypeScript,
including multi-file examples. A script can redeclare a function. The
Python card checker also rejects duplicate parameters and misplaced
returns, breaks and continues. It does not run the Python compiler.


### Offline Rust doctor (#303)

Run the built `target/debug/offline-doctor` from the root without a
toolchain override. It checks installed tools and the locked Serde and
hashlink declarations. Use `--toolchain-only` to omit Cargo metadata.
Rustup auto-install stays off. Setup still runs the shell bootstrap.
The offline doctor and setup tests use a fixture PATH without Python. The legacy setup case supplies a stub for `uv` and checks the launcher repair calls.

- **Hypothesis**: The native toolchain probe can reject incomplete Rust installations and incompatible direct dependencies without fetching tools. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test offline_doctor` on synthetic compiler directories, Rustup proxies, pins, overrides and Cargo metadata comparing status and diagnostics from the bootstrap and the native dependency section of doctor.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/rust-readiness.sh` and `scripts/doctor.sh`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

## Local gate queue

When installed, `heavy-run` takes one slot per direct invocation of
`scripts/check.sh` or `scripts/e2e.sh`. A nested gate with `HEAVY_RUN_HELD`
set uses the same slot. Help and `scripts/check.sh inputs`
run outside the queue. Without `heavy-run`, both scripts run directly.
The hosted xtask suite checks these counts in `xtask/tests/gate_queue.rs`.

### Hosted timing regressions (#3327, #3417)

After reaping a hook command, the fixture checks its process group every 20 ms for up to 60 seconds.
A successful probe can still see an exiting child. On macOS an unreaped child can also give EPERM.
Only ESRCH proves the group is gone. The fixture stops waiting on that result and never signals a reaped leader's group.
The final evidence check does not restart the wait. A group still present at the deadline fails the test.

The report test waits for the Report 11 link after each Next click and the first page count after Previous.
It still checks that the open report and the address agree with the list.

- Hypothesis: A hook child can still be visible when the runner reaps the leader (#3327). The report test can query the list before it changes (#3417).
- Measurement: Track group-outlived-reaped-leader in hosted portable_hooks results for 14 days and the Report 11 case in the next 30 full runs on main and pull requests.
- Success: Reproduce the group race first, reject every persistent group, then see 0 hook recurrences in 14 days and 0 pager failures in 30 runs.
- Pivot: If the group disappears on probe 2, the first check was too early. Investigate any group still present at the deadline or 1 more pager failure for a lost click or event.
- Anchor: Luo et al. (2014), An Empirical Analysis of Flaky Tests, FSE.

### Load-sensitive tests on a shared Mac (#794)

A full local gate on a loaded Mac once stopped on six tests that no change had touched.
Each had a wall-clock limit that a paused run exceeds. The rules now are:

- **Hang guards, not speed checks.** A test limit only fires on a hang. Every wait ends as soon as its condition holds, so a wide limit costs nothing on a fast run.
  The guards are 600 s in `batch_gate.rs`, and 60 s, 30 s and 120 s (settle, grace, command) in `portable_hooks.rs`.
- **Vitest worker timeout.** vitest fixes its worker-to-main RPC limit at 60 s and has no setting for it.
  `web-unit` in `scripts/check.sh` runs once more only when the output holds `[vitest-worker]: Timeout calling`. A real test failure fails the second run too.
  The opt-in native gate (`xtask/src/check_steps.rs`) has no retry yet.

### Isolated native test fixtures (#303)

For source refresh and run page tests (#3056), `Home::with_scan_repo` gives checkup and machine commands a temporary Git index with three tracked files.
The readiness report must confirm that all three files passed the scan.
Keep the shipped profile examples available for the new-user role change.
The full checkout still gets its own leak check in CI.
The ready program tests use fast gzip on Linux and skip Git delta searches on the first local push.
They still install the packaged binary and check its checksum.

For day-start replay, check that a push to a synthetic upstream leaves the source checkout at its original commit (#2926).
Run the binary inside the temporary checkout. Built-in step files resolve from its location even when the launcher names another checkout.
For random IDs, check a numeric machine ID and a numeric task suffix alongside an eight-digit date.

Use `xtask/tests/support/synthetic_home.rs` in Rust integration tests.
Each `Home::new()` owns a temporary directory. Its `command` starts
with an empty environment and adds synthetic paths and test tools.
Optional helpers copy the example plugin and career reports.
The test binary answers as agentbrew, a ticket source, a speech engine,
a notifier or the recorded MCP peer through links inside that home.

- **Hypothesis**: A shared Rust child environment can isolate CLI tests and preserve the behavior of the synthetic deployment, speech, ticket, notifier and MCP helpers. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test synthetic_fixtures` on isolated child homes and synthetic commands comparing bytes, statuses, logs and JSON values after normalizing process IDs, including negative calls and peer crashes.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `tests/unit/conftest.py` and `tests/fixtures/`. The cutover below connects two of these tools to their callers.
Resource measurements wait for the hosted migration batch.

#### Native ticket and MCP test commands (#303)

- **Hypothesis**: Both test harnesses can use the Rust ticket source and MCP peer without changing recorded commands, replies or failure behavior.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test synthetic_fixtures`. Compare ticket bytes, status codes, JSON replies and logs after replacing process IDs. Check child cleanup and count `git ls-files '*.py' | wc -l`.
- **Success**: 100% agreement, 0 missed crashes, 0 surviving peers and 491 to 489 Python files from `00a3c0297`.
- **Pivot**: Keep the affected Python program for 1 difference, missed failure or surviving peer.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998).

The plugin and proxy tests launch the Rust binary through temporary links. Each test owns its command links and logs. US-12, US-13 and US-128 build the same binary through `xtask_tool` and put the links on their own scratch paths.

The ticket source prints a single synthetic record. The MCP peer replays the pinned tool list and one unrecognized write tool. Its tests compare JSON replies and normalized event logs with recorded Python results. They also verify that a crash leaves the last call unanswered and that the harness reaps a peer that ignores termination.

## What runs

Careerbrew's unit tests run in Rust. The `unit-test-map` gate rejects tracked
Python test files and fixtures. The old proof tables document the migration.
Exercise tests still run synthetic learner submissions through the practice
interpreter.

| Check | Runner | Commands |
|---|---|---|
| `classify` | `ubuntu-24.04` | selects the checks for a ready PR from the full diff |
| `local-gate` | `ubuntu-24.04` | checks the selected Linux jobs and PR readiness |
| `nightly (macos-15)` | `ubuntu-24.04` | in `macos-nightly.yml` only: aggregates the five macOS parts; never required |
| `release-additions` | Draft quick and full checks | `cargo xtask check-release-additions` rejects added paths that the public release leaves out, including moves. It compares HEAD with its merge base with `origin/main` and fails if the base is missing. Put new plans and proof tables in `docs/proof/`. |
| `public-readiness` | `ubuntu-24.04` | `scripts/public-readiness.sh --released` ([workflow](../.github/workflows/public-readiness.yml)): fails on a path the public tree leaves out, a secret-shaped value, or a link to a left-out path; prints counts only |
| `release-on-need` | `ubuntu-24.04` | after a green `CI` or `public-readiness` run on `main` (or manual dispatch): tags `vX.Y.Z` and publishes a GitHub Release when a `feat`/`fix`/`perf`/breaking commit landed since the last `v*` tag (see "Automatic releases") |
| `release-program` | `ubuntu-24.04`, `macos-15` | dispatched by `release-on-need` after a release, or by hand: adds the ready program to the release (see "The ready program") |

### Native gate step runner (#303)

Use `cargo xtask gate-steps inputs docs web-unit` to see pathspecs.
On a runner, `CHECK_STEPS=docs,tasks cargo xtask gate-steps fast` runs
only those steps. An empty list fails. The native scheduler uses the
native activation and learnings checks alongside child commands and writes its own `.metrics/native-cache/`.
It records the same step events. The workflow still uses `scripts/check.sh`.

- **Hypothesis**: Rust can preserve step selection, cache invalidation and fail-fast reporting without running unrelated jobs. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test gate_steps` on temporary repos and stub commands comparing selected steps, ignored inputs, uncached checks, invalidation, missing names, failed commands and event fields except timestamps and durations.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/check.sh`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

### Native docs, privacy and eval gate steps (#303)

- **Hypothesis**: The opt-in runner can check docs, configured terms and eval cases without script dispatch. The metric is matching decisions and step events with no stale passes after external inputs change.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test gate_steps --test hook_checks --test leak_check --test check_docs` compares isolated Git repositories, stdout, stderr, exit status and step events except timestamps and durations. Test eval dispatch with synthetic Cargo artifacts, failed builds, missing tools and changed external state. Compare actual deterministic eval verdicts on synthetic data with the existing runner.
- **Success**: 100% agreement on supported cases, 0 lost negative controls and 0 stale privacy or eval passes.
- **Pivot**: 1 missed defect, stale pass, hidden failure or unsupported native case blocks rollout. Keep the hosted gate in place.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline 326da8b3b uses script commands in the opt-in runner. The hosted migration batch measures CPU and RSS.

The first comparison found that CLI coverage still depends on the actual
arguments. The reference passed 67 CLI cases. The native runner completed
45 and reported 23 failures, including unsupported invocations. The native CLI probe stays available to track this coverage. The regression wrapper uses Rust for orchestration and calls the normal app CLI for fixtures.

- **Hypothesis**: A separate `native-evals` step can expose missing CLI coverage without changing the default eval runner. Neither eval path can reuse a previous success when external inputs change.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test gate_steps` compares command selection, current-build artifacts, failure propagation and old cache entries on isolated fixtures. Run the probe with synthetic labels to confirm it reports the outstanding CLI failures.
- **Success**: 0 hidden failures, 0 stale passes and 0 native builds on the reference path.
- **Pivot**: 1 hidden failure or unintended dispatch blocks the probe. Keep both production entry points unchanged.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Run selected steps at the worktree root. The `docs` and `leaks` steps use
the same Rust checks as the [opt-in Git hooks](privacy.md#native-hook-checks-303).
For `leaks`, select an existing absolute `CAREERBREW_HOME` and supply the
existing key when encrypted. This step always checks current terms.

With `CHECK_EVALS=1`, select `evals` for the regression wrapper. To test the
native CLI alone, run this probe from the repository root.

```bash
CHECK_EVALS=1 CHECK_STEPS=native-evals EVALS_LLM=0 cargo xtask gate-steps fast
```

The probe builds the locked CLI and eval runner. It runs only the binaries
reported by that build and needs no web dependencies. Failed builds,
missing binaries and CLI handoffs fail the step. Expect a failure while
the native CLI lacks coverage for specific arguments. Both eval steps
ignore old cache entries because labels and judge settings can change
outside the checkout. The hosted workflow still uses the reference gate.

### Native repository checks in the gate runner (#303)

Run `CHECK_STEPS=sources,handbook,stories,rust-policy-io cargo xtask gate-steps fast`
from the checkout. The gate and the standalone commands share the same
Rust checks. The first failure stops the remaining steps. The hosted shell
gate keeps its existing commands.

When `CAREERBREW_EXTRA_KNOWLEDGE=0`, a base source pass is valid for the
same tree and local date. Otherwise the checker reads optional sources
on every invocation because Git may ignore those files.

- **Hypothesis**: Reusing four Rust checkers in the opt-in gate will remove all four Python launches for sources, handbook, stories and policy checks. Selecting extra knowledge will surface broken citations even after a clean base run.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test gate_steps --test check_sources --test handbook --test check_stories --test repository_checks` compares diagnostics and exit status on synthetic and repository inputs. Check selected steps, events, invalidation and early failure with Python absent from the runner path.
- **Success**: 100% agreement for registered cases, 0 Python launches and 0 missed invalid inputs.
- **Pivot**: 1 differing result or stale pass blocks rollout. Retain the hosted scripts and revise the gate integration.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline d758b421251fce030087cd76cc736e8ba22d3cf0 uses four calls through `uv` in `xtask/src/check_steps.rs`. Compare output bytes before the gate summary. Compare event names and outcomes without timing fields. Resource measurements wait for the hosted batch.

#### Story scheduling through the opt-in gate (#303)

`CHECK_STEPS=e2e cargo xtask gate-steps` schedules the batch in Rust.
It runs the existing story files and uses the same shard, job and serial
rules as `cargo xtask e2e`. Each invocation runs the selected stories again.
The gate keeps its selection variables out of the child environment.

- **Hypothesis**: The Rust gate can schedule every selected story through its native runner without a shell dispatcher. The metric is agreement with the script on selection, status, logs and receipts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test gate_steps --test story_batches` compares synthetic batches, weighted shards, failures and invalid requests against the scripts at d758b421251fce030087cd76cc736e8ba22d3cf0. Ignore elapsed seconds and parallel completion order only. Verify selection variables do not reach children.
- **Success**: 100% agreement, 0 reused story passes and 0 leaked selection variables.
- **Pivot**: 1 missing story, stale pass or diagnostic mismatch blocks rollout. Keep the hosted shell gate.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### External tool cache controls (#303)

The native gate runs external format, lint, type, unit, Rust and story
checks again even when an old pass matches the Git key. In a mixed project
it runs the JavaScript type check before probing Pyright. Child tools do
not inherit `CHECK_STEPS` or `RUST_TEST_GROUP`. The combined
`xtask-new-user` group runs the new-user tests also when xtask fails, and fails
if either group failed, so one Mac night lists every failure (#2004).

- **Hypothesis**: A passing cache entry cannot hide a new failure in an external checker. A JavaScript type check cannot mask a Python type error under the same step name.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test gate_steps --test synthetic_fixtures` runs the native and shell gates in temporary repositories. Seed old keys, change an external tool or runtime, stage an unassigned file and check ordering, exit status, failure diagnostics and cache file times.
- **Success**: 0 stale passes and 100% agreement on the registered selected steps.
- **Pivot**: 1 hidden failure or overwritten legacy entry blocks rollout. Keep the shell gate and revise the keys.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Run `heavy-run cargo test -p careerbrew-xtask --test gate_cache_runtime`
for the 31 cases moved from Python. Each case runs in two disposable
repositories. One runs the shell gate with stub tools. The other runs
the matching native steps. The tests also change the Git index, revision
and working files during a check and simulate unavailable Git commands.

The baseline is the shell gate and the runtime and type cache probes at d758b421251fce030087cd76cc736e8ba22d3cf0.

## No new Python

The `python-growth` step (`cargo xtask python-growth`, issue #1392) runs early in the `checks` part.
Product Python is every `*.py` file outside the top-level `tests/` folder: `src`, `scripts`, tools and root files.
The step prints its line count on each run.

**Only the hosted gate judges a change.**
A local run of `scripts/check.sh` has no pull request, so it prints the count and passes.

On a pull request:

- A feature adds no net line of product Python. A move or a deletion passes.
- A `fix:` or `security:` title may add at most 150 net lines. Split a larger fix.
- A merge train (a `train/` branch, or "merge train" in the title, with at least one merged member) passes when each member passes.
  Without a merged member it is judged as a normal pull request.
  A member is a fix when a commit of it is `fix:` or `security:` and none is `feat:`, `perf:` or breaking.
  The train's own commits that add Python must be fixes. The step prints the net total of the train.
  When the merges together add lines that no commit holds, the train fails.
  Only a net deletion by the train's own commits in the same file offsets such a line, and it counts once.
- A change that was open at the decision has a row in `config/python-growth-allowed.csv`.
  A row names the number, the first own commit, the most net lines and the last day.
  The number alone allows nothing. Do not add a pull request opened after 22 December 2026.
- The step reads the rows from main, where the branch left it.
  So a pull request cannot add its own row. Merge main into an older branch to use its row.

The step reads the pull request from the event file of the runner.
No variable or label of the repository skips it.
A re-run keeps the old title, so push a commit after you change the title.
`scripts/metrics.sh` prints the line count for the weekly review.

**Hypothesis.** A gate step stops the growth, because most of it came from features.
**Measurement.** `git ls-files -- '*.py' ':(exclude)tests/' | xargs cat | wc -l` on main, each Monday.
**Success.** At most 55,224 lines plus the allowed rows on 4 January 2027, and fewer on each Monday after it.
**Pivot.** If fixes alone add more than 500 lines in one week, port the module they touch first.
**Anchor.** Fowler (2004), [Strangler Fig Application](https://martinfowler.com/bliki/StranglerFigApplication.html).

## Parallel parts

### Browser job budget (#3056)

Keep the two story groups on one machine. The two-machine trial used
32 minutes 51 seconds across both runners (run 52557601258).
Starting all the heavy browser stories together saved only 40 seconds
over the 26 minute 31 second baseline (run 52561444074).

Keep two workers. With four, the two story groups took a combined
1,309 seconds at the median of three runs, up from 1,268 seconds.

The Linux browser runner appends `.github/browser-cargo.toml` to its temporary
Cargo configuration. The release CLI keeps its release assertions and
uses unoptimized workspace crates except for the scanner crate
(`careerbrew-setup`). Explicit package
names keep Cargo from recompiling cached build dependencies. This setting
applies only to the disposable Linux browser jobs. The browser job fell from
26 minutes 31 seconds to 22 minutes 34 seconds at the median of three runs, so
the 15-minute target below stays open.

- **Hypothesis**: Reducing repeated setup and idle time across the browser
  stories saves at least one runner minute with all checks intact.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=e2e -f suites="us-72-every-control us-72-more-controls"`.
  Compare the phases, repeat the full browser part with `-f suites=all` three times and compare job
  durations from `gh run view <run> --json jobs` with run 52533134571.
- **Success**: At most 15 minutes for the browser job and 85 runner minutes
  overall. Keep all stories, both control inventories and every test.
- **Pivot**: Drop a change below 60 runner seconds saved or on 1 lost case.
- **Anchor**: Forsgren, Humble and Kim (2018), Accelerate.

### Shared Linux preparation (#3260)

Review prediction (#3260, 2026): the hosted `gate_parts` fixtures should
allow zero mismatched dispatch cancellations and expose every failed or
cancelled step. Reject the change on one missed result or one wrong
cancellation. Compare `gh run view <run> --json jobs` with the baseline
below and remove any pair reaching 35 minutes.

Linux runs both browser shares in one job. The second step runs after a first
failure. A skipped or failed share fails the job. Named stories still run once.
The nightly and optional no-Python reports retain separate machines for their
extra pass. The README proof and macOS jobs keep their original scope.

Full gates run native after xtask, the settings census after CLI share 1,
and checks after CLI share 2. Each step keeps its test group and Python policy.
A failed xtask replay stays red. The remaining replays, setup and native
tests still run after that failure. The command file format check runs
after the test commands and reports its own result.
The replay job stays separate. Web-only changes still run checks alone alongside
the browser job. Only the full gate suppresses the standalone native and
census jobs. A focused dispatch selects by the part's manual name and omits
the unrelated partner.

- **Hypothesis**: Sharing preparation cuts runner use by at least 50 minutes a day and reduces median queue time without losing tests.
- **Measurement**: Compare `gh run view <run> --json jobs` with joint run 52487495348. Count machines, seconds before gate steps excluding replay tests, test names, median queue wait and total time on comparable gates.
- **Success**: At least 3 fewer jobs and 6 fewer preparation minutes per gate, identical test names and every job under 35 minutes.
- **Pivot**: Remove a pair at 35 minutes or a 20% gate slowdown on 2 quiet runs.
- **Anchor**: Forsgren, Humble and Kim (2018), and the 29 December 2026 timings in #3260.

### Rehearse without Python

Linux runs native, native-cli, xtask and e2e with the guard on by default.
A blocked call fails the job even when the parent ignores the exit code.
Only named learner suites and stories can run the isolated exercise harness
or its exact Ruff grading command. The guard compares the harness bytes
with the checked-in source. It logs caller names, never the learner's code.
The checks part still needs the Python linters. Its gate-tests step runs the
installed console, feedback destination, generated policy table and browser
server tests by exact name. The xtask part excludes those names only.
Python program still ships, goes with step 12.
Use `-f part=checks -f rehearse=true` to measure that remaining dependency.

The runner still installs dependencies and builds as usual.
Each replay command and the gate after setup use private Linux mount namespaces. The guard covers
children with a cleared environment and excludes unrelated host services.
Before replay and again after setup, the rehearsal masks interpreter and uv executables
in PATH and the runner tool caches. It replaces the checkout's virtual environment
with failing commands. Replay keeps its clean checkout and its trace checks.
Each blocked command exits 127 and records one row with the step and caller names.
For a story it checks the file Bash has open in the checkout and verifies
that the checkout's e2e runner started it directly or through its xargs worker.
A control runs a foreign script with an allowed name and environment. For a Rust test it checks
up to sixteen parent processes for a test binary in Cargo's canonical debug
dependency directory. Cargo can also place tests under `target/debug/build`.
In rehearsal the test runner opens one marker file per suite before launch,
so the shim can attribute those binaries too. The test process holds the
marker open while it runs. The shim includes the matching Linux thread name
when available. Thread names can be shortened to 15 bytes.
The report excludes arguments, environment values and machine paths.
A synthetic control makes an identical blocked call with and without the
suite marker. Both contribute one row.
The model-guard check allows one isolated parser launch in the CLI recording
adapter. The web component recorder loads the pinned guard with `-P -s`.

Read the `blocked` lines even for passing cases. Count only passes without a
blocked call or a recorded handover. Missing cases are unmeasured.
The report continues after a failed gate step, prints each exit code and
returns the first nonzero code after the final step. A control runs four
synthetic steps with exits 0, 17, 23 and 0 and requires exit 17.
A blocked call changes a successful exit to 1 and preserves an earlier error code.
If the environment cannot be restored, the guard keeps the saved directory
and prints its location in the cleanup diagnostic.
Replay failures still fail the job. Only the full gate can satisfy `local-gate`.

- **Hypothesis**: Blocking Python after setup reveals which tests and stories still depend on it, even when callers ignore errors.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=<part> -f rehearse=true` for checks, native, native-cli, xtask and e2e. Count completed parts, blocked calls and passing cases from the logs.
- **Success**: 8 share reports, at least 95% of calls with a suite, story or named gate step, and an unchanged count in the caller control.
- **Pivot**: Below 80% attribution, have the runner write a marker for each executing suite. Report missing shares separately.
- **Anchor**: Python removal steps 9 to 11 (#2767).

### How the parts run

Before environment setup, the xtask job runs five release and leak-check
suites plus the browser receipt and wrapper suites. They need no Python
on PATH and no virtual environment. Each test binary runs under
UTC and Asia/Tokyo. The test binaries receive a temporary home and only
the tools their synthetic repositories need. The development-only
recorder checks the saved arguments before restoring any files.
A changed argument must fail the planted stale-record test. See the
[recording steps](rust-migration.md#release-and-leak-check-replay-1236-package-1).

Both workflows call [`gate-part.yml`](../.github/workflows/gate-part.yml).
Each machine with gate steps runs `scripts/setup.sh` once. Each part then
runs `scripts/check.sh` with its own `CHECK_STEPS`. Replay skips setup.

| Full Linux gate machine | First part | Second part |
|---|---|---|
| Browser | `e2e-1` | `e2e-2` |
| Rust workspace | `xtask` | `native` |
| CLI share 1 | `native-cli-1` | `native-cli-census` |
| CLI share 2 | `native-cli-2` | `checks` |
| Replay | `native-cli-replay` | None |

The extra no-Python pass uses separate browser machines. The scheduled
damaged-input jobs also run separately. The table below lists the test
contents of each part.

The nightly macOS gate uses five parts to fit the account's five macOS slots.
Linux `checks`, `native`, `xtask`, `native-cli-census`, `native-cli-1` and `native-cli-2` and macOS `native-2` set
`SETUP_SKIP_RELEASE=1`. Setup still fetches the locked Rust dependencies, and
each part builds its test binaries. Normal setup and all other gate parts
build the release CLI; the e2e parts run every story with it.

In `checks` only two steps run the program: `leaks` and `public-cards`.
They go through `scripts/native.sh`, which builds a debug program on the first of them (#3056).
The release build took 240 of the 291 setup seconds there (run 52312655799).

The workspace libraries run the policy controls directly in Rust. Day log,
PM report and claim-audit tests compare Rust output with checked-in answers.
The tutor sample-company and web action allowlist tests check the YAML
rules and the native action registry without starting a Python process.

| Part | Steps | Rust tests |
|---|---|---|
| `checks` | `docs`, `python-growth`, `handover-ledger`, `unit-test-map`, `release-additions`, `activation-anchors`, `learnings` to `tasks`, `merges`, `format`, `lint`, `types`, `gate-tests` (the `gate_inputs` and `gate_parts` tests of `xtask`, so a web-only pull request runs them; `gate_inputs` also [rejects a repeated key in a JSON file under a `tests` folder](#record-step-answers-on-linux)), `registry`, `public-cards`, `card-code`, the four `web-*` steps | `xtask` runs `session_contract`, `gate_inputs`, `gate_parts` and five package tests from `browser_fixtures`, `gen_registry`, `repo_controls` and `rust_layout`. |
| `native` | `exercises` and the five Rust steps | macOS runs `xtask` and `new-user`. Linux runs `workspace-libs`. |
| `native-2` (macOS only) | `rust-test` | `workspace-rest` |
| `native-cli-replay` (Linux only) | None | The replay without Python and the YAML emitter comparison, without setup |
| `native-cli-1` and `native-cli-2` (Linux only) | `rust-test` | Remaining CLI tests in two shares, including new-user and doc tests in share 1 |
| `native-cli-census` (Linux only) | `rust-test` | The settings census follows CLI share 1 on the same runner |
| `broken-inputs-1` to `broken-inputs-6` (Linux only; the schedule of `main` and `part=broken-inputs` only) | `rust-test` | The [damaged input files](rust-migration.md#damaged-input-files-2073) suite, a sixth of the copies each. A pull request runs no damaged copy |
| `xtask` (Linux only) | `rust-test` | All tests in `careerbrew-xtask` |
| `e2e-1` and `e2e-2` | `e2e` with `E2E_SHARD=1/2` and `2/2` respectively | None |

Both checkup suites use one synthetic architecture probe. They compare the
check name and outcome and replace only the matching CPU names in its detail.
A missing probe or a failed check still changes the result.

In replay, `step_calendar_notes` reads recorded answers in order and overlaps
four slow requests to its loopback server. Each request has its own home.
`step_rust28a` runs eight lookup timeouts in four pairs with separate homes
and ports. Both tests wait for all workers and keep the real timeout limits.
Time both suites with `-f part=native-cli -f suites="step_calendar_notes step_rust28a"`
and compare the two replay summaries before setup.

`native-cli` was one job of 40 minutes, the longest of the gate (issue #2061).
Its two halves do not need each other, so they run at the same time.
`NATIVE_SHARD=1/2` and `2/2` select Cargo targets before the build.
The first share also runs library, binary and doc tests.
The initial split uses test counts and durations from main run 52227497491.
To add a suite, keep its file in `crates/cbcli/tests` and add these lines in alphabetical order to one file in `tests/groups` of that crate:

```rust
#[path = "../example.rs"]
mod example;
```

Use a `replay_*` group for replay-only suites and a `cli_1_*` or `cli_2_*` group for other suites.
Keep helpers relative to the suite with `super::`.
Group entry points allow `clippy::duplicate_mod` because each suite needs its own recorder state and its own copies of the helper tests.
Use `pub mod` for a suite that exports public seed helpers so those exports remain visible.
Suites that relaunch themselves by exact test name, use a binary-specific timeout or have an external caller can keep a standalone `[[test]]` entry under the appropriate hosted part heading in `crates/cbcli/Cargo.toml`.
The broken-input and settings jobs continue to select their individual targets.
`scripts/native-suites.sh routes` lists file names, Cargo targets and parts.
It rejects missing or duplicate files. Each share also checks the replay-only list against its assignments.
`scripts/native-suites.sh run ai_track` tests one suite by its file name, whatever group holds it, and `run ai_track::<case>` tests the matching cases only.
A story in `tests/e2e` uses this form, so a suite can move to another group. `every_story_names_a_real_suite` refuses a story that names a missing target.
The same by hand: use the target and module prefix together, for example `cargo test --locked -p careerbrew-cli --test replay_01 ai_track::`.
Plain `cargo test --test <group>` without a module filter is unsupported.
Suites can change the process clock and home directory. Use `cargo nextest run -p careerbrew-cli --test replay_01` for the whole group.
The recorder keeps the original file name and strips the outer module from case keys.
The shares skip the suites that only replay recorded answers (`scripts/native-suites.sh replay-only`): `native-cli-replay` runs them in the same gate, and the settings census runs as a separate step after share 1, so the four parts add up to the whole run.
A recorded suite that also compares with Python (it asks whether `.venv/bin/python` is a file) runs in the shares and in the replay, because the replay has no Python and skips that comparison.
A suite whose cases grade an exercise asks the same question (`rows_2088_component_answers`), so those cases run in a share, where the guard lets the exact practice harness through.
The gate no longer runs the skipped suites with Python installed; they hold no comparison that needs it.
The replay builds all suites in one `cargo` call and runs as many suites at a time as the machine has processors (`REPLAY_JOBS`).
For #3235, replay starts the six suites over 90 seconds in run 52442002627 first, longest first, when selected.
Other suites keep their input order. Nextest gives the work-lane drill and course walks priority 100 within their existing shares.
The replay stops a suite after 900 seconds and reports it as failed (`REPLAY_SUITE_SECONDS`); it needs `timeout` or `gtimeout`, so a plain Mac has no limit.
A recorded suite asks for Python only in that one form.
A test refuses these other questions on a `.venv` path, direct or through a plain `let` variable: `.exists()`, `.try_exists()`, `.is_file()`, `.is_dir()` and `.metadata()`.
It does not see other forms, such as a second `.join` before the question, `fs::metadata(..)` or a `let` with a type.
On a replay that finds stale inputs, the test prints each signed input by name and short hash.
An empty list fails the share.
To compare, add the counts of the `Summary [` lines from both shares and the settings job.
The two shares use one Rust cache key.
`native-cli-replay` reads that key and never saves it.

`native-cli-replay` runs `scripts/step-oracle.sh replay --trace`.
It requires a checkout without `.venv`. Cargo builds the selected tests, then
each test executable and its CLI children run with only `cat`, `dirname` and
`git` on PATH for speech and repository fixtures. The required replay checks
each process tree with the recorder's tracer. With `CI` set, plain
`replay` must exit 2. The job checks this before it runs the traced replay.
The trace matches direct executable names such as `python`, `python3` or
`python3.12`, including absolute paths. A launch fails the suite even if
the parent ignores the result. A planted child tests this rule. A script
that selects Python through a shebang appears under the script's own name
and can escape this check. A renamed interpreter can also escape it. If either the
traced Rust replay or the YAML emitter replay fails, the other one still runs,
and in a short run so does nextest. The final step checks the original replay
outcomes and fails the job even if a later step fails or is skipped. Cancelling
the job also prevents a pass. If plain replay fails to refuse on CI, the job
stops before the traced replay or nextest starts.
See [recorded comparisons](rust-migration.md#recorded-step-comparisons-1236-package-1-303)
for the pinned recorder.
A former refusal may become native only when the result matches the recorded Python answer.
The setup signature includes the initial files. A one-byte change must fail
with `stale setup` before replay restores any file. Checkup compares the
architecture check and its outcome across platforms, omitting the host CPU label.

Linux tests three disjoint package groups. `xtask-nextest` and `cli-nextest`
each select one package and `workspace-libs` selects every other package. The
`xtask` and CLI parts run their tests with pinned nextest, so test files run
side by side, and run doctests with Cargo.
The daily `broken-inputs` jobs build web assets without running Python setup and compare the native CLI against pinned answers.
The CLI part includes the [Python dependency census](rust-migration.md#python-dependency-census-1236-1237).
The census exercises the missing-interpreter path for the exercise catalog. It never runs reference solutions.
It checks for missing rows and new refusals against `config/python-need.csv`
in this checkout. Against the merge base it rejects only new dependencies.
A web route that the merge base already sends to Python but does not list can
still be added.
A home that the base table does not have yet takes its first count as its limit.
Improvements pass with a refresh notice.
The `checks` part also runs `cargo xtask handover-ledger`. It validates
`config/handover-ledger.csv` against the ledger at `git merge-base refs/remotes/origin/main HEAD`.
Rows added on main after the branch split become required when the branch merges main.
If Git cannot find a shared commit, the check fails. A shared commit that predates the ledger has no required rows.
Deleting an inherited row or reopening a completed port fails the check. The check reports
the number of newly recorded rows and accepts new ports. Mark closed rows
`done` with the closing PR number. The check runs even when the working tree is unchanged
because the shared commit can change after a merge.
The same command checks that each row of `config/python-need.csv` has a command,
a home, `native` or `python`, and a reason. The draft quick job runs it too, so
a broken row fails before the census (#2204).

**Parallel census timing (#2894)**

The settings job reserves four nextest slots. Each worker takes a separate range of inputs.
The test checks the combined count after joining all ranges. An empty test selection fails the job.
Four workers first check which commands read settings, then run the variations and extra work-file keys.
Each worker restores its own snapshot before each command and stops any writers for that home.
The plugin, seeded and used censuses each run commands on two independent homes and reserve two slots each.
Results keep the registry order. The watcher runs after the workers finish.
The settings probe count includes one unknown setting and four work files per command, plus every variation for each reader.

- **Hypothesis**: Independent temporary homes let CLI probes overlap and cut the second job from 29m38s to at most 20 minutes.
- **Measurement**: Compare `gh run view 52144998028 --json jobs` with the first complete native-cli run on this branch. Use job start and end times and the nextest times for each census.
- **Success**: At most 1200 seconds for native-cli-2 with 0 case changes and 0 new failures.
- **Pivot**: If at least 2 cases fail only in parallel, keep them serial and split the others.
- **Anchor**: Issue #2894 and [nextest partitioning](https://nexte.st/docs/ci-features/partitioning/) (2026).

Both the local gate and macOS nightly run each CLI test in its own nextest process.
The hosted jobs verify the pinned Linux or universal macOS archive before installation.
For a local installation use `cargo install --locked cargo-nextest --version 0.9.154`.
macOS runs `careerbrew-xtask` with Cargo. For the other packages,
`new-user` selects tests whose names contain `new_user` and `workspace-rest`
skips those names. Each group builds the binaries its integration tests
call and runs with `--no-fail-fast`, so it lists every failed test file. The CLI
part uses its own binary from Cargo's test build.
Without `RUST_TEST_GROUP`, the local gate runs Cargo tests for the rest of the workspace, nextest for the CLI and Cargo for CLI doctests.

- `web-types` runs `npm run typecheck` in `web/`. It checks the app, Vite config,
  and Playwright specs and helpers in `e2e/`, `visual/`, and `issue373/`.

- `CHECK_STEPS="<step> ..."` runs only those steps of `scripts/check.sh`. A
  name that does not run (a typo, or a step whose tool is missing) fails it.
- `E2E_SHARD=i/n` runs one share of the story files. A story's line
  `# e2e: weight: <seconds>` gives its usual time on a hosted runner (no line
  means 10). The heaviest story goes first, each to the share with the least
  weight so far. The two US-72 stories have the largest weights, so each
  hosted e2e job gets one share of the functional browser suite.
  Run 52632020620 measured 525 seconds for every-control and 268 for more-controls (#3056).
- For a US-72 sign-in timeout, inspect the e2e job log for the failed
  attempt. The final Today visit starts in a new tab and refuses session
  restore before the first navigation. Its 15 s assertion reports the last
  observed sign-in state. To include earlier failures in a green rerun, use
  `gh run view <run-id> --attempt <number> --log-failed`.
- `xtask/tests/gate_parts.rs` fails when the parts do not run every gate
  step, when a package group or story shard is missing, or when a pull-request
  or push job could ask for a macOS runner. Add a new gate step to one part in
  `ci.yml` and one part in `macos-nightly.yml`.
- The summary checks `local-gate` (in `ci.yml`) and `nightly (macos-15)` (in
  `macos-nightly.yml`, never required) are small jobs that wait for their OS's
  parts. Cancelling the workflow also cancels its summary so the next run can
  start. A part that fails, is cancelled, or is skipped makes the summary red.
- When a story becomes much slower or faster, change its weight line to the
  time in the log line `e2e: ok <file> (<s> s)`.

### Test time limits

[`.config/nextest.toml`](../.config/nextest.toml) limits every test that nextest runs (issue #2022).
A test over its limit is stopped and reported as `TIMEOUT` with its name.
The other tests go on, and the part fails.
The default limit is 5 minutes.
Known slow tests have a longer limit, from 10 to 57 minutes.
Each limit is at least 3 times the slowest green time in 5 `native-cli` and 5 `xtask` runs of 25 December 2026 (UTC).
The damaged-file suite `broken_inputs` is the exception: it has no green time yet, so its 30 minutes are an estimate.
If the limit stops a healthy test, raise it for that test only.
After 3 such changes, use a job limit of 45 minutes in place of this.
Cargo does not read this file, so the doctests and the macOS runs have no test limit.

Five integration cases exercise real process deadlines with shorter waits (#2966).
The test executable runs the native dispatcher in an isolated child and passes a Rust function that checks the original budget before shortening it.
The review cycle uses the step's one-minute budget. Question verification and command sync each use 120 seconds.
The installed CLI has no argument or environment variable for this test policy.

The six saved inputs in `broken_inputs` each have a separate Linux test and home so nextest can run them in parallel (#2966).
Each still checks all its recorded damage cases.
The policy readiness tests use a temporary Git index with two tracked fixtures.
One contains the plugin terms and one contains the common word the scan must accept.
The tests check that the scanner read both files.

### macOS native timing (#450)

- **Hypothesis** — Skipping the release CLI build in the macOS `native-2` setup saves at least 120 seconds at the median while running the same workspace tests.
- **Measurement** — List completed nightly runs with `gh run list --workflow macos-nightly.yml --branch main --limit 30`. Read job and setup timestamps with `gh run view <run-id> --json jobs`. For each run, record the longer duration of `native` and `native-2` from job start to completion. Compare `native-2` setup time and Rust test counts with runs 50631292369, 50492287344, and 50310118840. Use green Rust jobs for duration and test counts. Check cancelled jobs' logs before counting them as timeouts.
- **Success** — Save at least 120 seconds in median `native-2` setup with full coverage. Over 30 nightlies, record zero native timeouts and a median under 45 minutes for the slower Rust job.
- **Pivot** — Restore the release build if a test needs it or median setup savings are under 120 seconds. If either Rust job exceeds 50 minutes after setup is shortened, inspect the slowest capture tests for separate scheduling.
- **Anchor** — Forsgren, Humble, and Kim (2018), *Accelerate*, lead time for changes.

### Whole-file merge resolutions (`merges`)

Resolving a conflicted file with `git checkout --ours <file>` (or merging with
`-s ours`) takes the branch's whole file and silently drops incoming edits
from `main` that git could have merged cleanly (issue #379). The `merges` step
in `scripts/check.sh` refuses that:

- It replays every two-parent merge commit in `origin/main..HEAD` with
  `git merge-tree --write-tree -X ours <branch> <incoming>`. `-X ours` resolves
  only conflicting hunks to the branch and keeps every clean incoming edit.
- A file fails when the merge commit kept the branch's whole file unchanged
  (same content and mode), while the replay kept an incoming edit the merge
  dropped. Resolving a conflicted hunk by hand, taking `--ours` when every
  incoming hunk conflicted, or keeping a file deleted on a modify/delete
  conflict all pass.
- A `.csv` table also passes when the branch already holds every row that the
  incoming side added, and no row that it removed. Each row is one record, so
  nothing was dropped, also when the row stands in another place.
  It counts copies: the branch holds at least as many copies of each added row as the incoming side.
  The first line is compared without case.
- On a hosted pull-request checkout, GitHub's synthetic merge commit has
  `origin/main` as parent 1 and the branch as parent 2. The step finds the
  parent on `origin/main` instead of assuming parent 1 is the branch.
- It reads git refs and history rather than file content, so it never reuses a
  cached pass. With no merge commits it finishes in a few milliseconds.

When it fails, restore the incoming edits git could merge cleanly in each named
file (keep only the conflicting hunks resolved to your side) before committing
the merge, or amend the merge commit before pushing. Do not use `-s ours` to
sync a branch with `main`; use `git merge origin/main` (or `git merge -X ours
origin/main`).

Each part installs the tools a new machine lacks: uv, Node 24, the Rust version
that `rust-toolchain.toml` pins, gitleaks (a pinned release with a checked
SHA-256), and Playwright's Chromium. Then it runs the same two commands a
contributor runs.

Both the gate parts and public-readiness cache the pinned gitleaks tarball with
`actions/cache`, keyed by runner OS, architecture, `GITLEAKS_VERSION` and its
SHA-256 (`-f cold=true` skips the cache in gate parts). Every install checks the
tarball's SHA-256 before extracting it, whether the tarball came from the cache
or from a fresh download. A tarball enters the cache only after that check
passes, and a cached tarball that fails the check stops the job. On a cache
miss, a failed download is retried up to five times, waiting five seconds
between attempts (this covers HTTP 5xx such as 502). Restoring and checking the
tarball takes about 1 to 3 seconds, well under the 20-second pivot in issue #315.

The gate and visual-picture jobs give each Chromium install ten minutes and
retry once. On Linux, a timed-out install can leave apt downloading packages
or updating package lists. Before the retry, the job waits up to five minutes
for all four apt and dpkg locks to be free together. If a lock is still held,
the wait step fails and names the busy lock. The macOS retry starts immediately.

The uv step pins the exact Python version, because the frozen HTTP reference
of the Rust capture tests holds it in a `Server` header
(`xtask/tests/repo_controls.rs` keeps the two equal). The uv cache is off, so
uv uses its default cache path, which a capture test needs: it runs uv with a
cleared environment.

Gate parts allow 3 minutes for the first checkout and 25 minutes for one retry (#3235).
On 29 December 2026, we read the checkout step durations in the last 30 full runs per OS.
We counted the latest attempt of each gate part that completed checkout.

| Workflow | Sample, newest to oldest | Completed checkouts | Slowest checkout |
| --- | --- | ---: | --- |
| Linux CI with all nine parts | 52454769496 to 52392060104 | 270 | 1,253 s in native-cli-census, run 52408589253 |
| macOS nightly, scheduled or manual | 52352288649 to 49713786471 | 85 | 22 s in e2e-2, run 51498864420 |

Two macOS runs had no completed part checkout. Canceled jobs without a checkout contribute no time.
The Linux 95th percentile was 18 seconds (rank 257 of 270, shortest first).
Three times 18 seconds rounds up to one minute, so the 3-minute minimum applies.
The 25-minute retry allows more time than the slowest completed checkout (1,253 seconds).
The job allows 30 minutes for shared preparation plus 90 minutes per gate
command. Each command has its own 90-minute timeout. A timed-out first step
leaves the second step its budget. Cancelling the workflow stops both.
The workflow logs available disk space in KiB after checkout and after tests.
On failure, the runner moves the partial tree outside the workspace before retrying.
Cancellation skips recovery. A successful action, the event SHA at HEAD and a non-shallow repository are all required before setup.

Each job also makes a local `main` branch (a pull request checkout is detached,
and one story bundles `main`), puts the pinned Rust tools first on `PATH` (not
the rustup proxies), and sets an empty telemetry key, so a runner sends no
usage data.

Every Playwright config sets `captureGitInfo: { commit: false, diff: false }`.
Without it, in a pull request on GitHub Actions, Playwright runs
`git fetch origin <base> --depth=1`. That makes the checkout shallow, and the
corporate rehearsal (US-40) then bundles a `main` that has no parents and
cannot be cloned.

The runners set `UNIT_JOBS=2` and `E2E_JOBS=2`: a standard runner has few CPUs.

## Crate layers and affected crates

The `crate-layers` step of the `checks` part runs `cargo xtask crate-layers` (issue #1166).

- [config/rust-layers.json](../config/rust-layers.json) gives every crate one layer, lowest first: `leaf`, `base`, `domain`, `web`, `app`.
- The step fails when a crate uses a crate of a higher layer, and prints that edge. Dev and build dependencies count.
- A new crate needs a layer, or the step fails.
- It lists every edge between crates.
- It prints the widest crate: the one whose change rebuilds the most others.
- It prints `affected crates:` for the diff against main. A change reaches its crate and every crate that uses it.
  A file that no crate owns reaches all of them: `Cargo.lock`, the root `Cargo.toml`, `.cargo/`, the toolchain file, workflows and docs.
  A path in the `shared` list of the layers file also reaches all of them.

The affected line is a report only: **CI still tests every crate.**
The pivot of issue 1166 says to split the widest crates first when one or two crates are in nearly every pull request.
On 2026-12-28, 18 of the last 20 merged pull requests reached `careerbrew-cli`.
All 20 also changed a file that no crate owns, so selection would have skipped nothing.

## Main push to result

Measured on 2026-12-28 over the last 10 `main` runs that ran the gate (issue #331):

| Fact | Value |
|---|---|
| Push to result, minutes | 26, 42, 23, 42, 26, 24, 77, 28, 75, 127 |
| Runs that overlapped another `main` gate run | 0 of 10 |
| Longest part of one run, minutes | 21 to 41 |
| Longest wait for a runner, minutes | 0 to 65 |
| macOS jobs | 0 |

- The macOS limit that the issue names no longer applies: a push runs no macOS job ([runner allocation](#runner-allocation-linux-only-issue-880-2026-12-15)).
- No run missed 20 minutes because of a second `main` run, so cancelling older `main` runs would save nothing here.
- The longest part alone is above 20 minutes. Waits come from the account limit of 20 jobs that all repositories share.
- Keep the rule: merge one pull request at a time into `main`. The workflow stays as it is.

## Work with the hosted checks

1. While you work, format the files you changed. Lint and tests run on
   hosted CI (see "Tests run on hosted CI only" below).
2. Push when the change is reviewable. The pre-push hook takes seconds: it
   checks the push context, runs the leak scan, and runs gitleaks on every
   commit the push adds. It runs no test.
3. Open the pull request as a draft. Mark it ready once, when it will be merged
   (see "Which event runs which jobs"). Wait with
   `gh run watch <run-id> --interval 30` in the background and do other work.
4. Merge when `gh pr checks <pr>` shows the required check and all selected jobs green.

The lesson of a change goes in the pull request body (Predicted / Observed /
Lesson). Do not add a file to the learnings folder under `docs/`: the public
tree leaves that folder out, so `public-readiness` fails that pull request.

### Wait for a change in an upstream repository

Run `cargo run -p careerbrew-xtask --bin watch-upstream -- OWNER/REPO --timeout 1800 --interval 60`
with an authenticated GitHub CLI. Both options take seconds. The first poll
sets a silent baseline. After that, the helper prints one line per observed
change to the default branch head or the update time of an open or closed
issue. A new issue also prints a line. Pull requests are excluded.

```text
example/core head main 0123456789abcdef0123456789abcdef01234567
example/core issue #4 2026-01-02T10:00:00Z
```

The watcher reads all issue pages. Several edits to one issue between polls
appear as one update. The timeout includes API calls and sleeps. Expiry
exits with status 0. A rate limit prints a notice to stderr and delays the
next poll by at least five minutes. Other read failures exit with status 1.

## Ignored xtask sources

Before commit, the hook checks for ignored, untracked Rust files under
`xtask/src` and `xtask/tests`. A hosted checkout cannot see a file Git
left behind. To run the same check by hand, use
`scripts/check-xtask-sources.sh` from the repository root.
Git lists ignored Rust files. If it finds one, the hook runs the locked
offline Rust checker to report the exact path. A Git or Cargo error
stops the commit. Before setup, CI runs `scripts/replay-source-guard.sh`
in UTC and Asia/Tokyo with only Git and `dirname` on PATH. The script
also runs the [synthetic vector controls](rust-migration.md#synthetic-vector-controls-without-python-303-1236)
and [policy verification](rust-migration.md#policy-verification-without-python-303-1236)
in the same environment. The synthetic controls use a shared shell
script. Policy verification reads the pinned corpus in Rust and checks
the five registered Python sources before replay.

For a new source file, add its printed `!/` line to the root
`.gitignore`, then stage the rule and the source together. For a new
subdirectory, follow the existing `xtask/src/bin` pattern: allow the
directory, ignore its contents, then allow each intended source file.

## New files at commit time

The commit hook also runs `scripts/check-commit-files.sh`. It stops two
mistakes that the hosted checks would report about 40 minutes later:

- A `.rs` file or `Cargo.toml` under `crates/` or `xtask/` that Git
  ignores (`target/` is left out). It prints the `.gitignore` lines to add.
- An added file that the migration inventory covers and no row names. It
  prints the fragment to edit under `docs/plans/rust-inventory.d/` and an
  example row. It reads the covered kinds from `xtask/src/inventory.rs`.

It reads the staged rows, so stage the row with the file. It does not check
embedded sites, such as a new workflow line;
`cargo xtask migration inventory --check` does.

## Tests run on hosted CI only

The `hooks/block-local-tests.sh` hook (Claude Code PreToolUse on Bash,
declared in `Agentfile.yaml`) blocks a local test run in a careerbrew
checkout: pytest, cargo test or nextest, `scripts/check.sh`,
`scripts/e2e.sh`, `scripts/batch-gate.sh`, `tests/e2e/*.sh`,
`evals/run.sh`, and the web tests (`npm test`, `npm run visual*`, vitest,
`playwright test`), also through heavy-run, xargs, npx, bash -c or eval.
It also blocks `scripts/step-oracle.sh record`, `replay` and `hosted`,
which run `cargo test`. To record step answers, use the
[hosted recorder](#record-step-answers-on-linux).
A checkout holds `scripts/check.sh` and a name: `[workspace.metadata.careerbrew]`
in `Cargo.toml`, or `pyproject.toml` until #304. With neither name, a folder that
holds the hook's own file stays blocked, and the hook says so.
The name, license and authors live in that `Cargo.toml` table. The version is the
version of `crates/vault`, which the native program reports.
Cargo supplies the release version. While `pyproject.toml` exists, its version must agree with Cargo (`xtask/tests/project_identity.rs`).
The checks that need Python retire only when `pyproject.toml` and every `.py` file
under `src/careerbrew` are gone (`xtask/src/project.rs`).
A half-done delete fails `format`, `lint` and `types`.
Lint, format, type checks and builds stay allowed. Read the result with
`gh pr checks <pr> --watch` and `gh run view <run-id> --log-failed`.

When the hosted checks are unavailable, export
`CAREERBREW_ALLOW_LOCAL_TESTS=1` before the agent starts. Only the owner may set it:
the hook refuses a command that sets it, with a prefix, `export` or `env`
(#1353). The hook runs only after `agentbrew sync` in the main checkout, and
the health check (`scripts/doctor.sh`, also part of the checkup) names each
`Agentfile.yaml` hook that the live Claude Code or Codex settings lack. The hook's own
test is `bash hooks/block-local-tests.test.sh`
(`xtask/tests/repo_controls.rs` runs it in the gate).

agentbrew keys a hook by its event, matcher and agents. A later layered
Agentfile (for example a company overlay) that declares its own PreToolUse /
Bash hook with the same key replaces this entry, so keep the guard in that
file too. Static matching also has limits: it cannot see indirection such as
`x=pytest; $x`, base64 text piped into `sh`, or a shell alias.

The checkup (`scripts/checkup.sh`) runs no gate either. It reads the hosted
result for the commit `main` points at now with `scripts/hosted-gate.sh`: the
push runs of both merge workflows, `ci.yml` and `public-readiness.yml`.
- Both green: it passes.
- A red run: it names `gh run view <id> --log-failed`.
- A run still going, or no run yet: it is pending and names `gh run watch <id>`.
- No `gh`, signed out, or offline: unavailable.

Only the first one is green. A green run for an older commit never counts.
`CHECKUP_LOCAL_GATE=1 scripts/checkup.sh` runs the full gate on this machine
instead.

### Native hosted status and open PR checks (#303)

Run `cargo xtask hosted-gate` from the repo root to check both push
workflows on the current tip. Use `HOSTED_GATE_BRANCH` for another branch.
Run `cargo xtask open-prs` to list the next action on each PR. It exits
0 for an empty list, 1 for unfinished work and 2 if the lookup fails.

- **Hypothesis**: Native status checks will only pass both workflows on the exact branch tip and will preserve each open PR action. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test hosted_status` on synthetic GitHub responses for failed, missing, pending, cancelled, skipped and successful runs, drafts, conflicts and lookup errors.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/hosted-gate.sh` and `scripts/open-prs.sh`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

## Automatic releases

CI keeps one running push to `main` and at most one pending push (#1164).
A newer push replaces the pending run. The running gate can finish. A PR
still cancels superseded CI runs for that PR. `public-readiness` still runs
on each push to `main`. An older completed CI run cannot release an older
commit because the release gate checks for green push CI on the current tip.

[`.github/workflows/release-on-need.yml`](../.github/workflows/release-on-need.yml)
releases careerbrew when a green push to `main` needs one (issue #870). It runs
on `workflow_run` (`completed`) of `CI` and `public-readiness` on `main`, and on
manual `workflow_dispatch`. One concurrency group (`release-on-need-<repo>`, no
cancel-in-progress) serializes runs so two releases never race.

The workflow builds `release-checks` with the pinned toolchain before
running either gate. Each command opens its output file for one invocation.
The safe gate owns its polling deadline. Both gates must pass before
tagging. A refusal prints a notice, puts one sentence in the run summary and
exits successfully. One case ends red: CI is green, the wait time is over, and
a check is still missing that no later run of the gate will see. The end of `CI`
or `public-readiness` starts the gate again, so their unfinished checks keep the
run green.

1. **Safe gate** (`release-checks gate`): the `CI` push run on the
   head SHA succeeded, that SHA is still `origin/main`, and every required check
   from branch protection (read live, defaulting to `local-gate` and
   `public-readiness`; no macOS check, since no push runs one) plus every other check run on that
   SHA completed with no failure or cancellation. Of GitHub Actions, only runs that a push to `main` started count, so a run of another branch at the same commit
   changes nothing (#3324). The gate matches a check to its run by the check suite id, so it needs one check suite id for each workflow run. Checks of other services count. The check runs of the two release
   workflows do not count: they sit on the same SHA, so the gate would wait for itself. A still-running check is polled
   for up to 3 minutes, so a late `public-readiness` run still releases.
2. **Need gate** (`release-checks plan`): since the highest reachable
   `vX.Y.Z` tag, at least one commit is `feat`, `fix`, `perf`, or breaking (`!`
   or a `BREAKING CHANGE:` / `BREAKING-CHANGE:` footer). Breaking bumps minor
   while `0.x` and major from `1.0.0`; `feat` bumps minor; `fix` and `perf` bump
   patch. When `crates/vault/Cargo.toml` already holds a higher untagged version (from
   `scripts/release.sh <x.y.z>`), that version is tagged without a second bump.

The publish job runs `scripts/public-readiness.sh --released --tree <sha>` on the
release commit and scans the notes with `careerbrew privacy scan --file` and
`gitleaks stdin --ignore-gitleaks-allow`. Only then does it create an annotated
tag `vX.Y.Z` (as `github-actions[bot]`) and a GitHub Release built from commit
subjects only. A release of more than 200 changes, or with notes over 100,000
bytes, lists only the number per section: GitHub takes at most 125,000
characters. It never commits to `main`. If `main` moved or the release already
exists, it exits 0 with a notice.

Permissions: workflow-level `actions: read`, `checks: read`, `contents: read`;
only the `release` job gets `contents: write` so it can push the tag and create
the release with `GITHUB_TOKEN`. No repository secret is used.

### Offline manual release preview (#303)

Run `cargo run -p careerbrew-xtask --bin manual-release -- <x.y.z>`
on a clean release branch. It prints the proposed contents of
`crates/vault/Cargo.toml`, `Cargo.lock` and `CHANGELOG.md` as a JSON object.
While `pyproject.toml` exists, the preview and release script also update its version and the careerbrew entry in `uv.lock` when present.
The preview checks that the existing version fields agree and refuses
new entries naming a private data path. It writes
no files and creates no commits or tags. Use the existing release
workflow for publication.

- **Hypothesis**: A Rust preview can reject invalid manual versions and reproduce the proposed version files and changelog without committing, tagging or publishing. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test manual_release` on temporary histories with invalid versions, main, dirty branches, tagged and untagged changes comparing diagnostics and projected file contents against the script in an isolated checkout.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/release.sh` and `tests/unit/test_version.py`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

### The ready program

After this run publishes a release, it starts [`release-program.yml`](../.github/workflows/release-program.yml). Its `program` job builds the native program for Linux x86-64 (`ubuntu-24.04`) and macOS Apple silicon (`macos-15`), on the free runners.
That job has read access only. The `upload` job then adds `careerbrew-<target>.tar.gz` and its `.sha256` to the release. The two files go up as a pair from one build, and no file of a release is replaced; a missing checksum is made from the program on the release. The archive holds the programs and `LICENCES.txt` with the licence files of the crates.
`scripts/native-program.sh` downloads it on a machine without the pinned Rust and checks the SHA-256.
A failed build leaves a release without files; installs then take the newest of the last ten releases that has them.
The workflow runs only when it is dispatched, so no pull request job uses macOS.
An unfinished build runs to its end; only the newest release waits behind it, so a release in between stays without files.
Each `release-on-need` run also looks at the newest release: when a file of a matrix platform is missing and no run for that tag waits or builds, it starts this workflow once more (`release-checks programs`, #3319).
The step also runs when the CI of `main` is red: it builds the published tag, never the head of `main`.
It has two limits for each tag: 5 runs in 24 hours, and 10 runs in total (#3328).
Both count every run of the tag, also a run started by hand and a cancelled run without a runner. A newer tag starts its own count.
At a limit the step starts nothing and stays green. A person can still start the workflow by hand.
At a limit, or when a checksum stands without its program, the job summary names the missing file and what a person can do.
A newer release must not stop a build that runs: releases can come close together, and cancelling could leave each of them without files.
A rehearsal waits in its own group, so it never replaces a waiting release build.
Build a release again with `gh workflow run release-program.yml --ref main -f tag=vX.Y.Z`.
Without `-f tag` it builds the branch of `--ref` and adds nothing to a release; the files stay on the run for one day.

### Move the version by hand

Run `scripts/release.sh <x.y.z>` on a branch and merge it when the `crates/vault/Cargo.toml` version (and the version tiles in [`telemetry-tiles.md`](telemetry-tiles.md)) should move.

## Record step answers on Linux

Push the test changes to a branch. Keep the pull request in draft.
Supply one to five Cargo suite names, separated by spaces. To preserve
Mac observations, the recorder refuses a Rust `cfg` branch on `target_os`
or a Darwin or macOS marker in saved answers. Comments about the Mac are safe.
The hosted controls use the suite selection loop and the staging step.
Both platform examples must fail with exit 2. All four machine paths must
stop staging before it reports a result. Stop recording on any missed case.

```sh
branch=$(git branch --show-current)
gh workflow run ci.yml --ref "$branch" -f part=record-steps -f suites="step_one_reader step_rust28e_salt"
```

The **Record step answers** run uses a standard Linux runner and read-only
repository access. It never pushes. It checks the names against the
[recorded suites](rust-migration.md#adding-a-recorded-suite), runs the
pinned Python recorder twice in fresh folders and compares the bytes.
The interpreter, model guard and legacy archive writer come from that same checkout.
A missing guard or writer stops recording before Python setup.
The step pin lives in `config/step-oracle-pin.txt`.
In the pinned tree it moves the two peer source paths that `peer status`
prints to where they are now, or stops if they are not there.
It then replays those suites without a virtual environment or Python on
`PATH`. On Linux, `strace` checks child processes for direct Python calls,
including absolute paths. Before replay, a synthetic Python child must
trigger exit 64 with the control label. The trace stays in temporary storage.
If the last line reports a PTRACE_LISTEN input/output error before the test summary, replay retries the affected suite once (#2919).
A failed test or panic prevents the retry. Both attempts must pass the trace checks.
Before upload, the recorder scans JSON keys and values for Linux and Mac
home paths and temporary folders. A match stops the entire batch. The error names only the file and
the number of affected strings.

Use `-f suites=oracle-drivers` to verify the standalone fixture recorders.
The job runs the drivers from the step pin and compares the generated files
with the committed fixtures. It preserves the two inbox files' JSON layout
and ignores the day-log response's file clock, as the Rust replay does.
Other fixture bytes must match. It applies the jobs-search patch
only in the scratch checkout. The web, YAML and policy recorders keep the
separate historical pins that own their fixture formats. The driver job
also checks the frozen web fixture, replays the Rust fixture tests with
process tracing and runs the archive suite through the normal step recorder.

The work-lane walks use a Rust fixture runner for the catalog solutions.
They still check the web route, course order and saved progress. The web-action
census dispatches the exercise check against an empty catalog. Tests of
learner-code execution cover the practice interpreter separately.

Use the run ID from the dispatch link. Check that the run succeeded and
that its head matches your checkout. An unchanged suite prints
`<suite>: unchanged`. If all are unchanged, there is no artifact to fetch.
Otherwise download the changed JSON files into an empty temporary folder.
For example, to review one changed answer, set `run` to the run ID and use

```sh
gh run view "$run" --json headSha,conclusion
answers=$(mktemp -d)
gh run download "$run" -n step-answers -D "$answers"
file=crates/cbcli/tests/common/oracle/step_one_reader.json
diff -u "$file" "$answers/step_one_reader.json"
```

For a new suite compare against `/dev/null`. After review, copy only the
approved files into `crates/cbcli/tests/common/oracle/`, stage each by
name and commit. The artifact expires after seven days. If either pass
differs or replay fails, fix the suite before recording again.

A merge can leave two cases under one key in a recorded file, and JSON
readers keep only the last one.
The replay then reports `stale inputs` for a case that nobody changed.
`xtask/tests/gate_inputs.rs` fails in `gate-tests` and names the file and the
key.
It reads every `*.json` file under any folder named `tests`, tracked or not yet
added, and skips ignored files.
A file there that is not valid JSON fails too.
JSON files outside a `tests` folder are not checked.
Delete the stale copy.

## Safety rules

Keep every rule when you change a workflow.

- Use only the standard runners `ubuntu-24.04` and `macos-15`. Never a larger runner.
- Use no repository secret.
- Never use the `pull_request_target` trigger. A fork pull request must get a read-only token.
- Keep workflow-level `permissions` read-only (`contents: read`, plus `actions: read` and `checks: read` where a gate reads runs). Only a job that publishes a release or files a drift issue gets the one write scope it needs (`contents: write` on `release-on-need` and the `upload` job of `release-program`, plus `actions: write` on `release-on-need` to start it, `issues: write` on `career-ops drift`).
- Never upload logs or traces. Only two jobs may upload artifacts: the manual step recorder, and the build job of `release-program.yml`, which hands the program and its checksum to the upload job for one day.
  The [step recorder](#record-step-answers-on-linux) in `ci.yml` uploads
  changed synthetic answers only.
- Never copy `private/`, a real `.env`, or the owner's private-pattern file to a runner.
- Pin every action to a full 40-character commit SHA, with the version in a trailing comment.
- Install a tool from a release only with a pinned version and a checked SHA-256. Never `curl | sh`.

### Native release pattern check (#303)

- **Hypothesis**: S1 can count matching lines in the selected files, names and commit message using a pipe. No pattern or matching line may appear in arguments, child environments or diagnostics.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test release_pattern --test release_tree` against synthetic histories. Compare status, count and note with `scripts/public-readiness.py` at `2160f5d96`. Exercise exclusions, binary files, invalid expressions, repeated matches, old commits and an empty pipe.
- **Success**: 100% agreement, 0 missed lines and 0 disclosures.
- **Pivot**: Keep the script active and revise on 1 mismatch, leaked value or missed match.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The standalone `release-tree --pattern-check` action reads an expression from
standard input. A trusted caller must supply it through a pipe. The tool never
loads a settings file or accepts an argument or environment value as a pattern.
A missing or empty input fails closed. Use `--tree <commit>` to select a revision
or `--released` for a release commit. The JSON contains only S1 status, count and
a fixed note. Exit 0 means no hits, 1 a finding or check failure, and 2 an input
or tree error. The hosted release script remains the entry point.

### Owner publication checks (#303)

- **Hypothesis**: Rust can match the checkout scan (S2) and publication guards (S14) without posting or exposing scan output.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test release_tree --test release_guards`. Compare the two status, count and note triples with `scripts/public-readiness.py` at `8553b676a`. Use synthetic Git repositories with clean, edited and staged files, unsuccessful scans, missing tools and incomplete guards.
- **Success**: 100% agreement, 0 posted messages, 0 guard executions and 0 exposed scanner or configuration values.
- **Pivot**: Keep the script in control and revise on 1 mismatch, missed guard, disclosure or unintended execution.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

From the root of a **trusted checkout**, run
`cargo run --locked -p careerbrew-xtask --bin release-tree -- --owner-guards`.
Add `--tree <commit>` to select a revision or `--released` for a release commit.
S2 checks the working tree and index before running the tracked executable
`scripts/leak-check.sh`. S14 reads the text guard, push list and pre-push hook
without executing them. The JSON contains each status, count and note.
Exit 0 means both passed, 1 means a check did not pass and 2 means a request
or tree error. This mode cannot approve a release. The hosted gate stays unchanged.

### Native plugin-name and owner-place checks (#303)

`release-tree --owner-words` answers S16 and S20 on the owner's Mac.
It runs the checkout's CLI and prints counts only, never a word it searched for.
With `CAREERBREW_HOME` set both are `unmeasured`; `--allow-home-override` reads that folder on purpose.
The hosted workflow stays on the script.
The port status is in [rust-migration.md](rust-migration.md#public-readiness-port-planted-faults-303-2026-12-22).

### Native release tree (#303)

From the repository root, try `cargo run -p careerbrew-xtask --bin release-tree -- --released --list-dangling` to list files that refer to excluded paths. Use `--tree <commit>` to select a committed snapshot. Omit `--released` only for an input that still contains excluded files.

Other actions are `--tree-hash`, `--release-tree-id`, `--list-binaries` and `--write-release-tree <dir>`. Export needs a new or empty directory. The native tool refuses a symlink as the output folder and rejects non-UTF-8 paths. It never runs owner checks or publishes a release. Keep the existing readiness workflow for the full review.

- **Hypothesis**: Rust can select and export the same release tree and preserve its review hash, binary inventory and dangling path list without reading the working copy. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test release_tree` on synthetic Git trees with stale and case-sensitive rules, keep exceptions, binary content, relative links, invalid refs, dirty files, released mode and occupied outputs.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/public-readiness.sh` and `tests/unit/test_public_readiness.py`. This component leaves dispatch unchanged.
The tests now live in `xtask/tests/public_readiness.rs` and drive the same script.
Resource measurements wait for the hosted migration batch.

### Native release tree checks (#303)

- **Hypothesis**: Rust can report the same binary inventory, secret scan, project link and dangling link findings as the public readiness script. The metric is agreement on the four machine results, with no automatic approval of the manual binary review.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test release_tree` compares status, counts and notes with S7, S11, S13 and S21 on synthetic Git commits. Include changed hashes, unknown provenance, malformed rows, embedded metadata, broken compression, scan errors, symlinks and excluded files.
- **Success**: 100% agreement on the registered cases and 0 lost negative controls, exposed scanner output or automatic signatures.
- **Pivot**: 1 mismatch, disclosure or missed defect blocks the switch. Keep the hosted script and revise the checker.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline d758b421251fce030087cd76cc736e8ba22d3cf0 uses `scripts/public-readiness.py`. Compare only the four machine results. A clean inventory stays unsigned. The hosted migration batch measures CPU and RSS.

Run `cargo run --locked -p careerbrew-xtask --bin release-tree -- --released --audit`
from a release checkout. Add `--tree <commit>` to check another commit.
Omit `--released` for a source commit with files to exclude.

The JSON maps each check to its status, count and note. S3 checks the
authorship and repository links in the commit against file names and
text. It counts a file at most once. The optional `PUBLIC_READINESS_ACCOUNT`
applies to this invocation only. The audit never reads the local login name.
The hosted script still owns the release-mode checks. S7 checks
binary provenance, hashes and PNG or WAV contents. S11 runs gitleaks
against the selected blobs in a temporary folder. It scans a symlink's
text without following the link. S13 counts files that mention project
issue or pull request links. S21 counts files with references to omitted
paths. Exit 1 means a finding or a failed check. Exit 2 means the request
or tree could not be read. Exit 0 covers only these machine checks.
Manual review stays unsigned, and the hosted gate still runs the script.

#### Verify recorded release reviews (#303)

- **Hypothesis**: Rust can verify all seven recorded reviews against the selected commit without signing any review or overriding a binary inventory failure.
- **Measurement**: Compare `heavy-run cargo test --locked -p careerbrew-xtask --test release_reviews` with the Python verifier on synthetic Git histories. Compare status, count, note, output bytes and exit status. Check that the working tree stays unchanged.
- **Success**: 100% agreement on all seven results, zero false passes, zero writes and zero disclosed record contents. Keep the Python gate and tests until complete readiness parity (455 tracked files at `313bd8fef`).
- **Pivot**: Keep gate dispatch unchanged and revise the candidate on one mismatch, unreported finding, write or disclosure.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998). The review format and results at `313bd8fef` (2026) define the reference.

Use `cargo run --quiet --locked -p careerbrew-xtask --bin release-tree -- --review-status`
to verify review records at HEAD. Use `--tree <commit>` to select another
revision. The result covers S4 through S9 and S18. An invalid file fails all
seven reviews. Missing records, outstanding findings and stale tree hashes
fail their own reviews. A binary inventory problem still fails S7.

This read-only command returns 0 for seven passing reviews, 1 for a failed
review and 2 for invalid arguments or an unreadable tree. It grants no
release approval. The public audit still treats a clean inventory as unsigned.

## What the hosted gate cannot check

One check stays local.

**The private pattern.** The owner's private-pattern file lives only on the owner's machine. So the
private-pattern leak check runs only in the local git hooks. The hosted gate
still runs the repo's own privacy scan (`scripts/leak-check.sh`) and gitleaks.

## Approved pictures on the Linux runner

`local-gate` compares every screen of the visual tests (US-75) with
its `*-linux.png` picture, with no pixel of slack (`maxDiffPixels: 0`). The
workflow sets `CAREERBREW_VISUAL_PICTURES=hosted` for that. The pictures are
drawn on the same runner image, so the same fonts draw and compare. They are
the only approved set: no Mac draws or compares a picture. A hosted macOS
runner draws each screen 50 to 160 pixels off (run 43493131555: 176 of 196
visual tests failed that way), so the nightly macOS run checks only that
every story has its pictures and that Playwright lists every visual test. No
macOS job runs on a pull request or a push. The darwin set
that a developer Mac used to draw was removed on 2026-12-02 (issue #494).

- **Draw or redraw them**: the manual workflow
  [`visual-pictures.yml`](../.github/workflows/visual-pictures.yml), then
  `scripts/visual-pictures.sh fetch <run-id>`. Steps: [`docs/web.md`](web.md),
  "Linux pictures". The workflow uploads no artifact: it prints each new or
  changed picture in its log as base64 with a SHA-256. The pictures show
  synthetic test data only. All 204 pictures make a log of about 20 MB.
- **A failed comparison in the gate**: the Linux e2e part then runs
  `scripts/visual-pictures.sh failures`, which prints each failed test's
  actual, expected and diff picture (base64, with a SHA-256) and its page
  text (`error-context.md`) in the log, as `visual-failure-begin` blocks.
  No artifact, no trace. Decode a block with `base64 --decode`.
- **What drew the pictures** (the `visual-environment` lines of run
  43605737771, 2026-11-14): image `ubuntu24 20261111.127.1`, Playwright
  1.59.1, Liberation Sans (font version 137625) for text, DejaVu Sans Mono
  (155320) for code.
- **When every Linux picture fails at once**: the image got another font, or
  Playwright another Chromium. Start the drawing run with `-f update=all`,
  compare its `visual-environment` lines with the ones above, read the
  pictures, commit them, and update the lines above.

Measured on 2026-11-14 (task `hosted-visual-pictures`): three runs on three
runner machines drew the same pixels for all 196 visual tests (runs
43605737771, 43606212585 and 43606558768). A picture with 144 pixels painted
black on purpose failed a compare-only run (43606807817: `1 failed`, `105
pixels ... are different`). A drawing
run takes about 3 to 5 minutes.

### Native story and picture checks (#303)

Run `cargo run -p careerbrew-xtask --bin check-stories` from the root.
It reads declared command and skill sources, story criteria, goals,
router labels, visual specs and the approved Linux picture names.
Browser execution and picture approval still use the existing workflows.

- **Hypothesis**: Rust can reject incomplete stories, missing visual evidence and undeclared or unsafe agent workflows with the existing diagnostics. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test check_stories` on the checkout plus temporary stories, declarations and Linux pictures comparing status and output for missing views, skills, pictures, tests and workflow contracts.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/check-stories.py`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

## Read a failed run

1. Find the run: `gh pr checks <pr>` or `gh run list --workflow ci.yml --limit 5`.
2. Read the failing step first: `gh run view <run-id> --log-failed`.
3. Reproduce the step on your machine before you change code.
4. A macOS job that was cancelled at its time limit with no log got no runner.
   Read `gh api repos/{owner}/{repo}/check-runs/<job-id>/annotations`, then
   `gh run rerun <run-id> --failed`.

Wait for a run with `gh run watch <run-id> --interval 30`.

## Cost rule

This project never spends money. Standard runners are free for a public
repository. If the repository becomes private, turn the workflow off first:
a macOS minute on a private repository is billed as 10.

## Measure it

- Result time of the last runs: `gh run list --workflow ci.yml --limit 10 --json conclusion,createdAt,updatedAt`. Target: under 20 minutes (before the parallel parts: a median of 39 minutes for a push to `main`, 2026-11-14).
- Open-to-merge time: `gh pr list --state merged --limit 10 --json number,createdAt,mergedAt`.
  Measured on 2026-11-14: the two pull requests opened after the hosted checks became the
  merge gate (#73, #74) merged 39 and 47 minutes after they were opened, which is one hosted
  run plus the merge. A before-and-after median is not possible. Five pull requests merged
  earlier in the public history: two (#66, #68) were opened after their local full gate had
  passed, so their open-to-merge time (under 10 seconds) leaves out the wait; three (#69 to
  #71) built the hosted gate itself and stayed open for hours of that work. The wait that the
  hosted checks removed is the local one: local full-gate runs for one merge fell from 1 to 0,
  and a push fell from 12 to 16 minutes under load (`AGENTS.md`, Gotchas) to under 10 seconds.
- Runner labels of one run: `gh run view <run-id> --json jobs -q '.jobs[].labels'`. Only `ubuntu-24.04` and `macos-15` may appear.
- Owner step, once after the first week: read the billing page and confirm 0 paid minutes. An agent cannot see that page.

### Native CI planning checks (#303)

Run `cargo run -p careerbrew-xtask --bin ci-plan -- batch <pr>...`
to fetch main and the requested heads, reject ineligible PRs and list
the changed stories as JSON. This preflight stops before trial merges
or gates. It updates Git fetch metadata only. Use
`minutes --after <UTC timestamp> --count 20` in place of `batch <pr>...`
to measure a complete sample of pushes, or `--before` for the earlier window.

- **Hypothesis**: Read-only native planning can preserve batch refusals and runner cost reports without starting gates or merging work. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test ci_planning` on synthetic GitHub replies and Git histories comparing runner reports and batch preflight refusals, including moved tips, draft and closed PRs, gate file renames, cancellations, incomplete pushes and truncated windows.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/ci-minutes.py` and the preflight section of `scripts/batch-gate.sh`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

## Dependency caches

The compiled Rust, Cargo registry and Playwright browser caches restore on
pull requests and save only from the repository's default branch (#1164).
An exact Cargo or Playwright cache hit skips the save. A cold run skips both
restore and save in `gate-part.yml`.

After the first green `main` push with this policy, compare a pull request
that restores the Rust cache with a pre-change pull request. Use the same
Linux gate part and compare `Setup (scripts/setup.sh)` seconds and the number
of `Compiling` lines in that step. Use `gh run view <run-id> --json jobs` for
step times and `gh run view <run-id> --job <job-id> --log` for restore and
build logs. Track cache size with `gh api repos/{owner}/{repo}/actions/cache/usage`
and count waiting runs on the plan dashboard or with `gh run list --workflow
ci.yml --event push --branch main`.

For #911, cache locked Cargo crate downloads and uv dependencies. Run
Chromium setup only for e2e shards. Link the restored uv cache to its default
path because the offline Rust bootstrap clears the environment. Never restore build outputs or a test
verdict. The measurements below predate this change. They compared npm
plus uv and a compiled Rust cache. Recheck the smaller caches separately.


Measured on 2026-11-16 with `workflow_dispatch` runs of `ci.yml`: a warm arm
(caches on) and a cold arm (caches off). Each number is the mean seconds per
run, ± one standard deviation, summed over the 4 parts of one OS. A cache's
total is its restore step, its Post (save) step, and the install it speeds up.
`scripts/setup.sh` runs both `uv sync` and `npm ci`, so the uv and npm caches
are judged together.

Rule: keep a cache only if warm saves at least 10% of its steps' time and the
gap is larger than one pooled standard deviation.

| Cache | OS | Warm mean ± sd | Cold mean ± sd | n (warm + cold) | Decision |
|---|---|---|---|---|---|
| uv + npm (setup-uv, setup-node, `scripts/setup.sh`) | ubuntu-24.04 | 82.5 ± 5.7 s | 77.6 ± 5.8 s | 4 + 5 | drop: no measurable gain |
| uv + npm (setup-uv, setup-node, `scripts/setup.sh`) | macos-15 | 116.2 ± 16.5 s | 109.4 ± 4.3 s | 5 + 5 | drop: no measurable gain |
| Playwright browsers (cache step + `playwright install`) | ubuntu-24.04 | 97.8 ± 19.4 s | 112.6 ± 8.2 s | 4 + 5 | keep: saves 13%, gap 14.8 s vs pooled sd 14.1 s (close to the line) |
| Playwright browsers (cache step + `playwright install`) | macos-15 | 30.8 ± 5.4 s | 39.6 ± 2.1 s | 5 + 5 | keep: saves 22% |
| Rust build, Swatinem/rust-cache trial (cache step + native gate step) | ubuntu-24.04 | 509.5 ± 23.8 s | 429.4 ± 38.4 s | 4 + 5 (insufficient; decision unaffected) | not added: no measurable gain |
| Rust build, Swatinem/rust-cache trial (cache step + native gate step) | macos-15 | 740.2 ± 67.6 s | 718.2 ± 21.4 s | 5 + 5 | not added: no measurable gain |

Run ids: warm 43992340679, 43992348423, 43992355392, 43992362019, 43992368437
(primed by 43989268939); cold 44011221761, 44011224538, 44011227846,
44011231568, 44011235377.

Limits of this measurement:

- The ubuntu uv + npm and Playwright warm rows leave out run 43992355392: its
  e2e-2 part failed at gitleaks and skipped those steps, so its sums were partial.
- The ubuntu Rust warm row leaves out run 43992362019: its native gate failed
  early at the then-Python `exercises` step, not at a Rust step.
- Some other warm runs failed on steps that were not timed. Their timed steps count.
- Whether each warm restore was a hit or a miss was not recorded.
- The arms were not interleaved: all warm runs started first, the cold runs
  about an hour later, so runner load may differ.

Re-measure:

1. On a branch, restore what a cache needs:
   - Playwright: nothing; `-f cold=true` skips its cache step.
   - uv and Cargo downloads: `-f cold=true` skips both in gate-part.
   - npm: `cache: npm` and `cache-dependency-path: web/package-lock.json` on setup-node.
   - Rust: the trial step "Cache Rust build (trial)" in `gate-part.yml` at
     commit f3441ceff5fd, the head of warm run 43992340679
     (`Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0`, v2.9.3).
2. Run one warm priming run and discard it.
3. Run 5 warm and 5 cold, interleaved: `gh workflow run ci.yml --ref <branch>`
   and `gh workflow run ci.yml --ref <branch> -f cold=true`. Wait for each run to finish before starting the next.
4. List them: `gh run list --workflow ci.yml --event workflow_dispatch --branch <branch>`.
5. Read each step's times with `gh run view <run-id> --json jobs`. Log each
   restore's cache-hit output (`gh run view <run-id> --log`). Drop a run whose
   timed steps were skipped.

## No gate cache between hosted runs

`scripts/check.sh` skips a step whose inputs already passed, and keeps that
record in `.metrics/cache/`. A runner starts with that folder empty. The
workflow does not save and restore it with `actions/cache`.

The one result that crosses runs is the tree marker of a whole pull request run
("Which event runs which jobs"). It is keyed by the git tree, not by step inputs.

The step cache was measured on 2026-11-14 and stopped before any code:

- Only 12 steps may reuse a pass: `docs`, `activation-anchors`, `learnings`,
  `sources`, `stories`, `secrets`, `tasks`, `public-cards`, `card-code`,
  `web-lint`, `web-unit` and `web-build`. The other steps always run by design,
  because their inputs are not fully keyed (the list is at the top of
  `scripts/check.sh`; the reasons are in `AGENTS.md`, "Gotchas").
- In run 43571680438 (a push to `main`), those steps (11 at the time) took at most 29 seconds
  in each job. The times come from the log timestamps of the gate step:

| Part of the gate step | `ubuntu-24.04` | `macos-15` | May reuse a pass |
|---|---|---|---|
| `docs` to `tasks`, with `leaks`, `format`, `lint` | 4 s | 7 s | 6 of these 9 steps |
| `types` | 10 s | 13 s | no |
| `unit` | 357 s | 518 s | no |
| `public-cards`, `card-code` | 2 s | 2 s | yes |
| `exercises` | 204 s | 179 s | no |
| Rust steps | 350 s | 400 s | no |
| `web-types`, `web-lint`, `web-unit` | 18 s | 15 s | 2 of these 3 steps |
| `web-build` | 5 s | 5 s | yes |
| `e2e` | 824 s | 820 s | no |
| Whole job | 1824 s | 2011 s | at most 29 s (1.6% and 1.4%) |

- The task asked for a rerun at least 30% shorter. A full hit on every step
  that may hit saves under 2%, and the restore and save steps cost seconds
  too. So the cache step was not added.

Rules for a later try:

- A cached pass needs the same inputs. A step's key must cover every input:
  its files, the runner image and the tool versions. A pass on one image is not
  a pass on another. A step with unknown inputs always runs.
- Do not move a step off the always-run list to make a run faster. First
  qualify its runtime inputs, with a test that fails on a stale pass.
- GitHub scopes a cache entry by branch. A pull request reads its own entries
  and the entries of `main`. It writes only to its own merge ref, so a fork
  cannot change what `main` restores. Keep it so: no `pull_request_target`, and
  no workflow that saves a cache from fork code with a wider token.
- Never cache `private/`, a secret, or the owner's private-pattern file.
- `unit`, `exercises`, the Rust steps and `e2e` are 95% of the job. A faster
  hosted run must come from one of them.

## Remote build cache

Question (2026-11-27): can the hosted gate use a shared build cache, like the
Nx remote cache, for $0? Answer: yes, it can, but it would not make the gate
faster. Nothing was added.

The critical path was the `native (macos-15)` part. In four green pull-request
runs (45896537107, 45836895295, 45570876782, 45562329058) it took 1394 to
1995 s. Every other macOS part ended under 830 s. Its gate step, from the log
timestamps and cargo's `Finished` lines:

| OS | Gate step | Rust compile (clippy, test build, inventory) | Rust test binaries |
|---|---|---|---|
| macos-15 | 1324 to 1924 s | 111 to 180 s (6% to 10% of the same run) | 1048 to 1556 s (79% to 85%) |
| ubuntu-24.04 | 980 to 1289 s | 92 to 129 s (9% to 11% of the same run) | 744 to 1014 s (75% to 79%) |

- A perfect cache (every crate a hit, a restore that takes no time) saves at
  most the compile share: 6% to 10% of the macOS gate step in each run (180 s
  of 1924 s at most). On macOS, the critical path, that is at or under the 10%
  rule in "Dependency caches" before any restore time, and a real restore of
  `target/` costs part of it back. Linux reaches 11%, but Linux parts end first.
  The Swatinem/rust-cache trial on 2026-11-16 also showed no gain.
- A cached test pass is not allowed: `rust-test` always runs (see "No gate
  cache between hosted runs").
- The time goes to `cargo test --all` running its test binaries one after
  another. Measure the parallel split in issue #305
  against the slower Rust job, so moving time out of `native` alone cannot
  count as a speedup. Use the nightly summary now that PRs run on Linux.

The free options, scored:

| Option | Cost | Limits | Needs from the owner | Data leaves GitHub | Verdict |
|---|---|---|---|---|---|
| `actions/cache` (or Swatinem/rust-cache on it) | $0 for a public repo | 10 GB per repository; old entries go first | nothing | no | works; no gain (trial 2026-11-16, and the table above) |
| sccache with its GitHub Actions backend | $0 | the same 10 GB; one entry per compiled crate | nothing | no | the best free choice if compile time grows past 10% of the part; not today |
| sccache or an S3 cache on Cloudflare R2 | $0 in the free tier (10 GB-month, no egress fee) | R2 free-tier operation limits per month | a Cloudflare account, a bucket and an API token saved as a repository secret | yes, build outputs go to Cloudflare | not worth an account: same gain as the GitHub backend, and fork pull requests get no secrets, so they would build cold |
| Bazel or Turborepo remote cache on a free host | $0 at best | the host's free tier | an account, a server or a token, and a move of the gate to Bazel or Turborepo | yes | no: a rewrite of the gate for a cache that saves under 10% |
| Nx Cloud free plan | $0 | the free plan's credits | an Nx Cloud account and an Nx workspace | yes | no: careerbrew is not an Nx workspace |

What a shared cache gives the owner's Mac: almost nothing. The Mac's own
`target/` folder is already warm between builds, and tests run only on the
hosted checks. Sending local build outputs to a cloud cache is a new data exit,
and the gate's rules forbid caching anything from `private/`.

Re-check when the compile share passes 10% of the `native (macos-15)` gate
step. Measure it with the same log read: sum cargo's `Finished` times, and
compare with the time from the first `Running` line to the last
`test result:` line (`gh run view --job <job-id> --log`).

## Branch rule on `main`

On 2026-12-14 GitHub listed only `local-gate` as required; `gate (macos-15)`
was removed from branch protection that day (issue #880). Never make
`nightly (macos-15)` required. Verify with
`gh api repos/{owner}/{repo}/branches/main/protection/required_status_checks --jq .contexts`.
Keep this check on every PR, including docs-only changes. The release
workflow still checks the main push and all reported jobs.

## Action updates

`.github/dependabot.yml` opens a weekly pull request when a pinned action has
a newer release. Review the release notes, then merge on green checks.

## Change an action version by hand

Get the commit of a release tag, then replace the SHA and the comment:

```bash
gh api repos/<owner>/<action>/commits/<tag> --jq .sha
```

## Runner allocation: Linux only (issue #880, 2026-12-15)

- Hypothesis: when no job on a `pull_request`, `push` or `merge_group` trigger asks for a macOS runner, pull-request runs never queue on the account's 5 macOS slots, and the time from push to all checks finished drops below 15 minutes at the median.
- Measurement: `no_pr_or_push_job_names_a_macos_runner` in `xtask/tests/gate_parts.rs` (0 offending jobs); the runner labels of a pull-request or push run (`gh run view <run-id> --json jobs -q '.jobs[].labels'`); `gh api -X GET repos/{owner}/{repo}/actions/runs -f status=queued --jq .total_count` in a busy hour.
- Success: 0 macOS jobs on the pull-request and push path; queued runs stay under 20 with 10 pull requests open; no required check names a macOS runner.
- Pivot: if the nightly job catches a macOS-only regression on `main` more than once a week, add a narrow Darwin test to the local gate. Do not put macOS back on the pull-request or push path.
- Anchor: GitHub Docs, "Usage limits, billing, and administration" for GitHub Actions, 2025, https://docs.github.com/en/actions/administering-github-actions/usage-limits-billing-and-administration (macOS: 5 concurrent jobs, 10x minute multiplier).

It finishes two earlier steps. The 2026-12-12 experiment kept one Darwin
smoke job per ready pull request and the full macOS matrix on every push to
`main` (baseline run `48939121131` used four macOS jobs; it also split the
Linux Rust tests into the package groups that stay). #911 took macOS off
pull requests; #880 takes it off pushes too.

## Dev build folder size (#2272)

The dev and test profiles keep line tables only for the workspace crates (`debug = "line-tables-only"` in `Cargo.toml`).
A panic and a backtrace still name the file and the line.
A debugger shows no variables or types.
For one debug session, build with `CARGO_PROFILE_DEV_DEBUG=2`.
Registry crates keep no debug info, as before.

Measured on macOS on 2026-12-25, after `cargo build --locked -p careerbrew-cli --bins --tests` (KiB; no test ran):

| Setting | `target` | against full debug | programs | `incremental` | clean build | rebuild after `touch src/lib.rs` |
|---|---:|---:|---:|---:|---:|---:|
| full debug info | 8,365,872 | 0% | 3,409,284 | 3,724,140 | 165 s | 47 s |
| line tables (now) | 7,380,160 | -12% | 3,262,740 | 3,120,640 | 148 s | 48 s |
| line tables, `CARGO_INCREMENTAL=0` | 4,845,984 | -42% | 3,208,168 | 0 | 136 s | 86 s |
| no debug info | 6,458,508 | -23% | 3,031,444 | 2,600,008 | 183 s | 49 s |

The goal of a 40% smaller folder was missed with line tables alone (12%), and is reached (42%) with incremental compilation off.
The repository keeps incremental compilation on, because without it the rebuild after one edit was 80% slower.
In a checkout that builds once and is then thrown away, export `CARGO_INCREMENTAL=0`.
The machine was loaded (load average 60 to 128), so read the times as rough.

## Runner minutes per PR (#1028)

One pull-request run used 144.4 runner minutes in its six Linux parts
(run 49778617987, 2026-12-16). The owner decided on 2026-12-16: no paid
runners; make the tests faster.

| Part | Job minutes | `scripts/setup.sh` | Gate step | Largest cost in the gate step |
|---|---:|---:|---:|---|
| `native` | 52.2 | 4.2 | 47.5 | Rust test binaries: 43.2 |
| `xtask` | 33.5 | 4.2 | 28.8 | Rust test binaries: 26.8 |
| `new-user` | 15.6 | 3.2 | 12.0 | one test binary: 10.1 |
| `e2e-1` | 15.5 | 3.7 | 11.1 | US-72 (one browser worker): 11.1 |
| `checks` | 14.5 | 3.2 | 10.7 | `unit`: 10.0 with 2 workers |
| `e2e-2` | 13.2 | 3.2 | 8.8 | 67 stories, 2 at a time |
| **Total** | **144.4** | **21.7** | **118.9** | |

What the logs showed:

- Three test binaries used 31.3 of the 80.1 Rust test minutes:
  `step_rust28c_ready` (693 s), `step_rust28b_newuser` (608 s) and
  `step_rust29a` (579 s). Each one runs `machine ready` with a plugin's terms,
  so the native privacy scan reads every tracked file.
- The native scan ran from a dev build with no optimization. A test that runs
  two Python scans with a plugin's terms ended in 41 s. In the slow tests, one
  native scan took about 160 s or more.
- `cargo test` runs one test binary at a time. While one slow scan ran, the
  other CPUs of the runner had no work.
- `scripts/setup.sh` builds the release CLI in every part: about 3.9 minutes
  each time. This is the largest cost that this change leaves (issue #1040).
- A new push already cancels the older run of the same pull request (the
  `concurrency` group in `ci.yml`).

What changed:

- `Cargo.toml` builds `careerbrew-setup` (the scan) and `unicode-normalization`
  with `opt-level = 2` in the dev profile. Every other registry crate builds
  with `opt-level = 1` and no debug info. The test profile inherits all of it.
  Debug assertions and overflow checks stay on, so the tests check the same
  things. The first local build after this change compiles the registry crates
  again, and a debugger shows no source lines inside a registry crate.

What was tried in the first hosted run (49805143794) and removed:

- Every registry crate at `opt-level = 2` with debug info. The compile steps of
  the three Rust parts grew from 6.8 to 16.1 minutes (137% more). With
  `opt-level = 1` and no debug info they took 9.6 minutes (41% more).
- `UNIT_JOBS=4` on Linux. The unit step took 681 s in that one run. With 2
  workers it took 600 s before the change, and 753 s and 1026 s after it. The
  runs differ in runner speed and in the profile, so this is not a clean
  comparison. 2 stays until issue #1040 measures it.

What was tried on 2026-12-25 and removed (issue #2014):

- `careerbrew-vault`, which reads all YAML, at `opt-level = 2`. The goal was a
  `native-cli` test time that is 15% shorter. The two runs with the change
  (51711666372 and 51750039868) took 933 s and 1061 s, 997 s on average. Six
  runs of the same day without it took 1037, 1068, 1091, 1170, 1281 and 1533 s,
  with a median of 1131 s. That is 12% shorter, less than the goal and less than
  the normal difference between two runs. To make this part faster, split it
  (issue #2061).

`E2E_JOBS` stays 2: the browser stories assert load times.

Result from five consecutive green Linux PR runs after #1042. All six parts
completed in each run. The table shows job minutes. Compute the median for
each column from the unrounded seconds.

| Run | `checks` | `native` | `new-user` | `xtask` | `e2e-1` | `e2e-2` | Total | Longest |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 49997002023 | 15.4 | 30.6 | 8.2 | 33.7 | 15.5 | 13.6 | 117.0 | 33.7 |
| 49994946106 | 14.0 | 21.2 | 6.7 | 31.9 | 15.0 | 17.3 | 106.0 | 31.9 |
| 49988895668 | 12.7 | 22.3 | 10.2 | 36.4 | 16.0 | 17.1 | 114.8 | 36.4 |
| 49988375465 | 15.4 | 31.4 | 7.1 | 24.1 | 19.6 | 16.1 | 113.7 | 31.4 |
| 49985816806 | 12.3 | 24.7 | 10.4 | 35.6 | 16.5 | 16.0 | 115.5 | 35.6 |
| **Median** | **14.0** | **24.7** | **8.2** | **33.7** | **16.0** | **16.1** | **114.8** | **33.7** |

- The median total fell from 144.4 to 114.8 minutes (21% less). The median
  longest part fell from 52.2 to 33.7 minutes (35% less).
- In run 49825431445 the three scan binaries took 38 s, 45 s and 27 s,
  with the same pass counts (8, 6 and 10). All Rust test binaries fell
  from 80.1 to 35.8 minutes (55% less).
- The `checks` part ranged from 12.3 to 15.4 minutes in the five-run sample.
  The `unit` step builds single crates in the dev profile and still uses
  two workers. Issue #1040 tracks a controlled worker comparison.

Pre-registered before the first hosted run of this change:

- **Hypothesis**: Faster PR feedback for the same tests. The six parts fall from 144.4 to 115 runner minutes or less (20% or more), and the longest part from 52.2 to 36 minutes or less.
- **Measurement**: `gh run view <run-id> --json jobs`; sum the six `part` jobs and read the longest. Compare the pass counts of the three scan binaries with the baseline log.
- **Success**: sum of 115 minutes or less, longest part 36 minutes or less, and the same count of passed tests in `step_rust28c_ready` (8), `step_rust28b_newuser` (6) and `step_rust29a` (10).
- **Pivot**: if one of the three scan binaries still takes over 300 s, the unoptimized scan is not the cause. Remove the profile lines and profile one scan first.
- **Anchor**: The Cargo Book (2025), [Profiles: Overrides](https://doc.rust-lang.org/cargo/reference/profiles.html#overrides); baseline run 49778617987.

The issue's target (60 minutes, longest part 20) needs more than this change.
The next steps, with their measured sizes, are in issue #1040.

### Follow-up experiment (#1040)

- **Hypothesis**: Reusing compiled registry crates gives faster PR feedback with the same tests. The six Linux jobs spend at least 10% less time on setup plus gate execution after counting cache restore and save.
- **Measurement**: Run five Linux samples per arm after priming the cache. Read every job and step from `gh run view <run-id> --json jobs`. Sum the six part durations and record the longest per run. For cache economics, add the setup, gate, restore and save steps, and record exact cache hits from the logs.
- **Success**: The warm median for those steps is at least 10% below the control median, with a gap larger than one pooled standard deviation and the same tests passing. The campaign targets a median total of 60 minutes or less and a median longest part of 20 minutes or less.
- **Pivot**: If savings are below 10% or within one pooled standard deviation, drop the cache and measure eliminating an unused release build. If the median total is above 100 minutes after setup, xtask and Rust group changes, evaluate the affected-only Rust gate from #1040.
- **Anchor**: Issue #1040, the November 16 trial in [Dependency caches](#dependency-caches), and baseline run 49778617987.

The Linux workflow uses the cache by default. Set `-f rust_cache=false` on
a manual dispatch for a control with the other dependency caches enabled.
`cold=true` disables all dependency caches. The
[pinned Rust cache action](https://github.com/Swatinem/rust-cache/tree/d1527c8f67ef9af357290475d4af4b0fab8f12e0)
keys compiled dependencies by the Rust environment and Cargo manifests.
Each part also keys the runner image and its own workload. The cache action
disables incremental compilation. The gate rebuilds workspace crates and
runs all tests in both arms.

Public readiness uses a separate compiled dependency cache (#3235).
Only main saves it. Pull requests restore it for the locked `release-tree` build.
The key includes the platform, runner image, lockfile and toolchain.
The job still fetches the locked sources for licence checks and excludes workspace crates and Cargo tools from the cache.

| Arm | Run IDs | Median runner minutes | Median longest part | Median setup + gate + cache |
|---|---|---:|---:|---:|
| Control | 50005797310, 50013943119, 50015645487, 50015654575, 50015663962 | 109.67 | 30.08 | 106.33 |
| Warm | 50013937783, 50015640935, 50015650236, 50015659113, 50015667857 | 93.82 | 25.23 | 90.63 |

All runs used the same revision. Priming run 50005792295 populated six
cache entries (2.46 GB) and is excluded. The warm median saved 15.70 minutes
(14.8%) in the measured steps. The pooled standard deviation was 3.99 minutes.
Run 50015640935 uses its successful browser shard rerun. The first attempt
failed on the source-health version assertion at
`web/e2e/live-source-health.spec.ts:38`. The same focused test passed on the
unchanged base. The table measures one successful pass per gate part.

### Release build experiment (#1040)

- **Hypothesis**: The native and new-user parts finish sooner when setup skips their release CLI build. Their Rust test runners build the binaries they exercise. The checks and browser parts still build the release CLI.
- **Measurement**: Compare the sum of the native and new-user setup durations in `gh run view <run-id> --json jobs` with the cache-disabled control at run 50005797310. Compare Rust passed, ignored and filtered counts from the job logs. Check the other four parts for the release build receipt.
- **Success**: The two setup steps save at least 240 seconds in total. The native and new-user parts still pass all 1,022 selected Rust tests and all other jobs pass.
- **Pivot**: A saving below 120 seconds, a changed test outcome, or any dependency on the release executable calls for restoring the build in the affected part.
- **Anchor**: Issue #1040 and cache-disabled control run 50005797310.

Run 50019019836
reduced the two setup steps from 396 to 29 seconds (367 seconds saved).
The native part passed 1,014 tests and the new-user part passed 8, matching
the control's selections. The other four parts kept their release build.

### Parallel xtask experiment (#1040)

- **Hypothesis** — Running xtask tests across binaries uses more of the Linux runner and shortens the longest part. Keep the same tests and run doctests separately.
- **Measurement** — Compare the xtask job, setup step and gate step in `gh run view <run-id> --json jobs`. Compare passed and ignored counts with a cache-disabled Cargo run on the same source. Read any failing assertions in the job log.
- **Success** — The xtask job takes at most 20 minutes at the median, with the same 809 passed tests and one ignored test as control run 50005797310.
- **Pivot** — Drop parallel execution if a test depends on binary-level ordering, an assertion becomes unreliable, or the median job saves less than four minutes.
- **Anchor** — Issue #1040 and the [nextest runner reference](https://www.nexte.st/docs/running/).

Run 50029134182
passed 809 tests across 98 binaries. It skipped the same ignored test and
ran Cargo doctests separately. The job took 26m 44s, down 2m 58s from
run 50019019836. Some tests took longer while running in parallel.
The rust22 candidate test took 250 seconds versus a recent 103-second
median for its Cargo test binary. The trial fell below the four-minute
saving line, so xtask uses Cargo.

### Workspace split experiment (#1040)

- **Hypothesis** — Selecting the CLI package in its own part keeps its tests together with the new-user tests and avoids building the whole workspace test suite twice. The remaining workspace part runs the existing Rust checks.
- **Measurement** — Compare the combined job minutes and the longest job of the two Linux workspace parts with the native and new-user jobs from cache-disabled run 50019019836. Sum Rust test result counts and confirm that nightly still runs all its original groups.
- **Success** — Both workspace parts take 20 minutes or less, their combined time falls by at least two minutes, and they pass the same 1,022 Rust tests.
- **Pivot** — If one workspace part still takes over 20 minutes or the combined time rises by two minutes, inspect the per-binary timings before changing the split again.
- **Anchor** — Issue #1040 and release-skip control run 50019019836.

In cache-disabled run 50036998565, the library part took 9m 24s and the
CLI part took 16m 20s. Together they passed 290 and 732 tests with no name
filters. Both parts met the 20-minute line. Their combined time rose by
67 seconds from the release-skip control.

### CLI test runner experiment (#1040)

- **Hypothesis** — The CLI suite can run tests from multiple binaries at once. Its integration tests use the CLI binary Cargo builds, so the CLI job can also skip building xtask's companion binaries.
- **Measurement** — Compare the cache-disabled CLI part with run 50036998565. Read the gate step, nextest totals and Cargo doctest receipt. Track slow test timings from the job log.
- **Success** — The CLI job takes 12 minutes or less and runs all 732 tests, with the same doctest outcome.
- **Pivot** — Restore Cargo execution if the job saves less than two minutes, test coverage changes, or parallel execution introduces failures.
- **Anchor** — Issue #1040. In run 50036998565, `references` took 111 seconds in the library part. The CLI binaries `step_rust28l`, `step_rust28c` and `step_rust20` took 49, 48 and 44 seconds.

Run 50040652903
passed all 732 CLI tests across 60 binaries and ran the Cargo doctest step.
The CLI job took 12m 44s, saving 3m 36s against run 50036998565. The saving
cleared the two-minute pivot line. The same run's second browser job
failed on the source-health version assertion at
`web/e2e/live-source-health.spec.ts:38`.

### Browser suite split experiment (#1040)

- **Hypothesis** — Putting half of the functional browser suite in each e2e job reduces the longer job without dropping a spec. Keep an isolated seeded server for each story and run the route-owner error probe once.
- **Measurement** — Compare the two e2e jobs and the US-72 story durations in the hosted logs. Use Playwright discovery identities to compare both shards with the unfiltered suite. The cache-disabled baseline run 50036998565 took 15m 21s and 12m 57s.
- **Success** — Every discovered identity runs once in the two US-72 stories, with 0 skips or retries. The longer e2e job takes at most 15 minutes and the two jobs add at most one minute to their combined time.
- **Pivot** — A missing or duplicate test blocks the split. If a test depends on another spec's seed writes, isolate its fixture before using it in a separate shard.
- **Anchor** — Issue #1040 and [Playwright file-level sharding](https://playwright.dev/docs/test-sharding#balancing-shards).

Run 50048436689
passed both e2e jobs. The US-72 stories took 593 and 183 seconds. The jobs
took 15m 28s and 11m 59s, saving 51 seconds together. The longer job missed
the 15-minute line. The story weights now reflect these measured durations.

### Historical Python unit workers experiment (#1040)

- **Hypothesis** — Four pytest workers shorten the checks job on Linux. Building shared dev binaries once may also save time otherwise spent on Cargo calls inside tests.
- **Measurement** — Run each of three arms on five fresh Linux runners using the full checks part. Use two workers, four workers, and two workers after a shared dev build. Collect the pytest time and test counts from the logs and the job and step durations from `gh run view <run-id> --json jobs`. Charge the prebuild step to its arm. Keep compiled-dependency caching off for every arm.
- **Success** — The chosen arm saves at least 10% at the median for pytest plus any shared dev build. The full checks time holds or falls and the same tests pass in every sample.
- **Pivot** — Keep two workers if neither arm clears the improvement line or either introduces new failures.
- **Anchor** — Issue #1040. The five earlier cache-disabled controls used two workers with a median pytest time of 540 seconds.

Run 50066243643
passed all 15 checks jobs. Each sample ran 4,819 passing and 3 skipped
pytest cases. Times below are medians in seconds.

| Arm | Samples | Pytest | Pytest plus prebuild | Gate plus prebuild | Checks job |
|---|---:|---:|---:|---:|---:|
| Two workers | 5 | 531.47 | 531.47 | 616 | 835 |
| Four workers | 5 | 422.30 | 422.30 | 504 | 728 |
| Two workers plus dev prebuild | 5 | 461.50 | 593.50 | 670 | 901 |

Four workers saved 20.5% in pytest and 107 seconds for the whole job.
Linux `checks` uses four workers. macOS keeps two. The median dev build
cost 132 seconds and raised the median combined time by 62.03 seconds.

### Web-only pull request routing experiment (#1040)

- **Hypothesis** — A change wholly under `web/` needs the checks and browser jobs. Skipping the three dedicated Rust parts saves runner time while changes outside `web/` retain full coverage.
- **Measurement** — Run `cargo test --locked -p careerbrew-xtask --test gate_parts`. Exercise the real diff classifier and required check on synthetic Git trees and job results. Compare scheduled parts with the full Linux path.
- **Success** — Schedule 3 fewer Linux parts for web-only pull requests, with 0 dropped parts for mixed changes, pushes to `main`, scheduled CI, and macOS nightly.
- **Pivot** — Keep the full PR gate if a failed diff or an outside path can skip a Rust part, or if skipped required jobs can produce a green summary on a full run.
- **Anchor** — Issue #1040, step 6.

The workflow tests exercise the diff classifier and required-check shell
code on synthetic Git histories and job outcomes. The web-only route
keeps three Linux parts. Unknown paths, cross-directory renames and mixed
changes retain all six, and a failed classification stops the required check.

## PR runner time experiment (#911)

- **Hypothesis**: Faster PR feedback. How much runner time does each push use? Removing duplicate setup and routing prose changes separately should cut median job-minutes per push by 30%.
- **Measurement**: `cargo run -p careerbrew-xtask --bin ci-plan -- minutes --before 2026-12-15T03:39:50Z` and `cargo run -p careerbrew-xtask --bin ci-plan -- minutes --after MERGE_TIME` over 20 completed PR pushes per window. Include cancellations.
- **Success**: At least 30% below the 97.175 job-minute baseline with all tests retained.
- **Pivot**: Below 10% savings, report the expensive jobs and stop. Reject any loss of test coverage.
- **Anchor**: GitHub Actions (2026), `gh run view 49446322845 --json jobs`, job start and end times.

Replace MERGE_TIME with the UTC merge timestamp. Run the second command
once the first 20 pushes finish, within 200 PR workflow runs. The baseline
uses the last 20 completed pushes as of the snapshot, including cancelled
work. Group each branch and head SHA once, summing repeat events. Count
jobs with steps, excluding skips. Sum elapsed job seconds before dividing
by 60. Queue time and manual measurements are outside this metric.

| Workflow | Median jobs before | Median minutes before | Scheduled jobs after (code / docs) |
|---|---:|---:|---:|
| CI | 8 | 96.417 | 8 / 2 |
| public-readiness | 1 | 0.750 | 0 / 0 (included in CI) |

The two workflow medians need not sum to the median per push. On a full
ready PR without cancellations the count drops from 10 to 8. The six
Linux parts remain. The old macOS smoke and its summary no longer run.

### Native browser checks (#303)

- **Hypothesis**: Rust can handle the browser retry lock and verify every US-72 test identity without losing a refusal or changing a receipt.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test browser_test_receipts --test install_checks --test native_dispatch` before and after removing the Python helpers. Compare status, output, exact receipt bytes, and blocking under a synthetic POSIX writer. Count with `git ls-files '*.py' | wc -l`.
- **Success**: 0 mismatches, 0 lost refusals, both workflows keep a 120-second lock timeout, and 491 to 489 tracked Python files from `00a3c0297`.
- **Pivot**: Keep the affected helper for 1 different result, receipt byte, lost refusal or missed lock wait.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998).

The lock checks agreed. The receipt checks confirmed a difference at a
nesting depth of 901. Rust stops at 900 while the Python reference
accepts 901. Keep the receipt fallback and its controls. Retire only
the apt helper, taking the tracked Python count from 491 to 490.

### Native install and doctor checks (#303)

- **Hypothesis**: Rust can preserve apt lock waiting and the optional artifact tool checks without a Python runtime. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test install_checks` on missing, free and writer-held locks (compare blocking and release), and isolated good, mismatched, missing and symlinked manifests with fake Node and npm versions (exact status and output).
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 1c3718c4439ca235220f204453b908fc38e5e3c6 is `scripts/wait-for-apt.py` and `scripts/check-artifact-preflight.py`. Resource measurements wait for the hosted migration batch.

Run `cargo run --locked -p careerbrew-xtask --bin check-artifact-preflight`
at the repo root to check the optional isolated parser installation.
The check reads manifests and probes tool versions without importing packages.
`cargo run --locked -p careerbrew-xtask --bin wait-for-apt` waits on the
dpkg frontend and database locks and the apt archive and list locks (#3451).
Arguments replace those defaults with the named files. Each pass takes
shared POSIX locks on all existing files. If a writer blocks one, the
helper releases the others and checks the whole set again after 250 ms.
It skips missing files without creating them.

Before a Chromium retry, the gate part and visual pictures workflows build
the binary as the runner user. Only the wait runs under `sudo timeout 310s`.
After 300 seconds the helper names the busy lock and tells you to rerun
the failed job after apt finishes. The outer limit allows ten seconds for
that diagnostic. The gate part uses the same e2e condition as the retry.
A skipped install needs no lock or build.
Since issue #452, `CAREERBREW_CHECK_ARTIFACT_PREFLIGHT=1 scripts/doctor.sh`
runs the native checker, and `scripts/check-artifact-preflight.py`,
`scripts/ci-minutes.py` and `scripts/watch-upstream.py` are deleted. Their
parity tests compare the native tools with the Python output recorded in
`xtask/tests/fixtures/oracle/` (`install_checks`, `ci_planning` and
`repo_monitor`).

### Native activation and learnings checks (#303)

- **Hypothesis**: The opt-in gate can check activation anchors and learnings with zero Python launches while preserving diagnostics and refusal of stale rows.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test activation_anchors --test gate_steps --test learnings_table` compares output and exit status with the reference commands and checks the runner without Python.
- **Success**: 100% agreement on registered cases and 0 false passes on planted defects.
- **Pivot**: 1 mismatch or missed defect blocks rollout. Keep the existing hosted checks and revise the port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at d758b421251fce030087cd76cc736e8ba22d3cf0 uses two Python commands in `xtask/src/check_steps.rs`. The oracles are `scripts/check-activation-anchors.py` and `scripts/learnings-table.py --check`. CPU and RSS measurements await the hosted migration batch.

Compare the repository tables and synthetic multi-table trees byte for byte. Include invalid headers, offsets, missing and duplicate declarations, shifted calls, methods, decorators, file errors and malformed rows. In runner events ignore timestamps and durations only.

Run `cargo xtask check-activation-anchors [<repo-root>]` to check all v2
tables. It defaults to the current directory. A stale expression reports
the nearest matching offset inside the function when one exists. Exit 1
means a finding. Exit 2 means bad usage or no accessible tables.

`CHECK_STEPS=activation-anchors,learnings cargo xtask gate-steps fast`
runs both checks in process. The native checker rejects symbolic links in
table and source paths, traversal outside the source tree and offsets
outside signed 64-bit range. Unreadable learning files give a short error
instead of a Python traceback. Hosted jobs still use `scripts/check.sh`,
which now calls `cargo xtask check-activation-anchors`,
`cargo xtask learnings-table --check`, `cargo xtask check-sources`,
`cargo xtask handbook` and `cargo xtask check-stories` (issue #452). The
Python scripts are deleted. The tests compare native output with the
Python output recorded in `xtask/tests/fixtures/oracle/*.json`
(`xtask/tests/support/oracle.rs`).

### Story scheduling and result tests (#303, 2026-12-16)

- **Hypothesis**. The Rust tests can preserve all 24 cases in the story
  runner and results modules at `c77cbd714`, taking 542 Python files to 540.
- **Measurement**. Run `heavy-run cargo test -p careerbrew-xtask --test story_batches`
  and `git ls-files '*.py' | wc -l`. Run synthetic stories in per-test
  temporary directories. Check overlap with marker files, single-worker
  order, serial isolation, log attribution, saved results and fresh
  capability counts. Ignore elapsed seconds and parallel completion order.
- **Success**. Match 100% of assertions, with no stale results or missing
  failures. Check missing and malformed worker files on the shell runner.
  The native scheduler takes child status directly from each worker.
- **Pivot**. Keep any module with one or more lost controls.
- **Anchor**. [McKeeman, 1998, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Each scenario owns its temporary repository, run log and external
failure marker until teardown. Shared inputs stay outside the checkout
so a failing story can change outcome without changing the repository
key. The base moved to `4a8efac57` before retirement, so the two
deletions take the count from 539 to 537.

### Source age checks across dates (#303, 2026-12-16)

- **Hypothesis**. Keeping the two synthetic sources the same age as at
  recording preserves exact warning output after a calendar change.
  Fixed input dates made both ages grow by a day at midnight.
- **Measurement**. Run `heavy-run env TZ=UTC cargo test -p careerbrew-xtask --test check_sources`
  and repeat with `TZ=America/Toronto`. Compare the direct command and
  the selected gate step with the recorded bytes.
- **Success**. Both runs pass with zero mismatches. Keep all five
  recorded cases and the tracked Python count of 524 at `b9facad31`.
- **Pivot**. Reject a fix that masks a single incorrect age or changes
  how the checker reads the clock.
- **Anchor**. [McKeeman, 1998, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Native release gate and plan (#303)

- **Hypothesis**: Using the existing Rust policy for live inputs can retire the release driver and its Python tests while preserving every refusal and the exact release notes.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --bin release-checks --test release_checks --test release_driver` with synthetic histories and GitHub responses. Compare decisions and notes with the reference before removing it. Count with `git ls-files '*.py' | wc -l`.
- **Success**: 0 mismatches, 0 lost negative controls and 491 to 489 tracked Python files from `00a3c0297`.
- **Pivot**: Keep Python dispatch for 1 different decision, note or missing refusal.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998). The reference is `scripts/release-on-need.py` at `00a3c0297` (2026).

### Upload and oracle pin guards (#303)

`xtask/tests/repo_controls.rs` holds two guards.
`only_step_recording_and_the_release_program_can_upload` fails when another workflow uploads an artifact, when the release build uploads other files, or when the step recorder gains a trigger, a permission or a file pattern.
`oracle_pins_match_each_reader` fails when the `yaml`, `step` or `release` recorder and its reader name different commits.

#### Shared test environment guards (#303)

- **Hypothesis**: Rust can catch a changed or removed interpreter configuration, accidental downloads and inherited gate or startup variables in both test harnesses.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test synthetic_fixtures --test unit_isolation` with synthetic configuration files, a recording child shell and a startup marker. Count `git ls-files '*.py' | wc -l`.
- **Success**: Both harnesses accept absent and unchanged configurations, flag both mutations with recovery guidance, disable downloads and pass zero caller settings to the child. The marker stays absent in isolated runs and appears in the positive control. Retire two Python tests (457 to 455 at `fc95957f9`).
- **Pivot**: Keep the affected Python test on one missed mutation, startup, download restriction or incorrect exit status.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998). The original session guard and #651 tests at `fc95957f9` (2026) supply the cases.

The native fixture tests check the recovery message and the environment
of a real child shell. The controller test uses a fresh miniature checkout
per case. It copies the session hooks and the existing moved-installation
doctor test, whose two Bash calls expose the environment under pytest.
Only the temporary copy of the doctor script records those four settings
and changes the synthetic configuration. A separate control starts Bash
with the caller settings and must create a marker.

The Python unit suite and its controller retired in #2767.

#### Release tree identity check (#303)

- **Hypothesis**: The Rust audit can match the public S3 identity check on committed paths and text while reporting counts only.
- **Measurement**: Compare public status, count, note, output bytes and exit code on synthetic commits with `heavy-run cargo test --locked -p careerbrew-xtask --test release_tree`. Include Unicode, binary files, exact path exceptions, short markers, malformed rules and the optional account setting.
- **Success**: 100% agreement with S3 and the four existing audit results, zero missed planted identities and zero marker disclosures. Keep both Python files until the whole readiness gate has parity (455 tracked at `674bdd70c`).
- **Pivot**: Keep the gate unchanged and revise the candidate for one difference, missed finding or disclosed marker.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998). The public S3 contract at `674bdd70c` (2026) is the reference.

## Replay integrity (#1236, #303)

**Hypothesis.** Binding each response to the synthetic inputs and checking
which responses the suite consumes will detect fixture drift and lost cases.
The source guard must still see ignored Rust files with literal pathspecs.

**Measurement.** Record the affected suites and compare the saved bytes
across UTC and Tokyo. Run `heavy-run scripts/step-oracle.sh replay`,
`heavy-run scripts/release-oracle.sh replay` and
`heavy-run cargo test --locked -p careerbrew-xtask --test hook_checks source_guard`.

**Success.** Zero mismatches on unchanged fixtures. Detect every planted
file, argument or environment edit, a surplus answer and an ignored Rust
source with `GIT_LITERAL_PATHSPECS=1`. No extra Python processes in replay.

**Pivot.** Keep the live comparison if a changed input passes, a record
cannot be reproduced or a genuine service regression goes undetected.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Release replay checks the arguments, generated fixture source, work tree,
index, hook configuration and committed tree history. The comparison omits
Git timestamps and machine-specific tool prefixes. A changed input fails
before replay restores files. Regenerate the synthetic answers with
`heavy-run scripts/release-oracle.sh record`. Full replay also rejects
unused records. A filtered Cargo run only needs the keys it exercises.

The ignored-source hook lists both xtask source directories and filters
NUL-delimited names. It also checks nested Rust files when Git takes all
pathspecs literally.

**Prediction for pin changes.** An explicit list of reviewed revisions
lets unaffected suites keep their original provenance. Run
`heavy-run cargo test --locked -p careerbrew-cli --test step_rust21 revision`.
Require both reviewed revisions to pass replay validation and zero unknown
or abbreviated revisions to pass. Keep the single recording revision if
any check fails. The input checks apply to every revision.

### Public readiness cutover prediction (#1803)

- **Hypothesis**: The native runner can replace the readiness Python entry point while preserving all 22 surface verdicts and failing closed on unreadable inputs.
- **Measurement**: The hosted `xtask` part runs `public_readiness_faults` and `public_readiness` on synthetic trees. Compare each status, count and note with the recorded Python answers.
- **Success**: 100% of recorded rows agree, 0 disclosures, and 1 Python readiness entry point removed.
- **Pivot**: Keep any check on its old runner if 1 mismatch persists after 2 fixes or any input failure returns a pass.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

`scripts/public-readiness.sh` runs the native `release-tree` command and still checks the committed tree.
It builds the tool for the host before loading the owner pattern and keeps the pattern off command lines and out of child environments.
S10 checks every external crate in `Cargo.lock` against local Cargo sources and runtime packages in `web/package-lock.json` against their locked licences.
While `uv.lock` exists, S10 also follows its runtime dependencies and requested extras.
S10 counts missing package data under `not-fetched`. Run `uv sync --locked` to install the locked Python packages or `cargo fetch --locked` to fetch missing crates.
An installed package with no licence counts under `unknown`. Missing package data blocks release even with `unknown=0` or an exception for an unknown licence.
The check also rejects stale exceptions.
S16 and S20 use `scripts/native.sh` for owner checks.
The export accepts a parent alias such as the system temporary directory. It rejects a symlink destination and a parent alias into the checkout.
S17 gives its subprocesses a scratch Git checkout, scratch home and per-step time limit.

Dispatch CI with `-f part=restic` to run the synthetic backup story, legacy recovery cases, CLI route checks, and web backup action parity. The story downloads and checks the digest of restic 0.20.0 when the runner has no restic executable.
The launcher signal checks use the same debug binary as the focused job.
The story links it into a temporary checkout and leaves the installed release alone.

## Checkout stability (#3428)

The CLI suites, replay and end-to-end stories must finish at the event
commit with no tracked changes. A newer command in the route tests can
mean a test fetched and merged a newer main during the run.
Count checkout changes over the next 20 completed full runs on main.
The target is zero. If a newer command appears with a clean checkout at
the event commit, inspect the restored build cache.

In a marked test home, Git cannot fetch into the checkout that supplies
the running program. Plain `day start`, `--update-only` and `--gate` all
require a successful fetch before merging. Use a separate checkout to
test real updates. The sign-in regression in `day_hand_over_writes` uses
a local upstream one commit ahead and checks both marked and unmarked
homes. After CLI and story jobs, `scripts/check-test-checkout.sh` reports
the expected and actual commits and any staged or unstaged tracked files.

The CLI census gives `cards publish` a copy of the public deck in its
temporary home. Even an empty batch sorts and rewrites existing cards.
The used-home case checks that publishing removes an empty topic from
the copy. The checkout check prints the clean commit on success.
