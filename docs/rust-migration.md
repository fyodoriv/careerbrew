# Rust migration plan

New Python features stopped on 22 December 2026: [the rule](../AGENTS.md#no-new-python-features) and [the gate step](ci.md#no-new-python).

## Recorded step comparisons (#1236 package 1, #303)

**Record and replay step answers on hosted Linux only.** Follow
[Adding a recorded suite](#adding-a-recorded-suite) for new tests and updates.
Older measurement notes below describe the commands used at the time.
Do not run those tests on the Mac.

**Hypothesis.** Replaying Python observations lets the Rust 21 step tests
check teaching, goals and drills in a checkout without Python. Preserve the
served and refused cases, file checks, event rows and live console comparison
during recording. The reference is `7a3aa98ffb12d28af038aab77113b62b2bfed486`.
This train includes the registry flag check and the new teaching catalog.

**Measurement.** Use `part=record-steps` for two recordings and a byte
comparison. The hosted `native-cli-replay` job replays all suites before
environment setup in a clean checkout. Count step test files that can start
Python in their default run, including calls through the common harness.

**Success.** All 13 existing tests pass without a virtual environment or
Python on PATH. One planted wrong observation fails comparison. Two recordings
are byte-identical. Step files starting Python fall from 53 to 52. Runtime
refusals and the tracked Python file count stay unchanged.

**Pivot.** Keep the live comparison for any suite with one mismatch, unstable
record, lost assertion or Python dependency in replay.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

**Prediction for parallel ports.** A recorded refusal can become a native
answer with no fixture edit if the full observation matches. Run
`heavy-run cargo test --locked -p careerbrew-cli --test step_rust21 oracle::`
and the replay command above. Require one accepted matching promotion, zero
accepted regressions and zero accepted wrong answers. Named recording must
touch only the named suites. Both a missing test file and an empty replay
must fail. Revisit discovery or comparison on any exception.

### Startup flags in isolation (#303)

**Hypothesis.** Setting the same clock in the startup flag test as in
the rest of the suite prevents a different input digest under nextest.

**Measurement.** Run `heavy-run cargo test --locked -p careerbrew-cli --test step_rust28h startup_flags_alone`
and repeat without the filter.

**Success.** One isolated test and all 13 suite tests pass with zero
changes to the recorded answers.

**Pivot.** If either run fails, compare the environment captured by the
two launchers before changing the recording.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Each test that signs the startup environment must call `strict(NOW)`
before preparing its home. Nextest starts a fresh process for each test,
so a clock set by another test is unavailable.

### Adding a recorded suite

Use `step_rust21.rs` as the example. Import `prepare_setup` and `assert_same`
from `common/oracle.rs`. Pin the clock with `strict`. For a fallback case
call `assert_same` with `must_serve = false` and allow either outcome.
Keep explicit refusal controls for cases without stable Python answers.
Use only synthetic inputs. Keep keys, machine paths and real payloads out of
the records. Push the branch with the test change. From that branch, run

```sh
gh workflow run ci.yml --ref "$(git branch --show-current)" -f part=record-steps -f suites="step_one_reader"
```

Supply one to five space-separated test names without `.rs`. Each name must
match `^step_[a-zA-Z0-9_]+$` and declare `mod oracle;`. A new suite can
start without a JSON file. A blank list fails. See the
[download and review steps](ci.md#record-step-answers-on-linux).

Keep live Python tests in a separate file, as in `step_rust28e.rs` and
`step_rust28e_salt.rs`. Put Python calls for recorded answers inside the
callback to `oracle::answer`. The recorder replays each selected suite
without Python and checks for interpreter launches before uploading.
Replay requires exactly one JSON file per suite. It fails on a missing
or extra file, an empty suite, zero passing tests or any unused answer.
The script exports the pinned revision into scratch, then runs the current
Rust binary and tests against the pinned Python and console entry points.
It copies results back only after all selected tests pass.

The hosted recorder refuses suites whose source or saved answer names
Darwin, macOS or `target_os`. Also search the command's Python and Rust sources
for `darwin`, `target_os` and `platform`. For each platform branch, test
the result Linux must produce. For example, `step_rust29h` records MCP
server checks on macOS. Linux must omit those rows and reduce the trap
count by exactly the number of omitted rows. Both systems validate the
same input digest and account for each answer they use.

When Python on main changes the reference behavior after the pin, update
`pin` in `scripts/step-oracle.sh` and `PIN` in `crates/cbcli/tests/common/oracle.rs`
to the same reviewed full commit ID. Only that revision may record.
Only add a previous full ID to `REPLAY_PINS` if a tracked suite still uses
it and its Python behavior has not changed. Remove it when that suite moves.
Name every affected suite in the hosted dispatch. If the affected set is
unclear or the file format changes, dispatch all suites in named batches.
Review each changed answer before committing.

The file `crates/cbcli/tests/common/oracle/<suite>.json` contains a Git
`revision` and a `cases` object. Each `<test name>#<zero-based call>`
holds `start`, `args`, `label`, `served` and `python`. The latter holds the exit
`code`, exact `stdout`, sorted `files` and ordered `events`. As in live
parity, file rows contain path, size and plaintext digest. Randomized
ciphertext uses size only. Event rows omit clock fields. A `plugin/<id>`
entry holds the synthetic installation lock with the checkout path removed.

The `start` field is a SHA-256 digest of the normalized setup, snapshot,
environment and arguments. Auxiliary probes store `start` and `answer`.
Pass the actual inputs to `oracle::answer`, including any synthetic files
outside the home. Never add personal data. Use temporary paths and keys
only in the synthetic checkout. If the harness says to record again, check
the input change and regenerate the affected suites. A full replay rejects
any answer that no test read, an empty suite or a binary that ran zero
tests. A filtered Cargo test can run on its own.

The start digest includes each fake tool's name, mode and script after
temporary path normalization. The inbox retry also signs the mode it
sets on the locked folder. The generic snapshot does not sign ambient
permissions or stdin. Ordinary commands get EOF. The piped cards test
checks live native refusal directly. Terminal probes use their own harness.

Tests in one suite can run in parallel. Use the same `strict(NOW)` clock
in each test. For a case that needs another time, set `CAREERBREW_NOW`
with `common::with_env` on its home. Changing the process clock can
invalidate another test's input digest during replay.

The hosted `native-cli-replay` job runs `scripts/step-oracle.sh replay --trace`. It
runs the native binary against fresh homes. Changed arguments, labels or
served observations fail. A formerly served command cannot refuse. A
former refusal can be served if its entire observation matches the recorded
Python answer. Explicit refusal cases in the jobs and cards suites require
both a recorded refusal and a native refusal. A refusal must return 64
with no standard output or event. The console fallback is tested during
recording because the console entry point still needs Python.

### `data set` on the profile: two differences (#2088)

Both are safe: the profile stays as it was (`crates/cbcli/tests/step_partb_412.rs`).

- A profile shape that the native writer does not support (broken YAML, a repeated key, an anchor, a block value): Python exits 1, and the native binary declines with exit 64.
- A symlinked profile: both refuse it. Python leaves the lock file `.profile-set.lock` behind, and Rust does not.

## Unread arguments (#1846)

A native handler must read every argument that the user typed.
In #1844, `indie measure --remove-last` was accepted and ignored.
`steps::run` checks each handler result in debug builds, so every hosted CLI test runs the check.
A failure names the command and the argument: `indie.measure: the native handler never read ["--remove-last"]`.
The code is in `crates/cbcli/src/args/unread.rs`, with a planted ignored flag and fallback controls.
Release builds skip the check.

| Handler result | What must be read |
|---|---|
| Exit 0 | Every typed option and positional |
| Any other exit (early validation error) | Every typed switch except `--json` and `--yes`; a value may stay unread |
| Fallback to Python (`None`, or a refusal with exit 64) | Nothing: Python parses the command again |

- A read is any call of `Parsed::get`, `flag`, `text`, `int` or `list`. These are the only ways to read a value.
- A shared reader, a copy of `Parsed` and a computed name all count.
- The check sees one run at a time, so a case needs a test that types the option.
- When a return does not need an option (business text hidden, nothing to import, a refusal), call `args.accept(&["name"])` at that return, with a comment that says why. Do not call it at the top of a handler.
- The routed commands (`crates/cbcli/src/routed.rs`) take no options, so the check does not cover them.

## Python dependency census (#1236, #1237)

**Hypothesis.** A checked table of actual refusals will catch a new Python
dependency even when the command still has a native route.
**Measurement.** Run `cargo xtask python-need` on main each Monday. Count
CLI refusals, web routes forwarded to Python and the watcher for each home.
**Success.** All 281 commands have results in three synthetic homes within
five minutes on hosted Linux. One planted regression must fail the check.
**Pivot.** Above 40 commands needing a person or network, list their names
and reasons and count them until an offline test proves otherwise.
**Anchor.** Issue #1236 (2026) sets the cutover metric and deadlines.

**Parallel port check (#1246).** A reduction should pass without a table
edit. Run `cargo xtask python-need` and check the planted comparisons in
the hosted CLI job. Expect one improvement to pass and a new refusal, a
swap or missing coverage to fail. Any misclassification means the guard
must change. Issue #1237 (2026) defines the limit.

**Command changes (#1246).** The current checkout must cover both sides.
The merge base and the previous file during a refresh must accept one new
native row and one removed row, and reject one new Python row. Run
`cargo xtask python-need` and revise the comparison for any wrong outcome.
Issue #1237 (2026) defines the regression rule.

Run `cargo xtask python-need` to compare with `config/python-need.csv`.
Use the `init` total for S15. The other two totals show the cost of a
signed plugin and terminal output separately. Each home starts with native
`init`. Each command gets a fresh copy so a write cannot affect the next
measurement. The plugin fixture uses a temporary SSH key, a verified local
Git tag and an encrypted release lock. The terminal case uses a PTY for
standard output. No home output goes into the table.

The CLI integration test reads argument arrays from tracked `step_*.rs`
tests. It prefers literal, short, parser-accepted cases and substitutes a
synthetic value for test variables. The bare routes use the parity harness.
The census runs in the America/New_York time zone on every machine. Most
users are not in UTC, so a command that runs in Rust only in UTC counts as
Python (#1278).
`day start` and `day run --json` serve the used home (#1995).
They read the records of other features, count the running session crons
and name an active job search, as Python does. A search start in another
date form than `YYYY-MM-DD` still sends `day run --json` to Python.

**The used home (#1995).** A fresh home hides hand-overs: a step that
refuses a home because of one more file looks native there. The fourth home,
`used`, holds made-up data of every kind the app writes in daily use
(`crates/cbcli/tests/python_need/used.json`, written through
`used.rs`). Add a file there when the app starts to write a new one.
Web rows come from the fixed route list, so no web route runs in this home.
Backups lie outside the data folder, so the home holds none. A command that needs Python only there
has an open row in `config/handover-ledger.csv`. A step must not refuse a home
because of a file that it does not read.

One rule keeps that (#2168): `day_input` in `crates/cbcli/src/steps/rust15.rs`
names what a day command may read.
Every walker ignores any other file.
A command hands over only for an input that it cannot handle, and for a
symbolic link.
`a_file_that_no_command_reads_sends_no_command_to_python` in
`crates/cbcli/tests/python_need.rs` runs every native command with unread files
in the home.
Before you add a read of a new file to a day command, add it to `day_input`.

The native task readers also take a `work/tasks.yaml` that a person wrote, such
as flow style, when the strict edit parser reads the same value
(`plain_document` in `crates/vault/src/json_yaml.rs`).
The first count on 24 December 2026 was 26 commands. It was 34 after the
home got records under the ids that the census arguments use. The rows of
`serve`, `open` and `notify.open` closed under #1952; the other 31 went to
#1995.

**The seeded home (#2144).** The fifth home, `seeded`, is the one the browser
tests use. The census runs `tests/e2e/web_seed.py` to build it
(`crates/cbcli/tests/python_need/seeded.rs`), then runs each command with most
of the settings of the browser server and its clock pinned to the minute
(`CAREERBREW_NOW=2026-10-19T09:00`). It does not set
`CAREERBREW_CAREER_OPS_DIR` with its `package.json`, or put the fake `npm` on
`PATH`, and the pair key and backup folders lie elsewhere.
The pin itself sent `work feed add` to Python: Rust now reads a pin without
seconds as `:00`.
The first count on 25 December 2026 was 23 commands. That is above the limit
of 15 in #2144, so they are split by area: `day` (#2165), `notify`, live status
and focus (#2166), and `start` with the watcher (#2167).
`notify check`, `notify list` and `work live status` now run in Rust there: a
stamp may end in `Z`, and a saved standup dates the row review. `work focus`
stays open in #2166.

`learn list` and `signals` read a `CAREERBREW_NOW` with no zone as Python
does: in the `timezone` setting, or else in the machine's zone.
`learn list` hands over a card deck that Python cannot count. `work feed
transcript` hands over a damaged team roster or feed lock before it stores
anything (#2086).
It reads each transcript line, each reply of a mapped tool and each saved-output
file it names by one rule, and hands over on: a text Python reads and serde does
not (`NaN`, `Infinity`, `1e400`, a lone surrogate), a `type` that is a list or a
map, a number past `9.2e18`, a line break only Python splits on, and, on a
line, a tool call part that is not a map.
An event field of another wrong type is not checked.

The work-day plan commands (`day check`, `update`, `render`, `history` and
`question`) share one list of files that `plan.build` never opens
(`other_record` in `crates/cbcli/src/steps/rust15.rs`).
It names files, not folders.
A file of a new feature needs no entry unless a day command reads it.

`work focus`, `day pm-grade` and `day send` accept the records whose content
does not change their answer (`unread_record` in
`crates/cbcli/src/steps/rust28c.rs`).
Python never opens most of them.
It does read `tutor/synced-solved.json` and `tutor/exercise-attempts.jsonl` for
a goal with an exercise activity, and `jobs/search.json` for a job-search goal
with a saved job-switch plan.
A file that Python reads is never served when it is broken: `python_reads`
checks it and hands over.
Session and day-work files are not in `python_reads`: `session_record` checks
them.
Before you add a file there, trace the reads again.

`day next`, `plan`, `log` and `end` accept the same files and the work day's
own files (`other_record` and `used_day_file`).
They serve only the file shapes that the app writes (`day_inputs_ok`).
Python stops, or answers in another way, on other shapes, so those homes stay
with it.
A damaged saved log or evidence log is still refused with a repair message
(ledger rows for `day.log`).
One difference stays: Python creates the empty folders `plugins/` and
`work/agents/` on `day end`, and Rust does not.

An exit 2 counts as native, so seed a record for each id that a census case
names, or the case measures only the answer for a missing record.
For `serve`, `open` and `notify.open` the census also supplies a built web app,
a free port and a fake browser, and fails unless each one really starts:
a refusal to start would count as native too (#1952).

**Checkup with a stale source.** The online `checkup` refreshes stale project
sources first. In a terminal, or with any plugin, that reads each source
and stays in Python. In any other run Python reads nothing: it marks each
source as not read. Rust does the same, after every other input is checked. A
ref that the refresh would repair still hands over. So does a home with
encryption on and a plaintext `work/projects.yaml`, which Python seals first.

**Indie day with a `~/…` bet path.** Python does not expand `~` in a saved bet
path, so it lists that bet as gone. Rust does the same for a `~/…` path when no
folder has that literal name. Other odd paths still go to Python.

The census measures one invocation per command. A native domain error still
counts as handled. Exit 64 and an attempted Python launch both count as
refusals, even when the parent exits successfully. The web count includes
each method and path marked `Owner::Python` in the server table. A ported
route may still forward some requests. The watcher row measures
`day watch on` separately from the CLI status request: it waits for the
loop's first turn, reads its Python starts, then stops the loop.
The plugin row runs that turn twice, the second time with a saved goal. It is
native only when both turns need no Python (#1665).

An improvement passes and prints the command, home and refresh command.
Run `cargo xtask python-need --write` to record reductions. State the
number of refusals removed in the PR. The hosted CLI tests reject new
dependencies, even when another command improves. They require one row
per command and home in both directions in this checkout. The merge base
and `--write` allow removed commands and new native commands. Both reject
a new command that needs Python. Exit 2 stays in the native count.
The census lists these commands by home so a reviewer can check the
arguments. See #1236 for the cutover
targets. Paired timing is no longer a condition for merging a port.

## Damaged records of the focus family (#2121)

`work focus`, `day pm-grade` and `day send` hand over before their first write when a saved record has a shape that Python stops on or reads another way.
The records are goals, calendars, projects, task links, evidence notes and a folder where a file belongs.
Only `work focus` checks today's saved plan and a level the ladder does not have.
These stay native: `links: null`, `promise: false`, a calendar `me: false` and an archived project with no `sources` key.
The check is `crates/cbcli/src/steps/rust28c_inputs.rs`, and its cases are in `crates/cbcli/tests/step_rust28c.rs`.
When Python leaves the repository, each hand-over becomes a refusal that names the file.

## Ports resumed (2026-12-14)

### Career-ops reports and tracker (#303)

- **Hypothesis** — Native checks can replace the re-filter, score and vault boundary suites while preserving the data the external tool reads.
- **Measurement** — Compare the 22 cases for #649, #712 and #834 with `cargo test --locked -p careerbrew-cli --test career_ops_contracts` and the Rust CLI argument and career strategy unit tests.
- **Success** — Match all 14 scores in both formats, both dry-run flags in order and all three stage aliases. Keep both excluded files byte-identical through encryption and restore. Seal the neighboring record. Remove three Python suites.
- **Pivot** — Retain the affected suite on one missed assertion, unexpected fallback or byte difference.
- **Anchor** — [Career-ops score and tracker reader](../src/careerbrew/jobs/career_ops.py#L321-L438) at `0f5ed5964` (2026).

The owner ended the port freeze from #547 on 2026-12-14 (issue #887). Route
ports resume, in parallel with the rest of the revamp plan, so milestone M11
(careerbrew fully native, stories S15 and S16) can finish. The build order and
activation instructions below are live again.

A port PR switches its action's line in `config/native-routes.txt` to `native`
and adds the name to `tests/fixtures/frozen-native-routes.txt`. The registry
gate's companion integration test (`crates/cbcli/tests/step_registry.rs`) accepts a new
native route. It still fails when a name in the fixture leaves the native set.
Remove a name from the fixture only in the PR that provides retirement
evidence.

Before retiring a live slice, compare native dispatch with
`CAREERBREW_NATIVE=off` on the same synthetic cases. Record equal output
(including errors and exit status), resulting state and privacy behavior.
Measure paired runs on the same machine and workload. Retire the slice only
when Python's p95 is less than 1.10 times the native p95 and all parity checks
pass. Keep the native slice when evidence is missing.

**Freeze measurement: not measured.** The freeze predicted an 80–100% cut in
weekly Rust-path commits (baseline: 7.62 per week, issue #547). It planned four
weekly counts. The freeze ended before the four-week window completed, so its
hypothesis is "not measured", not "confirmed".

**Hypothesis (resume).** With the freeze lifted, port PRs can merge again and
the tracked Python file count starts to fall. **Measurement.** Run the
following on updated main each week:

```sh
git ls-files '*.py' | wc -l
git rev-list --count --since='7 days ago' HEAD -- crates/ xtask/ Cargo.toml Cargo.lock config/native-routes.txt
```

**Success.** No port PR fails on the native-route test, and the Python count
is below 553 within two weeks. **Pivot.** At more than 15 Rust-path commits per
week with no drop in the Python count for two weeks, stop and ask the owner.
**Anchor.** Issue #547 (baseline 7.62 Rust-path commits per week); revamp plan
M11; issue #887.

## Native output redaction for work and job commands (#1239)

The work, ladder, exercise, card publish, change check, day start, planner,
connector, field metrics, session page, job search and career gain ports
accept a readable `profile.yaml` or `sensitive-terms.txt`. Each command
loads the terms before it writes. Rust redacts each complete Python
`say` message separately. It preserves plain `print` output, including
JSON, the session artifact URL, and the final numbers from
`jobs metric` and `career gains`.

A plugin lock or unreadable terms still hand over to Python. A refusal
while reading terms creates no key file. Some data-dependent cases also
hand over before any command write.

- `cards publish` hands over when a public card matches a personal term
  or when a non-text name or employer needs Python's string conversion.
  Python builds the full card verdict, including the ordered term IDs.
- `plugin new` combines existing terms with the new plugin's terms. An
  existing plugin with resources or policy needs Python's conflict checks.
- With terms set, the task-backed `day next` and `day plan` hand over
  for a multiline legacy task ID or a multiline saved reason in `day next`.
  The caller redacts one output line at a time. Python redacts each whole
  message, even when it spans lines.

The existing parity harness compares synthetic homes with and without
terms against forced Python. It checks stdout, status, files and event
rows. The supported command forms and their routing keys stay the same.

## `work promo` (#1279)

`work promo` writes the promotion document, its `promo_coverage` row and the chart page natively.
The summary comes from the business model route, as in Python, else from the same fixed text.
Every input and output is checked before the model is asked.
An HTTP or connection error falls back to the fixed text, as in Python.
A failed write of the files logs the same `cli.error` class and exit code as Python.
A reply Python crashes on ends the run with exit 1 and the same `cli.error` row, so the model is never asked a second time.
A checkout named in `CAREERBREW_NATIVE_REPO` is served when its `knowledge` folder is the built one.

Rust can use an installed plugin's terms for a local report. Python handles
plugin ladders, relevant team defaults, remote business routes and goal or
evidence formats the two readers could interpret differently. The report
reads `pro_data_url` only from local settings.

### Native promotion evidence checks (#1505, #303)

- **Hypothesis** — Rust can check ladder grading and promotion evidence together without launching Python.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test ladder_evidence` on hosted Linux. Compare the checks with the two Python suites.
- **Success** — Preserve all 15 cases. Three graded lines must add three records on the first pass and zero on the second. No line text may reach the agent. Retire two Python files.
- **Pivot** — Keep the affected suite if one assertion needs Python, a record repeats or an agent sees a line.
- **Anchor** — The [ladder grader](../src/careerbrew/work/ladder_grade.py) and [promotion matcher](../src/careerbrew/work/promo.py) at `49a1ad70b` (2026).

Four isolated cases cover the two original suites. The privacy check first
finds the synthetic task in the saved draft. It then checks that the agent
receives the grade without the task text. A repeat grade must leave both
the record count and the design credit unchanged.

## Plugin commands in an initialized home (#1279)

Four commands no longer go to Python in the census homes.
`plugin add` prints git's error for a local path that does not exist.
`plugin remove` prints the "not installed" error, and removes the only installed plugin when it owns no command.
`plugin update` prints the "no signed release" error.
`settings team` selects a team.
These commands work in a home with a profile and sensitive terms, and redact each line as Python does.

Later work (#1834) ported the other ordinary forms: signed releases, git sources over any transport, several plugins and extensions, plugin commands, purge and evidence moves.
A refused source prints Python's line.
A renamed manifest installs a second plugin, as Python's `refresh` does.
Damaged files and special machine states have their own `refuse` rows in `config/handover-ledger.csv`.

The census rows measure one call of each command.
For these four that call is mostly an error path, so a `native` row does not mean that every form is ported.

### `plugin new` and `plugin refresh` (#1517)

A scaffold can add a new name beside a terms-only plugin. Keep the
installed entries, combine the old and new terms, and refuse conflicts
before creating the folder. Custom resources, commands and policies
still need Python. A signed refresh can report a missing signer file,
invalid tag or unavailable verifier for a local release. Python still
verifies signatures and installs signed releases. A native error never
accepts a release or fetches a remote source.

An interactive prompt, an existing destination, staging directory or
connector file, a mismatched plugin name, a nonstandard lock or non-ASCII
scaffold YAML needs Python. An unknown tool without an explicit destination
also needs Python to check the folder before reporting the argument error.

Once scaffold writes begin, an installation failure exits 1 and asks the
user to check the installed copy. Handing off then would repeat the install.

### `learn replay measure` and `machine split-plugin-evidence` (#1518)

Replay measures local Git history. The CLI redacts each text line or the
complete JSON response with the installed terms. Splitting evidence can
report that nothing moves when no plugin contributes evidence files. It
checks each origin and counts local sources and connectors. Python handles
plugin evidence files before any folder, event or source change.

Each replay test has one 300-second deadline. It covers the process and
both output pipes, including a pipe held open by a background process
after the test exits. A timeout discards partial output, as Python does.

## Native commands with an installed plugin (#1249)

The first part removes four lock-only refusals. Exercise commands and the
no-change connector repair read the plugin's terms through the native terms
reader. Ladder listings and assessments use the native plugin ladder reader.
Work plan, standup and log check the native business-reading policy before a
form that could show business text. Since #1834 a readable grant is served
natively, and only an unreadable policy hands over. Commands that read team settings
hand over when a plugin declares team settings. The task planner still owns
the inputs to a new day log.

Session artifact links need only terms. Rendering a session page can also
use team settings, so that form keeps the team-settings check. The synthetic
cases compare installed-plugin output, status, files and event rows with
Python. They also cover task-backed day plans, next actions and focus with
terms, checkout update text and JSON, a public card with a personal match,
and a note with a multiline term.

The watcher status, field metrics, job search, and career-gain forms also
read installed-plugin terms. Watcher startup and live telemetry queries
still use their existing routes. Field metrics and job plan keep the
team-settings check because team defaults can change time baselines or
weekly drill blocks.

The session page applies the same terms to its plaintext JSON summary.
It collapses whitespace, redacts, then limits summary fields to 300 characters.

Day results and promise views use the native business-reading policy.
The native tutor reads the plugin's knowledge and rubrics in the same order
as Python, including a plugin rubric that overrides a built-in rubric.
Cards and goals continue to read terms. Drill routing checks team settings
before it chooses an item.

Project and signal text still hands over when plugin policy grants business
reading and the Rust form prints the hidden view. A matching agent reader
also hands over the project source view. Cards use the same personal-term
check. Drill progress and the first-run checklist hand over when a plugin
supplies knowledge or evidence sources for them. The change checker hands over when it must hash
an installed plugin tree. A successful plugin scaffold also hands over
when it must preserve an installed plugin. Connector and telemetry policy
denials use the native readers, including the allowed connector, host and
secret backend checks.

A cached checkout update can use installed plugin terms when the plugin
adds no work step or local checkout. An update that must refresh installed
plugins goes to Python before invalidating the cache. The planner uses
plugin terms and keeps its hidden view when policy allows that view. Team
defaults and a plugin that replaces the built-in ladder still hand over
before the planner writes. The drill parity cases cover broken manifests,
missing plugin folders, unreadable rubrics, and the order of overrides.

The interview and job strategy commands now read installed plugin terms.
Interview readers load company files from plugin knowledge after the base
companies. Job strategy uses plugin tutor items when it computes readiness
and hands over when a team can change the target level. Strategy and prep
also hand over before writing if a plugin item has no ID or topic.

The census uses a signed synthetic plugin. The planner parity case records
Python's answers for native work focus and the Python handoff for day next
and day plan with that plugin. The connector and telemetry cases check
each denial reason before the CLI can resolve a token, make a request, or
write a connector. A missing plugin lock and an empty plugin map both
mean no plugins are installed. If the lock lacks a plugin map or has an
entry with the wrong type, commands that read plugin terms or policy
hand off before they print or write.

### `work feed pull` and `work linkedin` (#1515)

A feed pull with no sources can print its redacted hint and log zero
sources. Plugin evidence files still go to Python before the pull event.
See #1672 for local connectors. The LinkedIn draft uses shared terms
and the local business route policy. A ban on public metrics, permission
to show business text to agents or a remote model route still needs Python.
The live tests compare output, events and saved files with synthetic terms.
With a lock but no installation folder, the final handoff keeps the folder
absent and prints only the command name. When an installed manifest names
a missing terms file, the CLI still stops before handing off (#1290).

### `work promo` and `work review-ask` (#1516)

Promotion reports use the same sensitive terms as the CLI. A plugin
ladder, team ranking or agent grant can change the result. Those cases
stay with Python, as do remote model routes. Review asks check the URL
and the GitHub connector policy before looking for sources. A configured
source or a draft check still needs Python.

## Contents

1. [Goal and vision](#goal-and-vision)
2. [Decision and rejected alternatives](#decision-and-rejected-alternatives)
3. [Evidence the plan starts from](#evidence-the-plan-starts-from)
4. [Scope](#scope)
5. [Boundary contracts](#boundary-contracts)
6. [Measurement protocol for every step](#measurement-protocol-for-every-step)
7. [Build order versus production activation](#build-order-versus-production-activation)
8. [Work breakdown](#work-breakdown) (`rust-00` to `rust-28`)
9. [Rollout, rollback, security and regression coverage](#rollout-rollback-security-and-regression-coverage)
10. [Source-map refresh rule](#source-map-refresh-rule)
11. [Current state](#current-state)
12. [State of rust-00](#state-of-rust-00)
13. [Every module has an owner step](#every-module-has-an-owner-step)
14. [Keep this page true](#keep-this-page-true)

## Goal and vision

- Replace careerbrew's first-party executable code outside the UI with Rust.
- Do it in small, measured steps.
- Keep these working the whole time: the private work record, the job-hunt
  tools, the teaching features, the CLI, the agents and the browser UI.
- The owner asked for this migration, and for one task per step.
- The product targets stay the work-mode and job-hunt outcome targets in
  [VISION](VISION.md). The language is not an outcome metric.
- This page plans the work. It does not claim a Rust port or a speed gain.

## Decision and rejected alternatives

**Decision:** replace one capability at a time, behind small adapters.

1. Build the measurement tools first (`rust-00`).
2. Prove the maintained Rust libraries next (`rust-01`).
3. Port one read-only CLI pilot (`rust-03`).
4. Port each complete writer transaction as one unit. Never port half a transaction.
5. Keep the current Python code as a separate **test oracle** until the last step.
6. Never run two production writers side by side ("shadow mode").

**Rejected alternatives:**

| Alternative | Why it is rejected |
| --- | --- |
| One big rewrite | It removes the working comparison target before parity is proved. |
| A Rust extension inside Python only | Python stays the app runtime. That does not meet the requested final state. |
| A new hosted service | It breaks the local-first vision. |
| Custom code for cryptography, recurrence rules or spaced repetition | Reuse maintained crates behind adapters instead. |
| One crate per old Python file | Too many crates. Use a small Cargo workspace. |

**Workspace shape:** a small Cargo workspace with a library, the CLI and server
entry points, and an `xtask` package for developer commands. See the
[Cargo workspace guide](https://doc.rust-lang.org/book/ch14-03-cargo-workspaces.html)
and the [Cargo test reference](https://doc.rust-lang.org/cargo/commands/cargo-test.html).
`rust-01` picks the exact crates. `rust-28` picks the supported release
targets. Both decide from compatibility evidence and the repository's real
support contract.

## Evidence the plan starts from

| Claim | Source of truth | Status |
| --- | --- | --- |
| The app entry point is Python 3.12 or later | `pyproject.toml`, `src/careerbrew/console.py` (the `careerbrew` console script; it loads `src/careerbrew/cli.py` for every argv but `--version` and `where`) | fact |
| The runtime uses cryptography, FSRS, YAML and calendar recurrence libraries | `pyproject.toml` | fact |
| The UI is React and TypeScript, with browser tests | `web/package.json`, `web/src/`, `web/e2e/`, `web/visual/` | fact; the built UI calls the local HTTP server |
| File transactions use advisory locks and encrypted storage | `src/careerbrew/store.py`, `src/careerbrew/vault.py` | fact; the key is kept apart from the data root |
| Voice calls `whisper-cli` and `ffmpeg` | `src/careerbrew/tutor/voice.py` | fact; bounded external processes |
| The API timing tool reports timings, with no hard latency limits | `xtask/src/bin/api-timing.rs` | fact; cold and warm API calls, and the change-version probe |
| Exercise checks run Python solutions and scale generators | `src/careerbrew/tutor/exercises.py` (`validate`, `run`, `_child`); `knowledge/exercises/*.yaml` | fact; the normal `exercises` gate step |
| Card-code checks parse examples with Ruff's Python parser and Oxc | `crates/depvec/src/bin/check-card-code.rs` | fact; the normal card-code gate step; the Python script is deleted (rust-27b, #452) |
| `cargo xtask migration measure --pairs` runs paired cold and warm trials | [Current state](#current-state) | built; `rust-02` has the first registered candidate, with four vector sets (clock, hash, paths, settings) |
| No before and after Rust speed or memory result exists | each step records its own baseline | verify per step |

Pending changes and new modules count from their final landed versions. An old
snapshot must never replace a newer correctness fix.

## Scope

**Ported to Rust (in scope):**

- runtime modules, the CLI, and the local HTTP server;
- encryption and storage adapters;
- connectors, watchers, and the work-day runner;
- jobs, the teacher, and the exercise runner;
- model routes and voice adapters;
- report builders;
- developer and operations scripts;
- test helpers, backend tests, and evals;
- installation, packaging, and release checks;
- executable snippets embedded in other files (shell in docs and hooks, Node
  and shell helpers inside backend scripts).

**Kept as they are:**

- **UI in TypeScript:** React views, CSS, the Vite configuration, browser tests,
  visual tests, and UI-only tooling.
- **Report and dashboard HTML and CSS** stay UI. Their backend builders port.
- **Data stays data:** declarative skills, prompts, configuration, fixtures and
  docs. Executable examples in them change to the native commands.

**Exercise rules:**

- Canonical exercise reference solutions, scale generators and verification
  fixtures are implementation code. They port in `rust-22`.
- Python examples may stay as language-specific teaching data. An optional
  Python interpreter runs them only when the learner explicitly practises Python.
- At the end, normal app use, tests and maintenance must not need Python.
  `rust-27` checks the syntax of retained Python examples with a native parser.

**No silent exceptions:** no other Python or shell code is exempt. A minimal
first-run OS bootstrap may stay only with an explicit inventory reason. It may
only get and start the native tool.

**The source map:** the [code inventory](plans/2026-11-01-rust-code-inventory.csv)
assigns each tracked executable file to a task or to the UI exception.
`rust-00` extends it to executable bits, shebangs, code blocks, package hooks
and generated entry points. The gate rejects new unassigned code during the
whole migration. The [owner map](#every-module-has-an-owner-step) below adds
the data files that each step must keep valid.

## Boundary contracts

Each port must keep these contracts byte for byte or meaning for meaning.

- **CLI and action registry.** One registry owns names, arguments, defaults,
  help, exit codes, stdout, stderr and the discovery JSON. The UI and agents
  read that registry. Temporary adapters only route a capability. They never
  add a second action list. Product screens never show a backend choice.
- **HTTP.** Keep method, path, status, schemas, errors, cookies, authorization,
  allowed origins, cache keys and change-feed meaning. Browser-page caches keep
  their current lifecycle and reset rules. The product UI keeps its behaviour
  and look. Backend test launchers may change.
- **Storage.** The data-root transaction owns the lock and the write. Keep the
  current paths, byte and schema meanings, encryption envelope, key lifecycle,
  file modes, atomic replacement, cursors and version receipts. Check Fernet
  against its [specification](https://github.com/fernet/spec/blob/master/Spec.md).
  Crash, retry and mixed-engine tests must prove that both engines work on one
  data root. Do not infer it from both libraries supporting locks. One engine
  owns each mutation.
- **Source identity.** Keep exact URLs, configured project identities, original
  timestamps, message edits and sent-message receipts. Never widen an item to
  repository or channel scope. Never guess a recipient. Never generate owner
  labels automatically.
- **Policy.** Role and plugin policy decide reads, data exits and approvals
  before anything runs. Use synthetic fixtures only. Proving a port needs no
  live send and no private-data migration. Logs and results hold no business
  text and no secrets.
- **Processes.** Name the owner and lifetime of each process, server instance,
  request, data-root lock, browser page and watcher loop. Keep bounded retries,
  cancellation, cleanup and subprocess limits. Never start a Python fallback
  after a Rust mutation may have happened.

## Measurement protocol for every step

`rust-00` creates the commands below and tests them, with the `cargo xtask`
alias. Until it lands they are **proposed** commands, and every dependent task
stays blocked.

Owner decision (2026-11-27): the 30-run `baseline` and the paired `measure`
no longer block a step's merge. They run later, for many steps at once, in the
manual hosted workflow `migration-measure.yml` ([`docs/ci.md`](ci.md),
"Batched migration measurement"), which also runs `verify` and `decide`. The
differential test stays the required proof in the step's pull request.

1. **Pre-register.** Before any port code, commit the hypothesis, the exact
   suite and fixtures, the numeric keep and pivot thresholds, the normalization
   rules and the source revision.
2. **Baseline.** Run `heavy-run --exclusive cargo xtask migration baseline --step rust-NN`
   just before the step. Store a content-free JSON record: baseline B, source
   revision, toolchains, machine, fixture hashes, cache state and raw samples.
   A changed relevant source hash makes the baseline invalid.
3. **Differential verification.** Run `heavy-run cargo xtask migration verify --step rust-NN`.
   It runs the CLI, HTTP, data and side-effect comparisons against the Python
   behaviour, the native unit and integration tests, and the step's user
   stories. The native run has Python denied. The Python oracle runs on its
   own. Only the explicit Python exercise case may opt in to Python.
4. **Paired resource runs.** Run `heavy-run --exclusive cargo xtask migration measure --step rust-NN --pairs 30`.
   - At least 30 fresh pairs for each cache regime (cold and warm).
   - Alternate or randomize which side runs first.
   - Keep cold and warm cases and their caches apart.
   - Collect process-tree CPU time, peak RSS, and wall-clock p50 and p95.
   - Count only real executions. A cached gate result is never a sample.
   - Timing runs take exclusive machine slots.
5. **Decide.** Run `cargo xtask migration decide --step rust-NN`. All three
   records must have the same full source revision, `evidence_sources_sha256`
   and `fixtures_sha256`; verify and measure must also have the same
   `candidate_sha256`. A missing, malformed or unequal identity is refused
   before a verdict is written. The common evidence hash covers the capture
   sources, `baseline.rs`, `resources.rs`, the step's sources and its pinned
   environment. Each producer's separate `sources_sha256` keeps its own wider
   or different harness coverage; those producer-specific values are not
   expected to match. The shared fixture hash covers the HTTP fixture tree and
   each exact path in `baseline::Step::fixtures`: today the four pure-vector
   JSON files for `rust-02` and the DATA corpus for `rust-05`. It never reads
   an unregistered fixture path.
6. **Close the step.** Update docs, the per-step coverage and the rollback
   evidence in the same pull request. Run the fast gate per commit. The hosted
   checks run the full gate before the step counts as done
   ([docs/ci.md](ci.md)). Keep the Python oracle and the original assertions
   until native equivalents pass.

### The limits (the decide step)

A step **keeps** only when all of these hold:

- 100% contract agreement;
- 0 privacy, authorization, role or side-effect violations;
- 0 missing writes and 0 duplicate writes;
- CPU-time p95 at most **1.10 x B**, and peak RSS at most **1.10 x B**, for
  each measurable baseline case.

**Any** contract disagreement, privacy violation, or missing or duplicate write
**blocks rollout**. Any failure holds the step. Then pivot the adapter or the
design, register the new approach, and measure again. Keep the last verified
handler meanwhile.

Rules of the decision (already built in `xtask/src/baseline_verdict.rs`, with
synthetic data only):

- Each decision covers one cache state. `migration decide` judges each
  measure regime, cold and warm, against that regime's own paired oracle
  samples. The warm baseline record feeds only the protocol checks.
- It needs at least 30 unique pairs. Neither side may come from a cache.
  29 pairs, a duplicate pair ID or a cached pair holds the step.
- Both sides are compared with frozen bytes, exit status, a nonempty set of
  exact executed check IDs, and the ordered writes. An empty expected check
  suite is an invalid oracle.
- Paths, stdout, stderr and written bytes are scanned for synthetic canaries.
  A canary holds the step, even when the oracle has it too.
- The verdict does not normalize bytes. A fixture may apply only its own
  pre-registered normalization before the comparison.
- CPU uses the nearest-rank p95 of samples in nanoseconds. Memory uses the
  maximum of the process-tree peak samples, in bytes. Exactly 110% keeps.
- **Noise floor:** at and above the registered floor of a baseline case, use
  the 110% ratio. Below it, use a pre-registered absolute ceiling, never a
  division. `rust-00` sets the real floors. The synthetic controls use a 100 ns
  CPU floor and a 1,000 byte RSS floor; those numbers are controls only.
- Wall time is reported, not judged. CPU time is the performance gate.

The eight registered verdict controls are: 30 unchanged pairs keep (also with
the check order reversed); changed stdout plus an unexpected write hold as
contract drift; a canary in both oracle and output holds; missing or duplicate
check IDs hold; a cached pair, a duplicate pair ID or 29 pairs hold; CPU p95 or
peak RSS over 110% holds (exactly 110% keeps); a below-floor baseline uses the
absolute ceiling; an empty check suite holds as an invalid oracle.

### The paired trial planner

`xtask/src/trial_plan.rs` fixes the run order. It does not start commands or
record results. Its six controls:

1. It refuses 0 and 29 pairs for either regime.
2. For 30 pairs it gives the unique IDs 1 to 30.
3. Cold pairs alternate baseline-first and candidate-first, with both sides in each pair.
4. For 31 pairs, the baseline-first and candidate-first counts differ by one in each regime.
5. Every row carries its cache regime. For one ID, cold and warm put different sides first.
6. Two independent iterators give the same plan, even when read together.

Pair IDs are scoped to one benchmark case and one cache regime. The capture
must set that scope and bind each observation to its execution.

### What the limits are not

- The numeric limits are registered targets, not measured results.
- New behaviour is not needed for parity.
- Never claim a blanket speedup.
- `rust-00` must prove that a planted slow path fails the decision.
- [Criterion](https://docs.rs/criterion/latest/criterion/) is a reuse
  candidate. Its default wall-time measurement alone does not meet the CPU-time
  rule.
- `rust-00` and `rust-01` are preparation experiments. Harness and dependency
  controls replace product speed claims there.
- A step can ship as several small pull requests. **Each** pull request records
  and measures its own slice.
- Task thresholds in the work breakdown add to these common rules. They never
  replace them.

Sources: Basili, Caldiera and Rombach 1994 (Goal Question Metric); Munafò et
al. 2017 (pre-registration); Kalibera and Jones 2013, *Rigorous Benchmarking in
Reasonable Time* (repeated, paired measurements).

## Build order versus production activation

**The rule:** the task order is the order to **build and measure** native
components. It is **not** permission to switch a whole Python module after one
unit test.

- A Rust component tested with synthetic typed providers, before its whole call
  closure is native, is **component parity only**. Label it so.
- Component parity only **never switches production dispatch**. The released
  Python capability stays the default.
- Never put a fake or Python provider inside a released native mutation.
- When the entire call closure is native, rerun the baseline, the full
  differential verification, the resource runs and the user stories **at that
  closure**. Only then switch production dispatch.
- Each provider function has one native owner step. A function extracted early
  is never written again when the rest of its file ports later.
- `rust-00` maps function-level calls and strongly connected groups in an
  activation manifest. It must find any further cycles in the real source and
  assign their extraction or closure before implementation starts.

Known splits the manifest must hold:

| Current dependency | Native provider owner | Whole-capability activation gate |
| --- | --- | --- |
| config reads and writes -> store; config writes -> events | `rust-02` pure schema; `rust-05` settings IO and event emit | native storage, policy and settings contracts pass |
| vault -> backup key path and load | `rust-05` minimal key provider; `rust-06` archive operations | native key and storage interoperability passes |
| approvals -> encrypted store; role checks -> plugin and machine | `rust-04` pure decisions; `rust-05` receipts; `rust-07` live policy | all three providers pass before production authorization |
| `changes.check` -> plugins, research, interview, promo and planning | `rust-02` hash primitive; `rust-24` full orchestration | `rust-24` with its complete native provider closure |
| `jobs.strategy` -> `tutor.engine` gap items | `rust-20` shared queue and scheduler providers; `rust-19` strategy | `rust-19` + `rust-20` closure |
| teacher -> exercises and `jobs.strategy` | `rust-20` record primitives; `rust-22` runner; `rust-21` teacher | `rust-19` + `rust-20` + `rust-21` + `rust-22` closure |
| `workday.start`/`end` -> day log, handoff, PM; `workday.watch` -> `day.watch`; `day.watch` -> changes | `rust-15` record types; `rust-16` executor; `rust-17` day; `rust-24` changes | `rust-16` + `rust-17` + `rust-24` closure |

**Worked example: what must pass before `rust-05` may switch production
dispatch?** `rust-05` alone gives component parity only. Native settings IO
needs the `rust-02` schema. Native key loading needs the `rust-05` key provider
to pass key and storage interoperability. Native authorization needs all three
approval and role providers: `rust-04` decisions, `rust-05` receipts and
`rust-07` live policy. So the storage capability may switch only after
`rust-02`, `rust-04`, `rust-05` and `rust-07` are native, and the baseline,
differential verification, 30-pair resource runs, decide step and user stories
pass again at that closure.

### The activation manifest today

Three versioned data files hold the partial manifest. Each has a revision and
coverage header in its first row. `cargo test -p careerbrew-xtask --test activation_manifest`
checks them. The fast gate step `activation-anchors` runs
`cargo xtask check-activation-anchors`: it finds the declaration of every node and checks every cross,
local, unresolved and data anchor at its pinned offset from that declaration,
and names the table, `path:line` and new offset of any row a Python edit
shifted (`xtask/tests/activation_anchors.rs`).

The tables pin no file line (format `activation-manifest-v2`, issue #934). A
node row names a function that its file declares exactly once: at the left
margin, or inside its class for a method. Each anchor holds an offset from that
declaration line: `-1` is the decorator right above it, `0` the `def` line, `3`
the third line below it. So an edit elsewhere in the file changes no row, and
two pull requests conflict on a table only when both change the same function
above the same anchor. Before, every row pinned a file line: each pull request
that added a line to `cli.py` rewrote the three `cli.main` rows, and 19 of 34
open pull requests conflicted with `main` on the manifest (2026-12-15).

| File | Rows cover | Controls |
| --- | --- | --- |
| [activation manifest](plans/2026-11-04-rust-activation-manifest.tsv) | the config, vault, approvals and role rows of the table: 28 cross-module call sites (config 4, settings IO 2, key provider 2, vault 3, approvals 7, role and bridges 10) and 23 local bridge calls | 6 |
| [activation providers](plans/2026-11-04-rust-activation-providers.tsv) | the changes, job strategy and tutor gap, and teacher and exercise rows: 48 more cross-module sites (21, 10 and 17) and 29 local rows | 13 in all |
| [activation workday](plans/2026-11-04-rust-activation-workday.tsv) | work-day start, end, clock and the background watcher: 60 more cross-module sites and 23 local rows, 7 runtime boundaries | 20 in all |

What the manifest records and checks:

- A **node** row: function, proposed native owner and source file. It pins no
  line: the checks find the one declaration.
- An **edge** row: caller, callee, offset of the call from the caller's
  declaration, and source expression.
- An **unresolved** row: caller, source anchor and reason. It stays out of the
  cycle calculation until its target is known.
- A **data** row: artifact, access, caller, offset and expression (for example the
  strategy snapshot producer and its two readers). It adds no reverse call.
- Each symbol has one valid owner. A duplicate node, repeated call site,
  undeclared endpoint or invalid owner is refused.
- Nested module paths and exact import aliases resolve. A wrong nested path or
  an alias bound to another module is refused.
- Deferred runtime boundaries stay visible: the conditional research HTTP call,
  the FSRS scheduler, the exercise subprocess, source selection, rebuild
  callbacks, cycle execution, proof commands, process start and replacement,
  and the start-up preflight runner.

Findings so far:

- The combined bounded graph has **zero** strongly connected groups with more
  than one function. A module import loop through store, vault and backup does
  not close a function loop on the key path.
- Planted back edges are found exactly: backup key loading to the vault key
  selector joins exactly three functions; a reverse tutor readiness edge joins
  the strategy builder and tutor readiness; an edge from `day.watch.stop` to
  `workday.watch.run_pass` joins `run_pass`, `tick`, `finish`,
  `workday.watch.end` and `day.watch.stop`.
- The work-day executor checks the background day watcher and stops it when it
  owns that loop. The watcher calls `changes.check(fetch=False)` through its
  source registry. It does not call work-day functions directly on these paths.
- The manifest is **partial**. It makes no activation decision and does not
  change dispatch. Re-review its anchors when the Python source changes (see
  the [source-map refresh rule](#source-map-refresh-rule)).
- Approval handlers in the manifest include receipt IO, which belongs to
  `rust-05`. Pure approval decisions still belong to `rust-04`.

Anchor: Tarjan 1972, *Depth-First Search and Linear Graph Algorithms*
(strongly connected components).

### Lanes and order

- `rust-00` to `rust-03` are done; `rust-04` is ready now. Each task's **Blocked** line is a hard gate.
- After the shared storage and policy steps, independent domain lanes may run
  in parallel. They must not share mutable fixture homes.
- Each domain step ports its own CLI handlers and test assertions, and routes
  its own commands to native code when its activation closure is native (see
  [CLI handlers](#cli-handlers-clipy-is-split-across-the-steps)). There is no
  big-bang CLI cutover.
- The HTTP server (`rust-25`) and the final entry-point switch (`rust-26`) wait
  for their complete native activation closures, including the cross-domain
  cycles.
- Retirement (`rust-28`) waits for both the runtime and the developer tools.

Simplified order (the **Blocked** line of each task is the authority):

```text
rust-00 -> rust-01 -> rust-02 -> rust-03 -> rust-04 -> rust-05
rust-05 -> rust-06, rust-07, rust-09 (with rust-07), rust-15 (with rust-09, rust-10)
rust-07 -> rust-08 -> rust-11, rust-13, rust-20 -> rust-22
rust-11 -> rust-12 (with rust-09)
rust-09 -> rust-10 -> rust-14 (with rust-11, rust-13) -> rust-16 (with rust-07, rust-15)
rust-16 -> rust-17 -> rust-18 -> rust-24
rust-20 -> rust-19 (with rust-08, rust-09, rust-12) -> rust-21 (with rust-22) -> rust-23
rust-00 -> rust-27a, rust-27b (start; each domain step ports its own handlers and tests)
rust-24 + all domain steps -> rust-25 -> rust-26 -> rust-27 (finish) -> rust-28
```

## Work breakdown

Every step below shares these rules. They are not repeated in each step.

- **Why:** remove the remaining non-UI implementation of the capability and keep
  its observable behaviour.
- **Owner:** careerbrew.
- **Common inputs:** the step's files (the task's **Files** line and its rows in
  the [owner map](#every-module-has-an-owner-step)); the landed outputs of the
  steps it depends on; the Python behaviour at the pinned source revision; the
  synthetic fixtures.
- **Common outputs:** the native code; native unit and integration tests that
  carry the assertions of the step's test files (see
  [Test files](#test-files-the-file-and-its-assertions-have-different-owners));
  the native CLI handlers of the capability and their per-command routes; the
  routed adapter for this slice; user and agent docs updated in the same pull
  request; the baseline, verify, measure and decide records; the rollback
  evidence.
- **Common gate:** the [measurement protocol](#measurement-protocol-for-every-step)
  and its limits, and green hosted checks. Then the step's own acceptance
  below. A pass is component parity only until the
  [activation closure](#build-order-versus-production-activation) is native.
- **Verification commands** (from `rust-01` on; created by `rust-00`):

  ```sh
  heavy-run --exclusive cargo xtask migration baseline --step rust-NN
  heavy-run cargo xtask migration verify --step rust-NN
  heavy-run --exclusive cargo xtask migration measure --step rust-NN --pairs 30
  cargo xtask migration decide --step rust-NN
  ```

- Split a large step into several measured pull requests. Never defer a step's
  tests to the final harness step.

### rust-00: Build the baseline harness and complete code inventory

- **Depends on:** nothing. This is the first preparation step.
- **Boundary:** measurement preparation only. No production handler changes.
- **Change:**
  - Create the minimal Rust workspace, the pinned toolchain, and the setup and
    doctor checks.
  - Give the Rust format, lint, test and inventory steps their own cache keys in
    `scripts/check.sh`, apart from the Python steps. Add a failing Rust control
    that proves a cached Python success cannot skip the native checks.
  - Inventory every tracked executable file, embedded script and external
    interpreter.
  - Capture the Python CLI, action, HTTP and data contracts, with synthetic fixtures.
  - Add positive controls, and planted negative controls: wrong output, a
    leaked canary, a skipped test, and a slow path.
  - Create `cargo xtask migration baseline`, `verify`, `measure` and `decide`,
    with a whole-process-tree resource collector they can trust.
  - Define the noise floors and the allowed normalization of volatile fields
    for each contract.
  - Land this preparation before measuring any port.
- **Inputs:** `xtask/src/bin/api-timing.rs`, `scripts/check.sh`, `docs/proof/`, the
  current Python code, the [code inventory](plans/2026-11-01-rust-code-inventory.csv).
- **Outputs:** `Cargo.toml`, `xtask/`, the four migration commands, the contract
  captures, the noise floors, the activation manifest, the complete inventory.
- **Gate:** the harness rejects 100% of planted defects and accepts 100% of
  unchanged-oracle trials. The inventory has 0 unassigned executable paths.
  `cargo xtask migration self-test` and `cargo xtask migration inventory --check`
  pass. The common parity, resource and privacy gates also apply.
- **Measurement now:** `cargo run -q --locked --offline -p careerbrew-xtask -- migration self-test`
  (22 harness controls today, exit 0) and
  `cargo run -q --locked --offline -p careerbrew-xtask -- migration inventory --check`
  (0 unassigned paths). Run both under `heavy-run`. The `baseline`, `verify`,
  `measure` and `decide` commands replace them when they exist.
- **Tools it uses:** the toolchain identity probe (see
  [Current state](#current-state)) records the installed compiler and Clippy
  evidence on supported hosts.
- **Where it stands:** see [State of rust-00](#state-of-rust-00).

### rust-01: Prove maintained dependency and data interoperability

- **Depends on:** `rust-00`.
- **Boundary:** dependency adapters only. No new data format.
- **Change:**
  - Evaluate maintained Rust libraries for JSON and YAML, Fernet, FSRS, ICS
    recurrence and time zones, HTTP, file locks, subprocess limits, and native
    parsers for the retained Python and JavaScript teaching examples.
  - Pin the accepted crates and their licences in `Cargo.lock`.
  - Run two-way Fernet vectors, old-data reads, FSRS schedule vectors, and
    recurrence and daylight-saving fixtures against Python.
  - Reject unsupported meanings before any domain port.
- **Inputs:** `pyproject.toml`, `src/careerbrew/vault.py`, `store.py`,
  `tutor/cards.py`, `calendar.py`.
- **Outputs:** pinned crates and licences; dependency contract vectors; a short
  decision note per library (kept or rejected, with the evidence).
- **Gate:** 100% of dependency contract vectors agree; 0 unsupported required
  features; 0 custom cryptographic primitives.
- **Measurement:** a preparation step, so harness and dependency controls
  replace speed claims. Run the `rust-00` self-test and
  `heavy-run cargo xtask migration verify --step rust-01` (each vector set
  against the Python oracle, with a planted wrong-vector control that must
  fail). No `measure` or `decide` resource run: there is no product path to
  time.

#### rust-01 vector framework

`migration verify --step rust-01` compares dependency vectors, not CLI runs.

- **Vector set:** a fixture `xtask/tests/fixtures/depvec/<set>.json`:
  `{"set": "<set>", "vectors": [{"id", "op", "input"}]}`. Vectors are
  synthetic only.
- **Oracle:** `xtask/tests/fixtures/depvec/driver.py <set> <file>` runs each
  vector with careerbrew's own code (for `json-yaml`: `store._json_text`,
  `store._SAFE_LOADER` and the `store.write_yaml` dump call).
- **Candidate:** `careerbrew-depvec <set> <file>` (`crates/depvec/`), built
  with `cargo build -p careerbrew-depvec`; verify runs
  `target/debug/careerbrew-depvec` unless `--test-candidate` names another.
- **Output:** each side prints `{"set", "results": [{"id", "output"}]}`;
  an output is `{"ok": <value>}` or `{"error": true}`. Values use a typed
  form (`crates/depvec/src/canon.rs`), so an int against a float or a date
  against a string is a difference.
- **Compare:** one case per vector, `<set>:<id>`, passed when the outputs are
  equal. The oracle must answer every vector, or verify is refused. A
  candidate that fails, misses a vector or adds one fails cases. Each side
  runs in its own fresh synthetic home.
- **Planted control:** `--test-wrong-vector <set>` wraps the set's first
  input for the candidate only; that case must fail and verify exits 1
  (`xtask/tests/depvec.rs`, one control per set). `migration self-test` also runs 5 compare
  controls on synthetic answers, plus the two shared vector-step controls
  (a planted home write is counted; each vector step is registered once).
- **Shared code:** `xtask/src/depvec.rs` holds one row per vector step
  (`STEPS`: `rust-01`, `rust-02`), so the steps share the compare and record
  code. rust-01's row does not count home writes, so its record is unchanged.

**Add a vector set** (one PR per set):

1. Add the fixture `xtask/tests/fixtures/depvec/<set>.json` (verify finds
   sets by file name; `xtask/src/depvec.rs` does not change), and its
   `.gitignore` allow line.
2. Add a module `crates/depvec/src/<set>.rs` with
   `pub fn run(op: &str, input: &Value) -> Result<Value, String>`.
3. Add the registry lines: `("<set>", <module>::run),` in `SETS` in
   `crates/depvec/src/lib.rs`, and `"<set>": <function>,` in `SETS` in
   `driver.py`.
4. Add the inventory rows for the new source files and stage them together.
5. Add the crate rows to the decision table below.

**Set `json-yaml` (52 vectors):** `json-read` (`json.loads`, key order,
repeated keys, Unicode, surrogate pairs, ints to 64 bits, floats, errors),
`json-write` (the exact `store._json_text` bytes: sorted keys, 2-space
indent, `ensure_ascii`, `default=str` dates), `yaml-read` (old data under
PyYAML's YAML 1.1 safe loader: `yes`/`on` bools, octal, hex, binary and
base-60 ints, `1_000`, `.inf`, dates and timestamps with offsets, anchors,
repeated keys, block scalars, one document) and `yaml-roundtrip` (each side
writes and reads its own text).

**Byte-order mark (#2089):** the YAML reader drops one mark at the start, as
PyYAML does, because `yaml-rust2` keeps it in the first key.
The JSON and JSON lines readers refuse it, as `json.loads` does.
UTF-16 files stop both sides at the UTF-8 decode.
A caller of the YAML reader must not strip the mark first: two strips drop a
second mark, and `cards publish` would then delete a file Python keeps.

**Set `calendar` (22 vectors):** `day` runs `calendar.parse_ics` for one
local day: weekly `BYDAY` workday series, `UNTIL` and `COUNT` ends, EXDATE,
a daily series, the US daylight-saving end (2026-11-01) and the EU one
(2026-10-25) seen from New York, Berlin and UTC, a UTC event that falls on
the previous Los Angeles day, an all-day event, a transparent private
event, and an unknown zone (an error). `local-day` puts an instant in its
local day bucket. The Python side sorts events by start, end and title,
like the Rust side. Known gaps: RECURRENCE-ID overrides, DURATION, events
with no DTEND, zone-less (floating) times, and local times that a
daylight-saving jump skips or repeats.

Known gaps, not in the vectors yet (each is a rejected meaning until a later
PR covers it): YAML merge keys (`<<`) and tags other than
`!!str`; `.nan` (its sign bit differs by CPU in PyYAML); and writing YAML for
a string that looks like a date or `1_000` (the `yaml-rust2` emitter does not
quote these). JSON exponent forms, nonfinite floats and negative zero are
covered by rust-05h component controls rather than new depvec vectors.
Arbitrary-precision JSON/YAML integer reads, JSON integer
writes and YAML datetime writes now have vectors (rust-05f).

**Set `code-parse` (33 vectors):** does a teaching example parse, as
the retired `scripts/check-card-code.py` decided it. `python-parse` (the oracle runs
`compile(code, id, "exec")` on Python 3.12: types, `match`, walrus, async,
PEP 701 f-strings, type parameters, `except*`; and rejects a missing colon,
bad indent, an open bracket, `print "x"`, assignment to a literal, an open
string, and the 3.14-only template strings and unparenthesized `except A,
B`) and `js-parse` (the oracle runs the native esbuild binary from
`web/node_modules/@esbuild/` with the card loader and `--format=esm`, the
same engine the script calls through node: JS, JSX, TS and TSX that parse,
and an open brace, a missing expression, a repeated `let`, JSX or types under
the `js` loader, JSX under `ts`, and a wrong closing tag). The oracle stops
when esbuild is missing, so verify is refused, never silently skipped. The
Rust side pins the Python target to 3.12, the version in `.python-version`.

Known gaps for `code-parse` (rejected meanings until a later PR covers them):
`compile()`'s scope checks (`return`, `yield` or `await` outside a function,
`break` outside a loop, a repeated argument name, `nonlocal` at module
level). `ruff_python_parser` reports these only through its
`SemanticSyntaxChecker`, which needs a scope model that ruff's own linter
supplies; a hand-written one would be new semantics, so it waits for
`rust-27`. Strict-mode-only JavaScript errors (`with`, legacy octal) also
stay out: esbuild treats a file as strict only when it has `import` or
`export`, while `oxc` parses every module as strict.

**Set `fsrs` (18 vectors):** `parameters` pins the FSRS-6 parameter set
`tutor/cards.py` uses (py-fsrs 6.3.2 `Scheduler()`: 21 weights with decay
0.1542, retention 0.9, learning steps 1 and 10 minutes, relearning step 10
minutes, maximum 36,500 days). `schedule` runs a card through a list of
grades at fixed minutes after a synthetic start, with `cards.RATINGS` for
the grade, and compares after each review: state, step, due time (seconds),
stability and difficulty (2 decimals). Vectors cover each first grade,
learning steps, same-day reviews, late and overdue reviews, lapses and
relearning, and bad input. The Rust side takes stability, difficulty and the
raw interval from the `fsrs` crate; a small adapter in
`crates/depvec/src/fsrs_schedule.rs` adds the steps, the state, py-fsrs's
stability floor (0.001; the crate's is 0.0001), the half-to-even whole-day
interval from 1 to 36,500, and the due time.

Known gaps for `fsrs` (rejected meanings until a later PR covers them):
`cards.review` fuzzes review intervals with Python's `random()`, so the
vectors pin fuzzing off on both sides, and the Rust port needs its own fuzz
with the same ranges; the crate computes in `f32` and py-fsrs in `f64`, so
values agree to 2 decimals here but long histories can drift; the crate caps
stability at 36,500 days and py-fsrs does not. These gaps are the crate's: the
shipped card and drill reviews (CLI and web) use the `f64` port of py-fsrs in
`crates/tutor/src/fsrs.rs` instead (#1073). The crate stays in this vector set
and in `crates/learn/src/cards.rs` (project decks), which only the
`learn-component` harness reaches.

A review time with a date or a time that does not exist (second 60, month 13)
is damaged: `cards next`, `cards grade` and `cards review` hand over to Python
and write nothing (#2118).

**Set `runtime` (38 vectors):** `http-fixture-path` (the
`connectors._fixture_path` key: netloc as written, path runs outside
`[A-Za-z0-9_.-]` made one `_`, `root` for no path, query and fragment
dropped), `http-fixture-read` (the file `connectors.http_get` reads from
synthetic fixtures: `.json`, then `.xml`, `.html`, `.csv`; no match is an
error), `lock-probe` (flock exclusion across processes and languages: a Rust
`File::lock` holder against a Python `fcntl.flock` peer process, and a
Python holder against a Rust probe; exclusive and shared modes, and a
released lock) and `run-limited` (the `exercises._limits` CPU and memory
limits and the `exercises._child` wall timeout and outcome rules, on fixed
`/bin/sh` programs: ok, exit 3, a CPU spin, a sleep). The lock peer on the
Rust side is `.venv/bin/python` under the repo root (verify runs the
candidate there), or `CAREERBREW_DEPVEC_PYTHON`.

Known gaps for `runtime`: hosts with capitals and URLs with non-ASCII or
space characters in the path (`http::Uri` refuses some that `urlsplit`
accepts); `fcntl.lockf` and `fcntl.LOCK_UN` from another process; process
groups (neither side kills grandchildren); no real network request, so no
HTTP client crate is pinned yet.

#### rust-01 dependency decisions

| Need | Crate | Version | Licence | Decision | Evidence |
| --- | --- | --- | --- | --- | --- |
| JSON read and write | `serde_json` | 1.0.154 | MIT OR Apache-2.0 | kept | already pinned by `xtask` and `crates/vault`; `json-read` and `json-write` vectors; no `preserve_order` feature, since workspace feature unification would change `xtask`'s map order (key order comes from a serde visitor instead) |
| YAML read and write | `yaml-rust2` | 0.13.0 | MIT OR Apache-2.0 | kept | maintained (release 2026-09); its parser events carry the scalar style, which PyYAML's YAML 1.1 plain-scalar rules need; `yaml-read` and `yaml-roundtrip` vectors. Pulls `arraydeque` (MIT OR Apache-2.0), `hashlink` and `hashbrown` (MIT OR Apache-2.0) and `foldhash` (Zlib) |
| YAML read and write | `serde_yaml` | 0.9.34 | MIT OR Apache-2.0 | rejected | archived and unmaintained since 2024 |
| YAML read and write | `serde_norway`, `serde_yaml_ng` | 0.9.42, 0.10.0 | MIT OR Apache-2.0 | rejected | serde forks of `serde_yaml`: their values do not keep the scalar style, so a quoted `'yes'` and a plain `yes` look the same and YAML 1.1 reads cannot match PyYAML |
| YAML read and write | `serde-saphyr` | 2.2.0 | MIT OR Apache-2.0 | not chosen yet | active, but its newest release is days old; look again if `yaml-rust2` falls behind |
| ICS parsing | `icalendar` | 0.17.17 | MIT OR Apache-2.0 | kept | active (release 2026-10); only its `parser` feature (`nom` 8 and `nom-language`, MIT; `iso8601`, MIT; `uuid`, MIT OR Apache-2.0); its properties keep their TZID and VALUE parameters; `calendar` vectors |
| RRULE expansion | `rrule` | 0.14.0 | MIT OR Apache-2.0 | kept | the Rust port of the `rrule.js` and `dateutil` rules; `BYDAY`, `UNTIL`, `COUNT` and EXDATE on zoned starts; pulls `regex` (MIT OR Apache-2.0) and `thiserror` (MIT OR Apache-2.0). Last release 2025-04: look again if it stays quiet past 2027 |
| RRULE expansion | `icalendar` `recurrence` feature | 0.17.17 | MIT OR Apache-2.0 | rejected | wraps the same `rrule` crate behind a model API; the plain parser plus `rrule` keeps each step visible and the feature set small |
| Time zones | `chrono-tz` | 0.10.4 | MIT OR Apache-2.0 | kept | the IANA database compiled in (`phf`, MIT), so a zone reads the same on every machine; the zone type `rrule` uses |
| Dates and times | `chrono` | 0.4.45 | MIT OR Apache-2.0 | kept | the date type `rrule` and `chrono-tz` share; `clock` pulls `iana-time-zone` (MIT OR Apache-2.0) |
| Python example syntax | `ruff_python_parser` (with `ruff_python_ast`) | 0.0.22 | MIT | kept, with the scope-check gap above | Astral publishes it to crates.io from the ruff repo (release 2026-11); `parse_unchecked` with a 3.12 target reports both parse errors and syntax newer than 3.12; `python-parse` vectors. Pulls `ruff_text_size`, `ruff_python_trivia`, `ruff_unicode_names2` (MIT), `bitflags`, `bstr`, `memchr`, `rustc-hash`, `unicode-ident`, `unicode_names2` and others under MIT or Apache-2.0 (`Cargo.lock`) |
| Python example syntax | `rustpython-parser` | 0.4.0 | MIT | rejected | last release 2024-08; the RustPython team moved to the ruff parser; no PEP 701 f-strings or 3.12 type parameters |
| JS and TS example syntax | `oxc_parser`, `oxc_semantic` (with `oxc_allocator`, `oxc_span`) | 0.159.0 | MIT | kept | active (release 2026-11); one parser for JS, JSX, TS and TSX; `oxc_semantic`'s syntax checks add esbuild's repeated-declaration error; `js-parse` vectors |
| JS and TS example syntax | `swc_ecma_parser` | 47.1.0 | Apache-2.0 | not chosen | maintained, but repeated declarations need extra swc crates and a resolver pass; `oxc` gives the same checks in fewer crates |
| Fernet tokens (data at rest, backups) | `fernet` (feature `rustcrypto`) | 0.2.2 | MIT | kept | already pinned by `crates/vault`; the `fernet` vector set: Python-made tokens open in Rust and Rust-made tokens open in Python, old plaintext and a 2020 token still read, a wrong key, a tampered or a truncated token fail on both sides, and a token stamped in the future opens on both sides: Python checks no time without a TTL, so `careerbrew_vault::decrypt_like_python` passes the crate a clock no earlier than the token's stamp (feature `fernet_danger_timestamps`; the MAC and cipher checks stay the crate's). Its AES, CBC, HMAC and SHA-256 come from the RustCrypto crates (`aes`, `cbc`, `hmac`, `sha2`, MIT OR Apache-2.0); no crypto code is ours. It has no way to pass the IV, so a seal vector compares the envelope's shape and plaintext, not its bytes |
| Fernet tokens | `fernet` (default feature `openssl`) | 0.2.2 | MIT | rejected | needs a system OpenSSL to build and link; `rustcrypto` gives the same tokens in pure Rust |
| Base64 for tokens | `base64` | 0.22.1 | MIT OR Apache-2.0 | kept | already pinned by `crates/vault`; the strict check `backup.verify` makes (`open-strict` vectors) and the Python-compatible lenient read in `careerbrew-vault` |
| Backup tar archives | `tar` | 0.4.46 | MIT OR Apache-2.0 | kept | maintained tar reader/writer behind `crates/vault/src/backup.rs`; default features off; Python↔Rust create/verify/restore controls in rust-06 |
| Backup gzip compression | `flate2` | 1.1.11 | MIT OR Apache-2.0 | kept | maintained gzip stream behind the same adapter; `rust_backend` only; Python↔Rust archive controls in rust-06 |
| Plugin resource paths | `glob` | 0.3.4 | MIT OR Apache-2.0 | kept | maintained glob matching behind the locked-plugin ladder adapter; valid, escaping and symlink controls in rust-06 |
| FSRS card schedule | `fsrs` | 7.0.0 | BSD-3-Clause | kept | official Open Spaced Repetition crate (release 2026-11); `FSRS6_DEFAULT_PARAMETERS` equal py-fsrs 6.3.2 `DEFAULT_PARAMETERS` (`parameters` vector) and its FSRS-6 formulas match py-fsrs's (18 `fsrs` vectors). Version 7 no longer pulls `burn`. New dependencies: `ndarray`, `rayon`, `rand` 0.10, `rand_distr`, `itertools`, `snafu`, `num-*`, `crossbeam-*`, `either`, `matrixmultiply`, `rawpointer`, `portable-atomic*`, `chacha20`, `cpufeatures`, `getrandom`, `heck`, `autocfg`, `r-efi` (MIT OR Apache-2.0, `r-efi` also LGPL-2.1-or-later as an option), `bytemuck`, `wide`, `safe_arch` (Zlib OR Apache-2.0 OR MIT), `libm` (MIT) |
| FSRS card schedule | `rs-fsrs` | 1.2.1 | non-standard (crates.io) | rejected | last release 2024-10; no SPDX licence on crates.io; it predates the 21-weight FSRS-6 set with a trainable decay that py-fsrs 6.3.2 uses |
| FSRS learning steps, state and due time | (none) | | | adapter | the `fsrs` crate has the memory model only; py-fsrs's step and state rules are a small adapter in `crates/depvec/src/fsrs_schedule.rs`, checked by the `schedule` vectors |
| HTTP fixture URL split | `http` (`http::Uri`) | 1.5.0 | MIT OR Apache-2.0 | kept | keeps the authority as written, like `urlsplit().netloc`, and drops the fragment; pulls only `bytes` (MIT OR Apache-2.0); `http-fixture-path` and `http-fixture-read` vectors |
| HTTP fixture URL split | `url` | 2.5.8 | MIT OR Apache-2.0 | rejected | lowercases hosts, drops default ports and percent-encodes paths, so the fixture key differs from `urlsplit`; pulls about 40 ICU crates (Unicode-3.0) |
| HTTP client | `ureq` | none | MIT OR Apache-2.0 | deferred | no vector makes a network request yet; picked and pinned in the step that first sends one |
| File locks | `std::fs::File::lock` | Rust 1.100.0 | MIT OR Apache-2.0 | kept | standard library since Rust 1.89; flock on Unix, the same lock as Python `fcntl.flock`; `lock-probe` vectors cross both directions |
| File locks | `fs4`, `fd-lock` | latest | MIT OR Apache-2.0 | rejected | the standard library now gives the same flock lock with no extra crate |
| Subprocess CPU and memory limits | `rlimit` | 0.11.0 | MIT | kept | maintained `setrlimit` wrapper over `libc` (already in the lock file), called in `pre_exec` like `exercises._limits`; `run-limited` vectors |
| Subprocess wall timeout | `wait-timeout` | 0.2.1 | MIT | kept | small, stable, widely used; kill and reap on timeout like `subprocess.run(timeout=)`; `run-limited` vectors |
| Subprocess limits | `process_control` | latest | MIT OR Apache-2.0 | rejected | has wall and memory limits but no CPU-time limit |

The two kept parser crates add 107 `Cargo.lock` entries. Most are MIT or
Apache-2.0. The others: `icu_*`, `zerovec`, `yoke`, `zerofrom`, `zerotrie`,
`tinystr`, `writeable`, `litemap` and `potential_utf` (Unicode-3.0), `ryu`
(Apache-2.0 OR BSL-1.0), `self_cell` (Apache-2.0 OR GPL-2.0-only, taken as
Apache-2.0) and `tinyvec` (Zlib OR Apache-2.0 OR MIT). None is copyleft-only.

Appended bytes, decided: a vault read (`vault.open_bytes`) keeps Python's
behavior. Python's base64 decoder stops at a token's completed padding, so
bytes appended after it are ignored, and Rust does the same
(`open-appended-after-padding` opens on both sides). This is safe: the HMAC
still covers every byte of the token, and appended bytes without padding
first change the token and fail (`open-appended-without-padding`). A backup
read (`backup.verify`) stays strict, and appended bytes fail there on both
sides (`strict-appended-after-padding`).

### rust-02: Port pure setting schemas, paths, clocks and hashes

- **Depends on:** `rust-01`.
- **Boundary:** process environment and immutable value types.
- **Change:**
  - Port the pure setting validators and defaults, and their precedence over
    supplied values.
  - Port the empty `CAREERBREW_HOME` refusal, local and UTC date values,
    durations and input hashes.
  - **Not here:** encrypted settings IO and minimal event emit (`rust-05`); the
    live `changes.check` orchestration (`rust-24`).
  - Freeze the clock and the environment in each test.
- **Inputs:** `src/careerbrew/config.py` (pure schema), `paths.py`,
  `changes.py` (`_h` only; `rust-24` owns the file), `calendar.py` (the pure
  clock helpers only; `rust-08` owns the file), `__init__.py`.
- **Outputs:** native value types and the hash primitive that `rust-24` reuses.
- **Gate:** 100% of precedence, invalid-input, daylight-saving and hash vectors
  agree; 0 writes to a real home.

#### rust-02 vector framework

`rust-02` ports pure functions with no CLI command, so it is a vector step
like `rust-01` (row `RUST_02` in `xtask/src/depvec.rs`). The DATA and role
contracts do not apply: the vectors make no writes and use no roles.

- **Vector set:** a fixture `xtask/tests/fixtures/purevec/<set>.json`, in the
  rust-01 shape. Four sets, 411 vectors: `clock` (95), `hash` (57), `paths`
  (69) and `settings` (190), each described below. Each set adds one module
  in `crates/purevec/src` and one line in each `SETS` registry (one entry
  per line, sorted by name).
- **Oracle:** `xtask/tests/fixtures/purevec/driver.py <set> <file>`, or
  `--all` (prints the set names) for `baseline` and `measure`.
- **Candidate:** `careerbrew-purevec <set> <file>` or `--all`
  (`crates/purevec/`), built with `cargo build -p careerbrew-purevec`.
- **Registration:** a `baseline` step (`driver.py --all`; its source hash
  also covers the driver and the five Python inputs), a `measure` candidate
  (`target/debug/careerbrew-purevec --all`) and `unmeasured` noise floors
  for macOS and Linux. All four commands accept `--step rust-02`.
- **No sets:** verify records one failed case, `no-vector-sets`, so a
  record with 0 vectors never passes.
- **Real-home writes:** verify snapshots the caller's real homes
  (the repo's `private/` folder, careerbrew's default data folder, and a
  set `CAREERBREW_HOME`; a home inside the other counts once; each file's
  size and modification time) before and after both sides. The record holds
  `real_home_writes` (paths added, removed or changed), `real_homes_checked`
  and `planted_home_write`. A count above 0 fails the case
  `real-home-writes`. Test-only: `--test-plant-home-write <file-name>` writes
  one new file into the caller's absolute `CAREERBREW_HOME` between the
  snapshots and removes only that file after; a name that already exists
  is refused (`--test-plant-home-write names an existing file`). That case
  must fail (`xtask/tests/purevec.rs`).
- **Known limit, noisy guard:** the snapshot spans the whole verify run. A
  running careerbrew watcher or web app writes bookkeeping files in the real
  home on its own schedule (`day/watch.json`, `day/cursors.json`,
  `work/feed/.lock`), so a run that overlaps one fails `real-home-writes`
  although neither side wrote. Stop the watcher before a verify run, and
  rerun once before you trust a failure of that case.
- **Set `clock`** (95 vectors, `clock.json`): the clock helpers of
  `calendar.py` (`_day_bounds`, `_aware`, `now`, `now_utc`, `system_tz`)
  and `config._tz`, with the zone, the pinned `CAREERBREW_NOW` and the wall
  clock injected by each vector (`crates/purevec/src/clock.rs`). It covers
  23 h, 25 h and 30-minute DST days (New York, Berlin, Lord Howe), zones
  whose midnight falls in the gap (Santiago, Havana), Kolkata and UTC; the
  real and the Python wall span of each day (Python reports 24 h for both);
  fold=0 in a gap (the wall time is kept, with the offset before) and in an
  overlap; `timedelta` sums across transitions (the `parse_ics` +1 h default
  end, a day, hours, negative and carried values); the `fromisoformat` forms
  `Z`, `+05:30`, `+0530`, naive, date only, hour only, a space separator,
  fractional seconds (`.` or `,`, after the hour, minute or second), an
  hour-only offset `+05`, full-width digits (refused by both) and invalid
  values; non-ASCII zone names for `config._tz` and `TZ`; an empty `CAREERBREW_NOW` counts as
  unset. Zone data: the oracle empties the tz path, so it reads the
  `tzdata` package from `uv.lock` (2026.5, IANA 2026e); the candidate uses
  `chrono-tz` 0.10.4 (IANA 2025b compiled in). Both are recorded in the
  fixture's `zone_data`; all 95 vectors agree in spite of the skew. Known
  gaps: `local_tz` (the `settings.yaml` read) and the `/etc/localtime`
  lookup of `system_tz` stay Python (rust-05), and the candidate refuses an
  empty `TZ` (or a bare `:`) instead of guessing; `fromisoformat` forms the
  candidate refuses (week dates, compact dates and times, offsets with
  seconds, more than 6 fraction digits); zone names that differ only by
  letter case (a case-insensitive disk lets Python load them). The four
  owner test files the plan names hold no clock assertions, so none were
  ported. `crates/purevec/tests/cli.rs` fails on a wall-clock read
  (`Utc::now`, `Local::now`, `SystemTime::now`) in vector code.
- **Set `paths` (69 vectors):** `careerbrew.paths` with `os.environ`
  replaced by the vector's `env` map, through `mock.patch.dict` on the
  oracle side and an injected map in `crates/purevec/src/paths.rs`. No side
  creates or changes a folder (`data_root(create=False)`; `mkdir` and
  `chmod` are rust-05). Ops: `data-root` (the folder pathlib prints: unset
  reads `<repo>/private`, a value is used unstripped, `~` expands with the
  map's `HOME`, the path is never resolved, and a relative value stays
  relative), `data-root-refusal` (the exact refusal text when the value
  holds only Python `str.isspace` characters, including U+001C to U+001F,
  U+0085, U+00A0 and U+3000; null otherwise), `extra-knowledge` (false only
  for exactly `0`) and `config-dir` (`<repo>/config`). The repo root prints
  as `<repo>`, so no output holds a machine path. Python anchor:
  `test_empty_careerbrew_home_is_an_error_not_the_real_data`
  (`tests/unit/test_regrade_notion.py`). Known gaps: `~user` reads the
  account database in Python, so the candidate refuses it (the vectors use
  only a missing user, which both sides refuse); a `~` value with no `HOME`
  in the map also reads the account database and is refused; `sub` and
  `require_outside_data_root` touch the file system and stay for rust-05.
- **Measure is per process:** both sides run every set with `--all`, so a
  ratio covers the whole step, not one slice. Each slice PR re-runs
  `baseline` (its source hash changes). The verdict is component parity
  only; it is not a user-facing speed claim.

Set `hash`: the `changes._h` input hash primitive that rust-24 reuses
(`crates/purevec/src/hash.rs`, `input_hash`). 57 vectors, op `input-hash`,
each output `[serialized text, 16 hex digest]`. The digest is the `sha2`
crate; the text is Python's `json.dumps(sort_keys=True, default=str)`
layout. The input is a typed value (the `canon.rs` form plus `tuple` and
`path`), so ints, floats, big ints and non-string keys stay apart. The
vectors cover YAML-typed leaves (the callers hash promo ladders and company
fields loaded from YAML): empty and nested maps, ASCII escapes, controls
(`\u007f` is escaped, not raw), BMP and astral text (surrogate pairs), int,
bool, float and `None` keys in Python's numeric order, exact int against
float keys, equal keys merged (`True` and `1`: first key, last value),
float `repr` (`1e+16`, `1e-05`, `-0.0`, `NaN`, `Infinity`, `5e-324`), ints
past i64 and at Python's 4300-digit limit, tuples, dates, datetimes and
paths through `default=str`, and five refusals (str against int keys,
`None` against str keys, a date key, a tuple key, a 4301-digit int).
Planted control: `a_planted_wrong_hash_vector_fails_its_case`
(`xtask/tests/purevec.rs`). Known gaps, no vectors: `NaN` keys (Python
sorts them in an order the candidate refuses), lone surrogates, `bytes`,
`set` and `Decimal` leaves, ints written with `_` or spaces, a changed
`PYTHONINTMAXSTRDIGITS`, recursion past Python's limit, and date or
datetime text that is not in canonical `isoformat` form. `experiments/hash`
stays: `tests/unit/test_rust_hash_experiment.py` still builds and checks
it, so retiring it is its own change.

Set `settings` (`crates/purevec/src/settings.rs`, 190 vectors): the pure
value logic of `config.py` over an in-memory settings map. Ops: `set` (the
`set_value` validators, the `unknown setting ...; known: ...` KeyError text
and the `<key>: <message>` re-raise, and the written map), `effective`
(precedence: a stored value of any type wins, a stored `None` stays `None`,
an absent key falls back to its default, unknown keys follow in order with
help `not a known setting (kept as is)`, and `DEFAULTS` in insertion order
with the 8 `time_baseline_*` keys), `get` (its own KeyError text) and `unset`
(a stored `None` is never removed). It covers the 13 self-contained
validators and the `timezone`, `stt_model` and `pm_send_via` lambdas with
hand-written matchers that follow Python's `re` on `str` (`\d` is any
Unicode decimal digit, `\s` is `str.isspace()`) and Python's `int()`
(Unicode digits, underscores, whitespace). It also ports the
`tests/e2e/us-64-fast-views.sh` settings checks (a bad `web_cache_seconds`
names the range, a bad `web_tab_cache` names the values); the other
owner tests hold no settings or validator assertion. The agent guide
checks now run in `xtask/tests/repo_controls.rs`. The oracle
replaces config's file read, write and event with in-memory stand-ins, so no
vector touches a home. Known gaps:
- `work_steps`, `work_checkouts` and `work_signin_probe` call workday
  modules that do I/O, and `standup_tz` (`_tz`) reads tzdata: `set` answers
  `{"refused": "delegated"}` on both sides. `_tz` comes with the clock set;
  the workday validators need `rust-07` or later.
- The settings file read and write (`_file`, `store.write_yaml`) and the
  `config.set` event are `rust-05`.
- `int()` over 4,300 digits raises Python's digit-limit error; the
  candidate gives the range error.
- The digit table and the `repr()` non-printable table are Unicode
  15.0.0, the oracle Python's version.

#### rust-02 close-out

Done 2026-11-18, on macOS, with the four sets of #149. Records stay local.

- **verify:** 411 of 411 vectors pass; 0 real-home writes; 0 violations.
- **baseline (Python oracle, 30 runs):** CPU p50 108 ms, p95 113 ms; tree
  RSS p50 40.1 MB, p95 40.6 MB.
- **measure (30 pairs, CPU p95 / tree RSS p95):** cold: oracle 393 ms /
  45.4 MB, candidate 2.6 ms / 3.4 MB. Warm: oracle 89 ms / 37.1 MB,
  candidate 2.5 ms / 3.4 MB.
- **decide:** `activate`, no reasons. The noise floor is `unmeasured` on
  macOS, so the 1.10 ratio applied to every case.
- **What `activate` means here:** component parity only. No command routes
  to native code: `rust-02` owns no CLI command, and the config capability
  switches only with `rust-05` settings IO (see the activation manifest
  splits). Production dispatch waits for `rust-04`, `rust-05` and `rust-07`.
- **Known gaps:** the empty `TZ` (or bare `:`) refusal, `local_tz` and the
  `system_tz` disk lookup stay Python until `rust-05`; `sub`,
  `require_outside_data_root`, `~user` and a `~` with no `HOME` stay Python;
  the `fromisoformat` forms and case-only zone names listed in set `clock`;
  noise floors are `unmeasured` on both OSes; no Linux run yet.

### rust-03: Introduce the native CLI and one read-only pilot

- **Depends on:** `rust-02`.
- **Boundary:** the CLI parser and one generated action registry.
- **Change:**
  - Define one action registry. CLI help, agent discovery and HTTP forms all
    read it.
  - Port static `--help` and the action-schema discovery through a capability
    adapter. The pilot must not read encrypted settings.
  - During the move, generate the Python compatibility dispatch from that
    registry. Never keep a second list.
  - The generated dispatch routes one command at a time to the native binary.
    Each command has its own route switch and rollback. A domain step uses it
    to switch its own commands when its activation closure is native.
  - Keep argument parsing, exit codes, JSON, and the terminal-only and
    confirmation notes.
- **Inputs:** `src/careerbrew/cli.py`, `actions.py`, `__main__.py`, `agent_workflows.py`.
- **Outputs:** the native registry, the native CLI entry point, the generated
  Python dispatch with per-command routes.
- **Gate:** 100% of pilot CLI contracts agree; 0 action-registry discrepancies;
  the pilot runs with Python unavailable.
- **Progress:**
  - To add a web-only action, add its dotted name to `WEB_ACTIONS` in
    `src/careerbrew/actions.py`. Supply a `WebAction` with a standalone
    `argparse.ArgumentParser` for the form fields and a handler that takes
    its parsed namespace, prints output, and returns an integer exit code.
    Set `confirm` to a description of the effect when confirmation is needed.
    Run `cargo xtask gen-registry`. The catalog row contains
    `route`. POST JSON such as `{"values":{"count":2}}` to that route on the
    authenticated local web app. Include `"confirm": true` after approval
    when required. The handler must produce output suitable for agents. In
    the feature’s Playwright story, POST to the literal route with
    `await page.request.post(...)` so the action coverage check can find it.
  - `cargo xtask gen-registry` (`xtask/src/gen_registry.rs`; it reads the
    argparse tree with the Python in `gen_registry/export.rs`) combines CLI leaves and web-only declarations
    and writes one committed file,
    `crates/cbcli/registry/registry.json`: `meta` (Python minor version, help
    width, row count, repeatable option modes), `notes` (the terminal-only,
    confirm, yes-from-confirm and agent-note maps), `rows` (the exact
    `careerbrew actions --json` rows),
    `exclusive` (mutually exclusive CLI options) and
    `help` (each parser path's `--help` text, rendered at a pinned 80 columns
    on the pinned Python). It also writes `config/native-routes.txt`, one
    `<action> <python|native>` line per CLI action; a
    regeneration keeps each existing route.
  - `actions.catalog()` reads that file, so `careerbrew actions`, the web app's
    Actions view and `actions.run()` read one list, and the catalog builds no
    parser. The parser walk stays as `actions.catalog_from_parser()`, the
    generator's source and the parity test's oracle.
  - Python `--help` still comes from argparse: that is the one second path, and
    the parity test binds it to the stored help text. `rust-26` flips the
    direction, so the registry generates the parser.
  - Parity: `crates/cbcli/tests/step_registry.rs` (committed files equal a fresh
    export; all rows equal the parser walk; the rows print byte-equal to
    the actions reference `capture_actions.rs` points at; every action has its
    help text and a route line; the Python minor version matches
    `.python-version`). The gate step `registry` runs
    `cargo xtask gen-registry --check` and prints the fix line.
  - `careerbrew actions --json` output did not change, so the frozen capture
    references stay as they are.
  - The pilot binary exists: crate `crates/cbcli` (package `careerbrew-cli`,
    binary `careerbrew-native`, no dependencies). It compiles the registry in
    and serves `actions [name] [--json]` and static `-h/--help` (root, group,
    leaf). Its JSON writer reproduces Python's `json.dumps(indent=1)` bytes
    (`\uXXXX` escapes with surrogate pairs, number text kept as written).
    It prints argparse's usage error for an unknown flag or an extra name
    (exit 2). Anything else exits 64 with `native: unsupported <command>`:
    other commands, root flags, `--`, `--json=x`, combined short flags, help
    at a width other than 80 columns (`COLUMNS` set to another value, or no
    `COLUMNS` and a terminal), and the text listing when a source of
    Python's `privacy.redact` terms could read differently here (see
    "Native redaction for the listing and the routed commands"). With events
    on it appends Python's
    content-free `cli.run` row after a successful `actions`; it never sends
    telemetry ([decision 0010](decisions/0010-native-pilot-hooks.md)).
  - The route prelude exists, default Python. `cli.main()` with no argv (the
    console script only; `actions.run()` and tests pass argv) calls
    `_native_route` before it builds the parser. In order: `CAREERBREW_NATIVE=off`
    keeps Python. A bare run stays on Python. Startup flags alone use
    the `start` route. At `COLUMNS=80`, root and group help use the catalog
    route (rust-26). Each action uses the longest matching route key, up to
    three command words.
    `CAREERBREW_ROUTE_<ACTION>=native|python` (upper case, other characters
    `_`) wins over the table, for rollback; the binary is
    `CAREERBREW_NATIVE_BIN` or `target/release/careerbrew-native`. A missing
    or non-executable binary, or one that cannot start, logs
    `cli.native_fallback`, and exit 64 logs `cli.native_unsupported`; both
    then run Python. The binary runs as a child (not `exec`), so exit 64 can
    fall back; its stdout and stderr are held (the binary buffers both until
    exit anyway) and shown only when it did not refuse, so a refusal never
    duplicates output. A signal exits 128 + N, Ctrl-C exits 130. The binary
    writes its own `cli.run` row, so the prelude adds none. The prelude reads env and the plaintext route file
    only. All routes are still `python`, so nothing changes until the
    activation PR flips `actions`. Tests: `crates/cbcli/tests/console_routes.rs`;
    story US-111 (`tests/e2e/us-111-native-actions.sh`: python, native and
    rollback print byte-identical `actions --json`). Measured cost on a
    Python-routed command: about 0.07 ms per call in process.
- **Verify scope:** the pilot binary serves no HTTP, no data and no
  role-checked command; `server.py` stays Python. So `rust-03` declares
  `http_contract`, `data_contract` and `role_contract` false, and verify lists
  `http`, `data` and `role` in `missing_contracts`. In their place it checks
  one offline contract, `registry-projection`: the candidate's
  `actions --json` stdout, wrapped as `{"actions": ...}`, must equal the body
  of the frozen capture-http `/api/actions` cases 0 and 4. The candidate is
  not checked on the other 19 HTTP cases, `http:side-effects`, DATA 1 to 10 or
  `jobs strategy`. Both sides run with `COLUMNS=80` and `LINES=24`: help is
  checked at 80 columns only, and Python `--help` stays argparse. Every
  candidate run has Python denied (`python_denied: "env"`, below). This
  narrowing needs the owner's sign-off.
- **Verify cases** (`baseline::RUST_03_CASES`, 14 CLI cases plus
  `registry-projection`): `actions-json`, `actions-text`,
  `actions-name-json` (`actions config.set --json`), `actions-prefix-json`
  (`day`), `actions-prefix-text` (`work`), `actions-none-json`,
  `actions-none-text`, `actions-bad-flag` (`actions --bogus`, exit 2),
  `actions-extra-pos` (`actions a b`, exit 2), `help-root`, `help-short`,
  `help-group` (`day --help`), `help-leaf` (`config set --help`) and
  `help-actions`. The two exit-2 cases compare exit and the empty stdout; their
  stderr is pinned in `crates/cbcli/tests/cli.rs`. The registered candidate
  is the release build `target/release/careerbrew-native` (rust-02 stays on
  debug); `measure` records it as `candidate_profile: "release"`. Build it
  first: `cargo build --release -p careerbrew-cli`. The events-on case (one
  `cli.run` row on both sides) is checked by the crate tests and by hand, not
  by verify yet.

#### rust-03 verdict

`decide` for `rust-03` said `activate` (2026-11-19). Numbers, Python oracle
then native candidate:

| Measure | Python | Native |
|---|---|---|
| Cold CPU p95 | 630 ms | 4.2 ms |
| Warm CPU p95 | 142 ms | 4.1 ms |
| Peak RSS | 67 MB | 5.1 MB |

The noise floors are still `unmeasured`, so `decide` used the 1.10 ratio
(task `rust-00-measure-noise-floors`).

So `config/native-routes.txt` now says `actions native`. The console script
runs `careerbrew actions` in `careerbrew-native` by default. Rollback needs no
code change:

- `CAREERBREW_ROUTE_ACTIONS=python` sends `actions` back to Python.
- `CAREERBREW_NATIVE=off` sends every action to Python.
- A missing or broken binary falls back to Python and logs
  `cli.native_fallback`. An exit 64 falls back and logs
  `cli.native_unsupported`.

With `CAREERBREW_HOME` unset, Python's data root is `<repo>/private`. The
binary cannot find the repo on its own, so the console script passes it in
`CAREERBREW_NATIVE_REPO`. The binary then writes its event row under
`<repo>/private`, as Python does. `~` and `~/...` expand from `HOME`, as
Python's `expanduser` does. An empty `CAREERBREW_HOME`, `~user`, or no repo
value exits 64, so Python runs and keeps its own behavior.

#### Catalog successors

After editing the CLI, regenerate its registry with `cargo xtask gen-registry`.
Run `cargo xtask catalog-successor <name>` with a new lowercase name such as
`review-help-v17`. Review and commit the two JSON fixtures and `catalog-chain.in`.
The first entry pins the current action and HTTP files, action count and Python source count.
When only Python files change, update the first entry's last number to the count from
`git ls-files 'src/careerbrew/*.py' | wc -l` if it changed. Keep the historical counts.
Older entries keep their byte pins. Only HTTP cases 0 and 4 receive new response bodies and lengths.
Add a feature test for the intended action changes.

If another catalog change reaches main first, commit your branch work and run:

```sh
git fetch origin main
cargo xtask catalog-successor --rebase
```

The command starts a merge from the fetched main and leaves it open for review.
If feature files conflict, resolve the source edits, regenerate the registry and stage those resolutions.
Leave the catalog chain conflicted, then rerun the same command. It rebuilds and stages only the branch's
reference pair and the merged chain. Review the staged changes before committing the merge.

The command is native since 2026-12-16 (#302). It replaced
`scripts/catalog-successor.py` and starts no Python process. It writes the
catalog from the `rows` of `crates/cbcli/registry/registry.json`, in the form
`careerbrew actions --json` prints. The capture tests still compare the
frozen file with the Python output.

- **Hypothesis**: The native command writes the same bytes and gives the
  same exit codes as the Python script, so the script and its Python test
  can go. Tracked Python files fall by 2.
- **Measurement**: run the script and the command on the same synthetic
  two-branch repository (a refused name, two successors, a merge with a
  chain conflict, a refused rebuild over an edited file, the rebuild, two
  usage errors). Compare each exit code, each printed line and every file
  in the fixture folder. Also write the committed pair back with the new
  code and compare the bytes. `git ls-files '*.py' | wc -l` before and after.
- **Success**: 9 of 9 exit codes and 3 of 3 printed lines equal; 7 of 7
  fixture files byte-equal; the committed pair is written back with 0
  changed bytes; the count falls by 2.
- **Pivot**: 1 different byte or exit code keeps the script in the tree.
- **Anchor**: McKeeman (1998),
  [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### rust-04: Port privacy, policy and approval enforcement

**Hypothesis.** Native policy tests can protect public text and refuse
malformed approvals without leaking any record contents.
The native `approvals show` reader can report a validation error directly.

**Measurement.** Compare the Python public scrub and approval validation
suites with `cargo test --locked -p careerbrew-policy --test controls` and
`cargo test --locked -p careerbrew-vault --lib receipts`.
Replay `step_rust05` in UTC and Asia/Tokyo without Python.

**Success.** Keep every public text example and all eight malformed queue
cases. Refuse a non-list, keep valid records readable and leave rejected
writes byte identical. Match exit 2, the fixed error and the single error
event for the recorded malformed lookup. Retire two Python suites.

**Pivot.** Keep the affected suite on one missing check, text mismatch,
leaked value, file change or replay difference.

**Anchor.** [Python 3.11 exception handling](https://docs.python.org/3.11/tutorial/errors.html#handling-exceptions)
(2022) describes how an exception subclass reaches its parent handler.

The public scrub examples run in `crates/policy/tests/controls.rs`.
The queue cases run in `cargo test --locked -p careerbrew-cli --test storage_contracts approval`.
They check the validator, readers, writers and unchanged file bytes.
For a malformed queue, `approvals show` prints the fixed error, emits
one `cli.error` event and exits 2. The recorded `step_rust05` case
checks that result against Python. A failed store read or an unsupported
profile still goes to Python, as do malformed list and guidance reads.

- **Depends on:** `rust-02`, `rust-03`.
- **Boundary:** all data exits and permission decisions.
- **Change:**
  - Port pure canary scanning, role and policy decisions over supplied typed
    records, allowlists, redaction, and approval-receipt validation.
  - **Not here:** receipt storage (`rust-05`); live plugin and machine
    resolution (`rust-07`).
  - Keep deny-by-default handling of malformed configuration.
  - Run these guards before any native mutation or network action.
- **Inputs:** `src/careerbrew/privacy.py`, `approvals.py`, `work/access.py`.
- **Outputs:** the native policy decisions that every later native step calls first.
- **Gate:** 0 canary leaks, unauthorized reads, or role or approval bypasses
  across all positive and negative fixtures.

#### Sub-steps (2026-11-19)

rust-04 ships as six task issues. Preparation tasks may land
before `rust-03`. Candidate tasks wait for `rust-02` and `rust-03`.

| Task | Kind | What it does |
|---|---|---|
| `rust-04a` | preparation | Vector-driver harness: a driver kind in `baseline`, `verify` and `measure`; one scratch vector file per run; positive control, planted defects and refusals. |
| `rust-04b` | preparation | Python deny-by-default: `approvals.validate_records` and `access.validate_directory`, failing tests first. A behaviour change, so its own patch release. |
| `rust-04c` | preparation | Python oracle `tests/oracles/rust04.py`, the vector generator, and `baseline-rust-04.json` committed with the prediction. |
| `rust-04d` | candidate | `crates/policy` core: forbid-IO gate, canary engine, `filter_terms`, allowlists; sets `canary-*` and `allowlists`. |
| `rust-04e` | candidate | Four independent PRs: canary outputs; `public-scrub` alone; approvals; access. |
| `rust-04f` | candidate | 30-pair measure, decide record, "Current state", crate row (production use: none), inventory and source map refresh. |

`activate` is a component verdict only. `scripts/rust-shipped-crates.txt`
stays unchanged until the `rust-05` and `rust-07` closure is native.

#### Ownership split

The crate `crates/policy` does no IO. A gate step rejects `std::fs`,
`std::env`, `std::process`, `std::net`, `SystemTime` and RNG in it. The
caller supplies terms, records, the directory, `now` and `id`.

| Function or concern | Owner step |
|---|---|
| Pure decisions in `privacy.py`, `approvals.py`, `work/access.py` | `rust-04` |
| `approvals.load`, `write_json`, `events.emit` | `rust-05` |
| `privacy._read_terms`, `sensitive_terms` file and plugin resolution | `rust-07` |
| `scan_repo` git plumbing, `_staged_entries`, `_visual_snapshot_png` (moved out of rust-04) | `rust-27` or `rust-27b` |
| `_owner_terminal` (moved out of rust-04) | the CLI or goals step |

The fold and match engine lives once, in `crates/policy`. The rust-27b
leak check depends on it after a rebase. No forked copy.

#### CLI handler table

`src/careerbrew/cli.py` calls `privacy.`, `approvals.` and `access.` at 13
sites. Each row is either ported (calls the policy crate) or deferred.

| # | Handler | Call | Status | Reason |
|---|---|---|---|---|
| 1 | `say` | `privacy.redact` | ported | pure redaction over supplied terms; term loading stays with `rust-07` |
| 2 | `cmd_approvals_request` | `approvals.request` | ported (decision) | `request_item` builds the record; the save is deferred to `rust-05` |
| 3 | `cmd_approvals_request` | `approvals.guidance(5)` | ported | pure over supplied records |
| 4 | `cmd_approvals_guidance` | `approvals.guidance()` | ported | pure over supplied records |
| 5 | `cmd_approvals_list` | `approvals.load` | deferred to `rust-05` | reads the encrypted store |
| 6 | `cmd_approvals_show` | `approvals.get` | ported | pure lookup over validated records |
| 7 | `cmd_approvals_decide` | `approvals.decide` | ported (decision) | `decide_items` keeps Python's check order; the write is deferred to `rust-05` |
| 8 | `cmd_privacy_scan` | `privacy.scan_files` | ported (decision) | matching is ported; file reads and data-root paths are deferred to `rust-05` and `rust-07` |
| 9 | `cmd_privacy_scan` | `privacy.scan_repo` | partial (#1745) | explicit absolute `--repo` paths use the rust-27b scanner, including `--staged`. Python handles `--show` and implicit or relative paths |
| 10 | `cmd_draft_route` | `access.route` | ported | insertion order kept |
| 11 | `cmd_draft_route` | `access.load` | deferred to `rust-05` | reads the directory file; `validate_directory` is ported |
| 12 | `cmd_draft_judge` | `access.judge` | ported | pure over supplied directory |
| 13 | `cmd_draft_judge` | `access.load` | deferred to `rust-05` | reads the directory file; `validate_directory` is ported |

The `privacy.PrivacyError` catch in `main` is an exception class, not a
call. The native error keeps the same message and exit code.

Each listed test file maps to vectors: `test_privacy_index.py`,
`test_privacy_scan_file.py` (decision parts), `test_plugins_privacy.py`
(decision parts), and the approvals and access tests.

#### Vector contract

- One generator makes the vectors. xtask runs it once per run into a
  scratch file and passes the same file to both drivers. Only the
  generator is tracked.
- Python driver: `python -I tests/oracles/rust04.py <set> <file>`. Rust
  driver: the `policy-vectors` binary. Both print with the same
  `json.dumps` settings the CLI uses.
- Sets: `canary-core`, `canary-match`, `leak-spans`, `assert-redact`,
  `allowlists`, `public-scrub`, `private-path`, `approvals`,
  `receipt-validate`, `access`, `assert-no-echo`.
- Canaries are synthetic. No output may hold term text (`assert-no-echo`).
- A malformed record gets a fixed, content-free refusal in Python first
  (`rust-04b`). Rust matches those bytes and exit codes. A panic or a
  different refusal is a failure. The out-of-contract table is empty.
- Planted defects, each must fail and name its case: one `EXTRA_CASES`
  entry removed; the `<` removed from the mention lookbehind; the receipt
  validator accepts an unknown status.

#### Vector-driver harness (rust-04a)

`cargo xtask migration vector-check` is the vector-driver kind
(`xtask/src/vecdriver.rs`). For the registered corpus, omit Python:

```sh
cargo build --locked --release -p careerbrew-policy --bin policy-vectors
cargo xtask migration vector-check --candidate "$PWD/target/release/policy-vectors" --out "$PWD/check.json"
cargo xtask migration verify --step rust-04 --out "$PWD/verify.json"
```

Each output needs a new path. The two commands use the same pinned
vectors and record the reference revision. A change to any of the five
registered Python inputs stops replay. Review the change and refresh
the corpus, or supply the live Python interpreter.
Live mode means the caller passed `--python`. The five source digests
do not cover transitive imports of `privacy.py` and `approvals.py`,
including `paths`, `store`, `plugins`, `calendar` and `events`.
After setup, `cargo test --locked -p careerbrew-xtask --test verify policy_verify_with_python`
still compares the native candidate with the current Python tree.
Replay requires all 276 case IDs and 24 file checks on a complete run.
A custom generator
and driver require `--python`. In live mode the command runs the tracked generator once
(`python -I <generator> <file>`) into a scratch file of
`{"sets": {"<set>": [{"id", "op", "input"}]}}`, then gives that same path to
both drivers (`<driver> <set> <file>`, answer shape as in the rust-01 vector
framework). It hashes the file after the generator writes it and again after
every driver run; a driver that changes it is refused, and the record counts
these checks (`vector_file_hash_checks`). The record also names the
candidate that ran (`candidate.kind`: `rust-binary` or `python-test-script`)
and the plant (`candidate.plant`, `none` on a real run). Each driver first answers `unicode-version`; a mismatch records one
failed `unicode-version` case and runs no vector case. Cases are
`<set>:<id>`, compared with the shared `depvec::compare`.

- Exit 0 when every case passes, 1 when a case fails, 2 on a refusal
  (missing driver, generator failure, unreadable or malformed vector file,
  an `--out` that is relative or already exists, checked before the
  generator runs).
- `--generator`, `--driver` and `--test-candidate-script` must resolve
  (after `..` and symlinks) to files inside the repo root; any other path is
  refused with a fixed message that does not echo it.
- On a set run, a candidate that exits non-zero or prints JSON that is not
  a valid answer is not a refusal: each case of that set fails (exit 1). A
  bad Python oracle answer, or no Unicode version from either side, is a
  refusal.
- Planted controls (`--test-plant`): `remove-case`, `change-byte` (one byte of the first
  case's output value, never a key) and `unicode-mismatch`. Each fails and names its case
  (`xtask/tests/vecdriver.rs`, with the synthetic fixtures in
  `xtask/tests/fixtures/vecdriver/`). `migration self-test` runs 4 more
  compare controls.
- `vecdriver::STEPS` registers `rust-04` (`rust-04d`): generator
  `tests/oracles/rust04_vectors.py`, oracle `tests/oracles/rust04.py`,
  candidate `target/release/policy-vectors`, and the sets the candidate covers
  (all eleven). A missing set fails verification. `baseline` and `measure`
  still run the live Python workload for timing.

#### Synthetic vector controls without Python (#303, #1236)

**Hypothesis.** A recorded generator and driver can exercise the real
vector comparison in both roles without a Python interpreter.

**Measurement.** Run `heavy-run scripts/replay-source-guard.sh record-vectors`
twice from the same pin and compare both files. Run
`heavy-run scripts/replay-source-guard.sh` in a checkout without a virtual
environment. Count tracked Python files with `git ls-files '*.py' | wc -l`.

**Success.** All eight original tests pass in UTC and Tokyo. One byte of
vector drift fails. Both recordings are identical. Retire two Python files.

**Pivot.** Keep the live fixtures for a single mismatch, a missed planted
defect or a lost check of the shared vector file.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The recorder reads only the two old fixtures from the revision in
`scripts/replay-source-guard.sh`. Use Python 3.12 to record. Commit both
JSON files together after reviewing the differences. The Rust test checks
the generator digest and supplies the exact Unicode version and driver
answers through a per-test symlink to a shared read-only script. Each test
keeps its own answers beside the link. It checks that the driver receives
the generated file unchanged. The real vector harness still launches
each process and checks the file after every run.

**Concurrency prediction.** If every case uses the same preinstalled
driver, parallel child processes cannot inherit a writable descriptor
for a new executable. Run `heavy-run cargo test --locked -p careerbrew-xtask --test vecdriver`.
Require one shared executable, separate response directories and zero
launch errors in ten parallel test runs. Revisit the launch protocol
if a single run fails.

#### Policy verification without Python (#303, #1236)

**Hypothesis.** The policy verifier can compare all 11 sets against
recorded Python outputs while running the real Rust candidate.

**Measurement.** Run `heavy-run scripts/replay-source-guard.sh record-policy`
in UTC and Asia/Tokyo. Compare the recordings with `cmp`. Then run
`heavy-run scripts/replay-source-guard.sh` before environment setup.

**Success.** Zero differing bytes, 11 sets, 24 vector hash checks, one
planted wrong answer identified by case and one unsupported set refused.
One changed input byte must invalidate the recording.

**Pivot.** Keep the live test if either recording differs or any control
is lost.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Run `heavy-run scripts/replay-source-guard.sh record-policy` to refresh
the synthetic vectors and the responses to the Unicode probe and each
set. Review `policy.json` before committing it. Keep the script revision
and `POLICY_PIN` in `vecdriver.rs` and `PIN` in `rust04_verify.rs` in sync.
The Rust driver checks all set names, compares each answer and rechecks
the vector file after each side. Five synthetic scrub values are built
at runtime as in the original generator. The input digest covers the
complete generator output before substitution. The baseline and timing commands
still run the live Python generator and driver.

#### Oracle and generator (rust-04c)

- Generator: `python -I tests/oracles/rust04_vectors.py <new-file>` writes
  every set's cases and the synthetic canary terms. It refuses an existing
  file. It reads no clock, randomness or data folder.
- Oracle: `python -I tests/oracles/rust04.py <set> <file>` prints one line,
  `{"set", "unidata_version", "results": [{"id", "output": {"ok": ...} |
  {"error": {"class", "message"}}}]}`. `--all [<file>]` runs every set (from
  the generator in memory when no file is given) and prints only set names,
  the case count, the Unicode version and a SHA-256 of the results.
- The real functions run on supplied data. For one case at a time the
  oracle replaces the approvals store, events, clock and id, and the data
  root and plugin list behind `sensitive_terms`.
- No term text in any output: matched text is a length, a term pattern is a
  hash, a filtered term is its `term_id`. Every output is checked against
  every term pattern; a hit exits 3 and names the case only.
- Until `rust-04b` lands, `validate-records` and `validate-directory` cases
  report `{"validator": "absent"}`.
- `cargo xtask migration baseline --step rust-04` runs the oracle with
  `--all`. `verify` runs the vector-driver kind (`rust-04d`) over all 11
  sets. `measure --step rust-04` runs the generator once into a scratch
  file and times `target/release/policy-vectors --all <file>` (every set,
  same no-echo check, no results digest) against the oracle's
  `--all <file>` over the same file, so neither side's samples include
  vector generation; both commands show the file as `<vectors-file>`
  (`rust-04f`). So measure's oracle args differ from baseline's (`--all`,
  generation in memory). `decide` judges CPU and RSS only on the measure
  record's own paired oracle samples, so the two regimes are never
  compared against each other; the baseline feeds only protocol checks and
  the warm noise floor, which is therefore measured with generation
  included (a slightly wider floor than the measure oracle's).

#### Policy crate core (rust-04d)

- `crates/policy` holds the canary engine and allowlists. `policy-vectors <set> <file>` prints the oracle's answer line in `json.dumps` form; an output that holds term text exits 3 and names the case only.
- Python `str` and `re` rules come from generated tables (`cargo xtask gen-policy-tables` writes `src/tables.rs`): `isalnum`, `isalpha`, `isdigit`, `\d`, `isspace`, simple and full lowercase, and `EXTRA_CASES`. NFKC uses `unicode-normalization` (Unicode 18) but cuts the text at each char unassigned in Python's 15.0; the normalization stability policy makes that exact. Known gap: the final-sigma context reads Rust's own Unicode data.
- `filter_terms` keeps the first-seen order for terms of equal length. Python's order there follows the string hash seed, so the vectors avoid ties.
- Gate step `rust-policy-io` refuses `std::fs`, `std::env`, `std::process`, `std::net`, `std::io`, `std::os`, `std::time`, `std::thread`, `SystemTime`, `Instant`, RNG names, `unsafe`, print macros and impure dependencies in the library (not `src/bin/`). Test: `tests/unit/test_policy_no_io.py`.
- Controls (`crates/policy/tests/controls.rs`): removing any load-bearing `EXTRA_CASES` group fails exactly its case, `extra-cases-<index>`.
- Wired: the oracle answers `python -I tests/oracles/rust04.py unicode-version` (`15.0.0` on Python 3.12, as the Rust tables), and `cargo xtask migration verify --step rust-04 --python "$PWD/.venv/bin/python" --out <new-file>` runs `policy-vectors` over every oracle set (11 since `rust-04f`). The record adds `step`, `schema` and `planted_wrong_vector`; `--test-wrong-vector <set>` changes one byte of that set's first answer and must fail naming it (`xtask/tests/rust04_verify.rs`). `--test-oracle`, `--test-scope` and `--test-plant-home-write` are refused for this kind.

#### Canary outputs (rust-04e, PR 1 of 4)

- `crates/policy/src/outputs.rs` ports `assert_clean`, `redact` and
  `_names_private_path`. `policy-vectors` now also answers `assert-redact`
  and `private-path`.
- `assert_clean` refuses with `PrivacyError` and the count, the place and
  term ids only. `redact` returns the input unchanged when no term matches;
  otherwise it normalizes once and replaces each term's matches in term
  order on the text so far, like `re.sub`.
- `_names_private_path` follows `(?<![\w.-])private/([\w.-]+)` with
  `finditer` steps; `\w` and `\s` use the Python 3.12 tables.
- Vectors map `test_redact_and_assert_clean` (`test_plugins_privacy.py`)
  and the path tests of `test_privacy_scan_file.py`. `test_privacy_index.py`
  covers the `scan_repo` index reads, which moved to `rust-27`; no vector.
- Byte compare (one-off script, both drivers on one generated file): every
  set the crate answers is byte-identical with the oracle.

#### Scrub, approvals and access (rust-04e, PRs 2 to 4)

- Landed as one change. `policy-vectors` now answers every rust-04 set:
  `public-scrub`, `approvals`, `receipt-validate` and `access` too.
- `pyre.rs` is a small backtracking matcher for the fixed `re` patterns of
  `privacy.py` and `work/access.py`: greedy quantifiers, groups,
  alternation, classes, `\w` `\s` `\d` `\b` `^` `$`, fixed-width lookbehind,
  lookahead and `re.IGNORECASE` (the canary fold, ranges checked on the
  lowercase and its uppercase, like `_sre`). `sub` and `finditer` follow
  sre's empty-match rule. Other syntax is refused when a pattern is built.
- `scrub.rs` ports `scrub_public` with the same pattern text and steps.
  It matched the oracle on the first round, so it stays native; the pivot
  (keep it in Python) was not needed. A replacement with a backslash (a
  `re` template) is out of contract and refused.
- `approvals.rs`: the receipt validator, `request_item`, `decide_items`
  (title or decision check, then the validator, then the first record
  with the id), `pending`, `guidance` (stable newest-first sort) and `get`.
  The caller supplies `now` (an ISO string) and the new id; records keep
  their key order and `dict.update` appends new keys.
- `access.rs`: `validate_directory`, `blocker`, `_topic`, `owner`,
  `existing`, `route` (keys in Python's insertion order), `mentions` and
  `judge`. `str()` of a non-scalar directory value is out of contract.
- Planted defects (`crates/policy/tests/controls.rs`): the `<` removed from
  the mention lookbehind fails exactly `mentions-angle`; a validator that
  accepts an unknown status fails exactly `validate-unknown-status`.
- New vectors map `test_privacy_scan_file.py` (line and match kind in
  `leak-spans`) and `test_public_scrub.py` (bypass, ordinary-text and
  suspects cases, canaries in place of its terms).
- Byte compare (one-off, both drivers on one generated file, 268 cases):
  all 11 sets byte-identical. A one-off random check of 600 scrub texts and
  200 mention texts also agreed. `verify --step rust-04` still waits for
  the step's registration in `vecdriver::STEPS` (rust-04f).
- Review fixes: two new vectors, `scrub-empty-term` (`terms: [""]`:
  the replacement goes in at every empty match, like `re.sub`) and
  `get-unknown-nonprint` (an approval id with `\x85`, `\u2028`, `\xa0`,
  `\u200b` and `\U000e0001`). `py_repr` now escapes every char that
  `str.isprintable` refuses (`text::is_printable`, a Unicode 15.0.0 table
  checked against CPython for every code point). These two vectors are new
  since the 268-case compare and are not yet compared by a driver run.

##### Matcher limits

- A greedy repeat of a one-char node (a char, a class, `\w` `\s` `\d`
  and their negations, `.`) runs in a loop: it counts the longest run,
  then backs off one char at a time, like sre's `REPEAT_ONE`. Stack use
  stays flat, so a 2 MB URL or base64 token is scrubbed without a crash
  (control `a_two_megabyte_token_is_scrubbed_and_searched_without_overflow`).
- A repeat of a wider body (a group or a sequence, such as
  `(?:[a-z0-9-]+\.){2,}`) still recurses once per repeat. A text with
  hundreds of thousands of repeats of such a body can overflow the stack.
  No vector covers it yet.
- `search` tries every start in turn. It builds the empty group record
  once per search and copies groups only when a group took part. A
  pattern that fails late at each start of a long `\w` run stays
  quadratic in the run's length. CPython is quadratic there too:
  `scrub_public` on an 80,000-char `\w` token took 38 s in Python 3.12.
  A caller must bound input length before either side sees it.

##### rust-05 boundary notes

- `approvals.load() or []` (an empty or missing file read as no records)
  is the storage caller's coercion. It belongs to rust-05; the rust-04
  functions take the record list as given.
- Float text in echoed records is out of contract: serde_json and
  `json.dumps` can print the same float differently. It stays out until a
  vector covers it.

#### Unicode version check

The verify record stores Python's `unicodedata.unidata_version` and the
Rust table version. When they differ, verify refuses before any case runs.
Case folding and word splits depend on this table.

#### Traps to remember

- Python `str.split()` and Rust `split_whitespace` differ on some Unicode
  spaces. Port the Python rule, not the Rust default.
- `re.IGNORECASE` is not full Unicode case folding. Match Python's rule.
- An approval id can appear twice with the first copy already decided.
  Keep Python's lookup order, and cover it in `receipt-validate`.
- Vectors come from one generator, never two. Two generators can agree
  with each other and both miss a case.


#### rust-04 verdict

`decide` for `rust-04` said `activate` (2026-11-20). `verify` passed 270 of
270 cases over all 11 sets. Numbers, Python oracle then native candidate (30
pairs per regime, macOS):

| Measure | Python | Native |
|---|---|---|
| Cold CPU p95 | 115 ms | 34 ms |
| Warm CPU p95 | 119 ms | 33 ms |
| Peak RSS | 41 MB | 4.1 MB |

The candidate is the release build: build it first with
`cargo build --release -p careerbrew-policy --bin policy-vectors`. The debug
build used 3.5 times the Python CPU (warm p95 412 ms) and got `keep-python`
with `cpu-regressed`. The noise floors are still `unmeasured`, so `decide`
used the 1.10 ratio. `activate` is a component verdict only: no caller uses
the crate until the rust-05 and rust-07 closure is native, so
`scripts/rust-shipped-crates.txt` stays unchanged.

### rust-05: Port encrypted storage and transaction locks

- **Depends on:** `rust-01`, `rust-02`, `rust-04`.
- **Boundary:** file codecs, key lifecycle, atomic files and cross-process locks.
- **Change:**
  - Keep the encryption envelope, key location and mode, missing-key refusal,
    JSON, YAML and JSONL meanings, atomic replacement, unique temporary names,
    lock paths and write-if-changed.
  - Extract here: the key-path and key-load functions now in `backup.py`,
    settings IO, and minimal content-free event emit. Native storage must never
    depend on later backup, config or event orchestration.
  - Include approval-receipt storage. One implementation per provider.
  - Prove mixed Python and Rust writers under the same advisory lock, and at
    crash and interruption boundaries.
  - Port whole transactions together. Never hold a parent lock while a child
    takes it again.
- **Inputs:** `src/careerbrew/store.py`, `vault.py`, `secrets.py`, `keyfile.py`
  (key provider), `config_io.py` (settings IO), `events.py` (emit primitive), `approvals.py`
  (receipt IO); the disconnected `crates/vault` codec.
- **Outputs:** the native storage engine and key provider.
- **Gate:** 100% old and new round trips; 0 lost or duplicate writes in 1,000
  mixed-writer operations; 0 plaintext secret exits or file-mode regressions.
  Production dispatch waits for the closure in the
  [worked example](#build-order-versus-production-activation).
- **Sub-step `rust-05a` (Python provider split, no behaviour change):**
  the seams the native port takes over now live in their own modules.
  - `keyfile.py` holds `key_path` and `load_key` (path, mode `0600`,
    missing-key refusal). `backup.key_path` and `backup.load_key` stay as
    thin names, so callers and test patches keep working.
  - `config_io.py` holds `read_settings` and `write_settings` for
    `settings.yaml`. `config` keeps the schema, validators and the settings
    lock.
  - `events.emit` is `events.record` (the clean row) then `events.write_row`
    (the append). The `ts` stamp stays on the wall clock.
  - Tests: `crates/cbcli/tests/storage_contracts.rs`.
- **Sub-step `rust-05b` (Python hardening, done first):** the Python oracle
  now holds the contract the Rust port must match.
  - `vault._rewrite` uses a temp name unique to each writer and removes it
    when the swap fails; `store.write_text` removes its temp file too.
  - `backup.load_key` creates a new key with `O_CREAT | O_EXCL` at mode
    `0600`. A first run that loses the race reads the other run's key.
  - `config.set_value` and `config.unset` hold `.settings.yaml.lock` (data
    root) across read, change and write.
  - A plaintext `store.append_jsonl` takes the same `.<name>.lock` that
    `upsert_jsonl` takes.
  - Tests: `crates/cbcli/tests/storage_contracts.rs`.
- **Sub-step `rust-05b2` (Python hardening):** `approvals.request` and
  `approvals.decide` hold `.approvals.json.lock` (data root) across load,
  change and save, like `upsert_jsonl`. Readers take no lock. The event is
  emitted after the lock is released. Tests:
  `crates/cbcli/tests/storage_contracts.rs`.
- **Sub-step `rust-05c` (native key provider, component only):**
  `crates/vault/src/keyfile.rs` ports `keyfile.key_path` and
  `keyfile.load_key`. The caller supplies the facts Python reads from its
  process (`CAREERBREW_KEY_FILE`, home, data root, and whether sealed data
  exists), so the module needs no backup, config or event code.
  - Same contract: default path `~/.config/careerbrew/backup.key`, `~/`
    expansion, refusal inside the data root (non-strict resolve), stripped
    read, missing-key refusal without `create`, refusal when sealed data
    exists, `O_CREAT | O_EXCL` create at mode `0600`, and a race loser reads
    the winner's key (empty after 50 tries of 10 ms is an error).
  - The former `~user/...` gap is closed in rust-05h.
  - Unit tests sit in the module. No production dispatch and no Python
    cross-engine vectors yet.
- **Sub-step `rust-05d` (cross-engine key, native atomic write, component
  only):**
  - `crates/vault/src/atomic.rs` ports `store._tmp_for`, `store.write_text`
    and `store.write_text_if_changed`: a temp sibling
    `.<name>.<pid>.<8 hex>.tmp` made with `O_EXCL` (a name clash takes a new
    name), a rename over the target, the temp removed on any failure, and an
    equal stored text left alone (same bytes and mtime). An unreadable file is
    written again. The caller says whether the path is sealed.
  - `vault-store` (`crates/vault/src/bin/`) is a synthetic-only transport:
    `read`, `write` and `write-if-changed` with an explicit key file and data
    root. It never prints the key.
  - `tests/unit/test_rust05d_key_interop.py`: a key Python's `load_key`
    makes opens a file in Rust, a key Rust's `load_key` makes (mode `0600`)
    opens the Rust-sealed file in Python, missing-key and inside-data-root
    refusals, write-if-changed, and 20 concurrent Rust writers leave one
    whole file and no temp.
  - Why not the vector driver: these cases cross engines through files, so
    the two drivers' answers would not be byte-equal values. The pure
    vector set stays for the codec; this pairs real processes instead.
  - The lock port and the mixed-writer run are in rust-05e (this PR).
  - The former UTF-8 gap is closed in rust-05f: only a vault decode failure
    permits rewrite; invalid UTF-8 and other filesystem failures propagate.

- **Sub-step `rust-05f` (storage, receipts and interactive handlers, component
  only):**
  - `tests/oracles/rust05.py` calls the real Python providers with
    invocation-scoped synthetic adapters. The `rust-05` baseline runs its
    stateful `--all` workload; `target/release/vault-store --all` is the
    registered measure candidate. The custom `xtask/src/rust05.rs` verifier
    compares typed values, decrypted-content digests, modes and envelopes,
    never random ciphertext bytes. It also runs the ten DATA cases. Its record
    carries the shared evidence-source and fixture hashes, including the
    registered DATA corpus fixture, and rechecks those inputs after the runs.
    Failed DATA phases expose only allowlisted `candidate_errors` refusal ids
    and `call_mismatches` phase/index/field ids; raw or unknown process output,
    paths and payload text stay out of the record. Reports are regular files of
    at most 1,000,000 bytes with 1 to 16 calls. At most 16 mismatch entries plus
    one truncation count are retained. Reader defaults and `create_key` use
    the same typed argument encoding as Python, and direct controls compare all
    25 bound argument values with the registered DATA fixture. YAML writes omit
    yaml-rust2's document-start marker, matching Python `safe_dump` bytes; the
    case-4 serialized-text control pins the exact output. Simple quoted YAML
    scalars also use PyYAML's single-quote style rather than yaml-rust2's double
    quotes; escaped or embedded-single-quote forms retain safe double quoting.
    An integrated baseline/verify/measure/decide control builds the registered
    release candidate on a clean runner, keeps Python below the protocol
    minimum and never refuses matching identity. Its two explicit CLI
    refusal cases allow only the observed exits 1 and 3.
  - `crates/vault/src/store.rs` composes the existing key, codec, atomic and
    lock providers. It covers missing defaults, lazy keys, nofollow reads,
    plaintext replay rules and one-lock JSONL append/upsert transactions.
    `write_text_if_changed` now propagates UTF-8 failures; only a vault decode
    failure permits rewrite. No-op text, JSON, JSONL and receipt cases retain
    the exact ciphertext, inode and mtime; `data edit` still rewrites.
  - `canon.rs` and `json_yaml.rs` moved from depvec to vault, with depvec
    delegating so its vector registry is unchanged. JSON integers are
    arbitrary precision and YAML datetimes round-trip. Serde
    `preserve_order` stays disabled.
  - `receipts.rs` reuses `policy::approvals` for every pure decision. Writers
    lock across load/validation/change/write; readers are lock-free; events
    follow a successful write and lock release. `cli.rs` ports
    `cmd_data_edit` and `cmd_secret_set` behind terminal, editor, clock, id,
    event, policy and Keychain adapters. `secrets.rs` owns backend parsing,
    resolution and Keychain storage. A secret enters only hidden interactive
    stdin and never argv, logs, events or files.
  - `tests/unit/test_rust05f_component.py` uses synthetic homes, real PTYs and
    a fake `security` executable. It covers semantic cross-engine reads,
    malformed input, no-op identity, crash points before/after temp write and
    rename, event interruption, retry and lock release. Differential controls
    also cover exact one-field and multi-field objects with serde_json's
    private number key, planted component/DATA stdout and stderr canaries,
    exact getpass newline output and POSIX `a\q` editor parsing. A hard kill may leave a temp sibling; no
    stronger cleanup is claimed.
  - Production dispatch and `scripts/rust-shipped-crates.txt` are unchanged.
    HTTP and role contracts remain scoped out. macOS and Linux noise floors
    are registered as `unmeasured`. This slice does not close `rust-05` or
    activate storage.

- **Sub-step `rust-05g` (native settings and general event IO, component
  only):**
  - `crates/vault/src/settings.rs` ports `settings_path`, `read_settings` and
    `write_settings`. Missing, empty and other falsy YAML values read as no
    overrides; writes retain the existing encrypted atomic replacement and
    PyYAML's `null` spelling.
  - `crates/vault/src/events.rs` ports general `clean`, `record`, `write_row`
    and `emit`. It retains the string-key allowlist, lowercase error classes,
    short lowercase identifiers (including Python `$`'s one-terminal-newline
    exception), arbitrary-size integers, floats and booleans, fixed
    clock/version adapters, sorted plaintext JSON lines and the exact
    `CAREERBREW_EVENTS=off` early return before clock or writer adapters.
    Event-only float output matches `json.dumps`: NaN and infinities, negative
    zero, fixed/scientific thresholds and padded exponents. Storage JSON's
    former nonfinite refusal is closed in rust-05h; event bytes and finite
    storage JSON retain their existing behavior.
  - `tests/oracles/rust05.py` now exercises these providers beside the existing
    receipts. The `receipt-events` case still contains only the original
    request and decision rows. The `rust05` entry of
    `xtask/tests/component_parity.rs` checks exact Python/Rust reports, sealed settings, rewrite and disabled-event
    identity, sorted output, identifier boundaries, exact float bytes and
    privacy. All rust-05f cases and the ten DATA
    cases remain in the same verifier and measurement workload.
  - Bulk vault/status helpers remain out of scope. Production routes,
    shipped crates and storage activation are unchanged.

- **Sub-step `rust-05h` (store helpers, key paths and data-show paths,
  component only):**
  - `crates/vault/src/helpers.rs` ports `store.outline`, `store.digest` and
    `store.cached`. Structure output retains insertion order, schema/data-key
    rules, strict business-map masking, merged list/map sizes, scalar and
    date/datetime types, JSON/YAML/JSONL line-only parse failures, text line
    counts and sealed-file reporting without values. Python `$`'s one-terminal-
    newline exception retains the original key text; 48/49-character and
    one/two-newline controls pin the boundary. Digest keys retain each
    part's sorted compact Python JSON, nonfinite floats, `default=str` and NUL
    delimiter. The encrypted cache retains content-derived paths, fixed-clock
    TTL checks, lazy compute, semantic values and exact hit identity.
  - The shared `json_yaml` storage boundary now matches Python `json.loads`
    and `json.dumps` for `NaN`, `Infinity`, `-Infinity`, negative zero and
    exponent forms. A lexical adapter replaces only nonfinite tokens outside
    strings for Serde validation and restores typed floats from the original
    syntax; arbitrary-precision integers and ordinary strings retain their
    existing paths. Real store write/read/no-op/outline and cached
    miss/hit/fresh/expiry controls carry all seven numeric cases, including an
    arbitrary-precision integer. A quoted-token near-miss proves strings stay
    unchanged. YAML and event behavior are unchanged.
  - `keyfile.rs` now expands `~user` and `~user/...` through the system account
    database in addition to `~` and `~/`. An unknown named user raises the
    native equivalent of Python's `RuntimeError`; the current account is
    covered on both hosted operating systems. Repeated slashes and lexical
    `..` suffixes retain Python's `Path.expanduser` result without an absolute
    `join` discarding the selected home or canonicalization changing `..`.
  - `cli.rs` adds component-only `cmd_data_show`. It removes one exact leading
    `private/` only at this boundary, then retains canonical containment and
    regular-file checks, restricted business output, personal-path allowlist,
    structure-only `--keys`, line-only parse diagnostics and content-free
    events. The Python issue-366 workload disables events and dynamically
    denies process, socket and secret adapters. The rust-05i follow-up adds
    native handler-internal denied-host instrumentation: all 15 groups complete
    with zero attempts, and one planted operation per channel enters the real
    `cmd_data_show` path at path resolution, personal-data policy or store read.
    The denied boundary records the attempt and refuses it before the operation
    closure executes. This proves mediation at those three injected boundaries;
    it does not claim to detect a future direct host call that bypasses them. All four primary and eleven control groups compare
    exact safe output and exit codes, and the whole synthetic parent snapshot
    retains every file's bytes and mtime. The rust-05 verifier's invocation-
    scoped observed-files walker records a retained symlink as the digest of
    its `read_link` target bytes without following it, including a dangling-
    link control. Shared capture and source-tree scans remain strict.
  - `tests/oracles/rust05.py` and the `rust05` entry of
    `xtask/tests/component_parity.rs` compare the complete stateful
    Python/Rust reports, including retained settings, events, receipts,
    storage, no-op identities and all ten DATA cases. New source files are in
    `docs/plans/rust-inventory.d/rust-05h.csv`; the rust-05 baseline and
    semantic verifier bind them.
  - Production Python and routes, shipped crates and activation tables are
    unchanged. This slice does not close `rust-05` or activate storage.

- **Sub-step `rust-05i` (bulk vault/status and native denied-host controls,
  component only):**
  - `crates/vault/src/bulk.rs` ports `vault.files`, `status`, `seal_files`,
    `encrypt_all` and `decrypt_all`. Enumeration is independent of encryption
    mode, excludes plaintext-by-design directories, replay checkouts, symlinks
    and lock/temp files, and retains sealable near-miss replay paths. Explicit
    decryption includes real replay checkouts. Status reports mixed plaintext
    and sealed counts without reading values into the report.
  - Backup/sync suffix checks are case-insensitive; a raw Fernet bundle with no
    suffix is recognized too. Every bundle refusal happens before marker or
    file mutation. Encryption removes the marker only after that preflight;
    decryption writes the exact marker only after every selected rewrite
    succeeds. Missing keys are never replaced when sealed data exists; invalid
    keys retain Python's `ValueError`, while missing or wrong-key sealed-data
    refusals retain `VaultError`.
  - Each changed file uses a unique `.<name>.<pid>.<hex>.vault.tmp` sibling,
    becomes mode `0600`, and replaces the target atomically. A caught fault
    removes its temp file, preserves earlier completed rewrites, and prevents
    later targets from starting. Already-sealed encryption targets and already-
    plaintext decryption targets retain their bytes, inode and mtime. Repeated
    bulk operations retain those no-op identities; the marker is the only
    deliberate repeat-decryption write.
  - The synthetic-only `vault-store --bulk-faults` mode plants one write, flush,
    chmod or rename fault at the second of three targets for each of
    `seal_files`, `encrypt_all` and `decrypt_all`. All 12 faults remove the
    temporary file, preserve the completed first rewrite and the failed/later
    targets' exact prior identities, stop before the third target, and retain the
    operation's marker timing. Each retry completes the remaining two rewrites
    and reads back all three values. A separate before-rename mutation control
    records the existing per-file replacement behavior: the pending rename wins.
    This is not concurrent-mutation detection, vault-wide rollback or atomicity.
  - `cli.rs` has invocation-scoped `HostOperations` process, socket and secret
    boundaries inside component `cmd_data_show`: before path resolution, before
    personal-data policy and before store read. Normal data show performs no
    host operation, and all 15 issue-366 groups individually report zero
    attempts. Each planted control calls the real handler with one injected
    operation at the matching boundary. The denied adapter records exactly one
    attempt and returns its typed refusal without executing the operation. The
    Python oracle drives equivalent attempts through `cli.main` at the same
    three provider boundaries. This is dynamic evidence for those explicit
    mediation points only; a direct call that bypasses all injected boundaries
    remains outside the proof. No business value or operation error text enters
    the report.
  - `tests/oracles/rust05.py` and the `rust05` entry of
    `xtask/tests/component_parity.rs` compare 19 bulk cases plus the
    denied-host case, including semantic state digests, modes, key presence,
    marker state, failure ordering and mutation-free refusals. Raw Fernet
    bundle output is normalized as a semantic bundle marker rather than
    hashing random token bytes. Every rust-05f/g/h case and all ten DATA cases
    remain in the same verifier and measurement workload. New source files are
    in `docs/plans/rust-inventory.d/rust-05i.csv` and the rust-05 evidence hash.
  - Production Python and routes, shipped crates and activation tables are
    unchanged. This slice does not close `rust-05` or activate storage.

- **Sub-step `rust-05e` (native advisory lock, mixed writers, component
  only):**
  - `crates/vault/src/lock.rs` ports the `store.append_jsonl` lock: an
    exclusive `flock` (`File::lock`) on the sibling `.<name>.lock`, opened in
    append mode and created if missing. A sealed append reads, adds and
    rewrites with `atomic::write_text` under the lock; a plain append just
    appends. `vault-store append` exposes it. No production dispatch.
  - `tests/unit/test_rust05e_mixed_writers.py`: 4 Python and 4 Rust writers
    make 1,000 appends to one sealed JSONL file; it opens and holds exactly
    1,000 distinct ids. A plain variant runs 200 appends.

- **rust-05 acceptance (2026-11-22, component only):**
  - One clean macOS chain at source revision
    `4c142884f2ab4590b7e3e69ec32a35aa998500d4` used release candidate SHA-256
    `cc6be50bc8f3cafc2a82bc8e9e503f4029009644a4ade9007fbb023e267fc013`.
    All three records share evidence-source hash
    `eb1f8bb5f5198e32434e0f2d241e5af7e872f21f0e8060b9ebd10d20fbfe3484`
    and fixture hash
    `1ab332eedbd15af660070a102f4dda8cc0ffefa6d66b5dc42554ce80a0474b3d`;
    verify and measure also share the candidate hash.
  - Baseline: 30 runs. Verify: 13/13 checks, including all ten DATA cases,
    with 0 violations. Measurement: 30 unique, uncached pairs in each regime.
    Cold CPU p95 was 822,211 to 84,154 microseconds; warm was 635,346 to
    77,824. Paired cold tree-RSS maximum was 87,834,624 to 4,816,896 bytes;
    warm was 63,324,160 to 4,833,280. Each ratio is below 1.10. The registered
    noise floors remain `unmeasured`, so the ratio applies fail-closed.
  - `migration decide --step rust-05` returned `activate` with no reasons.
    PR #215 also passed both hosted OS gates and public-readiness on the same
    source. This closes the component build/measurement dependency for
    rust-06. It does **not** activate production storage: that switch still
    requires the rust-02 + rust-04 + rust-05 + rust-07 activation closure,
    fresh acceptance records and rollback evidence.

### rust-06: Port backup, restore and cross-machine sync

**Transfer guards (#303, #423).** `xtask/tests/transfer_guards.rs`
covers the key, bundle and missing-key cases. The backup command
validates its target directories before it asks the writer to create
an archive. A child process supplies isolated backup settings.
The recorded rust-06 comparison and live cross-engine checks remain.

**Hypothesis.** Rust can enforce the
same key and bundle boundaries in temporary homes without Python.
**Measurement.** Compare `cargo test --locked -p careerbrew-xtask --test transfer_guards`
with the original keys, bundles and missing-key suites.
**Success.** Compare the original Python run on the parent of the
retirement commit (7 key cases, 8 bundle cases and 4 missing-key cases)
with the grouped checks in `transfer_guards`. Require zero unsafe writes,
both environment keys rejected inside the data folder and the Python
bundle refusal text for all three bundle formats. Retire three suites.
**Pivot.** Retain any suite with an untested branch, changed file or
unexpectedly accepted destination.
**Anchor.** [Python 3.12, pathlib and symbolic links](https://docs.python.org/3.12/library/pathlib.html#pathlib.Path.resolve) (2023).

- **Depends on:** `rust-05`.
- **Boundary:** encrypted archives and explicit data transfer.
- **Change:**
  - Port archive verification and restore, with strict base64 and rejection of
    trailing junk, conflict handling, and the sync allowlists.
  - Verify that backups made by either engine restore under both.
  - Any format change is a separate decision record and a separate measured task.
- **Inputs:** `src/careerbrew/backup.py`, `sync.py`.
- **Outputs:** native backup, restore and sync.
- **Gate:** 100% of valid archives restore; 100% of tampered, truncated or
  trailing-junk archives are rejected; 0 unapproved exports or lost files.
- **Component slice (native adapters, no production dispatch):**
  - `crates/vault/src/backup.rs` ports archive creation, strict verification,
    restore and retention. `sync.rs` ports pairing keys, the two-setting export
    allowlist, and corporate import validation. `transfer.rs` adapts
    `cmd_backup_create`, `cmd_backup_restore`, `cmd_backup_verify`,
    `cmd_data_status`, `cmd_pair_join`, `cmd_sync_export` and `cmd_sync_import`.
    The synthetic-only binary is `vault-sync`; it is not a shipped crate or a
    production route.
  - Archive base64 decoding is strict, including after completed padding. This
    intentionally remains different from the lenient vault-token reader.
    Restore validates every member, every corporate data rule and every
    existing destination link before the first write. `machine.yaml` does not
    cross machines. Backup, pairing and sync destinations stay outside the data
    root; new archives and keys use mode 0600. Corporate cloud detection keeps
    the exact Python set, including `pCloud Drive` and `Sync`, for both create
    and restore.
  - Ladder reads follow Python's source order: base resources, sorted locked
    plugins, then user ladders. Every source uses the encrypting store and its
    key adapter, including user ladders. The plugin adapter reads each lock
    entry and manifest, carries `origin` and source path, and rejects missing,
    escaping or symlinked resources before import. Validation requires id,
    levels and competencies, every competency field, an expectation per level,
    and mapping-shaped descriptions/examples. Differential cases apply valid
    plugin and encrypted user ladders, then prove escape, symlink and malformed
    resource refusals.
  - `tests/oracles/rust06.py` and `synthetic_transfer.rs` run twelve stateful
    groups: roundtrip and conflicts, strict rejection, malicious names and
    links, corporate restore, key/target guards, sync roundtrip/refusals,
    import allowlists, plugin ladders, user ladders and all seven successful
    handler outputs. `xtask` also
    creates a real archive with each engine, then verifies and restores it with
    the other. Both directions compare restored content and modes directly.
  - Random Fernet ciphertext and gzip bytes are not compared. The report uses
    typed results, decrypted content hashes, modes, semantic file state and
    error classes. Only the volatile archive timestamp/hash in CLI output is
    normalized, to `careerbrew-<archive>.cbk`; no other output is normalized.
    Reports contain no key, bundle plaintext or synthetic record text.
  - Verify runs every group as a phase in one owned synthetic home. It compares
    each phase's semantic write map and per-path write counts, including inode
    and modification time for same-byte rewrites. Extra, changed, missing and
    duplicate writes increment their own counters; policy output mismatches
    also increment role or authorization. Real extra, missing and duplicate
    native-write plants must each make `decide` return `keep-python`.
  - Write normalization is explicit: archive names, generated keys, sealed
    records and bundle ciphertext become type markers; plaintext YAML/JSON is
    hashed by parsed typed value; other plaintext keeps its content hash. A
    symlink target is normalized only after proving it stays inside the owned
    root. No absolute path or private value enters the record.
  - The step binds the Python oracle and call closure, native adapters, reused
    rust-05 providers, harness sources, candidate bytes and the generic ladder
    fixture. Baseline, verify and measure share source revision, evidence-source
    and fixture hashes; verify and measure also share candidate SHA-256. Both
    noise floors remain `unmeasured`, so the 1.10 ratio applies fail-closed.
  - Production Python, `config/native-routes.txt`, shipped crates and activation
    tables are unchanged. Component parity does not activate backup or sync.
- **Component measurement after all review fixes (2026-11-23, macOS):**
  - Clean source revision `82155d47240295fc0afd6e1c7bd2a480abbd37f6`.
    All three records share evidence-source hash
    `2436e1e3e21aade145bcb37b9e7c309cfd2419de033431429e0361557063ff38`
    and fixture hash
    `6d97d35d117ce9225bb95ac1d92dd2376b02fb25b588a5ea73f94526dcb82ad5`.
    Verify and measure share release-candidate SHA-256
    `25ef7a6b6fb3c8ff32b6dc03668a44b40c61267c617739225964526dcbbb59f2`.
    The earlier `394f7641` and `c1910a6b` verdicts are superseded and do not
    cover these bytes.
  - Baseline: 30 runs. Verify: 13/13 checks with 0 contract, privacy, role,
    authorization, side-effect, missing-write or duplicate-write violations.
    Measurement: 30 unique, uncached pairs in each regime.
  - Cold CPU p95 was 280,341 to 76,755 microseconds; warm was 285,561 to
    80,266. Paired cold tree-RSS maximum was 46,858,240 to 8,552,448 bytes;
    warm was 46,907,392 to 8,568,832. Each ratio is below 1.10. The
    unmeasured noise floors keep the ratio fail-closed.
  - `migration decide --step rust-06` returned `activate` with no reasons.
    Real extra, missing and duplicate native-write controls each returned
    `keep-python` with `verify-check-failed` and `verify-violation`; their
    side-effect, missing-write and duplicate-write counters respectively are
    nonzero. This is the component verdict only. Production backup, sync and
    storage routes remain Python; activation still needs the complete native
    closure, fresh acceptance records and rollback evidence.

### rust-07: Port plugin, machine and account setup

**Hypothesis.** Shared plugins can flag personal values for a second
user and update their command list without deleting an unowned file.
A temporary file that Rust drops after a failed identity check may
otherwise remove a different entry at the same path.

**Measurement.** Run the native plugin metadata tests in
`cargo test --locked -p careerbrew-setup --lib metadata` and the
second-user checks in `cargo test --locked -p careerbrew-cli --test plugin_users`.
Compare with the five Python metadata controls and four second-user cases.

**Success.** Two concurrent writers produce separate, complete files
with mode 0600. No temporary appears in a vault scan. On failure, keep
all previous and foreign contents and close the descriptor. Flag only
the plugin with personal values, preserve both setup errors and limit
discovery to two levels. Retire both Python suites.

**Pivot.** Keep the affected suite after one lost file, leaked value,
changed readiness result, extra repository or missing assertion.

**Anchor.** [POSIX.1-2024 rename](https://pubs.opengroup.org/onlinepubs/9799919799/functions/rename.html)
(2024) describes atomic replacement of a directory entry.

The metadata tests pause two real command-list writes before replacement.
They read each temporary file and verify its mode and contents, then
release both writers. A failed descriptor lookup must leave the path
alone. A later replacement at the same name must survive both failure
and cleanup. The second-user test installs a temporary plugin through
the setup library and runs `machine ready` and `machine new-user`
through the native CLI.

- **Depends on:** `rust-04`, `rust-05`.
- **Boundary:** plugin manifest, machine role and credential adapters.
- **Change:**
  - Port plugin validation, policy merging, corporate readiness, secret and
    OAuth references, and the preflight and self-update ownership checks.
  - Keep symlinks, modes, the managed-config refusal and explicit repair
    confirmation.
  - Tokens stay in local stores. Never put them in fixtures or subprocess logs.
- **Inputs:** `src/careerbrew/plugins.py`, `machine.py`, `msauth.py`,
  `workday/mcp_check.py`, `workday/self_update.py`, `workday/workflow_check.py`;
  the plugin fixtures and the sign-in HTTP fixtures (owner map).
- **Outputs:** native live policy, the third provider of the approval closure.
- **Gate:** 100% of readiness, manifest and repair cases agree; 0 secret
  disclosures, silent repairs or unmanaged configuration writes.

**Local plugin refresh prediction (#287, 2026-12-14)**

- **Hypothesis**: Reusing the checked local installer lets Rust refresh one installed local plugin without Python. At revision `7d2f2cbf99b08dab9946fc46ac1d83f75ff9cf0a`, the handler refuses every installed plugin. All eleven setup actions already have native routes.
- **Measurement**: `heavy-run cargo test --locked -p careerbrew-cli --test step_rust07` compares the native binary and console with Python on synthetic homes, including a changed local source, permission retention, private terms and refusal controls. Use the shared pinned clock, file digests and normalized event times. Run `heavy-run cargo xtask migration verify --step rust-07 --python "$PWD/.venv/bin/python" --out "$PWD/.metrics/verify-287.json"` for the nine setup groups.
- **Success**: 100% output, exit, state and event agreement, 9/9 setup groups and 0 disclosures or writes on refusal.
- **Pivot**: Any mismatch, 1 unsafe write or 1 disclosure keeps that case on Python. A paired CPU or RSS p95 ratio above 1.10 blocks wider activation.
- **Anchor**: [Python refresh contract, 2026](../src/careerbrew/plugins.py#L481-L496) and Kalibera and Jones (2013), [Rigorous Benchmarking in Reasonable Time](https://doi.org/10.1145/2464157.2464160).

- **Component slice (native adapters, no production dispatch):**
  - `crates/setup/` holds manifest validation, strictest policy merge, plugin
    install/refresh/verify/remove, command-source ownership, machine role and
    readiness, OAuth classification and references, MCP preflight, managed
    repair, self-update and workflow checks. `cli.rs` adapts all eleven owned
    handlers: connectors list, init, machine set/show/split-plugin-evidence,
    pair init, and plugin add/list/refresh/remove/verify.
  - The synthetic-only binary is `setup-component`; it is not a shipped crate
    or a production route. It reuses the vault store, key, YAML and pairing
    providers. Plugin copies remain plaintext and encrypted records remain
    sealed. The connection-time GitHub helper is native, discards stderr,
    bounds output and time, and never logs the credential.
  - `tests/oracles/rust07.py` and `synthetic.rs` run nine stateful groups:
    manifest/policy, plugin lifecycle, command ownership, machine readiness,
    OAuth references, MCP preflight, managed repair, update/workflow and all
    CLI handlers. Cases cover symlink refusal and preservation, mode 0600
    metadata and 0640 repair targets, managed-config refusal, explicit `--yes`,
    owner-edit race checks, strictest policy and dependency order. Direct
    controls cover real pyproject version and work-step validation, boolean
    `requires`, exact corporate output cleanup, non-dry evidence moves,
    duplicates, preserved YAML fields and exact CLI success/refusal spacing.
    Further cases purge inbox items under their lock, refuse job-hunt or
    malformed goals from every collection, distinguish verify from cycle
    interpreter rules, reuse vault secret references, install from `~/` and a
    real local Git source, and refresh that source. Repair fixtures use owned
    executable success/failure scripts, not assumed system binary paths.
  - Verify compares typed output and semantic file state after every phase,
    including inode and modification time. Sealed records and generated keys
    become type markers; owned paths, timestamps and the engine-specific
    connection-helper command are normalized. A source fixture's internal Git
    bookkeeping is excluded; installed content and hashes are still compared.
    No credential value or local path enters the record. Real extra, missing and duplicate native-write
    plants must each make `decide` return `keep-python`.
  - The step binds the Python oracle and call closure, native modules, every
    reused vault provider source, harness, candidate bytes, plugin fixtures,
    sign-in fixtures and profile examples. A vault-only edit changes the
    evidence identity and rebuilds the dependent release candidate.
    Both noise floors remain `unmeasured`, so the 1.10 ratio applies
    fail-closed. Production Python, native routes, shipped crates and
    activation tables are unchanged.
- **Slice `rust-07b` (preparation):** pure decisions over supplied facts:
  `plugins.validate_manifest_data`, `merge_policy`, `refresh_order`;
  `machine.readiness_rows`, `cloud_service`, `per_user`, `guard_decision`,
  `suggest_decision`; `msauth.classify_poll`, `classify_refresh`. The old
  names probe, then call them.
- **Slice `rust-07c` (preparation):** `mcp_check.check_rows` decides over
  facts from `check_facts`; `plugins.installed()` re-checks every installed
  manifest with `validate_manifest` and refuses an invalid one (`remove` skips
  the check so the owner can still uninstall it).
- **Native rust-07c checks (#303).** `crates/setup/tests/plugin_lock.rs`
  replaces the last rust-07 setup suite. It checks installed manifests
  and removal in a temporary home. For preflight without repair, injected
  probes supply facts for `check_rows`. The JSON keeps only absent, empty
  or set for each variable. Credential comparison still uses separate
  facts on the repair path.
  **Hypothesis.** Installed manifests
  and MCP rows can be tested without a Python process or a real connection.
  **Measurement.** Run `cargo test --locked -p careerbrew-setup --test plugin_lock`
  and compare the six original cases with `test_rust07c_leftovers.py`.
  **Success.** Reject both invalid manifests, uninstall the damaged plugin,
  load the valid plugin, and reproduce all three MCP results after a JSON
  round trip. Retire one Python file with zero unassigned paths.
  **Pivot.** Keep the file if one case differs or a probe reads the host.
  **Anchor.** [Python 3.12, unittest.mock (2023)](https://docs.python.org/3.12/library/unittest.mock.html).
- **Component oracle baseline before native implementation (2026-11-23, macOS):**
  clean source revision `acd35d36be893766d0653385c2308dec4b12f5c3`; 30 runs;
  CPU p50/p95 260,867/276,440 microseconds and tree-RSS p50/p95
  46,268,416/46,661,632 bytes. Evidence-source hash
  `374c894f3fc6c5f29261b8c48cc81472bda79aeef0531bc7222850afc4929e05`;
  fixture hash `940d3c5822659c7eaef80649a92c7a7582b3d6662f330a5fe12da3b8d1d3c1a2`.
  The baseline covers nine synthetic groups, including all eleven owned CLI
  handlers. This is the pre-native prediction record, not a speed result.
- **Component measurement (2026-11-23, macOS):**
  - Clean source revision `25ca1f273f19561eb5cbce03950d2634fee9e97d`.
    All three records share evidence-source hash
    `1e48227d826d1b01f30ca31688d541b1d4751b9540956c74537da4f1ad78b896`
    and fixture hash
    `940d3c5822659c7eaef80649a92c7a7582b3d6662f330a5fe12da3b8d1d3c1a2`.
    Verify and measure share release-candidate SHA-256
    `dd6830917ab0a532e45070308c89af11c3386ee5c45baba443a250b4ac1e9166`.
  - Baseline: 30 runs. Verify: 9/9 checks with 0 contract, privacy, role,
    authorization, side-effect, missing-write or duplicate-write violations.
    Measurement: 30 unique, uncached pairs in each regime.
  - Cold CPU p95 was 902,112 to 640,713 microseconds; warm was 896,527 to
    641,173. Cold tree-RSS p95 was 47,874,048 to 31,473,664 bytes; warm was
    47,710,208 to 31,490,048. Each ratio is below 1.10. The unmeasured noise
    floors keep the ratio fail-closed.
  - `migration decide --step rust-07` returned `activate` with no reasons.
    Real extra, missing and duplicate native-write controls each returned
    `keep-python` with `verify-check-failed` and `verify-violation`; their
    side-effect, missing-write and duplicate-write counters respectively are
    nonzero. This is the component verdict only. Production plugin, machine,
    account and storage routes remain unchanged; activation still needs the
    complete native closure, fresh acceptance records and rollback evidence.

#### Team selection and release checks (#302)

- **Hypothesis**: Native team selection preserves user overrides and rejects ambiguous or invalid choices. A plugin without a signed release cannot be updated.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust07 route302` against Python at 1c3718c4439ca235220f204453b908fc38e5e3c6 using synthetic plugins, fixed clock, exact stdout, status, file state and normalized events.
- **Success**: 2/2 commands serve the registered cases with 100% agreement and zero unwanted writes. Hosted CPU p95 and peak RSS each at most 1.10 times Python before final activation.
- **Pivot**: Hand back a case with one discrepancy, any signing or policy uncertainty or a ratio above 1.10.
- **Anchor**: Kalibera and Jones (2013), https://doi.org/10.1145/2464157.2464160.

Team selection checks the installed manifests and supported scalar defaults,
then writes only the selected team under the settings lock. Unknown defaults
and custom redaction rules use Python. The native update check rejects unsigned
installs. Python still verifies signatures and installs signed releases.

#### Machine readiness after reads and encryption (#303, #183)

**Hypothesis.** Native readiness distinguishes reader leftovers from
personal content and still verifies an installed plugin after encryption.
**Measurement.** Compare the five Python examples with
`cargo test --locked -p careerbrew-cli --test machine_readiness`.
**Success.** Accept an empty folder and two metadata files. Reject both
a real record and a temporary copy. Remove the empty folder when the role
is set again. Preserve the plugin files, lock hash and leak scan after
encryption. Retire two Python tests.
**Pivot.** Keep the affected suite if one command refuses, a required row
is missing, or any assertion differs.
**Anchor.** [Rust 1.83 directory entries](https://doc.rust-lang.org/1.83.0/std/fs/fn.read_dir.html)
(2024) documents how to examine files in a directory.

`crates/cbcli/tests/machine_readiness.rs` uses a temporary home and a
synthetic Git index. It sets the role through the setup library and
runs the native plugin, encryption, readiness and status commands.
The terms file must stay byte identical. The test also verifies the
installed plugin directly and requires both readiness rows to appear.
A new home with no key must return 64 from native `data encrypt` so
the launcher can forward the request. The test compares the names and
bytes in the home and data folders before and after the refusal.

### rust-08: Port HTTP sources, calendar and mail

- **Depends on:** `rust-04`, `rust-05`, `rust-07`.
- **Boundary:** network adapters and source cursors.
- **Change:**
  - Port bounded HTTP, retries, errors, auth and host validation, cursor
    handling, calendars and recurrence.
  - Replay the recorded synthetic HTTP fixtures. No live accounts.
  - Keep source-local failure isolation and the terms restrictions.
- **Inputs:** `src/careerbrew/connectors.py`, `calendar.py`, `mail.py`; the
  HTTP and calendar fixtures (owner map).
- **Outputs:** native connectors and recurrence.
- **Gate:** 100% of source and recurrence vectors agree; 0 wrong-host
  credentials, duplicate cursor items or cross-source suppression.
- **Component pre-registration (2026-11-23):** source base
  `027f9d80f4884f3758df535a837c033d8dcbc0e0`. Six differential groups cover
  HTTP/auth/host and redirect policy; connector evidence and bounded cursors;
  ICS/Graph calendar recurrence; Graph/JMAP/IMAP mail metadata and
  classification; source-local failures and literal-secret refusal; and the
  owned `connect` CLI handler. The suite replays every registered current
  fixture identity and adds only synthetic cursor, recurrence and refusal
  variants. It never uses a live account.
- **Comparison and normalization:** exact typed JSON stdout and exit status;
  semantic filesystem state and per-phase write counts. Owned paths normalize
  to `<owned>`, sealed records to type markers, and generated credentials never
  enter a report. No byte normalization hides a contract difference.
- **Prediction:** 100% agreement with zero privacy, policy, role,
  source-isolation, side-effect, missing-write or duplicate-write violations.
  Native process-tree CPU p95 and peak RSS stay at or below 1.10 times the
  matching baseline in both cache regimes. Both noise floors start unmeasured,
  so the ratio remains fail-closed. Any disagreement, violation or higher ratio
  keeps Python and requires a newly registered approach. This is component
  parity only: production routes, shipped crates and activation stay unchanged.
- **Component oracle baseline before native implementation (2026-11-23, macOS):**
  clean source revision `f00bc99357183904149c99288ef55418e4a0dd01`; 30 runs;
  CPU p50/p95 276,371/296,157 microseconds and tree-RSS p50/p95
  56,655,872/56,868,864 bytes. Evidence-source hash
  `ce97203f9f8a41ac40ee32676a098ef973ff08cf2ab7c96cf8e16f2499241b60`;
  fixture hash `6c6e83b98ed7ef0a84d82f6477a29704679d0eb44d5758b858a0e3f19d1f4439`.
  This is the pre-native prediction record, not a speed result.
- **Component implementation:** `crates/sources` provides bounded recorded HTTP,
  host and redirect authorization, source evidence and cursor adapters, ICS/Graph
  recurrence, Graph/JMAP/IMAP metadata, source-local failure isolation and the
  `connect` component handler. `sources-component` is synthetic-only. The custom
  verifier compares exact typed output, semantic writes and per-phase write
  transitions; planted extra, missing and duplicate writes must fail. Production
  Python, native routes, shipped crates and activation tables are unchanged.
- **Component measurement (2026-11-23, macOS):**
  - Clean source revision `23992167c93f1218f64a27c1b392833ee7b4fff8`.
    All three records share evidence-source hash
    `58289a84b6bcfded6e9f75829261fd46b1b059b5f8fb9d2c3640f1b6a80c5339`
    and fixture hash
    `6c6e83b98ed7ef0a84d82f6477a29704679d0eb44d5758b858a0e3f19d1f4439`.
    Verify and measure share release-candidate SHA-256
    `b4d1b4a1ba70be850a1d66b2a4554d3cbd275f11ceb90bba6d23d5c429c2771f`.
  - Baseline: 30 runs. Verify: 6/6 checks with zero contract, privacy, role,
    authorization, side-effect, missing-write or duplicate-write violations.
    Measurement: 30 unique, uncached pairs in each regime.
  - Cold CPU p95 was 292,729 to 12,072 microseconds; warm was 294,053 to
    11,926. Cold tree-RSS p95 was 56,934,400 to 9,977,856 bytes; warm was
    56,508,416 to 9,994,240. Each ratio is below 1.10. The unmeasured noise
    floors keep the ratio fail-closed.
  - `migration decide --step rust-08` returned `activate` with no reasons.
    Real extra, missing and duplicate native-write controls each returned
    `keep-python` with `verify-check-failed` and `verify-violation`; their
    side-effect, missing-write and duplicate-write counters respectively are
    nonzero. This is the component verdict only. Production source, calendar,
    mail and storage routes remain unchanged; activation still needs the
    complete native closure, fresh acceptance records and rollback evidence.
- **Review-correction pre-registration:** restrictive `allowed_hosts` controls
  cover connector, calendar, mail and `connect` calls; moved and cancelled
  RECURRENCE-ID controls cross the 2026-11-01 DST boundary; mail near-misses
  include `assessments` and `offering`. These controls fail the original
  candidate. Success keeps every prior vector and adds zero differential or
  privacy violations. Any host-policy bypass, duplicate master/exception,
  classification drift or resource ratio above 1.10 rejects the correction.
  Fresh baseline, verify, measure and decide records are required after the
  source change. Production activation remains unchanged.
- **Review-correction acceptance (2026-11-23, macOS):** clean source revision
  `a51632d96f3e570d783ec787bee4973fda67d93d`; evidence-source hash
  `4053bb14602326c5300fd7524639017f021d47d7ac4ae3e668a3ed7e7eb7435d`;
  fixture hash
  `6c6e83b98ed7ef0a84d82f6477a29704679d0eb44d5758b858a0e3f19d1f4439`;
  release-candidate SHA-256
  `c21fb93ac40451bb17367d3ab4f25dcb7149ca8e586a79209ee7a8e4162d6c05`.
  Verify passes 6/6 with zero violations. Cold CPU p95 is 319,796 to 15,015
  microseconds; warm is 351,931 to 16,159. Cold tree-RSS p95 is 58,458,112 to
  11,304,960 bytes; warm is 58,425,344 to 11,485,184. All 30 pairs per regime
  meet the 1.10 limit and `decide` returns component-only `activate`. Fresh
  extra, missing and duplicate write controls return `keep-python` with their
  respective counters nonzero. No route or activation state changes.

### rust-09: Port projects, priorities and promises

- **Depends on:** `rust-05`, `rust-07`.
- **Boundary:** project records and atomic project mutations.
- **Change:**
  - Port the project lifecycle, configured ticket identity, readiness gates,
    priority estimates and promise closure.
  - Keep finite-number checks, idempotent IDs, owner-edited closures and lock scope.
- **Inputs:** `src/careerbrew/work/projects.py`, `priorities.py`,
  `project_priority.py`, `promises.py`, `focus.py`, `team.py`.
- **Outputs:** native project writers under the project-file lock.
- **Gate:** 100% of project, gate and promise contracts agree; 0 duplicate
  promises, lost owner edits, or false ticket matches on `UTF-8` or `ISO-8601`.
- **Component pre-registration (2026-11-23):** source revision
  `6c40ef57b8a0d84c3f3ccc4f6a86f180314b224e`; Python oracle
  `tests/oracles/rust09.py`; native assertion `xtask/tests/component_parity.rs`;
  fixtures `tests/fixtures/projects/cutline.json` and `team-goals.csv`. The six
  cases are `project-lifecycle`, `readiness-gates`, `priorities-tickets`,
  `promise-lifecycle`, `lock-and-team` and `cli-handlers`. They cover the four
  assigned CLI handlers and the assertions of `test_issue_230.py` and
  `test_issue_429.py` (retired; see "Small test twins" under rust-27). The
  clock is fixed at `2026-11-02T09:00:00+00:00`.
  Reports use typed JSON; random incarnation IDs are compared only by shape
  and stability. Differential writes use semantic YAML values, invocation-owned
  paths and sealed-record markers, not ciphertext bytes. Baseline B is 30 fresh
  Python runs. Verify requires all six cases with zero privacy, side-effect,
  missing-write or duplicate-write violations. Measure requires 30 unique
  interleaved pairs in each cold and warm regime. CPU-time p95 and process-tree
  peak RSS must each be at most 1.10 x the paired oracle in each regime; any
  contract mismatch, duplicate promise, lost owner edit, false standard ticket
  or resource excess keeps Python. This is component parity only: production
  dispatch, shipped crates and activation state do not change.
- **Component acceptance (2026-11-23, macOS):** clean source revision
  `c2162b4d6b61363e574e9e5830eaa95e2712dc48`; evidence-source hash
  `d48421f10328f1d1f9b1b4f509d40b0bd879e71262df8227159e953da1030c51`;
  fixture hash
  `eadc98973473f7d9562f3e748c53abf34a9f6bc4698efc05d54b381f3db5ae8f`;
  release-candidate SHA-256
  `5c904021c407bf20b8691759eb2a1daf2bf20a1ed75417985a94d8a7d24a327d`.
  Baseline: 30 runs. Verify: 6/6 checks with zero contract, privacy,
  side-effect, missing-write or duplicate-write violations. Measurement: 30
  unique, uncached pairs in each regime. Cold CPU p95 was 329,757 to 48,909
  microseconds; warm was 316,996 to 47,573. Cold tree-RSS p95 was 51,265,536
  to 11,960,320 bytes; warm was 50,987,008 to 11,960,320. Each ratio is below
  1.10; the unmeasured noise floors apply that ratio without relaxation.
  `migration decide --step rust-09` returned component-only `activate` with no
  reasons. Fresh extra, missing and duplicate native-write controls each
  returned `keep-python` with `verify-check-failed` and `verify-violation`;
  their respective violation counters are nonzero. Production routes, shipped
  crates and activation remain unchanged; activation needs the complete native
  closure, fresh acceptance records and rollback evidence.
- **Review-correction pre-registration (2026-11-23):** source revision
  `7763c8cc50003e8558675b041c5de98482cd4012` adds direct controls for reused
  vault/setup evidence sources, Python ties-even rounding (`1.125` to `1.12`,
  negative and near ties), missing/invalid/repeated project identity repair,
  real daily-result first-match counts, and measured-impact normalization,
  evidence merging, note creation, encryption, modes and locks. Success keeps
  every prior contract, passes all six cases with zero violations and rejects
  every planted write. Fresh baseline, verify, 30-pair cold/warm measure and
  decide records are required after the source change; CPU p95 and tree RSS
  stay at or below 1.10 times their paired oracle. Any mismatch, lost control
  or resource excess keeps Python. Production activation remains unchanged.
- **Review-correction acceptance (2026-11-23, macOS):** clean source revision
  `dbaf46888935dcb84d5807a5c6c852cd3b0a7cab`; evidence-source hash
  `d3394204d04a81a57760e48317a0ef9dce934af2a25715b8183652842494cba0`;
  fixture hash
  `eadc98973473f7d9562f3e748c53abf34a9f6bc4698efc05d54b381f3db5ae8f`;
  release-candidate SHA-256
  `10a36eb286ecb8fb5e6125088026684a77f95aa7dad87042df24eb0aefa83655`.
  Baseline: 30 runs. Verify: 6/6 with zero violations, including every new
  direct control. Cold CPU p95 was 396,001 to 62,066 microseconds; warm was
  391,579 to 61,530. Cold tree-RSS p95 was 56,426,496 to 12,124,160 bytes;
  warm was 56,393,728 to 12,238,848. Thirty unique uncached pairs ran in each
  regime and each ratio is below 1.10. `decide` returned component-only
  `activate`; fresh extra, missing and duplicate write controls returned
  `keep-python` with their violation counters nonzero. Production routes,
  shipped crates and activation remain unchanged.
- **Second review-correction pre-registration (2026-11-23):** source revision
  `bef47bc5c222df48cbd87d76a633e9a496776d3d` adds a non-string 32-digit YAML
  identity control and evidence read/decrypt/parse failure controls. The identity
  must be a string of 32 lowercase hexadecimal characters. An evidence failure
  falls back to empty URLs while daily results still count by title and ID;
  result reads, writes and privacy checks remain strict. Success keeps all six
  cases and prior controls with zero violations, every planted write failing,
  and fresh 30-pair CPU/RSS ratios at most 1.10. Any disagreement or unexpected
  swallowed result error keeps Python. Production activation remains unchanged.
- **Second review-correction acceptance (2026-11-23, macOS):** clean source
  revision `6dd8c3eb64a386959ac851ee2805e185f40bacbe`; evidence-source hash
  `3c4fb8786c7cb865c8648aa3390017d30e50877eb16c77cfde40bcc1f79e2add`;
  fixture hash
  `eadc98973473f7d9562f3e748c53abf34a9f6bc4698efc05d54b381f3db5ae8f`;
  release-candidate SHA-256
  `e32dcd027fa0f264f7594b098db539e6010472955eb128c9d53df013d3956cbe`.
  Baseline: 30 runs. Verify: 6/6 with zero violations. The numeric identity is
  refused and every evidence read/decrypt/parse control retains the same daily
  counts and final writes, including the ID-only API result. Cold CPU p95 was
  444,504 to 89,940 microseconds; warm was 444,897 to 82,749. Cold tree-RSS p95
  was 60,309,504 to 12,812,288 bytes; warm was 60,506,112 to 12,337,152. Thirty unique uncached pairs ran
  in each regime and each ratio is below 1.10. `decide` returned component-only
  `activate`; all fresh planted-write controls returned `keep-python`.
  Production routes, shipped crates and activation remain unchanged.
- **External-rewrite and local-time acceptance (2026-11-23, macOS):** clean source
  `3f7b06d59b2773e70c528b7ee8575879dfaeff8f`; evidence-source hash
  `48d151216f14ecc89d2c355946d947908228b36cd53e0f04d450187ee2cae480`;
  fixture hash
  `6078f7e2b225285d1c80e90d19fe1aae91235ed89c7d9803da559dc54d6bcd42`;
  release-candidate SHA-256
  `54469e9ee2dd2361f4646bd59c98d098bbfd133f9e53f14815f4baf2a21b659d`.
  The standalone control uses a real external file and distinct synthetic data
  root, pins and restores its environment, preserves mode `0600`, and carries
  an owner append. Local-time controls resolve the configured or system zone,
  including an unset `TZ`, an unpinned clock, near-midnight notes and malformed
  Unicode without a panic. Baseline: 30 runs. Verify: 6/6 with zero violations.
  Cold CPU p95 was 445,732 to 326,920 microseconds; warm was 428,280 to 305,156.
  Paired cold tree-RSS maximum was 53,542,912 to 14,909,440 bytes; warm was
  53,428,224 to 14,696,448. Thirty unique uncached pairs ran in each regime and
  both ratios are below 1.10. The clean rerun returned component-only
  `activate` with no reasons. Production routes, shipped crates and activation
  remain unchanged.
- **Seventh-case registration correction (2026-11-23):** `local-time` is now in
  the native `synthetic::CASES`, `xtask/src/rust11.rs` `CASE_IDS` and the direct
  Python component test's expected set. The earlier 6/6 verify record did not
  cover local-time behavior. Acceptance now requires a clean 7/7 differential
  report with zero violations and a fresh 30-pair resource chain. A direct
  differential isolated the first 7/7 failure to section-header dates:
  Python returns an aware pinned timestamp unchanged, so native `local_now`
  now retains that offset; only naive pinned values receive the local zone.
  The semantic write comparison normalizes only the named unpinned fixture
  row's real-clock timestamp (`local:3` / `PROJ-1 unpinned`); its output and all
  other timestamps remain strict.
- **Seven-case acceptance (2026-11-23, macOS):** clean source
  `61aacad55b4f6da3df4f70ee2ff2220da255fa1b`; evidence-source hash
  `1c5b3cc04c405a11f41bbe9b7ac1c1f74e4b0510ae737348f504f6b62b4cd6bb`;
  fixture hash
  `6078f7e2b225285d1c80e90d19fe1aae91235ed89c7d9803da559dc54d6bcd42`;
  release-candidate SHA-256
  `9a926643a42fcc17f4215345ca8331653b4720275a2095c69a87cf1201532309`.
  Baseline: 30 runs. Verify: 7/7 with zero violations, including `local-time`.
  Cold CPU p95 was 407,528 to 296,053 microseconds; warm was 406,301 to 290,063.
  Paired cold tree-RSS maximum was 53,411,840 to 14,336,000 bytes; warm was
  53,510,144 to 14,008,320. Thirty unique uncached pairs ran in each regime and
  both ratios are below 1.10. `decide` returned component-only `activate` with
  no reasons. Production routes, shipped crates and activation remain unchanged.

#### Project lock checks (#1528, #303)

- **Hypothesis** — The project writers and CSV importer use the same lock. Each writer sees the edit that the last holder saved.
- **Measurement** — Run `cargo test --locked -p careerbrew-memory --test component` in hosted `native`. Inspect the two project records after competing writes and after import.
- **Success** — Both updates and both source statuses survive. A nested write finishes. One waiting import keeps the edited title and adds one project. Retire one Python file.
- **Pivot** — Keep the Python suite if a writer finishes under another process's lock, times out, loses one field or duplicates an update.
- **Anchor** — [Project import transaction](../src/careerbrew/work/project_import.py) at `011bda764` (2026).

The [native import test](../crates/memory/tests/component.rs) starts two
project writers and one CSV import while the parent holds the project lock.
The parent edits a title before it releases the lock. The test then reads
the encrypted records and checks the title, updates, source statuses and
imported project. These checks cover nested writes and lock acquisition
in the Rust library. [US-77](../tests/e2e/us-77-project-watch.sh) also runs
two updates, two source checks and a local import through the shipped CLI.
The CLI can still delegate to Python if the write plan changes under lock.
All five edits must survive, whichever process acquires the lock first.

### rust-10: Port sessions, claims, agents and reply drafts

- **Depends on:** `rust-09`.
- **Boundary:** session ownership and per-target write transactions.
- **Change:**
  - Port scope and claim checks, the activity lifecycle, expiry, and the draft
    clear, save and read-back locks.
  - Include the full-scope delivery checks and every fix that lands while this
    plan runs.
  - Keep the origin-session requirement and the newest-thread-state checks.
- **Inputs:** `src/careerbrew/work/sessions.py`, `agents.py`, `drafts.py`.
- **Outputs:** native sessions, claims and the safe draft save.
- **Gate:** 100% of session and draft cases agree; 0 cross-session writes,
  stale claims or conflicting target saves in 1,000 interleaved operations.
- **Component pre-registration (2026-11-23):** source revision
  `bd890013004e533d2c3b769a117b96ca3fec8f5e`; Python oracle
  `tests/oracles/rust10.py`; native assertion `xtask/tests/component_parity.rs`.
  The six cases are `session-lifecycle`, `claims-and-drafts`, `agent-activity`,
  `reply-fit`, `prior-selection` and `cli-handlers`. They cover scope/claim checks,
  full-scope delivery instructions, activity restart/quiet/expiry, clear-save-
  read-back locks, origin-session identity, newest-thread state, and the six
  assigned CLI handlers. The clock and every home are invocation-owned and
  synthetic. Reports use typed JSON; random record IDs are compared by shape,
  uniqueness and stability. Differential writes use semantic JSON/JSONL values,
  owned paths and sealed-record markers, not ciphertext bytes. The final review
  correction uses 1,000 real claim/draft transactions with native lock controls.
  Baseline B is 30 fresh Python runs. Verify requires all six cases with zero
  privacy, side-effect, missing-write or duplicate-write violations. Measure
  requires 30 unique interleaved pairs in each cold and warm regime. CPU-time
  p95 and process-tree peak RSS must each be at most 1.10 x the paired oracle in
  each regime; any contract mismatch, cross-session write, stale claim,
  conflicting target save or resource excess keeps Python. This is component
  parity only: production dispatch, shipped crates and activation do not change.
- **Component oracle baseline before native implementation (2026-11-23, macOS):**
  clean source revision `1570ead209ecb4f6f8e1aa44fe23e96f5e26ab96`; 30 runs;
  CPU p50/p95 738,892/764,237 microseconds and tree-RSS p50/p95
  60,456,960/61,063,168 bytes. Evidence-source hash
  `ddcc848972979ac44fecb2d4e867ac30ad8e66276fe479c4688d69ba3dbdd429`;
  fixture hash `7d57e9b013641666e53d3a910d072222add8ec7041bade0ed0eee56dc67e797a`.
  This is the pre-native prediction record, not a speed result.
- **Component implementation:** `crates/sessions` provides session and claim
  transactions, loop/handoff lifecycle, activity restart/quiet/expiry, prior-day
  origin selection, newest-thread reply decisions, per-target draft locks and the
  six assigned component CLI adapters. `sessions-component` is synthetic-only.
  The custom verifier compares exact typed output, semantic writes and per-phase
  write transitions; planted extra, missing and duplicate writes must fail.
  Production Python, native routes, shipped crates and activation are unchanged.
- **Component acceptance (2026-11-23, macOS):** clean source revision
  `07f4e18a903dacda40cb6974f9e8c86d0d6f6d1c`; evidence-source hash
  `acda0222ee11b40e2c3a35b387d08935f3d06a3c38bc9d8467bdd74ab187243d`;
  fixture hash `5a22d252c0cd1fd4e2235907960fa9b7570ea1dd348af41f9bcb9ec715cf4895`;
  release-candidate SHA-256
  `946bb97799bf1ce325986758414b88926f91401ef99d7442a68ecc5692292531`.
  Baseline: 30 runs. Verify: 6/6 checks with zero contract, privacy,
  side-effect, missing-write or duplicate-write violations. Measurement: 30
  unique, uncached pairs in each regime. Cold CPU p95 was 735,739 to 156,838
  microseconds; warm was 736,824 to 156,492. Cold tree-RSS p95 was 60,555,264
  to 11,550,720 bytes; warm was 60,702,720 to 11,550,720. Each ratio is below
  1.10; the unmeasured noise floors apply that ratio without relaxation.
  `migration decide --step rust-10` returned component-only `activate` with no
  reasons. Fresh extra, missing and duplicate native-write controls each
  returned `keep-python` with `verify-check-failed` and `verify-violation`;
  their respective violation counters are nonzero. The native hosted test also
  executes 1,000 locked draft operations. Production routes, shipped crates and
  activation remain unchanged; activation needs the complete native closure,
  fresh acceptance records and rollback evidence. Integrated main and this
  review correction make the `07f4e18a` measurement historical, not valid for
  the final candidate.
- **Review-correction pre-registration (2026-11-23):** source revision
  `1026e1253491e3a5b2412e71266374274fb8085f` replaces the standalone claim map
  and sessionless draft writes with 1,000 real alternating take, contested-save,
  holder-save and release transactions. Two live origin sessions contend on each
  operation cycle; observed contentions must total 250, while cross-session
  writes, stale claims and conflicting target saves remain zero. A forced-write
  negative control must make the relevant counters nonzero. The duplicate plant
  moves to a separately observed write of an existing expected draft path: its
  semantic map and side-effect count stay unchanged, and its actual duplicate
  count is nonzero. Success retains all six ordinary cases and requires fresh
  integrated baseline, verify, 30-pair cold/warm measure and decide records at
  the same source, with CPU/RSS p95 at most 1.10 times the paired oracle. Any
  missing contention, counter violation, extra-path rejection or resource excess
  keeps Python. Production activation remains unchanged.
- **Review-correction acceptance (2026-11-23, macOS):** clean measured source
  `45b03e87ec2df31e1e4915acb0a72cb9bd25fbf4`; evidence-source hash
  `efafe802b692394c5648a95f1ea7a5d922403b630aa6c7698e2c5dc8b727f832`;
  fixture hash `5a22d252c0cd1fd4e2235907960fa9b7570ea1dd348af41f9bcb9ec715cf4895`;
  release-candidate SHA-256
  `b95dc95a60db6cf03e289b3ca4a2603661e5ec427e32e5cac4a7eb48d3f4a817`.
  Verify passes 6/6 with zero violations. The real transaction workload records
  1,000 operations, 250 contentions and 250 holder saves, with zero cross-session
  writes, stale claims or conflicting saves; its forced-write control makes the
  cross-session and conflict counters nonzero. The expected-path duplicate
  control records duplicate count 2 with zero contract, side-effect, missing-write
  or privacy violations. Baseline: 30 runs. Measurement: 30 unique, uncached
  pairs in each regime. Cold CPU p95 was 2,906,440 to 1,242,809 microseconds;
  warm was 2,780,748 to 1,260,299. Cold tree-RSS p95 was 63,094,784 to
  11,894,784 bytes; warm was 62,980,096 to 11,927,552. Each ratio is below 1.10.
  `decide` returned component-only `activate` with no reasons. Fresh extra,
  missing and duplicate controls each returned `keep-python` with
  `verify-check-failed` and `verify-violation`. Production routes, shipped crates
  and activation remain unchanged.
- **Hosted-review fixture acceptance (2026-11-23, macOS):** clean measured source
  `167a283f2968736f624afbd2c1f7ebcafd733a12`; evidence-source hash
  `8ac6130001aa8bee78290993fc9d7527c7f61a22677e408f940976e2566fd402`;
  fixture hash `5a22d252c0cd1fd4e2235907960fa9b7570ea1dd348af41f9bcb9ec715cf4895`;
  release-candidate SHA-256
  `cdbd0fceb92c34d1ef65fef9c31958d64552f2c83a5ae12f8d64cd76d5af92b9`.
  Both engines select the `pr-8` run by identity and report it quiet. Verify passes
  6/6 with zero violations. Baseline: 30 runs. Measurement: 30 unique, uncached
  pairs in each regime. Cold CPU p95 was 2,819,397 to 1,232,401 microseconds;
  warm was 2,854,529 to 1,235,597. Cold tree-RSS p95 was 63,160,320 to
  12,173,312 bytes; warm was 63,160,320 to 12,206,080. Each ratio is below 1.10.
  `decide` returned component-only `activate`; fresh extra, missing and duplicate
  controls returned `keep-python`. The crate table marks `careerbrew-sessions`
  `none: component parity only`; routes, shipped crates and activation are unchanged.
#### Prior-session calendar and input checks (#303)

- **Hypothesis** — Using the Python calendar range keeps invalid dates out of prior-day candidates. The typed selector and native tests can preserve the original 30 cases.
- **Measurement** — Compare the Python selection suite with `cargo test --locked -p careerbrew-sessions --lib prior_selection` and the selector's compile-fail examples.
- **Success** — Require all 22 classification cases, six malformed inputs, repeat and reversal checks, and both 10,001-entry refusals. Accept valid dates next to each limit. Return no input text, change no input and retire one Python suite.
- **Pivot** — Keep the suite on any changed answer, accepted invalid date, leaked canary or lost assertion.
- **Anchor** — [Python 3.13 date limits](https://docs.python.org/3.13/library/datetime.html#datetime.date.min) (2024).

The Rust type checker rejects a datetime, tuples in place of slices and a missing project ID before execution.
The compile-fail examples cover these four cases.
The first two error labels in the component fixture stand for type errors.
Runtime refusals keep the same content-free error for date and size limits and malformed IDs.
The xtask source check rejects direct file access and output in the selector.
The live rust-10 comparison still imports the Python reference.

#### Project session reuse (#1524, #303)

- **Hypothesis** — The native session component can distinguish a repeat open, a competing ID and an ID already in use on another project.
- **Measurement** — Run `cargo test --locked -p careerbrew-workday --test component` on hosted Linux. Compare exit codes, messages and the stored session list.
- **Success** — The first open and repeat both return 0 and leave one session. Both conflicts return 2. The cross-project refusal names zero other projects. Remove one Python file.
- **Pivot** — Keep the Python test if a status, message or record differs, or if the refusal reveals a project.
- **Anchor** — The [project session implementation](../src/careerbrew/work/sessions.py) at `49a1ad70b` (2026).

The new component check calls `work_session::open_cli` against an encrypted
temporary home. It reads the session list after reuse and again after the
two refusals. The command router still forwards opens for known projects
to Python. The [US-107 CLI story](../tests/e2e/us-107-project-sessions.sh)
checks that path before the session cap is reached. On hosted `e2e`, the
second project must get exit 2, the ownership refusal and a suggestion to
list sessions. The output must contain zero mentions of the first project.
Keep the Python coverage if any of those conditions fails.

### rust-11: Port project imports, exact source links and memory sync

- **Depends on:** `rust-08`, `rust-09`.
- **Boundary:** source identity and owner-managed memory files.
- **Change:**
  - Port the exact URL and repository identity rules, imported project mapping,
    and digest-based memory sync.
  - Keep file modes and concurrent owner appends. Never widen an item URL to
    repository scope.
- **Inputs:** `src/careerbrew/work/research.py`, `project_import.py`, `memory_sync.py`.
- **Outputs:** native imports and memory sync.
- **Gate:** 100% of identity and sync fixtures agree; 0 wrong-project matches,
  lost appends or changed file modes.
- **Component pre-registration (2026-11-23):** source revision
  `4782c2f5dc870e803f9c1b32d8c399af92f8e1ff`; six fixed synthetic cases cover
  source identity, project imports, memory input, memory output, removal and
  research/CLI handlers. Exact typed results and semantic write maps are
  compared per phase; only owned paths, generated keys, random incarnation ids
  and sealed-record bytes are normalized. Thirty fresh Python runs establish
  baseline B. Verify requires all six cases with zero contract, privacy,
  side-effect, missing-write or duplicate-write violations. Measure requires
  30 unique interleaved pairs in each cold and warm regime. CPU-time p95 and
  process-tree peak RSS must each be at most 1.10 x the paired oracle in each
  regime; unmeasured noise floors use that ratio without relaxation. Any
  mismatch, wrong-project match, lost append, changed file mode, privacy or
  write violation, or resource excess keeps Python. This is component parity
  only: production dispatch, shipped crates and activation do not change.
- **Component oracle baseline before native implementation (2026-11-23, macOS):**
  source revision `4782c2f5dc870e803f9c1b32d8c399af92f8e1ff`; 30 runs;
  CPU p50/p95 659,087/719,078 microseconds and tree-RSS p50/p95
  75,661,312/76,546,048 bytes. Evidence-source hash
  `ca13daf196ac5017950b00bf5fbad0603a94bbabe670e3661a6d2c4838d13311`;
  fixture hash `eadc98973473f7d9562f3e748c53abf34a9f6bc4698efc05d54b381f3db5ae8f`.
  This is the pre-native prediction record, not a speed result.
- **Component implementation:** `crates/memory` provides exact item/repository
  identity, all-or-nothing CSV/JSON/Sheets imports, digest-based bidirectional
  memory sync, owner-append-preserving removal, and import/absorb/check-since/
  sync component CLI adapters. `memory-component` is synthetic-only. The custom
  verifier compares exact typed output, semantic writes and per-phase write
  transitions; planted extra, missing and duplicate writes must fail.
  Production Python, native routes, shipped crates and activation are unchanged.
- **Component acceptance (2026-11-23, macOS):** clean source revision
  `e9124bdb17c519beff534dd18675460ae152707e`; evidence-source hash
  `7ac2be7b8db1e42686c70c31e87f0fd8c822263edd6742e431a1550e1bc60328`;
  fixture hash `eadc98973473f7d9562f3e748c53abf34a9f6bc4698efc05d54b381f3db5ae8f`;
  release-candidate SHA-256
  `f2279115380af1974d4b23ed8316201ac037178b9b886f1de3f5813b2efe8a4b`.
  Baseline: 30 runs. Verify: 6/6 checks with zero contract, privacy,
  side-effect, missing-write or duplicate-write violations. Measurement: 30
  unique, uncached pairs in each regime. Cold CPU p95 was 375,988 to 187,147
  microseconds; warm was 350,239 to 188,572. Cold tree-RSS p95 was 56,754,176
  to 12,419,072 bytes; warm was 51,347,456 to 12,419,072. Each ratio is below
  1.10; the unmeasured noise floors apply that ratio without relaxation.
  `migration decide --step rust-11` returned component-only `activate` with no
  reasons. Fresh extra, missing and duplicate native-write controls each
  returned `keep-python` with `verify-check-failed` and `verify-violation`;
  their respective violation counters are nonzero. Production routes, shipped
  crates and activation remain unchanged; activation needs the complete native
  closure, fresh acceptance records and rollback evidence. The later time/alias
  correction makes the `e9124bdb` measurement historical, not valid for the
  final candidate.
- **Review-correction acceptance (2026-11-23, macOS):** clean measured source
  `1779d5ece017b793818c8bfffc3badb33759cee8`; evidence-source hash
  `5675d3b6bd28388939eae4fd446e2e8dfcda5b2e0379ad52ff64b0ddded3e524`;
  fixture hash `eadc98973473f7d9562f3e748c53abf34a9f6bc4698efc05d54b381f3db5ae8f`;
  release-candidate SHA-256
  `854641a8ae16599a6a474458445794f2c675b61fb85bbcd1db4bbdeb370d74d0`.
  Naive and second-resolution timestamps, Slack aliases and owner-text removal
  now match Python. Verify passes 6/6 with zero violations. Baseline: 30 runs.
  Measurement: 30 unique, uncached pairs in each regime. Cold CPU p95 was
  394,546 to 206,022 microseconds; warm was 403,479 to 210,327. Cold tree-RSS
  p95 was 51,773,440 to 13,402,112 bytes; warm was 51,789,824 to 13,271,040.
  Each ratio is below 1.10. `decide` returned component-only `activate`; fresh
  extra, missing and duplicate controls returned `keep-python`. Production
  routes, shipped crates and activation remain unchanged.
- **Hosted-lint correction acceptance (2026-11-24, macOS):** clean measured
  source `aa969d15639a8913959e8535270c9329c1b1aea7`; evidence-source hash
  `f1baeeb0836f7dfc56224f679e69ebfa05864af22249c2264a71c35b470a0583`;
  fixture hash `eadc98973473f7d9562f3e748c53abf34a9f6bc4698efc05d54b381f3db5ae8f`;
  release-candidate SHA-256
  `063663b919de19be1419de29203262130c9b36fa7bb631ebf467e43355f7ee56`.
  The eight hosted Clippy repairs change no behavior. Baseline: 30 runs. Verify
  passes 6/6 with zero violations. Measurement: 30 unique, uncached pairs in
  each regime. Cold CPU p95 was 387,176 to 206,597 microseconds; warm was
  369,880 to 211,143. Cold tree-RSS p95 was 51,920,896 to 13,025,280 bytes;
  warm was 51,707,904 to 13,500,416. Each ratio is below 1.10. `decide`
  returned component-only `activate`; fresh extra, missing and duplicate
  controls returned `keep-python`. Production routes, shipped crates and
  activation remain unchanged.
- **Second-review acceptance (2026-11-24, macOS):** clean measured source
  `d7f00d7e900077d707b99435a1f2c68f569ffc18`; evidence-source hash
  `02e5953d03a4aca4f40be3492defa97fedced26a1bb869f280d3ff1d3847ac2d`;
  fixture hash `6078f7e2b225285d1c80e90d19fe1aae91235ed89c7d9803da559dc54d6bcd42`;
  release-candidate SHA-256
  `08bd6ff334d4fb15c4590b3a65a7c68cf51809a712d1b0e67efb3989e6be8777`.
  Direct controls prove Python `ensure_ascii` digest continuity, Unicode item
  digits, malformed-Unicode timestamp refusal, remote UTF-8 BOM removal,
  local-date and mixed-offset instant ordering, canonical source aliases, and
  semantic readback of the final encrypted import. Baseline: 30 runs. Verify
  passes 6/6 with zero violations. Measurement: 30 unique, uncached pairs in
  each regime. Cold CPU p95 was 374,226 to 267,614 microseconds; warm was
  370,083 to 268,258. The acceptance memory statistic is tree-RSS p95, not the
  maximum: cold p95 was 52,756,480 to 13,828,096 bytes and warm p95 was
  52,690,944 to 13,844,480. The actual paired maxima were 53,493,760 to
  14,909,440 bytes cold and 53,510,144 to 14,778,368 bytes warm. Each p95 ratio
  is below 1.10. `decide`
  returned component-only `activate`; fresh extra, missing and duplicate
  controls returned `keep-python`. Production routes, shipped crates and
  activation remain unchanged.

### rust-12: Port project learning, replay, tours and explainers

- **Depends on:** `rust-09`, `rust-11`.
- **Boundary:** learning records and generated project artifacts.
- **Change:**
  - Port project learning, the replay and tour caches, the explanation
    contracts and PRD validation.
  - Keep prompts and reference material declarative, and source hashes stable.
  - Keep replay and local project material private.
- **Inputs:** `src/careerbrew/learn/`, `work/explain.py`, `work/prd.py`.
- **Outputs:** native learning and explainer builders.
- **Gate:** 100% of deterministic learning, replay and PRD contracts agree;
  0 new data exits; 0 repeated computation for unchanged inputs.
- **Component pre-registration (2026-11-24):** Python oracle
  `tests/oracles/rust12.py`; native assertion
  `xtask/tests/component_parity.rs`. Six fixed synthetic cases cover source
  staging, concept validation, learning/scheduling, replay, tours and
  explainer/PRD CLI handlers. Exact typed results and semantic write maps are
  compared per phase. Only owned paths, generated keys, sealed-record bytes,
  replay Git internals and FSRS's random due-interval/memory representation are
  normalized; learning choices, mastery, retests, review counts, privacy and
  every other output remain strict. Unchanged staged inputs must not rewrite
  their stored content. Thirty fresh Python runs establish baseline B. Verify
  requires all six cases with zero contract, privacy, side-effect,
  missing-write or duplicate-write violations. Measure requires 30 unique
  interleaved pairs in each cold and warm regime. CPU-time p95 and process-tree
  peak RSS must each be at most 1.10 x the paired oracle in each regime;
  unmeasured noise floors use that ratio without relaxation. Any mismatch, new
  data exit, repeated unchanged-input write or resource excess keeps Python.
  This is component parity only: production dispatch, shipped crates and
  activation do not change.
- **Component oracle baseline before native implementation (2026-11-24, macOS):**
  clean source revision `008993072bc861d80b59b44b5eb484723516228e`; 30 runs;
  CPU p50/p95 6,983,766/7,132,482 microseconds and tree-RSS p50/p95
  71,647,232/72,089,600 bytes. Evidence-source hash
  `e3a206c8a6260e72288a7ef69427f42ed8d4658661c5e792b94281dd0188c040`;
  fixture hash `438cab9a16bcebdf143a1d49f3e5424c60e42ab1ac3c7340967ad9de03c1c7bc`.
  This is the pre-native prediction record, not a speed result.
- **Component implementation:** `crates/learn` provides source staging and
  citation checks, mastery/retests and project-scoped FSRS decks, isolated PR
  replay, fading tours, explainer/PRD validators and scaffolds, and component
  CLI adapters. Learning identities use Python-compatible full Unicode case
  folding, and retention excludes reviews of removed concepts.
  `learn-component` is synthetic-only. The custom verifier
  compares exact typed output, semantic writes and per-phase write transitions;
  planted extra, missing and duplicate writes must fail. Production Python,
  native routes, shipped crates and activation are unchanged.
- **Component acceptance (2026-11-24, macOS):** clean measured source
  `837a5907eb50a0840ffd8eb89b2898af55a447ad`; evidence-source hash
  `a38416cdb3bf0ffe515d187ac9e5c741634e4fef096df889bfccbf2ea5dd17b4`;
  fixture hash `438cab9a16bcebdf143a1d49f3e5424c60e42ab1ac3c7340967ad9de03c1c7bc`;
  release-candidate SHA-256
  `6229f42410f377a9ff26f70b3c1115ad7f4ae7a5cfe87db66952ed260649e36a`.
  Baseline: 30 runs; CPU p50/p95 5,185,416/5,254,055 microseconds and tree-RSS
  p50/p95 67,223,552/67,829,760 bytes. Verify passes 6/6 with zero contract,
  privacy, side-effect, missing-write or duplicate-write violations. Measurement:
  30 unique, uncached pairs in each regime. Cold CPU p95 was 9,225,618 to
  3,944,666 microseconds; warm was 5,033,498 to 3,846,202. Cold tree-RSS p95
  was 67,551,232 to 31,604,736 bytes; warm was 67,584,000 to 31,621,120. Each
  ratio is below 1.10; the unmeasured noise floors apply that ratio without
  relaxation. `migration decide --step rust-12` returned component-only
  `activate` with no reasons. Fresh extra, missing and duplicate native-write
  controls each returned `keep-python` with `verify-check-failed` and
  `verify-violation`. Production routes, shipped crates and activation remain
  unchanged; activation needs the complete native closure, fresh acceptance
  records and rollback evidence.
- **Review-correction acceptance (2026-11-24, macOS):** clean measured source
  `bc4f403f69caf5afe992f6d30c09d2f40af8e7f1`; evidence-source hash
  `50c2e3fb2dbc31f0482c80eafe9771f85113d1a9f0d7dc6f4904223d5b8cb58e`;
  fixture hash `438cab9a16bcebdf143a1d49f3e5424c60e42ab1ac3c7340967ad9de03c1c7bc`;
  release-candidate SHA-256
  `56cb50ca89154556931ec9e6cc088cd6ecc2e4b5c0d5e2277ed127330004d1e0`.
  ICU4X full case folding matches Python for `U+A7D0` and `Straße`; short-mode
  citations retain their sources, and the vault synthetic key-loader source is
  bound. Baseline: 30 runs; CPU p50/p95 5,362,879/5,438,987 microseconds and
  tree-RSS p50/p95 67,485,696/67,829,760 bytes. Verify passes 6/6 with zero
  violations. Measurement: 30 unique, uncached pairs in each regime. Cold CPU
  p95 was 8,919,980 to 3,903,879 microseconds; warm was 5,041,374 to 3,802,999.
  Cold tree-RSS p95 was 67,158,016 to 31,604,736 bytes; warm was 67,420,160 to
  31,604,736. Each ratio is below 1.10. `decide` returned component-only
  `activate`; fresh extra, missing and duplicate controls returned
  `keep-python` with `verify-check-failed` and `verify-violation`. Production
  routes, shipped crates and activation remain unchanged.
- **Hosted unit-control correction (2026-11-24):** both OS check parts failed
  only at the final raw-output comparison. A direct fresh synthetic comparison
  found identical parsed results; the raw JSON retained different owned
  `python/` and `rust/` root paths. The unit control now replaces each lexical
  and canonical owned root with `<owned>` before its byte comparison. Candidate
  bytes and every source bound by the review-correction acceptance record are
  unchanged, so that identity-bound acceptance chain remains valid. Hosted CI
  must still pass on the corrected head.

#### Project requirements documents (#1548, #303)

- **Hypothesis** — Rust can generate a requirements outline for an ordinary project and check both that outline and the completed example without starting Python.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test step_rust24` on hosted `native-cli`. Compare output, status, file bytes and `work.prd` events. Run the skill and document checks in the same suite.
- **Success** — The outline lists the saved sources and plan slot. Writing it exits 0, checking it exits 1 and the completed example exits 0. Keep all #223 checks and remove one Python file.
- **Pivot** — Keep Python coverage for any missing check, different output, event or saved byte.
- **Anchor** — [Reference document checker and outline](../src/careerbrew/work/prd.py) at `011bda764` (2026).

The [command comparisons](../crates/cbcli/tests/step_rust24.rs) cover
the #223 document rules, skill links, public hosts, deep explanations and
requirements outlines. Rust reads documents in the data folder through the
vault. It forwards projects with multiple sources or a check timestamp so
Python can sort the reading list by reference status and age.
The launcher comparisons exercise the Python fallback for these cases,
unprintable locators, unsupported output paths, unusual slot precision
and documents with symlinks, non-ASCII text or control characters.
Only tabs and newlines are accepted as controls. The positive cases
include a sealed document under the data root.

### rust-13: Port feed ingestion and transcript normalization

- **Depends on:** `rust-08`, `rust-09`.
- **Boundary:** raw events, original payloads and cursor transactions.
- **Change:**
  - Port source ingestion, raw tool replies, retained original payloads,
    edited-message upserts and deduplication.
  - Keep synthetic Slack DM channel metadata, source timestamps and the
    content-free cycle bookkeeping.
- **Inputs:** `src/careerbrew/work/feed.py`, `transcript.py`; the feed,
  team-feed and transcript fixtures (owner map).
- **Outputs:** native feed ingestion.
- **Gate:** 100% of event vectors agree; 0 dropped edits, duplicate events or
  idle change-version churn.
- **Component pre-registration (2026-11-24):** source revision
  `8b041f81eed739c98b95b39e611bf7aa58850276`; Python oracle
  `tests/oracles/rust13.py`. Eight fixed synthetic cases cover recorded source
  ingestion, edited upserts, raw ticket/mail/calendar replies, Claude and Codex
  transcripts, saved-output containment and `since`, open-ask/cycle closure, and
  team feeds. Exact typed results and semantic write maps are compared per
  phase. Only owned paths, generated keys and sealed-record bytes are
  normalized; event facts, source timestamps, cycle counts, privacy and write
  transitions remain strict. Thirty fresh Python runs establish baseline B.
  Verify requires all eight cases with zero contract, privacy, side-effect,
  missing-write or duplicate-write violations. Measure requires 30 unique
  interleaved pairs in each cold and warm regime. CPU-time p95 and process-tree
  peak RSS must each be at most 1.10 x the paired oracle in each regime;
  unmeasured noise floors use that ratio without relaxation. Any mismatch,
  dropped edit, duplicate event, idle write, containment or resource violation
  keeps Python. Not-yet-native health/live/completion and promise/evidence
  integration stay behind typed component providers. This is component parity
  only: production dispatch, shipped crates and activation do not change.
- **Component implementation:** `crates/feed` provides recorded Slack,
  PagerDuty and Outlook readers with configured/plugin source identities, raw
  ticket/mail/calendar conversion, exact original/analysis upserts,
  Claude/Codex transcript normalization, link and open-ask rules, project-aware
  team matching, partial transport retention and component CLI adapters. It reuses vault
  storage, atomic writes, exact locks and events, recorded source transport and
  native team matching. `feed-component` is synthetic-only. The custom verifier
  compares exact typed output, semantic writes, per-phase write transitions and
  every storage-write operation; planted extra, missing, phase-transition and
  same-phase duplicate writes must fail. Production Python,
  native routes, shipped crates and activation are unchanged.
- **Review-correction pre-registration (2026-11-25):** source revision
  `f0fd1132720c13165837c11de686ad2bfdbe2140` adds non-UTC naive/aware event
  cases, local workday boundaries, NaN/infinity controls and redacted bounded
  connector failures. The verifier also compares every storage-write operation,
  not only before/after state. Success remains 100% exact typed and write
  parity, zero privacy/side-effect violations and resource ratios at most 1.10;
  any mismatch, raw error leak, accepted non-finite timestamp or hidden write
  keeps Python. The hosted gap assertion must count every configured silent
  source. Production activation remains unchanged.
- **Review-correction acceptance (2026-11-25, macOS):** clean measured source
  `fdd2b506074b318528cd639c0cf119d7a602a449`; evidence-source hash
  `054f593cf37ddffdfa6fbeca7a835c7422486d5998a6ca4e882cec86de481dcc`;
  fixture hash `8bf29c5928700145219dd63b425271ade19e5c191df9aef1829e2357d8ebd583`;
  release-candidate SHA-256
  `9cee9a54238280ffa43ae025c7c78cdd7453da890f13f45995b8c04743a25af3`.
  Baseline: 30 runs; CPU p50/p95 308,097/332,005 microseconds and tree-RSS
  p50/p95 52,609,024/53,018,624 bytes. Verify passes 10/10 with zero contract,
  privacy, side-effect, missing-write or duplicate-write violations, including
  local-time/non-finite and redacted-source-failure cases. Measurement: 30
  unique, uncached pairs in each regime. Cold CPU p95 was 335,071 to 101,557
  microseconds; warm was 333,577 to 98,039. Cold tree-RSS p95 was 52,936,704 to
  13,058,048 bytes; warm was 52,854,784 to 13,025,280. Each ratio is below
  1.10. `decide` returned component-only `activate`; fresh extra, missing,
  prior-phase duplicate and same-phase operation-duplicate controls returned
  `keep-python`. Production routes, shipped crates and activation remain
  unchanged; activation needs the complete native closure and rollback evidence.
- **Second-review pre-registration (2026-11-25):** source revision
  `185aef0c8088f53922c993c7ded8cb89a6788475` adds configured source/plugin
  inventory and origin identity, project-linked and archived teammate controls,
  and partial Slack retention after teammate-search/reply transport failures.
  Direct output, operation and semantic-write parity remain mandatory; source
  errors emit only content-free diagnostics. All cases must pass with zero
  violations and each 30-pair resource ratio must remain at most 1.10. Any
  omitted source, wrong project, lost partial event or leaked error keeps Python.
  Event-log comparisons normalize only the wall-clock `ts` value; source event
  timestamps and every diagnostic field remain strict.
- **Privacy-review pre-registration (2026-11-25):** source revision
  `b161172d7d73543e20d91a862d9dfab40dd1abb1` adds an installed plugin's
  manifest-owned sensitive term beside a data-root term. Connector failures must
  redact both before the existing 200-character bound. The plugin path comes
  from the validated manifest below its own root, never from an unchanged lock
  entry. Any raw canary, unsafe path, or other regression keeps Python. All 12
  cases and four write controls stay mandatory, with fresh 30-pair resource
  acceptance and no activation change.
- **Third-review pre-registration (2026-11-25):** source revision
  `b9609ad334a54c2e05ba290e484b11d5ae4292b4` adds an absent plugin sensitive
  file, system `/etc/localtime`, colon-prefixed `TZ`, and a nonexistent DST wall
  time. Missing valid files supply no terms; containment remains mandatory.
  Reuse the rust-11 local-zone and fold=0 adapters instead of a silent UTC
  fallback. Bind every executed setup/native adapter, including `setup/lib.rs`.
  All 12 cases, four write controls, and 30-pair resource limits remain in force.
  Browser code stays unchanged. Fresh acceptance and hosted claims must name
  their exact head, with pending checks never described as green.
- **Third-review acceptance (2026-11-25, macOS):** clean measured source
  `62c321dde979738b9be76d47c172c79f47372caf`; evidence-source hash
  `d8ec1ce8f1e3436bf739969cd652326afccf57f986701e0d7d868f6a5ebe53d5`;
  fixture hash `8bf29c5928700145219dd63b425271ade19e5c191df9aef1829e2357d8ebd583`;
  release-candidate SHA-256
  `eed9d6df4f04c84c0fac6f7ecbbaf6d122eba00d1e71786ac37460d8825cac0d`.
  Baseline: 30 runs; CPU p50/p95 384,630/410,962 microseconds and tree-RSS
  p50/p95 53,231,616/53,592,064 bytes. Verify passes 12/12 with zero violations,
  including absent plugin files, system/colon timezones and DST gaps. Cold CPU
  p95 was 412,191 to 157,896 microseconds; warm was 412,247 to 157,820. Cold
  tree-RSS p95 was 53,624,832 to 14,450,688 bytes; warm was 53,821,440 to
  14,417,920. Each ratio is below 1.10. `decide` returned component-only
  `activate`; all four write controls returned `keep-python`. Hosted checks
  remain pending until a fresh run passes. Production routes, shipped crates
  and activation remain unchanged.
- **Final-review pre-registration (2026-11-25):** source revision
  `ce46adf14035174d921f59ac9c546d9881dc54cd` binds `policy/tables.rs`, which
  the policy text/canary code reads. Complete write tracing now covers the
  vault's direct event-log append as well as `Store::write_text`. A planted
  same-phase event-log duplicate must fail with a duplicate-write violation;
  ordinary event content and timestamps follow the existing normalization.
  All 12 cases, existing write controls, clean same-revision acceptance and
  1.10 resource limits remain mandatory. No behavior or activation changes.
- **Final-review acceptance (2026-11-25, macOS):** clean measured source
  `ded91e9af578be56c9188a0d38a404fed818f6c3`; evidence-source hash
  `cbb4a80609ece5909bd668799ab49393aab1e40cb57b45dd95f1a093211c7b6e`;
  fixture hash `8bf29c5928700145219dd63b425271ade19e5c191df9aef1829e2357d8ebd583`;
  release-candidate SHA-256
  `237895cea272b2ef699a3808bf2e1ad8dbfb1c2dc917f81ee673c49466092e79`.
  Baseline: 30 runs; CPU p50/p95 383,706/413,130 microseconds and tree-RSS
  p50/p95 53,264,384/53,592,064 bytes. Verify passes 12/12 with zero violations.
  Cold CPU p95 was 410,227 to 154,796 microseconds; warm was 410,713 to 160,171.
  Cold tree-RSS p95 was 53,477,376 to 14,073,856 bytes; warm was 53,460,992 to
  14,516,224. Each ratio is below 1.10. `decide` returned component-only
  `activate`; extra, missing, phase-transition duplicate, same-phase storage
  duplicate and direct event duplicate controls returned `keep-python`.
  Production routes, shipped crates and activation remain unchanged. Hosted
  claims remain pending until a fresh exact-head run passes.

### rust-14: Port live listening, review asks and notifications

The native CLI keeps its key-free session reads and Python fallback. Workday
builds the session rows, assigns attention, and renders the text listing for
both callers. The CLI preserves Python field order in its JSON output.


- **Depends on:** `rust-10`, `rust-11`, `rust-13`.
- **Boundary:** live-cycle decisions and explicit external-action adapters.
- **Change:**
  - Port rule evaluation, project updates, reply and review drafts, reviewer
    selection, notification deduplication and source rosters.
  - Put fake notifiers first on PATH.
  - Prove draft-only defaults and approval-required sends.
- **Inputs:** `src/careerbrew/work/live.py`, `listen.py`, `review_ask.py`,
  `notify.py`; the live fixtures (owner map).
- **Outputs:** native live cycle and notifications.
- **Gate:** 100% of cycle, reviewer and notification cases agree; 0 unsolicited
  sends, duplicate notifications or content-bearing logs.
- **Component pre-registration (2026-11-25):** source revision
  `bbab16d06ea75ca8a39cc48e40fc9f3c509bfff9`; Python oracle
  `tests/oracles/rust14.py`. Twelve fixed synthetic cases cover source config
  and plugin rosters; live-cycle verdicts and locks; validated-unchanged,
  stale, malformed, future and reversed acquisition clocks; read-only direct
  health; reply/review drafts, project updates, goals and review sessions;
  link policy; reviewer selection and CODEOWNERS; notification priority,
  deduplication, reopening and batching; quiet hours, caps and snoozes;
  per-reference project holds and launch reservations; suggestion decisions;
  and the live/review/notify component CLI adapters. Exact typed results,
  semantic write maps and every storage/event write operation are compared.
  Only owned paths, generated record identities, sealed-record bytes and event
  wall-clock timestamps are normalized; source timestamps, health ages,
  notification states, privacy and write transitions remain strict. Thirty
  fresh Python runs establish baseline B. Verify requires all twelve cases
  with zero contract, privacy, side-effect, missing-write or duplicate-write
  violations. Measure requires 30 unique interleaved pairs in each cold and
  warm regime. CPU-time p95 and process-tree peak RSS must each be at most
  1.10 x the paired oracle in each regime; unmeasured noise floors use that
  ratio without relaxation. Any mismatch, unsolicited send, duplicate
  notification, content-bearing log or resource violation keeps Python.
  Later-owned inbox/results/standup/goal behavior stays behind typed component
  providers. This is component parity only: production dispatch, shipped
  crates and activation do not change.
- **Component implementation:** `crates/live` provides live source/cycle and
  direct-health adapters, draft-only listening, reviewer selection and
  notification state with fake notifier transport. `live-component` is
  synthetic-only. Production Python, native routes, shipped crates and
  activation are unchanged. Differential controls include re-review message
  dispatch, old-candidate freshness, quiet-project popup identity, exact
  goal-first schedule order and minute-precision work blocks, calendar
  state/error/capacity preservation, meeting-aware first-fit placement,
  stale-task rejection and new valid task inclusion, field-only generated
  identity normalization, and osascript transport. The full differential and
  paired-resource evidence is recorded only after every registered case and
  control passes.
- **Component acceptance (2026-11-25, macOS):** clean measured source
  `c877fc372629d76991f3835f8c6fe31c0495ce2b`; evidence-source hash
  `0ceea5604057951abce2721ef696bcbada01f094433b1b0c328f84de8017f4f8`;
  fixture hash `6a12e9c239da09f3797293717ff2035f41d745bd104655b58aa6b25e38ff5966`;
  release-candidate SHA-256
  `693640596d8e4ce57aa203da09ae5cdfa5099293c4f5ec70a1581037a0c644fa`.
  Baseline: 30 runs; CPU p50/p95 1,553,414/1,730,745 microseconds and tree-RSS
  p50/p95 65,323,008/65,863,680 bytes. Verify passes 12/12 with zero contract,
  privacy, side-effect, missing-write or duplicate-write violations, including
  partial research merge, wrapped CODEOWNERS, re-review dispatch, all suggestion
  kinds, exact calendar/task replanning and reserved-address controls.
  Measurement: 30 unique, uncached pairs in each regime. Cold CPU p95 was
  1,660,571 to 769,546 microseconds; warm was 1,678,979 to 796,834. Cold
  tree-RSS p95 was 65,814,528 to 18,055,168 bytes; warm was 65,880,064 to
  18,071,552. Each ratio is below 1.10. `decide` returned component-only
  `activate`; extra, missing, prior-phase duplicate, same-phase operation
  duplicate and direct event duplicate controls returned `keep-python`.
  Independent Kimi v7 review clarified its two initial notes as non-defects and
  returned `Ready to merge: Yes`. Production routes, shipped crates and
  activation remain unchanged; activation needs the complete native closure and
  rollback evidence.
- **Evidence-freshness refresh (2026-11-26, macOS):** clean source
  `fa43d00574271a1e804847f3f09020ef20666e5b` retains the same evidence-source,
  fixture and release-candidate hashes above. A fresh 30-run baseline has CPU
  p50/p95 1,527,761/1,607,853 microseconds and tree-RSS p50/p95
  65,290,240/65,503,232 bytes. Fresh 30-pair cold CPU p95 was 1,597,024 to
  784,704 microseconds; warm was 1,635,840 to 796,861. Cold tree-RSS p95 was
  65,830,912 to 18,038,784 bytes; warm was 65,912,832 to 18,055,168. Every ratio
  remains below 1.10. All five planted-write controls were regenerated at this
  exact source and each returned `keep-python` with `verify-check-failed` and
  `verify-violation`. The candidate and production boundary are unchanged.

#### Configured live CLI cases (#288, 2026-12-14)

- **Hypothesis**: Reduce Python fallbacks for live work. Can the CLI serve configured live start and status, review asks with recorded responses, and enabled notification checks with no candidates? At 7d2f2cbf99b08dab9946fc46ac1d83f75ff9cf0a the handlers refuse all four cases. The prior 12/12 synthetic component result measures no production dispatch.
- **Measurement**: `heavy-run cargo test --locked -p careerbrew-cli --test step_rust14 --test step_rust09` and `heavy-run cargo test --locked -p careerbrew-live`. Compare synthetic homes, live and GitHub fixtures, fake notifier first on PATH, fixed clock, exact streams and exit, normalized event timing and encrypted file sizes. Use the rust-14 paired protocol for resource decisions.
- **Success**: All 4 cases run natively with 100% parity and 0 unsolicited sends, content leaks or duplicate writes. CPU and tree RSS p95 must each stay at or below 1.10 times baseline for rollout.
- **Pivot**: Keep Python for any path with 1 mismatch, unverified external effect or ratio above 1.10. Split at the last verified native dependency.
- **Anchor**: Careerbrew #288 (2026), Kalibera and Jones (2013), Rigorous Benchmarking in Reasonable Time, DOI 10.1145/2464157.2464160.

Run the synthetic component from the repository root. Plugin validation
reads the version from `pyproject.toml` in the child working directory.
The source file uses the CLI's PyYAML-compatible writer. Check both the
sealed size and the plaintext bytes in synthetic homes. A list indented
two extra spaces can change the encrypted size even with matching output.

The ten action names already route to the native binary. The CLI can start
a file-configured feed, resume with saved cursors, show text status before
the first receipt, and check an enabled, empty notification queue. It
rechecks the queue under the notification lock and never launches a
notifier on that path. Recorded GitHub responses support reviewer selection
and checks against a draft file. Piped output hides people and pull targets.

Use `CAREERBREW_NATIVE=off` for a Python comparison. A real GitHub request,
active intake with downstream writes, a nonempty notification queue and
plugin policy still use Python. The synthetic providers alone cannot
authorize live delivery. The component tests exercise cycle locks, cursor
retention, draft-only follow-ups, review deduplication, approval counts,
roster precedence and fake notification delivery.

#### Review follow-up for rust-15 through rust-18 (#348)

- **Hypothesis:** Comparing both session projections, sent-Tomorrow writes,
  and independent write evidence will expose regressions at their source.
- **Measurement:** `heavy-run cargo test --locked -p careerbrew-xtask --test rust15 --test rust16 --test rust17 --test rust18`.
- **Success:** All four targets pass. Each injected fault fails its named case.
- **Pivot:** Record any unobservable gap as an evidence limit. One accepted
  fault or parity difference prevents a passing qualification.
- **Anchor:** McKeeman, [Differential Testing for Software](https://www.hpl.hp.com/hpjournal/98aug/aug98a4.pdf), 1998.

The rust-15 session comparison includes the visible brief, project and handoff
in a synthetic home. Reading the first agent event list creates the
`work/agents` directory on both sides, even when it has no events.
The rust-16 controls inject faults while checking a
timeout, dispatching a cycle or saving a wrap hold. The normal entry points
disable those faults. The rust-17 sent-day comparison reads back one new
plain-text promise and compares its stored fields. The fixture supplies the
next workday. URL identity, revisions and existing-project reconciliation
remain outside this case. Its Python `plant()` still drives four controls.
The rust-18 promotion case also checks whether the encrypted evidence file
changed during assessment. A second write changes its ciphertext even if the
storage trace misses the write.

Progress is tracked in GitHub issue #348. The former TASKS.md progress line
was removed when the repo moved to issues. On merged main `5e94d0f6c58afa86d044b2dece698c6bf6617eb1`, rust-15
passed 6/6 cases with zero violations. The Ubuntu run measured 30 pairs per
regime. Cold p95 CPU was 1,420,033 µs for Python and 48,062 µs for Rust.
Warm p95 CPU was 808,652 µs and 46,854 µs. Peak tree RSS was 77,369,344 and
16,531,456 bytes cold, and 64,327,680 and 16,531,456 bytes warm. The component
decision was `activate`. Fetch the four records with
`scripts/migration-records.sh fetch 49061551667`.

### rust-15: Port canonical work-day records and questions

- **Depends on:** `rust-05`, `rust-09`, `rust-10`.
- **Boundary:** the versioned work-day schema and writer receipts.
- **Change:**
  - Port the landed canonical schema, the legacy-reader guards, stale-writer
    receipts, question records, and the private and public projections.
  - Keep raw running resource claims and the skipped-step reason rules.
  - Port the final landed canonical work-day schema, not a planning snapshot.
- **Inputs:** `src/careerbrew/workday/status.py`, `questions.py`, `steps.py`,
  `stages.py`, `__init__.py`, and any schema or dashboard module that lands
  before the step.
- **Outputs:** native work-day record types used by `rust-16` and `rust-17`.
- **Gate:** 100% of schema, legacy and question cases agree; 0 silent legacy
  overwrites, exposed business fields or dropped resource claims.
- **Component pre-registration (2026-11-26):** source base
  `bbab16d06ea75ca8a39cc48e40fc9f3c509bfff9`; domain source
  `18a4642021dcab39a8fad12a7cdd35a79b28fcf0`. The component registers
  `target/release/workday-component` for the six-case real Python differential
  workload and 30 paired cold and warm measurements. Typed provider seams cover
  the canonical Agentfile inventory and the later rust-14 review recheck;
  neither starts Python or changes production dispatch. The shared session
  provider retains one write per logical state transition, including legacy
  loop ownership and quiet-handoff restoration.
- **Prediction:** every differential case agrees byte for byte, semantic write
  maps and operation receipts agree, every planted extra, missing, duplicate,
  operation-duplicate and event-duplicate control is rejected, and native
  process-tree CPU-time p95 and peak RSS stay at or below 1.10 times Python
  baseline B. Any disagreement, accepted plant, privacy leak or ratio above
  1.10 B keeps Python and requires a newly registered adapter approach.
- **Measurement:** `heavy-run --exclusive cargo xtask migration baseline --step rust-15 --python "$PWD/.venv/bin/python" --out <new-absolute-baseline>`;
  `heavy-run cargo xtask migration verify --step rust-15 --python "$PWD/.venv/bin/python" --out <new-absolute-verify>`;
  `heavy-run --exclusive cargo xtask migration measure --step rust-15 --python "$PWD/.venv/bin/python" --pairs 30 --out <new-absolute-measure>`;
  `cargo xtask migration decide --step rust-15` over the same-revision records;
  `CAREERBREW_ALLOW_LOCAL_TESTS=1 heavy-run cargo test --locked --offline -p careerbrew-xtask --test rust15`.
- **Measured component result (2026-11-26):** source
  `3c9199f335d8a2d67f0147ec1e061eb8b79f3778`; evidence-source hash
  `15f413a42ade0cf552c2460f7ceecf634c7d0ea2f436af77ea1f968dc849d56f`;
  fixture hash `6cbe4e4a9a4a9e2c3763230f10101341dc588f3c4c64eb8acdb02b475536cb3b`;
  release-candidate SHA-256
  `65d867e19c953dacb42e9ae88e820d18e206b904544c19fcf5c3beb521ce70c8`.
  All three records are clean and bind this revision and candidate.
- **Baseline and parity:** 30 baseline runs; CPU p50/p95 602,843/648,411
  microseconds and process-tree RSS p50/p95 60,964,864/61,390,848 bytes.
  The unregistered macOS noise-floor proposal is 598,240/658,064 microseconds
  and 6,553,600/7,208,960 bytes. Verify passes 6/6 with zero violations and
  traces every storage operation in every component phase.
- **Resources and decision:** cold CPU p95 was 642,163 to 109,352 microseconds;
  warm was 645,529 to 112,023. Ratios: 0.170287 and 0.173537. Cold tree-RSS
  p95 was 61,276,160 to 10,780,672 bytes; warm was 61,194,240 to the same.
  Ratios: 0.175936 and 0.176171. Each regime has 30 unique uncached pairs.
  `decide` returned component-only `activate`. All 12 resource controls pass;
  all five planted write controls produce `keep-python` verdicts.
- **Limits:** synthetic macOS evidence only. Candidate cold runs still have a
  warm OS page cache. HTTP, DATA and role contracts are out of scope for this
  component. Production routes, shipped crates and activation remain unchanged.
  Independent review and both hosted OS gates remain separate acceptance gates.
- **Review-correction pre-registration (2026-11-26):** preserve insertion order
  for existing status rows and operator dispatchers, prior-session history by
  record identity, and negative signal exit receipts. Direct controls cover
  `/standup` before `/careerbrew`, `/z-operator` before `/a-operator`, ending and
  reopening `sess-a`, and `SIGTERM` returning `exit -15`. Session state is saved
  before the loop record, matching Python's write order. The `indexmap` crate
  preserves row order; no generated sorting replaces declaration order. New
  sessions emit `workday.loop` and `cli.run` in Python order, while elapsed `ms`
  values are normalized as generated measurements. Current records are selected
  by `record_id` across days; refusal paths emit `cli.run` with `status=fail`.
  The `ready_when.after` control retains operator declaration order before `/check`.
  Loop conflicts are validated before session state changes; the refused-open
  control proves both session and loop files remain unchanged. One loop lock
  covers validation, session persistence and insertion, with an interleaved
  conflict regression.
  The Python oracle traces
  direct event-log appends explicitly, so every native and Python storage write
  is compared. Success
  keeps all six differential cases and five planted controls passing, with fresh
  30-run/30-pair resource records and no activation change. Any mismatch keeps
  Python.
- **Review-correction acceptance (2026-11-26, macOS):** clean measured source
  `af1e6014914f1ada9406104a35bbf7483d3d123b`; evidence-source hash
  `1b1d66b94d27bc83eb2aab898f0cef93c7eeebc7404413fa887a5bde58bf6a19`;
  fixture hash `6cbe4e4a9a4a9e2c3763230f10101341dc588f3c4c64eb8acdb02b475536cb3b`;
  release-candidate SHA-256
  `77077d5ac7ad6d81086f10df1bb016fbe4ed48f9abfbebc58f350ee5fcadb887`.
  Baseline: 30 runs; CPU p50/p95 621,715/665,839 microseconds and tree-RSS
  p50/p95 61,079,552/61,341,696 bytes. Verify passes 6/6 with zero contract,
  privacy, side-effect, missing-write or duplicate-write violations, including
  insertion order, same-record session history and `exit -15`. Measurement:
  30 unique, uncached pairs in each regime. Cold CPU p95 was 683,928 to 122,530
  microseconds; warm was 671,028 to 129,629. Cold tree-RSS p95 was 61,423,616
  to 10,944,512 bytes; warm was 61,636,608 to 10,928,128. Each ratio is below
  1.10. `decide` returned component-only `activate`; all five same-head planted
  controls returned `keep-python` with `verify-check-failed` and
  `verify-violation`. Production routes, shipped crates and activation remain
  unchanged.
- **Lifecycle-event acceptance (2026-11-26, macOS):** clean measured source
  `d126b8858e053091e218658262c6313002428351`; evidence-source hash
  `446821be3a803e6f546c0f0be02bf42f08fb56d061e0fe62a249533f2f161d2d`;
  fixture hash `e2339644f48e45fcbc133178f32c3f79e4fc7a2db047bf0d0bd92532663555d7`;
  release-candidate SHA-256
  `c4e387734589997fa7e62a218ebc854f8463db7742314b3e6e6478e65ddf60e4`.
  Baseline: 30 runs; CPU p50/p95 656,073/722,958 microseconds and tree-RSS
  p50/p95 61,243,392/61,669,376 bytes. Verify passes 6/6 with zero violations,
  including the events-enabled `workday.loop`, `work.session` and `cli.run`
  sequence and every direct event append. Cold CPU p95 was 721,514 to 136,739
  microseconds; warm was 709,117 to 124,964. Cold tree-RSS p95 was 61,620,224
  to 10,862,592 bytes; warm was 61,423,616 to 10,895,360. Each regime has 30
  unique uncached pairs and every ratio is below 1.10. `decide` returned
  component-only `activate`; all five same-head planted controls returned
  `keep-python`. Production routes, shipped crates and activation remain
  unchanged.
- **Record-identity and failure-event acceptance (2026-11-26, macOS):** clean
  measured source `165e41277110c48c02480b2fb2ba25a1ab6cf367`; evidence-source
  hash `c5eaf94e4de463b65252fc9a43cf06136d7005f371f214f6b55a67d1c07e72ad`;
  fixture hash `e2339644f48e45fcbc133178f32c3f79e4fc7a2db047bf0d0bd92532663555d7`;
  release-candidate SHA-256
  `2f749267e9b98e047ffb620ae11c67323f31005a225fb73cf014362550a3469a`.
  Baseline: 30 runs; CPU p50/p95 676,652/744,253 microseconds and tree-RSS
  p50/p95 61,259,776/61,587,456 bytes. Verify passes 6/6 with zero violations,
  including cross-day same-id handoff restoration, `workday.loop`, `work.session`
  and `cli.run` success events, and refusal/fail receipts. Cold CPU p95 was
  812,807 to 152,064 microseconds; warm was 735,304 to 155,158. Cold tree-RSS
  p95 was 61,849,600 to 10,977,280 bytes; warm was 61,734,912 to 10,993,664.
  Each regime has 30 unique uncached pairs and every ratio is below 1.10.
  `decide` returned component-only `activate`; all five same-head planted
  controls returned `keep-python`. Production routes, shipped crates and
  activation remain unchanged.
- **Loop-conflict acceptance (2026-11-26, macOS):** clean measured source
  `c2209edbfb8109776204b530eec0a65daeec8ead`; evidence-source hash
  `151ae9f753a1f230b100189f13475bd37411319fb3a48009058e9b47265da3c6`;
  fixture hash `e2339644f48e45fcbc133178f32c3f79e4fc7a2db047bf0d0bd92532663555d7`;
  release-candidate SHA-256
  `3d8b58ed766ec43305cc615201ec2bf5ef23650be2c520c4781c211af8d12a6b`.
  Baseline: 30 runs; CPU p50/p95 710,583/751,886 microseconds and tree-RSS
  p50/p95 61,538,304/61,947,904 bytes. Verify passes 6/6 with zero violations,
  including the refused-open control that leaves session and loop files
  unchanged. Cold CPU p95 was 767,877 to 142,945 microseconds; warm was
  765,030 to 133,069. Cold tree-RSS p95 was 62,029,824 to 11,059,200 bytes;
  warm was 61,915,136 to 11,042,816. Each regime has 30 unique uncached pairs
  and every ratio is below 1.10. `decide` returned component-only `activate`;
  all five same-head planted controls returned `keep-python`. Production routes,
  shipped crates and activation remain unchanged.
- **Lock-held conflict acceptance (2026-11-26, macOS):** clean measured source
  `d2f35e8fae744abfc8939319fdc3a2468665ed3a`; evidence-source hash
  `41894329cc5bc5fa9a885be7adf80d5dd3381e3b3ab24cfb736bc6e76e82f6ab`;
  fixture hash `e2339644f48e45fcbc133178f32c3f79e4fc7a2db047bf0d0bd92532663555d7`;
  release-candidate SHA-256
  `d98f1597b2a464c021cd56105f0f9118e3b402d6de80725ffd70ab1183a28752`.
  Baseline: 30 runs; CPU p50/p95 724,328/761,070 microseconds and tree-RSS
  p50/p95 61,587,456/61,947,904 bytes. Verify passes 6/6 with zero violations;
  the interleaved conflict regression proves that one loop lock excludes the
  competing insertion through session persistence and loop insertion. Cold CPU
  p95 was 734,963 to 133,419 microseconds; warm was 742,853 to 133,903. Cold
  tree-RSS p95 was 61,915,136 to 10,977,280 bytes; warm was 62,013,440 to
  10,993,664. Each regime has 30 unique uncached pairs and every ratio is below
  1.10. `decide` returned component-only `activate`; all five same-head planted
  controls returned `keep-python`. Production routes, shipped crates and
  activation remain unchanged.
- **Repeated asks (2026-12-14, #289):** the native `work session ask`
  (`crates/cbcli/src/steps/rust15.rs`) now also serves a question id that a
  carried day already holds, following `questions.save`. An open record
  updates in place in its own day's file and keeps its first `createdAt`;
  it writes nothing when no field changes, and it adds no `workday.question`
  row. A closed record of today with the same text is returned unchanged,
  with no write. A closed record of an earlier day opens again today.
  Python still runs a command or PR recheck, a quiet project, a sealed data
  folder, and a day with two records of one id. Parity cases:
  `work_session_ask_saves_a_repeated_question_like_python` in
  `crates/cbcli/tests/step_rust15.rs`. Hypothesis: every repeated-ask case
  matches Python (stdout, exit code, data-root files and event rows) with
  0 refusals; any difference keeps the case on Python.

#### Session opening input checks (#1586, #303)

- **Hypothesis** — Checking the project first and validating the supplied session ID in Rust gives the same rejection as Python without touching session or loop state.
- **Measurement** — Run `gh workflow run ci.yml --ref feat/303-session-validation -f part=native-cli`. Compare the native binary, launcher and Python on unknown projects, whitespace, punctuation, quotes and both sides of the 64-character limit.
- **Success** — All rejection messages, exits and event rows agree. Zero files change for rejected IDs and no valid ID fails the new guard.
- **Pivot** — Hand unsupported text and session admission to Python before any state change. Keep tests for the session writers.
- **Anchor** — [Python session admission](../src/careerbrew/work/sessions.py) at `011bda764` (2026).

The command checks the project before the supplied ID. For printable
ASCII, an invalid ID shows at most 40 characters. Other text, a missing
ID and actual session admission still use Python.

#### Agentfile ownership under a linked home (#303, #899)

**Hypothesis.** Resolving the parent before checking the final file lets
day preflight find local steps and refuse an outside link without reading
its contents.
**Measurement.** Run
`cargo test --locked -p careerbrew-setup --lib agentfile`
against the three cases from #899. Replay the day plan suite.
**Success.** Skip one missing file, report one missing step by name and
report one outside link as unreadable. Keep all 45 day plan records.
Retire one Python suite.
**Pivot.** Keep the suite on one row, count or detail mismatch.
**Anchor.** [Rust 1.83 symlink metadata](https://doc.rust-lang.org/1.83.0/std/fs/fn.symlink_metadata.html)
(2024) describes how to examine a link without following the last component.

**Review hypothesis.** The workflow inventory and legacy step check
need separate file selection rules. Run
`cargo test --locked -p careerbrew-setup --lib agentfile`.
Require both selection tests to pass. A missing local target contributes
zero missing steps. A missing or non-file repository configuration selects
defaults, and a linked configuration may select a command in the checkout.
Keep all three malformed-input diagnostics. Revisit either reader on one
mismatch. [Python 3.11 Path.is_file](https://docs.python.org/3.11/library/pathlib.html#pathlib.Path.is_file)
(2022) defines the file check used for repository configuration.

The same preflight also checks paths in the default work command (#933).
**Hypothesis.** Selecting the default command when the Agentfile is absent
lets Rust distinguish required paths from placeholders and fallback paths.
**Measurement.** Run
`cargo test --locked -p careerbrew-setup --lib command_paths`
against all 15 examples with a temporary home.
**Success.** Match 15 decisions and all expected row values. Retire a
second Python test file.
**Pivot.** Keep that suite on any difference in a decision or count.
**Anchor.** [CommonMark 0.31.2 on emphasis](https://spec.commonmark.org/0.31.2/#emphasis-and-strong-emphasis)
(2024) explains how emphasis delimiters surround text.

**Hypothesis.** Reading the selected command and the reported copies
separately exposes stale installs without changing their files (#305).
**Measurement.** Run
`cargo test --locked -p careerbrew-cli --lib workflow_rows`
and replay `step_rust29o` with the four preflight checks in the plan.
**Success.** Cover all six examples, including a custom command source,
two required hosts and a nested stale resource. Keep both source and
installed files unchanged. Retire the third suite.
**Pivot.** Retain it on one missing row, exposed path or changed file.
**Anchor.** [Rust 1.83 canonical paths](https://doc.rust-lang.org/1.83.0/std/fs/fn.canonicalize.html)
(2024) describes how to compare resolved sources.

#### Day activity checks (#1519, #303)

- **Hypothesis** — The native activity check can answer malformed and date-only starts and reject a nonpositive window with the same status as Python.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test day_active` on hosted Linux. Check exit codes, silent output for valid calls and the action catalog.
- **Success** — Match all eight Python cases, including the last active second before the window ends, without changing the action row. Retire one Python test.
- **Pivot** — Keep the original test if one case falls back to Python, a window boundary moves or the row changes.
- **Anchor** — [Activity window semantics](../src/careerbrew/workday/status.py) at `49a1ad70b` (2026).

A nonpositive window gets the CLI usage error before reading the start
record. A date alone, a value without a four-digit year and a parsed
time without an offset all mean inactive. Other timestamp spellings
outside the native parser still go to Python.

### rust-16: Port work-day execution, scheduling and watch loops

- **Depends on:** `rust-07`, `rust-14`, `rust-15`.
- **Boundary:** the work-day process lifecycle, step proofs and clock ownership.
- **Change:**
  - Port refresh before plan, sign-in blocking, readiness dispatch, proof
    checks, timeout and retry, the one-loop lock, cycle and watch, catch-up and
    the movable graceful wrap-up.
  - Keep the start-up and wrap-up behaviour of every change that has landed.
- **Inputs:** `src/careerbrew/workday/start.py`, `plan.py`, `gate.py`,
  `watch.py`, `end.py`, `timing.py`, `cron_check.py`.
- **Outputs:** the native work-day executor.
- **Gate:** 100% of execution and state-transition cases agree; 0 duplicate
  dispatches, false success claims or lost wrap-up requests in 1,000 interleavings.
  Activation needs the `rust-16` + `rust-17` + `rust-24` closure.
- **Loop lifecycle prediction (#290, 2026-12-14).** At `7d2f2cbf9` the native
  CLI refuses all three requests below. The executor can mark a live feed
  or watcher stopped before it reports that it cannot stop the service.
  - **Hypothesis:** Complete shutdown under the existing session and loop
    locks, check catch-up deadlines and return immediately on a busy pass
    lock. Rust can serve all three cases without a second dispatch.
  - **Measurement:** Run `cargo test --locked -p careerbrew-cli --test step_rust16 day_loop`
    and `cargo test --locked -p careerbrew-workexec` in the hosted gate.
    Compare synthetic output, exit, file digests and events with Python.
  - **Success:** 3/3 paths served, 100% agreement, 0 lost loop records,
    0 duplicate dispatches in 1,000 lock interleavings.
  - **Pivot:** At 1 difference or unsafe write, keep the affected case on
    Python. A component result does not qualify the full activation closure.
  - **Anchor:** [Python watch lifecycle (2026)](../src/careerbrew/workday/watch.py#L262-L282).
- **Self-rearming loop prediction (#290, 2026-12-14).** At `74bdfa1dd`
  the harness supplies a fake command runner and never enters the wait loop.
  - **Hypothesis:** A bounded subprocess with null streams and a child-only
    watch marker will match Python for successful and failing cycles.
    Rechecking shutdown every five seconds will prevent a pass after end.
  - **Measurement:** Add real synthetic commands and a supplied sleep to
    `loop-pass`. Run the hosted `migration-measure.yml` for `rust-16` and
    compare the complete records in the `rust16` entry of
    `xtask/tests/component_parity.rs`.
  - **Success:** 100% command and sleep receipts agree, 1 completed pass,
    1 five-second sleep, 0 dispatches after end and 0 child output bytes.
  - **Pivot:** At 1 leaked byte, duplicate pass or mismatch, keep real
    loops on Python and fix the executor before enabling them.
  - **Anchor:** [Python run and wait loop (2026)](../src/careerbrew/workday/watch.py#L507-L523).
- **Loop dispatch prediction (#1664, 2026-12-23).**
  - **Hypothesis:** Reusing the Rust executor removes Python from a free pass,
    a self-rearming run and an overdue catch-up in supported synthetic homes.
    Main dispatches all three to Python.
  - **Measurement:** `cargo test --locked -p careerbrew-cli --test step_rust16 day_loop`.
    Compare the output, loop state and events against Python.
  - **Success:** 3/3 cases complete with 0 Python starts and 0 parity differences.
  - **Pivot:** At 1 required step with no parity-ready Rust implementation,
    leave that configuration on Python before the first write.
  - **Anchor:** [Python loop lifecycle (2026)](../src/careerbrew/workday/watch.py).
  - Review-round prediction: the same hosted CLI suite should show 0 replayed
    cycles, 0 lost shutdown markers, and 0 unsupported path or review
    dispatches. Pivot at 1 replay or lost marker.
  - Second review prediction: the hosted CLI suite should show 0 split
    no-break-space arguments, 0 lost cycle digests on a clock refusal,
    and 1 real Python continuation after a team change. Pivot at 1
    dropped receipt or unsupported native pass.
- **Production coverage (#290, 2026-12-14).** All ten route keys already
  select native handlers on main. This slice extends `day.loop`:
  - `end` takes the session lock before the loop lock. It marks owned loops
    stopped and lists remaining loops and unlisted project sessions. It
    stops the live feed through the rust-14 writer and updates an idle
    day watcher under its state lock. A watcher with a PID or a held
    watcher lock stays on Python before the loop records change.
  - A busy `pass` emits the skip event. A current `catch-up` reads the
    loop and wrap-up deadlines without claiming a pass. Exactly five
    minutes late still counts as current.
  - The executor runs the startup verification command and supplies a
    self-rearming loop. Cycle children alone inherit the skip marker.
    Both runners discard standard streams, wait with a timeout and reap
    their child. The synthetic loop ends during its first five-second
    wait. The next pass sees the end marker before loading inputs.
  - #1664 wires free passes, overdue catch-up claims, and self-rearming
    runs to the Rust executor. Preflight checks the feed, declared steps,
    and work clock before changing loop state. Python still owns running
    live-feed cycles, approved review inventory, named-user home paths, and
    clock-driven wrap-up and ending. A run checks again before every pass
    and transfers the completed count at the pass boundary. After cycles,
    Rust reads the wall clock again and runs only the clock step in Python
    when a transition is due. The pass lock stays held through that step.
- **Component pre-registration (2026-11-27):** source base
  `94d34d2f257d25530c789978fd8ce85dcef2f1b1` (stacked on the rust-15 branch,
  draft PR 233). The new `careerbrew-workexec` crate reuses the rust-15
  `careerbrew-workday` status records and registers
  `target/release/workexec-component` for a six-case real Python differential
  workload: `gate-check` (proofs, next actions, overdue, retry and fail),
  `timing-history` (durations, medians, slow flags, summary), `loop-records`
  (records, interval, fingerprints, goal and cron warning, loop end, invalid
  stores), `loop-pass` (one watch pass with its lock, a held lock, an ended
  loop), `catch-up` (the claim, a busy or crashed claim, due probes) and
  `wrap-control` (move, hold, phase, view, the non-writing clock tick). The
  plan, the live-feed result, the pass clock and the cycle runner are supplied
  synthetic facts; no real watcher, cycle or verify command runs. Four planted
  controls must fail: `extra` (a stray file), `duplicate-dispatch` (a cycle
  runs twice), `lost-wrap` (a hold request is dropped) and `false-success` (a
  timed-out step is not failed). A native race test runs 1,000 two-pass
  interleavings over one pass lock.
- **Prediction:** every differential case agrees byte for byte, semantic write
  maps and operation receipts agree, every planted control is rejected, the
  race test finds 0 duplicate dispatches, and native process-tree CPU-time p95
  and peak RSS stay at or below 1.10 times Python baseline B. Any disagreement,
  accepted plant, privacy leak or ratio above 1.10 B keeps Python.
- **Measurement:** `heavy-run --exclusive cargo xtask migration baseline --step rust-16 --python "$PWD/.venv/bin/python" --out <new-absolute-baseline>`;
  `heavy-run cargo xtask migration verify --step rust-16 --python "$PWD/.venv/bin/python" --out <new-absolute-verify>`;
  `heavy-run --exclusive cargo xtask migration measure --step rust-16 --python "$PWD/.venv/bin/python" --pairs 30 --out <new-absolute-measure>`;
  `cargo xtask migration decide --step rust-16` over the same-revision records;
  `CAREERBREW_ALLOW_LOCAL_TESTS=1 heavy-run cargo test --locked --offline -p careerbrew-xtask --test rust16`.
- **Component state (2026-11-27):** verify passes 6/6 locally (macOS) with
  zero violations, and each of the four planted controls fails its own case.
  The race test finds 0 duplicate dispatches in 1,000 interleavings. Baseline
  and measure: pending the batched hosted run (owner decision 2026-11-27).
  Not ported yet: `start.py` (refresh before plan, sign-in probe), `plan.build`,
  the wrap-up start and clock end (they write rust-17 handoff and day-log
  records, so the component refuses them with `NotPorted`), the review-ask
  cycle, stopping live-feed and day-watcher loops, the `cmd_day_*` CLI
  handlers and the real verify and cycle subprocess runners. Production
  routes, shipped crates and activation are unchanged.

#### Story outcomes and plugin suggestions (#1531, #303)

- **Hypothesis** — The Rust suggestion list and story metrics can read the same file without counting each other's rows.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test story_outcomes` in hosted `native-cli`. Check the list, empty and populated metrics, review decisions and first install time.
- **Success** — Show one plugin suggestion. Count one completed planner suggestion even across UTC midnight. Preserve all seven story metrics, both decisions and a nonnegative setup time after reinstall. Retire two Python files.
- **Pivot** — Keep the corresponding suite for any missing check, wrong value or status, command refusal or change to the first install time.
- **Anchor** — [Story metrics in the Python review](../src/careerbrew/review.py) at `011bda764` (2026).

The [story outcomes test](../crates/cbcli/tests/story_outcomes.rs) complements
`test_issue_186.py` and `test_story_metrics.py`. It runs the native plugin
installer twice with a synthetic evidence row between installs. The native
`day suggestions` command reads the same log as the review component.
The test moves completion from 23:45 to midnight in Toronto and checks
that the follow rate changes from 1 to 0. It seeds the stored inputs for
the other metrics and calls the native review evaluator directly.

The [CLI comparison](../crates/cbcli/tests/step_rust25.rs) installs a synthetic
plugin and runs `review`. It checks all seven empty metrics, then the planner
follow rate and the plan completion rate on a populated home. Keep both
Python suites while populated reviews can fall back and Python still
writes suggestions, strategy choices, preparation results and evidence.

### rust-17: Port daily planning, results and PM learning

- **Depends on:** `rust-09`, `rust-13`, `rust-15`, `rust-16`.
- **Boundary:** day records, sent receipts and PM source-day transactions.
- **Change:**
  - Port results, inbox, plans, logs, handoff, done-elsewhere, PM drafts and
    lessons, watch cycles, and sent-Tomorrow promises.
  - Keep exact sent-message receipts, manual authority, edited DM
    reconciliation, the two-distinct-day lesson threshold, and no-op
    idempotence from the final landed fixes.
  - Keep the sent-day lock order: sent-day lock, then history or project lock.
- **Inputs:** `src/careerbrew/day/` (including `pm_promises.py`); the PM
  promise fixtures (owner map).
- **Outputs:** native day records and PM learning.
- **Gate:** 100% of day and PM vectors agree; 0 wrong-recipient lessons,
  duplicate promises or history, or idle writes.
- **Component pre-registration (2026-11-27):** source base
  `fc24028fede8899426aa1c6e26ef3ed9354d1f46` (PR 233, rust-15); domain source
  `23a39146` for `src/careerbrew/day/`. This first slice registers
  `target/release/day-component` (crate `crates/day/`) for a five-case real
  Python differential workload: a CPython `SequenceMatcher` port, results
  records, the end-of-day handoff, sent-PM receipts and `pm_sent_text`, and PM
  lessons (`record`, `rules`, `apply`, `left_out`, `cut_projection`, `reset`,
  `KEEP`). Sent-Tomorrow promise writes go through a typed `PromiseRecorder`
  seam, called while the sent-day lock is held; the synthetic provider takes
  only the project-file lock and refuses any text with Tomorrow bullets. The
  slice does not depend on `rust-16`. Inbox, planner, log builder, watch
  cycles, done-elsewhere, the full `pm_promises` port, `handoff.with_promises`
  and the CLI handlers are later slices.
- **Prediction:** every differential case agrees byte for byte, semantic write
  maps and write operations agree, every planted extra, missing, duplicate and
  operation-duplicate control is rejected, and native process-tree CPU-time
  p95 and peak RSS stay at or below 1.10 times Python baseline B. Any
  disagreement, accepted plant, privacy leak or ratio above 1.10 B keeps
  Python and requires a newly registered adapter approach.
- **Measurement:** `heavy-run --exclusive cargo xtask migration baseline --step rust-17 --python "$PWD/.venv/bin/python" --out <new-absolute-baseline>`;
  `heavy-run cargo xtask migration verify --step rust-17 --python "$PWD/.venv/bin/python" --out <new-absolute-verify>`;
  `heavy-run --exclusive cargo xtask migration measure --step rust-17 --python "$PWD/.venv/bin/python" --pairs 30 --out <new-absolute-measure>`;
  `cargo xtask migration decide --step rust-17` over the same-revision records;
  `CAREERBREW_ALLOW_LOCAL_TESTS=1 heavy-run cargo test --locked --offline -p careerbrew-xtask --test rust17`.
- **State (2026-11-27):** the component smoke test passes locally: verify 5/5
  with zero violations, and all four planted write controls are rejected.
  Baseline and measure: pending the batched hosted run (owner decision
  2026-11-27). Production routes, native routes, shipped crates and activation
  are unchanged.

#### Day log view, first parts (#1073, 2026-12-21)

`crates/day/src/log_view.rs` holds `render` and `history` for the native
`GET /api/daylog`. No route calls them yet; the route stays on Python.
Issue #1073 lists the other missing parts.

- **Hypothesis**: the two smallest parts of the view can live in the library
  and give Python's output.
- **Measurement**: `cargo test --locked -p careerbrew-day log_view` on hosted
  Linux.
- **Success**: 3 of 3 tests pass, and 2 of 2 rendered days equal Python's text.
- **Pivot**: 1 or more differences keeps the part in Python only.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Day log view, helper parts (#1073, 2026-12-22)

`crates/day/src/log_parts.rs` holds the write time, ladder grade, meeting notes, references and evidence links.
`crates/day/src/pm_text.rs` holds the plain-words helpers of the PM update.
`content_checks_for` in `pm_checks.rs` now reads a day with done rows.
`day send` keeps its empty-day call.
No route calls the new parts yet.

- **Hypothesis**: these parts can live in the library and give Python's output.
- **Measurement**: `cargo test --locked -p careerbrew-day --test log_parts` on hosted Linux.
- **Success**: 8 of 8 tests pass, with 0 differences from Python's recorded values.
  `uv run python tests/oracles/record_day_log.py` records the values from the pinned Python.
  Where Python raises, Rust returns an error.
- **Pivot**: 1 or more differences keeps the part in Python only.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Day log view, detail rows and promise view (#1073, 2026-12-22)

`crates/day/src/log_detail.rs` holds the Done and Plan detail rows, the owner notes and the PM line.
`crates/day/src/promises/view.rs` holds the sent promise view and its report lines.
The caller passes the planner's workday test and the live session projects.
No route calls these parts yet.

- **Hypothesis**: these parts can live in the library and give Python's output.
- **Measurement**: `cargo test --locked -p careerbrew-day --test log_detail` on hosted Linux.
- **Success**: 5 of 5 tests pass, with 0 differences from Python's recorded values.
  `uv run python tests/oracles/record_day_log.py` records the values from the pinned Python.
  Rust hands a task id that is not text back to Python.
  A route must pass the promise view through `public` for a reader who may not see business text.
- **Pivot**: 1 or more differences keeps the part in Python only.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Day log view, PM report (#1073, 2026-12-22)

`crates/day/src/pm_report.rs` holds the PM lines, the owner notes and `pm_report`.
The caller passes the day dict, the settings, the ranked projects and the workday test.
It writes the shown draft, as Python does.
`build` and `_signals` stay in Python, and no route calls these parts yet.

- **Hypothesis**: the report can live in the library and give Python's output for a given day dict.
- **Measurement**: `cargo test --locked -p careerbrew-day --test pm_report` on hosted Linux.
- **Success**: 1 of 1 test passes, with 0 differences in 7 recorded cases.
  `uv run python tests/oracles/record_day_log.py` records the values from the pinned Python.
  Where Python raises, Rust returns an error.
  Rust also hands back two labels renamed alike when their notes differ.
- **Pivot**: 1 or more differences keeps the report in Python only.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Receipt-backed promise reads (#291, 2026-12-14)

- **Hypothesis**: Checking the committed sent receipt under the day and feed locks lets Rust serve both promise outcomes and stats for current observations. At b1c19f36d both handlers refuse these records (0/2 in step_rust17.rs).
- **Measurement**: Run `cargo test --locked -p careerbrew-cli --test step_rust17` on hosted CI. Compare output, exit code, files and events against Python for current, stale, edited and owner-entered records.
- **Success**: 2/2 handlers serve the supported cases with 100% parity, 0 stale proposals and 0 extra writes.
- **Pivot**: At 1 mismatch or 1 stale proposal, keep the affected input on Python and revise the receipt reader.
- **Anchor**: [Python sent-day binding and revision check (2026)](../src/careerbrew/day/pm_learn.py#L151-L165).

The existing native `work promise outcomes` and `work promise stats`
handlers can read current observations and accepted decisions. They check
the exact receipt, retained message and saved text against the binding.
Each invocation reads a revision once per source day, under the sent-day
lock followed by the feed lock. Missing locks, unsupported records and
stale decisions that may need resolution go to Python. This slice leaves
promise writes, production routing and retirement decisions unchanged.

#### Encrypted day handoffs (#929, 2026-12-15)

- **Hypothesis**: The existing vault can read, update and reseal both handoff actions without exposing the handoff text. At 7a036b661 Rust refuses both encrypted writes.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test step_rust16 day_handoff`. Compare decrypted synthetic handoffs, statuses, events and file inventories directly and through the console script.
- **Success**: 2 of 2 actions match Python with 0 plaintext records and 0 fallback attempts after a write.
- **Pivot**: Keep the affected action on Python at 1 discrepancy or leak.
- **Anchor**: [Python handoff records (2026)](../src/careerbrew/day/handoff.py).

#### Watch source checkpoints (#929, 2026-12-15)

- **Hypothesis**: A Rust cycle with per-source checkpoints can retain successful results when another account fails. At 7a036b661 the watch adapter cannot run a cycle.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-day watch::` and `heavy-run cargo test --locked -p careerbrew-cli --test step_rust23` with synthetic sources, a fixed clock, a prior mail failure, a pause and a repeat.
- **Success**: 100% of expected cursors and counts agree, 0 duplicate results and 0 source calls after pause.
- **Pivot**: At 1 lost checkpoint, duplicate row or early retry keep the cycle on Python.
- **Anchor**: [Python cycle (2026)](../src/careerbrew/day/watch.py#L327-L381).

#### Stored cycle, plan and log records (#929, 2026-12-15)

- **Hypothesis**: Reusing the focus planner and day results reader lets native commands report a populated day without printing business text. At 7a036b661 the handlers refuse current log generation, planning around stored tasks and cycle status with results.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test step_rust16 --test step_rust18 --test step_rust23 --test step_rust28c`. Compare output, status, files and event rows with Python directly and via console dispatch.
- **Success**: 100% parity on supported records, 0 private titles in restricted output and 0 fallbacks after writes.
- **Pivot**: At 1 mismatch, privacy leak or duplicate event, keep the affected path on Python.
- **Anchor**: [Python daily commands (2026)](../src/careerbrew/cli.py#L2631-L2748).

Handoff edits keep the stored record encrypted. A lock or save failure
ends the invocation without starting a second writer.

A task-only day can reuse the focus planner for `day plan`, `day next`
and `day log`. The suggestion keeps a saved reason and logs the task id
without the title. If a write fails after a plan save, the command exits
with an error. Re-running the command in Python could repeat the write.

`day watch status` reads the last cycle and today's result counts. The
cycle component checkpoints each source independently and keeps the last
successful mail window across partial failures. The CLI still uses Python
for live cycles until the work-day and change providers pass together.
Keep the 25 assertion sources for the full comparison.

#### Native watcher loop (#1421, 2026-12-22)

- **Hypothesis**: With a native loop, a quiet work day starts Python only for steps that are not native yet, and the log names them.
- **Measurement**: `cargo xtask python-need`, rows `watcher,*`, and the Python starts in 20 scripted turns (`cargo test --locked -p careerbrew-cli --test watch_loop`, hosted CI).
- **Success**: 3 watcher rows are native by 2027-01-06, with at most 1 Python start per turn.
- **Pivot**: More than 5 Python starts in one turn. Then port the steps that cause them first.
- **Anchor**: [Fowler (2024), Strangler Fig](https://martinfowler.com/bliki/StranglerFigApplication.html).

`day watch on` now starts `careerbrew-native __day-watch`. The loop keeps
Python's lock, signals, interval rules and code reload, and it also stops
cleanly on SIGINT. A turn runs in Rust in the homes the native start serves,
with no planned task or goal and no result today. Any other turn is one
`python -m careerbrew.day.watch --turn` process, and `logs/watcher.log`
names its steps. The Monday-to-Friday rule stays as in Python (#819).
That child keeps the watcher's lock, so a killed loop cannot leave two cycles
running. A reload starts the binary on disk only when it answers
`__day-watch --probe`. To go back to an older build, run
`careerbrew day watch off`, change the build, then `careerbrew day watch on`.
If the loop is killed during a Python turn, `day watch on` says "already
running" until that turn ends: run `day watch on` again after it.
A Python turn is stopped after 45 minutes. A stop signal waits for the turn to
end, as in Python's loop, because a cut cycle could leave half of its writes.
A control signals only the pid in `day/watch.loop.lock`, which the live loop
keeps locked (#1498).
`logs/watcher.log` says `watcher: paused` at each paused pass, and says when a
stop is waiting for a running step.
The census counts the watcher as native only after a whole cycle of its own.
`day watch on` hands over before any write when the native clock gives no
answer (no saved zone, no `TZ`, and a plain-file `/etc/localtime`).
At this step, 2 of the 3 watcher rows were native. The signed-plugin home
still started Python. `tests/oracles/day_watch_loop.py` records the
expected answers.

#### Configured watcher turns (#1472)

- **Hypothesis**: A quiet configured home can complete watcher turns without starting Python.
- **Measurement**: Run `cargo xtask python-need` for `watcher,*` and `start,*`. Count starts and completed cycles with `cargo test --locked -p careerbrew-cli --test watch_loop`.
- **Success**: The signed-plugin watcher row is native, and 20 configured turns complete with 0 Python starts.
- **Pivot**: If more than 2 of the 6 sources still need Python in the quiet configured fixture, keep one Python process per turn.
- **Anchor**: [Fowler, Strangler Fig](https://martinfowler.com/bliki/StranglerFigApplication.html).

Bare `careerbrew`, `day watch on` and the web app's Turn on control can start
the same native loop. If two requests start it together, the process that
holds the loop lock records its PID. `day watch once` runs one eligible cycle in Rust even
outside work hours or with the watcher off. It records the same checkpoints
and cycle stats without sending the loop's plan or next-step notices.

Quiet homes with empty source lists and terms-only plugins can use the
native cycle. It reads the offline snapshot through the native
`changes check` implementation. A changed snapshot, active source or
unsupported plugin sends the whole turn to one Python process before the
first checkpoint. When a web or Python launcher starts the native watcher,
it names its checkout so the watcher can verify its snapshot inputs.
Python can still start the loop if the checkout, native build or clock
zone is unavailable.

#### Watcher turns with tasks, goals or results (#1665)

- **Hypothesis**: Running the task, goal and result steps in Rust removes the Python start from a turn in such a home.
- **Measurement**: Python starts in 20 scripted turns for each input: `cargo test --locked -p careerbrew-cli --test watch_loop` (hosted CI).
- **Success**: 0 Python starts for each of the 3 inputs, with the same files as the recorded Python answers.
- **Pivot**: One of the 3 inputs needs a source with no native command: port the other two and keep that one on Python.
- **Anchor**: [Fowler, Strangler Fig](https://martinfowler.com/bliki/StranglerFigApplication.html).

A turn in a home with `work/tasks.yaml`, `goals.yaml` or results of today
runs in Rust. It runs the same sources as the quiet cycle, then the inbox and
the day log, the day's plan and the next step. `tests/oracles/day_watch_loop.py`
records Python's answers for tasks, a goal, results, tasks with a matching
result, and an empty goal.

A results file of an earlier day (`day/<date>.jsonl`) does not stop a native
turn (#1835). No turn reads it. The oracle records such a home with and without
tasks.

One Python process still runs the whole turn, before the first write, in these
cases.

Any turn:

- a project file (`work/projects.yaml`), or a configured connector;
- a sent update or its receipt of today or yesterday (`day/pm-sent-*`);
- a plugin that does more than add redaction terms;
- a setting or example file the cycle does not serve;
- any file the native day log or `day next` does not serve;
- in a home with no tasks, goals or results: stored evidence, feed events or
  rules, connectors, notification records or signal resets, whether or not
  today's log exists;
- a goal with an unquoted date, passed or not, because `day next` does not
  serve it (#1995).

Only the turn that builds today's log (the log is missing, or the cycle adds a
row):

- a proposed task that no agent added, or whose id is not `t` and digits, or
  with no text title or `why`;
- a recorded impact that is not a mapping, which Python cannot read;
- a recorded impact with a result, when its `evidence` is not a list of text or
  its task has no text title;
- three or more skipped inbox questions while the turn has a question to ask;
- a plugin suggestion in `day/suggestions.jsonl`.

A task an agent added gets its plan proposal, a recorded impact answers the
impact question of the row it names, and a goal list with only passed, quoted
dates gets a new goal proposal (#1835).
Accepted, dismissed and answered inbox items stay as they are beside all of
these, so a turn after one accepted proposal is still native (#1835).
#### Daily job scan, kept records and weekly numbers (#1835)

With `jobs_scan_daily: true` the native turn runs the career-ops scan once a
day, records its counts in `jobs/daily-scan.json` and says how many postings
are new, as `career_ops.daily_scan` does. A damaged record hands over.

A work turn also serves the records a home in daily use keeps:
`work/evidence.jsonl`, `work/feed/events.jsonl` and its originals,
`work/feed-rules.yaml`, an empty `work/connectors.yaml`,
and `day/notifications.json`. It checks each one
before its first write and hands over for another shape:

- an evidence row with no text `id` or `title`, or no `at` with a zone;
- an evidence row of today that today's results do not hold yet (Python's
  evidence source adds it, so this is one hand-over for a new row);
- two evidence rows with one `id` (Python keeps the last);
- a feed event with no text `id`, or an `agent_analysis` that is not a review;
- a feed event marked as evidence that `work/evidence.jsonl` does not hold in
  the form Python writes: a new one, a changed title or source, or an older row
  without `feed_source` (Python's evidence source writes it);
- a feed event whose `source`, `channel` or `from` is not text, or a notice
  whose `ref` or `refs` is not text;
- a feed rule Python does not take, such as a `personal` or `evidence` that is
  not true or false;
- a notification list of another shape;
- for the done-elsewhere check, an evidence row with no `kind`, or a `pr` or
  `jira` row whose `id` has another form;
- a note in the evidence whose `impact` is not text.

The inbox merge of a turn offers the work feed's proposals, as `day inbox`
does: a task for each reviewed ask that is still open, and a feed rule after
three not-ask marks (dismissed `feed:` notices count) or three personal marks
from one channel or sender that no rule of yours covers.

The inbox merge of a turn hides or marks a plan proposal that is done
elsewhere, as `day inbox` does, and asks no impact question that a note
answers.

The inbox merge of a turn reads `day/signal-resets.json`, so a reset signal
weighs as in Python. A file of another shape hands over.
A `start` in a used home weighs the resets the same way, and
`day watch once` reads the file in a home with no work.

With `metrics_share: true` a turn that rebuilds the day log writes the week's
numbers file once, with the same builder as `metrics weekly`.

Rare differences from Python remain. A scan receipt with `NaN` reads as no
receipt, an `added` past 64 bits gives no notice, output that is not UTF-8 and
an unwritable numbers folder record another error name, and old scan rows with
an odd `day` are kept. When the inbox or the day log write fails,
Python records `day.source.error` and finishes the turn. The native turn stops:
no notice, `day.cycle` event, plan or next step. The log names the step, and the
next turn tries again (#2040).

An edited `settings.yaml` is normal use. A missing setting reads as its
default, as `config get` does, so `{}` or one `timezone` line is served. The
turn also serves the settings no turn reads (web server, tutor and indie day).
It hands over for another key, for `work_start` or `work_end` that is not
`HH:MM`, and for a switch or number of another type.

`day watch once` still runs only the quiet cycle.

Broken saved files (#2083): the turn, and `day watch once`, also hand over
before the first write for these shapes, which Python stops on or reads in
another way:

- `day/<today>.jsonl`: a row that is not a map, a row with no `id` or with a
  list or map as its `id`, or a `title` that is not text;
- `work/feed/originals.jsonl`: a row with no text `id`;
- `work/tasks.yaml`: a task whose `id` is not text (a date is written another
  way), or `links` that are not a list of text or maps;
- `goals.yaml`: a `long_term` that is there and is not a list of maps. An empty
  `long_term:` line hands over too, because Python stops on it;
- `day/cursors.json`: a mail `last_good` that is not a time as the watcher
  writes it;
- today's `day/plan-<date>.json`: no `schedule` or `meetings` list, which
  Python builds again.

A line that is not JSON hands over too. Some of these, such as a number as a
result title, cost only time.

A `day/watch.json` with a `version` or `pid` that is not a whole number, or that
is not a map, ends the native watcher with "cannot read or write the watcher state"
before any write. Python reads some of them (`version: "2"`).

#### `day inbox` in a used home (#1835)

`day inbox` runs in Rust in the census `used` home. It reads the settings keys
the inbox never uses, a `work/sources.yaml` with no Jira source, saved goals,
unread notifications, decided items and `work/projects.yaml`. It asks where
the notes of each project tree go, as Python does.

It still hands over with feed rules, connectors or signal resets. The
`day.inbox` rows of `config/handover-ledger.csv` name the other cases.

It also hands over, before any write, each saved shape Python stops on (#1835):

- `work/projects.yaml`: a project that is not a map or has a name that is not
  text; a project, archived or not, with no `sources` list of maps with a text
  `ref`, a `parent` or `memory` that is not text, or `tasks` that are not a
  list; on a project that is not archived, any `proposed` but an empty list;
- `work/sources.yaml`: a file that is not a map, or `sources` that is null or
  text;
- `goals.yaml`: a `long_term` that is not a list of maps, or any queue entry
  that is not a map or has a date that is not text;
- `day/notifications.json`: an item that is not a map;
- `settings.yaml`: a `project_priority` that is a number, `true` or a date;
- `work/evidence.jsonl`: a row that is not a map, a `title` that is not text,
  `tags` that are not a list of text, or an `at` that is not a time with a
  zone;
- `work/tasks.yaml`: a recorded impact Python cannot read.

A source `kind` or a dismissed notification `key` that is not text also hands
over. Python answers some of these shapes, such as a number as a `ref`, so
they cost only time.

The watcher shares the `goals.yaml` rule.

#### Native promise add (#291, 2026-12-15)

- **Hypothesis**: The native `work promise add` can write the new promise
  record itself, as `promises.add` and `projects.add_promise` do. At
  912014984 it serves only the errors and refuses every valid add (4 of 4
  valid cases in `step_rust16.rs` refuse).
- **Measurement**: Run `cargo test --locked -p careerbrew-cli --test step_rust16`
  on hosted CI. Compare stdout, exit code, event rows, the file list and the
  saved `work/projects.yaml` with Python, direct and through the console
  script. Mask only the new random `incarnation_id`.
- **Success**: All 30 runs match: 9 add forms with existing records, and 7
  forms in each of 3 more homes (empty, a second add of the same text in one
  second, a non-UTC zone). Each new identity is a fresh uuid4, and existing
  records keep theirs.
- **Pivot**: At 1 mismatch, send that form back to Python and fix the record
  builder.
- **Anchor**: [Python `promises.add` and `projects.add_promise` (2026)](../src/careerbrew/work/promises.py#L206-L224).

The native handler serves adds in a plaintext data folder whose
`work/projects.yaml` is what `safe_dump` writes back. Any due day must be a
plain `YYYY-MM-DD`. It takes the project-file lock, reads the file again
under it, then picks the name. Python picks the name from a read before the
lock. Python's `add_promise` then refuses a name another writer took in
between. Reading under the lock leaves no such gap. Other due forms
(`20261123`, a week day), sealed folders and files in another shape still go
to Python.

#### `day inbox` with `inbox_expire_done` set (#2181)

A `settings.yaml` that sets `inbox_expire_done` to `true` or `false` no longer hands over.
With it on, the check of what is done elsewhere now also covers plugin suggestions and assigned tickets.
Before, the native inbox kept a done plugin suggestion open while Python hid it.
A value that is not `true` or `false` still uses Python.

- Hypothesis: the setting needs no Python.
- Measurement: `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites=step_rust13`.
- Success: 0 differences from Python with the setting absent, `true` and `false`.
- Pivot: 1 difference that 2 fix rounds do not remove; then a home with the setting keeps its handover.
- Anchor: Feathers, "Working Effectively with Legacy Code", 2004.

#### Populated inbox and task writes (#929, 2026-12-15)

- **Hypothesis**: Reusing task suggestions during regeneration and matching evidence to the requested action lets Rust refresh a populated inbox. The handler at 7a036b661 refuses every home with a task file.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test step_rust13` on synthetic task, evidence and inbox stores. Compare output, saved files, events and exit code with Python directly and through console dispatch. Force an inbox write failure after the task save.
- **Success**: 100% agreement on supported inputs, 0 duplicate tasks and 0 automatic closures on weak evidence.
- **Pivot**: At 1 mismatch, duplicate or mistaken closure, keep the unverified input on Python and revise the merge.
- **Anchor**: [Python inbox merge (2026)](../src/careerbrew/day/inbox.py#L385-L420) and [completion evidence (2026)](../src/careerbrew/day/done_elsewhere.py#L159-L200).

The inbox refresh reuses the proposal built by `work task` in plaintext
and encrypted homes.
It checks pull request references in a task title, links and reason.
A matching merge can expire a request to merge. A reference only in the
reason can suggest completion. It cannot expire the request. The owner
can reopen an item and keep it. A review by the owner counts only after
the request. Only the latest CI run for a reference counts. Grouped
suggestions and feeds with owner decisions stay on Python. After a task write starts,
an error ends the command so a second handler cannot append the same task again.

Python and Rust writers hold `work/.tasks.yaml.lock` from the task read
through the save (#810). This includes tasks added or accepted from
notifications. Writers allocate IDs above the highest numeric
`t` suffix. When both locks are needed, take the inbox lock first.
A late inbox decision cannot reopen a completed task. Both web servers
ignore the empty task lock when computing `/api/changes`. Saving
`tasks.yaml` still changes the version.

#### Sent promise histories (#291, 2026-12-15)

- **Hypothesis**: Replacing the one-bullet fixture writer with a project transaction preserves every prose promise and its receipt across edits and replays. At `b22bfec81` the component covers 0 of the 2 PM outcome fixtures. Its five-case Python baseline over 30 runs on macOS arm64 had CPU p95 825396 µs and peak RSS 81723392 bytes.
- **Measurement**: Run `heavy-run --exclusive cargo xtask migration baseline --step rust-17`, `heavy-run cargo xtask migration verify --step rust-17`, `heavy-run --exclusive cargo xtask migration measure --step rust-17 --pairs 30` and `cargo xtask migration decide --step rust-17` on the expanded workload. Compare project records after validating random identities and binding observation revisions to the exact saved day. Count replay writes.
- **Success**: Both fixtures agree with Python for 100% of cases with 0 duplicate records, idle writes or privacy violations. Paired CPU p95 and peak RSS must each stay within 1.10 times Python in both regimes.
- **Pivot**: At 1 mismatch, unintended write or leak, or either ratio above 1.10, hold activation and revise the transaction.
- **Anchor**: [Sent promise observations and replay rules (2026)](../src/careerbrew/day/pm_promises.py#L256-L336) and [project sync (2026)](../src/careerbrew/work/projects.py#L817-L862).

The component reads the configured workweek for each invocation. It takes
the project lock under the sent-day lock and saves only changed records.
The new differential phase compares ten synthetic histories, including
an edit and reversal, a manual closure and a skipped workday. This writer
accepts ASCII prose in a promise-only store. Links, project matching and
other text stay outside its measured scope. No CLI dispatch changes.

**Additional prediction before the decision and handoff cases.** Both
actionable states (done and moved) should match Python after acceptance,
with zero successful replays or accepts after a source edit. Both handoff
views should agree on every item with zero live text in the restricted
view. Use the same measurement and hold on any mismatch. Compare the
decision revision against the saved binding before masking the random
value. See [acceptance (2026)](../src/careerbrew/work/projects.py#L965-L984)
and [live handoffs (2026)](../src/careerbrew/day/handoff.py#L123-L130).

The synthetic component now applies confirmed done and moved decisions.
It holds the sent-day and feed locks while it checks the receipt and
takes the project lock. It checks the proposal again against the current
project before saving. The handoff removes manual duplicates by tracked
link, including closed promises. The restricted view omits live text.
The CLI still requires the existing owner confirmation. Resolution of
stale decisions and activation of the full writer remain separate work.

#### Sent promise identities and parents (#929, 2026-12-15)

- **Hypothesis**: Folding prose separately from URL targets and matching only unambiguous active parents lets Rust reproduce Python's linked and Unicode promises. At 7a036b661 the writer refuses all three inputs (links, Unicode and ordinary parent projects).
- **Measurement**: Run `heavy-run cargo xtask migration verify --step rust-17` on synthetic histories and `scripts/migration-records.sh run rust-17 30 "$out"` on the same revision. Compare project rows, live and restricted handoffs, replay writes and privacy controls.
- **Success**: 100% agreement for all three inputs, 0 wrong parents, duplicates, idle writes or leaks, and cold and warm CPU p95 and peak RSS ratios at most 1.10.
- **Pivot**: At 1 mismatch, extra write or leak, or any ratio above 1.10, retain Python for the transaction and revise the adapter.
- **Anchor**: [Python PM identity and project rules (2026)](../src/careerbrew/day/pm_promises.py#L57-L228) and Kalibera and Jones (2013), doi:10.1145/2464157.2464160.

#### Corrected PM decisions (#929, 2026-12-15)

- **Hypothesis**: Binding a correction to the current receipt, all matching projects and a possible replacement will let the native writer apply 3 of 3 choices once, up from 0 at 7a036b661.
- **Measurement**: Run `heavy-run cargo xtask migration verify --step rust-17` against corrected done and moved histories. Compare history, status, due date, replacement projects, replay and write counts. Validate prior revision identity before normalizing it.
- **Success**: 100% parity for keep, reopen and drop, 0 repeated writes or stale accepts, and CPU p95 and peak RSS ratios at most 1.10 over 30 pairs.
- **Pivot**: At 1 disagreement, duplicate or leak, or a ratio above 1.10, hold activation and correct the transaction.
- **Anchor**: [Python PM decision resolution (2026)](../src/careerbrew/work/projects.py#L958-L1039).

#### Terminal confirmation for PM outcomes (#929, 2026-12-15)

- **Hypothesis**: Sharing the real terminal for confirmed promise decisions lets the native adapter require both terminal streams and an explicit yes. At 7a036b661 it refuses every confirmed call.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test step_rust17`. Compare status, stdout, events and saved files with Python, direct and via console dispatch, in a synthetic terminal and with pipes.
- **Success**: Both dispatch paths match Python for 100% of tested requests with 0 unconfirmed writes and 0 fallbacks after mutation.
- **Pivot**: At 1 mismatch, retain Python dispatch for the affected transaction until corrected.
- **Anchor**: [Python owner confirmation (2026)](../src/careerbrew/cli.py#L3272-L3278).

#### Shown PM drafts and events (#929, 2026-12-15)

- **Hypothesis**: The component can learn a manually recorded draft and emit the same content-free counts as Python. At 7a036b661 native dispatch serves 0 shown drafts.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test step_rust17` with direct and console dispatch. Compare output, records, history and event fields after masking the random project identity and validating its shape.
- **Success**: 100% agreement for shown drafts and replays, 0 private event values and 0 duplicate promise events.
- **Pivot**: At 1 discrepancy keep the affected input on Python.
- **Anchor**: [Python sent draft handler (2026)](../src/careerbrew/cli.py#L1898-L1911).

The sent-day writer folds prose separately from each link. It keeps the
URL path, query, fragment, user info and zone case. A project link must
match an active source or a ranked project. Repository matches use the
configured provider origin. A name in the remaining prose can identify
a project when the links and ranking give no match. A tie leaves the
promise without a parent.

A correction binds the choice to the receipt revision, original project,
matching projects and possible replacement. The writer checks the project
snapshot again under the project lock before it saves the resolution.
The synthetic histories exercise keep, reopen, drop and a moved decision.

The CLI passes the actual terminal streams through for a confirmed
`work promise accept`. Both streams must be terminals. A display flag
alone cannot authorize a decision. The plaintext adapter checks the
receipt and rechecks the projects under lock. The sent draft handler
saves a shown draft and learns from it under the same sent-day lock.
A changed set of promises emits one count. The CLI uses its PyYAML serializer under the project lock so
the next read can validate the saved form. A replay emits no promise
event. Confirmed corrections use the same receipt-bound writer. Python
retains unsupported stores. Keep all 25 assertion sources until their native coverage passes.

#### Daily results on a terminal (#1561, #303)

`day results --show` prints titles on a UTF-8 terminal without a plugin.
The Rust handler sorts by instant, keeps undated rows first and displays the
configured local time. A pipe without a policy grant shows only counts.
Ambiguous or nonexistent local times, local dates outside years 1 to
9999 and unfamiliar timestamp formats go to Python. Hosted CLI checks
must show the two repeated hours in instant order, issue one warning for
an invalid machine zone and create the day folder on a successful read.
A terminal handover prints only the unsupported route and emits no events.
Any difference keeps the change out of the train.
The [command tests](../crates/cbcli/tests/step_rust17.rs) cover #334.
They also check that an open question in JSON and a PM label cut on two
days produce hidden output on a pipe and go to Python on a terminal.
The machine zone test supplies Toronto for `TZ=:` and requires 03:00
for 08:00 UTC on November 20, even on a UTC runner.

- **Hypothesis** — Rust can display result titles in local time on a permitted terminal while a pipe keeps them hidden.
- **Measurement** — Run the day results checks in hosted `native-cli`. Compare the five #334 time examples, rows with mixed offsets, missing or malformed dates, and the same rows on a pipe.
- **Success** — All five times match. Two different offsets sort by instant. Both undated rows stay visible on the terminal, zero titles appear on a pipe and one Python test file retires.
- **Pivot** — Keep Python coverage for any wrong order, lost row, leaked title or unexpected refusal.
- **Anchor** — [Python daily results command](../src/careerbrew/cli.py) at `011bda764` (2026).

#### Reading a linked sealed results log (#1608, #303)

The Python fallback reads result logs with key creation off (#1623).
The native replay in `step_rust17` and the live Python and launcher tests
in `parity` share a fixture with linked, sealed files.
The same reader covers compact dates, links to individual logs and `day watch status`.
The hosted terminal comparison checks the launcher and forced Python with a missing key and with the original key.

The Python and Rust key providers check linked files and directories before
creating a key (#1653). They visit each device and inode pair once, read only
the seal header and leave the backup and rewrite walks unchanged. A sealed
temporary file also prevents a replacement key. The two native key callers
share [the scan](../crates/vault/src/keyfile.rs).

A dated count reads the chosen log without loading the clock settings.
Showing local times still needs the settings. Watcher status hands over
if Rust cannot read them. The launcher then reports a missing key.

- **Hypothesis** — A results read that cannot create keys preserves a linked log when the original key is missing.
- **Measurement** — Run the linked log regression in `step_rust17` on hosted `native-cli`. Check the key path, log bytes, terminal output and exit before and after restoring the key.
- **Success** — Zero replacement keys, zero log changes and zero title disclosures without a key. One successful read with the original key.
- **Pivot** — Stop before a second reader can create a key if any check fails.
- **Anchor** — [Vault reader and key creation flag](../crates/vault/src/store.rs) at `2dfd133e6` (2026).

### rust-18: Port evidence, promotion, standup and work profiles

- **Depends on:** `rust-09`, `rust-11`, `rust-17`.
- **Boundary:** career evidence and local report content.
- **Change:**
  - Port evidence mapping, ladder grading, promotion documents, the standup
    proof gates and talking-point bullets.
  - Keep the real source state and the business-data rules.
  - Keep the current HTML and CSS look and the browser code.
- **Inputs:** `src/careerbrew/work/evidence.py`, `ladder_grade.py`, `promo.py`,
  `standup.py`, `linkedin.py`; the standup fixtures (owner map).
- **Outputs:** native evidence and report builders.
- **Gate:** 100% of evidence, standup and report contracts agree; 0 unsupported
  claims, missing proof or unsafe HTML.
- **Component pre-registration (2026-11-27):** source base
  `fc24028fede8899426aa1c6e26ef3ed9354d1f46` (the rust-15 branch, PR 233). The
  first slice registers `target/release/career-component` for a four-case real
  Python differential workload (`tests/oracles/rust18.py`): evidence auto-tags,
  notes and forget; the promotion assessment, gaps, ladder validation errors
  and the promotion document; ladder grading and graded evidence; and the
  LinkedIn block with its public scrub. Models are off (the fallback text) and
  no plugin is installed. Production routes, native routes and shipped crates
  stay unchanged.
- **Prediction:** every case agrees byte for byte; semantic write maps,
  per-phase write counts and write-operation receipts agree; the planted extra,
  missing and duplicate write controls are rejected; native process-tree
  CPU-time p95 and peak RSS stay at or below 1.10 times Python baseline B. Any
  disagreement, accepted plant, privacy leak or ratio above 1.10 B keeps
  Python.
- **Measurement:** `heavy-run --exclusive cargo xtask migration baseline --step rust-18 --python "$PWD/.venv/bin/python" --out <new-absolute-baseline>`;
  `heavy-run cargo xtask migration verify --step rust-18 --python "$PWD/.venv/bin/python" --out <new-absolute-verify>`;
  `heavy-run --exclusive cargo xtask migration measure --step rust-18 --python "$PWD/.venv/bin/python" --pairs 30 --out <new-absolute-measure>`;
  `cargo xtask migration decide --step rust-18` over the same-revision records;
  `CAREERBREW_ALLOW_LOCAL_TESTS=1 heavy-run cargo test --locked --offline -p careerbrew-xtask --test rust18`.
- **State (2026-11-27):** component slice 1 only. A local verify passes 4/4 with
  zero violations, and the three planted write controls produce `keep-python`.
  Baseline and measure: pending the batched hosted run (owner decision
  2026-11-27). The standup report (`standup.py`, its proof gates, talking
  points, page and `tests/fixtures/standup/`), the evidence collectors, ladder
  import, the CLI handlers and their test-file assertions are later slices.

#### Standup reports on saved work (#292, 2026-12-14)

- **Hypothesis:** On base `b1c19f36d6979319d2ced9f337d9b255492357c5`,
  the native command only builds empty reports. Reading saved evidence,
  feed events and current notes in Rust will let it report real updates
  without changing the proof gate or exposing titles to agents.
- **Measurement:** Run `cargo test --locked -p careerbrew-cli --test step_rust18`
  on hosted CI. Compare the Python and native commands in synthetic homes
  with the same pinned clock, including the proof and extra action from
  `tests/fixtures/standup/`, mixed verdicts, duplicate work, personal work
  and HTML metacharacters. Use the existing CLI harness normalization only.
- **Success:** 100% agreement on output, exit status and resulting files,
  including page bytes. Zero leaked titles, unsafe markup or unproved rows
  in gated reports. Keep the existing resource limit of 1.10 times Python
  CPU p95 and peak RSS in paired measurements.
- **Pivot:** One mismatch, privacy failure or ratio over 1.10 blocks the
  affected case. Keep Python for inputs without a safe native comparison.
- **Anchor:** [US-95](user-stories.md#us-95-my-standup-carries-only-real-updates-each-backed-by-a-check-made-right-before-it)
  and Kalibera and Jones (2013), [Rigorous benchmarking in reasonable time](https://doi.org/10.1145/2464157.2464160).

**Input transaction prediction (#292).** From `32c9367a7`, serving JSON
files for rows, talk, extra and proof in the same invocation should match
Python on 100% of the new `step_rust18` fresh-input cases. Compare the
same observations as above, including the saved records and event order.
One disagreement or one write on refusal keeps that input on Python.
Anchor: the US-65 and US-95 input contracts (2026).

The existing native route now rebuilds standup pages from saved rows,
evidence, feed events and current notes. It checks every proof on each
build. The page keeps the Python styles. The CLI sends counts and failure
reasons to agents, with no row titles or quotes. JSON files for rows, talking points, extra actions and proof checks are
validated before saving either record. Python still handles stdin, non-JSON
input, terminal output, expired-note cleanup, offset changes and unsupported
records. This does not retire Python or change the route list.

#### Standup windows and speaking notes (#303, #200, #307)

**Hypothesis.** Rust can preserve the comparison date, the report rows and
the spoken bullets, including the repair hint for invalid notes.
**Measurement.** Run `cargo test --locked -p careerbrew-cli --test standup_contracts`
and compare the 16 examples from the two Python suites.
**Success.** Match all six clock readings and all six input refusals.
Keep three separate items in HTML and exclude a row without proof.
Retire two suites.
**Pivot.** Keep a suite on any lost assertion, changed date, missing hint,
or extra published row. Publishing on a live cycle stays out of this check.
**Anchor.** The [W3C HTML 5.2 list specification](https://www.w3.org/TR/2017/REC-html52-20171214/grouping-content.html#the-ul-element)
(2017) defines list items as separate elements.

`crates/cbcli/tests/standup_contracts.rs` checks the report window through
the native command. It checks note validation, evidence, proof failures
and rendered sections through the report builder. The parser returns a
repair hint. The CLI still sends invalid input to Python for the full
diagnostic. The separate live publishing tests remain in Python.

#### Impact, mail fields and feed reviews (#303)

**Hypothesis.** Rust tests can hold the behavior of four of five older Python
suites on the paths the native code serves.
**Measurement.** Run `cargo test --locked -p careerbrew-cli --test python_ports_303`.
**Success.** Every ported check passes.
Python still runs in two of these cases: a mail scan with mail accounts, and the ask list with stored events.
**Pivot.** Keep a Python suite while Python still runs any of its code.
**Anchor.** [Rust 1.83 tests](https://doc.rust-lang.org/1.83.0/book/ch11-03-test-organization.html)
(2024) puts each file in `tests/` in its own binary.

All five Python suites stay, because Python still runs for the inputs the
native command refuses. These parts have no native form to test:

- The privacy eval in `evals/run.py` (#1123).
- The impact question and feed proposals in the inbox.
- The feed ask list in the web server.
- The count of suggestions not shown.

The review port found a Rust bug: a new ingest or retriage dropped the stored
agent review. The Rust code now keeps it, as Python does.
The Rust ask reader also ignored that review. The review now decides whether
an ask is open, and gives its title and project, as in Python.

### rust-19: Port job search, interview prep and public research

On corporate machines, the job, prep and interview commands in `rust19`
and the five search commands in `rust28f` return the role error in Rust
before the handler starts. They emit one `cli.error` event and exit 2.
Public research still goes to Python on that role (#1759).


- **Depends on:** `rust-08`, `rust-09`, `rust-12`, `rust-20`.
- **Boundary:** personal-role research and ranking.
- **Change:**
  - Port strategy, interview loops and prep gates. Job platform adapters,
    criteria, Want scores and LinkedIn alerts left careerbrew on 2026-12-03:
    career-ops scans, filters and scores jobs now (`docs/career-ops.md`).
  - `jobs.strategy` reads core topic readiness through `tutor.engine`.
    Its skill-gap list has been empty since PR #553 (issue 706).
  - Keep the corporate-role blocks, source terms and public-only research.
- **Inputs:** `src/careerbrew/jobs/`, `interview.py`, `prep.py`, `research.py`;
  the job-board fixtures (owner map).
- **Outputs:** native job search and prep.
- **Gate:** 100% of scoring, strategy and prep vectors agree; 0 corporate
  job-hunt access; 0 unapproved application or send actions.
- **State (2026-12-03):** slice 1 is retired. Its oracle compared the job
  boards, criteria, Want scores and LinkedIn alerts, and those Python modules
  are gone (career-ops covers them, owner decision 2026-12-03). The
  `crates/jobs` component, its `jobs-component` candidate, `xtask/src/rust19.rs`
  and the oracle went with them. The native CLI routes in
  `crates/cbcli/src/steps/rust19.rs` stay. Still to port: strategy, interview
  loops, the prep checklist and runs, research and the CLI handlers.

**Cached pay bands and career-ops commands (#302)**

On a corporate machine the native CLI refuses the six commands before
it starts Git, Node or npm. The message names the `jobs` policy and
the `cli.error` row names the command the person entered (#1762).
Personal `ops run` still uses Python to avoid replaying a script on exit 64.

- **Hypothesis**: Native cached pay bands and career-ops checks preserve the job-search guard, command output and checkout boundaries.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust19ops` against Python at 1c3718c4439ca235220f204453b908fc38e5e3c6 with synthetic checkouts, fake tools, fixed time and strict output, exit, file and event comparisons. Exercise a corporate home, a missing checkout, an installed mode, a skipped script, a pin mismatch and a cached band.
- **Success**: 6/6 actions serve the registered cases with 100% agreement, zero unexpected network calls or writes. Hosted CPU p95 and peak RSS each at most 1.10 times Python before final activation.
- **Pivot**: Leave any case with one mismatch or either ratio above 1.10 on Python.
- **Anchor**: Kalibera and Jones (2013), https://doi.org/10.1145/2464157.2464160.

**Installing the pinned dependencies (#302)**

- **Hypothesis**: A pinned checkout can install dependencies once, even when npm returns the native fallback code.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust19ops route302` with synthetic pinned checkouts and fake git, node and npm. Compare the launch count, child environment, output, exit, events and file state with Python at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a.
- **Success**: 100% agreement on success and failure with one invocation per install and zero network calls in the fixture. Keep the same 1.10 resource limits.
- **Pivot**: Any replay, file mismatch, changed exit status or resource ratio above 1.10 blocks rollout.
- **Anchor**: Kalibera and Jones (2013), https://doi.org/10.1145/2464157.2464160.

Native `jobs levels` reads saved bands. Native `ops coverage` compares
the pinned files, `ops status` checks an unconfigured scan, and `ops mode`
resolves individual prompts. Native `ops install` checks the tools and
the checkout pin before installing dependencies. An npm failure becomes
a CLI error, even for exit 64. Python still fetches missing checkouts.
Native `ops run` rejects unknown or skipped scripts and missing installs.
Python runs accepted scripts because they return the raw exit code and
64 could trigger a second run. Live pay lookups, language prompt sets
and scan history also stay on Python.

- **Chosen jobs (2026-12-14, issue 293):** `jobs.choose` and `jobs.unchoose`
  run native (`jobs_choose` and `jobs_unchoose` in
  `crates/cbcli/src/steps/rust19.rs`). They write the same
  `jobs/chosen.json`, print the same lines and log the same `jobs.choose`
  row as `strategy.choose` and `strategy.unchoose`. Before saving a choice,
  Rust rejects an unknown number, a number shared by multiple files, a
  report without a valid score, or an interview loop used in the last
  365 days. Each rejection prints Python's message and exits 1. The score
  parser and the cooldown calculation are shared with `jobs strategy`.
  The report ids come from
  `career-ops/reports/*.md` with the same heading rule as
  `career_ops.parse_report` (`_HEADS`, first 40 lines). Python still runs
  them for a report number that is not printable
  ASCII or holds a quote or a backslash, for a report file name outside
  ASCII or with a `.MD` case variant, for a `*.md` entry that is not a
  plain file, is not UTF-8, or holds another line break, control character
  or whitespace than a space or a tab, and for a `chosen.json` that is not
  a mapping or repeats a key. Parity: `jobs_choose_matches_python`,
  `jobs_choose_rejects_unusable_reports_like_python` and
  `jobs_unchoose_matches_python` in `crates/cbcli/tests/step_rust19.rs`.
- **Season strategy (2026-12-15, issue 906)**. `jobs.strategy` runs in
  `crates/career/src/strategy.rs`. It joins scored reports to
  saved picks, the application log, the tracker and its status history.
  It uses interview cooldowns, pass rates and core topic readiness to plan
  the season. The terminal lists report numbers and Want scores. The
  `--json` output and the two files include company names.
  The vault writes `jobs/strategy.json`. The Markdown plan stays in
  `out/strategy.md`. The `jobs.strategy` event records the phase and status.
  Python handles corporate and redaction inputs, ambiguous report formats,
  non-ASCII company names or tracker data, complex or repeated liveness
  checks, choices that need shell quoting, generated tutor items, and
  staff or team-specific settings. The native handler validates inputs
  before saving. See the `jobs_strategy` cases in
  `crates/cbcli/tests/step_rust19.rs`. Only `jobs.levels` in this route
  count still uses Python.
#### Proof intake (#302)

- **Hypothesis**: Native save and import append new JSON proofs once, preserve existing records and return the same counts and identifiers as Python.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust19intake route302` compares stdout, status, stored files and normalized events with Python at 1c3718c4439ca235220f204453b908fc38e5e3c6. Use a fixed clock, synthetic JSON and JSONL, and a mixed batch that must fall back before writing.
- **Success**: 2/2 actions agree on 100% of registered cases with zero duplicate or partial writes. Hosted CPU p95 and peak RSS each at most 1.10 times Python before activation.
- **Pivot**: Leave any case with one mismatch, an uncertain write or a ratio above 1.10 on Python.
- **Anchor**: Kalibera and Jones (2013), https://doi.org/10.1145/2464157.2464160.

Proof save accepts JSON lists and `proofs` wrappers. Import reads JSONL
files in name order. Both paths validate new claims and dated HTTPS sources
before one locked write. A possible merge, a file reference, a snapshot or
an unsupported field sends the entire batch to Python before any record changes.

- **Strategy prediction (2026-12-15, issue 906)**
  - **Hypothesis**: Native planning preserves Python's output, files and event
    for 100% of served synthetic cases with zero extra writes.
  - **Measurement**: `cargo test --locked -p careerbrew-cli --test step_rust19`
    and `grep -cE '^(jobs|interview|research|prep|mail)[^ ]* native$' config/native-routes.txt`.
  - **Success**: All direct and console comparisons pass, every refusal
    leaves files unchanged, and native routes rise from 16 to 17 of 18.
  - **Pivot**: Defer uncertain float or percent formatting to Python.
    Keep the route on Python at two or more mismatches.
  - **Anchor**: [Python strategy at the baseline](../src/careerbrew/jobs/strategy.py#L244),
    2026. Munafò et al. (2017), doi:10.1038/s41562-016-0021.

#### Proof queries and history (#302)

- **Hypothesis**: Native proof lists, grouped views, corrections and retirement preserve the public projection and history.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust19proofs` against Python at 1c3718c4439ca235220f204453b908fc38e5e3c6. Use strict synthetic homes, a fixed clock, normalized events and byte comparisons of output and plaintext files. Exercise retired and judged records, filters, invalid edits and redaction.
- **Success**: 4/4 actions served, 100% agreement, zero exposed claims, extra writes or lost history. Hosted CPU p95 and peak RSS each at most 1.10 times Python before final activation.
- **Pivot**: Keep cases on Python after 1 discrepancy or either ratio above 1.10.
- **Anchor**: Kalibera and Jones (2013), https://doi.org/10.1145/2464157.2464160.

Native `work proofs list` and the monthly and promo views show the
public fields on a pipe. Owner output and the LinkedIn scan stay on
Python. The native writer locks the records file, appends corrections
and retirement reasons to history, and skips unchanged records.
Unsupported field formats, redaction inputs, save and import still use
Python.

#### Job-switch report writer (#303, #487)

**Hypothesis.** A Rust helper can render the full ranked board and catch
an invalid study block at the same row as the Python writer.
**Measurement.** Run
`cargo test --locked -p careerbrew-reports --bin switch-report`.
Compare the helper with the writer at `5c878377e` on synthetic arrays,
including a blank stage, escaped text, and repeated round names.
**Success.** Preserve all nine ranked rows in their original group order.
Match every byte of the board, accept twelve valid weeks, and reject all
five original bad schedules with the same row and reason. Retire the
Python writer and its test.
**Pivot.** Keep both files on one different board, diagnostic or decision.
**Anchor.** [Python 3.11 HTML escaping](https://docs.python.org/3.11/library/html.html#html.escape)
(2022) specifies how to escape quotes and markup in each label.

#### Sourced interview rounds and study focus (#303)

- **Hypothesis** — Native guide and focus tests can distinguish a partial loop from an explicitly complete one without adding unverified steps to the loop.
- **Measurement** — Compare the five #780 Python tests with `cargo test --locked -p careerbrew-cli --test interview_focus` and the native rust-19 guide replay.
- **Success** — Keep exactly two sourced steps for the partial loop, retain coding and behavioral practice, honor the complete flag, and require design only at the higher level. Retire one Python suite.
- **Pivot** — Retain the suite on any missed assertion or change to a study list, step list or warning.
- **Anchor** — [Interview loop selection at the train revision](../src/careerbrew/interview.py) (2026).

#### Job-switch skill checks (#1511, #303)

- **Hypothesis** — The Rust argument parser and the two evaluation files can check the study plan alongside the job-switch safety rules.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test switch_guidance` in hosted `native-cli`. Parse each documented command without executing it.
- **Success** — Keep the 11 rules, three evidence checks, two sibling routes, all documented command forms and both evaluation copies. Retire one Python file.
- **Pivot** — Keep the original test if one command cannot be checked or one required assertion is lost.
- **Anchor** — The [study-plan instructions](../skills/careerbrew-study-plan/SKILL.md) at `49a1ad70b` (2026).

The native test reads the study-plan examples up to the shared host
instructions. It uses the shell argument splitter, the command registry
and the static help pages. It runs no study or job command.

### rust-20: Port flashcards, FSRS and Notion import

- **Depends on:** `rust-01`, `rust-05`, `rust-08`.
- **Boundary:** scheduler math and card and import identity.
- **Change:**
  - Port scheduling with a maintained FSRS library checked against the current
    vectors, card grading, public deck checks and Notion import.
  - Also port the shared `tutor.engine` provider primitives and the
    mistake-record helpers that exercise submission needs, before their
    consumers. Leave the teacher orchestration to `rust-21`.
  - Keep private and public cards apart, learning timestamps, and import idempotence.
- **Inputs:** `src/careerbrew/tutor/cards.py`, `public.py`, `notion_import.py`,
  `tutor/engine.py` (shared providers), `tutor/mistakes.py` (record helpers);
  the Notion bundle and public card fixtures (owner map).
- **Outputs:** native cards, FSRS and the shared providers.
- **Gate:** 100% of fixed-clock FSRS decisions agree within pre-registered
  numeric tolerances; 0 private card leaks or duplicate imports.
- **Integration seam:** the shared harness registers the release
  `tutor-component`, its effective Python/Rust sources and fixtures, and
  unmeasured macOS/Linux noise-floor entries. The differential compares all
  eight domain cases and 18 dependency vectors. It preserves every due-time
  string exactly and allows only actual float leaves absolute `0.00001` and
  relative `0.000001` tolerance. Typed `Resources` discovery reads base and
  installed-plugin knowledge/rubrics through the existing plugin provider.
  Semantic phase writes, exact file modes, event rows, and
  extra/missing/duplicate/event-duplicate controls are observed. Sealed records are opened with their own synthetic
  workspace keys and compared as typed values with the same float tolerance;
  malformed JSONL is refused. The measured `--all` path must return the same
  complete eight-case report before timing starts. Production dispatch,
  shipped crates and activation remain unchanged.
- **Review correction (2026-11-26):** independent Kimi review at `5aa0aa2d`
  rejected the earlier component-only `activate` evidence. It found unbound
  vault/profile-example inputs, an unvalidated measured `--all` path, sealed
  and malformed-JSONL blind spots, generated-card ID collisions, fractional
  elapsed-day drift, process-versus-configured timezone drift, and malformed
  persisted-state acceptance. Follow-up controls also retain exact file modes,
  refuse missing or malformed step state, keep the review instant's UTC offset
  at local day end across a daylight-saving transition, and normalize pinned
  clocks to UTC without a wall-clock fallback. The DST control injects its zone
  instead of inheriting the host zone. Focused controls
  now cover and reject each defect. The earlier resource record is superseded
  by the clean record below.
- **Measured evidence (2026-11-26):** clean source
  `cd9f01998ceac6498c4269bacccca9ea0e881a4a` on macOS/aarch64 with Rust
  1.100.0 and Python 3.12.16. Baseline/verify/measure share evidence-source
  hash `0ad5a1486172751c1ccd1efc8a0246c94f45803813ba65daa0998f536a9d36a3`
  and fixture hash `e8957893448fb8c1396ab6deee329851658ebbeb2bddbc99195ffcb7f411a0ce`.
  Release-candidate SHA-256 is
  `878f0eca86820c2c2646d85185a7811b1d8e948526b69fe9017a6668c93d176e`.
  Thirty baseline runs gave CPU p50/p95 371,768/398,279 microseconds and
  tree-RSS p50/p95 45,121,536/45,531,136 bytes. Verify passed 8/8 domain
  cases, including all 18 FSRS vectors and exactly 14 full-precision float
  leaves, with exact due times and zero observed violations. Each regime has
  30 unique, uncached pairs. Cold CPU/RSS p95 ratios are 0.4540/0.3165; warm
  ratios are 0.4459/0.3168, all below 1.10. The decide paired-maximum RSS
  ratios are 0.3161/0.3165. `decide` returned component-only `activate`; extra,
  missing, duplicate and event-duplicate controls each returned `keep-python`.
  Local records: `.metrics/baseline-rust-20-cd9.json`,
  `.metrics/verify-rust-20-cd9.json`, `.metrics/measure-rust-20-cd9.json`,
  and `.metrics/decide-rust-20-cd9.json`.
- **Review fixes (2026-11-27):** the final review found two defects that the
  eight cases could not see. A private-card rewrite kept the old card, and
  `missed` kept rubric order instead of sorted order. Both are fixed. The
  oracle now grades one attempt partially and rewrites one private card, so
  both cases are compared. The source changed after the recorded baseline and
  measure, so those records are stale. They rerun in the batched hosted
  measurement job (owner decision 2026-11-27).
- **FSRS fuzz limit (2026-11-27):** the oracle turns off py-fsrs interval
  fuzzing (`Scheduler(enable_fuzzing=False)`), and the Rust port has no fuzz.
  Production Python fuzzes review intervals of 3 days or more. So the exact due
  times hold only against the unfuzzed scheduler. Issue 295 ported the fuzz
  and added the `fsrs-fuzz` case (see "Final-review gaps closed" below).
- **Evidence limits:** HTTP, DATA and generic role contracts are explicitly
  scoped out of this component record; the domain's corporate-role refusal is
  covered. Python denial is environment-based. Cold differs only by missing
  warm-up on the Rust side, not by a cold OS page cache. Noise floors are
  unmeasured, so the 1.10 ratio applies. These are macOS component-parity
  results, not production activation; both hosted OS gates and public
  readiness remain required.
- **DST-isolated acceptance (2026-11-26, macOS):** clean source
  `563bf7b83a95b1de81142fdb83031fade47fece9`; evidence-source hash
  `e7e4f5745cf1af805d54cef97fe89ae4af4cf32181225dafb3334053b53b3a14`;
  fixture hash `e8957893448fb8c1396ab6deee329851658ebbeb2bddbc99195ffcb7f411a0ce`;
  release-candidate SHA-256
  `e5a244994a63075892670be67e432a64571474409ccdb4cadda5593dc5e38361`.
  Baseline: 30 runs; CPU p50/p95 533,702/593,652 microseconds and tree-RSS
  p50/p95 45,727,744/45,989,888 bytes. Verify passes 8/8 with zero violations.
  Cold CPU p95 was 403,880 to 202,733 microseconds; warm was 571,405 to
  255,998. Cold tree-RSS p95 was 45,711,360 to 14,516,224 bytes; warm was
  46,104,576 to 15,204,352. Each regime has 30 unique uncached pairs and every
  ratio is below 1.10. `decide` returned component-only `activate`; all four
  same-head planted controls returned `keep-python`. Production routes, shipped
  crates and activation remain unchanged.
- **Notion import write path (2026-12-14, issue 294):** `import.notion`
  without `--check` now runs native in a plaintext data folder
  (`crates/cbcli/src/steps/rust20_import.rs`). It writes the same Library
  pages and index, jobs board, application log, `notion` deck, profile
  skills, story bank, work evidence and leak terms as
  `notion_import.run`, prints the same three lines and logs the same
  `notion.import` row. It works out every write first and refuses before
  the first one. Python still runs it for an encrypted folder (each sealed
  write differs, and the bundle seal is a write), for a date form other
  than `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM[:SS[.fff|.ffffff]]` with an
  optional `Z` or `±HH:MM`, for a field of a type Python would print or
  strip differently, for a hidden or non-file `*.md` entry in the Library
  folder, and for a printed line that an old or new leak term would
  redact. Parity: `import_notion_matches_python` in
  `crates/cbcli/tests/step_rust20.rs` (a fresh import, a rich bundle over
  existing stores, both imported twice, and five refusal controls).
- **Final-review gaps closed (2026-12-15, issue 295):** the PR 232 review
  listed 11 gaps the eight cases could not see. The differential now runs
  17 cases: the eight domain cases and one case for each of gaps 1 to 9.
  Each new case fails on the old Rust code and passes after its fix.
  1. `fsrs-fuzz`: the tutor crate ports py-fsrs interval fuzzing
     (`fsrs::fuzz`, `fuzz_range`, `fuzzed_days`). `cards::review` and
     `engine::record` fuzz a Review interval of 3 days or more, like
     `Scheduler()`. The fuzz source has process scope (`fsrs::FUZZ`): only
     the synthetic transport sets it, as the oracle replaces `Scheduler`.
     The case compares three fixed draws exactly, and 32 real random draws
     by range (every interval inside the fixed-draw bounds, and more than
     one interval seen). The random workspace is removed after reading.
  2. `public-yaml-order`: `public::publish` writes deck files through the
     shared PyYAML emitter (`crates/cbcli/src/pyyaml.rs`, now with a
     `width`) at width 100, keys in Python's insertion order. The harness
     compares every `public/*.yaml` file byte for byte, and the case
     reports the file text.
  3. `notion-missing-stage`: a job with no stage is listed as `None`.
  4. `notion-role-guard`: the refusal names the `jobs` group.
  5. `error-hints`: the suspended-card hint, the `drill list` hint and
     Python's list repr of unknown criteria. The case compares the message
     text, not only the error class.
  6. `new-per-day-int`: `cards_new_per_day` follows Python's `int()` (a
     float is truncated, a bool counts as 0 or 1, a string may hold spaces
     and `_`).
  7. `mistakes-timeout-tip`: a timeout with no error text says `time
     limit`, and an empty pitfall tip takes the default.
  8. `stats-since-microseconds`: the 30-day and 7-day bounds keep
     microseconds.
  9. `explain-queue-order`: `explain_queue` walks cards in deck-file order.
  10. The baseline sources now bind `pyproject.toml`, `uv.lock`, the shared
      PyYAML emitter, and every library module of `learn`, `depvec`,
      `projects` and `policy`.
  11. **Evidence limit:** `write_counts` still sees one write per path in a
      phase. A phase is observed as a before/after snapshot, so a second
      write of the same path inside one phase leaves no trace. Seeing it
      needs a write log in both engines (the Python store and the Rust vault
      store), which would add a test seam to the shared vault crate. The
      phase write count, the extra/missing/duplicate controls and the event
      row counts still hold.
  Other limit: a public card loaded with a key outside the eight that
  `publish` builds keeps that key after the eight, in sorted order. Python
  keeps its file order there.
  The rust-20 records above predate these cases and are stale; they rerun
  in the batched hosted measurement job.

#### Study card reviews (US-125, #1680)

`scripts/card-refresh.sh` runs the tutor binary for check, export, apply and reapply.
The writer validates the plan before it saves a deck. The reviewed plan stays on disk after a refusal or a dry run.
Public cards use the publishing checks and check names from the application log.
The writer checks changed topics for sensitive terms before using them as filenames.
Numeric answers stay numeric in the review decision and become text in the deck.
An unreadable application log stops the plan. Each deck is replaced separately, so an I/O failure can leave earlier changes saved.
The historical script name in `prompts/card-rules.md` remains part of the review hash. The commands in the skill use the native entry point.

### rust-21: Port teacher, goals, practice and mistake tracking

- **Depends on:** `rust-19`, `rust-20`, `rust-22`.
- **Boundary:** learner state and deterministic practice decisions.
- **Change:**
  - Port lesson selection, goals, practice progress, mistakes and improvement rules.
  - Keep local-day counting, the repeat-mistake metrics, and decisions that do
    not depend on a model.
- **Inputs:** `src/careerbrew/teacher.py`, `goals.py`, `tutor/engine.py`, `mistakes.py`.
- **Outputs:** the native teacher.
- **Gate:** 100% of practice, goal and mistake vectors agree; 0 lost grades;
  0 UTC versus local-day count errors. Activation needs the `rust-19` +
  `rust-20` + `rust-21` + `rust-22` closure.
- **Component pre-registration (2026-11-27):** source base
  `96a01171ad8f0a6402c42f94b01a15c481300efe` (PR 232, rust-20); Python oracle
  `tests/oracles/rust21.py`. Seven fixed synthetic cases drive the real
  `goals`, `teacher`, `tutor.mistakes` and `tutor.cards` code:
  - goal queue validation, the current goal, history, long-term goals, the
    corporate job-hunt guard and `days_left`;
  - `focus` for every goal kind, and `study_blocks` sizes, solved patterns and
    the corporate block;
  - local-day counting: steps stamped in UTC count by the settings zone's day,
    with a process zone that differs from both;
  - the whole `next_step` order with `complete` for every step kind:
    approval, repeated mistake, lesson (not yet, confirmed), exercise (fail,
    hints, worked example, solution after three, retry after three days),
    card, validate (keep, fix, drop), resume (sent, skipped) and done;
  - improvement signals, low-rated kinds, the "watch out" tips and drafts.
  Steps that are not merged sit behind typed seams with synthetic providers
  that both sides share: the exercise runner and grade (rust-22, PR 236),
  interview loops (rust-19, PR 238) and the day re-plan. The exercise catalog
  is the real loader over `tests/fixtures/rust21/exercises/`. Exact stdout
  bytes, semantic write maps and per-phase write counts are compared. Only
  owned paths, sealed-record bytes and the generated key are normalized; the
  wall-clock step start is dropped from reports, and completed steps use a
  future start so their timed seconds are 0. Planted controls: an extra write,
  a missing write, and a UTC-day counting defect must each fail verify and
  keep Python. Gate thresholds are the shared ones: 7/7 cases, zero
  violations, and CPU-time p95 and process-tree peak RSS at most 1.10 x the
  paired oracle in each regime. This is component parity only: production
  dispatch, native routes, shipped crates and activation do not change.
- **State (2026-11-27):** `crates/teacher` (`teacher-component`) passes verify
  7/7 with zero violations on macOS, and its stdout is byte-identical to the
  oracle. All three planted controls fail verify and `decide` keeps Python.
  The port found one rust-20 defect: `mistakes.from_exercise` logged a
  complexity mistake when a grade's `complexity` was null; it now follows
  Python's falsy check. Baseline and measure: pending the batched hosted run
  (owner decision 2026-11-27). Left as follow-ups: reconcile the seams with
  rust-19 and rust-22, the CLI handlers, and the rust-20 card order.
- **Review follow-up (issue #349, 2026-12-12):** the UTC-day plant no longer
  reads the environment in `crates/teacher/src/teacher.rs`: it is the
  `Seams::plant_utc_day` flag, which only the synthetic driver
  (`synthetic::workspace`) sets from `CAREERBREW_RUST21_PLANT_UTC`; no
  production route builds a `Seams` with it on. The rust-20 change
  (`crates/tutor/src/mistakes.rs`, a null complexity is falsy) needs a fresh
  rust-20 verify record: see the pull request for that run. **Evidence
  limit:** the runner, interview-loop and re-plan seams read the same
  fixtures (`tests/fixtures/rust21/`) on both sides, so their cases prove
  that the teacher agrees with Python over those fixtures, not that the real
  rust-19 and rust-22 components agree. That stays open until the seams are
  reconciled with those steps.
- **Read-only CLI prediction (#296, 2026-12-14).** At base `b1c19f36d`,
  the native handler refuses all nonempty feedback and mistake logs.
  **Hypothesis.** Reuse the teacher rules and preserve deck order to serve
  real study histories without changing the next step or its proposals.
  **Measurement.** Compare Python and native output, exit and state in
  `cargo test -p careerbrew-cli --test step_rust21` on CI. Run
  `gh workflow run migration-measure.yml -f steps="rust-20 rust-21"`
  on the branch for component parity and paired measurements.
  **Success.** All new supported cases run natively with exact agreement,
  zero unexpected writes and no local-day errors. Require 7/7 teacher
  vectors and CPU and peak RSS p95 at most 1.10 times Python.
  **Pivot.** One discrepancy or either ratio above 1.10 blocks rollout
  of the affected capability. Retain Python for incomplete dependencies.
  **Anchor.** [Kalibera and Jones, 2013](https://doi.org/10.1145/2464157.2464160).
- **Read-only CLI scope (#296).** `teach next` can show a recent repeat
  before the local budget check and a first lesson or confirmed exercise
  before any attempts or card reviews. `teach improvements` uses the
  component rules for validated study histories without private decks or
  review state. Both keep the existing role and redaction checks.
  The tutor loads decks once in insertion order for validation, keeping
  sorted ids for scheduling. The component now queues later goals and
  includes uncovered interview rounds in study choices. Python and Rust
  grade independently from the same execution and readability results.
  Learner code execution, company lookup and persistent day re-planning
  still need end-to-end verification before switching those writes.
  The CLI still hands timed JSON, graded drills and owner goal writes to Python.

#### Goal identity after a rename (#303, #859)

**Hypothesis.** Matching normalized titles and reserving existing IDs first
lets an edited goal keep its ID when another goal reuses its old title.
**Measurement.** Compare the three Python rename examples with
`cargo test --locked -p careerbrew-cli --test goal_identity` and replay
the seven recorded teacher cases with `cargo xtask migration verify --step rust-21`.
**Success.** Preserve both goals on both write paths, reject one duplicate
title without a write, and match all seven teacher records. Retire one file.
**Pivot.** Keep the suite on any change in the saved order, IDs, history,
duplicate refusal or recorded answer.
**Anchor.** [Python 3.11 string case folding](https://docs.python.org/3.11/library/stdtypes.html#str.casefold)
(2022) defines the caseless title comparison.

The teacher component now reserves existing IDs before it generates new
ones. The single-goal path looks for the same title after case folding.
`crates/cbcli/tests/goal_identity.rs` checks both paths and reads back the
saved queue. The owner CLI still uses Python for goal writes and replanning.

#### First confirmed drill grade (#1553, #303)

- **Hypothesis** — The native tutor can record the first grade of a base drill item and print the same feedback as Python without a second attempt through fallback.
- **Measurement** — Run the first-grade comparison in `cargo test --locked -p careerbrew-cli --test parity` on hosted `native-cli`. Use the same clock and a short first interval so scheduling needs no random adjustment. Validate each generated card ID separately.
- **Success** — Both sides exit 0 with matching feedback, attempt, readiness, event rows and card state apart from the generated ID. A repeated item forwards with zero writes.
- **Pivot** — Forward an unsupported input before writing. Keep the Python suite for any difference or double attempt.
- **Anchor** — [Python tutor record and feedback](../src/careerbrew/tutor/engine.py) at `011bda764` (2026).

For a first grade, the CLI checks that the tutor can preserve every
existing card before it writes. It delegates an existing item, a plugin
home or an unsupported schedule to Python. Once recording starts, a
failure stops the command so a fallback cannot duplicate the attempt.
The [live comparison](../crates/cbcli/tests/parity.rs) checks the saved
JSON values and printed feedback with the same clock on both sides.

For the #1554 follow-up, run the same hosted comparison on a perfect grade.
Expect both saved dates and the printed day to agree within each run.
Allow only the 6 to 11 whole days that the pinned Python scheduler can draw
for the first easy review. Require 17 unsupported inputs to exit 64 with
zero file changes. The second checkout has the same drill and a working
rubric but assigns it to a different topic. A grade there would update
the wrong topic. Any mismatch keeps this writer out of the train.
After a write starts, Rust uses a fixed recovery message on failure.
It differs from Python's error text and asks the user to check progress.

The hosted checks must reject every missing or mistyped attempt field
before the first write. Check file types independently of decoding and
require zero visible fragments of a sensitive phrase across a line break.

#### Concurrent drill grades (#1590)

- **Hypothesis** — Two grades can overwrite each other when each reads the same schedule. Both writers can preserve both cards by locking the tutor directory from the read through the readiness update.
- **Measurement** — On hosted native-cli, run `cargo test --locked -p careerbrew-cli --test parity concurrent_first_grades`. Start two Python writers, two Rust writers and a mixed pair ten times each. Pause a writer at the readiness append to check the directory lock. Queue two native writers for the same card.
- **Success** — All 30 pairs finish with two distinct cards, two matching attempts and two readiness rows. Neither writer releases the lock before saving readiness. For one shared card, one writer exits 0 and one exits 64 with only one attempt and one readiness row.
- **Pivot** — If one pair loses a row or stalls, keep the writers on one serialized path until they agree.
- **Anchor** — [Python tutor grade writer](../src/careerbrew/tutor/engine.py) at `011bda764` (2026).

#### Weekly drill guide (#1551, #303)

- **Hypothesis** — Each practice day names a command the native parser accepts. On the three topic days a proposal leaves the log alone, then its confirmation records one attempt for the topic.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test weekly_drills` on hosted `native-cli`. Read the table from the guide and count attempts before and after each native command.
- **Success** — All five days parse. All three topic commands return 0, leave zero new attempts and print a command that records exactly one attempt for the selected item. Retire one Python file.
- **Pivot** — Keep the Python test for any missing day, fallback, wrong topic or count mismatch.
- **Anchor** — [Weekly drill block](../docs/practice.md#a-weekly-drill-block) at `011bda764` (2026).

The [weekly drill test](../crates/cbcli/tests/weekly_drills.rs) reads
the practice table and parses each command with the native registry.
It uses typed answers for the first three days and runs each printed
confirmation in the same synthetic home. No microphone is required.
The live parity check must also run the printed confirmation through
Python for all three topics. Each proposal must leave attempts unchanged.
Each confirmation must append exactly one attempt for the requested item.
Keep the Python cases if any confirmation fails that check.

### rust-22: Port exercise execution and complexity checks

- **Depends on:** `rust-04`, `rust-05`, `rust-08`, `rust-20`.
- **Boundary:** the subprocess lifecycle of untrusted learner code.
- **Change:**
  - Port sandbox orchestration, language runners, CPU and resource limits,
    repeated scaling measurements and complexity decisions.
  - Port the canonical reference solutions, scaling generators and verification
    fixtures to Rust, so the normal exercise gate needs no Python.
  - Keep every functional assertion, comparison mode and wrong-complexity control.
  - Python examples stay only as optional teaching data. An explicit Python
    practice session may start its optional interpreter. The native app and
    the normal gate run without Python.
  - Keep compilation apart from the timed algorithm samples. Keep resource
    limits for both.
  - Keep the cubic negative controls and fresh-execution timing evidence.
  - Coordinate the `scripts/check-card-code.py` checker move with `rust-27`.
- **Inputs:** `src/careerbrew/tutor/exercises.py`; `knowledge/exercises/`
  (the reference, test and scale-generator fields); `scripts/check-card-code.py`.
- **Outputs:** the native exercise runner and the native reference solutions.
- **Gate:** 0 correct-reference rejections in 10 fresh 8-worker batches; 100% of
  wrong-class negative controls rejected; 0 sandbox escapes or leaked private
  paths. The native exercise and card checks keep all original functional and
  invalid-code controls with Python denied.
- **Component pre-registration (2026-11-27):** the first rust-22 PR ports
  only the runner core: the sandboxed child lifecycle (fresh empty `cb-run-*`
  folder, cleared environment with `PATH` and `PYTHONHASHSEED=0`, CPU and
  address-space limits set before `exec`, a wall deadline that kills and reaps
  the child, last-stderr-line-only errors), the tests-then-scaling run, the
  CPU-time scaling protocol, the slope fit (CPython 3.12 compensated `sum`),
  the complexity decision, the four comparison modes, grading and reference
  validation. Crate `crates/exercises/`, candidate `exercises-component`.
  Both sides start one synthetic language runner, `exercise-fixture-runner`,
  whose solutions spend calibrated process CPU time (linear, quadratic or
  cubic in `n`), so the decision is the same in debug, release and under load.
  The oracle `tests/oracles/rust22.py` drives the real `exercises._child`,
  `run`, `validate`, `grade` and the harness `same` over
  `tests/fixtures/rust22/cases.json`. Live timings compare at decision level
  only (`<timed>`); pure decision vectors compare exact float reprs.
  Hypothesis: 6/6 cases byte-identical, including the cubic wrong-class
  negative control (rejected as `complexity_rejected`), the CPU-limit control
  (`signal_exit`, signal 24), the wall-limit control (`wall_timeout`) and a
  private stderr canary that never leaves. Success: 6/6 agree and both
  planted controls (`extra` write, `accept-wrong-class`) make verify fail.
  Pivot: any disagreement or an accepted planted control keeps Python.
  Readability (ruff), the CLI handlers, `check_all`, the learner Python
  harness itself and every reference solution and generator stay in Python
  for later rust-22 PRs.
- **State (2026-11-27):** component-only. Verify passes 6/6 cases locally
  (macOS) with zero violations; `extra` and `accept-wrong-class` controls
  each fail verify and `decide` returns `keep-python`. Baseline and measure:
  pending the batched hosted run (owner decision 2026-11-27). Production
  dispatch, native routes and shipped crates are unchanged.
- **Review follow-up (issue #349, 2026-12-12):** verify now compares the
  semantic write map and per-phase write counts as well as stdout, and it
  refuses the run when any oracle case result is only an error stub
  (`{"error": "<class>"}`, the oracle's caught exception), so a case that
  failed on both sides can never pass (`error_stub_cases` in
  `xtask/src/rust22.rs`). The native side no longer gets
  `CAREERBREW_RUST22_PYTHON` or `CAREERBREW_RUST22_REPO`; only the oracle
  side does. **Evidence limit:** a native case error is always reported as
  `RuntimeError`, so error classes are not compared. Since an oracle error
  stub refuses verify, any native case error is a mismatch, and no case can
  pass on a matching error class.
- **Native references, slice 1 (2026-12-14, issue #297):** the 9
  "arrays and hashing" exercises (001 to 009) get Rust reference solutions
  and scaling generators in `crates/exercises/src/reference.rs`. The new bin
  `exercise-reference-runner` speaks the learner-harness protocol, runs only
  those references (`code` is `reference`, or `wrong-class` for the planted
  O(n^2) `contains_duplicate`), and starts no other program. The runner core
  validates each exercise from its real YAML file with this runner as its
  language: every test, the comparison mode, and the scaling decision at the
  YAML sizes. Design tests (`ops`) are not ported yet. Component only: the
  `exercises` gate step and `exercises check` still run Python.
  - **Hypothesis:** 9/9 native references pass their exercise content check
    with no Python process, and the planted wrong-class control is rejected
    on growth while it passes every test.
  - **Measurement:** `cargo test -p careerbrew-exercises --test references`
    (hosted `rust-test`).
  - **Success:** 9/9 validate with no problem; the wrong-class control gets
    exactly one complexity problem; learner code and unknown functions are
    refused.
  - **Pivot:** a reference that cannot pass without changing its YAML file
    stays on Python, and its exercise moves to a later slice.
- **Native references, slice 2 (#297, 2026-12-15).** At `b22bfec81`,
  9 of 151 references run natively and 0 of 9 design exercises can run.
  This component covers exercises 001–027 and every design exercise.
  - **Hypothesis**: a new object per operation sequence and typed Rust
    generators let the native runner validate 35 references without Python.
  - **Measurement**: `cargo test -p careerbrew-exercises --test references`
    on hosted CI. Use the original YAML tests, comparison modes and scale
    sizes. Compare decisions, not raw CPU times.
  - **Success**: 199/199 functional cases pass, 0 rejections in 10 fresh
    batches with 8 workers and 2/2 slower controls rejected on growth.
  - **Pivot**: 1 wrong verdict or sandbox violation blocks rollout.
    Keep the existing gate and measure the full closure before dispatch.
  - **Anchor**: Kalibera and Jones (2013), [Rigorous Benchmarking in
    Reasonable Time](https://doi.org/10.1145/2464157.2464160).
- **Native curriculum (#297, 2026-12-15).** Baseline at
  `b8b1332e3c50a77492d7f0e92d0dcb0339dc453a` is 35/151 references
  and 199/867 cases. The runner core uses `tests/fixtures/rust22/cases.json`.
  - **Hypothesis**: typed Rust inputs and fresh child processes preserve
    all answers and growth decisions without starting Python for references.
  - **Measurement**: hosted `cargo test -p careerbrew-exercises` with
    `knowledge/exercises/*.yaml`, the exercise fixture and the registered
    comparison modes. Compare growth verdicts, never raw elapsed times.
    Use `cargo xtask migration verify --step rust-22` for core parity.
  - **Success**: 867/867 answers, zero correct rejections in 10 fresh
    eight-worker batches, both slower controls rejected and zero leaks.
  - **Pivot**: one disagreement or escape blocks activation. Keep the
    existing dispatch until the full closure passes and paired CPU p95
    and peak RSS each stay within 1.10 times baseline in the hosted batch.
  - **Anchor**: Kalibera and Jones (2013), [Rigorous Benchmarking in
    Reasonable Time](https://doi.org/10.1145/2464157.2464160).
- **Practice and sync components (#297).** The isolated Python practice
  adapter starts only for an explicit Python exercise. It shares the
  Python teaching harness and sends the submitted code over stdin. It
  uses the teacher's existing attempt store and mistake tracking.
  The profile adapter reads recent solves and optional solved pages.
  Both requests identify the client by app name and version only.
  The session is scoped to the invocation. Only the solved-list request
  to the fixed HTTPS origin gets the session. The tests use fixtures.
  The normal reference and card gates run Rust. The released CLI keeps
  its previous dispatch until the full activation measurement.
  - **Measurement**: hosted `cargo test -p careerbrew-cli --test exercise_practice`
    and the source crate's profile tests. The core comparison includes
    the same recorded tree walk with and without the exercise cutoff.
  - **Success**: three submissions, exactly three attempt records, one
    repeated mistake, one sync event and zero credentials in public requests.
    The tree walk must fail at 1 ms and pass at the default 50 ms cutoff.
  - **Pivot**: any difference keeps the affected CLI case on the old route.
- **Timing parity (#297).** The recorded tree walk exposed a missing
  per-exercise floor. Core parity went from 5/6 to 6/6 with the 1 ms
  tree cutoff and the 50 ms default. Use the median of five fresh samples.
  Time the lookup on a borrowed tree so node destruction cannot turn
  a logarithmic lookup into a linear one. A full walk joins the quadratic
  and cubic negative controls.

#### Exercise validation after an external change (#1508, #303)

- **Hypothesis** — The native exercise gate rechecks a reference when the exercise stays the same but a runner input changes.
- **Measurement** — Run `cargo test --locked -p careerbrew-exercises --test references` in hosted `native`. Count runner calls and compare the saved file byte for byte.
- **Success** — Both cache settings must show a pass then a failure, two validations, zero saved-file changes and the same four ordered errors for duplicate rows. Retire one Python test file.
- **Pivot** — Keep the suite if either mode skips one validation, writes one byte or reorders an error.
- **Anchor** — The [exercise validator](../src/careerbrew/tutor/exercises.py) at `49a1ad70b` (2026).

The native reference test starts with the real Sudoku reference. It then
changes a marker outside the temporary checkout. The second validation
must see the failing runner even though the exercise stayed the same.
This checks validation results. The separate Python loading test still
checks how often unchanged YAML files are parsed.

### rust-23: Port local voice, model routes and judge adapters

- **Depends on:** `rust-04`, `rust-05`, `rust-21`.
- **Boundary:** external engine processes and the model request boundary.
- **Change:**
  - Port the `whisper-cli` and `ffmpeg` process adapters, the text fallback,
    local-first model routing, cache keys, bounded requests, and judge and
    owner-label agreement.
  - Do not change the speech engine or model. Never make up owner labels.
  - Keep audio and transcripts temporary.
- **Inputs:** `src/careerbrew/tutor/voice.py`, `models.py`, `judge.py`,
  `config/models.yaml`; the voice fixtures (owner map).
- **Outputs:** native voice and model adapters.
- **Gate:** 100% of synthetic process and request contracts agree; 0 retained
  audio or transcripts; 0 route or policy bypasses. The owner-label agreement
  bar stays as it is.
- **Component pre-registration (2026-11-27):** base `feat/rust-20-component`
  (PR 232). The new crate `crates/voice` builds the bin `voice-component`.
  The Python oracle `tests/oracles/rust23.py` runs the real `models.py`,
  `judge.py`, `tutor/voice.py` and `cmd_drill_speak` code in 10 cases:
  `routes-config`, `allowed-routes`, `complete-routing`, `judge-text`,
  `judge-cache`, `http-transports`, `labels`, `agreement-run`,
  `voice-transcribe` and `voice-answer`. Every engine is fake: scripted
  transports, fake `whisper-cli`, `ffmpeg` and speech-to-text scripts, and a
  local HTTP fixture server on a fresh OS port. Nothing calls a real model or
  the network.
  - **Hypothesis:** the native component prints the same typed report as the
    oracle in all 10 cases, with the same semantic writes per phase.
  - **Measurement:** `heavy-run cargo xtask migration verify --step rust-23
    --python "$PWD/.venv/bin/python" --out <new-file>`, and
    `xtask/tests/rust23.rs`.
  - **Success:** 10/10 cases pass with exactly 12 float leaves (8 since
    #770, below) compared
    exactly and zero violations. The planted extra, missing and duplicate
    write controls each fail verify.
  - **Pivot:** if a case cannot match without a per-case exception, the case
    stays on Python and becomes a `rust-followup` item.
  - **Kept rules:** models are named only in `config/models.yaml`; the local
    route answers first; a judge answer counts only with `finish_reason:
    stop`; Ollama routes send `reasoning_effort: none` and `max_tokens`;
    temporary audio folders are removed (`temp-dirs-left` is 0).
  - **Comparison:** printed reports compare exactly, floats included.
    Written files compare as typed values after these rules: the owned home
    path (also inside text files), sealed records opened with their own
    synthetic keys, generated keys, generated card ids, event times, the
    `careerbrew-voice-<id>` temp folder name, and the judge cache file name
    in `http-transports` (it hashes the fixture URL and its random port; the
    content stays compared). Written FSRS floats use rust-20's tolerance,
    because a voice answer saves card state through the rust-20 engine.
  - **Seams:** the teacher interactions sit behind the `voice::Practice`
    trait, backed by the rust-20 tutor engine, so rust-21 can plug in.
- **State (2026-11-27):** component-only. Verify passes 10/10 locally on
  macOS with 12 float leaves and zero violations; the 3 planted controls
  fail as expected. Baseline and measure: pending the batched hosted run
  (owner decision 2026-11-27). Production dispatch, `config/native-routes.txt`
  and `scripts/rust-shipped-crates.txt` are unchanged. Known gaps are
  `rust-followup` task issues: HTTPS transport, chunked and redirect
  replies, NaN JSON, non-UTF-8 engine output, `--aloud` (`say`), the exact
  Python `repr` of float, list and dict evidence, the `evals/run.py`
  orchestration (`rust-27d`), and the native `Practice` provider (rust-21).
  #299 closes the first six with six more cases (16 in all) and records
  the rest as evidence limits; see "Parity gaps outside the component
  cases" below.
- **Change (#770, 2026-12-13):** the voice grade is a proposal. `voice.answer`
  records nothing, `voice.confirm` records the checked criteria, and the
  grader skips negated cues and reads a hyphen as a space (`voice.clauses`,
  `voice.affirms`). The `voice-answer` case covers all of it on both sides.
  Fewer recorded attempts leave 8 float leaves, not 12 (`FLOAT_LEAVES`).

#### Voice grade confirmation (#303, #770)

- **Hypothesis** — The native grader, command and web handler can enforce the same boundary between a proposal and a saved attempt.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test voice_grade` on hosted Linux and compare the six cases in `test_voice_grade.py`.
- **Success** — Match all nine cue examples. Proposals and four rejected web confirmations add zero attempts. Each valid confirmation saves exactly the selected criteria. Retire one Python suite.
- **Pivot** — Keep the suite if any cue, command hint, status or saved attempt differs.
- **Anchor** — [Voice proposals and confirmations](../src/careerbrew/tutor/voice.py) at `c5c5e5f0b` (2026).

The native check uses two temporary homes. It reads back the attempt log
after the command, after each rejected confirmation and after valid writes.
Keep `test_voice.py` for audio while malformed base64 still goes to Python.

#### Voice CLI prediction (#298, 2026-12-14)

Baseline at `52790a85a`: `drill.speak` serves errors. The rust-21 CLI tests
require refusal for a typed answer and for a configured speech engine.
The 10 component cases above do not exercise production dispatch.

- **Hypothesis**: Reusing the voice adapter in the native CLI will serve typed and local audio proposals with identical output, events and files and no retained transcript.
- **Measurement**: `heavy-run cargo test --locked -p careerbrew-cli --test step_rust21 drill_speak` and `heavy-run cargo test --locked -p careerbrew-xtask --test rust23` on hosted CI. Run US-57 in the full gate.
- **Success**: 100% CLI parity on served cases and 10/10 component cases, 0 extra writes and 0 unconfirmed attempts.
- **Pivot**: 1 mismatch, retained transcript or policy bypass blocks activation. Keep Python for any unqualified path. A CPU or RSS p95 ratio above 1.10 blocks retirement.
- **Anchor**: [Careerbrew US-57](../tests/e2e/us-57-voice-practice.sh) (2026), Kalibera and Jones (2013), DOI 10.1145/2464157.2464160.

#### Voice CLI coverage (#298)

The existing native `drill.speak` route now handles typed answers and
local audio through the rust-21 teacher and rust-23 voice adapter.
The teacher resolves the item, rubric and settings before starting a child.
The voice adapter uses the configured command or local whisper-cli and
converts non-WAV input with ffmpeg when available. The transcript lives
only for this invocation. The CLI emits one `tutor.voice` event with the
source, word count and score. It never confirms the proposed grade.

The `step_rust21` tests compare the binary and console script with Python
on the same synthetic inputs, including files and event rows. The component
oracle also checks session model aliases. Judge tests cover cache keys,
token budgets and the existing trust threshold of 85% on at least 20 labels.

Corporate roles, redaction inputs and unsupported settings stay on Python.
`--aloud` is served natively since #299 (below). After speech starts, an
unexpected engine error ends the command with a generic error to avoid
replaying the audio. Use `CAREERBREW_ROUTE_DRILL_SPEAK=python` for rollback.
No Python route is retired.

#### Component parity checks in Rust (#302, 2026-12-16)

Ten component tests in `tests/unit` compared a Python oracle with a Rust
component binary and checked values in the shared report. The Rust test
`xtask/tests/component_parity.rs` now owns them for steps `rust-06` to
`rust-13`, `rust-15` and `rust-18`. Its data file
`xtask/tests/fixtures/component-parity.json` holds 686 value checks, one row
per original assertion, plus the environment and the leak markers of each step.
The Python oracles stay: the parity run still needs them until `rust-28`.

- **Hypothesis**: The Rust test keeps every assertion of the ten modules, so
  deleting them loses no check. Tracked Python files fall from 614 to 604.
- **Measurement**: `git ls-files '*.py' | wc -l`; the hosted `cargo test` run
  of `component_parity` (11 tests); the count of assert statements per module
  against the rows made from them; each row checked on the real oracle output
  before the push.
- **Success**: 11 of 11 tests pass on hosted CI; 635 of 635 assert statements
  have a row or a harness step; 686 of 686 rows hold on the oracle output; the
  count is 604.
- **Pivot**: 1 assertion without a row, or 1 row that fails on the oracle
  output, keeps its Python module in the tree.
- **Anchor**: McKeeman (1998),
  [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Component parity checks in Rust, second batch (#302, 2026-12-16)

`xtask/tests/component_parity.rs` now also owns the component tests of steps
`rust-14`, `rust-16`, `rust-20`, `rust-22`, `rust-23` and `rust-24`. The data
file gains 282 value checks and these harness options:

- `mask_ids` hides the two id fields that `rust-14` makes new on each run.
- `floats` compares the `rust-20` reports leaf by leaf. Only float leaves may
  differ, by at most 0.00001 absolute or 0.000001 relative, and at least 8
  leaves must be compared.
- `float_count` fixes the number of float leaves in the `rust-23` report (8).
- `ordered` fixes the case order (`rust-22`, `rust-23`).
- `plants` runs one case again with a planted defect in the Rust component.
  The answer must differ from the honest one (3 plants in `rust-16`, 1 in
  `rust-22`).

Two retired tests only started `cargo test` for the tutor component test and
the voice crate. No row replaces them: the hosted `workspace-rest` part
already runs both with `cargo test --workspace --exclude careerbrew-xtask`.

- **Hypothesis**: The Rust test keeps every assertion of the six modules, so
  deleting them loses no check. Tracked Python files fall from 604 to 598.
- **Measurement**: `git ls-files '*.py' | wc -l`; the hosted `cargo test` run
  of `component_parity` (21 tests); the count of assert statements per module
  against the rows and harness steps made from them; each row checked on the
  real output of both engines before the push.
- **Success**: 21 of 21 tests pass on hosted CI; 226 of 228 assert statements
  have a row, a harness step or a Rust unit test, and the other 2 are the
  `cargo test` starters above; 282 of 282 rows hold on the output of both
  engines; the 4 plants change their answers; the count is 598.
- **Pivot**: 1 assertion without a row, or 1 row that fails on either engine,
  keeps its Python module in the tree.
- **Anchor**: McKeeman (1998),
  [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Component parity checks in Rust, third batch (#302, 2026-12-16)

`xtask/tests/component_parity.rs` now also owns five more component tests:
`rust-05g`, `rust-05h` and `rust-05i` (one shared `rust05` entry, plus
`rust05-bulk-faults` for the Rust-only fault run), `rust-17` and `rust-21`.
The data file gains 800 value checks and these harness options:

- `?field=text` in a pointer picks the first list item whose field holds that
  text (the state row of one file, for example).
- `rows` lets a check read the whole case row, not only its result.
- `subset` asks only that the listed cases exist; `id_counts` fixes how many
  case ids start with a prefix.
- `tree_markers` scans every plain file that a run left. No file outside the
  sealed ones and the key file may hold one of the listed values.
- `engines` and `args` run one engine with other arguments (`--bulk-faults`).
- `refusals` fixes the exit code and the output for arguments that the
  component must refuse (`--case nope` exits 2 with no output).
- A plant may compare with the answer from the full Python run
  (`python-all`), as the `rust-21` UTC-day plant does.

The checks of `rust-17` name record ids from the real output. The ids come
from the fixed clock, so they are the same on every run.

- **Hypothesis**: The Rust test keeps every assertion of the five modules, so
  deleting them loses no check. Tracked Python files fall from 598 to 593.
- **Measurement**: `git ls-files '*.py' | wc -l`; the hosted `cargo test` run
  of `component_parity` (25 tests); the count of assert statements per module
  against the rows and harness steps made from them; each row checked on the
  real output of both engines before the push; two generator runs compared.
- **Success**: 25 of 25 tests pass on hosted CI; 245 of 245 assert statements
  have a row, a harness step or a Rust unit test; 800 of 800 rows hold on the
  output of both engines (the fault run has one engine); the plant changes
  its answer; two generator runs give the same data file; the count is 593.
- **Pivot**: 1 assertion without a row, or 1 row that fails on either engine,
  keeps its Python module in the tree.
- **Anchor**: McKeeman (1998),
  [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Parity gaps outside the component cases (#299, 2026-12-15)

Baseline at `7a036b661`: the native client speaks plain HTTP only, reads
no chunked reply, follows no redirect, and refuses `NaN` in JSON. Judge
evidence prints serde's number text and sorted dict keys. Engine output
that is not UTF-8 fails with a made-up message, and `--aloud` hands the
run to Python.

- **Hypothesis**: one added differential case per gap fails on the
  baseline Rust code and passes after the fix.
- **Measurement**: `heavy-run cargo test --locked -p careerbrew-xtask --test
  rust23` and `heavy-run cargo test --locked -p careerbrew-cli --test
  step_rust21 drill_speak` on hosted CI.
- **Success**: 16/16 component cases with exactly 8 float leaves and zero
  violations. The 3 planted write controls still fail.
- **Pivot**: a gap that the harness cannot observe is recorded below as an
  evidence limit, not as a passing case.
- **Anchor**: Basili, Caldiera and Rombach (1994), "The Goal Question
  Metric Approach", Encyclopedia of Software Engineering.

Six component cases cover the six observable gaps. Each case runs the same
script on both sides against its own fixture server or fake engine:

| Gap (#299 item) | Case | What both sides must print |
|---|---|---|
| 1. HTTPS transport | `https-transport` | A self-signed fixture made at run time by the system `openssl`: refused until `SSL_CERT_FILE` names it, then answered, for the judge and `models.complete` |
| 2. Chunked and redirect replies | `http-replies` | A chunked answer; 302 and 303 followed as a GET; 307, a missing `Location` and a loop fail as urllib fails; the judge carries the token to another origin, and `models.complete` refuses that hop (connector policy) |
| 3. Python `repr` of evidence | `judge-repr` | `str()` of floats (`1e+16`, `inf`, `nan`), big ints, lists, dicts in key order, repeated keys, escaped characters |
| 4. NaN and Infinity in JSON | `json-nonfinite` | `NaN`, `Infinity`, repeated keys, a byte order mark and a big int in a reply |
| 5. Non-UTF-8 engine output | `voice-decode` | Python's exact `UnicodeDecodeError` text for stdout, then stderr, before the exit code |
| 6. `drill speak --aloud` | `drill-aloud` | `say` gets the question when it is on PATH; its exit code does not matter |

What changed:

- The client is `ureq` (rustls with ring, the same pinned crates as
  `crates/sources`). It trusts the bundled Mozilla roots and the PEM file
  in `SSL_CERT_FILE`. It follows redirects itself with urllib's rules:
  301 to 303 turn a POST into a GET, 307 and 308 fail for a POST, and
  4 repeats or 10 hops fail. `models.complete` adds the connector policy:
  a corporate local route stays local, there is no HTTPS downgrade, and a
  request with a token never moves to another origin.
- Replies decode with the vault's `json.loads` port, so `NaN`, `Infinity`,
  repeated keys and big ints read as in Python. Evidence prints through
  `str()` over that decoded value.
- The native `drill.speak` route runs `say` after the question line, as
  Python does. The `step_rust21` test uses a silent fake `say`.

Evidence limits (not observable as a differential case):

- Item 7: the `evals/run.py` orchestration stays with `rust-27d` (its row in
  the follow-up table).
- Item 8: the component's `voice::Practice` still backs onto the rust-20
  tutor engine. The production route already uses the rust-21 teacher, and
  `step_rust21 drill_speak` compares it with Python.
- Item 9: `write_counts` compares one snapshot before and one after each
  phase, so a path written twice in one phase counts once. Event row counts
  and the planted duplicate control still catch repeated writes that change
  the file.
- A non-finite float as the reply `content` itself has no
  `serde_json::Value` form. The judge reads it as "no text", as Python does;
  `models.complete` returns `null` where Python returns the float.
- Like the old client, `ureq` here reads no `HTTP_PROXY` or `HTTPS_PROXY`.

#### Project archive and unarchive (#1542, #303)

- **Hypothesis** — The same locked writer can save archive and activation changes for ordinary projects while preserving each command's message.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test step_rust24` on hosted `native-cli`. Compare stdout, status, events and saved files with Python on new and previously archived records.
- **Success** — Both commands save ordinary projects with zero differences. Repeating archive keeps the original date. Unsupported kinds perform zero native writes.
- **Pivot** — Forward any case with different output, stored status or events to Python before the write.
- **Anchor** — [Project archive rules](../src/careerbrew/work/projects.py) at `011bda764` (2026).

The CLI saves archive and unarchive changes under the same project lock
as activation and deactivation. Archiving an already inactive project
retains its original status date. Prep projects still need readiness
checks and promises have a separate closure state. Rust forwards both
kinds to Python before changing the file, including when given `--force`.

#### Project source removal and undo (#1569, #303)

- **Hypothesis** — Rust can remove one exact watch source and restore the same entry at its original position without losing a newer edit.
- **Measurement** — In hosted `native-cli`, compare the real command with Python on synthetic project files. Check exit codes, messages, events and YAML after normalizing only the generated token. Replay the printed undo command.
- **Success** — All four #424 cases agree. Each removal saves one version 4 token. Undo preserves the checked status, reference and order. Ambiguous, stale, repeated and duplicate requests make zero project changes.
- **Pivot** — Keep Python assertions for any mismatch or command that still forwards. Refuse unsupported files before any write.
- **Anchor** — [Python source removal and restoration](../src/careerbrew/work/projects.py#L510-L547) at `011bda764` (2026).

The Rust handler for `work project source --remove` matches the exact saved
reference. It asks for a kind if that reference occurs more than once.
Check the whole source list before reporting ambiguity. Leave shared YAML
nodes to Python. The project lock must precede key creation. A failed trace
after a committed removal must still return one usable undo command. If
either guard changes a file or the launcher retries, keep the change out
of the train. Hosted `step_rust24` exercises both failure paths.
The printed undo command restores the saved row at its old index. A later
removal replaces the token. Re-adding the source prevents an overwrite.
The [CLI checks](../crates/cbcli/tests/step_rust24.rs) compare the saved
file and both command paths with Python.

#### Restricted project watch list (#1573, #303)

- **Hypothesis** — The Work page reader can produce the same active project JSON as Python for an agent without business access.
- **Measurement** — Compare Python, the launcher and the native command in hosted `native-cli`. Exercise both Pages links from #424, a checked source, archived and inactive records, a private status reason and an update.
- **Success** — All served outputs and events match exactly. Zero title, status, private reason or update text values leak. Both links keep their full path, query and fragment. Retire the remaining Python test file for #424.
- **Pivot** — Keep Python for unsupported records and retain the test file for any missing assertion or mismatch.
- **Anchor** — [Python project watch list](../src/careerbrew/work/projects.py) at `011bda764` (2026).

The restricted JSON list uses the Work page reader for active projects.
Python handles prep projects so the JSON keeps their readiness gates.
It selects the public fields of each row and source. The [command
tests](../crates/cbcli/tests/step_rust24.rs) also repair a watch list and
absorb a Pages URL that looks like an issue.
For active JSON on a pipe, the reader uses each installed plugin's
`agent_reads` and the intersection of host permissions (#1698).
The terminal, business grants, all-project and inactive listings still use Python for populated homes.
Keep the Python Pages reader check while Python can still select a reader.
A missing plugin folder or invalid policy must hand over before any write.

### rust-24: Port reports, metrics, checkups and remaining domain helpers

#### Local checkup history (#303, #232)

**Hypothesis.** Both checkup runners can use one Rust reader and writer
and keep the same per-machine history and the page's last-run line.
**Measurement.** Run `cargo test --locked -p careerbrew-cli --test checkup_history`
and `cargo test --locked -p careerbrew-xtask --test repo_monitor checkup`
against temporary repositories and a separate state directory.
**Success.** Match the first run and a blocked rerun after two commits,
the printed count, the page label, the UTC timestamps, all three results
and separate plugin state. Reject both invalid writes. Retire the
history module and its Python test file.
**Pivot.** Keep the Python entry point on one changed valid history row,
one state write outside the test folder or a missing page label.
**Anchor.** [Git 2.43 rev-list](https://git-scm.com/docs/git-rev-list/2.43.0)
(2023) defines the commit range and its count.

From the checkout root, use
`cargo run --quiet --locked -p careerbrew-cli --bin checkup-runs -- last NAME [REPO ...]`
to show a plugin's previous result. Use `record NAME RESULT [REPO ...]`
after `--` to save its next result. `python -m careerbrew.checkup_runs` stays for
plugin checkups until #1986: it starts this program. Both share the original JSON files.
The page renderer and telemetry summary still use Python.
An invalid name in `last` reports no earlier checkup and exits 0 without
opening a file. An invalid name in `record` still fails. Saved checkout
names use the same ASCII escapes as the original Python writer.

**Review prediction for #1428.** Treating an invalid lookup as a missing
record and escaping non-ASCII JSON will restore the original behavior.
Run `cargo test --locked -p careerbrew-cli --test checkup_history`.
Require exit 0 and the missing-history line for both invalid lookups,
zero state writes and byte-identical JSON for a Unicode checkout.
Revisit the change on any difference. The reference is
[Python 3.13 JSON encoding](https://docs.python.org/3.13/library/json.html#json.dump) (2024).



- **Depends on:** `rust-06`, `rust-17`, `rust-18`, `rust-19`, `rust-23`.
- **Boundary:** content-free observability and local presentation builders.
- **Change:**
  - Port report builders and their lifecycle, charts, metrics exports, review
    outcomes, checkups, wizards, checklist state, and the `changes.check` and
    pivot orchestration.
  - Reuse the native event and hash primitives. Never write them twice.
  - Keep public allowlists, local business detail, stable cache keys and the
    current UI templates.
  - Audit the inventory for any domain module that is still Python.
- **Inputs:** `src/careerbrew/{report,runs,charts,metrics_share,repo_health,changes,events,telemetry,field,time_saved,signals,review,checkup,checkup_runs,wizard,checklist}.py`.
- **Outputs:** native report and metric builders; the full `changes.check`.
- **Gate:** 100% of report, metric and export contracts agree; 0 new public
  fields, content-bearing telemetry or missing long-run pages.
- **Component pre-registration (2026-11-27):** source base
  `fc24028fede8899426aa1c6e26ef3ed9354d1f46` (the rust-15 branch, PR 233).
  The component registers `target/release/reports-component` (crate
  `careerbrew-reports`) for a seven-case real Python differential workload:
  `events.clean`, the telemetry allowlist and `to_event`, the public repo-health
  export (`collect`, `validate`, `write_rows`) with the run summary readers of
  `report.py`, time saved, field totals, chart markup and the checklist. It
  reuses the native vault events, settings and canonical value code and the
  policy leak scan; it never writes them twice. Typed seams take the machine
  label (`field.MachineLabel`) and the checklist facts (`checklist::Facts`), so
  the parallel rust-17, rust-18, rust-19 and rust-23 work stays unmerged here.
  No route starts it, and production dispatch is unchanged.
- **Prediction:** every differential case agrees byte for byte and semantic
  write maps agree; the planted `extra`, `missing` and `allowlist` controls are
  rejected; and native process-tree CPU-time p95 and peak RSS stay at or below
  1.10 times Python baseline B. Any disagreement, accepted plant, privacy leak
  or ratio above 1.10 B keeps Python.
- **Measurement:** `heavy-run cargo xtask migration verify --step rust-24 --python "$PWD/.venv/bin/python" --out <new-absolute-verify>`;
  `CAREERBREW_ALLOW_LOCAL_TESTS=1 heavy-run cargo test --locked -p careerbrew-xtask --test rust24`;
  then baseline, measure (30 pairs) and decide as in rust-15.
- **State (2026-11-27):** local verify passes 7/7 with zero violations; the
  three planted controls fail as predicted. Baseline and measure: pending the
  batched hosted run (owner decision 2026-11-27). Not yet ported: `runs.py`
  builders and `report.finish`, `checkup`, `checkup_runs`, `wizard`, `review`,
  `signals`, `metrics_share`, `changes.check` and pivot orchestration, the
  telemetry send and consent, and the 29 CLI handlers.
- **Review follow-up (issue #349, 2026-12-12):** the `extra`, `missing` and
  `allowlist` plants no longer read the environment in shipped crate code.
  `crates/reports/src/plant.rs` holds them in a process-scoped flag that only
  the synthetic driver (`synthetic::run_all`) sets from
  `CAREERBREW_RUST24_PLANT`, so `telemetry::string_ok` can never pass an
  unknown key in a production process, whatever its environment. **Evidence
  limit:** rust-13 to rust-18 and rust-24 share one write-trace variable,
  `CAREERBREW_RUST13_WRITE_TRACE`, because the trace is a hook in the shared
  vault store (`crates/vault/src/store.rs`), not a per-step setting. Each
  verify side runs with a cleared environment in its own fresh home and
  trace file, so two steps' traces never mix; the name tells a reader
  nothing about which step wrote a trace.

#### Checklist facts from the shared web view (#300, 2026-12-14)

- **Hypothesis**: The native `checklist` command can print the done marks
  from the native `/api/checklist` view (rust-29d) instead of keeping its own
  readers. At 52790a85a it serves only a data folder with none of the files
  its steps read, so 0 of the 5 file-based marks (work tool, watcher, task,
  goal, inbox) are read natively.
- **Measurement**: Run `cargo test --locked -p careerbrew-cli --test
  step_rust24 checklist` on hosted CI. Compare stdout, exit code, files and
  events with Python for a fresh folder, a goal file, every step done, a
  partly done folder, and two shapes left to Python.
- **Success**: 5/5 file-based marks are read natively with 100% parity in
  every served case; the two left-to-Python shapes refuse (exit 64) with no
  output and no event.
- **Pivot**: At 1 mismatch, keep that file's shape on Python (the old
  "no file exists" rule) and fix the shared view first, since the web app
  reads the same code.
- **Anchor**: [the rust-29d `/api/checklist` view and its parity cases
  (2026)](../crates/web/src/work_views.rs) at 52790a85a;
  Munafò et al. 2017, doi:10.1038/s41562-016-0021 (pre-registration).

The CLI handler in `crates/cbcli/src/steps/rust24.rs` calls
`careerbrew_web::work_views::get(.., "/api/checklist")` and prints its
answer as `cmd_checklist` does. It keeps the rust-24 clock and redaction
checks. It adds no reader of its own, so the web view and the CLI cannot
drift apart. A shape the view leaves to Python (a plugin, a YAML date in a
goal, a task in the old one-`link` form, a file the vault cannot read)
refuses before any write. Production routes are unchanged:
`checklist` was already routed native.

#### Company and page pivots (#908, 2026-12-15)

- **Hypothesis**: At 7a036b661 the native `changes` command hands every
  difference to Python. With no evaluation reports to rebuild, it can
  mark interview prep stale and log company and page changes itself.
- **Measurement**: Run `cargo test --locked -p careerbrew-cli --test step_rust25 changes`.
  Use the existing pinned clock and synthetic Python snapshot. Add, change
  and remove companies, drop tracked pages with and without a known company,
  and preserve an existing prep mark and log. Compare direct native and
  routed runs to Python for exit, stdout, files and events with only the
  shared test harness normalization. Check refusal with reports, a ladder
  change or invalid marks before writes. Use the hosted rust-24 batch for
  the component resource check (30 pairs).
- **Success**: 100% agreement, zero extra writes or public fields. Component
  CPU p95 and peak RSS must each stay at or below 1.10 times Python.
- **Pivot**: Keep a case on Python on one discrepancy, one privacy violation
  or either ratio above 1.10. The component benchmark alone does not prove
  the CLI path's speed.
- **Anchor**: [Python check and pivot (2026)](../src/careerbrew/changes.py)
  and [prep marks](../src/careerbrew/prep.py) at 7a036b661.
  Munafò et al. 2017, doi:10.1038/s41562-016-0021.

**Encrypted folder extension (same base and thresholds)**. Predict that
an existing encrypted snapshot supports the same five differences without
creating a key. In the same suite, compare the three decrypted output files
and require all three to stay sealed. Refuse an unreadable encrypted event
log before any write. A single mismatch keeps sealed pivots on Python.

**Compatibility finding (ea0f67240)**. The first comparison failed for both
storage modes. Python removes the last letter of each section name. For
`companies` that gives `companie`, so the CLI prints `noted` and writes no
prep mark for that entry. Preserve this behavior until the reference changes.
For the same five differences, require one snapshot write, one prep mark
from the known page, five private rows and one count event. A repeat run
must add zero writes. Also compare a company-only change with a report
present. It must not rebuild strategy or touch prep. Keep the same suite,
normalization and pivot thresholds.

The existing native `changes` route lives in
[`rust25.rs`](../crates/cbcli/src/steps/rust25.rs). It keeps the company
records it hashes and uses the jobs reader to detect evaluation reports.
In a plaintext or encrypted folder, it records company changes and marks
prep stale for companies citing a removed page. The private log holds the
action text. The `changes.pivot` event carries only the count.

Fetching pages, installed plugins, and ladder or plugin changes still
require Python. The handler checks these
before replacing the snapshot. After writing starts, an I/O error stops the
command so a second implementation cannot replay a partial update.

#### Strategy rebuilds on removed pages (#949, 2026-12-15)

- **Hypothesis**: At 1c3718c4439ca235220f204453b908fc38e5e3c6 the native
  check refuses every page removal with reports. The native jobs builder
  can serve both removed pages in the existing pivot fixture with a scored
  evaluation, in plaintext and with an existing encryption key.
- **Measurement**: Run `cargo test --locked -p careerbrew-cli --test step_rust25 changes`
  and `cargo test --locked -p careerbrew-cli --test step_rust19 jobs_strategy`.
  Use the shared pinned clock and harness normalization only. Compare Python
  and native output, exit, files, decrypted records and events. Trace writes
  across a repeat. Test refusal with invalid choices. Run the hosted rust-24
  component batch (verify, measure 30 pairs, decide) separately.
- **Success**: 100% agreement. Expect two strategy saves and two strategy
  events, one per page as in Python, zero on repeat and zero extra public
  fields. Component CPU p95 and peak RSS each stay within 1.10 times Python.
- **Pivot**: Keep Python after one mismatch, any privacy violation or either
  ratio above 1.10. Component timing does not measure this CLI route.
- **Anchor**: [Python pivot (2026)](../src/careerbrew/changes.py) and
  [strategy builder](../src/careerbrew/jobs/strategy.py) at 1c3718c44.
  Kalibera and Jones 2013, doi:10.1145/2464157.2464160.

When a page disappears and evaluation reports exist, `changes` prepares
the plan with the [native jobs builder](../crates/career/src/strategy.rs)
before writing the snapshot. Each removed page saves the plan and emits
`jobs.strategy` before its prep marks, even if no company cites that page.
The command prints only pivot lines. Company changes alone skip the build.
Unsupported strategy inputs and corporate runs with reports and removed
pages return to Python before writes. To roll back this case, restore the
refusal for page removals with reports in `apply_pivots`.

#### Sealed baseline and key setup on first use (#962, 2026-12-16)

- **Hypothesis**: At 6d1395f50 the native `changes` command refuses every
  snapshot write without pivots in an encrypted data folder. That covers
  the first run with no key yet and the first run with an existing key.
  It can load the key, or create it as `keyfile.load_key(create=True)`
  does, and then write the sealed baseline itself.
- **Measurement**: Run `cargo test --locked -p careerbrew-cli --test step_rust25 changes`.
  Use the shared pinned clock and harness normalization only. For a
  folder with no key and a folder with an existing key, compare Python
  and native exit, stdout, files and events. Also compare the decrypted
  snapshot and the key file mode. Remove the key from a folder with
  sealed data and check that the native run refuses (exit 64) before any
  write. Run the hosted rust-24 component batch (verify, measure 30
  pairs, decide) separately.
- **Success**: 2/2 sealed first-run cases served with 100% agreement. Both
  sides store the same decrypted snapshot, and both key files have mode
  0600. The missing-key case writes 0 files. Component CPU p95 and peak
  RSS each stay at or below 1.10 times Python.
- **Pivot**: Keep sealed baselines on Python after one mismatch, one
  privacy violation or either ratio above 1.10. Component timing does not
  measure this CLI route.
- **Anchor**: [Python key setup (2026)](../src/careerbrew/keyfile.py) and
  [snapshot write](../src/careerbrew/changes.py) at 6d1395f50.
  Munafò et al. 2017, doi:10.1038/s41562-016-0021.

In an encrypted folder, a run without pivots loads the key before it
writes the snapshot. With no key and no sealed data, it creates the key
at mode 0600, as Python does. A missing key with sealed data refuses
before any write, and Python then reports the error. To roll back this
case, restore the encrypted-folder refusal before the snapshot write in
`changes`.

#### Ladder changes with a case that cannot be assessed (#1013, 2026-12-16)

- **Hypothesis**: At 4a8efac57 the native `changes` command refuses every
  ladder difference, so it serves 0 of the 3 ladder change kinds (added,
  changed, removed). When the saved ladder is unknown, or the ladder lacks
  the saved target level, `promo.assess` raises `LadderError` before it
  reads evidence. Python then writes no promotion document and no plan.
  It only records `ladder needs attention`. The native command can serve
  both error cases from the ladders it already reads for the hash.
- **Measurement**: Run `cargo test --locked -p careerbrew-cli --test step_rust25 changes`
  on hosted Linux. Use the shared pinned clock and harness normalization
  only. For an unknown saved ladder and for a missing target level,
  compare Python, direct native and routed runs for exit, stdout, files
  and events. Cover added, changed and removed ladders, alone and mixed
  with company and page changes, in a plaintext and an encrypted folder.
  Trace writes across a repeat. With the default settings (a case Python
  can assess), check that the native run refuses (exit 64) before any
  write. Run the hosted rust-24 component batch (verify, measure 30
  pairs, decide) separately.
- **Success**: 3/3 ladder change kinds served in both error cases with
  100% agreement. One snapshot write, zero writes on repeat and zero extra
  public fields. The assessable case writes 0 files. Component CPU p95 and
  peak RSS each stay at or below 1.10 times Python.
- **Pivot**: Keep ladder changes on Python after one mismatch, one privacy
  violation or either ratio above 1.10. Component timing does not measure
  this CLI route.
- **Anchor**: [Python pivot (2026)](../src/careerbrew/changes.py) and
  [`promo.assess`](../src/careerbrew/work/promo.py) at 4a8efac57.
  Munafò et al. 2017, doi:10.1038/s41562-016-0021.

The handler keeps the levels of each ladder it hashes. For a ladder
change it reads the saved `ladder` and `target_level` (defaults
`generic-swe` and `senior`) and builds the error text as `promo.assess`
does: `unknown ladder <id>; have [...]` or `level <level> not in [...]`.
Each ladder row then records `ladder needs attention: <error>`. Ladder
rows come first, before company and page rows, as in `changes.check`.
The private log holds the text. The `changes.pivot` event carries only
the count.

Settings that are not text, a saved team that is not text and names outside
printable ASCII return to Python. Assessable cases follow the rules below.
To roll back the attention case, restore the `same_section` check for
`ladders` in `changes`.

#### Offline promotion replanning after ladder changes (#1079)

- **Hypothesis**: At `8d142e8f2`, the native `changes` route serves 0 of 3
  assessable ladder change kinds. Reusing the native promotion renderer and
  empty day planner will serve all 3 when the model is off and no scheduling
  inputs are present.
- **Measurement**: `heavy-run cargo test --locked -p careerbrew-cli --test step_rust25 changes_ladder_replan`
  compares Python, direct native and routed runs on synthetic data. Compare
  file bytes and events, repeat the check, and test the refusal controls.
- **Success**: 3/3 kinds served with 100% agreement, one metrics row per
  pivot, and zero writes on repeat or refusal.
- **Pivot**: Keep the case on Python after 1 mismatch or extra write.
- **Anchor**: [Python pivot](../src/careerbrew/changes.py) and
  [day planner](../src/careerbrew/day/planner.py) at `8d142e8f2`.
  Munafò et al. 2017, doi:10.1038/s41562-016-0021.

The native `changes` command rebuilds the
promotion document and today's plan after a ladder or plugin change. It uses the
selected built-in or user ladder and existing evidence. It saves the document
and one `promo_coverage` row per ladder change. It emits `work.promo` and
`day.plan` in the same order as Python. It writes the plan only when the plan
bytes change. A repeat with no ladder changes writes no plan or metrics.

Plaintext homes are covered here and sealed homes in the next section.
Tasks, goals, plugins and model routes are covered by the
[next port](#plugin-changes-page-fetches-and-full-replans-in-changes-1835).
The rust-24 component resource batch measures its registered reports and
metrics workload separately. To roll back this capability, return `None`
from the assessable arm in `ladder_pivot`.

#### Offline promotion replanning in a sealed home (#1095)

- **Hypothesis**: After the plaintext replan above, the native `changes`
  route serves 0 of 3 assessable ladder change kinds in a sealed home,
  because the planner context refuses a home without the `.plaintext`
  marker. The route already reads sealed ladders, settings, evidence and
  metrics through the vault, and `metrics.jsonl`, the day plan and the
  private pivot rows are written through the same store. It can serve all
  3 kinds with the output and records Python writes.
- **Measurement**: `heavy-run cargo test --locked -p careerbrew-cli --test step_rust25 changes_ladder_replan_sealed`
  on hosted Linux. Seal the ladder, settings and evidence of a synthetic
  home. Compare Python, direct native and routed runs for exit, stdout,
  files and events. Compare the promotion document and the decrypted
  snapshot, metrics, day plan and private pivot rows. Trace writes across a
  repeat. Run the hosted rust-24 component batch (verify, measure 30 pairs,
  decide) separately.
- **Success**: 3/3 change kinds served, 100% contract agreement, 0 extra
  public fields, 0 unexpected plaintext records (every record outside
  `out/` and `logs/` stays sealed) and 0 writes on replay. Component CPU
  p95 and peak RSS each at most 1.10 times Python.
- **Pivot**: Keep the sealed case on Python after 1 parity or privacy
  failure, or either resource ratio above 1.10.
- **Anchor**: [Python pivot](../src/careerbrew/changes.py),
  [`promo.write_doc`](../src/careerbrew/work/promo.py) and
  [`store.append_jsonl`](../src/careerbrew/store.py) at `2f5fd1f07`.
  Munaf\u00f2 et al. (2017), doi:10.1038/s41562-016-0021. Kalibera and
  Jones (2013), doi:10.1145/2464157.2464160.

A sealed home takes the same route as a plaintext home. The promotion
document stays plaintext, as `out/` is plaintext by design. Metrics, the day
plan and the pivot rows are sealed, one metrics row per ladder change. A
sealed home with no key refuses before any read can create one. A sealed
home also refuses the inputs the plaintext route refuses: tasks, goals,
redaction inputs and estimate calibration rows. To roll back this
capability, restore the plaintext-marker check in `plan_ctx` for the
promotion case.

#### Plugin changes and full replans in `changes` (#1835)

- **Hypothesis**: At 3dfebeb06 the native `changes` command hands 2 input
  kinds to Python: a changed plugin, and a replan with tasks, goals, plugins
  or a model. Rust can serve both.
- **Measurement**: `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites=step_replan`.
  Each case runs Python and Rust on made-up homes and compares exit code,
  output, saved files and, with a fake model server, the model request.
- **Success**: 2/2 input kinds served and 0 differences from Python.
- **Pivot**: Keep a kind on Python after 1 difference, or when it needs more
  than 600 changed lines of source.
- **Anchor**: [Python pivot](../src/careerbrew/changes.py) at `3dfebeb06`.
  Munafò et al. 2017, doi:10.1038/s41562-016-0021.

Some parts still return to Python before the first write: a plugin home with
source pages, a home the native planner cannot read, and damaged saved files.
Each has a row in `config/handover-ledger.csv`.

Beside the files of the promotion case, a re-plan takes the shared rule of the
day commands (`shared_home_file` in `rust15.rs`, which holds `other_record`).
So an `init` home, the census's used home and a home with a local calendar
re-plan in Rust. A file that no day command reads is ignored (#2168), so it does not stop a re-plan. A run with `--fetch` builds the plan once, before
the first request.
A ladder or level name may hold any printable ASCII text, such as spaces and
brackets, as in Python. A name with `/` or of more than 100 characters stays
with Python.

#### Project rules under the writer lock (#1582, #303)

- **Hypothesis** — The native project writer can replace or clear one project's standing rules without showing their contents or changing another project.
- **Measurement** — Run `gh workflow run ci.yml --ref feat/303-project-rules -f part=native-cli`. Compare the launcher, Rust and Python on create, replace, clear and the length boundary.
- **Success** — All four edits match. Zero rule text in output or events, zero changes on handover and zero changes to other projects.
- **Pivot** — Forward any text whose Python validation Rust cannot match before writing. Keep the #438 tests while session reuse and owner actions can call Python.
- **Anchor** — [Python standing rules](../src/careerbrew/work/projects.py) at `011bda764` (2026).

A concurrent edit to a second project must survive the rules change.
Insert the edit between reads and expect zero overwrites. A shared YAML
record must go to Python without any change to either project.

The owner can replace or clear one line of standing rules with
`work project rules-set --yes`. Rust accepts printable ASCII, trims
outer spaces and enforces the 1,000-character limit. It hands other
text to Python before saving. The confirmation and event omit the rule.

#### Project writes and editor conflicts (#1616, #303)

The interactive editor still runs in Python. Each editor gets a separate temporary folder.
Before replacing the project file, the editor takes the same lock as the Rust writers and checks the original text again.
A stale edit exits 1. Closing the editor removes its plaintext copy.
The lock file stays in place so two writers cannot lock different inodes.
Both web readers ignore the empty lock and count a nonempty file as a change.
The [CLI regression](../crates/cbcli/tests/step_rust24.rs) compares the Python and Rust tokens on the same files.
A denied native save reports `permissionerror` and exits 2, even when the old and requested text match.

#### Confirmed project removal (#1576, #303)

- **Hypothesis** — Rechecking references under the project lock lets Rust remove a confirmed project without deleting notes or leaving a broken link.
- **Measurement** — Run `gh workflow run ci.yml --ref feat/303-project-remove -f part=native-cli`. Compare messages, exits, files and events against Python for a missing confirmation, a missing project, a ranked project with notes, an unranked project and a project in use.
- **Success** — Zero differences in the five cases. No task or note changes. No writes on an unsupported shape.
- **Pivot** — Hand unsupported references or priority settings to Python before deleting anything. Keep any Python tests that still exercise a fallback.
- **Anchor** — [Python project removal](../src/careerbrew/work/projects.py) at `011bda764` (2026).

Rust checks the other records twice, including once under the project lock.
If a team plugin can set priorities and there is no local list, Python
handles removal before Rust creates the lock or changes a record.
A test adds a reference between reads. The command must leave both
projects and the new link intact. Aliases must reach Python without
a write. A lost link or rewritten alias blocks the change.
The command lists each referring project once. An unsupported link, memory
field or priority setting goes to Python before the record changes.
Keep the wider #172 suite while it also checks the watcher and inbox.

#### Project activation and deactivation (#302)

- **Hypothesis**: Native project activation and deactivation preserve the status history and emit the same archive events as Python.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust24 route302` on synthetic projects with a pinned UTC clock. Compare stdout, status, files and normalized events against Python at 1c3718c4439ca235220f204453b908fc38e5e3c6. Check transitions, repeated requests, missing projects, commitments and prep gates.
- **Success**: 2/2 actions served, 100% agreement, zero extra writes. Hosted CPU p95 and peak RSS each at most 1.10 times Python before final activation.
- **Pivot**: Keep any case with one mismatch or a ratio above 1.10 on Python.
- **Anchor**: Kalibera and Jones (2013), https://doi.org/10.1145/2464157.2464160.

Both routes use the same project lock and YAML writer. A repeated
deactivation preserves the original pause date. Commitments require the
promise commands. Python still checks prep readiness and handles records
with redaction inputs or unsupported YAML.

#### Project update refusals (#1556, #303)

- **Hypothesis** — The native update writer forwards before it changes a malformed history or interprets a naive clock on a day with two UTC offsets.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test step_rust24` on hosted `native-cli`. Check the exit code, file tree and events for each refusal. Compare a normal day with live Python.
- **Success** — Two exits of 64 with zero output, file changes or events. The same command succeeds natively the next day with zero differences from Python.
- **Pivot** — Investigate any changed byte, new event, unexpected exit or difference on the ordinary day.
- **Anchor** — [Clock guard in the project writer](../crates/cbcli/src/steps/rust16.rs) at `20fee7a24` (2026).

The [refusal cases](../crates/cbcli/tests/step_rust24.rs) use a scalar
history and a Toronto clock without an offset. The following day, the
same 09:00 update must save a 14:00 UTC timestamp.

#### Native project updates (#1538, #303)

- **Hypothesis** — A validated `work project update` can save the newest 20 updates in Rust with the same message, file and events as Python.
- **Measurement** — On hosted `native-cli`, run `cargo test --locked -p careerbrew-cli --test step_rust24` against synthetic projects. Compare real writes, a full history, unknown projects and bad inputs.
- **Success** — Each supported update exits 0 with one matching `work.project` event and zero differences in stdout, stderr or saved files. A full history loses exactly the oldest row.
- **Pivot** — Keep a case on Python if a message, row or event differs, or if a refusal writes an update.
- **Anchor** — [Project update writer](../src/careerbrew/work/projects.py) at `011bda764` (2026).

The CLI saves printable ASCII project updates through the same locked
writer as project source checks. It keeps the latest 20 changes and reports
the update kind and UTC time. The event excludes the project name and
update text. Non-ASCII labels, unsupported records and a changed write plan
still go to Python before Rust saves the record. The writer takes its
timestamp after acquiring the project lock and rechecking the snapshot.

### rust-25: Replace the HTTP server behind the unchanged UI

- **Depends on:** `rust-03`, `rust-04`, `rust-14`, `rust-16`, `rust-17`,
  `rust-18`, `rust-19`, `rust-20`, `rust-21`, `rust-22`, `rust-23`, `rust-24`.
- **Boundary:** localhost HTTP, auth, cookies, cache and the change feed.
- **Change:**
  - Port routes, error envelopes, request limits, action dispatch,
    authentication, cookies and origins, static serving, cache and change
    versions, and concurrent request behaviour.
  - Keep the React views, the TypeScript UI tooling and the browser tests.
  - Replace backend-specific launch and probe commands inside the kept browser
    tests (for example `web/e2e/signin.spec.ts`) with native CLI or test
    adapters. Their generated shell stubs and seed helpers port in `rust-27`.
  - Run the real built UI against the native server.
- **Inputs:** `src/careerbrew/server.py`; the `web/src/api.ts` contract;
  `web/e2e/`; the server-facing web files in the owner map.
- **Outputs:** the native HTTP server.
- **Gate:** 100% of HTTP and action contracts and all existing browser stories
  pass; 0 auth or origin bypasses, burst resets or idle refetch churn; 0
  intended visual changes.
- **Work projects route follow-up (#1073)**:
  - **Hypothesis**: The native front can show active and inactive projects
    from standard saved records using the shared project status rules.
  - **Measurement**: Compare Rust and Python responses and file receipts in
    `uv run pytest -q tests/unit/test_rust25_component.py`. Run the
    rust-25 hosted migration batch with 30 pairs.
  - **Success**: All contracts pass with zero missing or extra project
    rows, file writes or access bypasses. CPU p95 and peak RSS are each at
    most 1.10 times the paired Python baseline.
  - **Pivot**: One mismatch, write, access bypass or ratio above 1.10 keeps
    the affected records on Python.
  - **Anchor**: US-107 and Kalibera and Jones (2013),
    https://doi.org/10.1145/2464157.2464160.
- **Cache and warmer follow-up (#1073)**:
  - **Hypothesis**: Open asks reuses a response until its clock, expiry,
    data or an accepted POST invalidates it. An idle warmer does not rebuild.
  - **Measurement**: Run `uv run pytest -q tests/unit/test_rust25_component.py`
    and `cargo test --locked -p careerbrew-web` on Linux. Run the rust-25
    hosted migration batch with 30 pairs.
  - **Success**: All cache, HTTP and action contracts pass, with zero idle
    rebuilds or access bypasses. CPU p95 and peak RSS are each at most 1.10
    times the paired Python baseline.
  - **Pivot**: One stale answer, access violation, idle rebuild or ratio
    above 1.10 keeps the previous handler in place.
  - **Anchor**: Kalibera and Jones (2013),
    https://doi.org/10.1145/2464157.2464160.
- **Web card review (rust-25, #1073):** pre-registered before the hosted run.
  - **Hypothesis**: The native front can record a card review with the shared
    FSRS code, so `POST /api/cards/<id>/review` needs no Python handler. Web
    routes sent to Python fall from 25 to 24.
  - **Measurement**: Run `uv run pytest -q tests/unit/test_rust25_component.py`
    and `cargo test --locked -p careerbrew-web` on hosted Linux.
  - **Success**: 6 of 6 `cards-review-*` cases match Python in status, headers,
    body, events and written files, with no Python on hand. 0 other cases
    change.
  - **Pivot**: 1 or more differences keeps the route on Python.
  - **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).
  - A Review interval gets a random fuzz, as in py-fsrs, so the byte cases
    cover the new, lapse, leech and refusal paths, which have none. A separate
    test checks a fuzzed interval against the ones py-fsrs gives.
  - The `fsrs` crate computes in `f32`, so card difficulty differed from Python.
    The CLI's `f64` port moved to `crates/tutor/src/fsrs.rs`, and both routes
    use it.
  - A native POST that started a data write never forwards: a panic or a
    failure after it answers 500 (`careerbrew_vault::write_mark`, thread
    scope). `server::tests::a_card_review_never_runs_twice` plants the panic.
- **Web PM draft (rust-25, #1073):** pre-registered before the hosted run.
  - **Hypothesis**: The native front can save and reset the PM update draft
    with the Rust learning step, so web routes sent to Python fall from 24 to
    23.
  - **Measurement**: Run `uv run pytest -q tests/unit/test_rust25_component.py`
    and `cargo test --locked -p careerbrew-web` on hosted Linux.
  - **Success**: 2 of 2 native `pm-draft-*` cases match Python in status,
    headers, body, events and written files. 0 other cases change.
  - **Pivot**: 1 or more differences keeps the route on Python.
  - **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).
  - A ranked project, an installed plugin or an unlinked PR or ticket still
    goes to Python.
  - So does a text with a line break only Python splits at, or a `#` before a
    non-ASCII digit: Python may refuse it.
- **Component pre-registration (2026-11-27):** source revision
  `c2136a6633d1ea5a5d0b4d9e1d8edd9bd4c9b38b`; Python oracle
  `tests/oracles/rust25.py`. The design is incremental: a native front
  (`crates/web`, `web-component serve`) binds the public port with a listen
  backlog of 128 and owns the host check, the token header, token expiry
  (`web_token_max_days`), the sign-in cookie (`/api/session`, `Sec-Fetch-Site`
  rules, cookie only on `127.0.0.1`), `/api/session/open`, the corporate
  job-path block, the security headers (CSP, nosniff, no-referrer, CORP,
  no-store), `/api/changes` with `CHANGE_SKIP` and `CHANGE_SKIP_PREFIXES`,
  `/api/tab-key`, the unknown-GET 404 and the static files. Every other route
  is forwarded to a `careerbrew serve` it starts on a private free port,
  through the explicit per-route table `server::ROUTES`, which names the step
  that will port each route's domain. The response cache, its warmer, the
  POST cache clearing and `web.act` events stay in that Python handler until
  the first cached view goes native. Fixture
  `tests/fixtures/web/rust25-cases.json` held 35 native and 10 forwarded
  synthetic requests at pre-registration. `cargo xtask migration verify --step rust-25` sends the
  native cases to `server.make_server` and to the native front in one
  synthetic data root on free OS ports, and compares status, reason, every
  header but `Server` and `Date` in order, and the body. Only the cookie's port
  and the random tab key are normalized. Planted controls (`csp`, `cookie`,
  `body`, `missing`) must each fail. `tests/unit/test_rust25_component.py`
  also runs both servers as processes and compares every case, forwarded ones
  included. Verify requires all native cases with zero contract or privacy
  violations; measure and the CPU-time and tree-RSS ratios follow the rust-14
  rule (at most 1.10 x the paired oracle per regime). Opt-in only:
  `careerbrew config set web_server native` (default `python`); production
  dispatch, `config/native-routes.txt`, shipped crates and activation do not
  change.
- **State (2026-11-27):** component parity for the native front: 35/35 native
  cases and 45/45 cases over both processes match the Python server; four
  planted controls fail as required; baseline and measure: pending the batched
  hosted run (owner decision 2026-11-27). Not yet done: the remaining native
  views, the browser stories against `web_server native`, and the follow-ups
  listed in the `rust-25` task.
- **Foreground serve without Python handoff (rust-25, #1073):**
  pre-registered before implementation.
  - **Hypothesis:** With the native setting and a built web front, `careerbrew
    serve` can replace its CLI process with that front. Requests can still
    reach the Python handler without re-entering native serve.
  - **Measurement:** Run `cargo test --locked -p careerbrew-cli --test
    step_rust28a serve` using isolated launchers. Check the front receives
    the requested port, checkout UI and Python path. Verify the default and
    missing-front cases use the existing Python launcher.
  - **Success:** 3/3 launcher cases pass, with no duplicate server launch and
    zero new request contract failures in the rust-25 batch. CPU-time p95
    and peak RSS remain at most 1.10 times baseline.
  - **Pivot:** Retain the fallback for one wrong launch, unexpected extra
    process, or either resource ratio above 1.10.
  - **Anchor:** The existing `console.NATIVE_EXEC` contract keeps the CLI
    process id when a server takes over. See [Native front](web.md).
  - The CLI passes the port, checkout UI path and Python interpreter to the
    built native front. The delegated Python process serves forwarded routes
    without re-entering native dispatch.

- **Opening the native front (rust-25, #1073):** pre-registered
  before implementation. Depends on the foreground serve capability.
  - **Hypothesis:** With a valid stored token and a built front, native
    `careerbrew open` can start or reuse the selected server. It should
    open the same signed-in link and keep the token out of stdout.
  - **Measurement:** Run `cargo test --locked -p careerbrew-cli --test
    step_rust28a open` with a synthetic home, fake browser and local
    front fixture. Start twice and compare the tracked process and links.
  - **Success:** Both opens return exit zero. Exactly one server starts,
    both browser links agree and zero token bytes appear on stdout. Keep
    Python fallback when a stored token is missing or expired.
  - **Pivot:** Revisit the shared launch path for one duplicate process,
    changed link, token disclosure or missing refusal.
  - **Anchor:** [US-71](user-stories.md#us-71-stay-signed-in-to-the-web-app-across-restarts)
    and the existing `day/web.lock` start contract.
  - Native `careerbrew open` now uses the same launch command as foreground
    serve when it can use the stored token. It tracks the selected front
    before checking readiness and reuses that process on later opens.

- **Starting the selected native web front (rust-25, #1073):**
  pre-registered before implementation. Depends on the foreground serve and
  native open launch capabilities.
  - **Hypothesis:** A native `careerbrew start` that can serve the current
    workflow can honor `web_server native`. It should reuse a healthy tracked
    process or validate the chosen launcher before writing start state.
  - **Measurement:** Run `cargo test --locked -p careerbrew-cli --test
    step_rust28j` with a synthetic home and a tracked native-mode listener.
    Compare command status, run page, events, and data writes with Python.
  - **Success:** The native-mode reuse matches Python and does not start or
    stop an extra server. All existing start tests pass. Missing launcher
    paths remain pre-write refusals.
  - **Pivot:** Keep the Python handoff for a start shape that shows one
    unexpected write, process, or contract difference.
  - **Anchor:** [US-35](user-stories.md#us-35-use-careerbrew-as-a-web-app-with-several-views)
    and the existing start preflight in `rust28a_start.rs`.
  - Native start now accepts the same backend setting as native open and
    checks the chosen launch command before it writes start state.

- **Native views (2026-12-01, issue #452):** a route marked `Ported(step)` in
  `server::ROUTES` is answered by `crates/web/src/views.rs` when its input has
  a shape the native view serves; any other shape (a delegated validator, a
  non-string field, a float or date in `settings.yaml`, a body that is not a
  JSON object) is forwarded to the Python handler, which answers it as
  before. After a native POST the front sends the Python handler one POST to
  `/api/rust25/cache-clear` (no route, so it answers 404), which clears its
  response cache as any POST does, and logs `web.act` itself. Native now:
  `GET /api/config` and `POST /api/config` (rust-02 settings rows), and the
  empty-state views `GET /api/agents` (rust-10: no `work/agents/events.jsonl`
  yet), `GET /api/feed/health` (rust-14: no live source, plugin lock, live
  state, direct cycle or saved standup, and an empty `feed_tool_sources`)
  and `GET /api/notifications` (rust-14: no `day/notifications.json` yet).
  Any stored data for those three views keeps the Python view. The fixture
  holds 48 native and 9 forwarded cases; the native cases run with no Python
  handler behind the front (`web-component --all`, also with
  `CAREERBREW_NATIVE_PYTHON=/nonexistent`). Still forwarded from the
  requested set: `/api/actions` GET and POST (rust-26), `/api/setup`
  (rust-07), `/api/agents` with runs (rust-10), `/api/feed/asks` (rust-13),
  `/api/feed/health` with sources, `/api/notifications` with items and its
  POST routes (rust-14), `/api/work`, `/api/standup` (rust-18), `/api/exercises` (rust-22),
  `/api/drill/voice` (rust-23) and `/api/approvals/<id>/decide` (rust-04).
- **Native controls (rust-28i, 2026-12-02, issue #452):**
  `crates/web/src/acts.rs` answers six data-changing routes itself:
  `POST /api/timing` (rust-24), `POST /api/tasks` and
  `POST /api/tasks/<id>/done` (rust-09), `POST /api/approvals/<id>/decide`
  (rust-04, through `careerbrew_vault::receipts`), and `POST /api/teach/draft`
  and `POST /api/teach/feedback` (rust-21). It checks every input and builds
  every file before the first write. Any shape it does not serve is
  forwarded to the Python handler: a non-string text field, a text number, a
  float or bool where Python calls `int()`, hours outside 0.05 to 200, a due
  date that is not `YYYY-MM-DD`, a task file that PyYAML would not write back
  byte for byte (`crates/cbcli/src/pyyaml.rs`, shared by path), or feedback
  text with the separators U+001C to U+001F. `/api/timing` keeps the Python
  cache (`KEEPS_CACHE`), and `web.act` is logged only for a route in
  `WEB_ACTS`, as in Python. A case with `after` in
  `tests/fixtures/web/rust25-cases.json` also compares the files the route
  wrote, read back through the store; the forward run asks each server from
  the same files. Each case line also holds the event rows it wrote
  (`events`, without `ts`, `v` and `ms`), and
  `test_ported_acts_leave_the_event_rows_python_leaves` checks each
  control's own rows (`web.timing` with no `web.act`, `work.task`,
  `approvals.decide`, `teach.feedback`, and `web.act` ok or refused). Once
  `tasks/<id>/done` has saved the task file it never forwards: a failed
  `metrics.jsonl` row answers 500, since Python would refuse the forwarded
  request as "already done". Still forwarded: inbox and inbox-group controls (the day
  log view is not native), `pm/draft` and `pm/send`, `watch/*` (process
  control), `actions/*`, `drill/voice`, `teach/complete`, `goals` (replan),
  `promises/*`, `notifications/*`, `cards/<id>/review`,
  `explanations/<id>/flag` and `jobs/choose|unchoose`.
- **Confirmed token rotation (rust-25, #1073):** pre-registered before
  implementation.
  - **Hypothesis:** Native `web rotate-token --yes` can replace the encrypted
    token under the existing web lock. It should match the Python command's
    output, stored timestamp, and content-free event without a handoff.
  - **Measurement:** Run `cargo test --locked -p careerbrew-cli --test
    step_rust25 web_rotate_token` in synthetic homes. Compare confirmation,
    confirmed rotation, sealed storage, and a locked home. Check the
    existing US-71 sign-in story and the hosted rust-25 migration batch.
  - **Success:** All four lifecycle cases pass, with zero token disclosures,
    duplicate writes, or HTTP contract differences from this change. CPU-time
    p95 and peak RSS stay at most 1.10 times baseline in the batch.
  - **Pivot:** Keep the Python fallback for any mismatched behavior, one
    unexpected write or disclosure, or a ratio above 1.10.
  - **Anchor:** [US-71](user-stories.md#us-71-stay-signed-in-to-the-web-app-across-restarts)
    and [decision 0009](decisions/0009-web-token-lasts-across-restarts.md).
  - The native command confirms the request through the existing CLI, holds
    `day/web.lock` until it has saved the new encrypted token, and emits one
    `web.token` request event. The console falls back to Python when the lock
    is busy or the server settings need Python's parser.

- **Actions runs and rare shapes (rust-29m, 2026-12-03, issue #452):**
  `crates/web/src/actions_run.rs` answers `POST /api/actions/<name>`. It
  makes every refusal `actions.run` and `server.post` make: an unknown
  action, a terminal-only one, a missing confirm, `values` that is not an
  object, and each `argv_for` check (unknown fields, a required value, one
  value, a choice, a whole number or number, a flag, a leading `-`). Each
  check has a case on a live action. The Rust `actions_run` tests fail when a
  case names an action the registry no longer has, which would only repeat
  the unknown-action answer (issue #676). It runs
  every action that the console script runs in Rust in the native CLI
  (`careerbrew-native` next to the front, or `CAREERBREW_NATIVE_BIN`), and
  obeys the rollback switch `CAREERBREW_ROUTE_<ACTION>=python`, with `--yes` from the confirm, the first and last
  10,000 characters and a count of any omitted characters for long output, and `CAREERBREW_NATIVE_VIA=ui` so the
  child's `cli.run` row says via `ui`. The server also writes its stored web
  token to the child's stdin, and the child then gives the owner's view, as
  `OWNER_UI` does (issue #1838); an expired token grants nothing. A server
  with a pinned token stores a current one in `day/web-token.json` before an
  action that needs the owner: one that changes data, and also a read action
  that a page runs, such as `indie.dashboard`. Requests still need the pinned
  token (issue #2069). The server keeps its pinned token to itself. The native
  program writes `day/web-token.json` and `day/web.json` with mode 0600, and
  `open`, `start` and `serve` narrow a wider mode that another writer left
  (issue #2063). The variable alone grants nothing, so an
  agent that sets it gets no owner right. A step that prints a key or a
  sign-in code still asks stdout itself. After its checks, only a run
  the CLI refuses with exit 64 still goes to Python. The child gets the argv
  that Python's `argv_for` builds, `--flag=value` and `--` included, and
  reads it with the native copy of argparse, so a value that starts with
  `-`, a float, or a number with space, `_` or other digits stays native.
  From the web, `ops run` refuses the scripts that serve a page and stops any
  other script after 900 s with its process group, as Python does.
  `checkup`, `ops.run`, `ops.install` and `day start --update-only` or
  `--force` run in the child too: `day start` takes the same `.update.lock`
  as the Python launcher. A list or object value, a null byte, and a missing
  or unreadable web token are refused before anything runs. `acts.rs` also answers the rare shapes
  of its routes: text numbers, bools and floats where Python calls `int()` or
  `float()`, the `ValueError` and `TypeError` texts, hours out of range, a
  date `date.fromisoformat` refuses, and `str()` of an int, bool or null
  text field. The output is all of stdout, then all of stderr. A step that
  prints on both streams can show its lines in another order than Python
  does.
- **`jobs profession` (#1838):** `crates/cbcli/src/steps/jobs_profession.rs`
  runs `set`, `check`, `label` and `show` over the code of the Job hunt page.
  These go to Python before the first write: a proxy the reader cannot use,
  a `--set` number with digits of another script, and a `check` while a saved
  report does not load.
- **`jobs market` (#1838):** `crates/cbcli/src/steps/jobs_market.rs` reads the
  public and private market files and prints what `jobs/market.py` prints.
  `jobs.market` is native; `step_rust19ops` compares both programs.
- **Browser stories on the native front (rust-25, #1073):**
  pre-registered before implementation.
  - **Hypothesis:** The browser seed can use `web_server native` with the same
    data and built UI. A ready line from the owned front and a successful
    forwarded ping should prevent tests from starting against the wrong
    server or before its handler starts.
  - **Measurement:** Run `uv run pytest -q tests/unit/test_playwright_server.py`.
    Then run the US-35 browser story with and without the native test setting.
    Use the rust-25 hosted batch for the HTTP and resource comparison.
  - **Success:** Both launch modes pass the same US-35 tests, with zero
    unexpected screenshots, wrong-port readiness signals or new HTTP parity
    differences. CPU-time p95 and peak RSS stay at most 1.10 times baseline.
  - **Pivot:** Revisit the test launch for one readiness mismatch, one
    browser failure caused by the native path, or either ratio above 1.10.
  - **Anchor:** [US-35](user-stories.md#us-35-use-careerbrew-as-a-web-app-with-several-views)
    and the browser gate's own-server readiness check.
  - Build both `web-component` and `careerbrew-native` in the checkout. Run
    `CAREERBREW_E2E_WEB_SERVER=native heavy-run bash tests/e2e/us-35-web-app.sh`
    to drive the built UI with the native front. The seeded launcher still
    defaults to Python.
    The US-37 browser check owns a separate seed within the story's
    scratch folder. Its backend selection stays separate from the CLI
    compatibility check that follows.

- **Request line and sign-in body (rust-25, 2026-12-15, issue #301):**
  pre-registered before the code. The front reads the request line as
  Python's `BaseHTTPRequestHandler.parse_request` does (Python 3.12): words
  split on Python whitespace, the version check, a blank line closed with no
  answer, an HTTP/0.9 `GET` answered with the body only, `//` paths reduced to
  one `/`, and the `send_error` pages for a bad version or syntax (400), a
  long line (414), a long header line or more than 99 headers (431) and
  HTTP/2 or later (505). Those pages carry the status line and headers only
  when Python had read a version by then. `POST /api/session/open` reads its
  body as `json.loads(bytes)` does: the same encodings (UTF-8 with or without
  a BOM, UTF-16 and UTF-32, lone surrogates passed), the same accepted
  values (`NaN` and `Infinity` too) and the same `JSONDecodeError` and
  `UnicodeDecodeError` text.
  - Hypothesis: every new synthetic case (malformed request lines, HTTP/0.9,
    header limits and 60 or more session bodies) gets the same answer from
    the front as from the Python server, with 0 extra event rows.
  - Measurement: `cargo test --locked -p careerbrew-web` (the Python truth
    table for the body decoder and the request-line rules) and
    `tests/unit/test_rust25_component.py` on hosted Linux (the fixture cases
    through both servers).
  - Success: 0 differing cases; the native and forwarded case counts rise by
    the new cases; no existing case changes.
  - Pivot: if a request-line or body case still differs after two fixes,
    forward that shape to the Python handler where it can (not
    `/api/session*`, which must stay native) and record the gap here.
  - Anchor: Python 3.12 `http.server.BaseHTTPRequestHandler.parse_request`
    and `json.decoder` (https://github.com/python/cpython/blob/3.12/Lib/http/server.py),
    Munafò et al. 2017, doi:10.1038/s41562-016-0021.
  - Code: `crates/web/src/http.rs` (`parse_request_line`, `Refusal`),
    `crates/web/src/pyjson.rs` and its Python 3.12 truth table
    `tests/fixtures/web/pyjson-truth.txt` (142 bodies). The fixture gains 38
    native cases and 1 forwarded case: a case may set `request_line` (a raw
    latin-1 line) and `body_hex` (raw body bytes). An answer with no status
    line is compared as text, and each case line now also holds the sign-in
    links the browser stub opened (`opened`, port and token replaced), so a
    wrong view choice differs too.
  - Still differs from Python: a header line that is not a header (Python's
    email parser stops there and reads no later header), a folded header
    line, and a body shorter than its `Content-Length` (Python answers from
    the short body). The front does not yet stop the Python handler when it
    is killed with SIGKILL.
- **Headers as Python's email parser reads them (rust-25, 2026-12-16, issue
  #972):** pre-registered before the code. The front reads the header lines
  from the socket as before (a line ends at `\n`, the 65536-byte and
  100-line limits stay), then parses them as `http.client.parse_headers`
  does in Python 3.12 (the `email` feed parser, `compat32` policy): lines
  split at `\r`, `\n` and `\r\n`; the first line that is not a header
  (`headerRE`), a continuation or `From ` ends the headers; a folded line
  joins its header with the line end kept; a name with a space, a line that
  starts with `:` and a `From ` line are no header; the value loses leading
  spaces and tabs and its trailing `\r` and `\n` only.
  - Hypothesis: every new synthetic header shape gets the same answer from
    the front as from the Python server (native and forwarded), and the
    parser gives the same header list as Python for every row of a Python
    3.12.16 truth table.
  - Measurement: `cargo test --locked -p careerbrew-web` (the truth table
    `tests/fixtures/web/headers-truth.txt`, with a planted wrong row as a
    control) and `tests/unit/test_rust25_component.py` on hosted Linux (the
    fixture cases through both servers).
  - Success: 0 differing truth rows (at least 40) and 0 differing cases;
    the native case count rises by the new cases; no existing case changes.
  - Pivot: if a header shape still differs after two fixes, forward requests
    with that shape to the Python handler (not `/api/session*`) and record
    the gap here.
  - Anchor: Python 3.12 `email.feedparser` and `http.client.parse_headers`
    (https://github.com/python/cpython/blob/3.12/Lib/email/feedparser.py),
    RFC 5322 section 2.2 (2008), Munafò et al. 2017,
    doi:10.1038/s41562-016-0021.
  - Code: `crates/web/src/http.rs` (`parse_headers`) and its Python 3.12.16
    truth table `tests/fixtures/web/headers-truth.txt` (68 header blocks;
    the old reader got 36 of them wrong). The fixture gains 10 native cases
    and 2 forwarded cases: a case may set `raw_headers` (raw latin-1 header
    lines, line ends included), sent before its `headers`. A forwarded
    request carries only the headers Python would read; a folded value is
    sent folded again.
- **Web event version (rust-25, #1073):** pre-registered before the fix.
  - **Hypothesis:** Reading the version from the package manifest at build
    time will make native web event versions agree with Python when the
    launcher's environment is missing a version or supplies an old one.
  - **Measurement:** Run `uv run pytest -q tests/unit/test_rust25_component.py`.
    Compare the raw event versions for the synthetic native cases with the
    Python package version. Run with the override absent and with a conflicting
    value. Use the hosted rust-25 batch to check resource ratios.
  - **Success:** Both environment conditions have at least one event and zero
    wrong versions. Maintain zero new HTTP or event parity differences and
    CPU-time p95 and peak RSS at most 1.10 times the baseline in the batch.
  - **Pivot:** Revisit the version source for one wrong version, one new
    contract difference, or either resource ratio above 1.10.
  - **Anchor:** The Python event version uses installed package metadata from
    `pyproject.toml`. The native CLI already reads the same manifest.
  - Native web and CLI events now share the manifest reader in
    `crates/vault/src/events.rs`. The Python launcher no longer supplies
    `CAREERBREW_VERSION` to the web front.

- **POST body framing (rust-25, 2026-12-16, #1015):** pre-registered on
  `4a8efac57e679b5c95eb39dbde0bed0923caf484`. The front drops the reply
  when `read_exact` reaches EOF early. Python parses the bytes it has.
  - **Hypothesis**: Reading up to Content-Length and relaying EOF will reduce dropped
    replies for short POST bodies from 100% to 0% without weakening length limits.
  - **Measurement**: Run `cargo test --locked -p careerbrew-web` and `uv run pytest -q
    tests/unit/test_rust25_component.py` with tests/fixtures/web/rust25-cases.json. Add
    short valid, empty and malformed sign-in bodies, a short ported POST, a short forwarded
    POST and four separator controls. Keep rust-25 normalization unchanged.
  - **Success**: 9/9 new cases match Python, 0 existing differences and 0 extra writes or
    opens. Keep CPU p95 and peak RSS at most 1.10 times baseline in the hosted batch.
  - **Pivot**: Keep Python as default and revisit framing for 1 or more mismatches, privacy
    failures or duplicate effects, or either ratio above 1.10.
  - **Anchor**: CPython 3.12 BufferedReader.read (2023),
    https://docs.python.org/3.12/library/io.html and Kalibera and
    Jones (2013), doi:10.1145/2464157.2464160.
  - The Rust server now reads up to the allowed length. On clean EOF it
    parses the bytes received, including an empty body. On a read error it
    stops. When forwarding a short body it closes only the write half of
    the connection so Python can finish reading and send the reply.
  - The fixture uses `"eof": true` to end the client's writes before reading
    the reply. Four native short bodies differed before the fix. The fifth
    exercises the Python fallback. The four controls confirm that Python
    3.12's `int()` rejects `\x1c` through `\x1f` around a number, even though
    `str.strip()` removes them. Keep rejecting these lengths.
  - Python remains the default. To roll back, set `web_server` to `python`
    and restart. Issue #1073 tracks the remaining capabilities, including
    cleanup of the Python handler after SIGKILL.

- **Python handler lifetime (rust-25, #1073):** pre-registered before the fix.
  - **Hypothesis:** Give the native front sole ownership of a pipe writer so
    the Python handler can detect front exit even after SIGKILL. This should
    reduce surviving handlers after SIGKILL from one to zero while keeping
    normal shutdown and requests through the Python handler working.
  - **Measurement:** Run `uv run pytest -q tests/unit/test_rust25_component.py`
    with a synthetic home. Wait for a forwarded ping, then stop the front
    with SIGKILL or SIGTERM and measure closure of the inherited stderr pipe.
    Keep the existing parity checks and use the hosted rust-25 migration batch
    for resource ratios.
  - **Success:** 2/2 shutdown cases close the pipe within five seconds, zero
    parity differences, and CPU-time p95 and peak RSS at most 1.10 times the
    baseline in the hosted batch.
  - **Pivot:** Revisit process ownership if one handler survives the deadline,
    one existing contract differs, or either resource ratio exceeds 1.10.
  - **Anchor:** [POSIX read](https://pubs.opengroup.org/onlinepubs/9799919799/functions/read.html)
    and Kalibera and Jones (2013), doi:10.1145/2464157.2464160.
  - The native front owns the writer of the Python handler's stdin pipe. The
    handler starts a thread that waits for end of file. When the front exits,
    even after SIGKILL, the operating system closes the writer and the handler
    stops. Standalone `careerbrew serve` uses its normal shutdown path.

#### Native action dispatch checks (#302, 2026-12-17)

- **Hypothesis**: Rust can own the web action dispatch checks and exercise
  the full terminal-only and confirmation lists without losing the Python
  comparison for native requests.
- **Measurement**: Run `heavy-run cargo test -p careerbrew-web --lib actions_run`,
  `heavy-run cargo test -p careerbrew-xtask --test rust25 action_dispatch`
  and `git ls-files '*.py' | wc -l`. Baseline at 00a3c0297.
- **Success**: All 20 terminal-only and 33 other confirmation refusals match.
  All 18 native action cases answer without a Python handler. All 61 selected
  response and event lines match Python. Tracked Python files fall 491 → 490.
- **Pivot**: Keep the Python test for one missing guard, event or case, or a
  single response difference.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The web crate checks the native run list against the live console and
the registry. It submits missing confirmations and terminal-only requests
directly to the native dispatch function. The rust25 integration test runs
the web binary without a Python handler and compares normalized responses
and event sequences with a separate Python reference process.

#### The work command and its session instructions (#303, #484, #882)

**Hypothesis.** Rust can check the five places that direct people to
`/work` and catch stale session instructions before a day run.
**Measurement.** Run `cargo test --locked -p careerbrew-xtask --lib session_contract`,
`cargo test --locked -p careerbrew-xtask --test catalog_successors work_indie`
and `cargo test --locked -p careerbrew-cli --test step_registry work_indie`.
**Success.** Check all five guidance strings, reproduce the two v22
catalog edits and both HTTP responses, and compare both session contracts
with the Python source. Reject a changed or missing literal.
Retire two Python test files.
**Pivot.** Keep a suite on any coverage gap. Keep the session check in
the hosted checks job.
**Anchor.** [Python 3.11 string literal concatenation](https://docs.python.org/3.11/reference/lexical_analysis.html#string-literal-concatenation)
(2022) defines the value of the adjacent strings in the session source.

### rust-26: Complete native CLI coverage and default entry point

- **Depends on:** `rust-25` and every step that ports a CLI handler: `rust-02`
  to `rust-10` and `rust-12` to `rust-24` (see the
  [owner map](#files-per-step)).
- **Boundary:** argument parsing, the dispatcher, the action registry wiring
  and process start-up. **Not** the command handlers: each domain step ports
  and switches its own (see
  [CLI handlers](#cli-handlers-clipy-is-split-across-the-steps)).
- **Change:**
  - Replace the Python argument parser and the generated Python dispatch with
    the native ones. By now every handler is native and routed.
  - Run the generated action inventory, the argument-free UI path, the
    confirmation and terminal-only rules, and each CLI action story against the
    native binaries.
  - Switch the default launcher only after full parity. This is the final
    switch of the entry point, not of the handlers.
  - Update the command lines that agents and the UI show (`commands/`, the
    skills, the start text in `web/src/act.ts`).
- **Inputs:** `src/careerbrew/cli.py` (parser and dispatch only), `actions.py`,
  `__main__.py`, `commands/`, `Agentfile.yaml`.
- **Outputs:** the native default entry point.
- **Gate:** 100% of CLI actions have native handlers and the required story
  coverage; 0 commands still routed to Python; 0 Python subprocesses outside an
  explicitly selected Python exercise.
- **Incremental routing (2026-11-27, lead decision).** `careerbrew-native`
  gained `crates/cbcli/src/routed.rs`: registry commands whose domain crate is
  on `main` call that crate's own handler. The per-command rollback is the
  rust-03 one (`CAREERBREW_ROUTE_<ACTION>=python`, `CAREERBREW_NATIVE=off`).
  - Routed native now (6, all read-only): `machine.show`, `plugin.list`,
    `plugin.verify`, `connectors.list` (rust-07), `data.status`,
    `backup.verify` (rust-06). With `actions` (rust-03): 7 of 252 actions.
  - A routed run exits 64, and Python runs the command, when: the argv is not
    the bare two-word form; the data root does not resolve as Python resolves
    it; a source of the `privacy.redact` terms could read differently, or a
    printed text could redact differently (see "Native redaction for the
    listing and the routed commands"); the domain handler returns an error;
    or (`data.status`, `backup.verify`) `HOME` or `CAREERBREW_KEY_FILE` is in a
    form `pathlib` would fold when it prints it (`//`, `/./`, a trailing `/`).
    The console script logs `cli.native_unsupported` for each refusal.
  - Like the pilot, a routed run writes the `cli.run` row and never calls
    `telemetry.maybe_send` (decision 0010).
  - Proof: `crates/cbcli/tests/parity.rs` checks every registry action has one
    route line, every `native` route has a native handler, and each routed
    command in 14 synthetic homes (empty, labelled, corporate, plaintext and
    encrypted connectors, a backup, a plugin, a redaction input, three homes
    with a term in the output, a profile that is not a map, a malformed
    `machine.yaml`, a doubled-slash key path): 84 cases. Each case compares
    stdout, exit code, data-root files and event rows of the console script
    (committed routes) and of the binary (when it serves) with
    `CAREERBREW_NATIVE=off`. Negative controls: a planted corporate/personal
    difference, an extra flag and the folded key path are refused or caught.
  - Measurement: baseline and measure: pending the batched hosted run (owner
    decision 2026-11-27). This is ahead of the activation rule above, which
    asks for a measured activation closure before a switch: the rollback
    stays the guard until then.
  - Where the remaining handlers go (2026-11-27): one module per step in
    `crates/cbcli/src/steps/` (`rust02.rs` to `rust25.rs`, `unowned.rs` for
    `indie.*` and `peer.*`), with its parity cases in
    `crates/cbcli/tests/step_<module>.rs` on the shared harness
    `crates/cbcli/tests/common/mod.rs` (`strict` pins the clock and compares
    plaintext file content; `assert_same` checks native and console runs
    against Python). Arguments arrive parsed by `crates/cbcli/src/args.rs`
    from the registry spec. Value options accept `--flag value` and
    `--flag=value`. Since #1835, step commands read every other form in
    `crates/cbcli/src/args/argparse.rs`, a port of CPython 3.12's parser:
    see "Argument forms (#1835)" below. Native `report list`
    accepts a negative integer for `--top` and counts back from the end
    of the list, as Python does. Three-word keys
    (`work.priority.set`) route natively too (`console._native_action`). The
    crate links every domain crate up front, so a step pull request edits
    only its own module, its test file, its inventory fragment and its
    route lines. No list names the modules (#350): `crates/cbcli/build.rs`
    declares each file in `steps/` as a module (a file another one loads
    with `#[path]` is part of that one) and collects each module's
    `pub const STEP: super::Step` into `STEPS`, in file-name order;
    `every_step_file_is_in_steps_once` checks it. A module without a `STEP`
    is a helper. `cargo fmt` cannot see macro-declared modules, so
    `every_step_file_is_formatted` runs rustfmt on them; fix it with
    `rustfmt --edition 2021 crates/cbcli/src/steps/*.rs`. `every_step_command_has_a_parity_test` fails on a served
    command with no case, and `every_native_route_has_a_native_handler` on
    a native route with no handler.
  - Remaining commands by the step that owns their handler (count of actions;
    the domain crate is on `main` for rust-02 to rust-14):

    | Step | Actions | Native | Still Python, and why |
    | --- | --- | --- | --- |
    | rust-02 | 3 | 0 | `config.*`: no native handler yet (purevec has only value vectors) |
    | rust-03 | 1 | 1 | none |
    | rust-04 | 8 | 0 | `approvals.*`, `privacy.scan`, `draft.route`, `draft.judge`: the policy crate has decisions, not handlers |
    | rust-05 | 2 | 0 | `data.edit`, `secret.set`: handlers exist; they need a terminal and an editor, so the parity harness does not cover them yet |
    | rust-06 | 7 | 2 | `backup.create`, `backup.restore`, `pair.join`, `sync.export`, `sync.import`: writers; handlers exist, parity cases not written |
    | rust-07 | 11 | 11 | All have parity cases. Unsupported inputs still use Python. See the [refresh boundary](plugins.md) and `crates/cbcli/tests/step_rust07.rs`. |
    | rust-08 | 1 | 0 | `connect`: network and secrets |
    | rust-09 | 6 | 0 | `work.priority.*`, `work.task-set`, `work.impact`, `work.done`: component only, no CLI adapter |
    | rust-10 | 9 | 0 | `work.agent.*`, `work.claim.*`, `draft.fit`, `draft.replace`, `draft.show`, `draft.check`: component only |
    | rust-12 | 14 | 0 | `learn.*`: component only |
    | rust-13 | 15 | 0 | `work.feed.*`, `work.team.*`: component only |
    | rust-14 | 10 | 0 | `work.live.*`, `work.review-ask`, `notify.*`: component only |
    | rust-15 | 5 | 5 | none: `work session ask` still hands a command recheck, a quiet project and a sealed folder to Python (#289) |
    | rust-16 | 10 | 0 | `day.check`, `day.start`, `day.history`, `day.end`, `day.wrap`, `day.question.*`, `day.loop`: not merged |
    | rust-17 | 26 | 0 | `work.promise.*`, `work.task`, most `day.*`: not merged |
    | rust-18 | 9 | 0 | `work.standup`, `work.note`, `work.gaps`, `work.plan`, `work.linkedin`, `ladder.*`, `day.pm-grade`: not merged |
    | rust-19 | 18 | 0 | `jobs.*`, `interview`, `research.*`, `interview-patterns`, `prep.*`, `mail.scan`: not merged |
    | rust-20 | 11 | 0 | `cards.*` (but `cards.publish`), `import.notion`, `library.*`: not merged |
    | rust-21 | 10 | 0 | `goals.*`, `teach.*`, `drill.*` (but `drill.speak`, `drill.progress`): not merged |
    | rust-22 | 4 | 0 | `exercises.*`: not merged |
    | rust-23 | 1 | 0 | `drill.speak`: not merged |
    | rust-24 | 55 | 0 | `metrics.*`, `time.baseline`, `telemetry.*`, `checklist`, `signals`, `checkup`, `cards.publish`, `drill.progress`, `work.collect`, `work.project.*`, `work.focus`, `work.promo`, `data.encrypt`, `data.decrypt`, `data.set`, `data.show`, `plugin.new`, `report.*`, `changes`, `machine.new-user`, `machine.ready`, `day.send`, `day.plan`, `day.update`, `day.render`, `review`: not merged |
    | rust-25 | 4 | 0 | `start`, `open`, `serve`, `web.rotate-token`: not merged |
    | no owner | 12 | 0 | `indie.*`, `peer.*`: their handlers (`cmd_indie`, `cmd_peer`) are in no step's handler list; a plan change must assign them |

  - rust-28f (issue 401): `jobs.search-start`, `jobs.hours`, `jobs.metric`,
    `jobs.week` and `jobs.plan` route native (`steps/rust28f.rs`), with their
    run pages and the plan preview (#1279). Still
    Python: any folder with a `tutor/` file (card and drill clocks), any
    folder with a saved job-switch plan (`out/reports/job-switch-*.json`: its
    weeks set the target, issue 534), an explicit or saved aggregate baseline funnel (issue 398), every error path, and a date Python
    reads in a compact or week form.
    As in Python, the planned weekly pace in `jobs week` and `jobs metric`
    is the smaller of the planned hours and the weekly cap (issue 1484).
  - rust-28g: `telemetry.users`, `indie.dashboard`, `career.gain.add`,
    `career.gain.judge` and `career.gains` route native (`steps/rust28g.rs`).
    Served: all of `telemetry users` (#1281);
    `indie dashboard` (text) when the `indie/` folder holds no file;
    `career gains` (text and `--json`); `career gain judge` with no pending
    gain or an unknown id; `career gain add` errors for an empty or too long
    `--how` and an evidence pointer of no known kind. Still Python (exit 64):
    `telemetry users` with a proxy or an API address that is not local,
    a dashboard with any project or goal file and `--json`, a judge round
    (model calls), a valid gain write, and any non-ASCII value.

#### Missing arguments on bare command paths (#302, 2026-12-19)

With `COLUMNS=80`, the native dispatcher answers a command that has
required arguments but received no values. For example, `learn next`
reports the missing project before the learn handler runs. The diagnostic
uses the stored usage block, with required flags and positional names
in declaration order. It writes to stderr and exits 2 without an event.
Other widths and partial lists of missing arguments still use Python.

- **Hypothesis**: For a command with mandatory arguments and no supplied
  values, Rust can report the same missing arguments as argparse at 80
  columns without invoking the handler.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test cli`
  and `git ls-files '*.py' | wc -l` against 00a3c0297.
- **Success**: At least 141 commands return status 2 with identical stderr,
  no stdout, no events and no files. Other widths and incomplete argument
  lists still refuse. Tracked Python files stay at 491.
- **Pivot**: Keep the fallback for a single mismatched diagnostic, extra
  execution or write. Keep the default launcher unchanged.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Repeatable command options (#302, 2026-12-19)

- **Hypothesis**: Recording how each repeatable option consumes words lets
  Rust accept grouped project links and priority patterns, and a single
  option value followed by a positional argument, in the same order as Python.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test parity --test step_rust09 --test step_rust24`
  and `git ls-files '*.py' | wc -l` against 00a3c0297.
- **Success**: Match all 17 options across 12 commands. Match stdout, exit
  status, files and events for grouped matches and invalid links. Refuse
  incomplete inputs without writes. Keep the public rows byte-identical
  and the tracked Python count at 491.
- **Pivot**: Retain fallback for one wrong value, order, side effect or
  change to the public catalog.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The public `many` field tells forms to accept lists. The generated
`meta.list_options` map tells the native parser how to read each occurrence.
For example, `learn start --repo first --repo next project` leaves the
project name for the positional argument. In `work priority set tools
--match "a*" "b*"`, one option takes both patterns. A missing project name
still falls back before dispatch. Handler limits remain in place.

#### Feed review, session PR state and day activity (#302)

- **Hypothesis**: Native feed review, session PR state and work day activity preserve all four CLI contracts on synthetic homes.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust13 --test step_rust15 route302` on a pinned clock. Compare stdout, status, files and normalized events against Python with native dispatch off. Cover hidden and terminal output, valid and invalid review data, session changes and activity window edges. Use the existing strict harness normalization. Source 1c3718c4439ca235220f204453b908fc38e5e3c6.
- **Success**: 4/4 actions served, 100% agreement, zero extra writes or leaks. Hosted paired CPU p95 and peak RSS each at most 1.10 times Python before final activation.
- **Pivot**: At one discrepancy or either ratio above 1.10 leave that case on Python.
- **Anchor**: Kalibera and Jones (2013), https://doi.org/10.1145/2464157.2464160.

The console tries native `work feed pending` (a count outside a terminal),
`work feed analyze` (inline JSON), `work session pr-state` (open sessions)
and `day active` (local day, elapsed hours). Redaction inputs, reviews from
stdin, invalid reviews, missing sessions and unsupported timestamp formats
still go to Python. The default entry point stays unchanged.

#### Native help for root and group paths (#302, 2026-12-19)

At `COLUMNS=80`, the console uses the catalog route for root and
group help. The path must match a prefix of a registered command.
`CAREERBREW_ROUTE_ACTIONS=python` rolls these pages back with the
catalog. Leaf commands keep their own routes. A bare start and other
root flags stay on their existing paths.

Rust reads `-h`, `--help`, `--he` and `--hel`. A conflicting option
on a command prevents a shortened flag from selecting its help page.
The CLI suite checks 334 pages against argparse and verifies that the
53 root and group requests avoid the full CLI import. The console
still uses Python for help when the width is unset or differs from 80.

- **Hypothesis**: The console can use the native catalog for root and
  group help at 80 columns, and Rust can recognize unambiguous long
  help prefixes without executing a handler.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test cli`
  and `git ls-files '*.py' | wc -l` against 00a3c0297.
- **Success**: At least 334 stored pages match Python with zero events.
  Root and 52 group paths avoid importing the Python CLI. Both width
  and rollback controls use Python. Python files stay at 491.
- **Pivot**: Forward a form on one output mismatch, ambiguous prefix,
  unexpected event or handler call. Keep the default launcher unchanged.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Mutually exclusive CLI options (#302, 2026-12-20)

- **Hypothesis**: Rust can reject conflicting options and missing required
  choices before calling the handler, with the same diagnostics as argparse.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test cli --test step_rust16 --test step_rust24`
  and `git ls-files '*.py' | wc -l` against 00a3c0297.
- **Success**: Match exit 2 and stderr for all 16 ordered conflicts across
  six option groups and one missing choice at 80 columns. No stdout,
  events or files. Keep the 491 Python files until their remaining uses move.
- **Pivot**: Retain fallback on any mismatch, write or unsupported width.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The #1226 follow-up checks the generator against one short flag and two
sets of aliases. Each must fail before the registry can omit an option.
The hosted CLI and registry tests must match all 21 parser errors, including
attached values, a repeated flag and a missing required group with
`--yes`. One piped run must match with `COLUMNS` unset. Revisit the
mapping on the first mismatch. The reference is the
[Python argparse group contract (2026)](https://docs.python.org/3/library/argparse.html#mutual-exclusion).

The generator records exclusive option groups separately from public
action rows. Rust checks the flags in input order after parsing the values.
Repeating one option is valid. Two different options in the same group
produce a usage error before dispatch. The diagnostic uses only the
stored usage and flag names. Other widths still fall back to argparse.

#### Question text checks and live stamps (#302)

- **Hypothesis**: Native `day question check-text` and `day question stamp` keep both CLI contracts on synthetic homes. With them, no route in `config/native-routes.txt` stays `python`.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust15 route302_question` on a pinned clock. Compare stdout, status, files and normalized events against Python with native dispatch off. Cover a fresh, stale, future, boundary and missing stamp, a word-overlap match, a closed match, a missing recheck, bad links and refused refs. Source d758b4212.
- **Success**: 2/2 actions served, 100% agreement, zero extra writes. 0 of 281 routes left on `python`. Hosted paired CPU p95 and peak RSS each at most 1.10 times Python before final activation.
- **Pivot**: At one discrepancy or either ratio above 1.10, leave that case on Python.
- **Anchor**: Kalibera and Jones (2013), https://doi.org/10.1145/2464157.2464160.

The console tries both commands natively in a plain-text plan home on a
UTC clock, with link rechecks only. `stamp` writes `checkedAt` and
`evidence` under the day file's lock, and only when they change.
`check-text` matches by equal text or shared words. These cases still go
to Python: an ask with a quote, a link, a `#N` ref, a ticket key or
non-ASCII text; a match with a command, sign-in or review recheck; a
stamp link with a bracket, a control character or non-ASCII text; and a
`checkedAt` in any form other than the one careerbrew writes. The default
entry point stays unchanged.

#### Native positional arguments after the option separator (#302, 2026-12-17)

The generated parser accepts a single `--` before all positional arguments.
It parses the options first, so a missing option value cannot consume the
first positional. It still checks types, choices and the number of words.
An empty tail, words on both sides, dash-prefixed values and the script
remainder of `ops run` still go to Python. The separate catalog parser
accepts `actions -- day` and `actions --json -- day`.

- **Hypothesis**: The native dispatcher can read the `--` separator that
  `actions.argv_for` inserts before plain positional values without treating
  a value as a switch.
- **Measurement**: Run `heavy-run cargo test -p careerbrew-cli --lib --test parity`
  and `git ls-files '*.py' | wc -l` against 00a3c0297.
- **Success**: At least 138 generated command comparisons agree with
  separator-free arguments. At least six direct and console cases match
  Python. Zero ambiguous controls run. Python files stay at 491.
- **Pivot**: Keep the refusal for one mismatched command shape, new side
  effect or consumed switch. Exclude script pass-through from this slice.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Explicit startup flags without a command (#302, 2026-12-19)

- **Hypothesis**: When only startup flags are present, dispatching to the
  existing native start handler gives the same result as Python.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test step_rust28h --test step_rust28j --test step_rust29f`
  and `git ls-files '*.py' | wc -l` against 00a3c0297.
- **Success**: All seven nonempty flag combinations match Python on output,
  exit, files and events in synthetic homes. The console selects the start
  route once per invocation and zero times for rollback, unknown flags or
  an empty command line. Tracked Python files stay at 491.
- **Pivot**: Keep the old path for any mismatch, unexpected launch or
  duplicate write. Do not change the default launcher.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

A nonempty set of `--no-watch`, `--no-web` and `--no-refresh` without
a command uses the existing `start` handler. The console reads the
`start` route and its rollback setting. Rust consumes zero command words
so every flag reaches the handler. Mixed commands and unsupported root
flags still use Python. An empty invocation stays on the existing launcher.

#### Native route before the CLI import (#302)

- **Hypothesis**: When the console script (or `python -m careerbrew`) hands
  a routed command to `careerbrew-native`, it no longer imports
  `careerbrew.cli`. Imported `careerbrew` modules drop from 35 to 5 or fewer,
  and the warm median start-to-exit time drops by at least 30%. Exit code,
  stdout, files and events stay the same.
- **Measurement**: with a stub binary that prints one line
  (`CAREERBREW_NATIVE_BIN`), run `careerbrew actions` under `heavy-run`:
  count `careerbrew` modules in `python -X importtime -m careerbrew actions`,
  and take the median of 15 runs. The existing parity suites
  (`crates/cbcli/tests/parity.rs`, `step_*.rs`) run `python -m careerbrew`,
  so they check the new path against Python on every served case.
  `crates/cbcli/tests/console_routes.rs` checks that a served command never
  imports `cli`, that a refusal (exit 64) tries the binary once and then
  runs Python, and that `python -m careerbrew` routes. Source d4458ae4e.
- **Success**: `careerbrew.cli` not imported; 5 or fewer `careerbrew`
  modules; median at most 0.70 times the baseline; every parity and unit
  test green.
- **Pivot**: A median gain under 10%, or one parity difference, reverts
  the move.
- **Anchor**: Kalibera and Jones (2013), "Rigorous benchmarking in
  reasonable time", https://doi.org/10.1145/2464157.2464160.

The route prelude (`_native_routes`, `_native_action`, `_native_route` and
the `NATIVE_*` constants) moved from `cli.py` to `console.py`. `console.main`
answers `--version` and `where`, then tries the binary, and only then imports
`cli` and runs `cli.main(argv)`. An argv makes `cli.main` skip its own
prelude, so a refusal tries the binary once. `python -m careerbrew` runs
`console.main` too; `python -m careerbrew.cli` keeps the prelude in
`cli.main`. Outside a web run the events name the run `agent` or `cli` from
the env (`console._ran_via`); `cli.main` passes `cli.ran_via`. A served
command now loads only `careerbrew`, `careerbrew.console`, `careerbrew.paths`
and `careerbrew.events`. The default entry point is still the Python console
script.

Observed on a 15-run warm median (stub binary, `careerbrew actions`):

| Measure | Before | After | Change |
| --- | --- | --- | --- |
| `careerbrew` modules imported | 35 | 4 | -89% |
| `careerbrew.cli` imported | yes | no | |
| Median time, run 1 | 139 ms | 66 ms | -53% |
| Median time, run 2 (paired: `-m careerbrew.cli` vs `-m careerbrew`) | 174 ms | 114 ms | -34% |

#### Console routing controls in Rust (#302, 2026-12-17)

- **Hypothesis**: A Rust harness can verify every registered command path
  against the console and preserve the rollback, process and privacy checks.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test console_routes`
  and `git ls-files '*.py' | wc -l` against 00a3c0297.
- **Success**: Preserve 35 cases across 29 test functions. At least 281 route
  names agree. One attempt on a native refusal, zero leaked child output,
  one process ID across the server handoff. Python files fall 491 → 490.
- **Pivot**: Keep the Python suite for one lost assertion, inconsistent
  route, extra attempt, leaked line or changed process ID.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The console routing tests run in Rust. They compare the route table with
the generated registry, the native dispatcher and the live Python console.
A disposable executable records the arguments and process ID in a separate
home per case. The tests still exercise both Python module entry points
while the console owns rollback. The default launcher stays unchanged.

#### Action registry controls in Rust (#302, 2026-12-19)

- **Hypothesis**: Rust can check the compiled catalog against the live
  parser and preserve all 13 registry cases, including the web-only route.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test step_registry`
  and `git ls-files '*.py' | wc -l` against 00a3c0297.
- **Success**: All 281 current CLI rows and the frozen catalog bytes agree.
  Catch a changed row, missing help, stale routes, both forms of route
  retirement and a duplicate action. Only one confirmed synthetic request
  runs. Tracked Python files fall from 491 to 490.
- **Pivot**: Keep the Python tests for any lost assertion, missed defect,
  unexpected handler call or catalog discrepancy.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The Rust tests use a fresh home for each generator probe. They compare
the compiled rows, the live catalog, the parser walk and the latest frozen
catalog. The web-only case checks the live Python API until its handler
moves. No launcher or production route changes here.

#### Catalog successor checks in Rust (#302)

- **Hypothesis**: The 24 `tests/unit/test_*_reference_successor.py` files read
  only frozen JSON fixtures. One Rust test file can carry all their
  assertions. Then the 24 Python files can go, and the tracked Python count
  falls from 614 to 590 (-3.9%).
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test catalog_successors`,
  then `git ls-files '*.py' | wc -l`. Control: change one help text in
  `actions-reference-feed-analysis-v17.json`; the run must fail.
- **Success**: every test passes, the planted change fails at least one test,
  and the count is 590.
- **Pivot**: If one Python assertion has no Rust form, keep that Python file.
- **Anchor**: DeMillo, Lipton and Sayward (1978), "Hints on test data
  selection: help for the practicing programmer",
  https://doi.org/10.1109/C-M.1978.218136.

`xtask/tests/catalog_successors.rs` has one test for each retired file. Each
test compares a frozen `actions-reference-*` catalog with its predecessor: the
added, changed and removed actions, and their order. It also checks that the
`http-reference-*` pair differs only in its two `GET /api/actions` answers. One
table pins the SHA-256 of the 54 fixtures that the Python files pinned.

The `content-length` check needs no Python. `python_json_len` counts the bytes
that `json.dumps` writes: `, ` between items, `: ` after a key, and a
`\uXXXX` escape for each character outside printable ASCII. A test compares
this count with the header that Python recorded in each pinned HTTP fixture.

One assertion needed no port: `test_the_live_catalog_equals_the_latest_successor`
compared the live Python catalog with the newest frozen pair as JSON values.
`live_parser_catalog_and_compiled_rows_match_the_current_frozen_pair` in
`crates/cbcli/tests/step_registry.rs` compares the same two byte for byte, so
the weaker check left with its module when the catalog successor tool moved
to Rust.

Observed: 28 of 28 tests pass. The planted change fails
`feed_analysis_changes_only_its_own_actions`.

| Measure | Before | After | Change |
| --- | --- | --- | --- |
| Tracked Python files | 614 | 590 | -3.9% |
| Successor test files in Python | 24 | 0 | -100% |
| **Total Python files removed** | | **24** | |

#### Read-only web actions through the native CLI (#302, 2026-12-19)

- **Hypothesis**: The web dispatcher can use the six read-only CLI handlers
  in `routed.rs` for requests with no arguments. This increases the native
  web run list from four to ten without changing the answer or the event.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test parity web_read_actions`
  and `heavy-run cargo test --locked -p careerbrew-web --lib actions_run`.
  Compare with Python at 00a3c0297 and count `git ls-files '*.py' | wc -l`.
- **Success**: All six actions run natively. At least 16 synthetic comparisons
  match on the complete response, files and events minus clock fields.
  Two unsupported backup cases forward without output or events.
  Tracked Python files stay at 491.
- **Pivot**: Keep a request on Python for one mismatch, extra write, lost
  redaction or unexpected dispatch. Keep the default launcher unchanged.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The opt-in web front can now run `machine.show`, `plugin.list`,
`plugin.verify`, `connectors.list`, `data.status` and `backup.verify`
without arguments. An explicit backup file stays on Python. If no backup
exists, the CLI refuses before it emits an event and the front forwards
the request. The native trial leaves the default web server unchanged.

The CLI parity test posts each request through the web dispatcher with
the real native binary in an isolated process. It checks 26 responses
against Python across five synthetic homes. The web unit test checks
argument construction for 118 empty forms without running their handlers.

#### Workspace layout, step merge and launcher checks in Rust (#302, 2026-12-16)

`xtask/tests/rust_layout.rs` now owns three Python test modules. This change
deletes `tests/unit/test_rust_shipped_crates.py`, `tests/unit/test_issue_350.py`
and `tests/unit/test_launcher.py`.

- Shipped crates (11 tests): each workspace crate has one "Production use"
  row, a crate that ships is on `scripts/rust-shipped-crates.txt`, setup
  rebuilds the list, and app code reaches no Rust binary off the list.
- Step merges (4 tests, issue #350): two synthetic step branches merge in
  both orders with no conflict. Two branches that append to one shared list
  must conflict. That is the negative control.
- Launcher (6 tests, issue #304): `scripts/install-launcher.sh` writes a
  launcher that prints its checkout, skips a linked worktree and keeps a
  file it did not write. The console script prints the checkout from
  another folder and creates no data folder.
- The Python `(?<![\w-])name(?![\w-])` search has no twin in the Rust
  `regex` crate. The Rust check reads the character before and after each
  place the name starts. The two planted lines of the Python test stay.

- **Hypothesis**: The Rust file keeps every assertion of the three modules,
  so deleting them loses no check. Tracked Python files fall by 3.
- **Measurement**: `git ls-files '*.py' | wc -l` before and after; the
  hosted `cargo test` run of `rust_layout` (21 tests); the count of assert
  statements and expected errors in the three modules against the Rust
  assertions.
- **Success**: 21 of 21 tests pass on hosted CI; 51 of 51 checks (48 assert
  statements and 3 expected errors) have a Rust owner; the count falls by 3.
- **Pivot**: 1 assertion with no Rust owner, or 1 test that passes in
  Python and fails in Rust on the same tree, keeps its module in the tree.
- **Anchor**: DeMillo, Lipton and Sayward (1978),
  [Hints on Test Data Selection: Help for the Practicing Programmer](https://doi.org/10.1109/C-M.1978.218136).

#### Attached option values (#302, 2026-12-17)

- **Hypothesis**: Exact long options with attached values can use the
  existing native parser without changing value conversion or command effects.
- **Measurement**: Run `heavy-run cargo test -p careerbrew-cli --lib --test parity`
  and `git ls-files '*.py' | wc -l`. At 00a3c0297 the registry contains
  312 value options on 130 commands. The parser rejects the equals form.
- **Success**: All 130 generated command comparisons match, at least five
  end-to-end cases agree with Python, zero malformed controls are accepted
  and the Python count remains 491.
- **Pivot**: Keep the refusal for any option class with one disagreement or
  one unexpected write. Keep the default launcher until full parity.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Native console queries (#302, 2026-12-17)

`careerbrew-native --version` prints the version compiled from the project
metadata. `careerbrew-native where` resolves the launcher's absolute
`CAREERBREW_NATIVE_REPO` or the checkout above the running binary's
`target/<profile>` directory. Both the console module and project metadata
must exist there. A missing or invalid checkout returns 64. Neither command
needs the action registry or writes an event.

`crates/cbcli/tests/cli.rs` owns the console and package version checks.
It probes the Python shim while the shim owns the default launch path.
The two queries remain outside the action catalog. No launcher changes here.

- **Hypothesis**: The direct binary can answer exact `--version` and `where`
  queries before registry parsing, with the same bytes and exit code as
  the console and no event or data writes.
- **Measurement**: Run `heavy-run cargo test -p careerbrew-cli --test cli`
  and `git ls-files '*.py' | wc -l` against 9f097aef9. Compare both
  streams and status in a synthetic home with events enabled.
- **Success**: Both queries agree, zero files appear, all console and version
  controls pass and tracked Python files fall from 490 to 488.
- **Pivot**: Keep the affected Python test for one missed control, output
  disagreement, unexpected write or wrong checkout.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Native CLI repository checks (#302, 2026-12-17)

The original owner map counts two of these modules. Two later additions
live in the inventory fragments. The Rust integration tests now cover all four.

- `check_stories` matches whole CLI commands and exact browser POST routes.
  The registry gate still compares these rows with the live action catalog.
- `repo_controls` checks the Agentfile and runs the task guard with and without
  a second task source.
- `handbook` checks pinned metadata and renders synthetic page routes offline.
- `proof_report` checks the README, incomplete metrics and opt-in defaults.
  The Python collection script and the network manifest generator remain.

- **Hypothesis**: Rust can check story coverage for every registered action,
  the issue backend, the handbook manifest and README proof without four
  Python test modules. The live registry comparison stays in the gate.
- **Measurement**: Run `heavy-run cargo test -p careerbrew-xtask --test check_stories --test repo_controls --test handbook --test proof_report`
  and `git ls-files '*.py' | wc -l` against the baseline at 6ae8daef2.
- **Success**: 100% of cases pass, no missing actions and 499 → 495 Python files.
- **Pivot**: Keep any module with one uncovered assertion or missed rejection.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Agent command and setup instructions in Rust (#302, 2026-12-19)

The Rust repository checks read the report destination from the README
and compare it with the package attributes. They check report consent
and opt-out instructions through the agent command and Agentfile.
They also check the existing plugin path and the two shell warnings.

- **Hypothesis**: Rust can verify that the agent command, Agentfile and
  installation guides agree on report consent, the destination and safe
  setup instructions. Two Python test modules can retire.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test repo_controls`
  and `git ls-files '*.py' | wc -l` against 00a3c0297.
- **Success**: Keep all nine cases. Reject both a missing consent step
  and a misplaced setup link. Tracked Python files fall 491 → 489.
- **Pivot**: Retain a module if one assertion is lost, a changed guide
  passes either negative control or a package address differs.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### rust-27: Port developer tools, test harnesses, installers and release checks

#### Python unit test audit (#1802)

- **Hypothesis**: Rust already covers most Python unit test files. An assertion
  review and the routing census will show which Python tests can be retired.
- **Measurement**: Count verdicts in `docs/plans/unit-test-map.csv`, count
  remaining files with `git ls-files 'tests/unit/*.py' | wc -l`, and
  inspect a sample of 15 covered rows against both test sources.
- **Success**: Classify 210 of 210 baseline files, retire at least 25,
  and find 0 false coverage claims in the review sample.
- **Pivot**: If more than 80 files have no verified Rust coverage, keep
  the Python tests and group the gaps by risk for later ports.
- **Anchor**: Feathers (2004), [Working Effectively with Legacy Code](https://www.oreilly.com/library/view/working-effectively-with/0131177052/).

The [unit test map](plans/unit-test-map.csv) covers all 210 tracked Python
files in `tests/unit`, including three pytest support files. Run
`cargo xtask check-unit-test-map` to check that each Python file in the Git
index has exactly one row and each row names an indexed file. Each name in
the `rust_test` column must be `path.rs::function`, a runnable Rust test. Untracked
scratch files do not affect the check. The hosted `checks` part runs it.

The [proof lines](plans/unit-test-proofs.csv) have the columns
`file,function,rust_test`: one line for each Python test function and the Rust
test that proves it. A method is `Class.name`. One Rust test may prove several
functions, and one function may need several lines. The check fails when a
`covered` row has a test function with no line, when a line names a Python
function or a Rust test that does not exist, or when a Rust name has no test
attribute, is ignored, or has a `cfg` other than `cfg(test)`. It does not judge the assertion: a reviewer does.

A proof must outlive the Python code (#2037).
The check also fails when a line names a test file that starts Python and has no `mod oracle;`.
It looks for a Python side, a harness helper that runs one, a `cli` setup command or the interpreter path (`LIVE_PYTHON` in `check_unit_test_map.rs`).
A native-only test may use the harness.
In a file under `tests/`, one live test makes the check refuse every test of that file.
In a source file under `src/`, the check reads only the named test.
Move the test to a [recorded suite](#adding-a-recorded-suite), for example `step_proofs.rs`.

The `rust_test` column names Rust source paths and test functions. For
`covered` rows, every Python assertion has a Rust test that fails for the
same bug, and `missing` records a shared assertion. For `partly`
and `gap` rows, it describes the next case to add. A `gone` row tracks
Python test infrastructure that can disappear when its Python callers go.
Keep a Python test if the normal home still uses its route, an initialized
home still falls back, or a story script needs the file.

The first pass over the wrong answer rows that #1812 left open (#2047) added
Rust tests for seven files: the AI course, the exercise cache, the corporate
content checks, the standup republish, the Pro data sample, the study material
and the new teach cards. Their rows are `covered`. The exercise diagnostics row
gained tests but stays `partly`: `runner::child` reaches the timeout with a one
second limit, but the whole diagnostic comes from `runner::run`, which has a
fixed 600 s limit.

The audit found more than 80 gaps, so this change keeps every Python test.
Take the remaining work in the order used by the map:

| Port package | Gaps | Partial | Start with |
| --- | ---: | ---: | --- |
| Lost data | 17 | 20 | Concurrent task IDs, late decisions and feed receipts |
| Leak | 1 | 46 | Named Python fallbacks and remaining native assertions (#1810) |
| Wrong target | 5 | 41 | Session caps, exact source selection and review recipients |
| Wrong answer | 36 | 31 | Job plan, calendar boundaries and work view results |
| Other | 6 | 1 | Exercise diagnostics and developer tool contracts |

The lost-data follow-up (#1809) records the native cases that match and the
specific Python fallback or missing case for each row. Keep mixed-runtime
storage fixtures as long as Python and Rust can access the same data files.
An initialized-home result in the route census covers that fixture. Check
each refusal case before using the census to retire a Python assertion.

The second open-row pass (#2064) closed four rows with tests only:
`test_work`, `test_feedback_signals`, `test_issue_421` and
`test_issue_377_closed_today`. `test_issue_431` stays open: its Rust tests start
the Python program.
Its new command and web cases are in `crates/cbcli/tests/open_rows_2064.rs`.

The third open-row pass (#2075) closed five more rows with tests only, and narrowed the gap text of seven others.
The next open-row pass (#2075) closed the teacher steps row with tests only, and narrowed the teach drills row to one gap.

#### Developer tool parity

**Hypothesis.** The native event lists, work-day counters and model
routes can detect drift in the documents and the local model reservation.

**Measurement.** Compare the original tile and reservation tests with
`cargo test --locked -p careerbrew-cli --test repository_contracts`.
Use static query text and one synthetic event. Send nothing.

**Success.** Check all 18 queries, the complete activity command list,
the event properties and the one reserved local model. Reject a planted
unknown event and a second reservation. Retire two Python suites.

**Pivot.** Retain the affected suite on one missing assertion, a changed
answer or a planted example that passes.

**Anchor.** [Rust 1.83 set equality and subsets](https://doc.rust-lang.org/1.83.0/std/collections/struct.BTreeSet.html#method.is_subset)
(2024) defines the set comparisons used by these checks.

The reservation check reads the local route through the voice crate
and compares it with the single uncommented entry in `.agents/local-models`.
The query checks compare the tiles with the reports crate's command and
event lists. They also check work-day counters and the proxy event fields
that survive filtering. The test does not send telemetry.

- **Depends on:** `rust-00` to start. Each sub-step names what it waits for.
  The step ends after `rust-26`.
- **Boundary:** repository operations, checks and distribution.
- **Rules for every sub-step:**
  - Domain steps port the assertions for their own capability (see
    [Test files](#test-files-the-file-and-its-assertions-have-different-owners)).
    This step owns the shared harness and the assertions no domain step owns.
  - Keep the browser tests in TypeScript.
  - Inline shell in docs and hooks becomes a native command. Only an
    explicitly inventoried minimal OS bootstrap may stay.
  - Keep the existing gate rules: input-key caching, leak checks, real exit
    codes, the fast and full split, the eval and owner-label rules, the
    content-free run pages and the safe batch-merge guards.
- **Sub-steps** (file counts from the [owner map](#files-per-step)):

  | Sub-step | Files | Waits for | Change | Gate |
  | --- | --- | --- | --- | --- |
  | `rust-27a` shared test harness | 251 | `rust-00`; its last part waits for `rust-26` | Port `conftest.py`, the synthetic fakes, fixture servers, and the claim audit oracle to native test support. Retire the Python observer and capture drivers with the Python oracle. Port the 48 unit and safety files that no domain step owns. | 0 lost negative controls; every remaining unit assertion runs natively |
  | `rust-27b` developer scripts, hooks and installers | 38 | `rust-00`; installers wait for `rust-26` | Move setup, doctor, the gate, checkup, batch gate, metrics and proof, leak checks and release packaging to `xtask`. Port the embedded Node and esbuild backend checker in `check-card-code.py`; the kept UI TypeScript is not an exception for this maintenance code. Check the syntax of Python teaching examples with a maintained native parser, checked against the current `compile()` oracle, with the invalid-code controls; never skip them silently. | clean install, doctor, fast and full gates pass without Python |
  | `rust-27c` e2e stories | 114 | the story's domain step; `lib.sh` and the 11 stories no domain step owns wait for `rust-26` | Port the story runner (`lib.sh`, `browser_story`, the seed helpers) to native test support. Each domain step ports its own stories on that runner. | every story id still has a native e2e test per case |
  | `rust-27d` evals | 39 | `rust-23` (judge adapters) | Port `evals/run.py` and `run.sh` orchestration. Keep the cases, the rubric and the owner labels as data. | eval agreement and owner-label checks match the Python run |
  | `rust-27e` CI workflows | 3 | `rust-27a` to `rust-27d` | Switch the hosted jobs to the native commands. Keep the required check names `gate (ubuntu-24.04)` and `public-readiness` (CI is Linux only since issue #880). | the two required hosted checks are green without Python |

- **Component pre-registration (2026-11-27):** the native tools that
  already landed run behind their scripts, and one more tool is ported.
  Hypothesis: every wrapper gives the same stdout, stderr and exit code
  through the native path and the old path, and the native
  `learnings-table` matches the Python script on every differential case.
  Measurement: `cargo test -p careerbrew-xtask --test native_dispatch
  --test learnings_table`. Success: 100% of cases agree and the planted
  script change fails. Pivot: any disagreement keeps that script on its old
  code. Baseline and measure: pending the batched hosted run (owner
  decision 2026-11-27).
- **State (2026-11-27):** `scripts/input-key.sh`, `scripts/check-docs.sh`
  and US-72 (`scripts/browser-test-receipts.sh`, retired on 2026-12-22) run the native tool when
  `target/debug/careerbrew-xtask` is current, and the old code otherwise.
  Since 2026-12-12 (issue #349) "current" also means newer than the wrapper
  script itself, so an edit to its shell body wins, and a binary named by
  `CAREERBREW_XTASK_BIN` passes the same check.
  `scripts/leak-check.sh` stays on Python: the native scan reads a
  plaintext terms file, and the terms live in encrypted data (rust-04,
  rust-05, rust-07). As of 2026-12-16 the opt-in `cargo xtask gate-steps`
  runs `activation-anchors` and `learnings` in Rust. Since issue #452
  slice rust-27b, `scripts/check.sh` (and so the hosted gate) runs the
  `activation-anchors`, `learnings`, `sources`, `handbook` and `stories`
  steps as `cargo xtask` commands, and their Python scripts are deleted.
  Recorded oracle output in `xtask/tests/fixtures/oracle/` keeps the
  parity tests without Python. See [the parity checks](ci.md#native-activation-and-learnings-checks-303).
- **Inputs:** `scripts/`, `hooks/`, `evals/run.py`, `evals/run.sh`,
  `tests/unit/`, `tests/e2e/`, `lefthook.yml`, `INSTALL.md`, the hosted CI
  workflows.
- **Outputs:** native developer tools and test harness.
- **Gate:** 100% of old assertions map to native tests or a reviewed stronger
  replacement; 0 lost negative controls; clean install, doctor, fast, full and
  eval gates pass without Python.

#### Eval harness (#303, 2026-12-17)

The [eval harness checks](../evals/README.md#eval-harness-migration-303-2026-12-17)
in `crates/voice/tests/eval_cases.rs` cover the original
`test_eval_case_loading.py`, `test_agent_skill_declaration.py` and
`test_judge_completion.py`. They compare the case loaders, check published
skills and exercise the HTTP completion rules with a per-test cache.
US-66 owns the Rust `fake-judge` child until the story exits.
`crates/voice/tests/fake_judge.rs` pins the original fixture's JSON replies
and log bytes. Keep the Python eval runner and judge for the remaining
orchestration and path checks.

#### Hosted gate test coverage (#303, 2026-12-16)

The [hosted checks](agent-hosts-development.md#hosted-check-coverage-303-2026-12-16)
in `xtask/tests/repo_controls.rs` replace `test_hosted_ci.py` and
`test_no_conflict_markers.py`. The Rust integration tests
`browser_test_receipts` and `visual_pictures` replace the corresponding
Python test modules. The receipt tests compare both commands on nested
reports and write failures. Keep the Python command for the documented
depth difference above 900 JSON levels.

#### Judge and path controls (#303, 2026-12-17)

`crates/voice/tests/eval_limits.rs` covers the [judge and path checks](../evals/rubric.md#judge-and-path-checks-303-2026-12-17)
from `test_llm_evals.py`, `test_issue_423_eval_inputs.py` and
`test_issue_423_eval_output.py`. Each test child owns its synthetic repo,
clock, data root, cache and labels. The native runner gives each CLI case a
separate process environment. Tests check cleanup after success, nonzero
exit and termination. They also check the restored root at the label read.

The judge requires a nonzero `O_NOFOLLOW` at compile time. The tests swap
a file for a symlink after resolving its path. Unit tests in `judge.rs`
change a parent link before directory creation and fail the final write
to check that the original file survives. Keep the existing rust-23
comparison against the Python judge until runtime cutover.

#### Batch and cache tests (#303, 2026-12-19)

- `xtask/tests/batch_gate.rs` runs the batch script with a local Git
  origin and a fake hosting command. Each case owns the branches,
  scratch worktree and command log. The simulated checks record the
  tested tree and can fail on one branch or a combination.
- `xtask/tests/gate_cache_runtime.rs` includes the cache and merge
  cases from the Python suite. G01 to G03 record the actual argument
  lists and session cleanup. Each case retains a unique temporary
  directory with its synthetic repository and evidence. A successful
  Python step must never hide a failed Rust step.

See [the prediction and commands](observability.md#native-gate-regression-checks-303).

#### Story runner tests (#303, 2026-12-16)

The [scheduling and result controls](ci.md#story-scheduling-and-result-tests-303-2026-12-16)
in `xtask/tests/story_batches.rs` replace `test_e2e_runner.py` and
`test_e2e_results.py` from the original rust-27a list. Keep the actual
story scripts and the capability report as comparison targets.

#### Browser harness tests (#303, 2026-12-17)

Rust owns the assertions from four Python modules. The Python server and
one-process seeder still supply the current runtime behavior. The browser
repair fixture remains TypeScript.

- `xtask/tests/browser_fixtures.rs` covers `test_playwright_server.py` and
  `test_web_seed.py`. Hold a loopback port to reject false readiness and
  check the input and clock across seed calls. The native front must announce
  the requested port and its handler must answer before readiness.
- `xtask/tests/story_controls.rs` covers `test_e2e_lib.py`. Check the
  tracked stories, spec titles, control mappings and discovery receipts.
  Both US-72 stories must use their assigned shard. Run
  `heavy-run cargo test -p careerbrew-xtask --bin careerbrew-xtask browser_shards_cover_full_discovery_once`
  to compare both lists with the full list using the native receipt parser.
  Only the test's temporary Playwright cache gets a damaged entry.
- `xtask/tests/repair_fixture.rs` covers `test_mcp_browser_fixture.py`.
  The Node probe injects process errors and records object identity.
  Rust checks the original error, process exits and bounded diagnostics.

Run these tests with the web dependencies installed from the lockfile.
Every invocation uses a temporary home. See [the prediction and commands](agent-hosts-development.md#browser-harness-tests-303-2026-12-17).

#### Repository checkup tests (#303, 2026-12-17)

- `xtask/tests/open_work.rs` checks five cases from `test_open_work.py`.
  Both implementations read the same temporary Git history. Only the
  fixture owns the local and remote-tracking refs.
- `xtask/tests/hosted_status.rs` and `xtask/tests/repo_monitor.rs` cover
  the 12 `test_hosted_gate.py` cases. The shell and native commands read
  fake workflow results. Checkup still uses the Python report renderer.
  Only the shell offers the local gate option. The test uses a marker
  script in its place.
- `repo_monitor` also covers both `test_checkup_html.py` cases. It checks
  the verdict, blockers, next steps, escaping and output location.
  Each run owns a fresh temporary report store.

See [the prediction and commands](agent-hosts-development.md#repository-checkup-tests-303-2026-12-17).

#### Python source checks (#303, 2026-12-19)

The [affected-test selector](agent-commands.md#python-source-checks-in-rust-303-2026-12-19)
and `xtask/tests/clock_reads.rs` use the same Ruff parser and public
file reader. They replace `scripts/tests_affected.py`,
`test_tests_affected.py` and `test_clock_reads.py`. The selector tests
exercise seven Git histories, including invalid inputs and cancellation.
The clock check counts the direct reads by function and reports any
new read with its line number. The selected tests still run in Python.

#### Installer and doctor tests (#303, 2026-12-16)

`xtask/tests/terminal_install.rs` owns the eight installer cases from
`test_issue_175.py`. It drives the role prompt on a temporary terminal
and checks that unattended setup skips it. EOF and EIO both release
the terminal before the child wait.

`xtask/tests/offline_doctor.rs` covers the 16 readiness cases and 11
doctor cases from `test_rust_readiness.py` and `test_doctor_rust_deps.py`.
Each test owns a temporary checkout with a separate tool directory and
call log. The tests exercise the real shell entrypoints. The doctor
still uses Python to read metadata and check the Node version.
See [the prediction and commands](agent-hosts-development.md#install-and-doctor-regression-tests-303-2026-12-16).

#### Readiness and install tests in Rust (#303, 2026-12-22)

`xtask/tests/public_readiness.rs` replaces `tests/unit/test_public_readiness.py`.
It runs the unchanged `scripts/public-readiness.sh` on synthetic repositories.
`install_prompt_and_steps` in `xtask/tests/repo_controls.rs` already covers `tests/unit/test_install_prompt.py`, so that file is deleted.

The shell entry point now runs the Rust readiness tool.
The black-box tests exercise it on synthetic Git trees.
See [the recorded planted faults](#public-readiness-port-planted-faults-303-2026-12-22).

- **Hypothesis**: Rust tests reject each planted defect that the Python tests rejected.
- **Measurement**: the hosted `xtask` part, and `git ls-files '*.py' | wc -l` before and after.
- **Success**: every Python test function has a Rust test, all pass on hosted CI, and both Python files are gone (-100%).
- **Pivot**: 1 Python assertion without a Rust owner keeps its Python file.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Public readiness port: planted faults (#303, 2026-12-22)

`xtask/tests/fixtures/readiness/faults.json` plants one fault for each check in a synthetic repo.
`verdicts.json` records the Python script's exit status and all 22 surface rows.
`xtask/tests/public_readiness_faults.rs` compares the native shell entry point with those recorded answers.
It also checks that the two release workflows still require the full readiness check.

`scripts/public-readiness.sh` builds and runs `release-tree`.
The wrapper loads the owner's pattern after the build and pipes it to the binary.
S16 and S20 still use the checkout's `.venv/bin/careerbrew` to read the owner's settings.

- **Hypothesis**: one planted fault for each check finds every verdict that the Rust port changes.
- **Measurement**: the hosted `xtask` part (`public_readiness_faults`).
- **Success**: 28 cases; 19 of 19 checks fail on their planted fault; 0 differences on ported checks.
- **Pivot**: 1 difference keeps the workflows on the script.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Small test twins (#452, 2026-12-16)

Nine `tests/unit` files retired. Their checks run in Rust against the
component crates, in synthetic data folders:

- `test_issue_228.py`, `test_issue_316.py`, `test_issue_374_legacy_feed.py`:
  `crates/feed/tests/component.rs` (open asks closed by a PR or ticket link,
  calendar reply ids, a malformed legacy ask).
- `test_issue_311.py`: `crates/workday/tests/component.rs` (the `about` line
  of a work step).
- `test_issue_357_session_claim.py`, `test_issue_401.py`, `test_issue_429.py`:
  `crates/sessions/tests/component.rs` (PR claim identity, the local scope of
  a saved draft, approval notes hidden from the watch list).
  `sessions::cli::draft_replace_with` takes the draft store, so a test can
  pass one that fails to clear or to read back.
- `test_jira_connector.py`: `crates/sources/tests/jira.rs`.
- `test_issue_366.py`: the `data-show-*` rows of the `rust05` entry in
  `xtask/tests/component_parity.rs` already check every case.

#### Push hook tests (#303, 2026-12-16)

The [push safety controls](migrate-to-public-history.md#push-safety-test-retirement-303-2026-12-16)
now run in Rust. Three entries in the historical rust-27a list below
(`test_pre_push_root_guard.py`, `test_pre_push_secret_range.py` and
`test_push_context.py`) retired. The live inventory tracks the two
existing native integration suites.

#### Gate cache controls (#303, 2026-12-16)

- **Hypothesis**. Rust can cover all ten external runner and Git identity
  test modules from `6d443c23b` and reduce tracked Python files from 614 to 604.
- **Measurement**. Run `heavy-run cargo test -p careerbrew-xtask --test gate_cache_runtime`
  and `git ls-files '*.py' | wc -l`. Use disposable Git repositories with
  the real gate and input-key scripts. Change lint, format, unit, types,
  web, e2e and Cargo inputs. Vary index, revision and worktree state.
  Compare the original pass/fail predicates, diagnostics, call order,
  cache bytes, timestamps and event flags. Ignore elapsed time only.
- **Success**. Preserve 100% of the assertions with zero stale passes.
- **Pivot**. Keep any module with even one unmatched control.
- **Anchor**. [Munafò et al., 2017](https://doi.org/10.1038/s41562-016-0021)
  on specifying tests before measuring results.

The Rust integration test `xtask/tests/gate_cache_runtime.rs` (rust-27a,
kept as native test code) runs these controls in the hosted xtask suite.
It replaces ten modules with 31 cases. The gate scripts remain under test.
No production route changes.

#### Peer lesson transfer (#302)

- **Hypothesis**: Native peer transfer preserves lesson numbering and privacy checks with no duplicate lines.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_peertransfer` compares output, status, files and normalized events with Python at 1c3718c4439ca235220f204453b908fc38e5e3c6. Use scratch lesson files and synthetic work trials. Check new and repeated entries, rejected content and corporate import.
- **Success**: 2/2 actions served with 100% agreement and zero private or duplicate lines. Hosted CPU p95 and peak RSS each at most 1.10 times Python before final activation.
- **Pivot**: Keep any case with one discrepancy, a privacy failure or a ratio above 1.10 on Python.
- **Anchor**: Kalibera and Jones (2013), https://doi.org/10.1145/2464157.2464160.

Native peer export and import handle plain ASCII work trial lines with
decimal results. They use the public scrubber and suspect-name checks.
Import takes the lesson directory lock and replaces the file only for new
lines. Corporate imports, redaction inputs, unfamiliar rules and unsupported
numbers go to Python before any lesson is written or printed.

#### Native redaction for the listing and the routed commands (#302, 2026-12-16)

- **Hypothesis**: `actions` (text), the six routed commands, the two telemetry commands (`rust02.rs`), the seven learn commands (`rust12.rs`), the eight settings and approval commands (`rust05.rs`) and the two pairing commands (`rust08.rs`) print the same bytes as Python in a home with a redaction input (`sensitive-terms.txt`, `profile.yaml`, `plugins.lock.json`). Before this change each of the 26 refused there (exit 64), and Python ran the command.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test parity --test cli --test step_rust02 --test step_rust05 --test step_rust08 --test step_rust12` and `heavy-run cargo test -p careerbrew-cli --lib said`. Each test compares stdout, exit code, data-root files and event rows with Python (`CAREERBREW_NATIVE=off`). Source d789234ac.
- **Success**: In the five parity homes with a readable redaction input, native service is required in 26 of 26 cases (five readers in four homes, all six commands in the home with a backup), with 100% agreement. The step tests require native service with a redacted line for 2 of 2 telemetry commands, 4 of 4 learn cases, 11 of 11 settings and approval cases and 3 of 3 pairing cases. 0 of 26 commands refuse only because an input file exists.
- **Pivot**: At one discrepancy that one fix round does not close, that command keeps its refusal for that input.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.hpl.hp.com/hpjournal/98aug/aug98a4.pdf).

Python's `say` is `print(privacy.redact(text))`. The terms come from the data
root's `sensitive-terms.txt`, the profile (name, employer, email and the
`sensitive` list) and each plugin's terms file. `say_terms` in
`crates/cbcli/src/lib.rs` reads the same terms with
`careerbrew_setup::redaction`. With no input file it reads nothing.

- `actions` (text): each row and the count line are one `say` call, so each
  line is redacted on its own (`say_lines`).
- Routed commands: the handler runs first, as in Python. The terms are read
  only when a line is printed. The handler's lines do not show where one `say`
  text ends, so `say` compares two results: each line redacted on its own, and
  the whole text redacted as one piece. When they differ, the run refuses. This
  covers a term that matches across a line break, and a line that Python would
  normalize as part of a redacted text.

- Step modules: a module reads the terms first (`Ctx::say_terms`), so a
  refusal comes before any write. It then passes its outcome to
  `steps::said` with the form of its `say` calls: `Said::One` (the whole
  output is one `say` text, as an error line or a note is), `Said::Lines`
  (one `say` per line) or `Said::Unknown` (the guarded form above; only for a
  handler that writes no record). `rust02.rs`, `rust05.rs`, `rust08.rs` and
  `rust12.rs` are the first four modules.
- A handler that writes its own event row, or that prints more than one
  `say` text after a write, redacts inside: `config show` redacts each row
  before its event row, and `pair init` redacts the corporate notice
  and the path message. Only a real terminal receives the generated key.
- `approvals list` and `approvals guidance` use the guarded form. A title or
  a note with a line break and a term to redact goes to Python.

These cases still go to Python (exit 64): a profile that is not a map, a
`sensitive` value of another type, a terms file with a line break that
`str.splitlines` reads another way, a plugin lock or manifest that the setup
crate refuses, and a data root that `CAREERBREW_HOME` does not name. Each
other step module keeps its own refusal (`Ctx::redact_inputs_present`, 51
calls in 30 files at that change; the parts below give the newer count)
until it is ported the same way: each one needs a check
of where Python calls `say`, and of what else it reads from the profile or
the plugins.

#### Native redaction in the cards, teach and project steps (#302, 2026-12-16)

- **Hypothesis**: 52 commands print the same bytes as Python in a home with a profile or a terms file: the 13 of `rust20.rs` (cards, library, drill lists, `import notion`), the 9 of `rust21.rs` (teach, goals, drill answers) and 30 of the 31 of `rust24.rs` (projects, time, signals, telemetry). Before this change each one refused there (exit 64), and Python ran the command.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust20 --test step_rust21 --test step_rust24`. Each test compares stdout, exit code, data-root files and event rows with Python (`CAREERBREW_NATIVE=off`). Source d2fb1b4e6.
- **Success**: Each of the three test files requires native service with redacted lines equal to Python's (`lines_are_redacted_as_say_does`): 4 exact texts for `rust20.rs`, 6 for `rust21.rs`, 10 for `rust24.rs`. A home with terms serves as many cases as the same home without them. 0 of the 52 commands refuse only because a profile or a terms file exists.
- **Pivot**: At one discrepancy that one fix round does not close, that command keeps its refusal for that input.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.hpl.hp.com/hpjournal/98aug/aug98a4.pdf).

Each module reads the terms first (`Ctx::say_terms`), before any write. It
then names the form of its `say` calls for `steps::said`.

- A text that Python prints with `print` stays as it is: the JSON of
  `cards explain-queue`, `metrics time-saved --json` and `indie review
  --json`. The text form of `indie review` redacts its own lines. A JSON text that Python prints with `say` is redacted as one text.
- `cards review`, `drill session` and `drill speak` redact each `say` text
  inside the handler (`steps::say_text`). The `input()` prompt of a review or
  a session is not a `say` text, and `drill speak` cannot refuse after the
  speech engine ran.
- A writer whose every `say` call is one line is redacted line by line
  (`project add`, `project check`, `project sync`, `project source`,
  `telemetry on`). A reader
  whose lines do not show where one `say` text ends uses the guarded form
  (`project show`, `project list`, `checklist`, `signals`), so it can still
  refuse.
- `cards publish` keeps its refusal on a redaction input: Python also checks
  the cards against the profile there.
- A plugin lock still goes to Python (`Ctx::plugins_present`): a plugin can
  add rubrics, knowledge files and project rules.

After this change `Ctx::redact_inputs_present` has 49 calls in 28 step files
(51 in 30 before, −3.9% and −6.7%).

#### Native redaction in the day, promise and session steps (#302, 2026-12-16)

- **Hypothesis**: 44 commands print the same bytes as Python in a home with a profile or a terms file: the 21 of `rust16.rs` (day wrap, loops, history, handoff, plan, promise writers), the 12 of `rust17.rs` (results, promise lists, learn answers) and 11 of the 13 of `rust15.rs` (session handoff and ask, day check, day update, day questions). Before this change each one refused there (exit 64), and Python ran the command.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust15 --test step_rust16 --test step_rust17`. Each test compares stdout, exit code, data-root files and event rows with Python (`CAREERBREW_NATIVE=off`). Source 2ca495b63.
- **Success**: Each of the three test files requires native service with redacted lines equal to Python's (`lines_are_redacted_as_say_does`): 13 exact texts for `rust15.rs`, 15 for `rust16.rs`, 7 for `rust17.rs`, and 6 `--json` texts with no redaction. A home with terms serves as many cases as the same home without them. 0 of the 44 commands refuse only because a profile or a terms file exists.
- **Pivot**: At one discrepancy that one fix round does not close, that command keeps its refusal for that input.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.hpl.hp.com/hpjournal/98aug/aug98a4.pdf).

The three modules follow the same rules as the part above.

- A `--json` text is printed with `print` and stays as it is (`day wrap`,
  `day loop status`, `day handoff show`, `day history`, `day check`,
  `day question recheck`, `work promise list`).
- A note after a write and an `error:` line are one `say` text. They are
  redacted as one text, so they never refuse after the write.
- `day loop end`, `learn start`, `day check`, `day update` and
  `day question recheck` print more than one text after a write or an event
  row. Each one redacts its texts inside the handler (`steps::say_text`).
- A reader whose lines do not show where one `say` text ends uses the
  guarded form (`day loop status`, `day history`, `day suggestions`,
  `day question list`, `day handoff show`, `day results`,
  `work promise list`, `work promise outcomes`). It refuses when a term
  matches across two texts.
- `day render` and `day end` keep their refusal on a redaction input: the
  run report cuts each text to a length after it redacts it
  (`report._clip`).
- The home checks of the history, the planner and the work day plan now
  allow `profile.yaml` and `sensitive-terms.txt`. Python reads these two
  files only to redact what it prints.
- A plugin lock still goes to Python: `plan.build` and
  `may_show_business()` read it.

After this change `Ctx::redact_inputs_present` has 35 calls in 28 step files
(49 in 28 before, −28.6% and 0.0%).

#### Native redaction in the feed, live, notify and indie steps (#302, 2026-12-16)

- **Hypothesis**: 40 commands print the same bytes as Python in a home with a profile or a terms file: the 19 of `rust13.rs` (work feed, team, inbox, task, promo), the 10 of `rust14.rs` (live feed, notifications, session list) and the 11 of `rust25.rs` (indie bets, peer experiment, changes). Before this change each one refused there (exit 64), and Python ran the command.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust13 --test step_rust14 --test step_rust25`. Each test compares stdout, exit code, data-root files and event rows with Python (`CAREERBREW_NATIVE=off`). Sources 4baf064c7, 23969008b and ae20c8d04.
- **Success**: Each of the three test files requires native service with redacted lines equal to Python's (`lines_are_redacted_as_say_does`): 15 exact texts for `rust13.rs`, 12 for `rust14.rs`, 11 for `rust25.rs`, and 6 `--json` texts with no redaction. A home with terms serves as many cases as the same home without them. 0 of the 40 commands refuse only because a profile or a terms file exists.
- **Pivot**: At one discrepancy that one fix round does not close, that command keeps its refusal for that input.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.hpl.hp.com/hpjournal/98aug/aug98a4.pdf).

The three modules follow the same rules as the parts above.

- The `--json` text of an `indie` command, of `work session list` and of
  `work live status` is printed with `print` and stays as it is.
- The JSON of `work team list`, `work feed cycle` and `peer experiment` is
  printed with `say`. It is redacted as one text, so a term can hide a key
  or a value.
- A note after a write and an `error:` line are one `say` text. They are
  redacted as one text, so they never refuse after the write.
- `day inbox` writes the inbox and prints more than one text. It redacts
  each text inside the handler (`steps::say_text`).
- `work live start` prints one text per line after its write. With terms it
  refuses before the write when a source text or a cursor text holds a line
  break: a term could then match across two printed lines.
- A reader whose lines do not show where one `say` text ends uses the
  guarded form (`notify list`, `notify status`, `work session list`,
  `work live status`, `indie bets`, `peer experiment`). It refuses when a
  term matches across two texts.
- A plugin lock still goes to Python: `may_show_business()` and the live
  sources read it.
- `rust14::inputs_ok` keeps its refusal on a redaction input. The collect
  and work-day steps and the recorded review ask still use it; they do not
  redact yet.

After this change `Ctx::redact_inputs_present` has 33 calls in 26 step files
(35 in 28 before, −5.7% and −7.1%).

#### Settings and first consent in an initialized home (#1277)

- **Hypothesis**: The current settings writers reject the initial backup path and priority edits reject a changed YAML layout. Reading the value once per plan and rechecking it under the settings lock with the shared PyYAML emitter will serve all six settings probes. The consent timestamp uses UTC wall time even when the planner clock is pinned. The seventh probe must never send earlier events.
- **Measurement**: Compare 200 strings with real PyYAML using `cargo test --locked -p careerbrew-cli --test settings_scalars`, run `scripts/step-oracle.sh record step_settings_edits`, then `cargo xtask python-need --write`. Check that consent falls within the run in UTC. Compare every other field, including the byte offset after the last complete event. Keep tracking disabled in all consent cases.
- **Success**: 0 of the 7 settings and consent probes still require Python, 200 of 200 dumps match byte for byte and 0 records change on unsupported input.
- **Pivot**: Stop and report if more than 10 strings differ after one day or any pre-consent event can be sent.
- **Anchor**: PyYAML 6.0.2 (2024), [SafeDumper emitter source](https://github.com/yaml/pyyaml/blob/6.0.2/lib/yaml/emitter.py).

The CLI, web and tutor use the same PyYAML emitter. The narrower CLI
writers rejected the example backup path. The settings reader now checks
parser events so quotes and comments can change without changing values.
It refuses ambiguous inputs such as aliases, tags, merge keys, dates,
noncanonical numbers and duplicate keys before the settings lock. A write
checks the prior mapping again under that lock. Priority show only reads.

PyYAML 6.0.3 supplied 200 strings in both a list and a scalar field with
`sort_keys=False, allow_unicode=True`. All 400 dumps matched. The pinned
recorder also checked 28 successful settings cases and 16 opt-ins across
plain and encrypted homes with and without terms. The test pins the planner
to 2001, checks consent against UTC wall time and compares every other
state field, including the byte offset through the last complete event.
A prior complete yes keeps its timestamp. The added consent cases use
a synthetic key, an empty key or no DO_NOT_TRACK variable. They disable
event collection and have no pending install. All 12 match Python, as do
the four edits with nested settings, integers and a long key.

Additional settings and consent comparisons

- **Hypothesis**: Editing one key preserves nested settings, integers and long keys in PyYAML's output. The consent answer matches Python when tracking switches or key availability change.
- **Measurement**: Use `scripts/step-oracle.sh record step_settings_edits` with four home variants, one compound settings edit and three consent environments. Compare the saved settings and consent state with the recorded Python answers.
- **Success**: All 16 new comparisons match, with 0 network requests.
- **Pivot**: Stop on 1 unexpected request. Investigate each byte difference before shipping.
- **Anchor**: PyYAML 6.0.3 (2025), [SafeDumper emitter source](https://github.com/yaml/pyyaml/blob/6.0.3/lib/yaml/emitter.py).

All seven initialized-home probes now run natively. The same seven
improve in a terminal. With a plugin only `config set` and `telemetry off`
change. The `work priority remove` probe returns 2. The separate recording
removes an existing item successfully in each home. The train also had
two newly native web routes in all three homes, so the table changes
22 rows in total. Of the original 28, nine day commands belong to #1256
and two imports without a source belong to #1278.

Review checks for #1303

- **Hypothesis**: A stricter YAML boundary will preserve ambiguous settings and prevent a native opt-in on corporate or unreadable machines.
- **Measurement**: Check `step_settings_edits` with the four extra Unicode characters, a corporate role and an unreadable machine file.
- **Success**: All 6 return 64 before a lock, settings edit or consent event.
- **Pivot**: Stop if even 1 case writes before refusing.
- **Anchor**: PyYAML 6.0.3 (2025), [scanner source](https://github.com/yaml/pyyaml/blob/6.0.3/lib/yaml/scanner.py).

#### Reinstall a local plugin in an encrypted home (#1277)

- **Hypothesis**: The older local plugin installer rejects an encrypted home before it can read the existing lock through the vault. The same reinstall can run in Rust once it checks that lock and prepares the write key before replacing the installed copy.
- **Measurement**: `scripts/step-oracle.sh record step_sealed_plugin_reinstall` compares output, events, the installed tree and decoded lock bytes with Python in four synthetic homes. The suite also checks both missing and wrong keys. `cargo xtask python-need --write` checks the original 28 probes.
- **Success**: All 4 reinstalls match Python, both sealed locks stay encrypted, both key failures leave the home intact, and 0 of the original 28 probes fall back to Python.
- **Pivot**: Stop on 1 parity difference, 1 write on a key failure or 1 regression in the original probes.
- **Anchor**: Parnas (1972), [On the Criteria To Be Used in Decomposing Systems into Modules](https://dl.acm.org/doi/10.1145/361598.361623).

The initialized-home census on main already serves all 28 original probes.
The extra reinstall case reads the prior lock through the vault before staging.
On Linux, all four reinstalls matched Python. Both sealed locks stayed encrypted,
and both key failures left the prior lock and installed files in place.

The focused suite also checks one reinstall without a pinned clock.
It must exit 0, preserve the first install time and save a UTC timestamp
within the run. Stop on one fallback or one timestamp outside that interval.

Review checks for #1798

- **Hypothesis**: Checking the staged manifest and reading settings without creating a key will protect native reinstalls when the source changes or settings cannot be read. Copying directory modes will preserve Python's permissions.
- **Measurement**: From this checkout, run `gh workflow run ci.yml --ref "$(git branch --show-current)" -f part=native-cli`. The staged manifest unit test and the reinstall suite check refusal, stored bytes and permissions.
- **Success**: All 4 regression checks pass. The 2 settings refusals change 0 records and the staged manifest check returns 0 confirmation lines for changed input.
- **Pivot**: Stop on 1 unexpected write, confirmation or permission difference.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Machine and review redaction checks (#1282)

- **Hypothesis**: A shared term reader will exclude YAML dates consistently. A direct call will catch a missing plugin guard that the outer dispatcher hides.
- **Measurement**: Run `cargo test --locked -p careerbrew-cli --lib --test step_rust14 --test step_rust28b --test step_unowned`. Check the same date as an unquoted value and as quoted text. Check the review helper with and without a lock, and one handoff with an embedded newline.
- **Success**: All 3 cases match Python or refuse before use, with 0 exposed terms. Keep the invalid profile and invalid terms cases separate from the unconditional plugin refusal.
- **Pivot**: If any term leaks or a recorded review runs with a lock, stop and isolate the mismatch.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Sealed work and day records (#1277)

- **Hypothesis**: Letting Store read and seal work and day records will reduce the 19 encryption refusals in the first group without exposing plaintext. Other guards can still return a command to Python.
- **Measurement**: Run `scripts/step-oracle.sh record step_sealed_work` and `cargo xtask python-need --write`. Compare the initialized home with the 120 fallbacks on train #1272. Inspect synthetic writes for the vault header and verify the decrypted records. Exercise missing and incorrect keys.
- **Success**: At least 10 of the 19 probes run natively, with 0 plaintext records written in sealed homes and 0 changed records after a key failure.
- **Pivot**: Stop on any unsafe write. If fewer than 6 probes improve, identify the next guard for each remaining probe before extending the port.
- **Anchor**: Parnas (1972), [On the Criteria To Be Used in Decomposing Systems into Modules](https://dl.acm.org/doi/10.1145/361598.361623).

The first group removed 7 of 19 initialized-home fallbacks. Task and team
writes and four promise commands now run in Rust. Seven day commands
still reject files outside the day reader's list, and two reject extra
settings (#1256). The three priority commands require settings in the
exact YAML form the writer produces. The example uses an inline list
for `backup_targets`. These checks still apply to both types of home.

#### Sealed writes outside the initial probes (#1277)

- **Hypothesis**: The census misses encrypted writes when a probe has no draft, concept source, profile fields or fresh review home. Store can handle all four without a plaintext append or deletion before key validation.
- **Measurement**: Run `scripts/step-oracle.sh record step_sealed_records`, the full `step_rust10`, `step_rust12` and `step_unowned` files and `cargo xtask python-need --write`. Check the encrypted header and decrypt synthetic output. Try missing and incorrect keys against existing records.
- **Success**: All 4 writes match Python, 0 sealed records become plaintext and 0 existing records change on key failure. The census must add 0 Python dependencies.
- **Pivot**: Stop on 1 unsafe write or 1 new fallback. Keep a guard where the corresponding storage operation lacks coverage.
- **Anchor**: Parnas (1972), [On the Criteria To Be Used in Decomposing Systems into Modules](https://dl.acm.org/doi/10.1145/361598.361623).

Draft replacement opens the previous record before the lock and again
under it. Store replaces the file atomically. The concepts importer opens
both destinations before changing either one. Profile edits read through
Store and review appends its history under the vault lock. The 16 recorded
successes cover four home variants per command. The census probes do
not reach these writes. Refreshing the table on train D also picks up
two web routes in each home, for six rows independent of this change.

#### Profile-aware CLI output (#1250)

**Hypothesis.** Reading terms before a write and matching each Python
print call lets native handlers run with a profile and keeps stored data
intact. **Measurement.** Compare the step tests with and without terms.
Run `git grep -n 'redact_inputs_present()' -- crates/cbcli/src/steps`
and `cargo xtask python-need` after the parallel ports reach main.
**Success.** All six remaining guarded files in this lane lose the
profile-only check. After all four ports, zero such calls remain and the
initialized-home total falls from 183 to 110 or less. **Pivot.** Above
130, classify the remaining guards before choosing more ports.
**Anchor.** McKeeman, [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998).

The proof, peer, operations, report, data and workday handlers read
redaction terms before the first write. Text follows the Python call
boundaries. A JSON document sent to `say` is one text. Direct `print`
output stays unchanged. A peer transfer checks the complete lesson,
including its metric and verdict, before export or import. Review and
indie reports redact each summary field before truncating it. An
unreadable term source still returns the command to Python.

The December 22 census on train #1272 measured 120 initialized-home
fallbacks. Issue #1250 groups the 94 CLI commands, 25 web routes and
watcher startup by the guard that sent each to Python.

#### Redaction checks after #1260

- **Hypothesis**: Testing the six handlers with matching terms will expose missed redactions. Today zero probes distinguish the two text call boundaries. A local guard also keeps recorded reviews from using a plugin without relying on the caller.
- **Measurement**: `cargo test --locked -p careerbrew-cli --test step_peertransfer --test step_rust14 --test step_rust19intake --test step_rust19ops --test step_rust19proofs --test step_unowned --test step_rust28b` on hosted Linux. Compare Python, native and console output.
- **Success**: 6 of 6 handlers mask a term, 2 of 2 text boundaries match Python and 2 malformed term sources refuse before a write. The feed also refuses every plugin lock. A direct reader test checks a malformed lock.
- **Pivot**: If 1 or more cases expose a term or change stored content on refusal, stop and isolate the unsafe path. Investigate unrelated output differences separately.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

For `day start` and `jobs levels`, Rust redacts each text that Python
passes to `say`. A term can match across a line break inside one field.
It cannot match across two calls. The levels command sends its JSON to
one `say` call. The day command prints its JSON directly.

#### Sealed settings, learning and import records (#1277)

- **Hypothesis**: Reusing Store for the other nine probes will let at least five run natively in an initialized home. The import must seal its input bundle as Python does.
- **Measurement**: Run `scripts/step-oracle.sh record step_sealed_settings` and `cargo xtask python-need --write`. Compare the nine rows with train #1272, whose initialized home still needed Python for 120 probes.
- **Success**: At least 5 of 9 probes improve with 0 unsealed writes or key failures that change existing records. Across both groups, the target is at most 6 remaining refusals out of 28.
- **Pivot**: Stop on any unsafe write. If more than 14 of the original 28 probes still refuse, classify their next guards before broadening support.
- **Anchor**: Parnas (1972), [On the Criteria To Be Used in Decomposing Systems into Modules](https://dl.acm.org/doi/10.1145/361598.361623).

On train `5530e8432`, cards, exercise sync and prep account for 3 fewer
initialized-home fallbacks. Seven rows change across all three homes.
The 36 successful cases cover all nine commands with and without terms
and with and without encryption. Import checks the old records before
deleting library pages, then seals both the output and the source bundle.
Ladder and prep use checkout-local knowledge. For those commands the
recorder requires direct native parity and verifies that the console
from the frozen checkout defers to Python.

The two groups remove 10 of the original 28 initialized-home fallbacks.
The 18 remaining cases exceed the pivot threshold. They need separate work.

| Probes | Count | Remaining check |
| --- | ---: | --- |
| Day commands | 9 | Extra files or settings in the planner (#1256) |
| Priority commands | 3 | The initial inline list changes when YAML is written again |
| Config set, telemetry off, time baseline | 3 | The settings writer rejects the home-relative backup path |
| Ladder and Notion imports | 2 | The probe home lacks the input file or bundle |
| Telemetry on | 1 | A new opt-in needs a consent timestamp |

#### Native redaction in the draft, claim, job and prep steps (#302, 2026-12-17)

- **Hypothesis**: 22 commands print the same bytes as Python in a home with a profile or a terms file: the 11 of `rust10.rs` (draft fit, check, show and replace, work claims, work agent events, mail scan, research page), the 10 of `rust19.rs` (jobs log, choose, unchoose, strategy and interview gaps, prep story and check, interview, interview patterns, research stale) and `day watch status` (`rust23.rs`). Before this change each one refused there (exit 64), and Python ran the command.
- **Measurement**: `heavy-run cargo test -p careerbrew-cli --test step_rust10 --test step_rust19 --test step_rust23`. Each test compares stdout, exit code, data-root files and event rows with Python (`CAREERBREW_NATIVE=off`). Sources 9d5b27095, 02bc38a21 and 875cf7fc0.
- **Success**: Each of the three test files requires native service with redacted lines equal to Python's (`lines_are_redacted_as_say_does`): 21 exact texts for `rust10.rs`, 6 for `rust19.rs`, 3 for `rust23.rs`. A home with terms serves as many cases as the same home without them. 0 of the 22 commands refuse only because a profile or a terms file exists.
- **Pivot**: At one discrepancy that one fix round does not close, that command keeps its refusal for that input.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.hpl.hp.com/hpjournal/98aug/aug98a4.pdf).

The three modules follow the same rules as the parts above.

- The `--json` text of `draft fit`, of `work claim list` and of a saved
  `draft replace` is printed with `print` and stays as it is.
- The JSON of `work agent show`, `jobs strategy`, `interview-patterns` and
  `prep check` is printed with `say`. It is redacted as one text, so a term
  can hide a key or a value.
- A note after a write and an `error:` line are one `say` text. An error of
  `draft replace --json` is a `say` text too.
- `draft fit`, `jobs strategy`, `prep check` and `day watch status` print
  more than one text after a write or an event row, or with a known text
  per line. They redact each text inside the handler (`steps::say_text`).
- `mail scan` prints one `say` text per line after its event row.
- A reader whose lines do not show where one `say` text ends uses the
  guarded form (`work claim list`, `work agent show`, `interview-patterns`,
  `research stale`, `jobs interview-gaps`). It refuses when a term matches
  across two texts.
- A plugin lock still goes to Python.

After this change `Ctx::redact_inputs_present` has 30 calls in 23 step files
(33 in 26 before, −9.1% and −11.5%).

#### Refuse unusable job choices (#302, #836, #837, 2026-12-21)

- **Hypothesis**: Checking only the report number lets Rust save a choice that Python rejects. Checking the score, duplicate numbers and interview history before writing will prevent those choices.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-cli --test step_rust19 jobs_choose`. Compare the exit code, message, files and events with Python in synthetic homes.
- **Success**: All three refusal cases exit 1 and match Python exactly. No rejected choice changes the saved picks or emits a success event. Valid choices still exit 0.
- **Pivot**: At one mismatch, narrow the native path for that input before it writes.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.hpl.hp.com/hpjournal/98aug/aug98a4.pdf).

### rust-28: Retire the old implementation and verify fresh-machine releases

- **Depends on:** `rust-26`, `rust-27`.
- **Boundary:** supported platforms, release artifacts and rollback.
- **Change:**
  - Delete the retired Python and shell code, only after native parity.
  - Remove the Python runtime and developer dependencies, old launchers and
    import paths.
  - Package native binaries for the supported targets, with checksums and the
    dependency and licence inventory.
  - Test clean and existing-data installs, start-up, watch and shut-down, the
    UI, backup restore and safe downgrade.
  - Keep an immutable last-Python release for rollback. It is not a hidden
    runtime fallback.
- **Inputs:** the Cargo workspace, package and install metadata, all remaining
  inventory rows, `README.md`, `INSTALL.md`, `AGENTS.md`, `pyproject.toml`,
  `uv.lock`, `.python-version`.
- **Outputs:** the native release and the last-Python rollback release.
- **Gate:** 0 unassigned first-party executable files; 0 Python app or
  developer-tool requirements; 100% of supported install, upgrade and rollback
  cases and the whole-repo gates pass. The final manifest shows no application
  or developer-tool Python requirement and no unassigned executable code.

#### rust-28 first cut (2026-11-29)

**Decision: keep Rust.** The owner decided on 2026-11-29 to keep the native
binary and move on. Commands move one at a time behind
`config/native-routes.txt`; Python stays as the fallback until each command
is native.

**State on `main` `9c980b96` (2026-12-01):** all 263 commands route to the
native binary; `git show origin/main:config/native-routes.txt | grep -c ' python$'`
prints 0. A `native` route does not mean the whole command is ported. Each
route is one of three kinds:

| Kind | What the binary does | Commands |
| --- | --- | --- |
| Wide native | serves the usual run byte for byte with Python; refuses (exit 64) only rare inputs | 250 of 263 (every route not listed below) |
| Hand-over | rebuilds the argv and `exec`s the checkout's Python, which does all the work | serve |
| Narrow native | serves only error lines, an empty data folder or one common case (`work.focus`, `day.send` and `day.pm-grade`: a home whose only career data is its task list; `start`: `--no-watch --no-web --no-refresh` in a home that holds only what `init` writes); every other run exits 64 and Python runs it (`start` hands over) | start, day.run (text in a plan home is served), work.collect (gh sources with run pages off are served), work.linkedin, work.project.import, work.project.absorb, day.send, day.pm-grade, work.focus, machine.new-user, day.start (`--update-only` and a `--fix` that changes nothing are served), checkup (serves `--offline` on a personal machine; every other checkup hands over to Python) |
| **Total** | | **263** (250 wide, 1 hand-over, 12 narrow) |

The hand-over and narrow rows are the work left (retirement plan step 1
below). The per-step notes that follow say which cases each one serves.

**Evidence, read 2026-12-01:**

- Issues 386, 387, 388, 389, 390 and 401 are closed
  (`gh issue view <n> --json state`).
- Every rust-28 port PR merged with `gate (ubuntu-24.04)`, `gate (macos-15)`
  and `public-readiness` passing: 432, 433, 434, 435, 447, 448 and 449
  (`gh pr checks <pr>`).
- Final hosted measurement: `migration-measure.yml` run 46692624727 on
  `main`, 24 of 24 steps `verify=pass decide=activate`
  (`scripts/migration-records.sh fetch 46692624727`). Summed warm-regime
  wall-time medians: Python 22,101.9 ms, Rust 10,343.4 ms, **−53.2%**. The
  per-step table with % change and totals is on the status page
  (artifact `FWMQQJYS8DNxUyUGGLJwRh`).

History: on `main` `7c093489` (2026-11-29) 227 of 252 commands were native,
and 25 stayed `python` under issues 386 to 390 (`rust-28a` to `rust-28e`).
The notes below record how each group moved.

**rust-28c, first slice (`crates/cbcli/src/steps/rust28c.rs`):** `work focus`,
`day pm-grade` and `day send` route `native`, but the native binary serves
them only for a data folder with no career data yet (no settings, tasks,
results, calendar, projects, feed or evidence). There the planner places
nothing and the ladder is the built-in `generic-swe` at `senior`, so every
output depends only on the clock. Any other home, a terminal stdout, a
`CAREERBREW_NOW` pin with an offset, `day send --yes` and `day send --text`
exit 64 and run in Python. The full planner, day log, focus and ladder grade
port is still open under `rust-28c`.

**rust-28c, planner (`crates/day/src/planner.rs`):** a native
port of `planner.py` (`rank` with the ladder bonus, `free_blocks`, `build`,
`plan_week`, `next_step`) and the task horizons of `focus.py`. `work focus`
now runs in Rust for a home whose only career data is `work/tasks.yaml`, at
any clock, with today's plan missing or kept: it writes the same plan file
and the same `day.plan` and `work.focus` rows. It refuses (exit 64) a task
value Python could read another way (a non-string id or title, a duplicate
id, a non-integer impact, a non-number urgency or estimate, a due that is not
`YYYY-MM-DD`, a `competencies` value that is not a list of strings), a kept
plan with a gate or goal block, and every other career file (settings,
calendar, metrics, projects, goals, feed, evidence, results), as before.

**rust-28c, day log (`crates/cbcli/src/steps/rust28c.rs`, #452):** `day
pm-grade` and `day send` (preview and `--via email`) now run in Rust for the
same home as `work focus`: one whose only career data is `work/tasks.yaml`.
The port builds the day log (`daylog.save`: nothing done today, the next
workday's plan from `plan_week`, blockers, risks and the focus advice), the
PM draft (`pm_report`: one `Other:` line with `next:` and `overdue:`, or
"Nothing recorded yet.") and its ladder grade. It writes the same log, plan
and shown-draft files and the same event rows. It still refuses (exit 64) a
task with links, a source or an impact record, an open task whose title is
not plain words (a digit, a colon or other mark, or a word a content check
reads, such as "estimate"), `day pm-grade --record` when a line shows a
competency, `day send --yes` (the Slack post) and `day send --text`.

**rust-28l, a home used day after day (#452):** the same three commands now
also run in Rust for a home that holds `settings.yaml`, tasks the CLI wrote
(a `source`, a `why`, `added_at`, `done_at`, `actual_h` and empty `links`),
other days' plan, log and shown-draft files, yesterday's plan and
`metrics.jsonl`. The planner reads `work_start`, `work_end` and `work_days`;
it puts yesterday's planned tasks first (`_carry`) and grows each estimate by
the `estimate_ratio` median (`calibration`: the task's source with 3 rows or
more, else everyone's). The day log marks an agent's task with "(added by
...)". `day send` reads `pm_send_via`, `pm_email` and `pm_report_title`. It
still refuses (exit 64) `pm_slack`, `timezone`, `project_priority`, another
`ladder` or `target_level`, an unknown setting, a plan row
with no task, and every home with results, a calendar, projects, the feed,
evidence or goals. Test: `crates/cbcli/tests/step_rust28l.rs`.

Since #1256 the library (`crates/day/src/planner.rs`) reads the saved plan
of the day before (`load_carry`) and the ratios (`load_ratios`), so the web
server can call them. A whole-number ratio is served: an `int` median is
written without a point, as Python writes it.

Prep gates (#1256): `day plan`, `day next` and `work focus` also read
`work/projects.yaml`. The open gates of events up to the next workday take
the first free minutes (`planner.load_gates`), and a project's own ratio
sets its tasks' estimates. The focus page, the day log and the PM commands
list stale sources as Python does. A URL source with no `reference` mark hands
over only while a plugin is installed, because the plugin's host list and
readers decide it (`stale_sources` in `rust28c_daylog.rs`). Test: `crates/cbcli/tests/step_rust28c_gates.rs`.

A `projects.yaml` that a person edited reads as Python reads it: a false
`archived_at` is not an archive, the start text of `event_on` is used only on
the event day, and a task that two projects link belongs to the first one in
the file. A field of another type is refused. A start such as `09:00:00`, which
Python cannot place on its day, makes `work focus` hand over.

Study blocks (#1256): the same three commands read `goals.yaml`. The blocks of
`goals::study_blocks` follow the prep gates, take the same free minutes, and
`day next` says "Study now" while a kept block is still open. An interview goal
that names a company is refused, because its loop lookup is not connected.
Test: `crates/cbcli/tests/step_rust28c_study.rs`.

Known difference: a goal `date` with no quotes in `goals.yaml` gives a plan in
Rust and an error in Python.

The guard also serves what the watcher, the web app and `day next` write
beside these files, since these commands never read it: `day/watch.json`,
`day/cursors.json`, `day/notifications.json`, `day/web.json`,
`day/web-token.json`, `day/suggestions.jsonl` and `changes/snapshot.json`.
It serves `day/inbox.json` when no item in it is dismissed: then every
signal weight is 1.0, so the open questions keep their stored order in the
day log's "Open questions for me" section. A dismissed item, or an open
proposal other than an agent task or a goal, still goes to Python. The test
builds its homes with real CLI runs on the day before (`work task` for owner
and agent tasks, `day accept`, `work done`, `work focus`, `day next`,
`day watch once`, `day pm-grade`) and compares the decrypted files, not only
their sizes. Open item for #452: a run whose stdout is a terminal (a person
typing `careerbrew work focus` in a shell) still runs in Python, because
Python then shows task titles (`may_show_business()`); only agent and piped
runs reach Rust.

**rust-29g, real-home inputs (#452):** `work focus`, `day pm-grade` and
`day send` now also run in Rust when the inbox holds decided items. The
port reads each item's `decided_at`, the `decided_group` of one Accept all
or Dismiss all, and `day/signal-resets.json`, and sorts the open questions
by `signals.weights`, as `inbox.open_items` does. It serves the `pm_slack`
and `timezone` settings (a zone name `chrono_tz` knows), and it skips
`telemetry.json`, `day/loops.json` and `work/feed/feed-cycle.json`, which
these commands never read. `day pm-grade --record` keeps the tagged lines
as evidence (`ladder_grade.record`, one `work.note` row each). `day send
--text` runs the content checks and the unlinked-reference refusal
(`crates/day/src/pm_checks.rs`) for printable ASCII text plus a few marks.
Still in Python: `day send --yes` (no native Slack client exists on main),
other text, results, a calendar, projects, the feed, evidence, goals,
`project_priority`, another ladder, tasks with links or impact records, a
terminal stdout, and `day run --json` (its start of day runs the shell and
MCP preflight). Test: `crates/cbcli/tests/step_rust29g.rs`.

**rust-28b3 (2026-12-01, #452).** `learn.replay.measure` now runs its real
cases in Rust: Python is no longer the orchestrator. The other four keep the
narrow forms above. Test: `replay_measure_runs_real_prs` (a fake git and a fake
test runner on `PATH`).

**rust-28e work group (#390):** `work.project.import`, `work.project.absorb` and
`work.linkedin` route `native` (`crates/cbcli/src/steps/rust28ework.rs`). The
binary serves the `ProjectError` lines import and absorb raise before any
project write. Since #452 it also runs `work project import <file.csv>`
(with or without `--dry-run`) for a plain CSV file outside the data root
whose rows all pass Python's checks: it adds
and updates the records (a new one gets a fresh `incarnation_id`), saves
`work/projects.yaml` in a plaintext or a sealed folder, and writes the same
lines and `work.project` row. Since the #452 follow-up it also reads quoted
CSV cells and CR or LF line ends as Python's `csv.reader` does, reads `.json`
files (a list of objects or `{"projects": [...]}` with string, null or
string-list cells), and prints every `ProjectError` line Python prints: the
numbered row and item problems with graph problems in sheet order, a JSON
file of the wrong shape, more than 2000 rows, and a file that is not UTF-8.
Non-ASCII CSV text, JSON numbers or booleans, JSON that `serde_json` rejects,
keys that meet after lowercasing, a value that would save a control
character, a data-root file and a Google Sheets read still exit 64, so Python runs
them.

**rust-28e absorb write (2026-12-01, #452,
`crates/cbcli/src/steps/rust28absorb.rs`):** `work project absorb` now runs
in Rust for an agent's run (stdout is no terminal and no plugin is
installed, so Python reads nothing) of a task id, a tracker key or a
`#channel`, named or matched: it links the task (`link_task`), or adds the
source when it is new and stamps it "ref only" (`add_source`, then `check`),
under the same `work/.projects.yaml.lock`, in a plaintext or a sealed
folder, with the same lines and `work.project` rows. The match, tie and
unknown-project lines take no lock, as in Python. `work linkedin --since`
with a value that is not a date prints Python's line (exit 2). Still Python
(exit 64): a link, a file or an `owner/repo` ref, a terminal run or an
installed plugin (Python then reads the source), saved sources that
`normalize_sources` would rewrite or that hold a link, and every other
`work linkedin` run (a model call). Both routes stay in the narrow row.
Parity cases: `crates/cbcli/tests/step_rust28absorb.rs`.

**rust-28n projects (2026-12-02, #452,
`crates/cbcli/src/steps/rust28absorb_link.rs`):** the agent's absorb run
now also takes a link, a local file or an `owner/repo` ref. Rust ports
`research.detect` and `_tokens`, `projects._source_ref` and `no_reader`
(Python's `urlsplit` rules for the host, GitHub item links cut to
`/pull/N`, `docs.google.com` and Slack archive ids, a sign-in link kept as a
reference), and runs beside saved links that `normalize_sources` would keep
as they are. `work project import` now takes non-ASCII CSV and JSON text
(Python's Unicode `strip()`, `\s` and `lower()`) and JSON integers,
booleans and nulls. Still Python (exit 64): an installed plugin, a terminal
run that reads a source (or a doc file with no project name), a bracketed
or `%` host, a `~user` path, a ref Python cannot tell (`ReadError`), saved
sources that `normalize_sources` would rewrite, a JSON float or object, a
non-ASCII ignored column name, a value PyYAML would escape, and a cased
letter at or above U+0530 whose lowercase form Rust may write another way.
Parity cases: `crates/cbcli/tests/step_rust28absorb.rs` and
`crates/cbcli/tests/step_rust28ework.rs`.

**rust-29n projects rest (2026-12-03, #452,
`crates/cbcli/src/steps/rust29n_import.rs`, `rust29n_absorb.rs`):**
`work project import` now also reads a file inside the data root (through
the vault store, sealed or not, with no newline change), any extension
(only `.json` reads as JSON), universal newlines outside the root, JSON
floats, big integers and objects (Python's `str()` and `repr()`, objects in
file order), keys that meet after lowercasing, any ignored column name,
values PyYAML escapes, and cased letters of the scripts whose case pairs
were set by Unicode 14.0 (`lower_same`). `work project absorb` strips the
ref as `research.detect` does and prints its `ReadError` line.
Import and absorb no longer refuse a home with redaction inputs (the
example `profile.yaml` that `careerbrew init` writes, a
`sensitive-terms.txt`, an installed plugin's terms): every printed line goes
through `privacy.redact` with the terms `machine_facts::sensitive_terms`
reads, as Python's `say` does. `machine_facts::sensitive_terms` drops repeats
and sorts longest first, as `sorted(set(terms), key=len, reverse=True)` does
(#700), so a short term never splits a longer one. `plugin add` sorts again
after it adds the new plugin's terms. Absorb with a plugin installed reads the
merged plugin policy; when it allows business reading, the run counts as a
terminal run. Only a terms source the port cannot read still refuses.
`machine new-user` with no email prints Python's `ValueError` line, after
the `--plugin` install. Still Python (exit 64): a Google Sheets link (no
HTTPS client in the native build), non-ASCII text inside a printed
`repr`, a lone surrogate; for absorb, bracketed or `%` hosts, `~user`
paths, saved sources `normalize_sources` would rewrite, and a terminal run
that reads a source; for `work linkedin`, `--pack`, a `--max` below 0 (the
shared argv parser refuses a negative value), odd zone, clock or event
version, and errors before the model step; for `machine new-user`, a git
URL, two or more plugins, `settings_defaults` past the ladder and level,
multi-key `connector_defaults`, unusual profile or connectors shapes, and
a folder in `out/reports`. Parity cases:
`crates/cbcli/tests/step_rust28ework.rs` and
`crates/cbcli/tests/step_rust28b_newuser.rs`.
The sealed import case checks the encryption marker and compares the
decrypted project records after masking each generated identity.

**rust-29n source add (2026-12-16, #452, `rust28absorb::source`, routed by
`crates/cbcli/src/steps/rust24.rs`):** `work project source <name> <kind>
<ref>` with a known kind now adds the source in Rust, in a plaintext or a
sealed folder. It saves the ref in its canonical form
(`projects._source_ref`: a tracker link becomes its key, a GitHub path its
`owner/repo`, `#C0123` the channel id `C0123`, a Google Docs link its id),
saves a `repo` link under `/pages/` as a `url`, and compares the next add
with the canonical ref. It prints Python's lines for a duplicate, an
unknown project, and an item link added as another kind ("source link has
kind url, not repo"), with the same stored record and `work.project` rows.
`projects::add_promise` saves a tracker link as its key and keeps it a
reference. An unknown kind keeps its native error line. Still Python
(exit 64): saved sources that `normalize_sources` would rewrite,
`--remove`, `--undo-remove`, a missing kind or ref, and text that is not
printable ASCII or has spaces around the ref. The
test_issue_309 cases now run natively or as Rust library tests: the source
add, the item-link refusal and the absorb channel id in
`crates/cbcli/tests/step_rust28absorb.rs`; the sync repair, the malformed
link and both promise cases in `crates/memory/tests/component.rs`. The
`[refresh]` case is native since #2129 (`crates/cbcli/tests/checkup_refresh.rs`),
but its assertions are not mapped yet, so `tests/unit/test_issue_309.py` stays.

`rust-28e` progress: `metrics.field` routes native (`crates/cbcli/src/steps/rust28e.rs`). A missing `field-salt` is written as Python writes it, after the last refusal (#1278). It refuses (exit 64) unreadable terms, a plugin lock, or an event-log row Python could read another way. `metrics.weekly` routes native since rust-28e3 (below).

**Output forms (#1279):** `jobs week`, `jobs plan` and `indie review` (with no
active bet) now end natively, through one run page writer
(`crates/cbcli/src/steps/run_page.rs`: the page, the content-free summary,
pruning and the `report.write` event, or the step lines with `run_pages` off).
`work project add` and `work project check` write natively, and `work proofs
view linkedin` counts its privacy findings natively. Python still runs `work
project add` with `--memory`, a prep kind or an inactive project, `work project
check` with a source alias, and `work promo` for a known ladder and level: its
summary can come from a model, and Rust has no model client for that.

**Project source reports (#1612, #303)**

`work project check --since` should report unread sources, references
and sources with reading off from one snapshot of the project file.
The `work.project` event counts changed sources. A report never stamps one.
A source reference with a line break goes to Python before any output or event.
Python can redact a sensitive term that spans both lines in a single message.

- **Hypothesis** — Rust can answer from the project record when a source is unread, marked as a reference, or unavailable because reading is off.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test step_rust24` on hosted native-cli. Compare synthetic reports with Python, including the work.project event and the saved files.
- **Success** — All compared cases agree on output, exit, files and events. Zero changed timestamps. Zero reader calls or writes before a handover.
- **Pivot** — Keep any case with a difference or an uncertain reader policy on the Python path. Keep its Python tests.
- **Anchor** — [Python source report](../src/careerbrew/work/research.py) at `cddd66370` (2026).

**rust-28e2 (`crates/cbcli/src/steps/rust28e2.rs`):** `day.sessions-page` (US-115) routes native, in all three forms: the host session list on stdin, `--save-url` and `--show-url`. It ports `daypage.parse` (every error message), `daypage.build` over `careerbrew_workday`'s session listing and open questions, `runs.day_sessions`, and the run page writer (`report.render`, the summary JSON, `latest.*`, pruning and the `report.write` event). The console script reads a piped stdin before it starts the binary and hands the same bytes to Python on a refusal (`NATIVE_STDIN` in `cli.py`). It refuses (exit 64) unreadable terms, a plugin lock, a host document Python's `json` could read another way (a surrogate escape, a duplicate key, a raw or odd control character, a malformed number), a non-ASCII unknown key, a session or question value of an unexpected type, and a non-boolean `run_pages`. Parity cases: `crates/cbcli/tests/step_rust28e2.rs`.

**rust-28e3 (`crates/cbcli/src/steps/rust28e3.rs`):** `metrics.weekly` routes native, with and without `--dry-run`, in a plaintext or a sealed data folder. It ports `metrics_share.collect` and `review.run`: the career-ops review metric (`score_separation` is null without career-ops data and delegates to Python when that data exists), tutor attempts, cards and card reviews (`careerbrew_tutor` readiness), applications, inbox, promotion and estimate metrics, evidence, tasks, day plans, suggestions, watcher CPU history and prep runs; the sealed `review.jsonl` row; the `review.run` and `metrics.weekly` events; the random machine id on a first run; and the written weekly file, collected twice as Python's `write()` does. A check pass reads every input before any write, so a refusal leaves nothing behind. It refuses (exit 64) an installed plugin, a corporate machine role, a strategy with dream or target companies (`interview.find_company`), `tutor/gap-items.yaml`, a stamp outside the plain ISO forms, a naive stamp Python compares with an aware clock, a bool or non-finite number, a missing key Python indexes, a YAML date in a task, a non-ASCII company name in `jobs/applications.jsonl` (rows join by `strategy.company_key`, issue 875), a `metrics-share.json` with no id, a non-bool `metrics_share` or `higher_is_better`, a sensitive term that matches the closing note, a clock in a daylight-saving gap, and an output folder in the data root or not a plain absolute path. Parity cases: `crates/cbcli/tests/step_rust28e3.rs` (sealed rows are compared after decryption). With it every `rust-28e` route is native.

**Stop by PID (known gap, #1796):** a server stop checks the process, then
signals its PID with `kill`. The system can give that PID to a new process
between the two, as in Python's `server._stop`. The gap stays open: Linux can
close it with a pidfd, macOS has no equivalent for a process that is not a
child (Kerrisk 2010, section 20.5).

**rust-28a (2026-11-30):** `open` and `notify.open` route native
(229 of 252). They serve the common case natively: the tracked web app already
runs and answers to the stored, unexpired token. Under `day/web.lock` the
binary pings it and hands the signed-in link to `BROWSER`, then the platform
opener. They refuse (exit 64) when no server answers (Python starts one),
for `open --report`, and for `notify open <id>` (it marks the notification
read first). Tests: `crates/cbcli/tests/step_rust28a.rs` starts the Python
server on a free port, uses a fake browser, and stops the server on drop.
`start` and `checkup` route native too (231 of 252), as a hand-over: the
binary reads the parsed arguments, rebuilds the argv, and `exec`s the
checkout's Python (`CAREERBREW_NATIVE_PYTHON`, else `.venv/bin/python` in
`CAREERBREW_NATIVE_REPO`) with `CAREERBREW_NATIVE=off`. The console script
runs these routes with shared streams (`console.NATIVE_HANDOFF`,
`CAREERBREW_NATIVE_HANDOFF=1`), so the watcher and the checkup steps print
live, and the exit code is Python's. Python still does the work: the bodies
of `start` and `checkup` are not ported yet. A missing Python refuses (exit
64) before any output. Tests: `step_rust28a.rs` compares `start` with its
three `--no-*` flags and `checkup --offline` with Python, and the refusal
with a missing Python.

**rust-28a4 (2026-12-01):** `open` and `notify.open` are wide now. When
the tracked web app does not answer (the usual run after a reboot or a
stopped server), the binary starts it as `server.start_background` does:
under `day/web.lock`, with the stored token, it runs the checkout's
`python -m careerbrew serve --port N` in a new session (stderr to
`logs/web.log`), writes `day/web.json` (`pid`, `port`) before the wait,
pings it for up to 20 s, then opens the link. The server stays Python
(`web_server` python); only the command is native. They still refuse
(exit 64) in rare cases, and Python runs them: an expired, unreadable or
per-run token, any program already listening on the port, a tracked pid
that listens but answers slowly, an unavailable launcher, `open --report`
and `notify open <id>`. If a newly launched child exits or fails to answer
in 20 seconds, Rust stops it and clears `day/web.json`. It prints the
redacted error, records one `cli.error` and exits 2 without starting a
second server (#743).
that listens but answers slowly, `web_server` native, no checkout Python,
a server that does not answer in 20 s (the child is stopped and
`day/web.json` cleared first), and `notify open <id>`. `open --report` is
native since 2026-12-22 (`crates/cbcli/tests/open_report.rs`).
Tests: `open_and_notify_open_start_the_web_app_when_it_is_not_running` in
`step_rust28a.rs` stops the server between runs and compares stdout, exit
code and the browser link with Python; with `CAREERBREW_NATIVE_PYTHON` set
to a missing path it checks the refusal leaves `day/web.json` unchanged.

**rust-28a checkup (2026-12-01, #452):** `checkup --offline` runs in Rust
(`crates/cbcli/src/steps/rust28a_checkup.rs`) instead of handing over. It
prints the same step lines, writes the same `checkup.json`, `checkup` and
`report.write` rows and run page (`runs._checks` is shared with `machine
ready`: `rust28c_ready::finish_checks`). It serves a personal role with no
redaction input (so no plugin), no `work/projects.yaml`, no `goals.yaml`, a
clean privacy scan of the checkout with no terms, and a ladder and level
`rust18::assessment` reads. The venv architecture row uses this binary's
CPU; a venv Python known to be built for another CPU hands over. Every other
checkup hands over to Python as before: a run without `--offline` (the
network evidence collect), a corporate role, a plugin or profile, a projects
file, a privacy finding or an unfinished scan (a staged visual snapshot), an
unknown ladder or level, a `checkup.json` that is not a map with a number or
null `coverage`, and a clock, zone or data
root Python could read another way. So checkup is narrow native: the plain
`careerbrew checkup` still runs in Python. Tests:
`crates/cbcli/tests/step_rust28a_checkup.rs` (no Python on the native side).

**rust-28o, online checkup and `machine new-user` (2026-12-02, #452).**
The plain `careerbrew checkup` now runs in Rust when there is no evidence
source to collect: `work/sources.yaml` and `work/connectors.yaml` list none
(no file, an empty file, or an empty list such as the `sources: []` that
`careerbrew init` writes), no work feed and no base evidence sources (plus
the offline conditions above). Plaintext and sealed homes both work, and
stored `work note` rows are read. The collect row reads
`evidence collect 0 new, 0 source error(s)`; the run makes `work/feed`,
takes the evidence lock and writes the `work.collect` row, as Python does.
A git or gh source, a connector, a feed, `sources: null` and an evidence id
stored twice (Python rewrites the file) still hand over. A home with a
`profile.yaml` or `sensitive-terms.txt` (every home `init` set up) still
hands over too: the checkup does not redact yet. `machine new-user` runs in Rust with one company plugin
(`crates/cbcli/src/steps/rust28b_newuser.rs`): the plugin is installed, or
`--plugin` names a local folder and none is installed. It sets the
corporate role, fills the placeholder name and employer, writes
`work/sources.yaml` from the git repos under `--repos` and the plugin's
connectors, then prints the readiness rows or writes the run page. A plugin
git URL, two plugins, no email, an odd manifest, connectors or profile
shape, and a folder in `out/reports` at the role change still run in
Python. Tests: `crates/cbcli/tests/step_rust28a_checkup.rs` and
`crates/cbcli/tests/step_rust28b_newuser.rs` (no Python on the native side).

**rust-29a, redaction and company plugins (2026-12-03, #452).** `checkup`
(online and `--offline`) and `work collect` now run in Rust in a home with
a `profile.yaml`, a `sensitive-terms.txt` or installed plugins. The shared
module `crates/setup/src/redaction.rs` reads `privacy.sensitive_terms()`,
the plugins' terms (`machine.plugin_terms()`), `plugins.verify()`, a
plugin's provided files and its business-read policy. Checkup scans the repo
with the plugin terms, flags a changed plugin, counts a plugin ladder, and
adds each plugin `checkup` step (skipped without `--allow-exec`). Rust runs
those steps last, as Python does. It decides every hand-over before the
first step starts; after that it never hands over, so no plugin command runs
twice. A step that prints text that is not UTF-8 ends the run as Python's
`UnicodeDecodeError` does (`error: ...`, one `cli.error` row, exit 2). A
page write that fails after a step ran ends with `error: ...` and exit 1
(Python prints a traceback there). `work collect` reads plugin
`evidence_sources` files after the user's sources, with the plugin's
origin, and follows the plugins' `agent_may_read_business` policy. Still in
Python: a plugin evidence source in the online checkup, a plugin step whose
command is not found, a plugin step to run when stdout is not UTF-8, plugin
resource folders, a sealed home with no key file, and the plugin wiring of
`day start` and `absorb`. Tests: `crates/cbcli/tests/step_rust29a.rs` (no
Python on the native side; sealed homes, a `.DS_Store` beside the plugin
ladders, the business policy merge, and a step that must run once).

**rust-28a3 (2026-12-01):** `serve` routes native as a hand-over too.
`server.start_background` records the pid of the `careerbrew serve` process
it starts and checks it against the port's listener. The first try (PR 433)
ran the binary as a child of the console script, so the listener was a
grandchild (console script, native binary, then Python), the tracked pid and
the listener differed, and US-37, US-71 and US-72 failed on hosted CI
("untracked server on the port"). Now the console script `exec`s the binary
in place for `serve` (`console.NATIVE_EXEC`), and the binary `exec`s Python in
turn, so one pid runs the whole chain and listens. There is no way back
after `exec`, so the console script hands over only `serve` and
`serve --port <digits>`; any other argv (`--port=N`, help, extra flags) runs
in Python. Tests: `serve_hands_over_in_place_and_keeps_the_pid` in
`step_rust28a.rs` (the binary's pid equals the pid the fake Python prints),
and `test_serve_execs_the_binary_in_place_so_the_started_pid_is_the_one_that_listens`
in `crates/cbcli/tests/console_routes.rs` (the console script's pid survives both
`exec`s). US-37, US-71 and US-72 run the real chain on hosted CI.

**rust-28i, serve GET views (2026-12-02, #452):** `serve` still hands over
to Python. The native web front (`crates/web`, opt-in with
`web_server native`) now answers three more GET routes without Python
(`crates/web/src/reads.rs`): `/api/actions` (the generated registry rows,
with the `X-Careerbrew-Cache: miss` header of a cached view), `/api/reports`
(every kept run page summary in `out/reports/`, newest first, at most 50) and
`/api/reports/<ref>` (one page by id, `latest` or run name, and its
summary; 404 with Python's text when there is none). An order-keeping JSON
reader writes the stored summaries back in their file order, with Python's
float `repr`. A shape it cannot read the Python way forwards to the Python
handler: a duplicate key, a lone surrogate, NaN, a non-finite number, a file
name that is not ASCII, an odd `seq` or `at`, two summaries with the same
sort key, a `%` in the ref, or a summary `id` with a `/`. Cases:
`tests/fixtures/web/rust25-cases.json` (`actions-catalog`, `reports-*`,
`report-page-*`), checked with no Python at all in
`test_read_only_views_answer_like_python_with_no_python_at_all`. Like
Python's `telemetry.note_view`, a native GET view also writes `web.view`
(story us-89) once per view per local day in one server, for the routes in
`server::VIEW_ROUTES` (`agents` too). Each `--all` case line now holds the
content-free event rows the case wrote (no `ts`, `v` or `ms`), and
`test_every_native_case_writes_the_events_python_writes` compares them with
the event log on. Still
answered by the Python handler, so `serve` cannot switch to the native front
yet: `/api/overview`, `/api/today`,
`/api/week`, `/api/daylog` and `/api/daylog/<day>`, `/api/inbox`,
`/api/jobs`, `/api/jobs/search`, `/api/interviews` and
`/api/interviews/<company>`, `/api/work`, `/api/standup`, `/api/priority`,
`/api/focus` and `/api/focus/<block>`, `/api/promises`, `/api/feed/asks`,
`/api/checklist`, `/api/review`, `/api/time-saved`, `/api/setup`,
`/api/cards`, `/api/library` and `/api/library/<page>`, `/api/teach`,
`/api/teach/improvements`, `/api/drill`, `/api/goals`, `/api/mistakes`,
`/api/exercises`, `/api/indie`, the stored-data shapes of `/api/agents`,
`/api/feed/health` and `/api/notifications` listed above, and every POST
route.

**rust-29i, job-hunt GET views (2026-12-03, #452):** `GET /api/jobs`,
`GET /api/interviews` and `GET /api/interviews/<company>` answer natively
(`crates/web/src/jobs_views.rs`). The jobs view ports `server.jobs`: the
saved strategy and the imported Notion board. It
sends `X-Careerbrew-Cache: miss` like Python's rebuilt cached view. The two
interview views port `server.interviews` and `server.interview_detail` over
the checkout's `knowledge/` (`interview.patterns`, `default_loop`,
`loop_for`, the cited sources by title, the prep score and the stale mark);
an empty company name is Python's 400. Each refuses (forwards to Python) an
installed plugin, a map with a key twice or a key that is not text, a field
of an unexpected type, a number past 64 bits, a time stamp, a company name
Python would fold another way, or an unreadable file. A sourced interview
loop lists uncovered rounds unless its research marks it complete. An unknown
company returns the default loop with a null `checked` field. Still in Python:
`GET /api/jobs/search` (`center.build` reads the job-search measure, the
job news page and the switch plan), and `POST /api/jobs/choose` and
`/api/jobs/unchoose` (both rebuild the strategy, whose readiness is FSRS
retrievability over the tutor cards and which adds tutor gap items). Cases:
`jobs-*` and `interview*` in `tests/fixtures/web/rust25-cases.json`, checked
with no Python at all in
`test_job_hunt_views_answer_like_python_with_no_python_at_all`.

**rust-29c, serve day views (2026-12-03, #452):** `crates/web/src/day_views.rs`
answers two more GET routes without Python. `/api/overview` reads the
machine role, the watcher state and today's result counts, and probes
`day/watch.lock` as `watch.running()` does (it creates the file).
`/api/daylog/<YYYY-MM-DD>` answers a kept log, 404 for a day with none and
400 for a day `date.fromisoformat` refuses. Each forwards a shape it does
not serve: a plugin lock (`plugins.lock.json`), an odd stored shape, a
result kind that is not text, other ISO day forms (`20261120`,
`2026-W47-5`) and a `%` in the path. Cases: `overview-*` and `daylog-day-*`
in `tests/fixtures/web/rust25-cases.json`, checked with no Python at all
and with the event log on in
`test_day_views_answer_and_lock_like_python_with_no_python_at_all`. Still
Python, because a real home needs more than this step ports:
`/api/today` (it writes the day plan and
logs `day.plan`), `/api/week` (the planner and its home guard),
`/api/daylog` (it rebuilds the day log), `/api/inbox` (signal weights from
decided items, proposal explanations, links and groups, and expired
items: a home with one dismissal or one open proposal needs them) and
every inbox decision (it writes the inbox and answers with the rebuilt day
log).

**rust-29d, Work and Dashboard views (2026-12-03, #452):** the native web
front answers four more GET routes without Python
(`crates/web/src/work_views.rs`): `/api/promises` (open promises, overdue
first, with the http(s) link rule), `/api/priority` (`project_priority.summary`:
open tasks, the projects that link them, task links and ticket keys, and
today's work rows with their evidence links, through the shared
`careerbrew_projects::project_priority` keys and matching; with
`X-Careerbrew-Cache: miss`), `/api/checklist` (every step, the goal file and
the user's sources and connectors lists included) and `/api/time-saved`
(`careerbrew_reports::time_saved::compute`, in Python's key order and float
`repr`). The shared ticket-key reader now also keeps a tracker-link key when
a pattern names a ticket project, as Python does. Each view forwards only
for rare shapes: a priority pattern with `[` or `**`, a non-ASCII priority
setting, a task link stored as text, an installed plugin (the checklist's
plugin sources), and a record shape Python would read another way. Cases:
`priority-*` (with `priority-active`, a home in use), `promises-*`,
`checklist-*` (with `checklist-connected` and `checklist-legacy-goal`) and
`time-saved-*` in `tests/fixtures/web/rust25-cases.json`, checked with no
Python at all in `test_work_views_answer_like_python_with_no_python_at_all`.
Still answered by the Python handler at that step (four focus blocks are native since #1256): `/api/focus` and every
`/api/focus/<block>`, `/api/setup` (the plugin list, merged policy and
connector status), `/api/work`, `/api/standup`, `/api/feed/asks`,
`/api/jobs`, `/api/jobs/search`, `/api/interviews` and
`/api/interviews/<company>`, `/api/review`, `/api/indie`, and every POST
route of this group.

**rust-29j, more Work and Dashboard routes (2026-12-03, #452):** the native
web front originally added two more GET routes and two POST route groups without
Python (`crates/web/src/work_rest.rs`): `/api/feed/asks` while the work feed
holds no events (with `X-Careerbrew-Cache: miss`, any `limit` query),
`/api/indie` while no bet is live and no goal file is set (empty totals, the
`indie.dashboard` row, and the months of income recorded),
`POST /api/promises/<name>/done|dropped` (`promises.close` under the
projects file lock, the `work.promise` row, then the Commitments view), and
`POST /api/notifications/<id>/<read|accept|dismiss|snooze>` (`notify.act`
under `day/notifications.lock`, the `notify.act` row, then the notifications
view) while that view is native. Anything else forwards: feed events, a live
bet, a goal file, a suggestion, a name with an escape, a snooze time that
falls in a clock change, and a record shape Python would read another way.
Cases: `feed-asks-*`, `indie-*`, `promises-close-*` and
`notifications-act-*` in `tests/fixtures/web/rust25-cases.json`, checked with
no Python at all in
`test_work_rest_answers_and_writes_like_python_with_no_python_at_all`. At that
point the Python handler still answered: `/api/work`, `/api/review`,
`/api/focus`, `/api/feed/asks` with feed events, and `/api/indie` with a
live bet or a goal.

**Indie income goal (#1831):** When no bet is live, Rust reads the saved
goal and groups recorded income by month. The dashboard shows percentages
for the last two complete months and the count of months with records.
It keeps the income amounts in local storage.

**Indie bets with missing checkouts (#1831):** The owner's Indie web view
reads saved bets, measurements, income, and session hours when every live
checkout is missing. It flags the missing folders and keeps the saved records
intact. A live checkout still uses the existing handover for repository facts.

**Standup view (#1280):** the native web front answers `GET /api/standup`
(`crates/web/src/standup_view.rs`). The settings, window and stored inputs
moved from the CLI binary to `crates/day/src/standup.rs`, so
`careerbrew work standup` and the route share them. `career::standup` now also
returns the rows and groups the page reads. `GET /api/feed/health` is native
with saved rows too: it computes the row review itself, so saved rows no
longer send that route to Python. Like Python, the standup answer shows your
own titles without `privacy.redact`, and it keeps Python's key order. A shape
Rust does not serve stays with Python, such as a clock change on the start
day: the route only reads.

**Teach view (#1280):** the native web front answers `GET /api/teach`
(`crates/web/src/teach_view.rs`) from the teacher component.
`interview.loop_for` moved from the CLI binary to
`crates/teacher/src/interview.rs`, so `careerbrew interview`, `prep check`
and the study focus share it. A home or a knowledge file Rust does not read
goes to Python: the route only reads. Cases: `teach-*` in
`tests/fixtures/web/rust25-cases.json`.
The answer keeps Python's bytes: a stored record keeps the key order of its
file, and a float keeps Python's text. A goal company that is blank or not
text goes to Python.

**Teach complete (#1280):** the front also answers `POST /api/teach/complete`.
It checks the files and the values a step needs before the first write, and
hands any other request to Python. After a write it never hands over: a
refused act is 400 and a failure is 500, with the status and `web.api` row
Python gives. Learner code runs in the checkout's
`.venv/bin/python` through the isolated runner. The Rust teacher now keeps the
lesson explanation and marks a new card's row, as Python does. No kind of step
calls `goals.replan`.

**rust-29e, tutor views (2026-12-03, #452):** the native web front now
answers seven tutor GET routes and one control itself
(`crates/web/src/tutor_views.rs`): `/api/mistakes`, `/api/goals`,
`/api/exercises`, `/api/library`, `/api/library/<page>`, `/api/cards` (the
queue of 30 and the stats, over the owner's decks and the public deck in
`knowledge/cards/`) and `/api/teach/improvements`, and
`POST /api/explanations/<id>/flag`. Output keeps Python's key order and
float `repr`. The parsed public deck and exercise catalog stay in a
process-scope cache keyed by path, size and modification time. A shape it
cannot read the Python way forwards to the Python handler: a map with a key
twice or a key that is not text, a YAML date, a field of another type, a
stamp that is not `YYYY-MM-DDTHH:MM:SS[.ffffff]+HH:MM`, an FSRS state the
`careerbrew_tutor` parser refuses, a hidden or non-file `*.yaml` entry, a
Notion page file that is not a plain relative name, and an interview goal
that names a company (its focus reads the company's loop). Still answered
by the Python handler: `GET /api/teach` (the step timer and the next-step
seams),
by the Python handler: `GET /api/drill` (FSRS mastery of every drill item),
`POST /api/teach/complete` (runs learner code) and `POST /api/goals` (it
re-plans the day; ported since, see "Goal saves" below).
`POST /api/cards/<id>/review` was on this list; #1073
ported it (see "Web card review" under rust-25). Cases: `mistakes-*`, `goals-*`, `exercises-catalog`,
`library-*`, `teach-improvements-*`, `cards-*` and `explanations-flag-*` in
`tests/fixtures/web/rust25-cases.json`, checked with no Python at all in
`test_tutor_views_answer_like_python_with_no_python_at_all`, with their
`web.view` and `web.act` rows. `forward-goals` now holds an interview goal
with a company, so it still reaches the Python handler.

**Goal saves (#1280):** the native front answers `POST /api/goals`
(`crates/web/src/goals_act.rs`) for a body that holds one of `long_term`,
`upcoming` or `queue`. It computes the new goals and the day plan before the
first write, then writes `goals.yaml` with PyYAML's emitter and the day plan
only when its work changes. The plan uses the Rust planner and study blocks
(open tasks, metrics, yesterday's plan and work hours). These forward to the
Python handler and write nothing: a change Python refuses, an interview goal
that names a company, and a home with a plugin, projects, a calendar, an
Outlook source or a planner setting the port does not read. A plugin does not
change `long_term`, so that body is served there too. Cases:
`crates/cbcli/tests/step_web_goals.rs` (recorded Python answers, files and
events). `GET /api/ping` reports the warm state of the Rust warmer (#1470).
`GET /api/jobs/search` stayed in Python at that step (native for some homes
since #1356).

**Drill routes (#1280):** the native front answers `GET /api/drill` and
`POST /api/drill/voice` (`crates/web/src/drill_views.rs`) with the tutor
engine and voice grader that the CLI uses. A confirmed attempt is recorded
once: after the first write or speech-to-text run the request never goes to
Python. The body is Python's, byte for byte. Python does not redact these
routes, so the native front does not either. A drill item that holds a
nested map goes to Python, which keeps its key order. Cases: `drill-*` in
`tests/fixtures/web/rust25-cases.json`, checked with no Python at all.

**rust-28c, policy half (issue #388):** `connect` and `plugin.new` route
`native` (`crates/cbcli/src/steps/rust28c_policy.rs`, cases in
`crates/cbcli/tests/step_rust28c_policy.rs`). `connect` runs the shared
`careerbrew_setup::plugins::effective_policy` first, then serves the pipe
cases with no plugin (token guide plus a missing field, exit 2, or the pipe
refusal, exit 3). Since #452 `connect` also serves its usual scripted run,
`--ref env:NAME` with the variable set: the who-am-I check (jira site and
API gateway, github, outlook `--paste`, pagerduty, and the kinds with no
check endpoint) over the recorded fixtures in `CAREERBREW_HTTP_FIXTURES`,
or none with `--no-verify`, then the saved `work/connectors.yaml` entry.
A run with no fixtures folder (a real network call), a `keychain:` or `op:`
reference, an unset variable or a `secret_backends` policy exits 64. `plugin.new` serves its two argument errors (no plugin
name; unknown tools with a new `--dir` outside the data root), each with its
`cli.error` row. Both exit 64 for the outlook device sign-in, a
terminal, a GitHub `--api` host and an installed plugin.

**rust-28c, `plugin.new` create (issue #452):** a run that creates the
plugin is served by `crates/cbcli/src/steps/rust28c_plugin.rs` (cases in
`crates/cbcli/tests/step_rust28c_policy.rs`). It ports `wizard.scaffold`
(ladder, terms file, manifest with its policy, `git init`), `plugins.add` of
that folder (the copy under `plugins/`, the ladder default in
`settings.yaml`, the lock entry, the `plugin.add` row), the user connectors,
the token commands with no prompt, and the run page or the step lines. Every
printed line and summary field uses the combined terms in plaintext and
sealed homes. See #1517 for installations that can coexist. It exits 64
for a terminal without `--no-prompt`, non-ASCII values, a relative or
existing plugin folder, a name collision, an existing connectors file or
agent fragment, and settings it cannot read as Python does.

**rust-28c, `machine.ready` (issue #388):** routes `native`
(`crates/cbcli/src/steps/rust28c_ready.rs`, cases in
`crates/cbcli/tests/step_rust28c_ready.rs`). The last row's repo scan uses the
leak scan engine of `cargo xtask leak-check`, which moved to
`crates/setup/src/leak_check.rs` so both share it. It prints the same rows,
writes the same run page, summary and `report.write` row (or prints the step
lines with `run_pages` off), and exits 1 when a check fails. Earlier run pages
set the write number (`seq`) and the id suffix of a page in the same second,
and pages of this run past the newest twenty are pruned, as `report.write`
does (wide since 2026-12-01). Since 2026-12-02 (issue #452) it also serves a
data folder with a profile, a terms file or installed company plugins: the
facts module `crates/cbcli/src/steps/machine_facts.rs` reads the profile, the
plugins and their lock hashes, the base, plugin and user ladders
(`promo.ladders`), the per-person evidence check, the plugins' terms (also
the scan's terms) and `privacy.sensitive_terms`, which redacts every printed
line and summary field. It exits 64 for an earlier summary the native reader
cannot match, a `scan-incomplete` scan (a staged visual snapshot), a symlink
in a job-hunt folder, a clock or zone the crates could read differently, a
non-text or non-ASCII ladder, level or `target_level`, a plugin `provides`
pattern other than a plain path or one `*` in its last part (or a match that
is a folder, a symlink or a hidden name), a ladder holding a float, and a
profile that is not a map.

**rust-28c, `plugin.add` of a full plugin folder (issue #452):** when the
narrow `rust07` handler refuses, `crates/cbcli/src/steps/plugin_install.rs`
serves `plugin add <folder>` (cases in
`crates/cbcli/tests/step_plugin_install.rs`). It ports `plugins.add` for a
local folder with no plugin installed yet: the copy to `plugins/<name>`
without `.git` (mode 700), the `settings_defaults` for `ladder` and
`target_level`, the lock entry, the `plugin.add` row, and the printed line
redacted with the terms Python reads after the install. It works in a
plaintext or sealed data folder and with a profile. `machine new-user` reuses
its `prepare` and `apply`. It exits 64 for a git URL (Python clones it), an
installed plugin or a lock that is not empty, a folder with a symlink or
special file, a manifest that extends another plugin or provides commands,
an existing `plugins/<name>`, staging folder or agent fragment, and settings
that would not dump to plain ASCII.

**rust-28b wave 1 (2026-11-30).** Step module `rust28b` serves only the error
lines Python prints before any git, refresh or plugin work:
`day.start --fix --update-only` and `machine.new-user` with no `--plugin` and
no `plugins.lock.json`. Every other form refuses (exit 64) and Python runs
it. The other five stay `python`, each for its own reason:

| Command | Why it stays Python |
| --- | --- |
| learn.replay.measure | its first line is `git log`; a non-repo prints git's own error text, which differs by git version |
| peer.status | counts peer commits with `git log` in the careerbrew checkout itself |
| day.run | builds the whole work-day plan (checkout lookups, step sources); no native plan builder yet |
| indie.run | scans repo folders and git state, then writes a run page |
| work.collect | runs git, gh and connector sources, then writes a run page |

A shared native git adapter with a fake-git fixture is still the way to serve
these; it needs the parity harness to accept a per-test `PATH`.

**rust-28b, `day.start --update-only` (2026-12-01, #452).** The update
every active `/work` turn runs now runs in Rust
(`crates/cbcli/src/steps/rust28b_start.rs`, cases in
`crates/cbcli/tests/step_rust28b.rs` with a fake `git`, `uv` and `bash`
first on `PATH`). It fast-forwards careerbrew's own checkout with the same
git calls, time limits and statuses as `start.refresh_one`, lists the
changed `.md` files, runs the same repairs (`uv sync`, the launcher
installer and its check, `plugin refresh`, and `agentbrew sync` when a
primary agent folder shows), and prints the same JSON or text and exit
code. It exits 64 for an installed plugin, a `work_steps` setting, a
`work_checkouts` path other than `careerbrew` (another checkout needs
labels), an agentbrew state file it could read otherwise, and text output
with a redaction input. `day.start` stays in the narrow row: the plain day
start (the plan, the shell preflight, the sign-in probe and the morning
handoff) and `--fix` still run in Python.

**Refresh with local edits (#303, #225).**

- **Hypothesis** — A real local upstream can exercise the native refresh command without changing the developer's checkout.
- **Measurement** — Run `cargo test --locked -p careerbrew-cli --test refresh_checkouts` on hosted Linux. Compare the report with the commit IDs, index and file contents.
- **Success** — Match all six Git states, including the four-commit overlap and the two-commit clean advance with edits. Mark the latter as updated. Keep all five skill and eval assertions. Retire one Python suite.
- **Pivot** — Keep the suite if any edit moves, a count differs, a command forwards or a skill assertion fails.
- **Anchor** — [Git 2.43 fast-forward behavior](https://git-scm.com/docs/git-merge/2.43.0) (2023).

The command runs in a temporary clone with a local upstream.
Git may access only that clone and its command directory. The installer
and dependency commands are stubs. The test reads the index directly
to check that a staged edit remains staged after a fast-forward.

**`day.start --update-only` refresh stamp (2026-12-13, #477).** A successful
refresh writes the encrypted `work/update-success.json` (Unix seconds from the shared calendar clock,
checkout heads, and agent client roots) under an exclusive lock on the data
root. Both Python and `rust28b_start.rs` skip fetches and repairs when the
stamp is under 30 minutes old and every checkout is still clean and at the
recorded head (`--force` refreshes anyway; `--force` without `--update-only`
is refused with exit 2). The launcher routes every `--update-only` and
`--force` call to Python so all callers share one stamp owner. Adding
`--force` to `day.start` makes `actions-reference-refresh-v21.json` and
`http-reference-refresh-v21.json` the successor to merge-train-v20 (276 actions).

**rust-28b, `day.start --fix` (2026-12-02, #452).** The GitHub connector
repair now runs in Rust when it changes nothing
(`crates/cbcli/src/steps/rust28b_fix.rs`, cases in
`crates/cbcli/tests/step_rust28b.rs`): the missing `--yes` refusal, a
missing or malformed Claude config (`CAREERBREW_CLAUDE_CONFIG`), every
refusal of the strict server reader, and a config with no GitHub connector,
in text or `--json`, with the same lock file next to the config. It exits
64 when a GitHub-like server meets an empty launchd `GITHUB_TOKEN` (the
repair writes a header helper that names Python's interpreter), for a TOML
or `~user` path, a JSON file only Python reads (NaN), two entries refused
with different messages, and text output with a redaction input.
`day.start` stays narrow: the plain day start (the plan, PM promise
reconcile, checkout refresh, shell, MCP, workflow and cron preflight, the
sign-in probe and question store, the morning handoff recheck and the
sealed status record) and the `--update-only` homes with a plugin, a
`work_steps` setting or another checkout still run in Python.

**rust-28k, the plain `day.start` (2026-12-02, #452).** The plain day
start, in text or `--json`, now runs in Rust for a plain or sealed plan home
(`crates/cbcli/src/steps/rust28b_day.rs`, cases in
`crates/cbcli/tests/step_rust28b.rs`): the plan read, the own checkout's
fast-forward, the shell rows, the MCP rows on macOS (the Claude and Codex
configs, the launchd probes, the GitHub credential check; Codex TOML in a
plain subset), the workflow rows with agentbrew's commands report for a
primary agent folder, the cron row, the sign-in status with no probe, the
morning recheck of the last handoff, the saved start record, the signin
question close and the `workday.start` row. Projects with no PM promise, the
machine record and a same-day rerun are served too. It exits 64 for sent PM
text or a PM-update promise, a plugin, another checkout, a sign-in probe or
a failed sign-in, a handoff recheck that is a sign-in probe, a review link or
a plugin command, TOML beyond the subset, and an MCP URL with brackets, `@`
or an odd port.

**rust-29h, the rest of the plain `day.start` (2026-12-03, #452).** The
native day start (`steps/rust28b_day.rs` with `steps/rust28b_day_rest.rs`,
cases in `crates/cbcli/tests/step_rust29h.rs`) now also runs the
`work_signin_probe` as `gate.run_verify` does and saves or closes its
`signin` question, rechecks a handoff item of every kind (a sign-in probe, a
review link with no GitHub connector, a plugin's command), reads every
checkout the day names (`work_checkouts`, a step's `checkout:` uses and its
source) with duplicate remotes and the labels a non-terminal reader sees,
and reads MCP URLs with brackets, user info or a port through a port of
Python's `urlsplit` and the Codex config through the `toml` crate (a launchd
value or URL Python rejects gives the same unreadable-config row). It still
exits 64 for sent PM text or a PM-update promise (`pm_promises.reconcile`),
a plugin's step, a probe or recheck command with a non-ASCII or control
character, a checkout path pathlib would rewrite (relative, `~user`, `//`,
`.` parts), TOML where 1.0 and 1.1 differ or with a date, a bracketed host
with a `%` zone or an IPv4 part, and an agentbrew registry the YAML reader
cannot parse.

**rust-29o, the whole `day.run` (2026-12-03, #452).** `day run` and
`day run --json` now run natively in the day start home
(`steps/rust29o_day_run.rs`, a child of the native day start so it shares
its preflight rows and checkout reader; cases in
`crates/cbcli/tests/step_rust29o.rs`) when business text is hidden, and on
the owner's terminal (see "Day run and the PM grade on a terminal"). The
JSON keeps Python's key order: `start_of_day` (the saved start record, or a
live preflight before the first start), the steps with their public fields,
stages, rows, question records, handled items, wrap-up, PM promises, the
`/work` mode (machine role and `CAREERBREW_WORK_ARGS`, including the
asked-only, personal-only `plan` track added in #552; cases
`rust29o-arg-plan` and `rust29o-arg-plan-refused`), the session
contract and the dashboard, then the checkout labels. It still exits 64 for
a plugin grant off a terminal, a plugin's step, a machine record that is
not a mapping, sent PM text or a PM-update promise, any other file the plan
home does not hold (goals, sessions), and the forms the day start refuses.

**Day run arguments and session instructions (#452, 2026-12-17).**

- **Hypothesis.** Native dispatch can handle Unicode and multiline `/work`
  arguments while preserving track selection and session instructions.
- **Measurement.** Run `heavy-run cargo test -p careerbrew-cli --test step_rust29o`
  and `git ls-files '*.py' | wc -l`. Compare text, JSON, exit status, files
  and events with Python in synthetic homes.
- **Success.** Zero differences and three fewer Python tests (499 to 496
  tracked Python files at the starting revision).
- **Pivot.** Keep the fallback or the original test for any case with one
  or more differences.
- **Anchor.** [Python 3.12 string methods (2023)](https://docs.python.org/3.12/library/stdtypes.html#str.split)
  and the route contract in #452 (2026).

The native reader accepts UTF-8 topics and multiline plans. It uses Python's
whitespace rules to find the first word and keeps the original trimmed
argument. Invalid UTF-8 still falls back. In `step_rust29o.rs`,
`day_run_session_instructions` and `project_session_evals_cover_each_instruction`
replace the Python checks for #333, #395 and #437. The Python plan builder
still serves fallback cases and supplies the comparison output.

**rust-28h prep, a callable day log (2026-12-02, #452).** The native start
needs `daylog.save()` from another handler. `steps/rust28c.rs` now exposes
it as `prepare_save(ctx, extra)` (every check and the whole log before any
write) and `SavedLog::write` (the focus plan write, the `day.plan` rows, the
log file and the `day.log` row), plus the facts `runs.start` reads (next
workday, planned, due soon, overdue tasks). `day send`, `day pm-grade` and
`work focus` call the same code, so their parity cases are the control.

**rust-28h, the bare start (2026-12-02, #452).** `careerbrew start
--no-watch --no-web --no-refresh` runs in Rust (`steps/rust28a_start.rs`,
cases in `crates/cbcli/tests/step_rust28h.rs`) for a home that holds only
what `init` writes (each file still its example's text), today's log and
plan, a plain task list, the event log and earlier run pages. It runs
`init` when `profile.yaml` is missing, saves the day log
(`rust28c::prepare_save`), and writes the `runs.start` page and its two
lines. Every other start (a watcher, the web app, a refresh, a terminal
stdout, any other file) still hands over to Python, so `start` moved from
the hand-over row to the narrow row.
Later steps serve the watcher, the web app, the refresh and the terminal
(#1421): a terminal start prints the sign-in link first. It asks the one-time
telemetry question itself, and since #1835 a saved yes stays native too.

**rust-28j, the start with the watcher and the web app (2026-12-02,
#452).** `careerbrew start --no-refresh` now also starts the watcher and the
web app in Rust (`steps/rust28a_start.rs`, cases in
`crates/cbcli/tests/step_rust28j.rs`), in the same homes as rust-28h plus
the watcher and web app state files, and a `settings.yaml` that sets only
`serve_port`, `start_watch` or `start_web` beyond its example. It ports
`watch.start()` (a watcher that holds `day/watch.lock` gets `state: on` and
a SIGUSR1; otherwise `state: on`, the checkout's `python -m
careerbrew.day.watch` in a new session with its output in
`logs/watcher.log`, up to 5 s for its lock, then its pid) and
`server.start_background()` (the first token and its `web.token` row, then
`rust28a::running_url`: reuse a tracked server that answers, or start the
checkout's server), and adds their steps to the run page. The watcher loop
and the server stay Python children by design, so a start that must launch
one needs the checkout's Python; the usual second run (a running watcher, a
tracked server that answers) needs none. Python still runs: the refresh
(`watch.run_cycle`: the feed, evidence, memory, calendar, mail and changes
sources, then the inbox, the log, PM learning and notifications), so a plain
`careerbrew` with no flags still hands over; an adopted token; and no checkout
Python for a child. A server it started that exits or does not answer in 20 s prints
Python's `error: the web app did not start ...` line (exit 2, a `cli.error`
row); every other refusal is checked before the first write, and a write
that fails after it ends the run (exit 1, a `cli.error` row) instead of
handing a half-changed home to Python. Scope: this covers only
`--no-refresh` in a home that holds what `init` writes. The usual run a
person types (`careerbrew` with no flags, a terminal stdout, a home with
goals, projects, a feed or evidence) still runs in Python, so `start` is
not delivered yet: the next step is to port `watch.run_cycle` and the
terminal lines (`say`, the inbox, stale sources, the telemetry question).

A start also serves a home whose owner changed `profile.yaml`. The profile
only adds redaction terms. When a term would change a text of the start,
Python runs it (cases in `crates/cbcli/tests/start_profile.rs`).

**rust-29f, the start's refresh (2026-12-03, #452).** A plain
`careerbrew start` (with or without `--no-watch` and `--no-web`) now runs
its refresh in Rust (`steps/rust29f_refresh.rs`, cases in
`crates/cbcli/tests/step_rust29f.rs`), in the homes rust-28j serves. In
such a home every source has nothing to read: each source that runs takes
its locks and emits its row, `changes` records its baseline, and
`day/cursors.json` is checkpointed after each one; the wall-clock throttle
(`MIN_GAP_S`) and a stored pause are read as Python reads them. A successful
mail check stores its start time in `mail.last_good`. When
today's log is missing, the rebuild runs: `work.project`, the inbox merge
with the goal proposal for the top promotion gap, the day log, the
sent-update locks, and the inbox notice (`last_inbox`, and the `osascript`
pop-up unless `CAREERBREW_NOTIFY=off`). Then `notify.check` (off by
default), `day.cycle` with this process's CPU time and peak RSS, and the
cycle stats in `day/watch.json`. The page adds the refresh step and lists
an open goal proposal; `--no-refresh` now counts a stored one too. The
inbox merge runs again under `day/inbox.lock` on the items stored then, as
`inbox._merge` does, so a watcher that rebuilds at the same time loses
nothing; the CPU history is appended inside the locked state update. The
parity cases mask only the wall-clock and usage values (a masked number
keeps its integer or float form), and cover a start after the gap with
aged cursors and an inbox notice through a fake `osascript`. The fake saves
its arguments in the test home so the data scan sees only app files. This serves
only fresh homes, so `start` is still not delivered: the usual run of a
real home still runs in Python. Python still runs: a terminal stdout (the
step lines, the inbox list, stale sources, the telemetry question); the
watcher loop child; and every used home: a task list (its competency
questions and agent-task proposals), a feed, evidence, projects (the
research refresh and source proposals), goals, plugins or connectors, a
stored open question or a proposal of another kind, a sent update, a
changed snapshot (the pivot), and a cursor in another form.
The parity cases run the native side with a Python that runs only the
watcher and server children, so a hand-over of the start fails them.

**rust-28b wave 2 (2026-12-01, #387).** All five now route `native` (262 of
263 with main), in step module `rust28b2` (`crates/cbcli/src/steps/rust28b2.rs`). The
parity harness gained a fake-tools option: `fake_tools(&mut home, &[("git",
"<sh body>")])` in `crates/cbcli/tests/common/mod.rs` writes stub scripts to a
scratch folder and puts it first on `PATH` for the Python, console and native
runs, and `with_env` adds one variable to all three. Each command serves a
narrow case and refuses (exit 64) every other:

| Command | Served natively | Refused (Python runs it) |
| --- | --- | --- |
| learn.replay.measure | every real run since rust-28b3: `git log`, `git show` per squash-merged PR, the shared clone in a temp folder, both test runs (`--python`, else the checkout's `.venv/bin/python`, as `sys.executable`), text or `--json`, and the `learn.replay` row | a git failure, a missing or `~` repo, no interpreter, test output that is not UTF-8 (each before any event) |
| peer.status | the usual run (wide since 2026-12-01): the lessons of `CAREERBREW_PEER_ROOT` or of the checkout, a known, unknown or missing marker (the 30-day window), an open trial, the work-day history and each live indie bet's `git log` | a lessons file that is not plain ASCII, a record with a missing key or an odd type, a logged day not `YYYY-MM-DD`, a commit stamp that is not strict ISO |
| day.run | the `work_steps` setting is set and neither empty nor a list: the `StepError` line, exit 2; since rust-28 (2026-12-02) the usual text run in a plain-text plan home (careerbrew's step and `work_steps` with no plugin, as `day check` reads it in `steps/rust15.rs`): the title and counts, the `about` warnings, each step's status, stage, origin, `[not installed here]`, overdue flag and source commit, the stage, question and handled counts | `--json` (its `start_of_day` runs the shell and MCP preflight); a plugin, a machine record or any other file the plan reads; business text that may show; a `machine.yaml` role other than `personal` (these lines name a personal machine) |
| indie.run | the usual run (wide since 2026-12-01, `steps/rust28b2_indie.rs`): the scan of `indie_roots` (two levels, `git remote get-url origin`), every bet state, logged days and the UCB score, readings and the pivot hold, each bet's `git log` and `TASKS.md`, the goal, the run page or the text lines with `run_pages` off; and a word for `work_session_cap` with no records: `ValueError`, exit 2 | a corporate machine role (Python's `machine.guard` refuses, #849); `--json`; a scan that would add a bet or move a bet's path (it writes `bets.yaml`); `indie_session_model` or `indie_session_effort` set; a setting, bet or record of an odd type; a root, folder or bet path that is not plain ASCII and absolute; a `TASKS.md` that is not UTF-8 or holds a rare line break; a commit stamp that is not strict ISO |
| work.collect | no plugin, connectors or evidence file, and the first source in `work/sources.yaml` has no `kind`: `KeyError`, exit 2 | every source run, evidence write and run page |

Tests: `crates/cbcli/tests/step_rust28b2.rs`.

**work.collect since rust-28 (#452, `steps/rust28b2_collect.rs`).** The
native side runs the usual `work collect` itself: every `kind: gh` source
(`author`, `limit`, `host` as `GH_HOST`), every `kind: git` source
(`rev-parse`, the log with `--numstat`, the `authors` filter, and the
`store.cached` entry, written on a miss and read on a hit), other kinds
that Python skips, new and replaced rows through the vault store's
`upsert_jsonl` in a plain-text or sealed home, a failing or missing tool as
a source error (the `work.collect.error` row, exit 1), and the run page
(or, with `run_pages` off, the evidence and source error lines). Every
printed line, source error and summary field is redacted with the terms of
`sensitive-terms.txt` and `profile.yaml`, as Python's are (#505). On a
terminal with `project_memory_sync` on, it builds the project memory plan
and writes its notes through `careerbrew_memory::memory_sync::sync_out`,
with the `work.memory.out` and `work.memory.forget` rows and the "Updated
project memory files" page item (rust-28p). It also runs `command` sources
with no plugin (Python's error line), the sources in
`work/connectors.yaml` that are `gh`, `git` or `command`, the work feed's
evidence rows (`feed.evidence_items`), `\r\n` tool output, Python's
`KeyError` and `ValueError` texts for a missing `gh` field or a short log
header, a `gh` killed by a signal, and stored rows with one id twice.
Python still runs: a connector source (Jira, Slack, Google Docs, Zoom and
the rest need an HTTPS client and the secret readers), a plugin (its
sources, policy and `command` runs), a `~user/` or `..` notes path, a
notes file with an owner edit careerbrew has not read yet (its parse
rewrites `work/projects.yaml`, and the native YAML writer sorts keys and
indents lists unlike `yaml.safe_dump`), a non-UTF-8 or non-JSON tool answer, and a stored row this port does not
write back the same way (a float that would be written, a number in a
version field, a raw line-end character).

**work.collect connector sources since rust-29b (#452,
`steps/rust29b_connectors.rs`).** The native side now also runs the
connector sources of `work/connectors.yaml` and `work/sources.yaml`
(`github`, `jira`, `slack`, `gdocs`, `zoom`, `outlook` with a stored token,
and `pagerduty`) as `connectors.run` does, with the `connector.run`,
`secret.missing` and `work.collect.error` rows in Python's order. Secrets
come from `env:` variables, the Keychain (`security`) and 1Password
(`op`); a reference that does not resolve, a literal token, a missing
field, a missing recorded answer and an HTTP error are the source errors
Python records. HTTP answers come from the recorded fixtures that
`CAREERBREW_HTTP_FIXTURES` names, else from one HTTPS GET through
`careerbrew_sources::net` (`ureq` with rustls, no redirects). Python still
runs: an `outlook` device sign-in (it refreshes and stores a token), Slack
or PagerDuty with `work/feed-rules.yaml` or a marked feed row (the port
knows only the built-in feed rules), a `work/team.yaml` that `team.load`
cannot read (a readable roster only turns `noise` into `fyi`, which
neither recognition nor evidence reads, so it stays native), a proxy in
the environment or, on macOS, an HTTP or HTTPS proxy turned on in the
system settings (`scutil --proxy`; urllib reads them through `_scproxy`), a
redirect, a transport or TLS error, a non-JSON answer, a field of a type
Python would print or compare another way, and a stamp outside the plain
ISO forms. Only a run with a connector reads `CAREERBREW_HTTP_FIXTURES`.
Tests: `crates/cbcli/tests/step_rust29b.rs`, recorded answers and a local
HTTP server on 127.0.0.1 for the real client (200, 401, 404, PagerDuty's
`Accept` header, and the redirect, proxy and non-JSON refusals).

**work.linkedin since rust-28 (#452, `steps/rust28m_linkedin.rs`).** The
native side runs the usual `work linkedin` itself: the block from
`careerbrew_career::linkedin::compose` (the model step is
`careerbrew_voice::models::complete` on the business routes, so it logs
`llm.call` or `llm.unavailable` and keeps the fallback intro when no model
answers; a fake local model in the tests pins both the `llm.call` and the
`llm.unavailable` paths, #505), `out/linkedin.md`, the metric row, the `work.linkedin` event,
`--role`, `--max`, `--since` and `--show`, a sealed home, and the leak check
error (exit 2). Every printed line is redacted with the same terms, so a
terms list or a profile is served too. Python handles `--pack`, a negative
`--max` and errors before the model step. A plugin needs Python when it
hides metrics, grants agent access to business data or permits a remote
business route with the model on.

**Redaction in `rust04`, `06`, `07`, `09`, `14`, `15`, `16` (#1238).** A
`profile.yaml` or a `sensitive-terms.txt` no longer makes these commands
exit 64. This replaces the "redaction input" refusals named above for them.
Each reads the terms before any write and redacts the `say` lines as Python
does: `draft route` and `draft judge` (not `draft route --json`, a plain
`print`), `privacy scan --file` (also its term findings, one line per match),
`approvals request` with a blank title, `data edit`, `secret set`,
`sync export` and `import`, `backup create` and `restore`, `init`,
`machine set personal`, the empty `plugin refresh` and
`machine split-plugin-evidence`, the `work` task, priority, impact, feed pull
and review-ask commands, `day render` (with `run_pages` off) and `day end`
on an ended day. Python handles ambiguous terms and `privacy scan --show`
with a term match (it writes the matched text to `/dev/tty`). The plugin
guards below depend on each command. Replay measurement can use plugin
terms, and the evidence split can count local files without a reinstall
when no plugin supplies evidence (#1518).

**Bad and unknown input shapes (#1278).** Six commands no longer exit 64 on
a sample input. Each answer matches the recorded Python one
(`crates/cbcli/tests/step_inputs.rs`):

- `approvals request` with a title stores the request and prints the owner's
  past notes. The request id is random, as in Python.
- `learn concepts` and `cards publish` exit 1 on a file that is no mapping or
  card list, before any write.
- `cards publish` also writes the deck and the skips for good public cards.
  It still hands over, before any write, a private card, a question that asks
  why one company, an application log, a reader flag, and a deck file with
  an unknown key.
- `learn replay measure` prints git's error when the first `git log` fails.
  This replaces "a git failure, a missing repo" in the refusals named above.
- `work feed analyze` and `work feed research` print Python's error on text
  that is not JSON. `research` also stores a good list on an existing event.
  `analyze -` and `research` from stdin still go to Python.

**Team settings are one shared function (#1248).**
`careerbrew_setup::team_settings::layers` is `team_settings.layers`: the
workflow defaults of installed team-aware plugins, base plugin first, then the
saved team. `effective_rows` puts them on the `config.effective` rows.
`config show`, `settings team` and the native web app's `/api/config` readers
use it, so `config show` no longer exits 64 in a home with a team-aware
plugin. It still refuses where Python raises, and for a `standup_tz` default,
which needs tzdata. Other handlers that refuse a saved team or a team-aware
plugin keep that refusal until their own change.

**Narrower plugin guards (#1248).** In a home with a plugin, `backup restore`,
`init`, `machine set personal` and the `work` task-set, done, impact and
priority commands now run natively: they use nothing from a plugin but its
terms. The priority commands still refuse when a plugin or team defaults
`project_priority`. `work feed pull` serves the no-source case with plugin
terms. `work review-ask` checks connector denials before a network call.
Python handles configured sources and policy and ladders for `backup create`, `sync export`
and `import`. `work gaps`, `work plan`, `work standup`,
`ladder levels` and `day sessions-page` now refuse a saved team that Python
cannot layer.

**Returning learners (#1642, #303).** `drill next` reads saved cards and
attempts together without creating a key. It shows the earliest due review
without a lesson. Before that instant it teaches a new item from a weak
topic. Text and JSON use the same choice. The native handler hands over
if only one history file exists or a score is missing. Keep the study
material tests while later grades still run in Python.

**Requested drills (#1696).** A nonempty `drill next --item ID` looks up
the lesson directly, even when a different card is due. It skips the
strategy, goals and practice history. A missing ID prints the drill list
hint and exits 1. An empty ID uses the scheduler as in Python.

**Closed-input drill sessions (#1727).** Compare the session prompt
with the [Python loop](../src/careerbrew/cli.py) (2026) in hosted
`native-cli`. The native scheduler should match the due review, pre-due
lesson, staff topic and AI track with zero grades saved. Keep any case
that differs on the Python path. A malformed attempt must exit 64
before any write. Interactive input still goes to Python.

**Drill progress (#1719).** The native report reads cards, attempts and
readiness together without creating a vault key. It keeps the bank order
for tied topics and the first occurrence for tied missed criteria.
Python handles incomplete histories, generated items, plugin knowledge
and saved teams. A failed report write exits 1 without repeating the write.

**Drill tracks (#1689).** After due reviews, `drill next` uses the current
AI engineering goal to present new drills in file order within a mastery
level. A promotion or expired goal does not select this track. Staff and
higher targets add staff topics to the focus list for new drills.

**Settings files that `init` writes (#1279).** `drill next`, `drill session`,
`ops status`, `review`, `work feed pull`, `work review-ask` and
`work team feed` now serve a home where `init` wrote the settings and source
files. Each reads the keys that Python reads and ignores the rest. They still
exit 64 before any write for a saved team (both drills), `jobs_scan_daily` (`ops status`), a listed source or connector (`work
feed pull`, `work review-ask`), and `project_priority` or a saved team (`work
team feed`). `ops status` and `work team feed` also exit 64 for a `timezone`
that is not a known zone name, and the two drills for a plugin with team
settings, a `settings.yaml` that is not a map or a `goals.yaml` they cannot
read, and `drill session` for an AI engineering goal. A zone with no file in
`/usr/share/zoneinfo` also exits 64. The source check never makes a new
encryption key.

**What still needs Python, even for native commands:**

1. The launcher. `careerbrew` is a Python console script;
   `console._native_route` reads the route table and starts the native
   binary before `careerbrew.cli` loads (see "Native route before the CLI
   import" under rust-26).
2. The fallbacks. A native command exits 64 on a case it does not serve
   (`cli.native_unsupported`), and Python then runs it.
3. The web server. The native web front forwards every route except the host
   check, the token, `/api/session`, `/api/changes`, `/api/tab-key` and static
   files to a Python server.
4. The gate tools: pytest, the e2e stories, `scripts/*.py`, `cargo xtask gen-registry`.

**Retirement plan (in order):**

1. Port the real runs of the hand-over and narrow-native routes in the table
   under "State on `main`" above.
2. Count exit-64 fallbacks in real use: `cli.native_unsupported` events per
   command over two weeks. Port each refused case that shows up.
3. Make the native binary the entry point (the installer links it as
   `careerbrew`), with Python as an explicit fallback binary.
4. Move the remaining web routes native, then the gate tools.
5. Only then delete the Python code, per the rust-28 gate above, with an
   immutable last-Python release for rollback.

## Rollout, rollback, security and regression coverage

**Rollout:**

- Land `rust-00` first, then the dependency proof (`rust-01`) and the read-only
  pilot (`rust-03`).
- Turn on each native capability only after its exact revision passes the
  registered differential suite at its full activation closure.
- During rollout prefer internal or test selection. Keep one documented
  default handler per released capability.

**Rollback:**

- Roll back by selecting the last verified handler or release. The data stays
  readable.
- Never erase records, weaken approval gates, downgrade encrypted formats, or
  force-push to recover from a failed experiment.
- `rust-28` keeps an immutable last-Python release for rollback.

**Security:**

- Policy runs before any native mutation or network call (`rust-04`).
- Synthetic fixtures only. No live sends. No private data in tests, logs or
  receipts.
- Keys and tokens stay in local stores. Never in fixtures or subprocess logs.
- Fernet comes from a maintained crate. No custom cryptography.
- Never start a Python fallback after a Rust mutation may have happened.

**Regression coverage:**

- Each migrated step brings unit tests, CLI story cases, invalid and malformed
  inputs, privacy canaries, role restrictions, and race and crash tests where
  it writes.
- Keep action parity, the HTTP contracts, the browser controls, every visual
  baseline and the comfort budgets as regression coverage.
- No UI redesign is part of this migration.
- An agent or prompt change needs evals or a documented artifact-test exemption.
- A count of tests or lines is not parity.
- Port the shell and Python gate logic before retiring it. Rust `fmt`,
  `clippy`, test and dependency checks add to those rules; they never replace them.
- Never turn off a gate to get a step through.

**Open decisions (preparation work, never a reason to narrow the final state):**

- `rust-01`: crate compatibility and licences, with evidence.
- `rust-00`: noise floors, and the allowed normalization of volatile fields for
  every contract.
- `rust-28`: the real supported OS and architecture matrix, code-signing and
  install needs, and clean-machine setup.
- Refresh this page and the inventory as fixes land.

## Source-map refresh rule

The pinned source maps must follow the Python code. When you change code,
refresh the map in the **same** pull request:

| When this changes | Do this | Then run |
| --- | --- | --- |
| a function that the activation tables name: a line is added or removed inside it above an anchor, or it is renamed, moved to another file or declared twice. An edit anywhere else in the file needs no refresh | set the offset cells of its rows in the three [activation tables](#the-activation-manifest-today) to the values the check prints, and the same offset in `xtask/tests/activation_manifest.rs` when the row is a deferred boundary | `cargo xtask check-activation-anchors`, then `cargo test -p careerbrew-xtask --test activation_manifest` |
| a tracked source file is added (any executable mode, or a Python, shell, JavaScript, TypeScript or Rust extension) | add its row to a fragment in [`plans/rust-inventory.d/`](plans/rust-inventory.d/README.md) (`<name>.csv`, one per step, same columns, no header; the main [code inventory](plans/2026-11-01-rust-code-inventory.csv) stays as is, so parallel step PRs do not conflict): path, disposition (`port`, `keep-ui` or `keep-native`), task, reason; the task is empty for `keep-ui`, `rust-00` for `keep-native`, or the two-digit migration step for `port`; then add it to the [owner map](#every-module-has-an-owner-step) | `cargo xtask migration inventory --check` |
| a reviewed interpreter call site in source moves | update its row in the [embedded anchors](plans/2026-11-04-rust-embedded-anchors.csv) | `cargo xtask migration inventory --embedded-check` |
| an embedded code site (an interpreter with `-c` or `-e` in shell or argument-array form, an interpreter heredoc, an inline `<script>`) or a generated entry point (a pyproject script or entry point, a `package.json` script or bin, an Agentfile command, skill or hook, a git hook, a lefthook or workflow `run`) is added, changed or removed | add, change or remove its row in the [embedded sites](plans/2026-11-17-rust-embedded-sites.csv): kind, path, key (the trimmed line or the name; a repeated identical line in one file gets ` #2`, ` #3`), owner task. `--sites-list` prints every discovered site as a manifest row, with its current task or an empty task for a new site | `cargo xtask migration inventory --check` |
| `src/careerbrew/vault.py` | update the pinned `SOURCE_SHA` in `tests/unit/test_rust_vault_interop.py` and `tests/unit/test_rust_vault_base64_parity.py` | `uv run pytest -q tests/unit/test_rust_vault_interop.py tests/unit/test_rust_vault_base64_parity.py` |

Rules of the refresh:

- Keep every existing assignment and the UI exception. One missing or
  reassigned existing path is a failure: stop and fix it.
- Keep **zero** unlisted direct code paths.
- The inventory check reads the staged Git index. Stage a new source path and
  its inventory row together.
- Refresh only the recorded cells. Keep the partial graph scope, the owners,
  the edges and the checker logic.
- The direct-path scan covers direct paths. The embedded-site scan covers
  inline code on one line of an executed file (under `scripts/`, `hooks/`,
  `commands/`, `skills/`, `src/`, `tests/e2e/`, `.github/`, `evals/`,
  `web/src/`, `web/e2e/`, `web/visual/`, and `lefthook.yml`) and the
  generated entry points. It finds an interpreter word (`sh`, `bash`,
  `python3`, `node` and others in `xtask/src/sites.rs`) with `-c`, `-e` or a
  heredoc, a quoted `"-c"` or `"-e"` in an argument array (not after `git` or
  `grep`), and fixed markers. A site key is its marker line, not the heredoc
  body: a body edit keeps its owner. A non-UTF-8 text file in a scanned path,
  an unreadable `package.json` or an Agentfile list it cannot read fails the
  check; a file with a NUL byte is binary and skipped. Prose in `docs/` is out
  of scope. Process
  observation is task `rust-00-inventory-process-observation`.

Anchor: Basili, Caldiera and Rombach 1994 (Goal Question Metric).

## Current state

Read from the code on 2026-11-15, at `main` `ecbbb7fc`. Check it again with
the commands in each row before you rely on it.

**Summary (updated 2026-12-01):** every CLI command now routes to the native
binary (see "State on `main`" under rust-28 for which are wide, hand-over or
narrow). The tables below are the 2026-11-15 snapshot and their "Production
use" column predates the command move. On 2026-11-15: `rust-00`, `rust-01` and `rust-02` are done (2026-11-18). For
`rust-01`, six dependency vector sets (`calendar`, `code-parse`, `fernet`,
`fsrs`, `json-yaml`, `runtime`) agree with the Python oracle on every vector,
and each set's planted wrong vector fails. For `rust-02`, see
[rust-02 close-out](#rust-02-close-out). The next task is `rust-03`.

### Crates (`ls crates xtask experiments`, `Cargo.toml`)

Each crate has its own file in [`rust-crates.d/`](rust-crates.d/README.md)
(`<folder name>.md`: path, package, what it is, production use), so a step
that adds a crate edits no shared table (#350). Read them all at once with
`cat docs/rust-crates.d/[!R]*.md`. `Cargo.toml` takes every folder under
`crates/` as a member (`crates/*`).

- No crate ships: `scripts/rust-shipped-crates.txt` is empty. A crate whose
  "Production use" stops being "none" must be on that list, and setup must
  rebuild it after a pull (`xtask/tests/rust_layout.rs`).
- The workspace pins Rust `1.100.1` (`rust-toolchain.toml`, minimal profile with
  `clippy` and `rustfmt`).
- `.cargo/config.toml` defines `cargo xtask` as
  `run --locked --offline --package careerbrew-xtask --`.
- Pinned crates: `serde`, `serde_json`, `sha2`, `tempfile`, `libc`,
  `unicode-normalization` (xtask);
  `fernet` 0.2.2, `base64` (vault). Licences are in
  [public-readiness-licences.md](proof/public-readiness-licences.md).

### xtask commands (the dispatch in `xtask/src/main.rs`)

The tool has no `--help`. A wrong argument prints the usage and exits 2.

| Command | What it does |
| --- | --- |
| `cargo xtask leak-check [--staged] [--repo <dir>] --terms-file <file>` | rust-27b slice 1 (`crates/setup/src/leak_check.rs`, shared with the native `machine ready`): the native port of the repo scan behind `scripts/leak-check.sh` (`privacy.scan_repo` and the `cmd_privacy_scan` output). Same inputs (staged blobs from the cached raw diff, then tracked working files unless `--staged`), the same `private/` path rule, term matching (NFKC, zero-width removal, separators and leetspeak for terms of 5+ characters), the same `LEAK` and summary lines with term ids only, and exit 0 clean or 1 on a finding; 2 is a usage or terms-file error. Differences, so the wrapper still runs Python: terms come from a plaintext file, not the encrypted data root, profile and plugins (rust-04, rust-05, rust-07); a staged visual snapshot PNG is `scan-incomplete` (its validated pixel scan is a later slice); no `--file` or `--show`. Tests: `xtask/tests/leak_check.rs`. |
| `cargo xtask input-key [--repo <dir>] [--] [pathspec...]` | rust-27 slice 2 (`xtask/src/input_key.rs`): the native port of `scripts/input-key.sh`, the gate step cache key. The same steps: refuse a folder outside a checkout, drop the variables `git rev-parse --local-env-vars` names, copy the index with its mtime, record modified and untracked non-ignored files with `update-index --info-only`, then print the first 16 hex characters of a SHA-1 over `git ls-files -s` (with pathspecs: the pathspecs one per line first, then the matching files). Exit 0 with the key, 1 with no output on any git error, 2 on usage. `--repo` replaces the script's own checkout. Gaps where the script's old code runs instead: the script's last pipeline can print a key and exit nonzero when the final `ls-files` fails, while the native command prints nothing; a pathspec starting with `--repo` or `--` must follow a `--`; a leading `--` is a separator natively, while the script hashes it as a pathspec line and passes it to git (`scripts/check.sh` never passes one; pinned by `a_leading_double_dash_is_a_separator_only_natively`). The default repo is the build checkout (`CARGO_MANIFEST_DIR/..`), so a copied binary needs `--repo`. Tests: `xtask/tests/input_key.rs`. Since 2026-11-27 `scripts/input-key.sh` runs it with `--repo` when `target/debug/careerbrew-xtask` is current (newer than `xtask/src`, `xtask/Cargo.toml`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `crates/{vault,setup,policy}` and, since 2026-12-12, the script itself), except for a leading `--`, which runs the script's old code; `CAREERBREW_NATIVE_TOOLS=0` forces the old code, and `CAREERBREW_XTASK_BIN` names another binary, which must pass the same check (issue #349). Parity and selection: `xtask/tests/native_dispatch.rs`. |
| `cargo xtask check-docs [--repo <dir>]` | rust-27b slice 3 (`xtask/src/check_docs.rs`): the native port of `scripts/check-docs.sh`, the docs drift check. The same three checks and the same lines: each `docs/*.md` but `README.md` has a `(<name>)` link in `docs/README.md`; each `tests/e2e/us-*` path that `docs/user-stories.md` names exists; each regular file `tests/e2e/us-*` is named there and names its own story id. Exit 0 with `check-docs: docs match the code`, 1 on drift, 2 on usage. It reads files only. The script's `grep` patterns use the platform's POSIX basic regular expression engine, including `[`, `*`, `^`, `$` and backslash; names sort bytewise, like the script under `LC_ALL=C`. Missing-index and malformed-BRE grep diagnostics go to stderr. Tests compare exact stdout, stderr and exit status in synthetic repos, including unclosed `[` and a trailing backslash. The script stays the gate entry point; since 2026-11-27 it runs the native command with `--repo` when the built binary is current (the same rule as `input-key`). No production activation changes. The default repo is the build checkout, so a copied binary needs `--repo`. Tests: `xtask/tests/check_docs.rs`, `xtask/tests/native_dispatch.rs`. |
| `cargo xtask browser-test-receipts <discovery.json> <execution.json>` | rust-27b slice 4 (`xtask/src/browser_test_receipts.rs`): the native component port of `scripts/browser-test-receipts.py`. It requires identical nonempty unique `(spec id, projectId)` sets (10,000 identities and 256 Python code points maximum), expected passed execution with exactly one passed result at retry 0, and the Python script's exact stdout, stderr and exit 0/1 behavior. A linear lexical adapter leaves valid surrogate pairs and literal non-BMP text to maintained serde_json, reversibly tags lone surrogates and sentinel literals, and rejects container nesting above 900 before parsing. Serde's `unbounded_depth` parser and recursive `Value` drop run on a 64 MiB worker stack; only flat identities cross the join. Identities compare and sort as Python code-point sequences. `CAREERBREW_BROWSER_RECEIPT` writes sorted version-1 identities with CPython `ensure_ascii` escaping (including lone surrogates and surrogate pairs) through a mode-0600 temporary file and atomic no-clobber hard link; existing files and symlinks stay untouched and temporary files are removed. Differential and filesystem controls include accepted depths 128/200/800 on both engines, native fail-closed refusal at 2,000 with hosted CPython acceptance, native-only hostile-input refusal at 20,000, native total-depth 900 acceptance and 901 refusal with CPython accepting both boundary inputs, lone and paired surrogates, literal non-BMP, sentinel/collision near-misses, sorting and exact receipt bytes: `xtask/tests/browser_test_receipts.rs`. Since 2026-12-22 US-72 builds and runs the native command (`browser_shard_receipts` in `tests/e2e/lib.sh`); the wrapper and the Python script are gone. |
| `cargo xtask learnings-table [--repo <dir>] [--check]` | rust-27b slice 5 (`xtask/src/learnings_table.rs`): the native port of the retired `scripts/learnings-table.py` without `--split`; the gate's `learnings` step runs it. The table mode prints every `docs/learnings/<date>-<slug>.md` file as one Markdown table, newest first, with skipped files on stderr; `--check` prints each format problem, the stray `docs/learnings.md` rows and a summary line, and exits 1 on a problem. It keeps Python's `splitlines` breaks, `strip` whitespace (U+001C to U+001F too), the name pattern's `$` before one final newline, the bare-pipe escape, `[:60]` in code points and the date-then-name sort. Both checkers report non-ASCII decimal digits in dates as date errors. A file that is not UTF-8, a non-UTF-8 name, or a folder with a learning's name prints one short stderr line natively where Python prints a traceback (stdout and exit code agree, pinned by a test). Differential controls over synthetic repos, with a planted script change that must fail: `xtask/tests/learnings_table.rs`. |
| `cargo xtask migration self-test` | runs the 8 paired-verdict controls, the 6 trial-planner controls, the 3 planted slow-path decide controls and the 7 vector-step controls (5 compare, a planted home write, the step registry), all on synthetic data |
| `cargo xtask migration inventory --check` | checks that every tracked direct code path in the staged Git index has exactly one row in the [code inventory](plans/2026-11-01-rust-code-inventory.csv) plus every staged fragment in [`plans/rust-inventory.d/`](plans/rust-inventory.d/README.md) (sorted by name, no header; a path in two files is refused), then runs the `--sites-check` below |
| `cargo xtask migration inventory --sites-check` | discovers embedded code and generated entry points in the staged Git index and checks each against the [embedded sites](plans/2026-11-17-rust-embedded-sites.csv); an unassigned site, a row whose site is gone, a repeated row or a bad task is refused |
| `cargo xtask migration inventory --sites-list` | prints every discovered site as a `kind,path,key,task` manifest row; a new site has an empty task to fill in |
| `cargo xtask migration inventory --embedded-check` | checks the reviewed interpreter call sites in the [embedded anchors](plans/2026-11-04-rust-embedded-anchors.csv) against staged source |
| `cargo xtask migration toolchain-identity --rustc <absolute-path>` | checks the pinned compiler release, its full commit hash in the Clippy driver and the shared compiler library. Read-only, no network. It supports the thin macOS Mach-O layout only; other layouts are refused. |
| `cargo xtask migration capture-actions --python <absolute-path> --out <new-file>` | runs `python -B -m careerbrew actions --json` twice in fresh synthetic homes and compares stdout, stderr, exit, schema and writes |
| `cargo xtask migration capture-http --python <absolute-path> --out <new-file>` | runs two fresh synthetic server processes over a frozen HTTP corpus (21 request cases) |
| `cargo xtask migration capture-data --python <absolute-path> --out <new-file>` | runs a ten-case write and read corpus twice and compares typed values, encrypted boundaries and declared writes |
| `cargo xtask migration resources --cmd <absolute-path> [args]` | runs one owned child, reaps it with `wait4`, and prints JSON: outcome (exit code or signal), user and system CPU time, peak RSS raw and in bytes. The process exit code is not the child's exit code: 0 means the child exited cleanly with 0; 1 means it was killed by a signal or exited nonzero; 2 is a usage error (a relative path); 3 is a measurement error (spawn, `wait4` or `getrusage` failed), printed as a JSON `error` object. On Linux, `rss_may_include_parent` marks a child peak at or below the measuring process's own peak plus 8 MiB (the parent's peak is read before the spawn, and the child adds a few pages of its own). macOS and Linux only; another OS is refused. Process-group descendants are counted in the `tree_*` fields. On Linux with a delegated cgroup v2, tree CPU also counts descendants that leave the group (`tree_method` `cgroup-v2-cpu+subreaper-wait4`); without delegation they are not (see "Escapees: cgroup v2 CPU scope"). |
| `cargo xtask migration observer-probe --image <immutable-id> [--out <new-directory> [--freeze-only\|--fault-controls-only]]` | the fixed Linux process-observer probe in an owned, network-disabled container |

| `cargo xtask migration baseline --step <id> --python <absolute-path> --out <absolute-new-file> [--runs <n>]` | runs the step's registered Python oracle N times (default 30) through the process-tree collector. Each run gets a fresh synthetic home. The oracle starts in the repo root. It writes a content-free JSON record: step, command, OS, arch, Rust and Python versions, source revision, `source_tree_dirty` (from `git status --porcelain`), a hash of the relevant sources (the capture sources plus `baseline.rs` and `resources.rs`), the same value as the shared `evidence_sources_sha256`, `fixtures_sha256` (`tests/fixtures/http` plus the step's registered `Step::fixtures` files), `cache_state` (`warm-imports-fresh-synthetic-home`: imports and OS caches are warm, only the data folder is fresh), `meets_protocol_minimum`, raw samples (tree CPU user and system time, tree peak RSS, wall time, `parent_max_rss_bytes`, `rss_may_include_parent`) and p50 and p95. It refuses an unknown step, fewer than 30 runs (the test-only flag `--test-allow-few-runs` allows them and records `meets_protocol_minimum: false`), a relative `--python` or `--out`, an oracle run that does not exit 0, a set but empty `CAREERBREW_HOME`, an existing output, and a source or fixture change during the runs. Registered steps: `rust-02` (`xtask/tests/fixtures/purevec/driver.py --all`, a vector step; its source hash also covers the driver and its Python inputs) and `rust-03` (`careerbrew actions --json`; its source hash also covers the `crates/cbcli` sources, the registry, the `xtask/src/gen_registry` sources and `config/native-routes.txt`). A step's extra environment (`Step::env`; `rust-03`: `COLUMNS=80`, `LINES=24`) is set on every baseline and measure run and on verify's CLI and registry projection runs (not its HTTP, DATA or role runs), on both sides, and is bound into the source hash as `step-env` (a step with none keeps its hash inputs). |
| `cargo xtask migration decide --step <id> --baseline <absolute-file> --verify <absolute-file> --measure <absolute-file> --out <absolute-new-file>` | reads one step's baseline record (`careerbrew-migration-baseline-v1`), a verify record (`careerbrew-migration-verify-v1`: `step`, a nonempty `checks` list of `{id, passed}`, and a `violations` map with the counts `contract`, `privacy`, `authorization`, `role`, `side_effect`, `missing_writes`, `duplicate_writes`, an `unobserved_violations` list of those names, and a `missing_contracts` list of contracts verify did not check) and a measure record (`careerbrew-migration-measure-v1`: `step`, a `regimes` list of `{cache_state, pair_ids, cached, candidate_cpu_us, candidate_tree_max_rss_bytes}`, cache state cold or warm; both regimes must be present). The three input paths must be absolute. Their full `source_revision`, shared `evidence_sources_sha256` and `fixtures_sha256` must be present, lowercase hexadecimal and equal; verify and measure must also carry the same `candidate_sha256`. A missing, malformed or mixed identity is refused with no verdict. The baseline's `meets_protocol_minimum` must agree with its sample count (30 or more), and its `cache_state` must be the baseline regime; otherwise the record is refused. It writes a content-free `careerbrew-migration-decide-v1` record: `activate`, or `keep-python` with fixed reason ids (`baseline-below-protocol-minimum`, `baseline-dirty-tree`, `regime-missing`, `verify-check-failed`, `verify-violation`, `verify-violation-unobserved` (a violation kind verify could not observe), `verify-contract-missing` (a contract verify did not check that the step does not scope out), `verify-contract-scope-mismatch` (the record leaves out of `missing_contracts` a contract the step scopes out: it was made under another scope; `missing_contracts` must equal the step's declared scope (a vector step such as `rust-02` declares none), `rust-03`: `http`, `data`, `role`), `verify-test-scope` (the record was made under a test-only `--test-scope`), `verify-python-not-denied` (a `no_python` step's record lacks `python_denied: "env"`), `too-few-unique-pairs`, `cached-sample`, `cpu-regressed`, `rss-regressed`). CPU compares the candidate p95 with the paired oracle p95 in the measure record, and memory compares the candidate maximum with the paired oracle maximum (the baseline `cpu_us_p95` is only echoed as `baseline_cpu_us_p95`); exactly 110% passes (activates). The baseline's `os` (`macos` or `linux`; another is refused) picks the step's entry in the noise floor registry (`xtask/src/noise_floor.rs`): below a measured floor the candidate must be at or under its ceiling, at or above it the ratio applies; an `unmeasured` entry (every step and OS except `rust-03` on Linux today) uses the ratio for every case. The measure record's `os` must equal the baseline's (a missing or other OS is refused). The record adds `noise_floor` (`measured`, `unmeasured` or `test-override`), `noise_floor_os`, `test_noise_floor`, `noise_floor_limits` (the four limits it used; all 0 for `unmeasured`), `noise_floor_method` and `noise_floor_record` (the registry entry's method and source record; null unless `measured`), and `sources_sha256` (`decide.rs`, `noise_floor.rs`, `baseline_verdict.rs` and the step registry `baseline.rs` as built into the binary). Test-only: `--test-noise-floor <absolute-file>` (`{cpu_floor_us, cpu_absolute_us, rss_floor_bytes, rss_absolute_bytes}`; a missing field is refused). Exit 0 activates, 1 keeps Python, 2 refuses a malformed record, a wrong schema, a step mismatch, an unknown step, a relative input path or an existing `--out` and writes nothing. The verify shape is what `migration verify` writes; the measure shape is minimal. |
| `cargo xtask migration noise-floor --baseline <absolute-file>` | proposes a noise floor from one baseline record (30 or more samples, `runs` equal to the sample count, clean tree, the baseline `cache_state`, OS `macos` or `linux`) and prints content-free JSON: step, OS, sample count, method, `cpu_floor_us`, `cpu_absolute_us`, `rss_floor_bytes`, `rss_absolute_bytes`. Floor = 10 x the width of the bootstrap 95% interval (2.5th to 97.5th percentile of 2,000 resamples of 30 draws, fixed seed) of the statistic `decide` judges: the nearest-rank p95 of `tree_cpu_us`, the maximum of `tree_max_rss_bytes`; ceiling = floor x 1.10. It also prints `oracle_cpu_p95_us`, `oracle_rss_max_bytes` and `registrable` (true when both floors are at or under those values). It writes nothing; registering a floor is a reviewed edit of `xtask/src/noise_floor.rs`. Exit 2 refuses a relative path, a wrong schema, an unknown step or OS, a record below the protocol minimum, from a dirty tree, with another cache state or with a run count that differs from its samples. |

| `cargo xtask migration measure --step <id> --python <absolute-path> --out <absolute-new-file> [--pairs <n>]` | step 4 of the protocol (`xtask/src/measure.rs`). For each cache regime, cold then warm, it runs N pairs (default 30) of the step's Python oracle and its Rust candidate through the process-tree collector (`resources::measure_in`). The trial planner fixes which side runs first: at 30 pairs or more `measure` calls `trial_plan::plan` (with its own 30-pair refusal and one shared `MIN_PAIRS`); a test-flag run below 30 uses the same `trial_plan::order` rule. Cold odd pairs and warm even pairs start with the oracle. Each side of each pair gets a fresh synthetic home and starts in the repo root. **Cold:** no warm-up run, and each oracle run gets its own empty `PYTHONPYCACHEPREFIX`, so Python compiles every module from source. Cold changes only the Python side: for the Rust candidate, cold differs from warm only by the missing warm-up run, and the OS page cache is still warm from earlier runs, so a candidate's cold sample is not a cold start. **Warm:** one discarded warm-up run per side first; the oracle warm-up (without `-B`) fills one regime-owned `PYTHONPYCACHEPREFIX`, and the samples read it with `-B`. The two regimes never share a bytecode folder. Every sample is a real execution, so `cached` is 0. The record (`careerbrew-migration-measure-v1`) holds step, `oracle_command`, `candidate_command`, `candidate_sha256`, `candidate_profile` (`release` or `debug` from the registered path's `target/<profile>/` folder; `test-override` for a test candidate), `test_override`, OS, arch, Rust and Python versions, source revision, `source_tree_dirty`, `sources_sha256` (also covers `measure.rs` and `trial_plan.rs`), the shared `evidence_sources_sha256`, `fixtures_sha256`, `meets_protocol_minimum`, `pairs`, and a `regimes` list of `{cache_state, pair_ids, cached, first, orders, oracle_cpu_us, oracle_tree_max_rss_bytes, oracle_wall_us, candidate_cpu_us, candidate_tree_max_rss_bytes, candidate_wall_us, summary}` (one value per pair; `orders` logs the side order each pair actually ran in, and `first` is its first entry; `summary` has p50 and p95 per side). `decide` reads it without a schema change and judges each regime's candidate samples against that regime's oracle samples. It refuses a step with no Rust candidate (`step rust-NN has no Rust candidate yet`; `rust-02` has one, a debug binary with four vector sets: clock, hash, paths, settings, `rust-03` has the release `careerbrew-native` with `actions --json`, and `rust-04` has the release `policy-vectors --all <vectors-file>`, where measure writes the file once with the step's generator before the runs, appends it to the oracle's `--all` too, and records it as `<vectors-file>` in both commands), an unknown step, 0 pairs, fewer than 30 pairs without `--test-allow-few-pairs`, a relative `--python` or `--out`, a run that does not exit 0, a set but empty `CAREERBREW_HOME`, an existing output, and a source, fixture or candidate executable change during the runs (only the executable file is hashed). The interim `--runs` mode is gone: `--runs` exits 2 with `--runs is replaced by --pairs`. Test-only: `--test-candidate <absolute-path>` measures that executable (no arguments) instead of the registry; it is refused without `--test-allow-few-pairs`, and its record always has `meets_protocol_minimum: false`. |
| `cargo xtask migration verify --step <id> --python <absolute-path> --out <absolute-new-file>` | runs each of the step's registered cases on the Python oracle (`<python> -B -m careerbrew <args>`) and on the step's Rust candidate (`<candidate> <args>`). Each side of each case gets a fresh synthetic home and starts in the repo root. It compares up to six contracts; a step's flags (`http_contract`, `data_contract`, `role_contract`, `registry_projection` in `xtask/src/baseline.rs`) choose which run, and the ones it scopes out are listed in `missing_contracts`. CLI: stdout and the exit code, byte for byte, after the case's registered normalization rules (`xtask/src/normalize.rs`; the record lists them per case as `normalization`, and the stdout hashes are of the normalized text). One rule today: `synthetic-home` (the side's `CAREERBREW_HOME`, raw and canonical, reads `<home>`). A stdout that still holds a local path after the rules (the repo root, the side's scratch folder, and the caller's `HOME` when it is set; with `HOME` unset only the first two are checked) refuses verify with no record and exit 1 (`case <id> prints a local path with no registered normalization rule; verify refused`). Side-effect entries are keyed by their path inside each side's own synthetic home, so they need no path rule; the HTTP comparison uses the `capture-http` header normalization. Side effects: the entries each side adds, changes or removes in its synthetic home against a setup snapshot taken before it runs (path, mode, content hash), counted as extra, missing or changed. This compares final state, not a write trace: a rewrite with the same bytes, or a write that is later removed, is not seen (`side_effects_observed: "final-state"` for the CLI and HTTP cases; the DATA cases trace writes per phase, below). HTTP (steps marked `http_contract`; none today): the 21 `capture-http` fixture cases sent over a real socket to the oracle (`http_driver.py`) and to the candidate started as `<candidate> --careerbrew-http-contract` (it reads the capture control file, publishes `ready.json` with its pid, host `127.0.0.1` and port, and stops on the `stop` file); status, normalized headers and body must match, and the live oracle must still match the frozen `capture-http` reference or verify refuses. The HTTP side effects are one more case, `http:side-effects`, so a difference there names a failed case. A candidate server that exits stops the requests at once and leaves the rest unanswered (`a_dead_http_server_stops_the_requests_after_one_case` in `xtask/tests/verify.rs` counts the cases tried, with no clock, and plants a loop that misses the exit). Registry projection (steps marked `registry_projection`; `rust-03` is): the candidate's `actions --json` stdout, wrapped as `{"actions": ...}`, must equal the body of the frozen capture-http cases 0 (`actions`) and 4 (`localhost`), both `GET /api/actions`; no server starts. The live Python oracle must match the same bodies or verify refuses. One case, `registry-projection` (`kind` `registry-projection`, with `candidate_ran`, `exit_zero`, `body_matches`, `http_cases` and both body hashes); a failure is a `contract` count. DATA (steps marked `data_contract`): the `capture-data` corpus (10 cases, 19 phases, `docs/plans/2026-11-05-rust-data-fixture-v1.json`) runs in order in one fresh synthetic home per side (the cases build on each other). The oracle is the Python data driver (`<python> -B -S data_driver.py <trial> <case> <role>`); it runs twice, in two fresh homes, and verify refuses when the two runs differ or a phase fails. The candidate runs as `<candidate> --careerbrew-data-contract <trial> <case> <role>` with the same environment (`CAREERBREW_DATA_FIXTURE`, `CAREERBREW_DATA_OWNED`, `CAREERBREW_DATA_REPORT`, `CAREERBREW_CAPTURE_ROOT`) and writes the same phase report. Each phase's API calls (function, purpose, target, argument hash, returned value) must match. A write trace snapshots the home after each phase (mode, inode, mtime; `protocol/` left out): a path the candidate writes in more phases than the oracle is a `duplicate_writes` count (`writes_traced: "per-phase"`; two writes inside one phase count as one; a write the candidate makes in another phase than the oracle, in the same number of phases, is not counted, and with the same bytes no other check sees it). File contents are left out of the DATA side effects (rule `data-ciphertext`: each home has its own key); the reader phases prove the content. One case per corpus case, `data:<id>`. Role (steps marked `role_contract`): the Python oracle makes a fresh home a corporate machine (`machine set corporate`), then each side runs `jobs strategy`; the oracle must refuse it (nonzero exit) or verify refuses. A candidate with another exit code, stdout or writes fails `role:jobs-strategy`. `rust-03` scopes out HTTP, DATA and role (`missing_contracts: ["http", "data", "role"]`): its pilot binary serves none of them. No Python: a step marked `no_python` (`rust-03` is) runs every candidate side with Python denied. The synthetic environment has no `PATH`, and `PYTHONHOME` points at a missing folder, so a CPython started by absolute path cannot load its standard library and exits nonzero (`python_denied: "env"`; null when not denied). This is an environment denial, not a process-level proof: a candidate that clears its environment or starts Python with `-E` or `-I` is not caught. The planted control is a candidate that execs the Python CLI by absolute path: it fails under the denial and passes with `--test-scope allow-python`. It writes a content-free JSON record: step, source revision, `source_tree_dirty`, `sources_sha256` (the capture sources plus `baseline.rs`, `verify.rs`, `normalize.rs`, `capture_http.rs`, the HTTP fixtures, driver and reference, and the DATA driver `data_driver.py` and fixture `2026-11-05-rust-data-fixture-v1.json`), `test_candidate` (true when `--test-candidate` chose the candidate), `test_oracle` (true when `--test-oracle` replaced the CLI oracle) and `candidate_sha256` (hashed before and after the runs; a change refuses the record), `test_scope` (the test-only scope, or null), `python_denied`, `contracts` (the contracts it ran), `case_count`, `passed_count`, `failed_cases`, and per case its id, `kind` (`cli`, `http`, `http-side-effect`, `registry-projection`, `data` or `role`) and pass or fail: a CLI case adds `candidate_ran`, `exit_matches`, `stdout_matches`, `normalization`, both stdout hashes, `writes_match` and the `extra_writes`, `missing_writes` and `changed_writes` counts with both write-set hashes; an HTTP case adds `candidate_answered`, `status_matches`, `headers_match`, `body_matches` and both body hashes; a data case adds `phases`, `candidate_phases_ran`, `calls_match`, `normalization`, both call hashes, the write counts with `duplicate_writes`, `canary_leaked` and both write-set hashes; the role case adds `candidate_ran`, `oracle_refused`, `exit_matches`, `stdout_matches` and the write counts. It is also `decide`'s verify input: `checks` (one `{id, passed}` per case), `violations` (`contract`: failed CLI or HTTP cases and data cases whose calls differ; `privacy`: channels that hold the synthetic HTTP canary, and data cases in which a file starts to hold the corpus canary (a leak counts once, in the case that made it); `authorization`: a 401 or 403 case answered with another status, another body, or no answer; `role`: a failed role case; `side_effect`: extra or changed entries; `missing_writes`: missing entries; `duplicate_writes`: extra per-phase writes of a data path) and `unobserved_violations` (empty now) and `missing_contracts` (the step's scoped-out contracts) (each kind has its planted-defect control in `xtask/tests/verify.rs`). A candidate that cannot start, times out, or prints output that is not UTF-8 or is too large fails its case (`candidate_ran: false`). Exit 0 only when every case matches and every count is 0; a differing case writes the record, names the case and exits 1. It refuses an unknown step, a step with no Rust candidate yet (`step rust-NN has no Rust candidate yet; verify refused`), a CLI oracle case that exits other than 0 or 2 (2 is an argparse usage error, which the candidate must then match; the role oracle must exit nonzero instead), a relative `--python` or `--out`, a set but empty `CAREERBREW_HOME`, an existing output, and a source change during the run. The test-only flag `--test-candidate <absolute-path>` points at a candidate before a port registers one; the test-only flag `--test-oracle <absolute-path>` runs a script in place of the Python oracle for the CLI cases (the HTTP, registry projection, DATA and role oracles stay Python); the test-only flag `--test-scope full` runs HTTP, DATA and role whatever the step scopes, with Python allowed and no registry projection (the harness controls use it), and `--test-scope allow-python` keeps the step's scope but lifts the Python denial; both are recorded as `test_scope`, and `full` on `rust-03` makes `missing_contracts` empty, which `decide` holds as a scope mismatch. Registered cases: `rust-03` has 14 CLI cases (see the rust-03 step) and `registry-projection` (15 cases; 47 under `--test-scope full`); its candidate is `target/release/careerbrew-native`, refused with `the candidate binary does not exist` until it is built. Not yet covered: the native tests, the step's user stories, a process-level Python denial, writes inside one phase, and a same-count write moved to another phase. A vector step (`rust-01`, `rust-02`) skips all of this and compares vectors instead (see the rust-01 and rust-02 vector framework sections); `--test-wrong-vector <set>` and `--test-plant-home-write <file-name>` apply only there. |

**Built:** the paired, cold and warm `measure --pairs` runs of step 4. No
step has a registered Rust candidate yet, so no real record exists.

### Tests and gate steps

- `scripts/check.sh` runs `rust-fmt`, `rust-clippy`, `rust-test` and
  `rust-inventory` when `Cargo.toml` exists. These steps never reuse a cached
  pass.
- `scripts/setup.sh` and `scripts/doctor.sh` call `scripts/rust-readiness.sh`.
  It refuses a missing or mismatched Rust before any fetch. It never runs an
  installer.
- The hosted CI installs the pinned toolchain and runs the gate on Ubuntu and
  macOS ([docs/ci.md](ci.md)). It was green on `main` at `ecbbb7fc`.
- Integration tests in `xtask/tests/`: `activation_manifest`, `capture_actions`,
  `baseline`, `capture_data`, `capture_data_cli`, `capture_http`, `decide`, `i01_fixture`,
  `observer_deadline`, `observer_owner`, `observer_parser`,
  `observer_transport`, `resources`, `store_supervisor`, `verify`, `rust15`,
  `leak_check`, `input_key`, `check_docs`.
- Python cross-checks in `tests/unit/`: `test_rust_vault_interop.py`,
  `test_rust_vault_base64_parity.py`, `test_rust_hash_experiment.py`,
  `test_rust_readiness.py`, `test_doctor_rust_deps.py`.

### History and proof

- `git log --oneline -- crates xtask experiments` shows two commits on the
  public history: the initial public release, and the hosted CI change. The
  earlier work came in with the initial public release.
- `docs/proof/` holds no Rust migration result. Its only Rust content is the
  crate licence list.

## Replaying terminal and file controls (#1236 package 1)

**Hypothesis.** A native pseudoterminal paired with saved Python
observations lets six suites run without an interpreter. The terminal
and pipe cases must keep their different disclosure checks.

**Measurement.** Record twice, compare the JSON bytes and run the
tests with no Python on PATH or local virtual environment.

```sh
heavy-run scripts/step-oracle.sh record step_rust13 step_rust17 step_rust28absorb step_rust28b2 step_rust28ework step_unowned
heavy-run scripts/step-oracle.sh replay
git grep -L 'mod oracle;' -- 'crates/cbcli/tests/step*.rs' | wc -l
```

**Success.** All 129 original tests pass. Six fewer step files start
Python. Zero unstable records and zero runtime refusal changes.

**Pivot.** Keep live comparison for any lost disclosure control, changed
answer, unstable fixture, real service call or missing terminal check.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Refresh the Python reference after #1218

**Hypothesis.** Moving the pin to `f089346d4c2b3e044e4d1a4137a6fef2e1fa46d0`
restores the hidden-output check for `data show`. The previous Python
revision predates the new path. **Measurement.** Regenerate every
recorded suite twice and compare all JSON bytes. **Success.** One
matching hidden-output case, zero regressions in the 21 earlier suites
and zero unstable bytes. **Pivot.** Investigate any new mismatch before
shipping the revised pin. **Anchor.** The Python store change in #1218
(2026) defines this case.

### Refuse public exports before writing (#303)

**Hypothesis.** Passing the CLI's profile terms to the report validator
will stop an export before it records success or writes a row. The
validator currently reads only the separate terms file.

**Measurement.** Run `heavy-run scripts/step-oracle.sh record step_unowned`
then `heavy-run scripts/step-oracle.sh replay`. Compare status, events,
stdout and output files in `report_public_matches_python`.

**Success.** The profile case exits 1 with zero files and zero success
events. All five ordinary export controls keep matching Python. **Pivot.**
Stop the port for any accepted unsafe report or any changed clean result.

**Anchor.** The [Python export validator](../src/careerbrew/repo_health.py#L230-L244) (2026).

### Replaying a terminal

The test process opens a pseudoterminal and attaches the native command
to it. The pinned recorder captures the reference output, exit status,
files and events for the same arguments. The reference and native
commands each use their own checkout for workflow and knowledge files.
Give the recorder its own Cargo target directory when you run it in a
second worktree. The CLI compares its build path with the checkout
reported by the launcher.

Use `<root>` for paths under a synthetic home and `<repo>` for the
checkout. Leave the rest of each path intact. A sheet to import can
live beside the home snapshot, so restoring the snapshot never deletes
the sheet.


## Replaying registry, CLI and server contracts (#1236 package 1)

**Hypothesis.** Pinned records and isolated native fixtures let eight
more suites run without Python. The registry, subprocess and HTTP
checks should still detect changes in command behavior.

**Measurement.** In a clean checkout, generate the records twice.
Compare the bytes. Run replay with a restricted PATH and no virtual
environment. Count test files that still use the live harness.

```sh
heavy-run scripts/step-oracle.sh record step_registry step_rust05 step_rust19 step_rust19ops step_rust20 step_rust28a step_rust28e3 step_rust28j
heavy-run scripts/step-oracle.sh replay
git grep -L 'mod oracle;' -- 'crates/cbcli/tests/step*.rs' | wc -l
```

**Success.** All 91 original tests pass. Eight fewer suites require
Python. No unstable records or lost refusal or disclosure checks.

**Pivot.** Keep a suite live if any contract loses coverage, if a
record differs across runs or if a test reaches a real service.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Choosing the comparison for a step

- Use the common comparison for exact CLI output, files and event rows.
  A newly served command must still match the pinned answer.
- Job cases compare the SHA-256 digest of the output bytes and
  arguments to keep identifying labels and amounts out of the records.
  File changes, events and status remain separate assertions.
- A registry probe can point to the committed catalog or registry by
  digest. The hosted registry check still runs the generator against
  the current code.
- For startup tests, the test process provides a loopback health
  endpoint and a child that holds the watch lock. The launcher rejects
  unrelated commands. Each child has a bounded lifetime.


## Release and leak-check replay (#1236 package 1)

**Hypothesis.** Five release and privacy suites can check native
outputs against a pinned Python reference without starting an interpreter.
The controls must still detect changes in status, diagnostic output and
the files the tools produce.

**Measurement.** From a clean checkout, record twice, compare the
fixture bytes, then run the five test binaries with no virtual
environment and no Python on PATH.

```sh
heavy-run scripts/release-oracle.sh record
git diff --exit-code -- xtask/tests/fixtures/oracle
heavy-run scripts/release-oracle.sh replay
```

**Success.** All 32 original tests pass. Five fewer test files need
Python for normal execution. Zero unstable records and zero changes
to product dispatch.

**Pivot.** Keep live comparison for any case with unstable output,
missing file coverage, a lost negative control or a real service call.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Replay completeness (#303, #1236)

**Hypothesis.** Checking the list of tests as well as the answers catches
a missing suite. Binding the receipt scripts to their answers catches
a change to the reference even when the reports stay the same.

**Measurement.** Run `heavy-run scripts/step-oracle.sh replay` and
`heavy-run scripts/release-oracle.sh replay` on CI. Check the release
suites in UTC and Asia/Tokyo. Compare the used keys with the recorded keys.

**Success.** Every selected binary runs at least one test and consumes
every recorded case. Reject an empty suite, zero tests, a missing or
extra suite, an unused key and a one-byte change in either receipt script.

**Pivot.** If any planted fault passes or any unchanged answer differs,
inspect the test selection and the pinned scripts before accepting new records.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Recorded browser receipt controls (#303, #1236)

**Hypothesis.** Recording the browser report comparisons will let the
receipt and wrapper suites run without an interpreter. Each run still
executes the native command and checks the files it writes.

**Measurement.** Use `heavy-run scripts/release-oracle.sh record` with
the pinned reference. Run `heavy-run scripts/release-oracle.sh replay`
in UTC and Asia/Tokyo without a virtual environment. Change one report
byte and check for a stale input error.

**Success.** All 28 original tests pass twice. Two fewer suites need
Python. The changed report fails and no saved answer goes unused.

**Pivot.** Keep live comparisons if any report, exit code, diagnostic,
file content, access mode or failed-write cleanup differs.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Both suites use the release recorder above. It captures the old
wrapper result for relative arguments and the exact report diagnostics,
receipt bytes and file permissions. Full replay checks every saved case.
The native program still runs against each report and under the file
size limit for the failed-write control.

The shared check in `scripts/oracle-suite.sh` compares all recorded keys
with those the test binary consumed. This includes direct probes such as
the session records in `step_unported_answers`. Receipt records bind the
SHA-256 of the retired `scripts/browser-test-receipts.sh` and `.py`.
The pinned commit still holds both, so recording still works.

The Python fallback was retired on 2026-12-22. At depths 901 and 2,000 the
pinned interpreter accepts the synthetic reports, and the native parser
rejects them to bound stack use. A real Playwright report is nowhere near
that deep, and the refusal fails the story instead of passing it. The
tests still check both outcomes against the record.

## State of rust-00

**rust-00 is done (signed off 2026-11-18).** Its gate holds: the harness
rejects every planted defect (wrong output, leaked canary, skipped test, slow
path), accepts the unchanged oracle, and the inventory has 0 unassigned
paths, and `migration self-test` (17 controls) and `inventory --check` pass in
the hosted gate on `main` (run 44284505238, after #131). The real noise-floor
values are deferred follow-ups, not part of the gate. Complete descendant
coverage remains a documented limit, not an activation claim. The open items
below either have their own task issues
(`rust-00-measure-noise-floors`, `rust-00-inventory-process-observation`) or
say why they block nothing; none blocks `rust-01`.

Noise-floor runs (2026-11-20): the manual workflow
[`noise-floor.yml`](../.github/workflows/noise-floor.yml) (`gh workflow run
noise-floor.yml -f step=rust-03`) runs the step's baseline twice on a clean
checkout on `ubuntu-24.04` and `macos-15`, then `migration noise-floor` on each
record, and prints the two proposals per OS with the run id and commit in the
job summary, plus the paired A/A ratio of the two baselines' oracle statistics
(baseline 2 as the candidate, baseline 1 as the oracle; the ratio `decide`
judges). A local Mac run is not a source, because `decide` judges hosted
baselines. A proposal is registered only when the two baselines of an OS agree
within 3x and each floor is at or under the oracle's own statistic
(`registrable`); the larger floor of the pair is registered.

Results for `rust-03` (task `rust-00-measure-noise-floors`, #309). Floors are
CPU microseconds and RSS bytes; "oracle" is the baseline's own p95 (CPU) or
maximum (RSS).

| Run | Method | Runs per baseline | Linux CPU floors | Linux RSS floors | macOS CPU floors | macOS RSS floors |
| --- | --- | --- | --- | --- | --- | --- |
| 44733269058 (2026-11-20) | 10 x (p95 - p5) of single samples | 30 | 297,460 / 107,230 | 3.28 M / 3.07 M | 2.49 M / 2.29 M | 96 M / 105 M |
| 50798811106 (2026-12-21) | same | 30 | 526,060 / 686,310 | 12.2 M / 11.6 M | 2.10 M / 2.18 M | 114 M / 108 M |
| 50802698659 (2026-12-21) | bootstrap interval of the judged statistic | 30 | 533,120 / 306,830 | 0.45 M / 7.17 M (16x apart) | 919,600 / 2,168,210 | 34.2 M / 31.0 M |
| 50804386091 (2026-12-21) | same | 100 | 160,450 / 119,670 | 8.11 M / 8.03 M | 998,410 / 1,500,630 | 29.2 M / 28.8 M |
| 51288566183 (2026-12-23) | same | 100 | 178,370 / 197,030 | 0.57 M / 0.82 M | 2.26 M / 4.33 M | 52.3 M / 35.2 M |

- The old method gave floors at or above the whole oracle cost (Linux oracle
  p95 0.57 s to 0.61 s, macOS 1.0 s to 1.1 s), so it is retired.
- With 30 runs, the Linux RSS pair differs by 16x, more than the 3x
  pre-registered limit. With 100 runs both Linux pairs agree (CPU 1.34x, RSS
  1.01x) and sit under the oracle (CPU p95 0.80 s to 0.82 s, RSS maximum
  65.6 MB). Registered for `rust-03` on Linux: CPU floor 160,450 us (ceiling
  176,495 us), RSS floor 8,110,080 bytes (ceiling 8,921,088 bytes). The
  2026-12-23 run reproduces Linux (CPU 1.11x apart and `registrable`, RSS
  1.43x apart); the registered floor stays the more careful one for CPU
  (160,450 us against 178,370 us and 197,030 us), while its RSS floor is
  looser than both new proposals.
- macOS CPU pairs agree within 3x (1.50x, then 1.92x) but every floor is
  above the oracle p95 (1.5 s against 0.79 s to 0.96 s at 2026-12-21; 2.26 s
  and 4.33 s against 1.11 s to 1.27 s at 2026-12-23). Registering the
  2026-12-21 floor would let a candidate run 70% to 110% slower, and the
  2026-12-23 floors about 124% to 275% slower, and still activate, so macOS
  stays `unmeasured` and the 1.10 ratio applies. The 2026-12-23 paired A/A
  ratio (baseline 2 against baseline 1, the ratio `decide` judges) is 1.151
  for CPU and 0.992 for RSS: on this runner even two pure baselines exceed
  the ratio, so a registrable macOS floor waits for a quieter runner or a
  cheaper oracle case (task `rust-00-measure-macos-noise-floor`, #1184).

This section is the record of the step. It replaces the old continuation notes. Those notes and the old
draft pull request are not on the public repository.

### Done (in the public tree)

| Part | Result | Command |
| --- | --- | --- |
| Workspace, toolchain pin, `cargo xtask` alias | in place | `cargo xtask migration self-test` |
| Paired verdict (`baseline_verdict.rs`) | 8 of 8 synthetic controls pass; an empty check suite is refused | `cargo xtask migration self-test` |
| Trial planner (`trial_plan.rs`) | 6 of 6 controls pass | `cargo xtask migration self-test` |
| Planted slow path (`decide::controls`) | 3 of 3 self-test controls (3x CPU holds with `cpu-regressed`, 2x RSS holds with `rss-regressed`, equal cost activates); each slow control fails an always-activate harness, and the equal-cost control fails an always-hold harness; 3 end-to-end controls on real `rust-03` records (slow CPU and 512 MiB candidates pass `verify`, and `decide` holds them; an equal-cost candidate gets no resource reason). See "Planted slow-path controls" | `cargo xtask migration self-test`; `cargo test -p careerbrew-xtask --test measure --test decide` |
| Direct-path inventory | 0 unassigned tracked direct paths; 4 negative controls (removed, duplicated, untracked row, broken CSV field) refused; runs in the normal gate | `cargo xtask migration inventory --check` |
| Embedded anchors | the reviewed sites match staged source; a missing or repeated anchor is refused | `cargo xtask migration inventory --embedded-check` |
| Embedded sites and entry points | 191 discovered sites assigned (123 embedded lines, 27 agent skills, 17 workflow runs, 8 npm scripts, 7 agent commands, 4 lefthook runs, 3 git hooks, 1 agent hook, 1 console script); 13 controls (each kind found and prose skipped, full pass, unassigned planted site, removed site, duplicate row and bad task, unlisted real interpreter forms, tool flags skipped, a repeated identical line, YAML run blocks, skill directories and flow lists, malformed entry-point files, non-UTF-8 files, list rows as manifest rows) in `xtask/src/sites_tests.rs`; runs in the normal gate inside `inventory --check` | `cargo xtask migration inventory --sites-check` |
| Toolchain identity probe | 7 cases (valid, release mismatch, malformed identity, missing driver, outside symlink, exact token, bounded scan) | `cargo test -p careerbrew-xtask toolchain_identity` |
| Action contract capture | 7 integration controls | `cargo test -p careerbrew-xtask --test capture_actions` |
| HTTP contract capture | 13 control groups; 21 request cases in each of two fresh processes | `cargo test -p careerbrew-xtask --test capture_http` |
| Data contract capture | 10 corpus cases in each of two fresh trials; 13 control groups, including a source directory symlink in bootstrap and phase controls | `cargo test -p careerbrew-xtask --test capture_data` |
| Activation manifest | three partial slices; 20 of 20 controls; zero multi-function cycles; 387 source anchors checked in the fast gate (`cargo xtask check-activation-anchors`, with planted-shift controls in `xtask/tests/activation_anchors.rs`) | `cargo xtask check-activation-anchors`; `cargo test -p careerbrew-xtask --test activation_manifest` |
| Baseline record | 1 positive control (3 test-flag runs of `rust-03` write a valid record, no local path, no overwrite with the bytes unchanged); 5 refusals (unknown step, planted oracle that exits 7, empty `CAREERBREW_HOME`, 29 runs without the test flag, relative `--out`) | `cargo test -p careerbrew-xtask --test baseline` |
| Paired measure record | 1 paired positive control (3 test-flag pairs of a `--test-candidate` script against the `rust-03` oracle write cold and warm regimes, and `orders` logs the executed order of every pair, no local path, no overwrite); 1 end-to-end control (`decide` reads a real 1-pair measure record and a real 1-run baseline record and keeps Python for `too-few-unique-pairs` and `baseline-below-protocol-minimum`, not `regime-missing`); 12 refusals (unknown step, candidate that exits 7, relative `--test-candidate`, relative `--python`, 29 pairs without the test flag, 0 pairs, relative `--out`, an existing `--out` before any run, empty `CAREERBREW_HOME`, test candidate without the test flag, old `--runs` flag, candidate change during the runs); 3 in-crate input-binding controls on a scratch copy of the inputs (a `measure.rs` or `trial_plan.rs` change, a fixture change, a candidate change) | `cargo test -p careerbrew-xtask --test measure`; `cargo test -p careerbrew-xtask --bin careerbrew-xtask measure::controls` |
| Differential verify | 1 positive control (a test candidate that runs the oracle for the CLI and HTTP contracts passes all 47 `rust-03` cases under `--test-scope full` with all seven violation counts 0, no local path, no overwrite with the bytes unchanged); 5 planted defects (a different stdout fails and names `actions-json`; the same stdout with exit 3 fails; a wrong HTTP body that also prints the canary fails `http:ping` with contract, authorization and privacy counts; an extra entry in the synthetic home gives `side_effect` 1; a missing entry gives `missing_writes` 1); 2 refusals (unknown step, relative `--out`); in-crate, an unbuilt registered `rust-03` candidate is refused | `cargo test -p careerbrew-xtask --test verify` |
| Noise floors and normalization | 6 decide controls (unmeasured floor falls back to the ratio; below-floor within and beyond the ceiling; at-floor ratio; the warm floor does not cover the cold regime; malformed floor and unknown OS refused) and the `noise-floor` measurement control; 2 verify controls (`synthetic-home` normalizes the CLI stdout, with a candidate that serves the Python HTTP driver; an unregistered repo-root path is refused). the `rust-03` Linux floor is `measured` (run 50804386091); the `rust-03` macOS floor is `unmeasured` (see "Noise-floor runs") | `cargo test -p careerbrew-xtask --test decide --test verify` |
| Owned-child resources | 4 pre-registered controls: 64 MiB calibration, planted wrong unit refused, CPU burn above 0, `SIGKILL` reported as `signaled` and exit 1. 4 added after registration (marked as such): JSON shape and relative-path refusal; malformed `rusage` fields refused (from draft #64); idle child run through the CLI from a parent that holds 128 MiB does not inherit it; a spawn failure is exit 3 with a JSON error. 2 process-tree controls (unwaited grandchild CPU burn and 64 MiB hold). Ratios: see "Owned-child resource accounting". | `cargo test -p careerbrew-xtask --test resources` |
| Synthetic store supervisor | 16 controls for the future mixed Python and Rust store race | `cargo test -p careerbrew-xtask --test store_supervisor` |
| Local Rust readiness | Toolchain, setup, Serde and role checks | `heavy-run cargo test -p careerbrew-xtask --test offline_doctor` |
| Linux observer | one qualified trial on one Linux/arm64 tuple: 5 of 5 event classes, the incomplete (no-follow) trace refused, both real fault controls passed, owned containers absent after cleanup | `heavy-run --exclusive cargo xtask migration observer-probe --image <id>` |

Component experiments, built early as an explicit build-order exception. They
are **component parity only** and switch nothing:

- **Vault codec:** 24 of 24 cross-language round trips; 12 plaintext cases
  pass through; 13 invalid tokens refused; a tampered token refused. A bounded
  base64 parity set agrees on 1,036 of 1,036 decisions, with 4 tampered tokens
  refused. Finite cases do not prove every token spelling.
- **Hash experiment:** 40 of 40 supported cases match in bytes and digest;
  7 of 7 unsupported inputs refused; a planted wrong serializer fails.

### Failed or not proved

- The observer result qualifies only the registered synthetic observer and its
  inputs. It does not qualify app parity, CPU or RSS, other platforms, or the
  full harness. A first offline image build failed (the pinned `strace`
  package was not in the cache); a separate network-enabled preparation then
  built the image. Raw receipts stay local and are not in the repository.
- Whole-process-tree resource collection is calibrated on one hosted run
  (44099007218: macOS 0.996x, Linux 0.972x; a second run is pending; see "Process-tree resource accounting"
  below). It counts descendants that stay in the child's process group. Hosted
  Ubuntu could not create a delegated cgroup v2: PR 192's run 44718131412
  recorded `method=subreaper-wait4 escaped_cpu_us=0 supported=false`. The
  pre-registered pivot therefore marks escapee CPU accounting unsupported on
  hosted Ubuntu and keeps the group-only fallback. A delegated cgroup on
  another Linux host may count a `setsid` or `setpgid` descendant's CPU, but
  that path has no hosted qualification. macOS still misses escapee CPU, and
  no OS counts escapee peak RSS.
- One full local gate on the old draft failed one owned-process cleanup test
  (all others passed). Its cause was never found. A later fast gate passed
  without explaining it. The hosted gate on `main` is green today; treat any
  repeat as a real failure and read its log. Not a gate item: no task until it
  repeats.
- A nonempty check label does not prove that a test ran. The future collector
  must bind that evidence. Not a rust-00 gate item: each port step's `verify`
  record names its checks, and binding them to executed tests is work for the
  collector those steps use.
- Embedded-code discovery is done (`inventory --sites-check`). Process
  observation of what a run really starts is open (task
  `rust-00-inventory-process-observation`). Slice 1 (2026-11-20) adds the
  comparison step: `cargo xtask migration inventory --exec-check <trace-file>
  --root <dir>` reads one absolute exec target per line, counts a target under
  `--root` that is an inventory row as assigned and one outside it as external,
  and prints every other target as unassigned (exit 1; refused input exit 2).
  A relative target or one with a `.` or `..` part counts as unassigned.
  Slice 2 (2026-11-21) adds strict extraction of successful `execve` targets
  from complete fixed-protocol traces. The positive observer receipt records
  them as `observation.exec_targets`; failed executions start no process, and
  malformed or unsupported records refuse the whole observation. Offline replay
  of the byte-pinned v7 fixture extracts `/usr/local/bin/python` and compares it
  as one external target with 0 unassigned. Controls also map a listed `/work`
  script and report a planted unlisted script. No live gate-story trace has run:
  the 0-unassigned result covers only the registered synthetic replay, not the
  task's full story hypothesis.

### Gate story exec observation (#316, pre-registered 2026-12-21)

- **Hypothesis**: The Linux story trace makes executable inventory gaps
  visible. Every in-checkout target from the gate stories has an inventory
  row, and the planted unlisted executable appears in the unassigned report.
- **Measurement**: Run `scripts/e2e.sh` with and without descendant-following
  Linux `strace` in the same synthetic checkout. Compare the traced targets
  to the staged inventory. Run the same comparison on a planted exec.
- **Success**: 0 unassigned targets in the observed stories and exactly 1 in
  the planted control.
- **Pivot**: If the traced story run takes more than 3 times the untraced
  story run, trace only US-04, US-13 and US-25. Label that result partial.
- **Anchor**: Issue #316,
  [strace(1)](https://man7.org/linux/man-pages/man1/strace.1.html),
  Basili, Caldiera and Rombach (1994), Goal Question Metric.

Run this after release of the observer run, in a disposable Linux checkout
prepared with the gate's dependencies. Use synthetic data and an isolated
home. Keep owner data, credentials, host mounts and network access out of the
run. Work from the checkout root and record the revision and `strace -V`.
Keep trace files and logs in the disposable checkout.

```bash
set -euo pipefail
unset E2E_SHARD E2E_COLD
root=$(pwd -P)
mkdir -p "$root/.metrics"
out=$(mktemp -d "$root/.metrics/story-exec.XXXXXXXX")
trace_exec() {
  strace -f --seccomp-bpf -xx -s 4096 -e trace=execve,execveat \
    -e signal=none -e verbose=none -o "$1" "${@:2}"
}
time bash "$root/scripts/e2e.sh"
time trace_exec "$out/full.trace" bash "$root/scripts/e2e.sh"
```

Both story runs must pass. Measure wall time with the same dependency state
and job count. Use
`heavy-run --exclusive` for the timing session if the shared queue manages
the runner. If the ratio exceeds 3, replace the full trace in the comparison
with a new capture of this fixed sample:

```bash
trace_exec "$out/sample.trace" bash -ec '
  for story in us-04-strategy us-13-privacy us-25-day-plan; do
    bash "$1/tests/e2e/$story.sh"
  done
' _ "$root"
```

Set `trace` to `"$out/sample.trace"` if you used the fixed sample. Then run
the comparison:

```bash
trace=${trace:-"$out/full.trace"}
cargo xtask migration inventory --story-exec-check "$trace" --root "$root"
```

Expect a count for assigned, external and unassigned targets. A gap exits
1 and names each unassigned target. A malformed, incomplete or empty trace
exits 2. A relative pathname or an execution by file descriptor without a
pathname stays unassigned. The check compares syscall pathnames. It does not
follow symlinks or infer the interpreter a script's shebang starts inside
the kernel.

Run a negative control in the same checkout:

```bash
printf '#!/bin/sh\nexit 0\n' > "$out/planted.sh"
chmod +x "$out/planted.sh"
trace_exec "$out/control.trace" "$out/planted.sh"
status=0
cargo xtask migration inventory --story-exec-check "$out/control.trace" \
  --root "$root" || status=$?
test "$status" -eq 1
```

Confirm the control prints exactly 1 unassigned target and that it names the
planted script. Record the baseline and traced times, the ratio, the observed
scope and the three comparison counts. A partial observation covers only the
three named stories.

### Owned-child resource accounting (pre-registered 2026-11-16)

Registered before the code. Scope: one owned child, reaped with `wait4`.
Grandchildren are **not qualified** by this part.

- **Hypothesis:** `cargo xtask migration resources --cmd <absolute-path>`
  reports the child's user and system CPU time and its peak RSS in bytes on
  macOS and Linux. The raw `ru_maxrss` unit differs: bytes on Darwin, KiB on
  Linux. With the right unit, a child that allocates and touches 64 MiB shows
  a peak RSS 64 MiB above an idle child of the same binary, within tolerance.
- **Measurement:** the hosted gate runs `cargo test --all`, which includes
  `cargo test -p careerbrew-xtask --test resources` on `ubuntu-24.04` and
  `macos-15`. Four controls:
  1. a 64 MiB allocation child: the RSS delta over an idle child is in range;
  2. a CPU-burn child: user plus system CPU time is above 0;
  3. a child killed by `SIGKILL`: reported as `signaled`, exit 1, never a pass;
  4. a planted wrong unit (the other OS's unit applied to the same raw value):
     the calibration check must refuse it.
- **Success:** all 4 controls pass on both hosted OSes. The calibration delta
  is between 0.75x and 1.5x of 64 MiB (48 to 96 MiB) on each OS.
- **Pivot:** if the delta falls outside 0.5x to 2x on either OS in two hosted
  runs, `wait4` `ru_maxrss` is not a usable RSS source there. Then stop and
  read `/proc/<pid>/status` (Linux) or `proc_pid_rusage` (macOS) instead.
- **Anchor:** POSIX `getrusage`/`wait4` (IEEE Std 1003.1-2017); Linux
  `getrusage(2)` ("ru_maxrss ... in kilobytes"); Darwin `getrusage(2)`
  (bytes). Measurement method: Kalibera and Jones 2013, "Rigorous
  Benchmarking in Reasonable Time" (ISMM).

Observed (filled from hosted CI logs, `calibration` and `inheritance` lines):

- macOS local debug build: delta 1.000x (67,125,248 of 67,108,864 bytes), 3 of 3 runs.
- Hosted `macos-15` (run 44001512071): idle 1,359,872, loaded 68,485,120,
  delta 67,125,248 bytes, ratio 1.000.
- Hosted `ubuntu-24.04` (same run): idle 3,481,600, loaded 69,201,920,
  delta 65,720,320 bytes, ratio 0.979.
- Parent inheritance, from a test parent that holds 128 MiB: on Linux a
  child spawned directly reports the parent's peak (137,568,256 bytes,
  `rss_may_include_parent: true`); the same idle child run through the
  `resources` CLI reports 4,104,192 bytes. macOS does not inherit
  (1,359,872 bytes both ways). So the qualified path is the CLI, from a small
  parent; a direct in-process call on Linux reports a floor, flagged as such.
- Hosted run 44099007218 (PR 115): `macos-15` idle 1,458,176, loaded
  68,534,272, delta 67,076,096 bytes, ratio 1.000; `ubuntu-24.04` idle
  4,218,880, loaded 69,193,728, delta 64,974,848 bytes, ratio 0.968. Both OSes
  are inside 0.75x to 1.5x in two hosted runs, so the pivot does not apply.
- The gate step runs `cargo test --all` without `--nocapture` (the gate's
  frozen tool contract, `G03` in `xtask/tests/support/gate_primary.rs`, refuses
  extra arguments). So the tests also append each `calibration`,
  `inheritance` and `tree calibration` line to the file that
  `CAREERBREW_RESOURCES_RECORD` names. The hosted gate sets it, and its
  "Resource calibration and US-58 timing lines" step prints the file to the job
  log and the job summary: `gh run view --job <native-job-id> --log | rg calibration`.

### Process-tree resource accounting (pre-registered 2026-11-17)

Registered before the code. Scope: the owned child and every descendant that
stays in the child's process group. The owned-child fields and their
calibration above stay unchanged; the tree adds `descendants`,
`tree_user_cpu_us`, `tree_system_cpu_us`, `tree_max_rss_bytes` (the largest
peak of any one process, not a sum) and `tree_method`.

- **Method:** the child starts in its own process group. Linux: the measuring
  process sets `PR_SET_CHILD_SUBREAPER`, so orphans come back to it, and it
  reaps the group with `wait4(-pgid)`; on `ECHILD` it keeps waiting while
  `kill(-pgid, 0)` finds a member (see "Member whose parent left the group"
  below). macOS has no subreaper:
  it samples each group member with `proc_pid_rusage` (`RUSAGE_INFO_V4`,
  Mach ticks converted with `mach_timebase_info`) every 2 ms until the group
  is empty. A descendant's peak is
  `max(ri_lifetime_max_phys_footprint, ri_resident_size)`. Sampling can miss
  the last CPU slice and a process shorter than one interval. A descendant
  that never exits keeps the command waiting.
- **Hypothesis:** a child that starts a grandchild and exits without waiting
  shows the grandchild's 64 MiB allocation and its CPU burn in the tree
  fields, where the owned-child collector shows about 0.
- **Measurement:** `cargo test -p careerbrew-xtask --test resources` on hosted
  `ubuntu-24.04` and `macos-15`, two added controls:
  1. `orphan burn 300`: tree CPU at least 100 ms above the child's CPU;
  2. `orphan hold <bytes> 200`: the tree peak delta against `orphan hold 0
     200` passes the same 0.75x to 1.5x calibration.
- **Success:** both controls and the existing controls pass on both OSes.
- **Pivot:** if either OS falls outside 0.5x to 2x in two hosted runs, mark
  tree accounting unsupported there and require measured commands to wait
  for their own children.
- **Anchor:** POSIX `getrusage`/`wait4` (IEEE Std 1003.1-2017); Linux
  `prctl(2)` `PR_SET_CHILD_SUBREAPER`; Darwin `proc_pid_rusage`; Kalibera and
  Jones 2013 (ISMM).

Observed (hosted run 44099007218, PR 115, `tree calibration` lines):

- `macos-15`, method `sampled-proc-pid-rusage`: delta 66,846,720 bytes,
  ratio 0.996.
- `ubuntu-24.04`, method `subreaper-wait4`: delta 65,200,128 bytes, ratio
  0.972.
- Both inside 0.75x to 1.5x, and the grandchild CPU control passed on both,
  so the pivot does not apply. One hosted run so far; the pivot needs two
  runs outside 0.5x to 2x, and every gate run now prints the line.

Review gaps closed (PR 113 review):

- **Mixed peak metric (macOS).** The JSON field `tree_rss_metric` names what
  `tree_max_rss_bytes` compares. macOS:
  `child=ru_maxrss;descendants=max(lifetime_phys_footprint,resident_size)`,
  because no lifetime resident peak exists for another process. Linux:
  `child=ru_maxrss;descendants=ru_maxrss`. Control:
  `the_tree_peak_names_the_metric_of_each_part`.
- **Member whose parent left the group (Linux).** When `wait4(-pgid)` says
  `ECHILD`, the collector checks the group with `kill(-pgid, 0)` and keeps
  waiting while a member lives; that member comes back to the subreaper when
  its parent exits. The parent that left the group is not counted. It is reaped
  only when the invocation's cgroup observed its PID. The fallback does not use
  `waitid(P_ALL)`: it cannot distinguish that parent from an unrelated direct
  child owned by a parallel invocation, so an unproved parent can stay waitable
  until the measuring process exits. Any
  `kill` error other than `ESRCH` is an error, not an empty group. If that
  parent never exits (a daemon), the call polls every 2 ms forever. Control
  (Linux only): `a_member_whose_parent_left_the_group_is_counted`.
  Unsupported targets report `tree_rss_metric` `unsupported`.
  Control: `a_member_whose_parent_left_the_group_is_counted` (fixture mode
  `split 500 burn 300`).

### Escapees: cgroup v2 CPU scope (pre-registered 2026-11-20)

Registered before the hosted run. Scope: Linux tree CPU only.

- **Method:** before the spawn, the measuring process creates
  `careerbrew-measure-<pid>-<n>` under its own cgroup (from
  `/proc/self/cgroup`, line `0::`). The child writes `0` to its
  `cgroup.procs` between fork and exec. If the cgroup cannot be created or
  joined, the child never ran and the call spawns again without it (the old
  method; `tree_method` stays `subreaper-wait4`). With the cgroup, after the
  group is reaped the call waits for `populated 0` in `cgroup.events`, reaps
  each pid it saw in `cgroup.procs`, reads `user_usec` and `system_usec`
  from `cpu.stat`, subtracts the child's own CPU, and keeps the larger of
  that and the group sum. Then it removes the empty cgroup. `tree_method` is
  `cgroup-v2-cpu+subreaper-wait4`. Peak RSS stays per process: `memory.peak`
  needs the memory controller, and a cgroup that holds processes cannot
  enable it for its children. A descendant that never exits keeps the call
  waiting, as before.
- **Hypothesis:** a grandchild that calls `setsid` and burns 300 ms of CPU
  is counted within 0.75x to 1.5x, where the group method reports about 0.
- **Measurement:** `cargo test -p careerbrew-xtask --test resources` on
  hosted `gate (ubuntu-24.04)`, control
  `a_descendant_that_calls_setsid_is_counted_by_the_cgroup` (fixture mode
  `escape burn 300`). It records `escapee ...: method=... escaped_cpu_us=...
  supported=...` in the resources record.
- **Success:** `supported=true` and 225,000 to 450,000 us, with all other
  controls passing.
- **Pivot:** if the hosted record says `supported=false` (no delegated
  cgroup), mark escapee accounting unsupported on hosted runners, keep the
  fallback, and stop.
- **Anchor:** Linux cgroup v2 (`cgroup.procs`, `cgroup.events`, `cpu.stat`);
  Kalibera and Jones 2013 (ISMM).

Observed (hosted run 44718131412, PR 192 at `99ef5535`, native Ubuntu job
136226651307):

```text
escapee "linux": method=subreaper-wait4 escaped_cpu_us=0 supported=false
```

All 15 resource tests passed, but the positive 225,000 to 450,000 us control
did not run. A green capability-conditional test is not qualification. This
record meets the pivot: escapee CPU accounting is **unsupported on hosted
Ubuntu**. The group-only fallback stays, and this investigation stops without
changing collector behavior or production activation. The exact-PID ownership
rule and unrelated-child waitability control above stay unchanged.

Final `rust-05` timing on hosted Ubuntu must therefore read `tree_*` as the
owned child plus counted process-group members only. It must not claim CPU or
peak RSS from descendants that leave the group. A workload that needs those
escapees remains unqualified for whole-tree accounting.

### Noise floors and normalization rules (pre-registered 2026-11-17)

Registered before the code, with its controls, for "Next" item 4.

**Hypothesis.** A registered floor per step and OS lets `decide` judge a tiny
baseline by an absolute ceiling instead of a ratio that noise can break. A
registered rule per case lets `verify` compare outputs that hold a fresh
synthetic path, and refuses any other local path.

**Noise floor registry** (`xtask/src/noise_floor.rs`). One entry per step and
OS (`macos`, `linux`). Each entry is `unmeasured`, or `measured` with CPU floor
and ceiling (us), RSS floor and ceiling (bytes), the method and the record it
came from. The OS is the baseline record's `os`; another OS is refused.

- Measured: below the floor, the candidate must be at or under the ceiling.
  At or above it, the 1.10 ratio applies (`baseline_verdict::within_limit`).
- Unmeasured: every case uses the 1.10 ratio. This is stricter, never looser,
  so a missing floor can hold a step but never activate one.
- The record says `noise_floor` (`measured`, `unmeasured` or
  `test-override`), `noise_floor_os` and `test_noise_floor`.
- Test-only: `--test-noise-floor <absolute-file>` gives the four numbers.
- How a floor is measured: `cargo xtask migration noise-floor --baseline <file>`
  reads one baseline record (30 or more samples, clean tree). Noise is the
  width of the bootstrap 95% interval of the statistic `decide` judges (CPU:
  nearest-rank p95 of `tree_cpu_us`; RSS: maximum of `tree_max_rss_bytes`).
  Each resample draws 30 values, the sample count of a decision, from a fixed
  seed. Floor = 10 x noise, so the 10% margin is at least the noise. Ceiling =
  floor x 1.10, so the two rules meet at the floor. The proposal is
  `registrable` only when each floor is at or under the baseline's own
  statistic: a floor above the oracle's cost means the ratio never applies at
  that cost, so it stays `unmeasured`. The first method (10 x the nearest-rank
  p95 minus p5 of single samples) is retired: its floors were larger than the
  whole oracle cost.
- `rust-03` is `measured` on Linux and `unmeasured` on macOS (2026-12-21,
  run 50804386091 of `.github/workflows/noise-floor.yml`; the 2026-12-23 run
  51288566183 keeps macOS `unmeasured`; two 100-run baselines per OS; see
  "Noise-floor runs"). Every other step is `unmeasured`.

**Normalization registry** (`xtask/src/normalize.rs`). One list of rule ids
per step and case. Rules apply to both sides before the compare. One rule
today: `synthetic-home` replaces the side's `CAREERBREW_HOME` (raw and
canonical) with `<home>`. Registered: every `rust-03` CLI case:
`synthetic-home`. After the rules, a stdout that still holds a local path (the
repo root, the side's scratch folder, or the caller's `HOME`) refuses verify
with no record. Test-only: `--test-oracle <absolute-path>` runs a script in
place of the Python oracle; the record says `test_oracle`.

**Controls** (registered before the code):

| Control | Expected |
| --- | --- |
| unmeasured floor, candidate 1,500 us on B 1,000 us (activates under the test floor below) | `keep-python`, `cpu-regressed`, `noise_floor: unmeasured`, limits all 0, `sources_sha256` set |
| B 1,000 us below a 2,000 us floor, candidate 1,500 us, ceiling 1,600 us | `activate` |
| same floor, candidate 1,601 us | `keep-python`, `cpu-regressed` |
| B at the floor, candidate 1,101 us / 1,100 us | hold / activate (ratio) |
| floor file missing a field; baseline OS `plan9` | refused, exit 2, no record |
| `noise-floor` on 30 samples 1,000..1,029 us (bootstrap method, added with #309) | same proposal on a second run; floor 1..290, ceiling = floor x 1.10; oracle p95 1,028, RSS maximum 50,290; `registrable` true |
| `noise-floor` on flat samples; on 28 samples at 1 us plus 2 at 1,000 us (added with #309) | floor 0, `registrable` true; floor above the oracle p95, `registrable` false |
| oracle and candidate print their own home | pass after `synthetic-home` |
| oracle and candidate print the repo root | refused, exit 1, no record |
| measure record from another OS, or with no `os` (added after review) | refused, exit 2, no record |
| test floor record (added after review) | `noise_floor_limits` equals the floor file |
| `noise-floor` on another cache state or `runs` 31 (added after review) | refused, exit 2 |

**Measurement:** `cargo test -p careerbrew-xtask --test decide --test verify`
on the hosted gate. **Success:** 11 of 11 controls pass (8 pre-registered, 3 added after review) and the earlier decide
and verify controls stay green. **Pivot:** if a real floor from two hosted
baselines differs by more than 3x between runs on one OS, the p95-p5 method
is too noisy; switch to a bootstrap interval before registering numbers.
(Done for #309: the p95-p5 floors were above the oracle cost, so the method
was replaced; see "Noise-floor runs" for the results.)
**Anchor:** Kalibera and Jones 2013 (variation and minimum effect size).

### Planted slow-path controls (pre-registered 2026-11-18)

Registered before the code, with its controls, for "Next" item 5.

**Hypothesis.** A candidate that prints the oracle's exact output but costs
far more CPU or memory passes `verify` and still gets `keep-python` from
`decide`. An equal-cost candidate gets no resource reason. So the decide step
holds a slow path on its own, not only through the output compare.

**Controls, end to end** (real `baseline`, `verify`, `measure --pairs` and
`decide` records on `rust-03`, test flags, 3 runs and 3 pairs; in
`xtask/tests/measure.rs`). Each candidate runs the real Python oracle:

| Candidate | Expected |
| --- | --- |
| slow CPU: runs the oracle 3 times, prints once (about 3x CPU) | `verify` passes; `decide` `keep-python` with `cpu-regressed` |
| big memory: a child holds 512 MiB, then the oracle | `verify` passes; `decide` `keep-python` with `rss-regressed` |
| equal cost: `exec` of the oracle | `verify` passes; no `cpu-regressed` and no `rss-regressed` |

`decide` reads the real `verify` record, with its `checks` and `violations`,
so each run proves the whole baseline, verify, measure and decide chain. A test
candidate gets no arguments from `measure`, so each candidate names
`actions --json` itself.

With test flags, every verdict also holds `too-few-unique-pairs` and
`baseline-below-protocol-minimum`, so the equal-cost run cannot activate end
to end. Activation of an equal-cost candidate is proved in the self-test on
synthetic records of 30 samples and pairs.

The equal-cost run passes `decide` a test noise floor above every sample,
with an absolute limit of 3x the baseline. A hosted runner can swing CPU
time by more than 10% between the baseline and the measure runs, so the
1.10 ratio would make this run a coin flip, not a check. The 3x limit still
holds a real slow path. The slow CPU and 512 MiB runs keep the live 1.10
ratio.

**Controls, self-test** (`decide::controls`, joined to
`cargo xtask migration self-test`): on synthetic 30-sample records, a 3x CPU
candidate holds with `cpu-regressed`, a 2x RSS candidate holds with
`rss-regressed`, and an equal-cost candidate activates. A harness that
accepts each slow path must fail its control: a unit test runs each control
against an always-`activate` harness and expects it to fail, and the
equal-cost control runs against an always-`keep-python` harness and expects
it to fail. The controls pass a fixed zero noise floor, so they prove the
1.10 ratio whatever floor the registry holds for `rust-03` later.
`tests/decide.rs` runs `migration self-test` and expects 24 controls
(8 paired verdict, 6 trial planner, 3 decide, 7 vector step: 5 compare, a
planted home write and the step registry).

**Measurement:** `cargo test -p careerbrew-xtask --test measure --test decide`
and `cargo test -p careerbrew-xtask --bin careerbrew-xtask decide::controls`
on the hosted gate. **Success:** 3 of 3 end-to-end controls and 3 of 3
self-test controls pass, and the always-accept and always-hold runs fail. **Pivot:** if the
equal-cost end-to-end run shows `cpu-regressed` in 2 or more hosted runs, a
3-sample p95 is too noisy for this check; `decide` now compares each
regime against its own paired oracle samples, so judge it by those.
**Anchor:** Kalibera and Jones 2013 (variation and minimum effect size);
Jia and Harman 2011 (planted faults prove a check can fail).

### Next, in order

`rust-00` is done. Its follow-ups run beside the next steps:

1. `rust-01`: prove maintained dependency and data interoperability.
2. `rust-03` is active ([verdict](#rust-03-verdict)). Next: `rust-04`, and
   the real `rust-03` noise floors from hosted baselines (task
   `rust-00-measure-noise-floors`).
3. Follow-up that does not block a step: `rust-00-inventory-process-observation`.

## Every module has an owner step

Each file below has exactly one owner step. The owner step ports it, or (for a
data file or a kept TypeScript file) keeps it valid when its step changes the
code around it.

The mail scan pagination and cutoff tests in `tests/unit/test_issue_804.py`
belong to the `rust-27a` shared test harness.

**Count: 955 files mapped of 955 files in scope (100%).** Generated on
2026-11-15 from `git ls-files` at `ecbbb7fc`.

How the owner is chosen (first match wins):

1. **Inventory row with a task** (738 files). The [code inventory](plans/2026-11-01-rust-code-inventory.csv)
   is the reviewed source map, and it wins. Cross-check: all 738 inventory rows
   with a task are tracked files, and no inventory row names a missing file.
2. **Server-facing web files** (11 files). They stay TypeScript. `rust-25` keeps
   the API contract, the dev proxy and the backend launchers in the Playwright
   configs and fixtures working. `rust-26` updates the start-command text in
   `web/src/act.ts` and its tests.
3. **Path rules** (206 files: data, fixtures and build files that the inventory
   does not list):

   | Path | Owner |
   | --- | --- |
   | `docs/plans/` (the kept data files), `crates/vault/`, `experiments/hash/`, `xtask/` (fixtures and manifests) | `rust-00` |
   | `tests/fixtures/http/login.microsoftonline.com/`, `tests/fixtures/plugin-*`, `.env.example` | `rust-07` |
   | `tests/fixtures/http/` (other hosts), `tests/fixtures/calendar/` | `rust-08` |
   | `tests/fixtures/projects/` | `rust-09` |
   | `tests/fixtures/http/feed/`, `tests/fixtures/http/team-feed*/`, `tests/fixtures/feed/`, `tests/fixtures/transcripts/` | `rust-13` |
   | `tests/fixtures/live/`, `tests/fixtures/notifier/` | `rust-14` |
   | `tests/fixtures/pm-promise-outcomes/` | `rust-17` |
   | `tests/fixtures/standup/` | `rust-18` |
   | `tests/fixtures/notion-bundle/`, `tests/fixtures/public-cards/` | `rust-20` |
   | `tests/fixtures/exercises/` | `rust-22` |
   | `tests/fixtures/voice/`, `config/models.yaml` | `rust-23` |
   | `commands/`, `Agentfile.yaml` | `rust-26` |
   | `evals/` (cases, rubric, README), `tests/` (other), `scripts/`, `hooks/`, `.github/workflows/`, `lefthook.yml`, `INSTALL.md`, `tests/fixtures/claims/` | `rust-27` (files only: see [Test files](#test-files-the-file-and-its-assertions-have-different-owners)) |
   | `pyproject.toml`, `uv.lock`, `.python-version`, `src/careerbrew/py.typed` | `rust-28` |

**In scope** (955 files): every tracked file under `src/careerbrew/`,
`scripts/`, `tests/`, `evals/`, `hooks/`, `xtask/`, `crates/`, `experiments/`,
`commands/` and `.github/workflows/` (770); `knowledge/exercises/` (150); the
root build files `Cargo.toml`, `Cargo.lock`, `.cargo/config.toml`,
`rust-toolchain.toml`, `pyproject.toml`, `uv.lock`, `.python-version`,
`lefthook.yml`, `INSTALL.md`, `Agentfile.yaml`, `.env.example` and
`config/models.yaml` (12); the 12 data files in `docs/plans/` that
`config/public-release-exclude.txt` keeps in the public tree with a `!` line
(12); and the 11 server-facing web files.

**Out of scope, no step** (they stay as they are):

- The rest of `web/` (571 files, including the visual-test pictures): the UI
  stays TypeScript. The browser and visual tests are regression coverage for
  every step.
- Declarative data and docs: `skills/`, `prompts/`, `knowledge/` (except
  `exercises/`), `config/` (except `models.yaml`), `profile/`, `docs/`. A step
  that changes a command updates the command lines in them (`rust-26` for
  skills and commands, `rust-27` for inline shell in docs).

**Check the count:**

```sh
git ls-files src/careerbrew scripts tests evals hooks xtask crates experiments commands .github/workflows | wc -l   # 770
git ls-files knowledge/exercises | wc -l                                                                            # 150
git ls-files docs/plans | wc -l                                                                                     # 12
```

A new file in scope needs a row: an inventory row for code (see the
[source-map refresh rule](#source-map-refresh-rule)), or a path rule above for
data. Then regenerate this list.

### The kept data files in `docs/plans/`

The public tree leaves out `docs/plans/`, except these 12 data files. All 12
belong to `rust-00`, because the `rust-00` harness reads each one. A step that
changes the code they describe updates them in the same pull request.

| File | Read by | What it holds |
| --- | --- | --- |
| [code inventory](plans/2026-11-01-rust-code-inventory.csv) and its [fragments](plans/rust-inventory.d/README.md) | `xtask/src/inventory.rs` | path, disposition, owner task and reason for each executable file |
| [activation manifest](plans/2026-11-04-rust-activation-manifest.tsv) | `xtask/tests/activation_manifest.rs`, `cargo xtask check-activation-anchors` | config, vault, approvals and role call graph rows; each anchor is an offset from the declaration of its function, so only an edit inside that function changes a row and parallel pull requests do not conflict (issue #934) |
| [activation providers](plans/2026-11-04-rust-activation-providers.tsv) | `xtask/tests/activation_manifest.rs`, `cargo xtask check-activation-anchors` | changes, strategy, tutor and teacher call graph rows |
| [activation workday](plans/2026-11-04-rust-activation-workday.tsv) | `xtask/tests/activation_manifest.rs`, `cargo xtask check-activation-anchors` | work-day start, end, clock and watcher call graph rows |
| [embedded anchors](plans/2026-11-04-rust-embedded-anchors.csv) | `xtask/src/inventory.rs` | each embedded script, with its owner task and source anchor |
| [embedded sites](plans/2026-11-17-rust-embedded-sites.csv) | `xtask/src/sites.rs` | each discovered embedded code line and generated entry point, with its kind, key and owner task |
| [DATA bootstrap schema](plans/2026-11-05-rust-data-bootstrap-schema.json) | `xtask/src/capture_data.rs` | the DATA capture start-up contract |
| [DATA fault schema](plans/2026-11-05-rust-data-fault-schema.json) | `xtask/src/capture_data.rs` | the reached-stage record of the synthetic fault protocol |
| [DATA fixture v1](plans/2026-11-05-rust-data-fixture-v1.json) | `xtask/src/capture_data.rs`, `xtask/tests/capture_data.rs` | the synthetic DATA fixture |
| [DATA phase schema](plans/2026-11-05-rust-data-phase-schema.json) | `xtask/src/capture_data.rs`, `xtask/tests/capture_data.rs` | the DATA capture phases |
| [DATA value schema](plans/2026-11-05-rust-data-value-schema.json) | `xtask/src/capture_data.rs`, `xtask/tests/capture_data.rs` | the DATA value shapes |
| [promise action delta](plans/2026-11-08-promise-action-delta.json) | `xtask/src/capture_actions.rs`, `xtask/tests/support/http_controls.rs` | the expected action change for the promise commands |
| [rules action delta](plans/2026-11-08-rules-action-delta.json) | `xtask/src/capture_actions.rs`, `xtask/tests/support/http_controls.rs` | the expected action change for the rules commands |

### Test files: the file and its assertions have different owners

The inventory assigns every test file to `rust-27`. That row stays. It names
the owner of the **file**: the shared harness that runs it, and the deletion of
the empty Python file at the end. The **assertions** in a test file port with
the capability they check:

- A domain step ports the assertions for its capability into native tests in
  the same pull request as the code. It never defers them to `rust-27`.
- `rust-27` owns only the shared harness (`conftest.py`, `lib.sh`, the fakes,
  fixture servers and runners) and the assertions that no domain step owns.
- First assignment (generated at `ecbbb7fc`, columns in the table below):
  - A unit or safety test goes to the **latest** domain step that owns a
    `careerbrew` module it imports.
  - An e2e story goes to the latest domain step that owns a CLI handler it
    runs (`cb <command>`).
  - "Latest" is the first step at which every module the test touches is
    native, so the test can run against native code there.
  - A test with no domain module stays with `rust-27`.
- The step confirms its list when it starts. A move to another step is a plan
  change on this page.

### CLI handlers: `cli.py` is split across the steps

`cli.py` holds 168 `cmd_*` handlers. Its inventory row names `rust-26`. That
row stays, but it means the **dispatcher**, not the handlers:

- Each domain step ports the CLI handlers of its own capability. A handler goes
  to the latest domain step that owns a module it calls (generated at
  `ecbbb7fc`; column in the table below).
- When the step's [activation closure](#build-order-versus-production-activation)
  is native, the generated Python dispatch (`rust-03`) routes those commands to
  the native binary. The domain step switches its own commands. It does not
  wait for `rust-26`.
- `rust-26` owns only argument parsing, the dispatcher, the action registry
  wiring and the final switch of the default entry point.

### Files per step

The table records the original assignments. The lists below track retirements.

| Step | Files it owns | CLI handlers it ports | Test files whose assertions it ports |
| --- | --- | --- | --- |
| [`rust-00`](#rust-00-build-the-baseline-harness-and-complete-code-inventory) | 72 | 0 | 0 |
| [`rust-01`](#rust-01-prove-maintained-dependency-and-data-interoperability) | 0 | 0 | 0 |
| [`rust-02`](#rust-02-port-pure-setting-schemas-paths-clocks-and-hashes) | 3 | 1 | 4 |
| [`rust-03`](#rust-03-introduce-the-native-cli-and-one-read-only-pilot) | 2 | 1 | 1 |
| [`rust-04`](#rust-04-port-privacy-policy-and-approval-enforcement) | 3 | 8 | 4 |
| [`rust-05`](#rust-05-port-encrypted-storage-and-transaction-locks) | 5 | 2 | 1 |
| [`rust-06`](#rust-06-port-backup-restore-and-cross-machine-sync) | 2 | 7 | 6 |
| [`rust-07`](#rust-07-port-plugin-machine-and-account-setup) | 22 | 11 | 9 |
| [`rust-08`](#rust-08-port-http-sources-calendar-and-mail) | 52 | 1 | 5 |
| [`rust-09`](#rust-09-port-projects-priorities-and-promises) | 9 | 4 | 2 |
| [`rust-10`](#rust-10-port-sessions-claims-agents-and-reply-drafts) | 4 | 6 | 5 |
| [`rust-11`](#rust-11-port-project-imports-exact-source-links-and-memory-sync) | 3 | 0 | 6 |
| [`rust-12`](#rust-12-port-project-learning-replay-tours-and-explainers) | 6 | 14 | 5 |
| [`rust-13`](#rust-13-port-feed-ingestion-and-transcript-normalization) | 23 | 2 | 7 |
| [`rust-14`](#rust-14-port-live-listening-review-asks-and-notifications) | 11 | 3 | 5 |
| [`rust-15`](#rust-15-port-canonical-work-day-records-and-questions) | 5 | 1 | 2 |
| [`rust-16`](#rust-16-port-work-day-execution-scheduling-and-watch-loops) | 7 | 7 | 14 |
| [`rust-17`](#rust-17-port-daily-planning-results-and-pm-learning) | 12 | 14 | 25 |
| [`rust-18`](#rust-18-port-evidence-promotion-standup-and-work-profiles) | 7 | 9 | 24 |
| [`rust-19`](#rust-19-port-job-search-interview-prep-and-public-research) | 5 | 12 | 11 |
| [`rust-20`](#rust-20-port-flashcards-fsrs-and-notion-import) | 12 | 11 | 7 |
| [`rust-21`](#rust-21-port-teacher-goals-practice-and-mistake-tracking) | 5 | 10 | 9 |
| [`rust-22`](#rust-22-port-exercise-execution-and-complexity-checks) | 152 | 4 | 8 |
| [`rust-23`](#rust-23-port-local-voice-model-routes-and-judge-adapters) | 6 | 1 | 9 |
| [`rust-24`](#rust-24-port-reports-metrics-checkups-and-remaining-domain-helpers) | 16 | 29 | 91 |
| [`rust-25`](#rust-25-replace-the-http-server-behind-the-unchanged-ui) | 9 | 4 | 40 |
| [`rust-26`](#rust-26-complete-native-cli-coverage-and-default-entry-point) | 12 | 0 | 0 |
| [`rust-27`](#rust-27-port-developer-tools-test-harnesses-installers-and-release-checks) | 466 | 0 | 66 |
| [`rust-28`](#rust-28-retire-the-old-implementation-and-verify-fresh-machine-releases) | 4 | 0 | 0 |
| **All steps** | **937 of 937** | **162 of 162** | **368 of 368** |

#### rust-00: Build the baseline harness and complete code inventory (72 files)

- `.cargo/` (1): `config.toml`
- `./` (3): `Cargo.lock`, `Cargo.toml`, `rust-toolchain.toml`
- `crates/vault/` (1): `Cargo.toml`
- `crates/vault/src/` (2): `lib.rs`, `main.rs`
- `docs/plans/` (13): `2026-11-01-rust-code-inventory.csv`, `2026-11-04-rust-activation-manifest.tsv`, `2026-11-04-rust-activation-providers.tsv`, `2026-11-04-rust-activation-workday.tsv`, `2026-11-04-rust-embedded-anchors.csv`, `2026-11-05-rust-data-bootstrap-schema.json`, `2026-11-05-rust-data-fault-schema.json`, `2026-11-05-rust-data-fixture-v1.json`, `2026-11-05-rust-data-phase-schema.json`, `2026-11-05-rust-data-value-schema.json`, `2026-11-08-promise-action-delta.json`, `2026-11-08-rules-action-delta.json`, `2026-11-17-rust-embedded-sites.csv`
- `experiments/hash/` (1): `Cargo.toml`
- `experiments/hash/src/` (1): `main.rs`
- `xtask/` (1): `Cargo.toml`
- `xtask/src/` (10): `baseline_verdict.rs`, `capture_actions.rs`, `capture_data.rs`, `capture_http.rs`, `inventory.rs`, `main.rs`, `observer_probe.rs`, `resources.rs`, `sites.rs`, `sites_tests.rs`, `toolchain_identity.rs`, `trial_plan.rs`
- `xtask/src/bin/` (2): `resource_fixture.rs`, `store_supervisor_fixture.rs`
- `xtask/src/observer_probe/` (3): `ownership.rs`, `parser.rs`, `transport.rs`
- `xtask/tests/` (12): `activation_manifest.rs`, `capture_actions.rs`, `capture_data.rs`, `capture_data_cli.rs`, `capture_http.rs`, `i01_fixture.rs`, `observer_deadline.rs`, `observer_owner.rs`, `observer_parser.rs`, `observer_transport.rs`, `resources.rs`, `store_supervisor.rs`
- `xtask/tests/fixtures/capture/` (12): `actions-reference-promise-v2.json`, `actions-reference-rules-promise-v3.json`, `actions-reference-rules-v2.json`, `actions-reference-v1.json`, `actions-v1.json`, `data_reference_v1.provenance.json`, `data_reference_v1.semantic.json`, `http-reference-promise-v2.json`, `http-reference-rules-promise-v3.json`, `http-reference-rules-v2.json`, `http-reference-v1.json`, `http-v1.json`
- `xtask/tests/fixtures/i01/` (1): `pending-identities-v1.tsv`
- `xtask/tests/fixtures/linux-observer-replay-v7/` (5): `README.md`, `manifest.json`, `status.json`, `trace.10`, `trace.11`
- `xtask/tests/fixtures/linux-observer/` (1): `Dockerfile`
- `xtask/tests/support/` (4): `actions_controls.rs`, `http_controls.rs`, `owner_controls.rs`, `store_supervisor.rs`

#### rust-01: Prove maintained dependency and data interoperability (0 files)

- No file of its own. It reads the files of other steps (see its **Inputs**).

#### rust-02: Port pure setting schemas, paths, clocks and hashes (3 files)

- `src/careerbrew/` (3): `__init__.py`, `config.py`, `paths.py`
- Also reads, without owning: `changes.py` (`_h` only; owned by `rust-24`) and
  `calendar.py` (the pure clock helpers only; owned by `rust-08`)
- CLI handlers it ports out of `cli.py` (1): `cmd_config`
- Assertions it ports (2 test files, the files themselves are listed under `rust-27`): `us-64-fast-views.sh`, `test_eval_case_loading.py`

#### rust-03: Introduce the native CLI and one read-only pilot (2 files)

- `src/careerbrew/` (2): `actions.py`, `agent_workflows.py`
- CLI handlers it ports out of `cli.py` (1): `cmd_actions`
- Native crate it adds (`keep-native` in the inventory): `crates/cbcli/src/` (`lib.rs`, `main.rs`, `registry.rs`, `render.rs`, `help.rs`, `events.rs`) and `crates/cbcli/tests/cli.rs`.
- Generated files it adds (not code, so not in the inventory): `crates/cbcli/registry/registry.json`, `config/native-routes.txt`. Its generator, now `cargo xtask gen-registry`, is owned by `rust-26`, which retires its Python parser read. The registry is a capture source input (`capture_actions::sources()`), so capture, baseline and measure records hash it; the source-copy probe count moved from 139 to 140 (and to 142 when `rust-05a` added `keyfile.py` and `config_io.py`).
- `xtask/tests/check_stories.rs` checks every generated action against the story commands and browser POST routes.

#### rust-04: Port privacy, policy and approval enforcement (3 files)

- `src/careerbrew/` (2): `approvals.py`, `privacy.py`
- `src/careerbrew/work/` (1): `access.py`
- CLI handlers it ports out of `cli.py` (8): `cmd_approvals_decide`, `cmd_approvals_guidance`, `cmd_approvals_list`, `cmd_approvals_request`, `cmd_approvals_show`, `cmd_draft_judge`, `cmd_draft_route`, `cmd_privacy_scan`
- Assertions it ports (4 test files, the files themselves are listed under `rust-27`): `test_issue_314.py`, `test_privacy_index.py`, `test_privacy_scan_file.py`, `test_public_scrub.py`

#### rust-05: Port encrypted storage and transaction locks (5 files)

- `src/careerbrew/` (5): `config_io.py`, `keyfile.py`, `secrets.py`, `store.py`, `vault.py`
- CLI handlers it ports out of `cli.py` (3): `cmd_data_edit`, `cmd_data_show`, `cmd_secret_set`
- Assertions it ports: none left in Python (`test_issue_366.py` retired, see "Small test twins" under rust-27)

#### rust-06: Port backup, restore and cross-machine sync (2 files)

- `src/careerbrew/` (2): `backup.py`, `sync.py`
- CLI handlers it ports out of `cli.py` (7): `cmd_backup_create`, `cmd_backup_restore`, `cmd_backup_verify`, `cmd_data_status`, `cmd_pair_join`, `cmd_sync_export`, `cmd_sync_import`
- Assertions it ports (6 test files, the files themselves are listed under `rust-27`): `us-08-backup.sh`, `test_issue_423_bundles.py`, `test_issue_423_keys.py`, `test_issue_423_missing_key.py`, `test_rust_vault_base64_parity.py`, `test_rust_vault_interop.py`

#### rust-07: Port plugin, machine and account setup (22 files)

- `./` (1): `.env.example`
- `src/careerbrew/` (3): `machine.py`, `msauth.py`, `plugins.py`
- `src/careerbrew/workday/` (3): `mcp_check.py`, `self_update.py`, `workflow_check.py`
- `tests/fixtures/http/login.microsoftonline.com/` (5): `organizations_oauth2_v2.0_devicecode.json`, `organizations_oauth2_v2.0_token.json`, `synthetic-declined-tenant_oauth2_v2.0_devicecode.json`, `synthetic-declined-tenant_oauth2_v2.0_token.json`, `synthetic-expired-tenant_oauth2_v2.0_token.json`
- `tests/fixtures/plugin-acme-platform/` (2): `careerbrew-plugin.yaml`, `sensitive-terms.txt`
- `tests/fixtures/plugin-acme-platform/ladders/` (1): `acme-platform-eng.yaml`
- `tests/fixtures/plugin-acme/` (5): `careerbrew-plugin.yaml`, `evidence.yaml`, `job-sources.yaml`, `rules.md`, `sensitive-terms.txt`
- `tests/fixtures/plugin-acme/knowledge/` (1): `acme-items.yaml`
- `tests/fixtures/plugin-acme/ladders/` (1): `acme-eng.yaml`
- CLI handlers it ports out of `cli.py` (11): `cmd_connectors_list`, `cmd_init`, `cmd_machine_set`, `cmd_machine_show`, `cmd_machine_split_plugin_evidence`, `cmd_pair_init`, `cmd_plugin_add`, `cmd_plugin_list`, `cmd_plugin_refresh`, `cmd_plugin_remove`, `cmd_plugin_verify`
- Assertions it ports (9 test files, the files themselves are listed under `rust-27`): `test_data_show.py`, `test_gate_corporate.py`, `test_issue_183.py`, `test_issue_422.py`, `test_issue_423_metadata_temp.py`, `test_mcp_fix.py`, `test_plugin_commands.py`, `test_second_user.py`, `test_vault_plugins.py`
- Native crate it adds (`keep-native` in the inventory): `crates/setup/` (`plugins.rs`, `machine.rs`, `oauth.rs`, `preflight.rs`, `cli.rs`, `synthetic.rs`, `value.rs`, `lib.rs` and `bin/setup-component.rs`), plus `tests/oracles/rust07.py`, `xtask/tests/component_parity.rs`, `xtask/src/rust07.rs` and `xtask/tests/rust07.rs`.

#### rust-08: Port HTTP sources, calendar and mail (52 files)

- `src/careerbrew/` (3): `calendar.py`, `connectors.py`, `mail.py`
- `tests/fixtures/calendar/` (1): `work.ics`
- `tests/fixtures/http/api.atlassian.com/` (2): `ex_jira_synthetic-cloud-1_rest_api_3_myself.json`, `ex_jira_synthetic-cloud-2_rest_api_3_myself.json`
- `tests/fixtures/http/api.fastmail.com/` (2): `jmap_api.json`, `jmap_session.json`
- `tests/fixtures/http/api.github.com/` (22): `repos_acme_billing_pulls.json`, `repos_acme_billing_pulls_41.json`, `repos_example_app_pulls_1_reviews.json`, `repos_example_shop_branches_main_protection.json`, `repos_example_shop_contents_.github_CODEOWNERS.json`, `repos_example_shop_pulls.json`, `repos_example_shop_pulls_5_files.json`, `repos_example_shop_pulls_5_reviews.json`, `repos_example_shop_pulls_7.json`, `repos_example_shop_pulls_7_files.json`, `repos_example_shop_rules_branches_main.json`, `repos_example_tools_branches_main_protection.json`, `repos_example_tools_contents_.github_CODEOWNERS.json`, `repos_example_tools_contents_CODEOWNERS.json`, `repos_example_tools_pulls.json`, `repos_example_tools_pulls_2_files.json`, `repos_example_tools_pulls_2_reviews.json`, `repos_example_tools_pulls_3.json`, `repos_example_tools_pulls_3_files.json`, `repos_example_tools_rules_branches_main.json`, `search_issues.json`, `user.json`
- `tests/fixtures/http/api.zoom.us/` (1): `v2_users_me_meetings.json`
- `tests/fixtures/http/bad.atlassian.example.com/` (2): `_edge_tenant_info.json`, `rest_api_3_myself.json`
- `tests/fixtures/http/careers.example.com/` (1): `interview-process.html`
- `tests/fixtures/http/docs.google.com/` (2): `spreadsheets_d_sheet-cutline-q4_export.csv`, `spreadsheets_d_sheet-private_export.html`
- `tests/fixtures/http/graph.microsoft.com/` (3): `v1.0_me.json`, `v1.0_me_calendarView.json`, `v1.0_me_messages.json`
- `tests/fixtures/http/jira.example.com/` (3): `rest_api_3_issue_PROJ-7.json`, `rest_api_3_myself.json`, `rest_api_3_search_jql.json`
- `tests/fixtures/http/leetcode.com/` (1): `graphql.json`
- `tests/fixtures/http/scoped.atlassian.example.com/` (2): `_edge_tenant_info.json`, `rest_api_3_myself.json`
- `tests/fixtures/http/slack.com/` (2): `api_chat.postMessage.json`, `api_search.messages.json`
- `tests/fixtures/http/status.example.com/` (1): `budget.html`
- `tests/fixtures/http/weworkremotely.com/` (1): `categories_remote-programming-jobs.rss.xml`
- `tests/fixtures/http/www.googleapis.com/` (3): `drive_v3_files.json`, `drive_v3_files_doc-prd-1.json`, `drive_v3_files_doc-prd-1_comments.json`
- CLI handlers it ports out of `cli.py` (1): `cmd_connect`
- Assertions it ports (4 test files, the files themselves are listed under `rust-27`): `us-42-connect.sh`, `test_connect_wizard.py`, `test_issue_199.py`, `test_outlook_connector.py`
- Native crate it adds (`keep-native` in the inventory): `crates/sources/` (`http.rs`, `connectors.rs`, `calendar.rs`, `mail.rs`, `cli.rs`, `synthetic.rs`, `lib.rs` and `bin/sources-component.rs`), plus `tests/oracles/rust08.py`, `xtask/tests/component_parity.rs`, `xtask/src/rust08.rs` and `xtask/tests/rust08.rs`.

#### rust-09: Port projects, priorities and promises (9 files)

- `src/careerbrew/work/` (7): `__init__.py`, `focus.py`, `priorities.py`, `project_priority.py`, `projects.py`, `promises.py`, `team.py`
- `tests/fixtures/projects/` (2): `cutline.json`, `team-goals.csv`
- CLI handlers it ports out of `cli.py` (4): `cmd_work_done`, `cmd_work_impact`, `cmd_work_priority`, `cmd_work_task_set`
- [Project lock checks](../crates/memory/tests/component.rs) cover the Rust library cases in #230. [US-77](../tests/e2e/us-77-project-watch.sh) checks concurrent commands through the launcher.
- Native crate it adds (`keep-native` in the inventory): `crates/projects/` (`projects.rs`, `priorities.rs`, `project_priority.rs`, `promises.rs`, `focus.rs`, `team.rs`, `cli.rs`, `synthetic.rs`, `lib.rs` and `bin/projects-component.rs`), plus `tests/oracles/rust09.py`, `xtask/tests/component_parity.rs`, `xtask/src/rust09.rs` and `xtask/tests/rust09.rs`.

#### rust-10: Port sessions, claims, agents and reply drafts (4 files)

- `src/careerbrew/work/` (4): `agents.py`, `drafts.py`, `prior_selection.py`, `sessions.py`
- CLI handlers it ports out of `cli.py` (6): `cmd_draft_check`, `cmd_draft_fit`, `cmd_draft_replace`, `cmd_draft_show`, `cmd_work_agent`, `cmd_work_claim`
- Assertions it ports (3 test files, the files themselves are listed under `rust-27`): `us-91-agent-activity.sh`, `us-98-reply-drafts.sh`, `test_prior_session_selection.py`
- Native crate it adds (`keep-native` in the inventory): `crates/sessions/` (`sessions.rs`, `agents.rs`, `drafts.rs`, `prior_selection.rs`, `cli.rs`, `synthetic.rs`, `lib.rs` and `bin/sessions-component.rs`), plus `tests/oracles/rust10.py`, `xtask/tests/component_parity.rs`, `xtask/src/rust10.rs` and `xtask/tests/rust10.rs`.

#### rust-11: Port project imports, exact source links and memory sync (3 files)

- `src/careerbrew/work/` (3): `memory_sync.py`, `project_import.py`, `research.py`
- Assertions it ports (6 test files, the files themselves are listed under `rust-27`): `test_issue_184.py`, `test_issue_309.py`, `test_memory_sync.py`, `test_project_import.py`, `test_project_research.py`, `test_project_since.py`
- Native crate it adds (`keep-native` in the inventory): `crates/memory/` (`research.rs`, `project_import.rs`, `memory_sync.rs`, `cli.rs`, `synthetic.rs`, `lib.rs` and `bin/memory-component.rs`), plus `tests/oracles/rust11.py`, `xtask/tests/component_parity.rs`, `xtask/src/rust11.rs` and `xtask/tests/rust11.rs`.

#### rust-12: Port project learning, replay, tours and explainers (6 files)

- `src/careerbrew/learn/` (4): `__init__.py`, `project.py`, `replay.py`, `tour.py`
- `src/careerbrew/work/` (2): `explain.py`, `prd.py`
- CLI handlers it ports out of `cli.py` (14): `cmd_learn_answer`, `cmd_learn_concepts`, `cmd_learn_list`, `cmd_learn_next`, `cmd_learn_note`, `cmd_learn_replay_check`, `cmd_learn_replay_list`, `cmd_learn_replay_measure`, `cmd_learn_replay_start`, `cmd_learn_start`, `cmd_learn_status`, `cmd_learn_tour_add`, `cmd_learn_tour_approve`, `cmd_learn_tour_export`
- Assertions it ports (2 test files listed under `rust-27`): `us-80-learn-project.sh`, `us-83-learn-replay-tour.sh`. The [native document checks](../crates/cbcli/tests/step_rust24.rs) cover #223.
- Native crate it adds (`keep-native` in the inventory): `crates/learn/` (`project.rs`, `cards.rs`, `replay.rs`, `tour.rs`, `explain.rs`, `prd.rs`, `cli.rs`, `synthetic.rs`, `lib.rs` and `bin/learn-component.rs`), plus `crates/learn/tests/component.rs`, `tests/oracles/rust12.py`, `xtask/tests/component_parity.rs`, `xtask/src/rust12.rs` and `xtask/tests/rust12.rs`.

#### rust-13: Port feed ingestion and transcript normalization (23 files)

- `src/careerbrew/work/` (2): `feed.py`, `transcript.py`
- `tests/fixtures/feed/` (2): `next-step-ask.jsonl`, `web-asks.jsonl`
- `tests/fixtures/http/feed/api.pagerduty.com/` (3): `incidents.json`, `users_PME1_log_entries.json`, `users_me.json`
- `tests/fixtures/http/feed/graph.microsoft.com/` (3): `v1.0_me.json`, `v1.0_me_calendarView.json`, `v1.0_me_messages.json`
- `tests/fixtures/http/feed/jira.example.com/` (2): `rest_api_3_myself.json`, `rest_api_3_search_jql.json`
- `tests/fixtures/http/feed/slack.com/` (3): `api_auth.test.json`, `api_conversations.replies.json`, `api_search.messages.json`
- `tests/fixtures/http/team-feed-noscope/slack.com/` (3): `api_auth.test.json`, `api_conversations.replies.json`, `api_search.messages.json`
- `tests/fixtures/http/team-feed/slack.com/` (3): `api_auth.test.json`, `api_conversations.replies.json`, `api_search.messages.json`
- `tests/fixtures/transcripts/` (1): `feed-cycle.jsonl`
- `tests/fixtures/transcripts/feed-cycle/tool-results/` (1): `big.txt`
- CLI handlers it ports out of `cli.py` (2): `cmd_work_feed`, `cmd_work_team`
- Assertions it ports (3 test files, the files themselves are listed under `rust-27`): `us-63-today-open-asks.sh`, `us-78-team-feed.sh`, `test_issue_180.py`
- Native crate it adds (`keep-native` in the inventory): `crates/feed/` (`feed.rs`, `sources.rs`, `transcript.rs`, `cli.rs`, `synthetic.rs`, `lib.rs` and `bin/feed-component.rs`), plus `crates/feed/tests/component.rs`, `tests/oracles/rust13.py`, `xtask/tests/component_parity.rs`, `xtask/src/rust13.rs` and `xtask/tests/rust13.rs`.

#### Inbox refresh in encrypted homes (#1277)

- **Hypothesis**: The existing inbox refresh can seal its output with the vault once it checks the old inputs before creating a key or lock. The existing candidate and grouping rules stay unchanged.
- **Measurement**: Record `scripts/step-oracle.sh record step_sealed_inbox`, inspect the decrypted inbox, compare all paths and bytes after key failures, and refresh `cargo xtask python-need --write`. Hosted Linux runs the full `step_rust13` suite.
- **Success**: 8 of 8 fresh and existing inbox refreshes match Python across plaintext and encrypted homes with and without terms. Expect 0 unsealed inboxes in encrypted homes and 0 changes on missing or wrong keys.
- **Pivot**: Stop on 1 unsafe write or 1 change to an unsupported candidate source.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

A supported `day inbox` now uses the vault for either storage mode.
Rust gathers candidates, evidence and feed signals before taking the
inbox lock. It checks the merge first, reads the inbox under the lock and
repeats the merge if another writer changed the file. It prepares the key
only after the final merge. All eight original refreshes matched Python. The four encrypted saves matched the plaintext bytes
after decryption. Missing or wrong keys on the inbox, tasks, evidence,
settings, feed events and user ladders left every path and byte unchanged
in 12 cases. Unsupported candidate sources and grouping still use Python.

#### Merge concurrent decisions before saving (#1322)

- **Hypothesis**: Rebuilding the refresh from the locked inbox preserves a concurrent decision. Checking inputs before creating keys and locks lets both writers refuse damaged records without changing the home.
- **Measurement**: Run `scripts/step-oracle.sh record step_sealed_inbox step_sealed_ask` against the pinned Python checkout. Compare folder snapshots and key presence for each refusal. Hosted Linux runs the complete Rust steps.
- **Success**: 1 concurrent decision survives, both damaged plaintext inputs leave 0 changes, and 0 decisions reopen. The sealed proposal matches Python. Damaged ciphertext, an answered item with a proposal and a linked sealed task with no key cause 0 writes.
- **Pivot**: Stop on 1 lost decision, 1 unexpected plaintext output or 1 new path after a refusal.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

A competing dismissal now survives the refresh. Rust bases the output
and event counts on the saved decision. An agent proposal alongside an
accepted, dismissed or answered item needed Python for ordering until #1835.
The sealed proposal and the already dismissed goal both matched the
pinned answers. A malformed inbox, truncated ciphertext and a symlink to
a sealed task without a key all left the home unchanged. The task reader
opens existing records without creating a key.

#### rust-14: Port live listening, review asks and notifications (11 files)

- `src/careerbrew/` (1): `notify.py`
- `src/careerbrew/work/` (4): `health.py`, `listen.py`, `live.py`, `review_ask.py`
- `tests/fixtures/live/` (4): `chat.json`, `mail.json`, `sources.yaml`, `tickets.json`
- `tests/fixtures/live/listen/` (2): `chat.json`, `sources.yaml`
- CLI handlers it ports out of `cli.py` (3): `cmd_notify`, `cmd_work_live`, `cmd_work_review_ask`
- Assertions it ports (5 test files, the files themselves are listed under `rust-27`): `us-90-review-ask.sh`, `us-97-live-feed.sh`, `test_issue_267.py`, `test_issue_270.py`, `test_issue_313.py`

#### rust-15: Port canonical work-day records and questions (5 files)

- `src/careerbrew/workday/` (5): `__init__.py`, `questions.py`, `stages.py`, `status.py`, `steps.py`
- CLI handlers it ports out of `cli.py` (1): `cmd_work_session`
- Assertions it ports (1 test file, the files themselves are listed under `rust-27`): `test_issue_355_owner_steps.py`

- Native crate it adds (`port` in the inventory): `crates/workday/` (`lib.rs`, `status.rs`, `questions.rs`, `steps.rs`, `stages.rs`, `work_session.rs`, `synthetic.rs` and `bin/workday-component.rs`), plus `crates/workday/tests/component.rs`, `tests/oracles/rust15.py`, `xtask/tests/component_parity.rs`, `xtask/src/rust15.rs` and `xtask/tests/rust15.rs`. The canonical Agentfile adapter is `crates/setup/src/workflow.rs`.

#### Session questions in encrypted homes (#1277)

- **Hypothesis**: Checking the session, project and carried days before taking the project lock will let Rust save a new question with the existing vault writer.
- **Measurement**: Record `scripts/step-oracle.sh record step_sealed_ask` and refresh `cargo xtask python-need --write`. Compare the saved bytes after decryption with the plaintext case. Run the full `step_rust15` suite on hosted Linux.
- **Success**: 4 of 4 new questions match Python across both storage modes with and without terms. No plaintext day record in a sealed home and 0 writes across 8 missing or wrong key cases.
- **Pivot**: Keep the guard if 1 protected record reaches disk as plaintext or 1 unreadable record causes a change.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

All four link rechecks saved the same day bytes after decryption. A
missing or incorrect key on the session, project, current day or oldest
carried day left the folder unchanged in all eight cases. The fresh-home
probe has no open session, so it does not exercise this save.

Before creating either lock, the question writer checks the carried
records and validates today's JSON, key order and question list. It
repeats the checks under the project and day locks. Only then does it
prepare a key. Three damaged plaintext cases in keyless homes returned
64 without changing any files or directories (#1322).

#### rust-16: Port work-day execution, scheduling and watch loops (7 files)

- `src/careerbrew/workday/` (7): `cron_check.py`, `end.py`, `gate.py`, `plan.py`, `start.py`, `timing.py`, `watch.py`
- CLI handlers it ports out of `cli.py` (7): `cmd_day_check`, `cmd_day_end`, `cmd_day_history`, `cmd_day_loop`, `cmd_day_question`, `cmd_day_start`, `cmd_day_wrap`
- Assertions it ports (11 test files, the files themselves are listed under `rust-27`): `us-103-work-day-watch.sh`, `test_issue_258.py`, `test_issue_305.py`, `test_issue_308.py`, `test_issue_310.py`, `test_issue_312.py`, `test_issue_330.py`, `test_issue_339.py`, `test_issue_356.py`, `test_issue_408.py`, `test_issue_426.py`

#### Sealed approval decisions and learning writes (#1277)

- **Hypothesis**: The existing vault can serve approval decisions, pretest answers, file staging and tour creation in encrypted homes. The initial census inputs do not reach those writes.
- **Measurement**: Run `scripts/step-oracle.sh record step_sealed_learning`, replay the suite, run the full `step_rust05` and `step_rust17` files and refresh `cargo xtask python-need --write`. Compare plaintext with decrypted results and test missing and incorrect keys.
- **Success**: 16 of 16 comparisons return success, 0 records lose encryption, 0 existing records change after a key error and 0 new census refusals appear.
- **Pivot**: Stop at 1 changed record on key failure. Keep any unsupported operation behind its guard if the record cannot be checked before writing.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Read existing receipts, staged inputs and tour records without creating
a replacement key. Check the model and log before saving a pretest.
With `--consume`, keep input files until their records and manifest have
been saved. All 16 recorded writes returned 0. Eight key failure cases
preserved the existing records. The `learn answer` census command now
returns 2 in all three homes. The separate pretest uses a known concept
and returns 0. Refreshing the table also captures two native web routes
on train D in each home.

#### rust-17: Port daily planning, results and PM learning (12 files)

- `src/careerbrew/day/` (10): `__init__.py`, `done_elsewhere.py`, `handoff.py`, `inbox.py`, `log.py`, `planner.py`, `pm_learn.py`, `pm_promises.py`, `results.py`, `watch.py`
- `tests/fixtures/pm-promise-outcomes/` (2): `histories.json`, `skipped-workday.json`
- CLI handlers it ports out of `cli.py` (14): `cmd_day_decide`, `cmd_day_group`, `cmd_day_handoff`, `cmd_day_inbox`, `cmd_day_log`, `cmd_day_next`, `cmd_day_pm_sent`, `cmd_day_results`, `cmd_day_run`, `cmd_day_suggest`, `cmd_day_suggestions`, `cmd_day_watch`, `cmd_work_promise`, `cmd_work_task`
- Assertions it ports (21 test files, the files themselves are listed under `rust-27`): `us-110-pm-promise-outcomes.sh`, `us-24-day-next.sh`, `us-62-notifications.sh`, `us-70-task-links.sh`, `us-82-active-now.sh`, `us-85-handoff.sh`, `test_import_memory_questions.py`, `test_issue_145.py`, `test_issue_210.py`, `test_issue_226.py`, `test_issue_239.py`, `test_issue_264.py`, `test_issue_372.py`, `test_issue_389_outcomes.py`, `test_issue_389_resolution.py`, `test_issue_60.py`, `test_issue_68.py`, `test_issue_71.py`, `test_issues_43_46.py`, `test_pm_sent_coverage.py`, `test_watch_probe.py`

#### Learning from a shown update in an encrypted home (#1277)

- **Hypothesis**: The existing sent-day transaction can save a shown update in an encrypted home once it verifies the key for the old state, including the history and receipt files.
- **Measurement**: Use `scripts/step-oracle.sh record step_sealed_update` on four home variants. Inspect the stored message and edit history after decryption. Test unreadable existing records. Refresh `cargo xtask python-need --write` and run the full `step_rust17` suite on hosted Linux.
- **Success**: 4 of 4 valid updates match Python, with 0 unsealed records and 0 changes on key failure.
- **Pivot**: Stop on 1 record changed by an unreadable input or 1 protected file written as plaintext.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

When a draft was shown, `day pm-sent` checks the existing records before
taking the sent-day lock. It checks the transaction inputs again under the
lock. The four recorded updates matched Python. The key check includes
both feed logs because clearing a manual update can make learning read
the feed. The test compares all paths and bytes
in the data folder, including locks. The empty-home probe has no shown
draft, so it cannot measure this write.

Feed key checks before saving a PM update

- **Hypothesis**: Checking both feed logs before a save prevents an unreadable feed from leaving a changed message or a lock.
- **Measurement**: Record `scripts/step-oracle.sh record step_sealed_update`. Set `pm_slack` without a receipt. Compare the entire synthetic data folder before and after each missing or wrong key case.
- **Success**: All 24 key failures return 64, with 0 new paths and 0 changed or removed records. The 4 successful recordings still match.
- **Pivot**: Stop if 1 refusal changes any name or byte.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### rust-18: Port evidence, promotion, standup and work profiles (7 files)

- `src/careerbrew/work/` (5): `evidence.py`, `ladder_grade.py`, `linkedin.py`, `promo.py`, `standup.py`
- `tests/fixtures/standup/` (2): `extra.json`, `proof.json`
- CLI handlers it ports out of `cli.py` (9): `cmd_day_pm_grade`, `cmd_ladder_import`, `cmd_ladder_levels`, `cmd_ladder_list`, `cmd_work_gaps`, `cmd_work_linkedin`, `cmd_work_note`, `cmd_work_plan`, `cmd_work_standup`
- Assertions it ports (24 test files, the files themselves are listed under `rust-27`): `us-10-plan.sh`, `us-23-day-watch.sh`, `us-28-ladder-import.sh`, `us-30-hot-reload.sh`, `us-95-standup-proofs.sh`, `test_connectors_machines.py`, `test_focus.py`, `test_hot_reload.py`, `test_issue_200.py`, `test_issue_214.py`, `test_issue_214_why.py`, `test_issue_216.py`, `test_issue_307.py`, `test_issue_315.py`, `test_issue_331.py`, `test_issue_336.py`, `test_issue_338.py`, `test_issue_52.py`, `test_issue_72.py`, `test_issue_73.py`, `test_linkedin.py`, `test_pm_sent_reconciliation.py`, `test_promo_matching.py`, `test_split_plugin_evidence.py`

- Native crate it adds (`port` in the inventory): `crates/career/` (`lib.rs`, `py.rs`, `when.rs`, `evidence.rs`, `promo.rs`, `ladder_grade.rs`, `linkedin.rs`, `standup.rs`, `synthetic.rs` and `bin/career-component.rs`), plus `tests/oracles/rust18.py`, `xtask/tests/component_parity.rs`, `xtask/src/rust18.rs` and `xtask/tests/rust18.rs`. The standup CLI parity cases use both files in `tests/fixtures/standup/`.

#### rust-19: Port job search, interview prep and public research (5 files)

- `src/careerbrew/` (3): `interview.py`, `prep.py`, `research.py`
- `src/careerbrew/jobs/` (2): `__init__.py`, `strategy.py` (the boards, criteria, Want scores and LinkedIn alerts left on 2026-12-03: career-ops covers them)
- CLI handlers it ports out of `cli.py` (12): `cmd_interview`, `cmd_interview_patterns`, `cmd_jobs_choose`, `cmd_jobs_interview_gaps`, `cmd_jobs_log`, `cmd_jobs_strategy`, `cmd_jobs_unchoose`, `cmd_mail_scan`, `cmd_prep_check`, `cmd_prep_story`, `cmd_research_page`, `cmd_research_stale`
- Assertions it ports (11 test files, the files themselves are listed under `rust-27`): `us-04-strategy.sh`, `us-15-machines-sync.sh`, `us-17-interview.sh`, `us-21-mail.sh`, `us-26-sources.sh`, `us-32-research.sh`, `us-33-patterns.sh`, `us-48-job-choice.sh`, `test_interview_prep.py`, `test_mail_linkedin.py`, `test_watch_mail_plan.py`

#### rust-20: Port flashcards, FSRS and Notion import (12 files)

- `src/careerbrew/` (1): `notion_import.py`
- `src/careerbrew/tutor/` (2): `cards.py`, `public.py`
- `tests/fixtures/notion-bundle/` (8): `flashcards.json`, `jobs.json`, `manifest.json`, `pages.json`, `past_job.json`, `plan.json`, `skills.json`, `stories.json`
- `tests/fixtures/public-cards/` (1): `out.yaml`
- CLI handlers it ports out of `cli.py` (11): `cmd_cards_add`, `cmd_cards_explain_queue`, `cmd_cards_grade`, `cmd_cards_next`, `cmd_cards_public_check`, `cmd_cards_review`, `cmd_cards_stats`, `cmd_cards_unsuspend`, `cmd_import_notion`, `cmd_library_list`, `cmd_library_show`
- Assertions it ports (6 test files, the files themselves are listed under `rust-27`): `us-38-notion-import.sh`, `us-39-flashcards.sh`, `test_learn.py`, `test_public_cards.py`, `test_regrade_notion.py`, `test_vault.py`

#### rust-21: Port teacher, goals, practice and mistake tracking (5 files)

- `src/careerbrew/` (2): `goals.py`, `teacher.py`
- `src/careerbrew/tutor/` (3): `__init__.py`, `engine.py`, `mistakes.py`
- CLI handlers it ports out of `cli.py` (10): `cmd_drill_answer`, `cmd_drill_list`, `cmd_drill_next`, `cmd_drill_session`, `cmd_goals_long_term`, `cmd_goals_set`, `cmd_goals_show`, `cmd_teach_feedback`, `cmd_teach_improvements`, `cmd_teach_next`
- Assertions it ports (8 test files, the files themselves are listed under `rust-27`): `us-04-strategy.sh`, `us-05-drill.sh`, `us-18-prep.sh`, `us-45-teacher.sh`, `test_goals.py`, `test_issue_266.py`, `test_issue_276.py`, `test_jobs.py`

#### rust-22: Port exercise execution and complexity checks (152 files)

- `knowledge/exercises/` (150): `001-contains-duplicate.yaml`, `002-valid-anagram.yaml`, `003-two-sum.yaml`, `004-group-anagrams.yaml`, `005-top-k-frequent-elements.yaml`, `006-encode-and-decode-strings.yaml`, `007-product-of-array-except-self.yaml`, `008-valid-sudoku.yaml`, `009-longest-consecutive-sequence.yaml`, `010-valid-palindrome.yaml`, `011-two-sum-ii-input-array-is-sorted.yaml`, `012-3sum.yaml`, `013-container-with-most-water.yaml`, `014-trapping-rain-water.yaml`, `015-best-time-to-buy-and-sell-stock.yaml`, `016-longest-substring-without-repeating-characters.yaml`, `017-longest-repeating-character-replacement.yaml`, `018-permutation-in-string.yaml`, `019-minimum-window-substring.yaml`, `020-sliding-window-maximum.yaml`, `021-valid-parentheses.yaml`, `022-min-stack.yaml`, `023-evaluate-reverse-polish-notation.yaml`, `024-generate-parentheses.yaml`, `025-daily-temperatures.yaml`, `026-car-fleet.yaml`, `027-largest-rectangle-in-histogram.yaml`, `028-binary-search.yaml`, `029-search-a-2d-matrix.yaml`, `030-koko-eating-bananas.yaml`, `031-find-minimum-in-rotated-sorted-array.yaml`, `032-search-in-rotated-sorted-array.yaml`, `033-time-based-key-value-store.yaml`, `034-median-of-two-sorted-arrays.yaml`, `035-reverse-linked-list.yaml`, `036-merge-two-sorted-lists.yaml`, `037-reorder-list.yaml`, `038-remove-nth-node-from-end-of-list.yaml`, `039-copy-list-with-random-pointer.yaml`, `040-add-two-numbers.yaml`, `041-linked-list-cycle.yaml`, `042-find-the-duplicate-number.yaml`, `043-lru-cache.yaml`, `044-merge-k-sorted-lists.yaml`, `045-reverse-nodes-in-k-group.yaml`, `046-invert-binary-tree.yaml`, `047-maximum-depth-of-binary-tree.yaml`, `048-diameter-of-binary-tree.yaml`, `049-balanced-binary-tree.yaml`, `050-same-tree.yaml`, `051-subtree-of-another-tree.yaml`, `052-lowest-common-ancestor-of-a-binary-search-tree.yaml`, `053-binary-tree-level-order-traversal.yaml`, `054-binary-tree-right-side-view.yaml`, `055-count-good-nodes-in-binary-tree.yaml`, `056-validate-binary-search-tree.yaml`, `057-kth-smallest-element-in-a-bst.yaml`, `058-construct-binary-tree-from-preorder-and-inorder-traversal.yaml`, `059-binary-tree-maximum-path-sum.yaml`, `060-serialize-and-deserialize-binary-tree.yaml`, `061-implement-trie-prefix-tree.yaml`, `062-design-add-and-search-words-data-structure.yaml`, `063-word-search-ii.yaml`, `064-kth-largest-in-stream.yaml`, `065-last-stone-weight.yaml`, `066-k-closest-points.yaml`, `067-kth-largest-in-array.yaml`, `068-task-scheduler.yaml`, `069-design-twitter.yaml`, `070-median-of-stream.yaml`, `071-subsets.yaml`, `072-combination-sum.yaml`, `073-permutations.yaml`, `074-subsets-with-duplicates.yaml`, `075-combination-sum-once.yaml`, `076-word-search.yaml`, `077-palindrome-partitioning.yaml`, `078-phone-letter-combinations.yaml`, `079-n-queens.yaml`, `080-number-of-islands.yaml`, `081-clone-graph.yaml`, `082-max-area-of-island.yaml`, `083-pacific-atlantic.yaml`, `084-surrounded-regions.yaml`, `085-rotting-oranges.yaml`, `086-walls-and-gates.yaml`, `087-course-schedule.yaml`, `088-course-order.yaml`, `089-redundant-connection.yaml`, `090-connected-components.yaml`, `091-graph-valid-tree.yaml`, `092-word-ladder.yaml`, `093-reconstruct-itinerary.yaml`, `094-min-cost-connect-points.yaml`, `095-network-delay-time.yaml`, `096-swim-in-rising-water.yaml`, `097-alien-dictionary.yaml`, `098-cheapest-flights-k-stops.yaml`, `099-climbing-stairs.yaml`, `100-min-cost-climbing-stairs.yaml`, `101-house-robber.yaml`, `102-house-robber-ii.yaml`, `103-longest-palindromic-substring.yaml`, `104-palindromic-substrings.yaml`, `105-decode-ways.yaml`, `106-coin-change.yaml`, `107-maximum-product-subarray.yaml`, `108-word-break.yaml`, `109-longest-increasing-subsequence.yaml`, `110-partition-equal-subset-sum.yaml`, `111-unique-paths.yaml`, `112-longest-common-subsequence.yaml`, `113-stock-cooldown.yaml`, `114-coin-change-ii.yaml`, `115-target-sum.yaml`, `116-interleaving-string.yaml`, `117-longest-increasing-path-matrix.yaml`, `118-distinct-subsequences.yaml`, `119-edit-distance.yaml`, `120-burst-balloons.yaml`, `121-regex-matching.yaml`, `122-maximum-subarray.yaml`, `123-jump-game.yaml`, `124-jump-game-ii.yaml`, `125-gas-station.yaml`, `126-hand-of-straights.yaml`, `127-merge-triplets-to-form-target-triplet.yaml`, `128-partition-labels.yaml`, `129-valid-parenthesis-string.yaml`, `130-insert-interval.yaml`, `131-merge-intervals.yaml`, `132-non-overlapping-intervals.yaml`, `133-meeting-rooms.yaml`, `134-meeting-rooms-ii.yaml`, `135-minimum-interval-to-include-each-query.yaml`, `136-rotate-image.yaml`, `137-spiral-matrix.yaml`, `138-set-matrix-zeroes.yaml`, `139-happy-number.yaml`, `140-plus-one.yaml`, `141-powx-n.yaml`, `142-multiply-strings.yaml`, `143-detect-squares.yaml`, `144-single-number.yaml`, `145-number-of-1-bits.yaml`, `146-counting-bits.yaml`, `147-reverse-bits.yaml`, `148-missing-number.yaml`, `149-sum-of-two-integers.yaml`, `150-reverse-integer.yaml`
- `src/careerbrew/tutor/` (1): `exercises.py`
- `tests/fixtures/exercises/` (1): `001-contains-duplicate.yaml`
- CLI handlers it ports out of `cli.py` (4): `cmd_exercises_check`, `cmd_exercises_list`, `cmd_exercises_submit`, `cmd_exercises_sync`
- Assertions it ports (8 test files, the files themselves are listed under `rust-27`): `us-46-exercises.sh`, `us-49-mistakes.sh`, `test_exercise_cache_runtime_probe.py`, `test_exercise_complexity.py`, `test_exercise_diagnostics.py`, `test_exercises_cache.py`, `test_issue_185_teach.py`, `test_teacher.py`

#### rust-23: Port local voice, model routes and judge adapters (6 files)

- `config/` (1): `models.yaml`
- `src/careerbrew/` (2): `judge.py`, `models.py`
- `src/careerbrew/tutor/` (1): `voice.py`
- `tests/fixtures/voice/` (2): `behavioral-answer.txt`, `behavioral-answer.wav`
- CLI handlers it ports out of `cli.py` (1): `cmd_drill_speak`
- Assertions it ports (8 test files, the files themselves are listed under `rust-27`): `us-57-voice-practice.sh`, `test_agent_skill_declaration.py`, `test_issue_371.py`, `test_issue_385.py`, `test_issue_423_eval_inputs.py`, `test_issue_423_eval_output.py`, `test_judge_completion.py`, `test_llm_evals.py`

#### Project edits and signal resets in encrypted homes (#1277)

- **Hypothesis**: The locked project writer and signal reset handlers already use Store. Checking the old records before writing will let encrypted homes use the same commands. Explanation templates belong in the existing plaintext output folder.
- **Measurement**: Run `scripts/step-oracle.sh record step_sealed_projects`, `cargo xtask python-need --write` and the full `step_rust24` file on hosted Linux. Check the bytes of all seven outputs and try absent and incorrect keys.
- **Success**: 28 successful comparisons across four home variants. Expect 0 plaintext records in protected folders and 0 changes on key failure.
- **Pivot**: Keep the guard on any operation with 1 unverified destination. Stop on 1 unsafe write.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

In encrypted homes the project lock now covers `next`, `reference`,
`memory` and `set` through the same vault writer. Both signal reset
files stay sealed. The explanation outline remains in the plaintext
output folder. The recorder compared 28 successful commands with Python.
All 14 missing or incorrect key cases stopped before writing.

#### rust-24: Port reports, metrics, checkups and remaining domain helpers (16 files)

- `src/careerbrew/` (16): `changes.py`, `charts.py`, `checklist.py`, `checkup.py`, `checkup_runs.py`, `events.py`, `field.py`, `metrics_share.py`, `repo_health.py`, `report.py`, `review.py`, `runs.py`, `signals.py`, `telemetry.py`, `time_saved.py`, `wizard.py`
- CLI handlers it ports out of `cli.py` (29): `cmd_cards_publish`, `cmd_changes`, `cmd_checklist`, `cmd_checkup`, `cmd_data_decrypt`, `cmd_data_encrypt`, `cmd_data_set`, `cmd_data_show`, `cmd_day_plan`, `cmd_day_render`, `cmd_day_send`, `cmd_day_update`, `cmd_drill_progress`, `cmd_machine_new_user`, `cmd_machine_ready`, `cmd_metrics_field`, `cmd_metrics_time_saved`, `cmd_metrics_weekly`, `cmd_plugin_new`, `cmd_report`, `cmd_report_public`, `cmd_review`, `cmd_signals`, `cmd_telemetry`, `cmd_time`, `cmd_work_collect`, `cmd_work_focus`, `cmd_work_project`, `cmd_work_promo`
- Assertions it ports (91 test files, the files themselves are listed under `rust-27`): `us-06-progress-chart.sh`, `us-07-evidence.sh`, `us-09-promo.sh`, `us-100-work-day-truth.sh`, `us-101-live-listening.sh`, `us-102-work-day-start.sh`, `us-104-question-records.sh`, `us-105-work-day-timing.sh`, `us-106-end-of-day.sh`, `us-107-project-sessions.sh`, `us-11-review.sh`, `us-12-plugin.sh`, `us-13-privacy.sh`, `us-14-connectors.sh`, `us-16-linkedin.sh`, `us-22-plugin-new.sh`, `us-25-day-plan.sh`, `us-29-second-person.sh`, `us-31-changes.sh`, `us-40-corporate-rehearsal.sh`, `us-41-focus-dashboard.sh`, `us-43-data-show.sh`, `us-43-encryption-at-rest.sh`, `us-44-public-study-deck.sh`, `us-47-goals.sh`, `us-50-work-projects.sh`, `us-51-project-research.sh`, `us-53-actions-and-slack.sh`, `us-54-metrics-share.sh`, `us-55-second-user.sh`, `us-55-split-plugin-evidence.sh`, `us-56-project-explain.sh`, `us-59-pm-update.sh`, `us-60-project-import.sh`, `us-61-work-feed.sh`, `us-65-standup-report.sh`, `us-67-run-pages.sh`, `us-68-project-memory-sync.sh`, `us-69-project-push.sh`, `us-74-inbox-for-new-users.sh`, `us-77-project-watch.sh`, `us-79-repo-health.sh`, `us-81-outlook-sign-in.sh`, `us-84-decision-signals.sh`, `us-86-time-saved.sh`, `us-87-impact.sh`, `us-88-ladder-grade.sh`, `us-89-field-telemetry.sh`, `us-93-prep-readiness.sh`, `us-94-work-day.sh`, `us-96-work-day-stages.sh`, `us-99-promises.sh`, `test_corporate_exits.py`, `test_corporate_ready.py`, `test_deployed_commands.py`, `test_grader_findings.py`, `test_issue_101.py`, `test_issue_185_feed.py`, `test_issue_185_pm.py`, `test_issue_185_signals.py`, `test_issue_186.py`, `test_issue_232.py`, `test_issue_238.py`, `test_issue_259.py`, `test_issue_260.py`, `test_issue_261.py`, `test_issue_263.py`, `test_issue_265.py`, `test_issue_269.py`, `test_issue_412.py`, `test_issue_423.py`, `test_issue_423_metrics_output.py`, `test_issue_423_plugin_source.py`, `test_issue_432.py`, `test_issue_438.py`, `test_issue_70.py`, `test_issues_38_39.py`, `test_metrics_share.py`, `test_pinned_clock.py`, `test_plugins_privacy.py`, `test_projects.py`, `test_redirect_host_policy.py`, `test_repo_health.py`, `test_story_metrics.py`, `test_telemetry.py`, `test_tutor.py`, `test_v2_grader.py`, `test_web_grader.py`, `test_wizard.py`, `test_work.py`, `test_workday.py`

#### rust-25: Replace the HTTP server behind the unchanged UI (9 files)

- `src/careerbrew/` (1): `server.py`
- `web/e2e/` (3): `mcp-repair-fixture.ts`, `pm-slack-fixture.ts`, `signin.spec.ts`
- `web/` (4): `playwright.config.ts`, `playwright.promise.config.ts`, `playwright.visual.config.ts`, `vite.config.ts`
- `web/src/` (1): `api.ts`
- CLI handlers it ports out of `cli.py` (4): `cmd_open`, `cmd_serve`, `cmd_start`, `cmd_web_rotate_token`
- Assertions it ports (40 test files, the files themselves are listed under `rust-27`): `us-37-web-api.sh`, `us-52-daily-log.sh`, `us-71-web-sign-in.sh`, `test_action_parity.py`, `test_api_cache.py`, `test_checkup.py`, `test_day.py`, `test_daylog.py`, `test_issue_110.py`, `test_issue_118.py`, `test_issue_141.py`, `test_issue_147.py`, `test_issue_172.py`, `test_issue_180_threads.py`, `test_issue_198.py`, `test_issue_227.py`, `test_issue_229.py`, `test_issue_254.py`, `test_issue_268.py`, `test_issue_271.py`, `test_issue_272.py`, `test_issue_274.py`, `test_issue_377_closed_today.py`, `test_issue_406.py`, `test_issue_409.py`, `test_issue_74.py`, `test_live_health_seed.py`, `test_notion_import.py`, `test_pm_send.py`, `test_pm_sent_cache.py`, `test_regrade.py`, `test_run_pages.py`, `test_server.py`, `test_slow_start.py`, `test_task_labels.py`, `test_task_links.py`, `test_time_saved.py`, `test_voice.py`, `test_watch_idle.py`, `test_web_blocks.py`

#### rust-26: Complete native CLI coverage and default entry point (12 files)

The [CLI comparison](../crates/cbcli/tests/parity.rs) sets a synthetic corporate role for #26.
The public card check runs on both roles. The native tutor guard returns exit 2
and one `cli.error` event on a corporate machine for personal cards, library,
drill list and next, and Notion imports. The launcher and recorded answers
check the message, events and unchanged personal files (#1756).
Full exercise checks still run the Python reference solutions. Keep the Python gate test for that path (#1622).

- `./` (1): `Agentfile.yaml`
- `commands/` (6): `careerbrew-checkup.md`, `careerbrew-corporate.md`, `careerbrew-grind.md`, `careerbrew-learn.md`, `careerbrew.md`, `work.md`
- `src/careerbrew/` (2): `__main__.py`, `cli.py`
- `web/e2e/` (1): `feedback.spec.ts`
- `web/src/` (2): `act-status.test.tsx`, `act.ts`
- `cli.py` stays listed here, but `rust-26` ports only the dispatcher, argument parsing, the action registry wiring and the final switch. The 168 domain handlers port in the steps above. Every handler calls a domain module, so none is left for `rust-26`.

#### rust-27: Port developer tools, test harnesses, installers and release checks (431 files)

- **rust-27a, shared test harness** (246 files):
  - `src/careerbrew/work/` (1): `claim_audit.py`
  - `tests/` (1): `__init__.py`
  - `tests/fixtures/claims/candidates/` (1): `records.json`
  - `tests/fixtures/claims/` (1): `manifest.json`
  - `tests/fixtures/claims/truth/` (1): `records.json`
  - `tests/fixtures/notifier/` (1): `fake-notifier.sh`
  - `tests/fixtures/plugin-acme/bin/` (1): `tickets.py`
  - `tests/fixtures/voice/` (1): `fake-stt.sh`
  - `tests/safety/` (2): `test_issue_327_native.py`, `test_issue_327_native_cleanup.py`
  - `tests/unit/` (219): `__init__.py`, `conftest.py`, `test_action_parity.py`, `test_activation_anchors.py`, `test_agent_skill_declaration.py`, `test_api_cache.py`, `test_batch_gate.py`, `test_browser_test_receipts.py`, `test_check_stories.py`, `test_checkup.py`, `test_checkup_html.py`, `test_claim_audit.py`, `test_clock_reads.py`, `test_connect_wizard.py`, `test_connectors_machines.py`, `test_corporate_exits.py`, `test_corporate_ready.py`, `test_data_show.py`, `test_day.py`, `test_daylog.py`, `test_deployed_commands.py`, `test_doctor_rust_deps.py`, `test_drill_session_input_ends.py`, `test_e2e_lib.py`, `test_e2e_results.py`, `test_e2e_runner.py`, `test_e2e_us52_pipes.py`, `test_eval_case_loading.py`, `test_exercise_cache_runtime_probe.py`, `test_exercise_complexity.py`, `test_exercise_diagnostics.py`, `test_exercises_cache.py`, `test_focus.py`, `test_gate_cache.py`, `test_gate_corporate.py`, `test_gate_inputs.py`, `test_goals.py`, `test_grader_findings.py`, `test_hosted_ci.py`, `test_hot_reload.py`, `test_import_memory_questions.py`, `test_install_prompt.py`, `test_interview_prep.py`, `test_issue_101.py`, `test_issue_110.py`, `test_issue_118.py`, `test_issue_141.py`, `test_issue_145.py`, `test_issue_147.py`, `test_issue_172.py`, `test_issue_175.py`, `test_issue_180.py`, `test_issue_180_threads.py`, `test_issue_183.py`, `test_issue_184.py`, `test_issue_185_feed.py`, `test_issue_185_pm.py`, `test_issue_185_signals.py`, `test_issue_185_teach.py`, `test_issue_186.py`, `test_issue_198.py`, `test_issue_199.py`, `test_issue_200.py`, `test_issue_210.py`, `test_issue_214.py`, `test_issue_214_why.py`, `test_issue_216.py`, `test_issue_223.py`, `test_issue_226.py`, `test_issue_227.py`, `test_issue_229.py`, `test_issue_232.py`, `test_issue_238.py`, `test_issue_239.py`, `test_issue_254.py`, `test_issue_258.py`, `test_issue_259.py`, `test_issue_260.py`, `test_issue_261.py`, `test_issue_263.py`, `test_issue_264.py`, `test_issue_265.py`, `test_issue_266.py`, `test_issue_267.py`, `test_issue_268.py`, `test_issue_269.py`, `test_issue_270.py`, `test_issue_271.py`, `test_issue_272.py`, `test_issue_274.py`, `test_issue_276.py`, `test_issue_280.py`, `test_issue_305.py`, `test_issue_307.py`, `test_issue_308.py`, `test_issue_309.py`, `test_issue_310.py`, `test_issue_312.py`, `test_issue_313.py`, `test_issue_314.py`, `test_issue_315.py`, `test_issue_327.py`, `test_issue_330.py`, `test_issue_331.py`, `test_issue_334.py`, `test_issue_336.py`, `test_issue_338.py`, `test_issue_339.py`, `test_issue_355_owner_steps.py`, `test_issue_356.py`, `test_issue_371.py`, `test_issue_372.py`, `test_issue_377_closed_today.py`, `test_issue_385.py`, `test_issue_389_outcomes.py`, `test_issue_389_resolution.py`, `test_issue_406.py`, `test_issue_408.py`, `test_issue_409.py`, `test_issue_412.py`, `test_issue_422.py`, `test_issue_423.py`, `test_issue_423_bundles.py`, `test_issue_423_eval_inputs.py`, `test_issue_423_eval_output.py`, `test_issue_423_keys.py`, `test_issue_423_metadata_temp.py`, `test_issue_423_metrics_output.py`, `test_issue_423_missing_key.py`, `test_issue_423_plugin_source.py`, `test_issue_426.py`, `test_issue_432.py`, `test_issue_438.py`, `test_issue_52.py`, `test_issue_60.py`, `test_issue_68.py`, `test_issue_70.py`, `test_issue_71.py`, `test_issue_72.py`, `test_issue_73.py`, `test_issue_74.py`, `test_issues_38_39.py`, `test_issues_43_46.py`, `test_judge_completion.py`, `test_learn.py`, `test_learnings_table.py`, `test_linkedin.py`, `test_live_health_seed.py`, `test_llm_evals.py`, `test_mail_linkedin.py`, `test_mcp_browser_fixture.py`, `test_mcp_fix.py`, `test_memory_sync.py`, `test_metrics_report.py`, `test_metrics_share.py`, `test_migrate_history.py`, `test_no_conflict_markers.py`, `test_notion_import.py`, `test_open_prs.py`, `test_open_work.py`, `test_outlook_connector.py`, `test_pinned_clock.py`, `test_playwright_server.py`, `test_plugin_commands.py`, `test_plugins_privacy.py`, `test_pm_send.py`, `test_pm_sent_cache.py`, `test_pm_sent_coverage.py`, `test_pm_sent_reconciliation.py`, `test_pre_push_root_guard.py`, `test_pre_push_secret_range.py`, `test_prior_session_selection.py`, `test_privacy_index.py`, `test_privacy_scan_file.py`, `test_project_import.py`, `test_project_research.py`, `test_project_since.py`, `test_projects.py`, `test_promo_matching.py`, `test_public_cards.py`, `test_public_readiness.py`, `test_public_scrub.py`, `test_push_context.py`, `test_redirect_host_policy.py`, `test_regrade.py`, `test_regrade_notion.py`, `test_repo_health.py`, `test_run_pages.py`, `test_rust_hash_experiment.py`, `test_rust_readiness.py`, `test_rust_vault_base64_parity.py`, `test_rust_vault_interop.py`, `test_second_user.py`, `test_server.py`, `test_slow_start.py`, `test_split_plugin_evidence.py`, `test_story_metrics.py`, `test_task_labels.py`, `test_task_links.py`, `test_teacher.py`, `test_telemetry.py`, `test_tests_affected.py`, `test_time_saved.py`, `test_tutor.py`, `test_v2_grader.py`, `test_vault.py`, `test_vault_plugins.py`, `test_visual_pictures.py`, `test_voice.py`, `test_watch_idle.py`, `test_watch_mail_plan.py`, `test_watch_probe.py`, `test_web_blocks.py`, `test_web_grader.py`, `test_web_seed.py`, `test_wizard.py`, `test_work.py`, `test_workday.py`, `watch_gate_child.py`
  - `tests/unit/` (219): `__init__.py`, `conftest.py`, `test_action_parity.py`, `test_activation_anchors.py`, `test_agent_skill_declaration.py`, `test_api_cache.py`, `test_batch_gate.py`, `test_browser_test_receipts.py`, `test_check_stories.py`, `test_checkup.py`, `test_checkup_html.py`, `test_claim_audit.py`, `test_clock_reads.py`, `test_connect_wizard.py`, `test_connectors_machines.py`, `test_corporate_exits.py`, `test_corporate_ready.py`, `test_data_show.py`, `test_day.py`, `test_daylog.py`, `test_deployed_commands.py`, `test_doctor_rust_deps.py`, `test_drill_session_input_ends.py`, `test_e2e_lib.py`, `test_e2e_results.py`, `test_e2e_runner.py`, `test_e2e_us52_pipes.py`, `test_eval_case_loading.py`, `test_exercise_cache_runtime_probe.py`, `test_exercise_complexity.py`, `test_exercise_diagnostics.py`, `test_exercises_cache.py`, `test_focus.py`, `test_gate_cache.py`, `test_gate_corporate.py`, `test_gate_inputs.py`, `test_goals.py`, `test_grader_findings.py`, `test_hosted_ci.py`, `test_hot_reload.py`, `test_import_memory_questions.py`, `test_install_prompt.py`, `test_interview_prep.py`, `test_issue_101.py`, `test_issue_110.py`, `test_issue_118.py`, `test_issue_141.py`, `test_issue_145.py`, `test_issue_147.py`, `test_issue_172.py`, `test_issue_175.py`, `test_issue_180.py`, `test_issue_180_threads.py`, `test_issue_183.py`, `test_issue_184.py`, `test_issue_185_feed.py`, `test_issue_185_pm.py`, `test_issue_185_signals.py`, `test_issue_185_teach.py`, `test_issue_186.py`, `test_issue_198.py`, `test_issue_199.py`, `test_issue_200.py`, `test_issue_210.py`, `test_issue_214.py`, `test_issue_214_why.py`, `test_issue_216.py`, `test_issue_226.py`, `test_issue_227.py`, `test_issue_229.py`, `test_issue_230.py`, `test_issue_232.py`, `test_issue_238.py`, `test_issue_239.py`, `test_issue_254.py`, `test_issue_258.py`, `test_issue_259.py`, `test_issue_260.py`, `test_issue_261.py`, `test_issue_263.py`, `test_issue_264.py`, `test_issue_265.py`, `test_issue_266.py`, `test_issue_267.py`, `test_issue_268.py`, `test_issue_269.py`, `test_issue_270.py`, `test_issue_271.py`, `test_issue_272.py`, `test_issue_274.py`, `test_issue_276.py`, `test_issue_280.py`, `test_issue_305.py`, `test_issue_307.py`, `test_issue_308.py`, `test_issue_309.py`, `test_issue_310.py`, `test_issue_312.py`, `test_issue_313.py`, `test_issue_314.py`, `test_issue_315.py`, `test_issue_327.py`, `test_issue_330.py`, `test_issue_331.py`, `test_issue_334.py`, `test_issue_336.py`, `test_issue_338.py`, `test_issue_339.py`, `test_issue_355_owner_steps.py`, `test_issue_356.py`, `test_issue_371.py`, `test_issue_372.py`, `test_issue_377_closed_today.py`, `test_issue_385.py`, `test_issue_389_outcomes.py`, `test_issue_389_resolution.py`, `test_issue_406.py`, `test_issue_408.py`, `test_issue_409.py`, `test_issue_412.py`, `test_issue_422.py`, `test_issue_423.py`, `test_issue_423_bundles.py`, `test_issue_423_eval_inputs.py`, `test_issue_423_eval_output.py`, `test_issue_423_keys.py`, `test_issue_423_metadata_temp.py`, `test_issue_423_metrics_output.py`, `test_issue_423_missing_key.py`, `test_issue_423_plugin_source.py`, `test_issue_426.py`, `test_issue_432.py`, `test_issue_438.py`, `test_issue_52.py`, `test_issue_60.py`, `test_issue_68.py`, `test_issue_70.py`, `test_issue_71.py`, `test_issue_72.py`, `test_issue_73.py`, `test_issue_74.py`, `test_issues_38_39.py`, `test_issues_43_46.py`, `test_judge_completion.py`, `test_learn.py`, `test_learnings_table.py`, `test_linkedin.py`, `test_live_health_seed.py`, `test_llm_evals.py`, `test_mail_linkedin.py`, `test_mcp_browser_fixture.py`, `test_mcp_fix.py`, `test_memory_sync.py`, `test_metrics_report.py`, `test_metrics_share.py`, `test_migrate_history.py`, `test_no_conflict_markers.py`, `test_notion_import.py`, `test_open_prs.py`, `test_open_work.py`, `test_outlook_connector.py`, `test_pinned_clock.py`, `test_playwright_server.py`, `test_plugin_commands.py`, `test_plugins_privacy.py`, `test_pm_send.py`, `test_pm_sent_cache.py`, `test_pm_sent_coverage.py`, `test_pm_sent_reconciliation.py`, `test_pre_push_root_guard.py`, `test_pre_push_secret_range.py`, `test_prior_session_selection.py`, `test_privacy_index.py`, `test_privacy_scan_file.py`, `test_project_import.py`, `test_project_research.py`, `test_project_since.py`, `test_projects.py`, `test_promo_matching.py`, `test_public_cards.py`, `test_public_readiness.py`, `test_public_scrub.py`, `test_push_context.py`, `test_redirect_host_policy.py`, `test_regrade.py`, `test_regrade_notion.py`, `test_repo_health.py`, `test_run_pages.py`, `test_rust_hash_experiment.py`, `test_rust_readiness.py`, `test_rust_vault_base64_parity.py`, `test_rust_vault_interop.py`, `test_second_user.py`, `test_server.py`, `test_slow_start.py`, `test_split_plugin_evidence.py`, `test_story_metrics.py`, `test_task_labels.py`, `test_task_links.py`, `test_teacher.py`, `test_telemetry.py`, `test_tests_affected.py`, `test_time_saved.py`, `test_tutor.py`, `test_v2_grader.py`, `test_vault.py`, `test_vault_plugins.py`, `test_visual_pictures.py`, `test_voice.py`, `test_watch_idle.py`, `test_watch_mail_plan.py`, `test_watch_probe.py`, `test_web_blocks.py`, `test_web_grader.py`, `test_web_seed.py`, `test_wizard.py`, `test_work.py`, `test_workday.py`, `watch_gate_child.py`
  - `tests/unit/` (219): `__init__.py`, `conftest.py`, `test_action_parity.py`, `test_activation_anchors.py`, `test_agent_skill_declaration.py`, `test_api_cache.py`, `test_batch_gate.py`, `test_browser_test_receipts.py`, `test_check_stories.py`, `test_checkup.py`, `test_checkup_html.py`, `test_claim_audit.py`, `test_clock_reads.py`, `test_connect_wizard.py`, `test_connectors_machines.py`, `test_corporate_exits.py`, `test_corporate_ready.py`, `test_data_show.py`, `test_day.py`, `test_daylog.py`, `test_deployed_commands.py`, `test_doctor_rust_deps.py`, `test_drill_session_input_ends.py`, `test_e2e_lib.py`, `test_e2e_results.py`, `test_e2e_runner.py`, `test_e2e_us52_pipes.py`, `test_eval_case_loading.py`, `test_exercise_cache_runtime_probe.py`, `test_exercise_complexity.py`, `test_exercise_diagnostics.py`, `test_exercises_cache.py`, `test_focus.py`, `test_gate_cache.py`, `test_gate_corporate.py`, `test_gate_inputs.py`, `test_goals.py`, `test_grader_findings.py`, `test_hosted_ci.py`, `test_hot_reload.py`, `test_import_memory_questions.py`, `test_install_prompt.py`, `test_interview_prep.py`, `test_issue_101.py`, `test_issue_110.py`, `test_issue_118.py`, `test_issue_141.py`, `test_issue_145.py`, `test_issue_147.py`, `test_issue_172.py`, `test_issue_175.py`, `test_issue_180.py`, `test_issue_180_threads.py`, `test_issue_183.py`, `test_issue_184.py`, `test_issue_185_feed.py`, `test_issue_185_pm.py`, `test_issue_185_signals.py`, `test_issue_185_teach.py`, `test_issue_186.py`, `test_issue_198.py`, `test_issue_199.py`, `test_issue_200.py`, `test_issue_210.py`, `test_issue_214.py`, `test_issue_214_why.py`, `test_issue_216.py`, `test_issue_223.py`, `test_issue_226.py`, `test_issue_227.py`, `test_issue_229.py`, `test_issue_230.py`, `test_issue_232.py`, `test_issue_238.py`, `test_issue_239.py`, `test_issue_254.py`, `test_issue_258.py`, `test_issue_259.py`, `test_issue_260.py`, `test_issue_261.py`, `test_issue_263.py`, `test_issue_264.py`, `test_issue_265.py`, `test_issue_266.py`, `test_issue_267.py`, `test_issue_268.py`, `test_issue_269.py`, `test_issue_270.py`, `test_issue_271.py`, `test_issue_272.py`, `test_issue_274.py`, `test_issue_276.py`, `test_issue_280.py`, `test_issue_305.py`, `test_issue_307.py`, `test_issue_308.py`, `test_issue_309.py`, `test_issue_310.py`, `test_issue_312.py`, `test_issue_313.py`, `test_issue_314.py`, `test_issue_315.py`, `test_issue_327.py`, `test_issue_330.py`, `test_issue_331.py`, `test_issue_336.py`, `test_issue_338.py`, `test_issue_339.py`, `test_issue_355_owner_steps.py`, `test_issue_356.py`, `test_issue_371.py`, `test_issue_372.py`, `test_issue_377_closed_today.py`, `test_issue_385.py`, `test_issue_389_outcomes.py`, `test_issue_389_resolution.py`, `test_issue_406.py`, `test_issue_408.py`, `test_issue_409.py`, `test_issue_412.py`, `test_issue_422.py`, `test_issue_423.py`, `test_issue_423_bundles.py`, `test_issue_423_eval_inputs.py`, `test_issue_423_eval_output.py`, `test_issue_423_keys.py`, `test_issue_423_metadata_temp.py`, `test_issue_423_metrics_output.py`, `test_issue_423_missing_key.py`, `test_issue_423_plugin_source.py`, `test_issue_426.py`, `test_issue_432.py`, `test_issue_438.py`, `test_issue_52.py`, `test_issue_60.py`, `test_issue_68.py`, `test_issue_70.py`, `test_issue_71.py`, `test_issue_72.py`, `test_issue_73.py`, `test_issue_74.py`, `test_issues_38_39.py`, `test_issues_43_46.py`, `test_judge_completion.py`, `test_learn.py`, `test_learnings_table.py`, `test_linkedin.py`, `test_live_health_seed.py`, `test_llm_evals.py`, `test_mail_linkedin.py`, `test_mcp_browser_fixture.py`, `test_mcp_fix.py`, `test_memory_sync.py`, `test_metrics_report.py`, `test_metrics_share.py`, `test_migrate_history.py`, `test_no_conflict_markers.py`, `test_notion_import.py`, `test_open_prs.py`, `test_open_work.py`, `test_outlook_connector.py`, `test_pinned_clock.py`, `test_playwright_server.py`, `test_plugin_commands.py`, `test_plugins_privacy.py`, `test_pm_send.py`, `test_pm_sent_cache.py`, `test_pm_sent_coverage.py`, `test_pm_sent_reconciliation.py`, `test_pre_push_root_guard.py`, `test_pre_push_secret_range.py`, `test_prior_session_selection.py`, `test_privacy_index.py`, `test_privacy_scan_file.py`, `test_project_import.py`, `test_project_research.py`, `test_project_since.py`, `test_projects.py`, `test_promo_matching.py`, `test_public_cards.py`, `test_public_readiness.py`, `test_public_scrub.py`, `test_push_context.py`, `test_redirect_host_policy.py`, `test_regrade.py`, `test_regrade_notion.py`, `test_repo_health.py`, `test_run_pages.py`, `test_rust_hash_experiment.py`, `test_rust_readiness.py`, `test_rust_vault_base64_parity.py`, `test_rust_vault_interop.py`, `test_second_user.py`, `test_server.py`, `test_slow_start.py`, `test_split_plugin_evidence.py`, `test_story_metrics.py`, `test_task_labels.py`, `test_task_links.py`, `test_teacher.py`, `test_telemetry.py`, `test_tests_affected.py`, `test_time_saved.py`, `test_tutor.py`, `test_v2_grader.py`, `test_vault.py`, `test_vault_plugins.py`, `test_visual_pictures.py`, `test_voice.py`, `test_watch_idle.py`, `test_watch_mail_plan.py`, `test_watch_probe.py`, `test_web_blocks.py`, `test_web_grader.py`, `test_web_seed.py`, `test_wizard.py`, `test_work.py`, `test_workday.py`, `watch_gate_child.py`
  - `tests/unit/` (218): `__init__.py`, `conftest.py`, `test_action_parity.py`, `test_activation_anchors.py`, `test_agent_skill_declaration.py`, `test_api_cache.py`, `test_batch_gate.py`, `test_browser_test_receipts.py`, `test_check_stories.py`, `test_checkup.py`, `test_checkup_html.py`, `test_claim_audit.py`, `test_clock_reads.py`, `test_connect_wizard.py`, `test_connectors_machines.py`, `test_corporate_exits.py`, `test_corporate_ready.py`, `test_data_show.py`, `test_day.py`, `test_daylog.py`, `test_deployed_commands.py`, `test_doctor_rust_deps.py`, `test_drill_session_input_ends.py`, `test_e2e_lib.py`, `test_e2e_results.py`, `test_e2e_runner.py`, `test_e2e_us52_pipes.py`, `test_eval_case_loading.py`, `test_exercise_cache_runtime_probe.py`, `test_exercise_complexity.py`, `test_exercise_diagnostics.py`, `test_exercises_cache.py`, `test_focus.py`, `test_gate_cache.py`, `test_gate_corporate.py`, `test_gate_inputs.py`, `test_goals.py`, `test_grader_findings.py`, `test_hosted_ci.py`, `test_hot_reload.py`, `test_import_memory_questions.py`, `test_install_prompt.py`, `test_interview_prep.py`, `test_issue_101.py`, `test_issue_110.py`, `test_issue_118.py`, `test_issue_141.py`, `test_issue_145.py`, `test_issue_147.py`, `test_issue_172.py`, `test_issue_175.py`, `test_issue_180.py`, `test_issue_180_threads.py`, `test_issue_183.py`, `test_issue_184.py`, `test_issue_185_feed.py`, `test_issue_185_pm.py`, `test_issue_185_signals.py`, `test_issue_185_teach.py`, `test_issue_186.py`, `test_issue_198.py`, `test_issue_199.py`, `test_issue_200.py`, `test_issue_210.py`, `test_issue_214.py`, `test_issue_214_why.py`, `test_issue_216.py`, `test_issue_223.py`, `test_issue_226.py`, `test_issue_227.py`, `test_issue_229.py`, `test_issue_232.py`, `test_issue_238.py`, `test_issue_239.py`, `test_issue_254.py`, `test_issue_258.py`, `test_issue_259.py`, `test_issue_260.py`, `test_issue_261.py`, `test_issue_263.py`, `test_issue_264.py`, `test_issue_265.py`, `test_issue_266.py`, `test_issue_267.py`, `test_issue_268.py`, `test_issue_269.py`, `test_issue_270.py`, `test_issue_271.py`, `test_issue_272.py`, `test_issue_274.py`, `test_issue_276.py`, `test_issue_280.py`, `test_issue_305.py`, `test_issue_307.py`, `test_issue_308.py`, `test_issue_309.py`, `test_issue_310.py`, `test_issue_312.py`, `test_issue_313.py`, `test_issue_314.py`, `test_issue_315.py`, `test_issue_327.py`, `test_issue_330.py`, `test_issue_331.py`, `test_issue_336.py`, `test_issue_338.py`, `test_issue_339.py`, `test_issue_355_owner_steps.py`, `test_issue_356.py`, `test_issue_371.py`, `test_issue_372.py`, `test_issue_377_closed_today.py`, `test_issue_385.py`, `test_issue_389_outcomes.py`, `test_issue_389_resolution.py`, `test_issue_406.py`, `test_issue_408.py`, `test_issue_409.py`, `test_issue_412.py`, `test_issue_422.py`, `test_issue_423.py`, `test_issue_423_bundles.py`, `test_issue_423_eval_inputs.py`, `test_issue_423_eval_output.py`, `test_issue_423_keys.py`, `test_issue_423_metadata_temp.py`, `test_issue_423_metrics_output.py`, `test_issue_423_missing_key.py`, `test_issue_423_plugin_source.py`, `test_issue_426.py`, `test_issue_432.py`, `test_issue_438.py`, `test_issue_52.py`, `test_issue_60.py`, `test_issue_68.py`, `test_issue_70.py`, `test_issue_71.py`, `test_issue_72.py`, `test_issue_73.py`, `test_issue_74.py`, `test_issues_38_39.py`, `test_issues_43_46.py`, `test_judge_completion.py`, `test_learn.py`, `test_learnings_table.py`, `test_linkedin.py`, `test_live_health_seed.py`, `test_llm_evals.py`, `test_mail_linkedin.py`, `test_mcp_browser_fixture.py`, `test_mcp_fix.py`, `test_memory_sync.py`, `test_metrics_report.py`, `test_metrics_share.py`, `test_migrate_history.py`, `test_no_conflict_markers.py`, `test_notion_import.py`, `test_open_prs.py`, `test_open_work.py`, `test_outlook_connector.py`, `test_pinned_clock.py`, `test_playwright_server.py`, `test_plugin_commands.py`, `test_plugins_privacy.py`, `test_pm_send.py`, `test_pm_sent_cache.py`, `test_pm_sent_coverage.py`, `test_pm_sent_reconciliation.py`, `test_pre_push_root_guard.py`, `test_pre_push_secret_range.py`, `test_prior_session_selection.py`, `test_privacy_index.py`, `test_privacy_scan_file.py`, `test_project_import.py`, `test_project_research.py`, `test_project_since.py`, `test_projects.py`, `test_promo_matching.py`, `test_public_cards.py`, `test_public_readiness.py`, `test_public_scrub.py`, `test_push_context.py`, `test_redirect_host_policy.py`, `test_regrade.py`, `test_regrade_notion.py`, `test_repo_health.py`, `test_run_pages.py`, `test_rust_hash_experiment.py`, `test_rust_readiness.py`, `test_rust_vault_base64_parity.py`, `test_rust_vault_interop.py`, `test_second_user.py`, `test_server.py`, `test_slow_start.py`, `test_split_plugin_evidence.py`, `test_story_metrics.py`, `test_task_labels.py`, `test_task_links.py`, `test_teacher.py`, `test_telemetry.py`, `test_tests_affected.py`, `test_time_saved.py`, `test_tutor.py`, `test_v2_grader.py`, `test_vault.py`, `test_vault_plugins.py`, `test_visual_pictures.py`, `test_voice.py`, `test_watch_idle.py`, `test_watch_mail_plan.py`, `test_watch_probe.py`, `test_web_blocks.py`, `test_web_grader.py`, `test_web_seed.py`, `test_wizard.py`, `test_work.py`, `test_workday.py`, `watch_gate_child.py`
  - `xtask/tests/fixtures/capture/` (2): `data_driver.py`, `http_driver.py`
  - `xtask/tests/fixtures/capture/observer/` (1): `sitecustomize.py`
  - `xtask/tests/fixtures/linux-observer/` (4): `child.py`, `export.py`, `parent.py`, `supervisor.py`
- **rust-27b, developer scripts, hooks and installers** (38 files):
  - `./` (2): `INSTALL.md`, `lefthook.yml`
  - `hooks/lefthook/pre-push/` (1): `privacy.sh`
  - `hooks/` (2): `pre-commit`, `pre-push`
  - `scripts/` (32): `api-timing.py`, `batch-gate.sh`, `check-activation-anchors.py`, `check-card-code.py`, `check-deployed-commands.py`, `check-docs.sh`, `check-sources.py`, `check-stories.py`, `check.sh`, `checkup.sh`, `ci-minutes.py`, `doctor.sh`, `e2e.sh`, `input-key.sh`, `install-launcher.sh`, `install.sh`, `leak-check.sh`, `learnings-table.py`, `metrics.sh`, `migrate-history.sh`, `open-prs.sh`, `open-work.sh`, `pm-sent-coverage.py`, `proof.py`, `public-readiness.py`, `public-readiness.sh`, `report-html.sh`, `rust-readiness.sh`, `setup.sh`, `tests_affected.py`, `verify-push-context.py`, `visual-pictures.sh`
- **rust-27c, e2e stories** (114 files):
  - `tests/e2e/` (110): `fake-judge.py`, `lib.sh`, `live_health_seed.py`, `us-01-setup.sh`, `us-04-strategy.sh`, `us-05-drill.sh`, `us-06-progress-chart.sh`, `us-07-evidence.sh`, `us-08-backup.sh`, `us-09-promo.sh`, `us-10-plan.sh`, `us-100-work-day-truth.sh`, `us-101-live-listening.sh`, `us-102-work-day-start.sh`, `us-103-work-day-watch.sh`, `us-104-question-records.sh`, `us-105-work-day-timing.sh`, `us-106-end-of-day.sh`, `us-107-project-sessions.sh`, `us-11-review.sh`, `us-110-pm-promise-outcomes.sh`, `us-12-plugin.sh`, `us-13-privacy.sh`, `us-14-connectors.sh`, `us-15-machines-sync.sh`, `us-16-linkedin.sh`, `us-17-interview.sh`, `us-18-prep.sh`, `us-21-mail.sh`, `us-22-plugin-new.sh`, `us-23-day-watch.sh`, `us-24-day-next.sh`, `us-25-day-plan.sh`, `us-26-sources.sh`, `us-27-stories-skills.sh`, `us-28-ladder-import.sh`, `us-29-second-person.sh`, `us-30-hot-reload.sh`, `us-31-changes.sh`, `us-32-research.sh`, `us-33-patterns.sh`, `us-34-skill-practice.sh`, `us-35-web-app.sh`, `us-36-plan-ahead.sh`, `us-37-web-api.sh`, `us-38-notion-import.sh`, `us-39-flashcards.sh`, `us-40-corporate-rehearsal.sh`, `us-41-focus-dashboard.sh`, `us-42-connect.sh`, `us-43-data-show.sh`, `us-43-encryption-at-rest.sh`, `us-44-public-study-deck.sh`, `us-45-teacher.sh`, `us-46-exercises.sh`, `us-47-goals.sh`, `us-48-job-choice.sh`, `us-49-mistakes.sh`, `us-50-work-projects.sh`, `us-51-project-research.sh`, `us-52-daily-log.sh`, `us-53-actions-and-slack.sh`, `us-54-metrics-share.sh`, `us-55-second-user.sh`, `us-55-split-plugin-evidence.sh`, `us-56-project-explain.sh`, `us-57-voice-practice.sh`, `us-58-action-feedback.sh`, `us-59-pm-update.sh`, `us-60-project-import.sh`, `us-61-work-feed.sh`, `us-62-notifications.sh`, `us-63-today-open-asks.sh`, `us-64-fast-views.sh`, `us-65-standup-report.sh`, `us-66-llm-evals.sh`, `us-67-run-pages.sh`, `us-68-project-memory-sync.sh`, `us-69-project-push.sh`, `us-70-task-links.sh`, `us-71-web-sign-in.sh`, `us-72-every-control.sh`, `us-73-page-order-and-paging.sh`, `us-74-inbox-for-new-users.sh`, `us-75-visual-stories.sh`, `us-76-comfort-budget.sh`, `us-77-project-watch.sh`, `us-78-team-feed.sh`, `us-79-repo-health.sh`, `us-80-learn-project.sh`, `us-81-outlook-sign-in.sh`, `us-82-active-now.sh`, `us-83-learn-replay-tour.sh`, `us-84-decision-signals.sh`, `us-85-handoff.sh`, `us-86-time-saved.sh`, `us-87-impact.sh`, `us-88-ladder-grade.sh`, `us-89-field-telemetry.sh`, `us-90-review-ask.sh`, `us-91-agent-activity.sh`, `us-93-prep-readiness.sh`, `us-94-work-day.sh`, `us-95-standup-proofs.sh`, `us-96-work-day-stages.sh`, `us-97-live-feed.sh`, `us-98-reply-drafts.sh`, `us-99-promises.sh`, `web-seed-and-serve.sh`, `web_seed.py`
- **rust-27d, evals** (39 files):
  - The native `eval-cases --cli` runner gives a bare `privacy scan` its own
    temporary checkout with one tracked example document. It clears Git
    overrides for setup and scan. If Git cannot create the fixture, the
    case fails before either command runs. The Python runner remains the
    reference for this comparison (#1747).
  - `evals/` (4): `README.md`, `rubric.md`, `run.py`, `run.sh`
  - `evals/cases/` (35): `001-start-session.yaml`, `002-job-hunt.yaml`, `003-interview-drill.yaml`, `004-work-companion.yaml`, `005-promo-research.yaml`, `006-corporate-setup.yaml`, `007-weekly-review.yaml`, `008-day-planner.yaml`, `009-day-watch.yaml`, `010-privacy-guard.yaml`, `011-linkedin-profile.yaml`, `012-interview-coach.yaml`, `013-inbox-triage.yaml`, `014-company-research.yaml`, `015-best-practices.yaml`, `016-browser-research.yaml`, `017-notion-import.yaml`, `018-card-explainer.yaml`, `018-corporate-plugin.yaml`, `019-teacher.yaml`, `020-learn-project.yaml`, `021-voice-practice.yaml`, `022-project-push.yaml`, `023-project-explainer.yaml`, `024-live-feed.yaml`, `024-work-day.yaml`, `025-promises.yaml`, `026-project-sessions.yaml`, `027-access-blockers.yaml`, `027-cross-host.yaml`, `027-work-mcp-repair.yaml`, `027-work-readiness.yaml`, `027-work-start-freshness.yaml`, `028-late-wrap-up.yaml`, `028-pm-content.yaml`
- **rust-27e, CI workflows** (3 files):
  - `.github/workflows/` (3): `ci.yml`, `public-readiness.yml`, `visual-pictures.yml`
- **Assertions left for rust-27** (50 test files with no domain owner): `us-01-setup.sh`, `us-27-stories-skills.sh`, `us-34-skill-practice.sh`, `us-35-web-app.sh`, `us-36-plan-ahead.sh`, `us-58-action-feedback.sh`, `us-66-llm-evals.sh`, `us-72-every-control.sh`, `us-73-page-order-and-paging.sh`, `us-75-visual-stories.sh`, `us-76-comfort-budget.sh`, `test_issue_327_native.py`, `test_issue_327_native_cleanup.py`, `test_activation_anchors.py`, `test_batch_gate.py`, `test_browser_test_receipts.py`, `test_check_stories.py`, `test_checkup_html.py`, `test_claim_audit.py`, `test_clock_reads.py`, `test_doctor_rust_deps.py`, `test_drill_session_input_ends.py`, `test_e2e_lib.py`, `test_e2e_results.py`, `test_e2e_runner.py`, `test_e2e_us52_pipes.py`, `test_gate_cache.py`, `test_gate_inputs.py`, `test_hosted_ci.py`, `test_install_prompt.py`, `test_issue_175.py`, `test_issue_280.py`, `test_issue_327.py`, `test_learnings_table.py`, `test_mcp_browser_fixture.py`, `test_metrics_report.py`, `test_migrate_history.py`, `test_no_conflict_markers.py`, `test_open_prs.py`, `test_open_work.py`, `test_playwright_server.py`, `test_pre_push_root_guard.py`, `test_pre_push_secret_range.py`, `test_public_readiness.py`, `test_push_context.py`, `test_rust_hash_experiment.py`, `test_rust_readiness.py`, `test_tests_affected.py`, `test_visual_pictures.py`, `test_web_seed.py`
- **Test twins (#452)**: five Python test files retired with Rust twins. `test_issue_58.py` moved to `crates/cbcli/tests/icloud_backup_and_drafts.rs`. `test_project_explain.py` and the parts of `test_learn_replay_tour.py` that no `rust12` parity row read moved to `crates/learn/tests/component.rs`; the other replay and tour assertions are `rust12` rows. `test_cards.py` moved to `crates/tutor/tests/component.rs`. `test_issue_234.py` moved to `crates/cbcli/tests/feed_transcript.rs` and new `rust13` `*-transcript` rows.

#### rust-28: Retire the old implementation and verify fresh-machine releases (4 files)

- `./` (3): `.python-version`, `pyproject.toml`, `uv.lock`
- `src/careerbrew/` (1): `py.typed`

## Replaying train f inbox failures (#303, #1236)

**Hypothesis.** Saving both attempts at a group decision preserves the
partial writes and retry behavior when Python is absent.

**Measurement.** Run `heavy-run scripts/step-oracle.sh record step_sealed_update step_sealed_projects step_rust13`.
Compare the sealed case maps with the train and run
`heavy-run scripts/step-oracle.sh replay` before environment setup.

**Success.** Zero changed sealed answers and zero lost exit, file or
event checks on either attempt. All three suites pass without Python.

**Pivot.** Investigate any changed sealed answer or mismatched observation
before using the refreshed records.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## Replaying checkup, work, drafts and learning (#1236 package 1)

**Hypothesis.** A fixed Git index and recorded negative controls let
five more suites replay without Python. For sealed day files the comparison
must still cover their contents after decryption.

**Measurement.** Run the recorder twice from the same pinned tree.
Compare the JSON bytes. Replay from a clean checkout and count live suites.

```sh
heavy-run scripts/step-oracle.sh record step_rust28a_checkup step_rust29a step_rust28l step_rust10 step_rust12
heavy-run scripts/step-oracle.sh replay
git grep -L 'mod oracle;' -- 'crates/cbcli/tests/step*.rs' | wc -l
```

**Success.** All 50 existing tests pass, five fewer suites start Python,
zero differences between recordings and zero runtime refusal changes.

**Pivot.** Retain live comparison for any unstable record, lost control
or need for Python during replay.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Setup for a command that still refuses runs once under the pinned
recorder. The test stores its synthetic files and inputs separately
from the expected CLI output. Replay rejects changed inputs. It restores
sealed files with a fresh home key and keeps the eight deliberately
different inputs as independent controls.

The study project uses a fixed synthetic source. A product README change
therefore cannot affect the expected learning results. The day fixture
pins setup timestamps and resource samples before either CLI sees the
home. It checks the contents of the decrypted files after each run.
The plugin checks replace only the generated plugin name in paths and
keep the policy and tamper tests.

### Offline checkup in the start suite (#303)

**Hypothesis.** Giving the start suite the same CPU probe as the other
checkup cases removes the extra macOS failure. Linux skips the probe.
Before the web build, both hosts must report one failed check for the
missing bundle. After the build, the checkup suites compare the remaining
rows, report file names and event count. The start suite uses the same
comparison after it removes the generated timestamps.

**Measurement.** Run `heavy-run scripts/step-oracle.sh record step_rust28a`
and replay that suite with and without a system CPU probe on the tool path.

**Success.** Both runs pass the start suite. Before the build, offline checkup reports
10 of 11 checks passed and one blocker. The exit code, event counts and
report files still match the Python record.

**Pivot.** If either run differs, inspect the failing check before
changing the comparison.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Replay safeguards (#303)

**Hypothesis.** A refusal contract must reject an unexpected success even
when its output matches. A changed tool script must invalidate its case.
An empty suite or unused answer must fail before CI can report success.

**Measurement.** Run `heavy-run scripts/step-oracle.sh replay` and the
focused refusal, signature and socket tests. Review all changed answers.

**Success.** Reject every planted fault. All registered suites run at
least one test and use all answers. One transient port collision recovers.
Both hosts start weekly sharing with zero review rows and add two.

**Pivot.** Retain the live comparison if a required refusal can pass as
served, a changed input goes undetected or the two hosts disagree.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## Recorded component answers (#303, #1236)

**Hypothesis.** For components with exact output comparisons, a digest
of each pinned response preserves byte equality without starting Python.
The Rust binary must still pass all value checks and leak controls.

**Measurement.** Run `heavy-run scripts/component-oracle.sh record` in
UTC and Tokyo and compare the results. Run
`heavy-run scripts/component-oracle.sh replay` with no virtual environment.

**Success.** Seven components pass twice without Python. Both recordings
are identical. One changed input and one changed response both fail.

**Pivot.** Keep a live oracle for any case that needs different file,
event or numeric comparisons or cannot reproduce its normalized output.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The component test records the exit code and SHA-256 of the complete
normalized Python report after checking the live Rust answer. It signs
the command arguments and the component specification, including the
synthetic environment. The test still checks the native case IDs,
individual values and file markers at replay. The MCP case supplies a
fixed server map on Linux and macOS. Both expect the same rows.

Run `heavy-run scripts/component-oracle.sh record` to refresh rust-05
through rust-18 and rust-20 to rust-24. Review every
change to `components.json`. Replay in a
checkout without `.venv`. The live baseline and timing commands still
use the Python scripts.

### More exact component reports (#303, #1236)

**Hypothesis.** The feed, live, workday, day and voice drivers can replay
all 52 listed cases without starting Python or changing their checks.

**Measurement.** Compare two runs of `heavy-run scripts/component-oracle.sh record`
in UTC and Asia/Tokyo. Repeat `heavy-run scripts/component-oracle.sh replay`
with no virtual environment.

**Success.** Five more reports match exactly, all seven existing records
stay unchanged and both runs use all 12 answers.

**Pivot.** Leave a component live on the first host-specific mismatch or
if replay would need to omit a value check.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The replay path supplies Git, `shasum` and the programs for the
workday checks. It uses `true`, `false` and `sh` for the
workday rechecks. The signal case expects exit -15. The notification
fixture supplies a fake notifier and selects the Darwin adapter on both
platforms. Linux must produce the same synthetic notification log.
The voice driver uses local test programs and a temporary certificate.

### Replay with file, numeric and fault checks (#303, #1236)

**Hypothesis.** Five more comparisons can replay without weakening the
checks for generated files, ordered writes, float values and planted defects.

**Measurement.** Run `heavy-run scripts/component-oracle.sh record` and
`heavy-run scripts/component-oracle.sh replay` in UTC and Asia/Tokyo.
Compare the two files and all prior entries.

**Success.** The 40 listed cases agree in both zones. All five existing
faults remain observable. One changed file, reordered write, missing float
or out-of-range number fails. The first 12 records stay unchanged.

**Pivot.** Keep a live comparison if any fault goes undetected or an
unchanged report cannot replay on both runs.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

For rust-18 the record signs the sorted file tree and ordered write log.
For rust-20 it signs the report with the float positions intact and keeps
the typed values in order. Compare those with the original absolute and
relative tolerances. Rust-16, rust-21 and rust-22 still run the faulty
drivers. The standalone Python exercise result must match its full
report during recording. Replay checks that full report before it
compares the faulty result.

### Learning and report replay (#303, #1236)

**Hypothesis.** Capturing the nested pytest commands of rust-12 and
checking the platform fields of rust-24 independently will let all 19
component comparisons run without Python.

**Measurement.** Repeat `heavy-run scripts/component-oracle.sh record`
and `heavy-run scripts/component-oracle.sh replay` in UTC and Asia/Tokyo.
Compare all records and count Python starts on the replay path.

**Success.** All 19 reports agree, zero comparisons launch Python,
and one changed nested input or incorrect platform field fails.

**Pivot.** Leave a comparison live if a changed input passes or a
platform difference cannot be checked before normalization.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The pinned environment includes pytest for the learning exercise. The
two engines must run the same five nested checks on the toy repository.
Each call records its exit code and signs the arguments, test and source.
Replay checks those inputs and the search path before returning the code.
It still checks the clone and the edits to the exercise.

The reports test checks each telemetry event against the machine's
expected OS and architecture before replacing those two labels. Linux
x86-64 expects `linux` and `x64`. An Apple silicon Mac expects `darwin`
and `arm64`. Other fields, including the version, stay in the digest.

#### Check the host before comparing feed and exercise reports

**Hypothesis.** Checking the system offset and the two sandbox fields
before signing the report will let Linux and macOS share both records.
The feed case clears `TZ`. The exercise case reports the address-space
limit and the signal that ended the CPU probe.

Recording first compares the full Python and Rust output byte for byte.
For the digest, check the feed time against the system zone on the fixture
date, then use UTC. Check all four copies of the memory result and the CPU
signal. Linux expects a limited address space and SIGKILL. macOS expects
the inherited address space limit and SIGXCPU. After those checks, use the Linux
values in the digest. A single wrong copy fails replay.

**Measurement.** Run `scripts/component-oracle.sh record` and
`scripts/component-oracle.sh replay` in UTC and Asia/Tokyo.
**Success.** Both records match in both zones, the other 17 stay unchanged
and each of three wrong host values fails.
**Pivot.** Keep a live comparison if even one wrong value passes.
**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The audit also found that rust-11 includes today's date in the unpinned
memory header. Expect replay to survive a date change by checking the
header against the run date in the system zone. A planted stale day must
fail. Check the same comparisons with TZ unset and with a finite inherited
address space limit. Expect 16 unchanged records after this extra check.

### Native web case replay (#303, #1236)

**Hypothesis.** Signing each normalized HTTP answer lets native cases
check status, headers, body, browser calls, files and event order without
starting the Python server. Forwarded cases still need their handler.

**Measurement.** Run `heavy-run scripts/web-oracle.sh record` against
the pinned Python checkout. Compare two recordings and replay with
`heavy-run scripts/web-oracle.sh replay` in UTC and Asia/Tokyo with no
virtual environment.

**Success.** All 258 native cases match on the event and silent runs.
The clock without an offset retains its inbox comparison. No missing,
extra or duplicate cases. A one-byte change to a response or request fails.

**Pivot.** Keep a case live if an input cannot be fixed across machines,
an existing assertion would be lost or a planted fault passes.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

After adding a native case to `tests/fixtures/web/rust25-cases.json`,
run `heavy-run scripts/web-oracle.sh record` in a checkout with the
pinned commit. Review the changes to `xtask/tests/fixtures/oracle/web.json`.
The recorder supplies the current cases to the pinned handler. If the
reference itself changes, move the pin in the script and
`xtask/tests/support/web_answers.rs` together. Replay needs no Python.

The recorder compares the full normalized lines in one synthetic home.
The record stores digests of requests, the seed and case order, and
responses including files and events. A new home has different inodes
and modification times. Replay checks that the three successful
`/api/changes` versions agree and contain 16 lowercase hex digits before
replacing that field. The shared-home comparison still compares those
values exactly. Both Linux and macOS use a browser stub and a path with
no desktop applications. The no-offset clock applies to the four inbox
cases from #1255 and `pm-draft-save`. A minute-precision local clock
uses the settings zone when the feed saves the draft timestamp. Forwarding and live baseline measurements still run
the Python handler.

Only recording compares native web responses with Python in this suite.
The recorder saves SHA-256 digests of the pinned `src/careerbrew/server.py`
and `tests/oracles/rust25.py`. The `pinned_web_sources_still_match` test in
`repository_checks`, run by `scripts/replay-source-guard.sh`, fails on a
one-byte change to either file. Review the change, update both pins and
record again. The check covers those two sources, not every imported module.

A second test starts the native server on an OS-assigned port. Two reads
of `/api/changes` must agree. A write under the synthetic work directory
must change the version. A final read must keep that new version.

#### Check the replay environment and source files

**Hypothesis.** Passing TZ to the web child, probing changes around a write
and checking the two pinned Python sources will expose stale web answers.
**Measurement.** Run `scripts/web-oracle.sh replay` in UTC and Asia/Tokyo,
then run `scripts/replay-source-guard.sh`.
**Success.** Both runs agree on all native cases. A constant version, a
version that moves without a write and one changed byte in either Python
source must all fail.
**Pivot.** Keep the affected comparison live if one fault passes.
**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## Keep this page true

- This page is the plan. A Rust task issue (label `tasks.md`) holds
  the task's own Hypothesis, Measurement, Success, Pivot and Anchor. When they
  differ, fix both in the same pull request.
- A step that lands updates [Current state](#current-state), its row in the
  [owner map](#every-module-has-an-owner-step), and (for `rust-00`)
  [State of rust-00](#state-of-rust-00).
- A new or moved CLI handler or test file changes the owner map. Regenerate the
  handler and test-file columns in the same pull request.
- A change to the order, a limit or a contract is a plan change. Pre-register
  it here before the code, with its reason.
- Plain, short sentences. No private data, no machine paths, no old pull
  request numbers. Check with `uv run careerbrew privacy scan --file docs/rust-migration.md`.

### Native release decisions (#303)

- **Hypothesis**: The offline Rust gate can reproduce the release decision and subject-only notes without credentials or publishing. Compare it with the original script.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test release_checks` on synthetic workflow triggers, stale tips, check reruns, missing and failed checks, version tags, breaking changes and escaped subjects (compare JSON values and exact notes).
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 1c3718c4439ca235220f204453b908fc38e5e3c6 is `scripts/release-on-need.py`. The native tests replay its recorded outputs.
Resource measurements wait for the hosted migration batch.

Run `cargo run --locked -p careerbrew-xtask --bin release-checks` with
one JSON object on stdin. The `op` field selects a replay.

- `workflow` takes `event`, `payload`, `candidate`, `main` and `ci` and returns a boolean and a reason.
- `checks` takes `runs` and optional `required` names. It returns `pass`, `blocked` or `pending` and a reason.
- `plan` takes `repo`, reachable `tags`, the optional project version `file` and `commits`
  since the latest reachable version. Each commit has a subject and optional body.
  It returns the version, tag, bump, previous tag and notes, or null for no release.

The replay runs offline. The [release workflow](ci.md#native-release-gate-and-plan-303)
uses the same policy through two subcommands. `gate` fetches the main
tip and reads CI and check results. `plan` checks the tip again, reads
reachable tags and commits, and writes subject-only notes. Only the
existing publish step can create the tag or release.

Run `heavy-run cargo test --locked -p careerbrew-xtask --bin release-checks --test release_checks --test release_driver`.
Each case owns a temporary checkout and a stub GitHub API.
The tests use no credentials.

### One reader for private terms (#1290)

- **Hypothesis**: with one reader, Rust and Python find the same private terms in every place that sends text out.
- **Measurement**: `rg -c "fn sensitive_terms\(" crates --glob '!**/tests/**'` and the cases in `crates/cbcli/tests/step_one_reader.rs` on hosted Linux.
- **Success**: 1 reader (before: 5) and all 5 case groups match Python.
- **Pivot**: 2 or more callers cannot use the shared reader without a new crate dependency cycle.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

`careerbrew_setup::redaction::sensitive_terms` is the only reader.
When it cannot read an input it gives no list, and the caller stops before any output.

One case is stricter than Python.
A plugin manifest can name a terms file that is gone, and Python reads that as no terms.
Rust stops, names the plugin, and does not hand the command to Python.
`careerbrew plugin` commands are still handed over, because they repair the plugin.

The test replays the answers of `privacy.sensitive_terms()` and `privacy.redact` for the same made-up home.
Refresh them with the [hosted recorder](#adding-a-recorded-suite) and `suites=step_one_reader`.
The test also counts how often each source names one of the reader's inputs, and fails above the allowed count.
An error names the input that failed and how to repair it, and holds no term.
Python does not treat a Cyrillic look-alike letter as the Latin one, so Rust does not either.

## Recorded plugin, connector and proof tests (#1236 package 1)

**Hypothesis.** A fixed synthetic repository and explicit normalization
of temporary paths and loopback addresses let plugin installation, new
user setup, readiness, proof history and connector tests replay without
Python. Keep the proof terminal refusal and the actual HTTP exchanges.

**Measurement.** Record twice from the pinned tree. Compare the JSON bytes.
Run replay in a clean checkout. Count live suites before and after.

```sh
heavy-run scripts/step-oracle.sh record step_plugin_install step_rust19proofs step_rust28b_newuser step_rust28c_ready step_rust29b
heavy-run scripts/step-oracle.sh replay
git grep -L 'mod oracle;' -- 'crates/cbcli/tests/step*.rs' | wc -l
```

**Success.** All 33 existing tests pass, zero changed recording bytes,
five fewer live suites, zero runtime refusal changes.

**Pivot.** Keep a live test on any mismatch, lost negative control or
dependency on a local Python installation.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Each case owns a fresh temporary directory. The canonical path length is
fixed so sealed files that contain the path keep a stable size. In plain
text and stdout the harness substitutes the case directory and, for the
network tests, the loopback server address. It keeps the URL path, written
file digests and event checks.

The recorder replaces each test's home with `<home>` before replacing
the parent with `<root>`. The new-user help names a public feedback
destination. Compare the entire output by SHA-256 for that message so
the fixture keeps no account name. The recorder compares the unmodified
text against Python first.

Machine readiness scans a temporary Git index with one tracked file. The
plugin tests supply a synthetic machine role directly through the store.
They create the local plugin before supplying the profile and redaction
terms for the tested command. Proof history checks the native refusal on
a real pseudoterminal. No Python PTY process runs in replay.

### The day inbox in the shared library (#1255)

`careerbrew-day` holds the inbox (`inbox.rs`) and its signal weights (`signals.rs`).
The CLI and the web app use the same code.

Native for every item type except the refusals below: `day accept`, `day dismiss`, `day reopen`, `day answer`, `day accept-all`, `day dismiss-all` and `GET /api/inbox`.
Before, the six commands were native only for decisions that change nothing but the inbox file.
`day inbox` was already native and now reads through the library.

Still in Python: `POST /api/inbox/*` and `POST /api/inbox-group/*`.
Both answer with the whole day log, which has no Rust code yet.

A group is saved one item at a time, as Python saves it: the item's records, their event rows, `inbox.json`, then the decision's event row.
The inbox lock is held for the whole group, and a first pass in memory finds every refusal before the first write.
When a write fails, the items before it stay decided, Python does not run the command again, and the exit code is Python's.
A repository or `/browse/KEY` link given as another kind fails natively with Python's error.

Rust refuses before its first write, and Python then runs the command:

- accepting a `feed-task` or a `feed-rule` item;
- a `tasks.yaml` that Python would rewrite in another form, or one with an old `link` field;
- a source ref that Python would rewrite;
- a memory answer that names a folder, `~` or `MEMORY.md`;
- an unusual Jira or GitHub web host;
- an inbox item with an unexpected shape, an unreadable time or a time that is not text;
- an inbox `text`, `title` or `link` that is not text;
- a `signal-resets.json` that is not a map with a map of resets;
- a task or project that is gone, a ladder that is not text, or an unknown competency with unusual characters;
- on the web route only, an installed plugin (`plugins.lock.json`).

- **Hypothesis**: One inbox library makes the inbox decisions and `GET /api/inbox` native with the same output, files and event rows as Python.
- **Measurement**: `cargo test --locked -p careerbrew-cli --test step_rust13 --test step_rust16` and `uv run pytest tests/unit/test_rust25_component.py` on hosted Linux.
- **Success**: 100% of the compared cases match and 0 writes happen before a refusal.
- **Pivot**: More than 3 item types that need a refusal stop the port. The count now is 2.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## Five recorded CLI suites (#1236 package 1, #303)

**Hypothesis.** Recorded Python answers let telemetry, peer transfers,
proof intake, watcher status and workday tests run without Python. Replacing
only the per-test temporary directory in path arguments keeps comparisons
stable across checkouts. The remaining path components must still match.

**Measurement.** From a clean checkout, run the following twice and compare
the JSON files. Replay with no virtual environment and no Python on PATH.

```sh
heavy-run scripts/step-oracle.sh record step_rust02 step_peertransfer step_rust19intake step_rust23 step_rust29g
heavy-run scripts/step-oracle.sh replay
git grep -L 'mod oracle;' -- 'crates/cbcli/tests/step*.rs' | wc -l
```

**Success.** All 11 original tests and the new watcher control pass in both
modes. The records match
byte for byte. Five fewer step suites start Python. Relative to #1245 alone
the count drops from 52 to 47. No runtime refusal changes.

**Pivot.** Keep live checks for any suite with an unstable record, a missing
native control, a path mismatch or a single failure in isolated replay.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## Answers for missing records and naive pinned times (#1278)

**Hypothesis.** Many initialized-home rows need Python's answer text, not a new feature.
**Measurement.** Run `scripts/step-oracle.sh record step_unported_answers` and `cargo xtask python-need --write`.
**Success.** The 37 rows of #1278 become 5 or fewer. Each command keeps a recorded valid case where its output is repeatable.
**Pivot.** More than 10 commands refuse their valid case.
**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

A pinned `CAREERBREW_NOW` without a zone is local time.
A final `Z` reads as `+00:00` in `careerbrew_vault::clock`, so no reader refuses it (#2081).
A planner read such as `day plan` takes a pin with an offset only when the local zone has that offset all that day; any other offset stays with Python (#2111).
`rust16::pin_naive_clock` writes it back with the zone's offset.
A value that is not a time stays with Python, which prints its own error.
`work session handoff` and the question stamp commands no longer need a UTC clock: `rust16::pin_local_clock` reads the local offset, and stored stamps keep it.
A time Python cannot hold stays with Python: an impossible field, or the first or last day of the calendar.
`Ctx::python_error` prints the answer of an error that `cli.main` catches.
`backup verify` with a backup is not recorded: the backup name holds the wall clock.
The second batch answers bad input files: `draft fit`, `draft route` and `draft judge` on text that is not JSON, `learn tour add`, `peer import`, `work proofs save` and `import`, `learn note` and an unpaired `sync export`.
Each parser answer is given only when its text is certain, for example when `json.loads` stops at the first character.
Other bad input still goes to Python.
The web action `backup.verify` with no backup is answered natively too.
A `--set` file that cannot be read, a `~` path and a folder without read permission stay with Python.

**Narrower plugin guards, second part (#1248).** A plugin lock alone no longer
sends these to Python: the `rust04` commands, `draft` and `work claim` /
`work agent` commands, `notify list` and `status`, `work live stop`, the `work
session` commands, `day question list` and `close`, `day handoff`, and closing
or stepping a promise. They refuse when a plugin grants business reading.
`rust04` uses only the plugin terms, so a grant does not matter there.
The feed, notifications and day commands check the inputs listed below.
`backup restore` refuses a destination inside the data folder.

### Seven plugin guard modules (#1248)

**Measured on F2 in #1346**. All 17 eligible commands in these files became
native. The plugin count fell from 158 to 141. The forecast in commit
`46616d6a8` included commands outside those files.

Run `cargo xtask python-need --write` to measure the plugin rows.
Record `scripts/step-oracle.sh record step_plugin_inputs` for the signed
plugin. Compare status, output, files and events with pinned Python.

The seven modules read installed terms before writing. A broken lock,
manifest, policy or terms file hands the command to Python. The following
checks cover the other inputs.

| Commands | Plugin inputs and limits |
|---|---|
| `ops`, `jobs levels`, peer transfer, proof intake and edits, sync export | Only terms affect the supported paths. Proof writes report counts or ids. |
| `work proofs list` and `view`, `data show` | Python renders a grant to show business text. Rust handles the restricted view. |
| Reports and bulk data commands | Terms cover printed text and the public export scan. The fresh-home review still needs Python for plugin setup history. |
| `mail scan` | Skip Outlook sources when the connector is forbidden. Python reads plugin evidence sources when Outlook is allowed. |
| `research page` | Reject invalid URLs before network access. Python handles HTTPS and host policy. |
| `sync import` | Read the team ladder when no incoming or saved ladder wins. Python validates plugin ladder files. |
| `backup create` | Filter expanded destinations by policy before creating an archive. Python checks cloud paths on corporate machines. |

The recorded tests use the signed census plugin and synthetic restrictions.
Keep the redaction term inside the temporary report. If it appears in
recorded arguments, the repository scan finds it in the fixture itself.

### Feed, live work and day plugin inputs (#1248)

- **Hypothesis**: Reading the policy, installed names, resources and workflow settings each command uses will remove at least 20 more plugin-only Python dependencies without disclosing a blocked term.
- **Measurement**: Run `cargo xtask python-need --write` after combining #1333 with #1346. Compare the plugin rows against that baseline. Record `step_plugin_inputs` under the default clock zone and with `CAREERBREW_TEST_ZONE=America/New_York`. Check output, status, files and events.
- **Success**: At least 20 additional native commands, 0 new dependencies, 0 parity differences and 0 disallowed exports.
- **Pivot**: Retain a narrow refusal before writing for any unsupported input. Report the next cause if fewer than 10 commands improve.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The first measurement against #1333 and #1346 moved 31 rows in
these modules. After #1369 the New York census moved 36, from 118 to
82 plugin-home rows that need Python. Each of the 36 has a recorded
case with business reading denied.

The census counts a native answer to invalid input. Train H already
handles missing sessions and handoff writes with a local clock. Against
that baseline 38 more commands run natively in the plugin home.
The total needing Python falls from 102 to 64. The combination also
handles `day inbox` with the initial files and the two local-clock
question commands, `check-text` and `stamp`.

Train I adds the local page writer for `day render`. With the plugin
checks, 39 more commands run in Rust. The count drops from 96 to 57
in the plugin home. It stays at 35 after init and 65 on a terminal.
Like Python, the owner’s local HTML page keeps row details. The JSON
summary excludes those details and redacts the remaining fields.
The paired test checks the page, summary and terminal output.

The handlers read the plugin policy and redaction terms before writing.
Python handles unreadable inputs and grants to read business text.

| Commands | When Python still handles a plugin input |
|---|---|
| Feed and team edits | A plugin contributes a roster to a team edit, mark or retriage. Feed cycles and live start or status defer for plugin sources. Team feed defers for team project priority. |
| Notifications | List, check, status and act defer for unreadable team settings or a team minimum priority. List also defers for a team project priority. |
| Day checks, updates and questions | Day check needs Python to inspect the Agentfiles of installed plugins. Local checkout paths, plugin steps, skills, commands or team work days can change plan inputs. The active-day check does not build a plan. |
| Day wrap and loop | Team settings supply work hours, days or wrap time. |
| Inbox and suggestions | The inbox needs plugin evidence, proof resources or ranking defaults. A group decision needs team project priority. Single decisions load saved items directly. Answers defer for unreadable team settings or a team ladder. Python stores suggestions for an installed plugin. |

The export cases put a plugin term in a public report and a peer lesson.
The display cases check the replacement text in `data show` and
`work proofs list`. The backup case checks which destination receives
the archive and compares the restored files.

### Plugin redaction and policy controls (#1248)

- **Hypothesis**: A term in an argument, a saved row or a fixed message will expose a skipped redaction. Explicit denials will preserve Python's answer for every newly native command.
- **Measurement**: Record `step_plugin_inputs` with the default zone and `CAREERBREW_TEST_ZONE=America/New_York`. Compare each answer, exit, file and event. Change only the term file in a control. Run `cargo xtask python-need --write` in New York.
- **Success**: All 5 output probes hide the term, the control exposes it, all 31 newly native commands match with business reading denied, and 4 connector cases match. No new Python dependencies and 0 S3 findings.
- **Pivot**: For 1 mismatch, hand the unsupported input to Python before writing and record the limit.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

A plugin can have a legacy step in its installed Agentfile even without
a local checkout. With one missing step Python returned 1 and listed it.
Rust had reported ready and returned 0. The handler now hands this check
to Python before taking a plan lock.

The plugin cases use a synthetic term in an inbox id, plugin name, roster
and proposed task. For commands that hide names or only print a fixed
message, the term list also covers the visible text. Changing only the
terms file makes the same output visible again. A damaged lock stops
before writes. A stale hash does not remove the policy. As in Python,
plugin verification checks the hash separately.

### Portable plugin checks (#1248)

- **Hypothesis**: A fixed test notifier will give the same notification events on Linux and macOS. A signed plugin with a task can use both native planner commands without exposing the task identifier.
- **Measurement**: Record `step_plugin_inputs` and `step_rust1249`. Replay both on hosted Linux and run `step_one_reader` there.
- **Success**: Both planner commands match Python and hide the identifier. All 3 suites pass with 0 changes to the reader limit.
- **Pivot**: On 1 planner mismatch, keep that input in Python. On 1 event mismatch, compare the complete event and its inputs.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Team inputs before inbox and notification writes (#1248)

- **Hypothesis**: The saved settings alone miss a plugin ladder and a broken team selection. Checking the layers first prevents a wrong answer or snooze. More output controls will detect missing redaction.
- **Measurement**: Record `step_plugin_inputs` and count silent exit 64 results with unchanged files. Compare the same commands with and without the synthetic terms. Measure the plugin column again with `cargo xtask python-need --write`.
- **Success**: 0 writes before fallback for a team ladder answer and an invalid team snooze, at least 16 paired redaction checks and at least 30 fewer plugin refusals than on G2.
- **Pivot**: For 1 mismatch, hand that input to Python before writing and identify the unsupported case.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

With a plugin ladder and no saved ladder, Python accepted competency
`c1`. Rust now leaves `day answer` to Python before opening the inbox
lock when a team sets the ladder or the defaults cannot be read.
Accepting a project source only reads project records and the inbox.

`notify act` checks the same defaults as `notify check` and
`notify status`. A valid unrelated ladder still lets Rust snooze.
Bad defaults, a missing team file and an ambiguous selection must leave
the notification and inbox files unchanged.

The output checks pair each command with a control that changes only
the plugin terms. They cover 38 newly native commands with visible
output, the unknown-plugin error from `day suggest` and the missing
session error from `work session handoff`. The other newly native
command, `day active`, returns only an exit status.
The test notifier gives the same backend name on both platforms.

### Stable replay input checks (#1248)

- **Hypothesis**: Another test can pin the process clock between two reads of the signature fixture. Giving this fixture its own clock and zone will keep identical inputs stable and still detect an explicit clock change.
- **Measurement**: Record `step_rust28h` with a late clock pin between reads. Compare the signatures, then change the fixture clock. Check the hosted native CLI replay.
- **Success**: 0 changes to the signature for an unchanged fixture, 1 detected clock change and 0 changes to the saved start answers.
- **Pivot**: For 1 unstable signature after pinning the fixture, inspect the other environment inputs before changing any comparison.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Pinning the process clock between reads reproduced both signatures
from the failed Linux run. The control now gives its own child process
a fixed time and zone. Advancing that time by one minute changes the
signature. Restoring it restores the original signature.

### Notification lists and tied terms (#1248)

- **Hypothesis**: Reading the team layers before listing notifications will catch a broken default. Two plugins can supply different terms to the same message. Equal-length matches that overlap need Python because it sorts a set by length.
- **Measurement**: Record `step_plugin_inputs`. Check the exit code and files before fallback, then compare Python output, files and events for two plugins and for an empty term file.
- **Success**: 0 writes on invalid settings or overlapping tied terms, 2 terms hidden in one answer, and 0 replacements with empty files.
- **Pivot**: On 1 mismatch, keep the uncertain input in Python before writing.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Python reads effective settings before printing even an empty notification
list. Rust checks the team layers before reading the view. A broken
default or selected team now goes to Python without taking a lock.

The CLI reads terms from each plugin. Empty files add no terms.
When equal-length terms can match overlapping parts of the same text,
the order of replacement can change the result. The CLI hands the
command to Python before writing. Different lengths still run longest
first, and independent matches can be redacted together.

## The focus build in the day library (#1073)

`crates/day/src/focus.rs` holds `work/focus.py` `build` for the horizons that `work focus` and the day log print.
The day log's advice now comes from this build, not from a fixed ladder line.
It returns ids and titles only.
The `why` texts and `tomorrow` stay in Python.
`work focus` refuses, before the first write, when a ladder horizon has no item.
With private words set, it also refuses an id over two lines: a task id, or a gate id that holds a project's name.
An unassessable ladder also refuses.

- **Hypothesis**: one focus build gives `work focus` and the day log the same horizons as Python, with the same files and event rows.
- **Measurement**: `heavy-run scripts/step-oracle.sh record step_rust28c_focus`, then the suite on hosted Linux.
- **Success**: 100% of the recorded cases match and 0 writes happen before a refusal.
- **Pivot**: more than 3 input groups that need a refusal after one fix round. Then stop and report the list.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## Day-start repair and connector checks (#303)

- **Hypothesis** — Native checks can reproduce failed repairs and stale connector warnings without looking up real credentials or running an update.
- **Measurement** — Compare #422 and #1137 with `cargo test --locked -p careerbrew-cli --test startup_checks` and the native connector unit tests.
- **Success** — Preserve the three-line tail, 200-character limit, repair order, exit codes and text and JSON details. Reject malformed responses and 4,097 bytes. Accept 4,096 bytes. Leave no live child after timeout or overflow. Retire two Python suites.
- **Pivot** — Keep the affected suite for any lost assertion, surviving child, exposed value or unexpected lookup.
- **Anchor** — [Original repair behavior](../src/careerbrew/workday/self_update.py) and [connector checks](../src/careerbrew/workday/mcp_check.py) at `3efe58ea1` (2026).

The desktop connector rows run on macOS. Linux skips them in normal day start.
The native unit tests supply the desktop values and fake command on both platforms.
They check that an unknown value or unrelated server never starts a credential lookup.
The repair tests run the native update command with a temporary launcher and fake tools.

## Recorded startup and pairing suites (#1236 package 1)

**Hypothesis.** Recording the startup flag matrix and the masked refresh
observations lets the startup, day and pairing tests run without the
Python console. The pairing fixture argument must stay out of the records.

**Measurement.** Run the commands below in a clean checkout. Regenerate
twice and compare the JSON. Verify the saved pairing arguments use a marker.

```sh
heavy-run scripts/step-oracle.sh record step_rust29h step_rust29o step_rust28h step_rust08 step_rust29f
heavy-run scripts/step-oracle.sh replay
git grep -L 'mod oracle;' -- 'crates/cbcli/tests/step*.rs' | wc -l
```

**Success.** All 36 existing tests pass without Python. Five fewer
suites start Python. Zero differences between repeated recordings. Zero
pairing keys in recorded inputs or results.

**Pivot.** Keep live comparison on any lost refusal, changed output,
unstable byte, exposed key or need for a Python process in replay.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The startup suite records the flag matrix, including rollback. The day
suites put synthetic shell tools first and run the sign-in probes with
no Python on PATH. During recording the console launches the native
binary with its own build root. This lets each side validate the source
of a workflow description before the comparison replaces checkout paths.
The test also checks the description text.

Day setup records synthetic update and question files. The replay checks
the command arguments before restoring them. It never saves the home key.
A sealed day record must still be sealed. The comparison opens it with
the test store and checks its contents after replacing temporary paths.

The refresh suite ages the six offset-free cursors in UTC so that the
child sees the same interval in every time zone. It keeps the loopback
server, watcher lock and existing
clock and usage masks. Record the notification case on macOS so the record
includes the arguments to the simulated pop-up. Linux replay expects no
pop-up. Pairing records contain argument markers. The native tests still
check the written key and file mode.

#### Day rows in an initialized home (#1277)

- **Hypothesis**: The nine `day` rows refuse a home made by `init` mostly because the guards do not know the files and settings that `init` writes. Accepting them unchanged will let at least seven run natively.
- **Measurement**: Run `scripts/step-oracle.sh record step_sealed_day` and `cargo xtask python-need --write` in UTC.
- **Success**: At least 7 of 9 `init` rows run natively, and every recorded case matches Python.
- **Pivot**: A list with one entry, or another ladder, level or backup type, stays with Python. If fewer than 7 rows improve, classify the next guards first.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The three lists (`day/calendars.yaml`, `mail.yaml`, `work/sources.yaml`)
pass only while they hold no entry, so no calendar event is read here
(#1256 owns events). `ladder`, `target_level` and `backup_targets` pass
only for commands that are not `day start`. Settings with one of those
keys are served only in the machine's own time zone, and never on a day
with a clock change. `stamp` and `check-text` now read a naive
`CAREERBREW_NOW` as local time before they check for UTC.

The table moves eight `init` rows to native: `check`, `next`, `update`,
`run`, and `question add`, `recheck`, `check-text` and `stamp`. Seven are
rows of the original nine; `day run` is the eighth. It moves six terminal
rows: `check`, `next`, `update`, and `question add`, `check-text` and
`stamp`. The `day run` output ends each step with the commit of its
checkout, so its comparison masks that tag and nothing else. Two of the
nine rows stay with Python:

| Row | Why |
| --- | --- |
| `day end` | A day that has not ended needs the whole end flow |
| `day plan` | With `run_pages` on, the command writes the day page |

The planner also still hands a seeded day record to Python, and so does a
second ask when both asks have a recheck.

## Local calendar files in the planner (#1256)

`day plan`, `day next` and `work focus` now read the local `.ics` files of `day/calendars.yaml` (`crates/day/src/meetings.rs`, over the parser in `crates/sources`).
Meetings split the free time, `day next` answers "in a meeting" and "meeting in N min", and a missing file is the `ics: FileNotFoundError` note.

These still hand over to Python before the first write:

- a `graph` calendar, an `ics` link (so every `keychain:`, `op:` or `env:` reference), and a plugin that adds an Outlook connector;
- an unreadable or relative path, and a file with `DURATION`, `RDATE`, `EXRULE`, `RANGE=`, an escaped title, a floating time or an unknown time zone;
- a lower-case property name, and a repeated event with more instances than the expansion returns;
- `work focus` with no workday (`work_days: []`);
- an event that ends before it starts, and a repeated event whose ends name two zones, whose `UNTIL` is a date, or whose `EXDATE` is a date on a timed series;
- `day pm-grade`, `day send` and the day log in a home with a calendar file (the day log port is #1073);
- as before, `day next` when no planned task fits.

`/api/today`, `/api/week`, `/api/focus` and the planner blocks still use Python.
No census row changes: the three commands were already native, for fewer homes.

- **Hypothesis**: the shared planner reads local calendar files as Python does, so the three plan commands stay native in a home with a calendar.
- **Measurement**: `heavy-run scripts/step-oracle.sh record step_rust28c_calendar`, then the suite on hosted Linux.
- **Success**: 100% of the recorded cases match and 0 writes happen before a refusal.
- **Pivot**: more than 3 input groups that need a refusal after one fix round. Then stop and report the list.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## Recorded YAML emitter comparisons (#303, #1236)

**Hypothesis.** A digest for each Python output lets all 24,000 synthetic
cases check the native YAML emitter without installing Python. One input
digest binds the typed corpus and its order to the expected answers.

**Measurement.** Run `heavy-run scripts/yaml-oracle.sh record` twice, once
with `TZ=UTC` and once with `TZ=Asia/Tokyo`. Compare the files with `cmp`.
Run `heavy-run scripts/yaml-oracle.sh replay` before environment setup.

**Success.** Stable records, at least 90% of values emitted natively, zero
output mismatches and one fewer Python file. Reject a planted wrong answer
and a changed corpus. Keep both explicit refusal checks.

**Pivot.** Keep the live oracle if any threshold fails or replay needs Python.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Run `heavy-run scripts/yaml-oracle.sh replay` in a checkout without a
virtual environment. The test binary runs with an empty executable path.
Each seed file starts with the Python revision and the SHA-256 digest
of the ordered typed input. Each subsequent line gives the digest of
one complete UTF-8 YAML response, including its trailing newline. The
reference covers refused values too, so new native support is checked
on its first run.

To change the corpus, run `heavy-run scripts/yaml-oracle.sh record`.
This reads the emitter and locked dependencies from the commit named
in the script. Keep that revision and `PIN` in the Rust test in sync.
Review the changed records and replay before committing them.

### Pin and coverage checks (#303)

**Hypothesis.** Checking each recorder against its Rust reader detects
one-sided pin changes. Counting native answers per seed detects a new
refusal even if another seed gains coverage.

**Measurement.** Run `heavy-run cargo test --locked -p careerbrew-xtask --test migration_records oracle_pin`
and `heavy-run scripts/yaml-oracle.sh replay`. Count exact matches in
each group of 8,000. Repeat the replay in UTC and Asia/Tokyo.

**Success.** All three pin pairs agree. Each seed retains every count
measured on the first run, with zero changed native answers. A one-case
drop in any seed or a one-sided pin edit fails.

**Pivot.** If a baseline count varies across runs, check the inputs
before setting a minimum. Reject a guard that misses any planted error.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The three seeds currently require 7,906, 7,934 and 7,921 matching native
answers out of 8,000 each, in `SEEDS` order. Raise a count when more
cases pass. Regenerating Python answers leaves the counts unchanged.
When changing a recorder pin, edit its Rust reader in the same commit.
The pin check covers the step, release and YAML recorders.

## Watcher port: the feed pull reads over HTTP (#1281)

The native `feed.pull` library read only recorded fixtures.
With no `CAREERBREW_HTTP_FIXTURES` it now reads Slack, PagerDuty and Outlook over HTTP
(`crates/sources/src/transport.rs`).
It sends the same token headers as Python, refreshes a device sign-in for Outlook,
keeps the host and redirect rules, and gives each source 60 seconds.
It differs from Python in two ways: it reads the sources one after another,
and it uses no proxy, so it reads nothing through one.

`work feed pull` uses the native reader for one supported connector (#1672).
Still open in #1281: `research.refresh`, the inbox steps, the lock, the re-exec,
the loop around `run_cycle`, `start` and `serve`.

**Hypothesis.** The loop can pull the feed without starting Python.

**Measurement.** `cargo test --locked -p careerbrew-feed --test component a_pull_without_fixtures`
and `cargo test --locked -p careerbrew-sources transport`.

**Success.** 1 loopback pull stores 1 event with 0 Python processes, and all 6 tests pass.

**Pivot.** More than 0 requests that carry a token to another address: remove the redirect support.

**Anchor.** Fowler (2024), [Strangler Fig](https://martinfowler.com/bliki/StranglerFigApplication.html).

## Native `telemetry status` without a key variable (#1281)

`telemetry status` now runs without Python in a home that `init` made.
It looks the key up in the Keychain through the #1281 secret reader,
and writes the random install id when none is saved.

Python still runs it with `CAREERBREW_TELEMETRY_URL` set, when events wait
to be counted, and after a yes with no key in the Keychain.
Python has no limit on `security`. Rust waits 60 seconds, then lets Python run the command.

One Python fix came with it: on a system with no `security` tool,
`telemetry status` stopped with a traceback. It now reports no key.

**Hypothesis.** The command needs no Python in the `init`, `plugin` and `tty` homes.

**Measurement.** `config/python-need.csv`, and
`cargo test --locked -p careerbrew-cli --test step_rust24 telemetry_status` on hosted CI.

**Success.** 3 rows, `telemetry.status` in `init`, `plugin` and `tty`, move from `python` to `native`,
with 0 differences from Python apart from the random id.

**Pivot.** 1 difference in printed text: the command goes back to Python.

**Anchor.** Fowler (2024), [Strangler Fig](https://martinfowler.com/bliki/StranglerFigApplication.html).

## Client hardening and `telemetry users` (#1281)

The native HTTP client is stricter before commands use it.
It honors `NO_PROXY`, names the proxy variable (never its value) and asks `scutil` once.
It trusts the system's TLS roots, so a company certificate works.
It refuses a URL with a backslash, space or control character,
and a first request over plain HTTP outside loopback.
`security`, `op` and `scutil` each have a time limit.

`telemetry users` is the first command on the client.
Rust waits 60 seconds for `security`, then lets Python, which has no limit, run it.
It needed the least new code: one POST, and its argument checks were native already.
`work feed pull` uses the live declaration and tracks new promises (#1672).

Its rows in `config/python-need.csv`:

| Home | Before | After |
|---|---|---|
| init | `python,exit-64` | `native,handled` |
| plugin | `python,exit-64` | `native,handled` |
| tty | `python,exit-64` | `native,handled` |

Rust sends the request through the proxy the shared client picks, as `urllib` does (#1838).

`indie dashboard` builds the same board as `GET /api/indie`, with `--refresh`, `--json` and the live `gh`, `git` and Stripe reads.
A Stripe read now goes through a supported proxy; unsupported proxy settings stop the dashboard with one sentence.
`career gain add` and `career gain judge` run in Rust, with the same evidence checks, budget check, judge routes and task.
A damaged gain ledger, Indie record, event log or task list stops with one sentence and exit 1 (#1838).
Proxy settings the client cannot use end the command with one sentence.
So does `CAREERBREW_POSTHOG_API_URL` set to anything but a plain HTTP address on 127.0.0.1 for a role that may send.

Rust is stricter than Python in the client: it bounds the answer size
and refuses plain HTTP outside this machine.

**Hypothesis.** One command can use the client with the same output as Python.

**Measurement.** `cargo test --locked -p careerbrew-cli --test step_rust28g telemetry_users` on hosted CI.

**Success.** 0 differences from Python, and 3 rows of `telemetry.users` move to native.

**Pivot.** 1 run that sends a request Python would refuse: route the command back to Python.

**Anchor.** Fowler (2024), [Strangler Fig](https://martinfowler.com/bliki/StranglerFigApplication.html).

## The watcher controls in the web server (#1280)

`POST /api/watch/pause`, `resume`, `off` and `reload` are native, and so is `on` while the watcher runs.
They change `day/watch.json` under `day/watch.state.lock` and signal the watcher, as `day/watch.py` does.
`on` with no running watcher goes to Python, which owns the process that it starts.
A state file that Rust cannot read as Python does goes to Python before any write or signal.
The test `test_a_watch_control_answers_writes_and_signals_as_python_does` runs both servers against a stand-in watcher that names each signal.

## The setup view in the web server (#1280)

`GET /api/setup` is native.
It reads the role, the plugins, the policy and each connector's state through the setup and sources libraries.
`connectors::status_with` holds the whole Python rule: the token steps of all seven connector kinds, the Outlook reconnect and the Keychain check.
The body is Python's, byte for byte. Python does not redact this view, so the native view does not either.
`step_web_setup` compares it with the recorded Python bytes on an empty, an `init`, a filled and a sealed home.

A damaged settings file, machine policy or plugin lock, a locked key, and a plugin entry with no version go to Python, which gives its own status and body.
A forwarded request writes no `secret.missing` row here, so Python's rows are not doubled.
The Keychain user falls back to the password database, as Python's `getpass.getuser()` does.

### Setup decisions and plugin detection (#303)

**Hypothesis.** The setup crate can check manifest shapes and pure
decisions directly. Detection of a path under `~/` should use the
configured home, as Python does.
**Measurement.** Run `cargo test --locked -p careerbrew-setup --test setup_contracts`,
`cargo xtask migration inventory --check` and `git ls-files '*.py' | wc -l`.
**Success.** Cover all cases from the rust-07a and rust-07b suites.
A missing marker gives no suggestion. An existing home marker or a
nonempty configured variable suggests the corporate role. Remove two
Python test files with zero unassigned inventory entries.
**Pivot.** Keep any suite with an unmatched assertion or a live probe.
**Anchor.** Python 3.12 (2023), [Path.expanduser](https://docs.python.org/3.12/library/pathlib.html#pathlib.Path.expanduser).

`crates/setup/tests/setup_contracts.rs` replaces the rust-07a shape
checks with fixed refusal messages and runtime canaries. It replaces
the rust-07b checks with tests of supplied path and version facts,
policy intersections, refresh order, machine guards, readiness, cloud
folders and sign-in decisions. It also starts an isolated process for
the home marker check. The rust-07c cases cover installed manifests and
the comparison of MCP probes with recorded facts.

**Marker expansion (#303, #1380).** **Hypothesis.** A native detection
must never miss a marker that Python uses to suggest a corporate role.
**Measurement.** Run `scripts/setup-oracle.sh` from the repository root,
then `cargo test --locked -p careerbrew-setup --test setup_contracts`.
The recorder reads the pinned Python package in a temporary checkout.
It substitutes the current account at run time and records a placeholder
for the account name. Review `crates/setup/tests/setup_answers.json`
after each refresh. Replay needs no Python.
**Success.** Match the recorded decisions for empty markers, doubled
slashes, account names and unset or empty HOME. Return the exact role
refusal and cover every recorded reason for ending a sign-in.
**Pivot.** Defer to Python on any unresolved account before printing a role.
**Anchor.** Python 3.12 (2023), [Path.expanduser](https://docs.python.org/3.12/library/pathlib.html#pathlib.Path.expanduser).

## Native job picks on the web (#1280)

`POST /api/jobs/choose` and `POST /api/jobs/unchoose` answer in the native
web server. The CLI and the server share `crates/career/src/strategy.rs`.
The server builds the new strategy before the first write. It forwards to
Python when it cannot build that strategy as Python would, for example a
non-ASCII company name, a staff target level or a damaged picks file.
One choose or unchoose request runs at a time: the next one waits until the
plan is saved, so two requests sent at once both stay.
When `out/strategy.md` cannot be written after the picks are saved, the answer
is Python's 500 text.

**Hypothesis.** Both routes can answer and write as the Python handler does.

**Measurement.** `heavy-run scripts/step-oracle.sh record step_web_choose`
compares the answer bytes, written files and event rows.

**Success.** Zero differences on the recorded homes, and both rows of the
route census move to native.

**Pivot.** Keep the routes in Python if any answer or file differs.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Day plan page in an initialized home (#1277)

- **Hypothesis**: `day plan` stays with Python in an `init` home only because `run_pages` is on and no shared code writes a day page. A writer in `careerbrew-day` will let the empty plan run natively with the same page bytes.
- **Measurement**: Run `scripts/step-oracle.sh record step_sealed_day` and `cargo xtask python-need --write` in UTC.
- **Success**: The `day.plan` `init` row is native, and the page, its summary and the printed lines match Python.
- **Pivot**: A day with tasks, events or an unreadable report folder stays as before. If the page differs, keep the command with Python.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

`crates/day/src/page.rs` renders a run page, writes its content-free
summary and keeps 20 pages of each run. The table of two Python rows
above now holds `day end` only. Earlier pages in `out/reports/` no longer
send `day` commands to Python: none of them reads a page.
A `latest.html` or `latest.json` that cannot be replaced sends `day plan`
to Python before the plan file and the event are written.

## Day history, inbox, PM grade and PM send in an initialized home (#1277)

The native CLI serves `day history`, `day inbox`, `day pm-grade` and `day send` without `--yes` in a home as `careerbrew init` leaves it.
It accepts the empty source lists and the default settings that `init` writes.
A list with an entry, a plugin lock or an unknown setting goes to Python before any write.
Each command reads only some of these files, so a change it never reads does not stop it.
`day send --yes` stays in Python because it posts to Slack.
A day file with questions also sends `day pm-grade` and `day send` to Python.

## Day log (#1368)

- **Hypothesis**: A native `build` of the day log lets `day log` and `GET /api/daylog` run without Python in a home with tasks, results, the work feed, evidence and local calendars.
- **Measurement**: `uv run python tests/oracles/record_day_log.py`, then `crates/cbcli/tests/day_log.rs` on hosted Linux.
- **Success**: 100% of the 14 recorded homes print, write and log what Python does, and answer `GET /api/daylog` with the same bytes, `updated_at` aside.
- **Pivot**: 1 mismatch after two fix rounds keeps the route in Python and ships only the command.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

`crates/day/src/log_build.rs` builds the day dict and the owner's launch posts and check-ins.
`day log` without `--date` uses it.
A home as `init` leaves it is served, on a terminal too: the `day.log` `init` and `tty` rows are native.
`day log --show` on a terminal prints the log, so Python runs it.
Unread local memory notes appear under Housekeeping in project file order (#1652).
The log shows the first five and skips archived projects and reference-only notes.
The PM draft leaves them out. Blockers and risks still come from open tasks.
A local `doc` source also needs a reader, even when its path looks like a memory note.
Previously read local notes follow unread notes when their exact age exceeds the project limit (#1702).
The log sorts them by age rounded to one decimal day and keeps file order for ties.
Python handles dates without an offset, remote sources, ranked project priorities, remote calendars and settings or files the planner cannot read.
Rust hands these over before writing. Other planner commands still hand over homes with project sources.
A clock pin whose offset is not the local one stays with Python, which keeps that offset.
`day log --date` for a day with no kept log and `day end` stay with Python.

On the opt-in native web front, `GET /api/daylog` is native.
`web-component` cannot link the command crate, so it runs the `careerbrew-native` binary beside it (`__web-daylog`).
Any refusal there forwards the request to Python.
The narrow writer in `rust28c.rs` still serves `start`, `day pm-grade` and `day send`.

### Verify policy answers without Python (#303)

**Hypothesis.** Both verification commands can compare all 276 registered
policy cases with the fixed Python answers from #1340. The native binary
must still run on all eleven sets and report the same failures.
**Measurement.** Build `careerbrew-policy` and run
`cargo test --locked -p careerbrew-xtask --test rust04_verify --test vecdriver`.
**Success.** Both commands agree on 276 cases and 24 file checks. A wrong
case, a Unicode mismatch and a stale input must each fail.
**Pivot.** Keep the live driver for any uncovered set or missed fault.
**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### PM draft clock comparison (#303)

**Hypothesis.** A minute-precision local clock should give the PM draft
the same saved time as Python in the configured time zone.
**Measurement.** Run `scripts/web-oracle.sh record` with the offset-free
PM save case. Replay with `TZ=UTC` and `TZ=Asia/Tokyo`.
**Success.** The new save matches in both zones. All 520 prior observations
stay unchanged.
**Pivot.** Investigate any other changed answer before shipping the fix.
**Anchor.** Python 3.12 (2023), [datetime.fromisoformat](https://docs.python.org/3.12/library/datetime.html#datetime.datetime.fromisoformat).

**Review library (#1280, step A):** the goals, the KEEP / WATCH / PIVOT status
and six metrics (`readiness`, `retention`, `promo_coverage`, `gap_closure`,
`estimate_ratio`, `evidence_freshness_days`) moved from
`crates/cbcli/src/steps/rust28e3.rs` to `crates/reports/src/review.rs`, so the
CLI and the coming web route share them. Behavior does not change.

**Review story metrics (#1280, step B):** the seven story metrics moved to
`crates/reports/src/stories.rs`. The library now also measures `loops_sourced`
(companies from `knowledge/` and plugins) and `plugin_setup_minutes`, which the
web route needs. `careerbrew metrics weekly` behaves as before: it still hands
a strategy with dream or target companies, and any installed plugin, to
Python.

**Review route (#1280, step C):** `GET /api/review` is native
(`crates/web/src/review_view.rs`). `crates/reports/src/funnel.rs` holds the
report headings, the career-ops tracker rows, the practice pass rate and
`score_separation`, which runs `node calibrate.mjs --json` for at most 30
seconds, as Python does. `crates/reports/src/run.rs` holds the run that the
route and `careerbrew metrics weekly` share. Every read comes before the
`review.jsonl` row: an input Rust cannot read as Python does forwards the
request with nothing written. A failed write answers 500. The command still
hands a data folder with career-ops to Python.

### Indie confirmation reference check (#303, #355)

**Hypothesis.** Rust can check the confirmation change from study-hours
to indie-confirm-v24 without starting Python.
**Measurement.** Run `cargo test --locked -p careerbrew-xtask --test catalog_successors indie_confirm`
and compare the assertions with the original Python test on the same files.
**Success.** All 281 names stay in order. Only the three indie actions
change. The flag order and confirmation checks pass and one Python file goes.
**Pivot.** Keep the Python check if any assertion is missing or the native
test accepts a changed confirmation or misplaced flag.
**Anchor.** [The frozen confirmation catalog](../xtask/tests/fixtures/capture/actions-reference-indie-confirm-v24.json) (2026).

### Replay individual verification phases (#303)

**Hypothesis.** A pinned Python run can preserve exact output digests,
file changes, write counts and ordered operations for 68 cases across
rust-07 through 10, 14 through 18 and 21. The candidate still runs once
per case with the same home shared across the phases of each step.
**Measurement.** Run `scripts/component-oracle.sh record-verify` twice,
then `scripts/component-oracle.sh replay-verify` with UTC and Asia/Tokyo.
Compare the live and replay receipts for every step.
**Success.** All 68 cases agree, no Python runs during replay, and each
planted write fails. A changed source or reordered case invalidates replay.
**Pivot.** Keep the live reference for any step that differs across hosts,
loses a check or accepts a planted fault.
**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

For those ten steps, omit `--python` to run the native candidate against
`xtask/tests/fixtures/oracle/verify.json`. Use `--python /absolute/path/to/python`
to compare with the current tree or to run a step without records.
Baseline and measurement runs still need Python for real timings.

To refresh, set the same revision in `phase_oracle.rs` and the
`record-verify` branch of `scripts/component-oracle.sh`. Run the commands
above. Review the source and fixture changes with the answers. Each
step signs its registered source inputs except Rust and Cargo files,
plus every fixture, the arguments, reference environment and case order.
The Python reference uses UTC. CI runs the native cases in UTC and
Asia/Tokyo and checks exactly 68 results per zone. A planted local offset
changes one answer only in Tokyo. Two further controls change the study
day and add a file. Replay must reject both.
Setup paths name the synthetic home directory `<fixture-home>`. A literal
marker in a file name remains distinct.
The record stores output digests, file changes from the
previous case, write counts and ordered operations where traced.
The recorder checks that replay reconstructs every full tree.

On macOS the setup repair process can change the temporary directory
timestamp when it unlinks its output file. The comparison still checks
the directory identity, permissions and contents. On Linux and macOS
the notification cases use the same fake notifier. Its absolute checkout
prefix varies, so the comparison recognizes only that exact fixture.

**Write log isolation (#303, #1378).** **Hypothesis.** Tracking the appended
lines in each log separately will make rust-15 through rust-18 independent
of directory order while preserving the order of writes in each log.
**Measurement.** Compare the work-session log with the old record, run
`scripts/component-oracle.sh record-verify`, then run
`scripts/component-oracle.sh replay-verify` and the log controls.
**Success.** Both zones pass 68 cases. No previous case contributes
writes to a new case. Reject a reordered write or a truncated log.
**Pivot.** Keep investigating if any output, file, write count or
unrelated step changes or a planted change passes.
**Anchor.** Rust 1.83 (2024), [read_dir ordering](https://doc.rust-lang.org/1.83.0/std/fs/fn.read_dir.html).

**File markers (#1380).** **Hypothesis.** Removing redundant separators
and single dots before testing a path will prevent a plain file from
being treated as a missing directory. Preserve parent steps and links.
**Measurement.** Run `scripts/setup-oracle.sh` and
`cargo test --locked -p careerbrew-setup --test setup_contracts`.
**Success.** Match all recorded markers, including six additional spellings,
and the full refusal for a reason outside the sign-in end list.
**Pivot.** Defer to Python if any corporate marker still goes undetected.
**Anchor.** [Python 3.12 path components](https://docs.python.org/3.12/library/pathlib.html#pure-paths) (2023).

### Storage and approval locks (#303)

**Hypothesis.** The native store and CLI can enforce the rust-05a, 05b and
05b2 contracts in temporary homes without starting Python.
**Measurement.** Run the three original suites, then
`cargo test --locked -p careerbrew-cli --test storage_contracts` and
`cargo test --locked -p careerbrew-vault --lib keyfile`.
Check `cargo xtask migration inventory --check` and `git ls-files '*.py' | wc -l`.
**Success.** Cover all 20 examples. Retain both decisions in 50 concurrent
pairs. Leave no partial writes or unused files and remove three suites.
**Pivot.** Keep any suite with a missing check, a missed lock or a lost update.
**Anchor.** [Rust 1.89 file locks](https://doc.rust-lang.org/1.89.0/std/fs/struct.File.html#method.lock) (2025).

### Access directories and draft decisions (#303)

**Hypothesis.** The native policy and draft handlers can reject each
malformed directory with the fixed Python message and preserve the
routing and draft checks of #314.
**Measurement.** Compare `tests/unit/test_access_validate.py` and
`tests/unit/test_issue_314.py` on the parent with
`cargo test --locked -p careerbrew-cli --lib access_contracts`.
Check the inventory and the tracked Python count.
**Success.** Cover 30 original cases. Match all 11 refusals at validation,
load, route and judge. Leak no input text. Remove two Python files.
**Pivot.** Keep a suite if a refusal differs, a draft passes in the wrong
channel or a valid ask loses its owning channel or thread.
**Anchor.** [Python 3.12 unittest comparisons](https://docs.python.org/3.12/library/unittest.html#unittest.TestCase.assertEqual) (2023).

The test module `crates/cbcli/src/steps/access_contracts.rs` checks the
policy with synthetic channels and the loader with temporary files.
The draft test parses registry arguments and checks the handler response
including the exit code and the absence of diagnostic output on stderr.

#### Day render page in an initialized home (#1278)

`day render` writes `runs.work_day`'s page natively through `careerbrew_day::page`, the writer `day plan` uses.
With `run_pages` off it prints the same summary line from the same run.
A report folder Python would read another way stays with Python, before any write.

#### Day start in an initialized home (#1278)

`day start` now accepts the `ladder`, `target_level` and `backup_targets` that `init` writes, like the other day commands.
Any other value of those keys stays with Python.

## Dashboard blocks with no planner (#1256)

The native web server now answers `GET /api/focus/quarter`, `year`, `company` and `stale` (`crates/web/src/focus_views.rs`).
The bytes are Python's. The ladder maths is `careerbrew_career::promo`.

These still hand over to Python:

- `GET /api/focus` and the blocks `now`, `today`, `week`, `month` and `tomorrow`: they need the day planner with its `why` texts;
- a saved `selected_team`, or a plugin with `team_settings`;
- an unknown ladder or level, and ladder, evidence, goal or task fields of an unexpected type;
- a ladder item whose id is also a task id;
- in `stale`, a link that is not a plain lower-case `http` or `https` address, and a stamp with no offset;
- a pinned time that a clock change skips.

The census moves `GET /api/focus/*` to native in the three homes (3 rows).
The row is for the route prefix: five of its nine blocks still forward.

- **Hypothesis**: the four blocks can be answered without the planner, with Python's bytes and writes.
- **Measurement**: `heavy-run scripts/step-oracle.sh record step_web_focus`, then the suite on hosted Linux.
- **Success**: 100% of the recorded answers match byte for byte.
- **Pivot**: more than 3 input groups that need a new refusal after one fix round. Then stop and report the list.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## Study before the first work task (#1620, #303)

The CLI calls the day library planner for a home with goals and no task file (#1620).
With piped output, a study block can lead today's plan and supply the next step.
The same checks for calendar inputs, goal shape, output policy and run pages apply.
The watcher and web assertions in the Python suite for #811 still cover separate paths.

## The planner loader in the day library (#1256)

`crates/day/src/loader.rs` now holds what the planner reads from a data folder: the clock, the planner's settings, the calendar, prep gates, study blocks and tasks.
It moved from the `rust28c` step, so the web server can use the same loader.
Behaviour does not change, and no census row changes.
The caller passes the clock pin, the local zone and the time in, so the loader never touches the process-wide panic hook.
The checks that belong to one command stay with that command: the allowed files of a home, and the PM update's task list check.

Left for #1256: serve the planner focus blocks and `GET /api/focus` with their `why` texts, then `GET /api/today` and `GET /api/week`.

- **Hypothesis**: the loader can move without a change to any recorded answer.
- **Measurement**: `heavy-run cargo test --locked -p careerbrew-cli --test step_rust28c_focus`, and the other `step_rust28c*` suites.
- **Success**: 100% of the recorded cases pass and 0 recordings change.
- **Pivot**: more than 2 recorded answers that differ after one fix round. Then drop the move and report.
- **Anchor**: Fowler, Refactoring (2018), "Move Function".

## The week plan in the web server (#1256)

The native web server now answers `GET /api/week` (`crates/web/src/plan_views.rs`) with Python's bytes.
The plan is `Planner::plan_week` in `crates/day`, so the focus blocks can use it next.
The planner loader now takes the number of days, 1 to 14.

These still hand over to Python:

- a calendar that gives an error note, a remote calendar, or an Outlook source (the home's or a plugin's);
- a clock change inside the working hours of a day the week covers;
- a saved `selected_team`, a plugin with `team_settings`, or a plugin that replaces the `generic-swe` ladder;
- a setting, task, project, goal or evidence field that the planner loader or the ladder port refuses;
- a task link label over 80 characters or a link over 300;
- `CAREERBREW_EXTRA_KNOWLEDGE`, and a `days` value that is not plain digits.
- a `CAREERBREW_NOW` offset that is not the local one: Python keeps it on the day and on the blocks that start now;
- a `work/` or `day/` that is a link to nowhere or a file;
- for the blocks, a pin with an offset on a day whose working hours cross a clock change: Python counts elapsed minutes after it, not wall-clock minutes.

The census moves `GET /api/week` to native in the three homes (3 rows).
`crates/web/tests/week_view.rs` runs a table of made-up homes through the native front and through Python in `.venv`, and compares the bytes.

- **Hypothesis**: the week plan can be answered without Python, with Python's bytes.
- **Measurement**: `crates/web/tests/week_view.rs` on hosted Linux.
- **Success**: 0 byte differences from Python in every case of the table.
- **Pivot**: more than 3 input groups that need a new refusal after one fix round. Then stop and report the list.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## The planner focus blocks in the web server (#1256)

The native web server now answers `GET /api/focus/today`, `week`, `month` and `tomorrow` with Python's bytes.
`careerbrew_day::focus` picks the items and writes each why text, and `plan_views.rs` adds the task labels.
The four blocks share one build per minute and data version, as Python's do: it starts when the first block asks, and it logs one `day.plan` row.
A POST that clears the caches also drops that build.
They forward on the same inputs as `GET /api/week`, except a skipped or doubled schedule time: the blocks print no offset.
The blocks load 7 days, as Python's week plan does; `tomorrow` loads 8, because the next workday can be a week away.
`GET /api/focus` has its own section below.
No census row changes.

- **Hypothesis**: the four blocks can be answered without Python, with Python's bytes.
- **Measurement**: `crates/web/tests/week_view.rs` on hosted Linux.
- **Success**: 0 byte differences from Python in the case table, and the same `day.plan` row count.
- **Pivot**: more than 3 input groups that need a new refusal after one fix round. Then stop and report the list.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## Today in the web server (#1256)

The native web server now answers `GET /api/today` (`crates/web/src/today_view.rs`) with Python's bytes.
It saves today's plan and logs `day.plan` as Python does, and it shares the planner code of the week plan.

These still hand over to Python, besides the inputs of `GET /api/week`:

- a skipped or doubled time in today's schedule;
- a next step that names a task outside today's plan, because Python words its reason without the promotion gaps;
- a free slot with nothing planned while the feed holds an open ask;
- the inputs that `GET /api/feed/health` hands over.

The Python server still prepares Today on its own, so the native answer builds it again and adds one `day.plan` row.
The census moves `GET /api/today` to native in the three homes (3 rows).

- **Hypothesis**: today can be answered without Python, with Python's bytes, plan file and `day.plan` rows.
- **Measurement**: `crates/web/tests/week_view.rs` on hosted Linux.
- **Success**: 0 byte differences from Python in every case of the table.
- **Pivot**: more than 3 input groups that need a new refusal after one fix round. Then stop and report the list.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## `work focus` on a fresh home (#1256)

An Outlook source in `work/sources.yaml` or `work/connectors.yaml` is a calendar, so the planner hands it over to Python.

`work focus` now answers natively on a home that `init` made.
The home guard of the `rust28c` step accepts `work/sources.yaml` for this command, because the focus horizons do not read it; it ignores `mail.yaml`, as every file that the command does not read (#2168).
The census moves `work.focus` in the `init` home to native (1 row).
Terminal output is served since #1634 (below).

- **Hypothesis**: the two files do not change what `work focus` prints.
- **Measurement**: `step_rust28c_focus` on hosted Linux.
- **Success**: the native output on a fresh home equals Python's, byte for byte.
- **Pivot**: any difference after one fix round. Then drop the change.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## The Right now block in the web server (#1256)

The native web server now answers `GET /api/focus/now` with Python's bytes.
`careerbrew_day::focus::now_step` is Python's `next_step`, and it keeps today's plan when there is none.
It logs `day.plan` only when it builds that plan.
It also forwards:

- a clock change inside today's working hours;
- a saved plan that is not a map of blocks with a `task` each;
- no task that fits, on a day with a results file or with open asks: Python says to log or to answer.

No census row changes.

- **Hypothesis**: the Right now block can be answered without Python, with Python's bytes and files.
- **Measurement**: `crates/web/tests/week_view.rs` on hosted Linux.
- **Success**: 0 byte differences from Python in the case table, and the same `day.plan` row count.
- **Pivot**: more than 3 input groups that need a new refusal after one fix round. Then stop and report the list.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## The whole Dashboard in the web server (#1256)

The native web server now answers `GET /api/focus`, Python's `focus.build`.
It joins the views of the blocks: the seven horizons, the ladder, the stale sources and tomorrow.
Its build is its own, as in Python: it logs `day.plan` for the plan that `now` keeps and for the Today build.
It forwards when any of its blocks forwards.
Three census rows move to native: `GET /api/focus` in each home.

- **Hypothesis**: the whole Dashboard can be answered without Python, with Python's bytes.
- **Measurement**: `crates/web/tests/week_view.rs` on hosted Linux.
- **Success**: 0 byte differences from Python in the case table, the same `day.plan` row count, and 3 census rows move to native.
- **Pivot**: more than 3 input groups that need a new refusal after one fix round. Then stop and report the list.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Job choices and strategy reports (#303)

**Hypothesis.** The native job commands preserve report parsing, stale
choices, choice refusals and tier selection when imported rows move.
**Measurement.** Run the #677, #833, #836 and #838 suites on the parent.
Run `cargo test --locked -p careerbrew-cli --test strategy_contracts`
in UTC and Asia/Tokyo, then `cargo xtask migration inventory --check`.
**Success.** Cover 37 original examples including 23 pinned headings.
Preserve all decisions and expose zero report names in the summary.
Retire four Python suites.
**Pivot.** Keep a suite if a report disappears, a refused choice writes
a pick, or a different input order changes the winning tier.
**Anchor.** [The pinned report templates](../config/career-ops.yaml) (2026).

`crates/cbcli/tests/strategy_contracts.rs` uses an empty executable
search path and runs the native CLI directly. It reads back the choices
and Markdown plan after each change. The CLI stores report scores on
a scale of 100, so a template score of 4.2 out of 5 must yield 84.0.

### PM draft edits and cache inputs (#303)

**Hypothesis.** The native PM save, report and change token preserve
draft timestamps, evidence notes and the distinction between an empty
control lock and a changed business file.
**Measurement.** Compare the #145, #372 and PM sent-cache tests on the
parent with `cargo test --locked -p careerbrew-cli --test pm_projection`
in UTC and Asia/Tokyo. Run `cargo xtask migration inventory --check`.
**Success.** Cover nine cases, including all nine changes that must
invalidate the token. Preserve both original notes on reset and keep
unsupported lines separate. Remove three Python files.
**Pivot.** Keep any suite if a day, edit, note or cache transition differs.
**Anchor.** [Rust 1.83 File modification times](https://doc.rust-lang.org/1.83.0/std/fs/struct.File.html#method.set_modified) (2024).

`crates/cbcli/tests/pm_projection.rs` saves and resets a draft through
the native web action. The report uses two synthetic tasks with their
own evidence. The #373 source manifest includes the test so a later
edit invalidates older proof.

### Workday dispatch checks (#303, #308, #310)

**Hypothesis.** The native scheduler can preserve the ready set and the
owner's first turn, including the instructions after a failed sign-in.
**Measurement.** Compare the 17 examples in the two Python suites with
`cargo test --locked -p careerbrew-cli --test step_rust29o dispatch`.
Check the settings through the real day commands in a synthetic home.
**Success.** Cover all 17 examples. Keep an unrelated step ready after a
probe failure. Match Python's plan and sign-in output. Retire two suites.
**Pivot.** Keep the affected suite if any assertion lacks a native check
or either command differs from Python.
**Anchor.** [Python 3.11 graphlib scheduling](https://docs.python.org/3.11/library/graphlib.html#graphlib.TopologicalSorter.get_ready)
(2022) describes when predecessors release a node.

Use the hosted recorder with `suites=step_rust29o` to refresh the dispatch
checks in `crates/cbcli/tests/common/dispatch.rs`. The native `day start`
and `day run` accept one boolean `operatorTurn` or `operator_turn` field.
Two spellings together still go to Python because declaration order can
change the result. The failed sign-in case checks the message and the
blocked list on the next plan. The synthetic home has no MCP configuration.
Linux emits no MCP rows.

## `work focus` on a terminal (#1634)

On the owner's terminal `work focus` prints each horizon's title and why, as Python does.
The same homes are served as on a pipe.
It hands over with a plugin, a stdout that is not UTF-8, `CAREERBREW_EXTRA_KNOWLEDGE`, or a kept gate or study block with no title.
`day pm-grade` and `day send` still hand over on a terminal.

- **Hypothesis**: the native planner and ladder hold every number that Python's reason lines print.
- **Measurement**: `step_focus_terminal` on hosted Linux, which compares live Python with native on a terminal.
- **Success**: 1 census row (`work.focus`, `tty`) moves to native with 0 bytes different.
- **Pivot**: any difference after two fix rounds. Then keep the terminal form in Python.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## The first day end of a day (#1401)

`careerbrew day end` now ends the day without Python (`crates/cbcli/src/steps/rust15_day_end.rs`).
It writes tomorrow's handoff, saves the day log, keeps the PM draft, stops the loops and writes the day's page.
Every check runs before it claims the day, so a refusal leaves no `end` record.

It still hands over to Python for:

- a loop or session store, or a saved input that the day plan cannot handle;
- the owner's own edit of the PM draft, or a saved PM edit history it cannot read;
- settings, rows or calendar data that the day log or the day plan refuses;
- `--json` on a day that already ended.

The census moves `day.end` to native in the init and tty homes (2 rows).

- **Hypothesis**: a first `day end` needs no Python in a home that `careerbrew init` wrote.
- **Measurement**: `cargo xtask python-need`, and `cargo test --locked -p careerbrew-cli --test day_end` on hosted Linux.
- **Success**: `day.end` is native in init and tty, and 100% of the recorded cases match.
- **Pivot**: 1 mismatch after 2 fix rounds keeps `day end` in Python.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## Day commands in a home with a plugin

`day start`, `day run`, `day check`, `day end` and `day suggest` now run without Python when a plugin is installed.
The plan holds the plugin's `work_steps`, skills and source checkout.
`day check` runs the plugin preflight (`plugin_preflight` in `crates/cbcli/src/steps/rust28b_day.rs`).
`day suggest` writes the suggestion and its inbox item (`crates/cbcli/src/steps/rust16_suggest.rs`).

These still hand over to Python:

- a plugin whose policy lets an agent read business data;
- a team setting, for these commands, or a plugin's ladder, for `day end`;
- a plugin source folder that is not an absolute path;
- a plugin folder reached through a symlink, for the commands that build the plan;
- a lock `origin` other than `plugin:<name>`, for those commands;
- an empty `{}` plugin lock;
- every other condition the same command already hands over in a home with no plugin.

`day start` checks the installed `/work` folders before it moves a checkout, so a hand-over moves nothing.
After the refresh it reads the steps again, as Python's preflight does, and it skips links in those folders.
After a native `day start`, `day check` and `day end` read its record, the sign-in question and the handoffs, so both stay native on that day.
`day check` gives a long-running step no timeout, as Python does, so such a step no longer hands the command over.\n`day start` archives or lists the sessions of an earlier day, as Python's sweep does.
When a plugin's folder moved, it prints Python's `careerbrew plugin refresh` line.
`day check --json` redacts sensitive terms in its `preflight` findings, which Python does not.
`day update` also runs natively in a plugin home; a team setting still hands it to Python.

The census moves the five commands to native in the plugin home (5 rows).

- **Hypothesis**: the five day commands need no Python in a home with a plugin.
- **Measurement**: `cargo xtask python-need`, and `cargo test --locked -p careerbrew-cli --test day_plugin` on hosted Linux.
- **Success**: the five commands are native in the plugin home, and 100% of the recorded cases match.
- **Pivot**: 1 mismatch after 2 fix rounds keeps that command in Python.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

**Missing records in an `init` home (#1278).** `open`, `notify.open`,
`metrics.field` and `jobs.interview-gaps` no longer refuse (exit 64) only
because a record is not there yet:

- `open` and `notify.open` write the first web token (`day/web-token.json`, one
  `web.token` event) after every refusal they can know. They then start the
  checkout's server, which is Python unless `web_server` is `native`, so the
  Python-need table counts them as `python-exec`.
- `metrics.field` writes a new `field-salt` through the same store as Python, and
  never prints it.
- `jobs.interview-gaps` with an empty plan lists the best scored career-ops
  reports, as `strategy.report_rows` does.

- **Hypothesis**: the four commands leave the exit-64 group in all three homes of
  the Python-need table when Rust writes the records Python writes.
- **Measurement**: `cargo xtask python-need --write`, and
  `scripts/step-oracle.sh record step_rust19 step_rust28a step_rust28e_salt`.
- **Success**: 12 rows leave `exit-64` (four commands in three homes) and every
  recorded case matches.
- **Pivot**: leave a command with Python when its record cannot match.
- **Anchor**: issue #1250, group "Missing record or setup".

## Native `GET /api/work` (#1280)

**Hypothesis.** The native web server can answer the Work page without
Python. The body is Python's, byte for byte, with the same cache header.
Python does not redact this view, so the native view does not either.

**Measurement.** Run `heavy-run scripts/step-oracle.sh replay` in a clean
checkout, and `cargo xtask python-need`.

**Success.** `step_web_work` matches the recorded Python bytes on empty,
initialized, plugin and sealed homes. A second request is a cache hit and a
changed file is a miss. One web route fewer needs Python in each census home.

**Pivot.** Send the route back to Python if one byte differs.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

An empty `project_priority` ranks no project, as in Python.

The request still goes to Python for a stored shape the view does not read
the same way. Examples are a damaged file, a task with the old `link` key, a
time without an offset, team settings in a plugin, or a ladder file that does
not validate. A forwarded request writes no file and no event.

### Six more commands after `init` (#1278)

Six commands went to Python in a home that `careerbrew init` wrote.
They now run natively there, with Python's text, exit code and stream.

- **Hypothesis**: these six need no Python in an `init` home for the census input.
- **Measurement**: `heavy-run cargo xtask python-need --write`, and `cargo test --locked -p careerbrew-cli --test step_rust1278`.
- **Success**: 6 rows turn native in each of the 3 homes (18 rows) and 0 rows get worse.
- **Pivot**: 1 recorded answer that differs after one fix round. That command stays on Python.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### `import notion`

A bundle folder with no `manifest.json` gets Python's error line and exit 2, with and without `--check`.
A manifest that is wrong in another way still goes to Python.

#### `ladder import`

A missing file, or YAML with no `id`, `levels` or `competencies`, gets Python's error line and exit 2.
Every other ladder error still goes to Python.

#### `peer import`

A lesson file that is missing, is a folder, or is inside the data folder gets Python's line on stderr and exit 2.

#### `backup create`

A leading `~` in a backup folder expands to the home, as `os.path.expanduser` does.
This holds for `backup_targets` and for `CAREERBREW_BACKUP_DIRS`.
A `~user` folder still goes to Python.

#### `backup restore`

A relative path starts at the working folder.
A `~` expands in the destination only, as in Python.
A file that is empty, has a length that is not a multiple of 4, or holds a byte that is not base64 gets Python's verification error.
Other damaged backups and missing files still go to Python.

#### `pair join`

With no key and no terminal, the binary reads one line from stdin.
A line cannot be read twice, so every check that hands over to Python comes before the read.
The binary then decides the line as Python's `Fernet(key.encode())` does, and writes the same key.
It never prints the key.
A terminal with no key still goes to Python, which shows a hidden prompt.

Stdin text that is not UTF-8 gets Python's answer for the locale.
In the C and POSIX locales and in UTF-8 mode, the key is not valid.
In another UTF-8 locale, the line is the codec error, with class `unicodedecodeerror`.
The binary refuses before the read when `PYTHONIOENCODING` is set or the locale has another codeset.
It also refuses before the read when this user cannot write the key file or its folder, or does not own an older key file.
The key file has mode 600 before it holds the key.

#### Day review points

- `day render` redacts its page lines once.
- A day row with a summary, link or step text that is not a string goes to Python.
- A promotion plan keeps its own ladder and level, and again needs the machine's own time zone.

## Sending the PM update on the web (#1280)

The web front answers `POST /api/pm/send` itself (`crates/web/src/pm_send.rs`).

A request goes to Python, before anything is sent, when:

- a proxy or a host policy applies to `slack.com`, or the token does not resolve;
- a source or connector list does not read as Python reads it.

Draft and send check ticket links using the effective ranked project setting.
Both use Python’s Unicode word and line break rules. Drafts also use the same compact and ISO week date forms as the day-log reader. An unlinked reference returns the same 400 and content-free refusal event before any draft or delivery write.
Send checks the saved project data and uses the first Slack source in the
shared inventory, including installed plugin sources. The comparison records the send bytes and receipt for a plugin Slack source. A proxy or an unavailable credential can stop the send before it writes and leave the draft available. It checks the page's
destination against current settings before it resolves a token.
After the send call nothing forwards, so one request is never posted by both servers.
The guards of `send_pm` are ported.
A request that names no destination is refused, and so is a destination that changed.
A second post of the same update today or the day before needs `again`.
Each attempt has its own mark, so a refused resend keeps the earlier one.
The receipt is saved before the events, and a failed save answers "sent, but the receipt was not saved".
The request body is what `json.dumps` writes, so non-ASCII text goes as `\uXXXX`.
`tests/oracles/record_web_pm_send.py` records Python's answers, files, events and sent bytes, with a fake opener in place of the network.
The Rust tests replay them with a fake sender and count its calls.


**Job search measure as a library (#1356, part 1):** `search.compute` moved from
`crates/cbcli/src/steps/rust28f.rs` to `crates/career/src/search.rs`, with the
same refusals, so the web server can use it without a copy.
Part 2 ports the rest of `center.build` and routes the request.

**Native `GET /api/jobs/search` (#1356, part 2):** `crates/career/src/center.rs`
builds the Command center for a home with no career-ops report, no job-switch
file and no job news page: the target and timeline, the saved strategy's
companies, the last scan, the pipeline, the hours with income per hour, and the
next 3 actions.
The body and the `X-Careerbrew-Cache` header equal Python's.
Every other home forwards, and so does a home with a career-ops tracker, tutor
clocks, a strategy that Python would plan again, or a stored value Python reads
another way.
The route stops the plan pace at the weekly limit, as Python does.

**Native career-ops inputs (#1356, part 3):** The same route reads evaluated
reports, their latest liveness verdicts, and the application tracker in Rust.
Reports carry the posting location and pay text from their Machine Summary.
Tracker stages feed the funnel, pipeline and interview cooldown. A stale or
missing strategy can be rebuilt in memory from these inputs without saving
a strategy or emitting a strategy event. The route also reads the job-hunt
skill’s plain HTML news reports, with the same freshness action. Job-switch
plans, tutor clocks and input shapes that Rust cannot match use Python.
For example, a posting URL with a query and a liveness ledger uses Python’s
URL comparison. The route replay pins file times after sealing and verifies
a cache miss with updated bytes when a report changes.
The shared Unicode company-name folding also preserves names with accents
in the saved strategy, application history, and follow-up action IDs.

**Hypothesis.** Porting the search view as a library first moves the route with
no copied logic in the web crate.
**Measurement.** `uv run python tests/oracles/record_jobs_search.py` records
27 homes from the current Python (24 answered, 3 forwarded), and
`cargo test --locked -p careerbrew-web --test jobs_search` replays them.
No test runs the recorder, so the fixture can drift from Python.
`cargo xtask python-need` counts the route.
It confirmed the committed rows: the route is native in all 3 census homes.
**Success.** The route is native in all 3 census homes and every compared body
equals Python's, key order included.
**Pivot.** If more than 5 compared bodies differ, record the differences and
port one part of the view per pull request.
**Anchor.** [Fowler, Strangler Fig](https://martinfowler.com/bliki/StranglerFigApplication.html) (2024).


## Day send on a terminal and with --yes (#1589)

`careerbrew day send` prints the owner's preview on a terminal and posts with `--yes` without Python.
The send uses the web route's decision, marks and receipt (`crates/web/src/pm_send.rs`).

It hands over to Python (exit 64) before the first write, when:

- the web route would hand over or refuse (no destination, no connector, a proxy, a ranked project, a plugin);
- the update is already marked as sent and `--again` is not given;
- the preview has a content check or an unlinked reference;
- the home holds a file this command does not serve, such as an earlier sent update or a source in `work/sources.yaml`.

After the post nothing hands over, so one command never posts twice.
The output is redacted one Python `say` text at a time, so a private word split over two lines is found.
`tests/oracles/record_day_send.py` records Python's output, files and events, with a recorded Slack reply.

**Hypothesis.** The web route's send decision serves the command with no second copy of the guards.
**Measurement.** `cargo test --locked -p careerbrew-cli --test step_day_send` replays 14 recorded cases; `config/python-need.csv` counts the command.
**Success.** `day send` needs no Python on a terminal in the census home, and every compared output, file and event equals Python's.
**Pivot.** If more than 5 compared cases differ, hand over every send with `--yes` and keep only the preview.
**Anchor.** [Fowler, Strangler Fig](https://martinfowler.com/bliki/StranglerFigApplication.html) (2024).

## Read-only commands with a company plugin (#302)

**Hypothesis.** `changes`, `checklist` and `peer status` refuse a plugin home only because of a blanket guard, so they can answer without Python.

- `checklist` counts each plugin's evidence sources for "Connect a work tool".
  `GET /api/checklist` uses the same reader.
- `changes` hashes each plugin tree, ladder and company file.
  It serves a first run and an unchanged snapshot.
  A change with a plugin goes to Python before any write, because the pivot re-plans from plugin files.
- `peer status` reads no plugin file.
  The plugin's terms redact its text.

**Measurement.** `cargo xtask python-need`, plugin column.
**Success.** Three fewer plugin rows need Python, and the served cases equal Python.
**Pivot.** Keep the refusal for a command with one difference that one fix round does not close.
**Anchor.** Issue #1236 (2026) sets the cutover metric.

## Review and weekly metrics with a company plugin (#302)

**Hypothesis.** `review` and `metrics weekly` refuse a plugin home only because of a blanket guard.

- `metrics weekly` obeys a plugin policy `metrics_share: false`.
  A corporate machine still goes to Python, because of the readiness rows.
- `review` accepts installed plugin files in a fresh home.
  A home with outcome data still goes to Python, as before.

**Measurement.** `cargo xtask python-need`, plugin column.
**Success.** Two fewer plugin rows need Python, and the served cases equal Python.
**Pivot.** Keep the refusal for a command with one difference that one fix round does not close.
**Anchor.** Issue #1236 (2026) sets the cutover metric.

## `indie run` with a company plugin (#302)

**Hypothesis.** `indie run` reads no plugin file, so the plugin guard can go.

- The plugin's terms redact its text and its run page summary.
- A corporate machine still goes to Python, which refuses `indie`.

**Measurement.** `cargo xtask python-need`, plugin column.
**Success.** One fewer plugin row needs Python, and the served case equals Python.
**Pivot.** Keep the refusal if one fix round does not close a difference.
**Anchor.** Issue #1236 (2026) sets the cutover metric.


## Terminal writes (#1420)

`work promise done`, `dropped` and `step` print a redacted confirmation
or error on a terminal. Python returns before it builds the promise list.
The separate `day handoff` path keeps its own terminal check.

Before a terminal write, check the plugin lock, machine role and output
encoding. An unknown role, unreadable machine record, plugin lock or
unsupported encoding sends the command to Python before any change.
Live pseudoterminal tests compare Python, native and console output. Record
these answers with the hosted recorder before removing Python.

`work team add` shows the saved name and `day question recheck` shows
the question, options and pick. Each line uses the same redaction as
Python. A nonempty terminal recheck with `--json` still needs Python to
preserve field order. `day question close` keeps its short confirmation.
An empty option has no pick label when the saved question has no pick.

`pair init` displays the generated key only on a real terminal. The console
passes stdout through for that case. A terminal hint alone cannot send a key
to a pipe. Conflicting terminal hints and terminal input with redirected
output hand off before writing. Tests compare the last line with the generated file
and mask it before comparing the three outputs.

## One answer for business text on a terminal (#1420)

Python's `may_show_business()` is true on a terminal.
`Ctx::shows_business()` gives the same answer for a home with no plugin.
With a plugin, a terminal refuses, because the plugin policy decides.
These nine commands print both forms: `data show`, `day history`,
`day question list`, `day results`, `draft show`, `signals`,
`work agent show`, `work claim list` and `work team list`.
The sealed terminal case for `day results --show` checks the full title and local time (#1561).
`draft show`, `day question list`, `day history` and `day results` also refuse
on a terminal that is not UTF-8, where Python stops with `UnicodeEncodeError`.
`work session list` and `work promise list` follow the same rules. Their live
comparisons are in `crates/cbcli/tests/step_rust16.rs`. The full session JSON
prints its rows on a terminal too.
`work proofs list` and `work proofs view` print Python's full form too, with
claims, projects and links. Their live comparisons are in the same file.
`work project show` adds the title, the status notes and each next step's
title, with live comparisons in `crates/cbcli/tests/step_rust24.rs`.
`work project sync` answers there too when there is nothing to sync and no
evidence file.
`work plan` shows each task title there (`step_rust18.rs`).
`day handoff` shows each item's text there (`step_rust16.rs`).
`work standup` without `--show` prints the same there as in a pipe.
`work feed open` prints the event and its original text there.
`crates/cbcli/tests/step_terminal_reads.rs` holds the terminal recordings
and the refusal cases.
The census rows of these four lists say `native` in the `tty` home (#1281).
They were stale: a row that improves passes the census, so no job asked for the edit.
The lists still hand over with a plugin or a stdout that is not UTF-8.
`work session list` also hands over with agent activity, a `day/work-*` file, or `--json` with rows.

**Hypothesis.** One shared answer removes most of the 30 terminal refusals.

**Measurement.** `cargo xtask python-need`, home `tty`.

**Success.** 30 rows become 5 or fewer by 6 January 2027.

**Pivot.** Fewer than 8 rows move in the first pull request: list the real
reason for each row and split the work by reason.

**Anchor.** Fowler (2024),
[Strangler Fig](https://martinfowler.com/bliki/StranglerFigApplication.html).

## One checkup after a page write fails (#741)

After `checkup` saves coverage and logs the run, a failed page write
ends the command with exit 1 and a single `cli.error`. This applies even
without plugins. Rust includes the operating system's reason for a failed
write, without printing the file name. The dated files already
written remain on disk. A failure updating `latest.html` can leave
the previous latest report in place.

**Hypothesis.** Keeping the report failure in Rust prevents a duplicate
checkup and preserves the coverage change from the start of the run.

**Measurement.** In hosted `native-cli`, make `latest.html` a directory
in a synthetic home. Inspect the events and the dated report in both
offline and source-free online mode.

**Success.** One checkup and one error per run, one collection online,
zero collections offline, exit 1 and the original coverage change.

**Pivot.** Stop at one retry, one changed delta or one extra event.

**Anchor.** The 2026 Python `checkup.coverage_step` and `checkup.run`
write coverage and the event before the CLI asks for a report.

## A single server start on failure (#743)

After Rust selects a launcher, failures saving the token, starting the
server or saving its pid end the command with exit 2. If the state write
fails, Rust stops the child and waits for it to exit. The browser receives
the original view. The confirmation on the terminal hides sensitive terms.

**Hypothesis.** When a new server exits or stops answering, keeping the
failure in Rust prevents a second start by Python for both `open` commands.

**Measurement.** In hosted `native-cli`, use a synthetic front that logs
each launch. Compare the result with Python and time the failed start.
Check the exit code, error event, browser calls and saved server state.

**Success.** One launch, exit 2, one matching error event, no browser
call and less than 25 seconds for a 20-second wait.

**Pivot.** Stop on one extra launch, one output mismatch or one wait
of 25 seconds or more.

**Anchor.** Python's `server.start_background` and `cli.main` (2026),
tracked in issue #743.

#### Owner goal queue (#1574, #303)

The planner checks the same lock path that setup uses to save plugins.
If that path exists, Python handles the plan.
The two competing writer tests pass their isolated home to the router and require the other edit to run before the final read.
After validation the writer reads the file again under the lock. It keeps
new long-term goals and history. If the queue changed, Rust hands over
before saving. Keeping a nearer interview leaves the replacement empty.
After saving, the planner reads the queue again. If another writer replaced
it, the planner builds study blocks for the new queue. A failed read stops
the command without retrying the edit.

- **Hypothesis** — Sharing the queue decision and the web planner lets the native command keep a nearer goal when the owner sets a later one.
- **Measurement** — Run `gh workflow run ci.yml --ref feat/303-goal-queue -f part=native-cli`. Compare CLI output, the saved queue, history, plan and events with Python for the six #828 cases.
- **Success** — All six cases match, zero files change on hand-over and one Python test file retires.
- **Pivot** — Keep the Python suite if any case still needs Python. Forward unsupported plans before writing.
- **Anchor** — [Python queue decisions](../src/careerbrew/goals.py) at `011bda764` (2026).

The native goal writers share the goals directory lock. Insert a task after
the queue save in the hosted check. The new plan must include that task
once. A failure after saving must never start another writer.

The owner command shares the teacher's queue edit and the Goals page's planner.
The [planner comparison](../crates/cbcli/tests/step_rust16.rs) covers all six
#828 cases, a sealed queue and plan, and a calendar that requires Python.
The native writer needs a personal home and either plaintext mode or an
existing key. It hands unsupported calendars, plugins and project homes to
Python before saving. It stops on a write error because a second attempt
could apply the edit twice.

#### Owner long-term goals (#1580, #303)

After cleaning the entries, the writer rereads the file under the directory lock.
It keeps any newer queue and history. If the long-term list itself changed, it hands the command to Python before saving.
The conflict test replaces the list after the locked read and requires exit 64.
The other writer’s file must survive byte for byte.

- **Hypothesis** — The existing Goals page writer can append a long-term goal for a terminal owner while preserving the upcoming queue, history and daily plan.
- **Measurement** — Run `gh workflow run ci.yml --ref feat/303-goal-long-term -f part=native-cli`. Compare output, exits, events and files for a new list, an existing list, a blank entry and an encrypted home.
- **Success** — All four cases agree with Python. Zero changed files on an unsupported date or malformed list. No plan rewrite.
- **Pivot** — Keep unsupported inputs in Python before any write. Retain the shared goals suite while it covers other Python commands.
- **Anchor** — [Python owner commands](../src/careerbrew/cli.py) at `011bda764` (2026).

Test a competing queue change just before the long-term edit takes the lock.
The locked save must preserve the new queue and history and append exactly
one entry. A lost entry blocks the change.

The native owner command appends to the list the Goals page edits.
It keeps Python's two counts. The message includes the requested entry,
even if it was blank. The event counts only the saved entries.
An invalid date or malformed list goes to Python before any write.

## The Rust web server inside the CLI (#1470, #1952)

`careerbrew-native` is the only web server for `serve`, `open`, `notify open`
and the web part of `start` (#1952).
The `web_server` setting takes `native` alone, and a saved `python` value is ignored.

- Rust answers `GET /api/ping`.
- The Python handler starts on the first request that Rust does not answer.
  There is one handler at most. A request waits 20 s for it, a handler with no
  port after 60 s is stopped, and a handler that fails is not started again for
  10 s.
- With no interpreter such a request answers 502 and says how to install it.
- A home with team settings needs no handler for a ported route (#1979). The
  views read the plugin and team defaults under the saved settings
  (`team_settings::under_saved` for a reader of the raw file), and
  `tests/unit/test_rust25_component.py` compares each ported GET route with
  Python in one synthetic team home.
- With no built web app, or with a taken port, `serve` says so and ends.

`day/web.json` keeps `kind`.
A tracked server of another kind than `native`, or of none, was started by an older version.
The next start names it on stderr, stops it and starts the Rust one, only after the new server answered on a spare port.
Python's `server.start_background` launches the same binary.
It starts Python's own server only in a checkout with no built binary or web app.

- **Hypothesis**: a home with `web_server: native` runs `serve`, `open` and
  `notify open` with no Python.
- **Measurement**: `cargo test --locked -p careerbrew-cli --test step_rust28a`
  and `--test web_backend` on the hosted runner.
- **Success**: 100% of those tests pass, with 0 runs that start a second
  Python handler.
- **Pivot**: a second handler or a wrong exit after 2 fix rounds: go back to
  the separate `web-component` front only.
- **Anchor**: Humble and Farley (2010), Continuous Delivery: release a switch
  separately from the code behind it.

## Day reads in a company plugin home (#1248)

`day history`, `day next`, `day plan`, `day pm-grade` and `day send` run natively when a company plugin is installed.
Their file checks now accept what `careerbrew plugin add` writes.
Before this, `day next` and `day plan` did so only in a plugin home with a task list (#1359).

A plugin goes to Python where Python would read something the binary does not:

| Command | Goes to Python when a plugin |
|---|---|
| all five | grants agents business reading (`agent_may_read_business`) |
| `day history` | declares `work_steps`: Python shows those steps by plugin and number |
| `day next`, `day plan` | sets team work hours, has an Outlook evidence source, or has a ladder the binary cannot load |
| `day next`, `day plan` with a task list | has `team_settings`, or replaces the `generic-swe` ladder (#1483) |
| `day pm-grade`, `day send` | has `team_settings`, an Outlook evidence source, or replaces the `generic-swe` ladder |

`day send --yes` still goes to Python.

A plugin that Python cannot read goes to Python too: a broken lock or manifest, or a bad team default.
An unknown `selected_team` goes to Python as well, although Python answers it.
A lock with no `plugins/` folder goes to Python before Rust creates anything.
`day history` also goes to Python for a team's `work_days` or a lock entry with no `origin`.

Rust does not merge team work hours with the user's own settings.
It sends every home with a team work-hour default to Python, also when a personal setting sits beside the team one.

`crates/cbcli/tests/step_plugin_day.rs` compares both sides live.
It also holds the refusal cases for a team's settings (#1483) and for plugin files that cannot be read.

- **Hypothesis**: a company-plugin user needs Python for five fewer day commands.
- **Measurement**: `cargo xtask python-need`, rows with home `plugin`, and `cargo test --locked -p careerbrew-cli --test step_plugin_day` on hosted CI.
- **Success**: the five rows move from `python` to `native` and no comparison differs.
- **Pivot**: keep a command in Python when one plugin case differs.
- **Anchor**: McKeeman, "Differential Testing for Software", Digital Technical Journal 10(1), 1998.

## Profession routes on the web (#1280)

`GET /api/jobs/profession` answers in the native web server.
`POST /api/jobs/profession` answers the `label` action and an unknown action there too.
With a configured Python interpreter, Rust handles `check` and starts one source reader for job boards, O*NET and exchange rates (#1357).
`crates/career/src/profession.rs` reads the saved report and computes every number.
A damaged report, or a value Python would read another way, goes to Python.
The server builds the answer once before it writes the marks, so every hand-over comes first.
After the write it reads the files again, and answers from what it held when it cannot read them.

The census counts both rows as native, because it sends no `check`.
`cargo xtask python-need` confirmed the committed rows: 2 routes in 3 home modes.

**Hypothesis.** The saved report holds every fact the page needs, so Rust can answer without the posting text rules.

**Measurement.** `uv run python tests/oracles/profession_web.py`, then `crates/web/tests/profession.rs` on hosted Linux.
It compares 10 made-up homes: new, inputs only, filled, two reports, assumed rates, encrypted, plugin, far time zone, team plugin and damaged.
The test also damages one home 21 ways and checks that each mark goes to Python with the files and the log unchanged.

**Success.** Zero differences in the body, status, cache header, saved report and event rows.

**Pivot.** One difference left after two fix rounds keeps both routes in Python.

**Anchor.** McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).


## Inbox decisions on the web (#1280)

The web front answers `POST /api/inbox/*` and `/api/inbox-group/*` itself.
It runs `careerbrew-native __web-inbox`, as `GET /api/daylog` does, because the answer holds the rebuilt day log.
The request body goes to it on stdin, so `ps` never shows the owner's text.
Reopening a suggestion stays Python's, and so does an accept of a task whose title or fields the day log may not read.

A request goes to Python, before any write, when:

- the native day log cannot serve the home (for example an open `new-task` proposal);
- it accepts a proposal other than an `agent-task`, or accepts anything in a home with `work/projects.yaml`;
- it answers a question other than `impact`;
- it names another action, or `text` is not a string.

After the write nothing forwards.
If the day log cannot be read then, the answer is 500 and says the decision is saved.
`crates/cbcli/tests/web_inbox.rs` replays the answers that `tests/oracles/record_web_inbox.py` records from Python.

## Input handover ledger (#1828)

[The handover ledger](../config/handover-ledger.csv) records which inputs
still need Python after the first native port. The dependency census probes
one argument list per command. Use the ledger to track the branches those
probes miss, and the handover counts below to see which ones run on a real
machine.

- `command` names a CLI command or an HTTP method and route. Semicolons
  group commands that share a cause. A trailing `*` covers a family or
  a route with a variable suffix.
- `where` points to the Rust functions that reject the input or propagate
  that decision. On the CLI, a step returning `None` means exit 64.
  On the web, the equivalent is `Outcome::Forward`. A helper can return
  `None` to let another native handler try, so follow the caller to the
  actual handover before adding a row.
- `class` is `normal` for supported inputs, `rare` for damaged or unusual
  inputs, or `state` for a condition such as a busy lock or missing key.
  Use `port` for normal inputs and for machine states where work could be
  lost. Use `refuse` for rare inputs and states that can stop safely.
- For each refusal, `input` holds one sentence that states the problem and
  tells the person what to do. `cargo xtask handover-ledger --refusals`
  lists those sentences. A direct refusal prints them on standard error
  as `refused:` lines before `native: unsupported <command>` (#2148),
  under "possible causes; it may be none of these". A read request that no
  Python can answer adds them to its error; a write adds none. The
  hand-over paths and exit code 64 are unchanged.
  `crates/web/src/refusal.rs` picks the sentences. A hand-over reason that
  a `*` row names prints those rows alone. Otherwise every row of the
  command prints, because a refusal does not yet say which one it met.
- For each port, `issue` names its work package under #1236. Keep the
  row when the native route handles the input and hosted parity checks
  pass. Change its decision to `done` and replace its work package number
  with the closing PR number. Keep the original `command` and `input`,
  which identify the row in the baseline. Use the same closure rule
  when a native refusal replaces a Python handover.
- Run `git fetch origin main` then `cargo xtask handover-ledger` to count
  the remaining rows. It reports rows added since `origin/main`, including
  new ports. The check rejects an empty ledger, a missing baseline row
  or a `done` row that becomes `port` again. It also rejects a `refuse`
  row that names no CLI command. A `careerbrew-web` test rejects a row
  that names no API route.

The ledger starts with 225 rows. Of those, 162 are open ports, 62 are
refusals and 1 is done.

The first census uses the audit heads for retained data (#1821,
`9cdcdcd7c`), leak checks (#1824, `dfdb0a61`) and wrong targets (#1826,
`9972ba84`). Preserve those controls when replacing the handover.

### Remaining setup and transfer inputs (#1834)

- **Hypothesis**: Native setup and transfer handlers can serve more routine inputs while preserving Python output, stored data and the allowed destinations.
- **Measurement**: Compare synthetic fixtures with Python in hosted `native-cli`. Use `cargo xtask handover-ledger` to check the preserved baseline and count the remaining ports.
- **Success**: At most 6 open ports for #1834 and 0 output, file or event differences on promoted inputs.
- **Pivot**: At 1 difference or a write before handover, keep the affected input open.
- **Anchor**: Input handover ledger and setup contract (#1834, 2026).

The ledger keeps the original input keys. The narrower rows record which supported inputs still hand over and which damaged inputs should stop before the first write. The launcher can still use Python for these inputs during migration.

| Area | Verified or promoted inputs | Inputs still handed to Python |
| --- | --- | --- |
| Visibility and secrets | Terminal `data show` with plugin terms. Hidden terminal input with the synthetic Keychain, including the denied backend message. | Terminal commands whose own renderer or write policy still depends on a plugin grant. |
| Receipts and pairing | A request with prior guidance, receipt reads and decisions, and a pairing key linked to an existing or missing file outside the data root. | Repair unreadable receipt files and locks. Restore the pairing key or fix the key path when it cannot be written safely. |
| Configuration and data | Team time zones, edits that preserve finite decimals, bulk encryption recovery and key-only views. | Shared settings shapes and file aliases that a reader cannot represent. Repair malformed YAML or restore a missing key before changing data. |
| Setup and plugins | Repeated initialization, work-only corporate setup, signed add and update, and install, refresh or removal that preserve the other plugins. | Corporate role changes that need job-hunt cleanup, unsupported setup sources, command deployment, plugin extensions and moving evidence. |
| Sync | Live UTC export with a saved time zone, export through a link outside the data folder, paired corporate import using a weighted ladder, standard Base64 pairing keys, and existing saved decimal settings. | Supported transfer settings and paths outside the native reader. Restore invalid keys and repair unreadable or unsafe bundle paths before transferring. |
| Backup | The Restic command validates repositories and enforces corporate backup and restore policy. Both entry points use the same Rust backup command. | Choose an empty restore folder to protect the files already there. |

### Follow-up after train Y (#1834)

The backup routes reject an occupied restore folder before staging a restore.
The plugin installer preserves other installations during local add and refresh.
It supports HTTPS and SSH checkouts through Git.
Removal holds the inbox lock while deciding which items to purge.
After acquiring the inbox lock, it scans each JSONL file under its record lock.
The installer opens sealed terms with the vault before changing the installed copy. A local folder takes precedence over Git, even if its name contains a colon.
Settings edits read and update the current settings under the shared lock.

A work-only home can set the corporate role while keeping its profile and work files.
The proof readers apply the same terminal and plugin policy as Python.
A data alias uses the resolved record's visibility rules, and a link outside the vault remains unreadable.

The remaining ports cover command deployment, extensions and moving plugin evidence, role changes that need job-hunt cleanup, broader terminal renderers, and unsupported settings and data shapes.

### Settings and role transition follow-up (#1834)

A profile edit preserves unrelated nested values and comments while replacing the requested single-line field.
An edit to an existing field keeps the root indentation and explicit document markers.
A single-line name or employer can be changed inside a multiline flow profile.
Profile edits keep CRLF line endings, and settings rewrites normalize them as Python does.
Selecting a team preserves decimal settings and recomputes the update under the settings lock.
Config show redacts each settings row as one message, including values with line breaks.
Sync export accepts normalized relative paths and checks the resolved destination before saving the bundle.
Rust expands a quoted home marker once for both the sync export check and write, correcting Python's use of two paths.
Sync import reads ladders from nested files when a plugin provides the ladder directory.
A plugin can also select nested ladder files with a recursive pattern.

A corporate transition checks all job-hunt folders before cleanup.
It also checks report paths before cleanup so an unexpected report folder cannot interrupt a partial transition.
It removes matching examples and derived reports and keeps work records.
New-user setup uses the same role-transition checks before it installs a plugin or changes the profile.
Without a company plugin, new-user setup asks for the plugin and leaves the existing profile intact.
New-user setup accepts relative repository search paths and records them in Python's normalized form.
It merges connector defaults in plugin order and keeps each manifest's field order.
The readiness report uses the selected team's ladder and level when personal settings leave them unset.
Init preserves existing directories and valid links inside the data folder at example paths.

Local plugin installation can extend an installed base and adopt the extension's defaults when settings still use the base defaults.
A first command plugin writes the same YAML source fragment as Python and runs Agentbrew in that folder.
Refresh can redeploy commands from several local plugins when the installed sources match the managed fragment.
Adding a command plugin keeps the command sources of earlier plugins and checks ownership before deployment.
The same deployment checks apply when installing or refreshing a command plugin from a supported Git checkout.
Removing a command plugin refreshes the managed fragment and keeps its local source.
A local extension refreshes after its base and sees the settings saved by earlier installs in that refresh.
Install and refresh check for conflicting ladder IDs across the installed plugins.
Updating a signed release preserves other installed plugins and replaces its installed copy, edits included.
It checks configured clients against the deployer's report when clients are present.
The evidence mover saves private records first, updates the shared local evidence file and reinstalls that copy.
Without a local checkout, the evidence mover reports the skipped plugin files and leaves them intact.
It moves evidence from several files and local plugins, and preserves both copies when their evidence differs.
Terminal and plugin visibility also applies to the supported draft, team and day readers.

Plugin refresh prepares mixed local and supported remote sources in dependency order before changing any installed copy. A single command plugin also uses the deployment path on refresh.

Feed show, links, open, pending and teammate activity use the native terminal and plugin visibility policy while still redacting plugin terms.

Native project list, rules, show and idle sync use the same terminal and plugin visibility decision as the project view.

Notification titles and work session listings honor the installed business reading policy in piped and terminal output. Status commands that report no business text use the same native path with or without a read grant.

The work plan, standup report and day logs show business text according to the terminal and installed policy.

Day handoff reads use terminal access or a plugin business reading grant, with the same redaction as Python for text views.

Opening a work session decides whether to show the project brief before changing the session records.

Adding a teammate uses the installed read grant for its confirmation and keeps plugin terms redacted.

Authorized question lists preserve all fields in JSON, and closing a question uses the same writer with or without a read grant.

Question recheck retains the persisted JSON field order for authorized readers and checks the stored question shapes before writing.

Work focus, day plan and day next use the plugin read grant for task titles as well as terminal visibility.

The day inbox uses the active business grant for supported proposals, with the resource checks applied before the inbox write.

Re-adding a plugin from a moved local or remote source keeps the original install time and other installed plugins.
An installed copy with its own edits is replaced from the source.

Feed pulls, cached checkout updates and growth reports use the shared visibility check instead of treating an unreadable policy as permission.

Draft operations that print only diagnostics or counts keep the same native path when a plugin grants business reading.

**Focus promotion context (#1831).** Quarter, Year and Company use the
planner's task-link reader when a competency ID matches a stored task.
They also show its project, if one links to the task. Focus explains a
missing ladder or level and reads stale HTTP links with either scheme case.
The stale view also recognizes links with a query or fragment on the host
root, and links with IPv6 addresses or international domain names.
Focus and Work Projects read older source age limits stored as text.
Work Projects uses the same project and prep gates as the Work dashboard.

Today, Week, the day log and the planner parts of Focus read team work
hours and work days when personal settings omit them. Today, Week and the
planner in Focus also read the team's promotion target and project rankings.
A plugin ladder can replace the bundled ladder when the web planner ranks
tasks. The plugin can name the ladder file or its folder.
When a saved ladder or level is gone, the web planner still schedules
work without promotion bonus points.
The full day log uses the same promotion target for Focus advice and PM
draft grading.
The web planner can use a plugin's Outlook calendar with the same
supported token and transport as a personal Outlook connector.
The day log also shows Slack delivery when the installed plugin supplies
a Slack source. Rebuilding the log does not contact Slack.

If a native dashboard rebuild has already written a record, the server
returns an error when the rebuild cannot finish. It keeps the saved record
and does not run the Python handler again.

The Work dashboard uses the same repeated-wildcard priority matching as
Today. A saved rank such as `sync**` still applies to matching tasks.
Work displays a legacy single task link without rewriting the task. The
link also counts when Work checks which project rank applies.
Today and Week keep escaped punctuation and line breaks in local calendar
meeting titles, including titles split over two lines in an export.
Standup reads saved timestamps with a UTC suffix and fractional seconds.
The live feed review keeps those fractions in the saved time, age and expiry.
Direct and adapter receipts also keep microseconds in their timestamps and
freshness checks, including when a source just passed its time limit.
The health view reads both connector and file adapters, including a file
adapter supplied by a plugin. A source set by the user keeps its name.
Team defaults set the Standup days, window and project ranks when the user
has not saved personal values for those settings.

Inbox decisions compare the selected rows again under the inbox lock.
If a selected row changed while the request waited, Today asks the user
to reload and review the suggestion again before saving a decision.
Group actions skip members already decided while the request waited.
The inbox reads the decision clock under the lock, including decisions
started in Notifications.
An inbox source suggestion can be accepted after the project already has
that source. The lock check leaves the project record as it is.
Accepting a new source for a regular project checks the updated housekeeping
notes before it saves the project and the decision.
The day log reads questions among all open proposals, including a reopened
suggestion to add a task from a ticket. Inbox also reads older task links
and displays ordinary web addresses with explicit ports or IPv6 hosts. Installed
plugins can supply ticket links with an explicit port alongside inherited
project ranks and the user's proposal grouping setting.
Closing a promise or deciding a notification builds the changed view under
the lock before it saves. A notification can use the staged Inbox rows when
that decision also edits the Inbox.
Notifications can read older local timestamps without an offset and snooze
into the repeated hour after clocks change. The agent view accepts saved
event files with either standard line ending.
An empty lock left after the last plugin was removed allows the day log
to rebuild without the plugin folder.

Jobs opens an interview loop from a saved company alias or an equivalent
company name. It includes the sources used by individual tips and traps.
The interview list and guide recognize accented company names and join
them to the saved practice score and stale marker.
Job search reads saved shortlist and study files, including a section
borrowed from an older report. A saved study plan supplies the week and
hour targets. Posting liveness matches links after removing tracking
parameters and sorting the other query values.

## Real hand-overs to Python (#1602)

**Hypothesis.** Fewer than 15 command and reason pairs account for at
least 90% of hand-overs in seven days of normal use. The census covers
one argument list per command and cannot measure this distribution.

**Measurement.** Run `careerbrew metrics field --handovers` after seven
days of use. Compare the top 14 counts with the seven-day total.
For the implementation check, use synthetic homes on hosted CI only.
Exercise CLI refusal, actual web forwarding, native success, logging off,
old records, both window boundaries and untrusted input.

**Success.** Each hand-over has one fixed reason. The two windows count
each hand-over once and expose zero user values. The table takes less
than one second to produce on the synthetic event log.

**Pivot.** A single leaked value or incorrect count stops the change.
More than 40 real pairs in seven days calls for a new estimate before
the January migration decision.

**Anchor.** Martin Fowler, [Strangler Fig Application](https://martinfowler.com/bliki/StranglerFigApplication.html), 2024.

## Owner checks in non-interactive tests (#1462)

**Hypothesis.** A test switch alone currently stands in for the owner.
Requiring a fixture marker as well will keep ordinary homes unchanged when
a caller sets the switch without a terminal.

**Measurement.** Run the hosted `native-cli` and `checks` parts.
Check both goal edits, approval decisions, direct task creation and device
sign-in with piped input and output. Compare the saved state before and
after each refusal. Rust hands device sign-in to Python.

**Success.** All five paths refuse or hand over safely in both languages,
with zero changes to owner records and zero device sign-in requests.
Marked fixtures still exercise the owner paths.

**Pivot.** Investigate any single unexpected write or sign-in request
before merging. If fixture changes take more than one day, migrate one
shared fixture at a time.

**Anchor.** Saltzer and Schroeder, [fail-safe defaults](https://web.mit.edu/Saltzer/www/publications/protection/), 1975.

The Python and Rust CLI check a fixture-owned empty file beside the
explicit data folder. Its name includes the folder name so a second home
in the same directory gets no permission. A symlink cannot substitute for
the home or the marker. Keeping it outside the folder lets tests start
with no records and keeps the marker out of backups. The application
never creates it. This check protects against the environment switch
alone. It cannot isolate a caller with write access to the parent folder.

The Outlook component fixtures mark only the two cases that simulate an
owner terminal. Both browser seed launchers reject an unmarked supplied
home before the first write. The shell launcher creates a marker only
when it creates a fresh scratch folder itself. US-37 marks its separate
browser home before it starts Playwright. Never restore real records
into a test folder. A marker stays beside the folder when its contents
are replaced.

`day inbox` prints a goal suggestion's full lines and a competency question on a terminal (#1420). Other open items are in the section on #1750. A terminal that is not UTF-8 stays with Python before the inbox is written.

`work project show` and `work project sync` also refuse a terminal that is not UTF-8 (#1420).

### Launch and report errors after a write (#743, #741)

- **Hypothesis**: Ending hand-over eligibility before saving the token also prevents a retry when starting the child or recording its pid fails. The browser can open the full view without printing a sensitive term. Checkup can retain the OS error without starting a second run.
- **Measurement**: Run the hosted native-cli part on the combined branch. Break the executable, the state write and the latest page in separate synthetic homes. Compare browser and console output with a synthetic term.
- **Success**: Each failed launch gives exit 2, 1 error, 0 running children and 0 retries. Only the browser sees the term. The failed checkup prints 1 OS reason.
- **Pivot**: Stop on 1 repeat, 1 leaked term or 1 missing error.
- **Anchor**: The launch and checkup reviews in PRs 1630 and 1632 (2026).

## Day run and the PM grade on a terminal (#1236)

`day run` and `day pm-grade` now run natively when stdout is a terminal.

- `day run` adds each row's summary to the text form.
  `--json` keeps the public step fields, adds each row's `text`, and leaves
  paths and questions unredacted, as `may_show_business()` does in Python.
- `day pm-grade` shows the graded lines and the reword hints, in text and in
  `--json`, with and without `--record`.
- Both hand over (exit 64) before the first write where the agent's run
  already does. `day pm-grade` also hands over on a terminal with team
  defaults or `CAREERBREW_EXTRA_KNOWLEDGE`.
- `work focus` and `day send` still run in Python on a terminal.
- Live comparisons: `crates/cbcli/tests/step_day_run_tty.rs` and
  `crates/cbcli/tests/step_rust28c.rs`.

### Collect evidence only once (#699)

- **Hypothesis**: Checking report history before collection and ending retries at the first write keeps one collection from replacing its own new-evidence count.
- **Measurement**: Run hosted native-cli with synthetic sources. Supply an unsupported report name, a tied report order and a failed latest page. Compare the stored files, source calls, evidence count and events. Repeat with pages off.
- **Success**: Each refusal leaves 0 changes and starts 0 sources. A late page error leaves 1 collection, its original count and 0 retries.
- **Pivot**: Stop on 1 repeated call, 1 changed file on refusal or 1 lost new item.
- **Anchor**: Python's `report.write` and `report._new_id` in `src/careerbrew/report.py` (2026) and issue #699.

With run pages enabled, `work collect` checks the report names, order and next sequence before it calls a source.
It checks the page ID before writing the cache, evidence or events.
A save error after that point ends the command with exit 1. It never starts a second collection in Python.

### Native work feed cycle with stored records (#1673)

- **Hypothesis**: Rust can close a stored batch and report missing required sources without a second run in Python.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=native-cli` with a stored acquisition and a gap with plain and JSON output. Compare output, exit code, stored files and event rows with the Python command.
- **Success**: At least 1 populated home served natively with 0 parity differences and 0 writes on refusal.
- **Pivot**: At 1 mismatch narrow the input before any write. Stop at 1 repeated action.
- **Anchor**: Python command implementation in `src/careerbrew/work/feed.py` (2026), issue #1673.

A stored direct batch now uses the live declaration and a nonblocking cycle lock.
Rust reads the batch under the feed lock and clears it once.
It promotes only completed, non-personal evidence into each local day, even when another source is missing.
A gap returns 1 in text and JSON. A busy cycle returns 2 and leaves the batch unchanged.
Saved standup rows still need Python to decide whether to publish. An unreadable batch hands over before locking.

**Terminal hand-overs not ported yet** (#1420), for the reads of the day, work and project commands:

- `day inbox` with other kinds of suggestion: see the section on #1750.
- `work standup --show` with a failed proof row: not ported yet, because the failed row is named by its title.
- A terminal with a company plugin, or one that is not UTF-8: not ported yet, because the native answer refuses what it cannot prove.

`day inbox` also runs natively with open tasks on a day with no results file (#1420). It asks the competency question for each open task with no competency, up to 5 open questions, as Python does. Results, tickets, projects and goals are not ported yet.

### Native work feed mark with stored records (#1676)

- **Hypothesis**: Rust can change a stored event’s ask or personal status without repeating a write without a second run in Python.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=native-cli` with a stored event, an undo and a missing id. Compare output, exit code, stored files and event rows with the Python command.
- **Success**: At least 1 populated home served natively with 0 parity differences and 0 writes on refusal.
- **Pivot**: At 1 mismatch narrow the input before any write. Stop at 1 repeated action.
- **Anchor**: Python command implementation in `src/careerbrew/work/feed.py` (2026), issue #1676.

`work feed mark` now re-reads the stored events under the feed lock for all five owner choices.
A personal mark removes evidence and project notes for the event and its recognition alias.
Rust checks the evidence and memory files before writing the mark. A later failure ends the attempt.
An empty plugin roster gives the same missing-event error as a home without a roster.
Python still handles a policy grant to read business data or an unsupported record.

#### Review cases for personal marks (#1712)

- **Hypothesis**: Remove a saved note reference even when the note file is gone.
- **Measurement**: Compare with Python on hosted native-cli using a saved event marked personal after removal of its note file.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1712 and the Python CLI in this checkout (2026).

A missing note clears its saved reference without counting a removed line.
A read error or concurrent edit keeps the reference for a later attempt.

### Native work project list --json with stored records (#1698)

- **Hypothesis**: Rust can list projects in a plugin home with the same redaction without a second run in Python.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=native-cli` with a project, an installed plugin and a plugin term. Compare output, exit code, stored files and event rows with the Python command.
- **Success**: At least 1 populated home served natively with 0 parity differences and 0 writes on refusal.
- **Pivot**: At 1 mismatch narrow the input before any write. Stop at 1 repeated action.
- **Anchor**: Python command implementation in `src/careerbrew/cli.py` (2026), issue #1698.

#### `notify open <id>` (#1499)

`notify open <id>` is native. It is what a pop-up click runs.
It marks the notification read, records `notify.act`, and opens `#/notifications/<id>`.
The web app starts before the mark, so a hand-over leaves the mark to Python.
A web app that fails to start still leaves the notification read, as in Python.
A second start waits for `day/web.lock`, as in Python, so two starts at once make one token.
An id the store does not hold, or a row with an unexpected shape, hands over before any write.
The printed id is redacted like every printed line.
A `BROWSER` entry with `%s` is a command line with arguments, as in Python.

#### An expired web token (#1499)

The native `open`, `notify open` and `start` renew a token past `web_token_max_days`, with the same file and the same `web.token` event (`age`) as Python.
They did hand over to Python, which cannot start the Rust server.
With a tracked server of the other kind, an expired token still hands over before any write: no ping can prove the switch.

#### A held web port (#1499)

The native CLI stops a careerbrew server that nothing tracks, as `server.stop_untracked` does.
It stops it only when it belongs to this user, its command line is a careerbrew `serve`, and it answers as one.
For any other program it prints Python's message and exits 2.
A foreground `serve` stops nothing, as in Python.

#### A slow tracked web server (#1499)

While the tracked server still listens, the native CLI waits up to 10 s for its answer, as Python does.
After that it stops that server and starts a new one.
If `serve_port` changed, it stops the old server too.
`cargo xtask python-need` still lists `notify.open` for a new home: the web server it starts is Python until `web_server` is `native`.

## A day plan with a task list (#1710)

`day plan` with a task list now runs natively with run pages on, in an encrypted home, and on a terminal.
The native run writes the run page that Python writes.
A terminal with no plugin prints the task titles.

Not ported yet: a title of more than one line on a terminal, and a terminal that is not UTF-8, because the redaction of those is not ported.
Not ported yet: a plugin home on a terminal, because the plugin policy for task titles is not ported.

- **Hypothesis**: `day plan` with a task list needs no Python on a normal day.
- **Measurement**: `cargo test --locked -p careerbrew-cli --test step_day_plan_tasks` on hosted CI.
- **Success**: the encrypted, run-page and terminal cases match Python.
- **Pivot**: a case that needs a module that is not ported stays not ported yet, with the module named.
- **Anchor**: census `config/python-need.csv`.

### Native checkup with stored records (#1697)

- **Hypothesis**: Rust can report coverage when the home contains projects or goals without a second run in Python.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=native-cli` with a project, a goal and both together. Compare output, exit code, stored files and event rows with the Python command.
- **Success**: At least 1 populated home served natively with 0 parity differences and 0 writes on refusal.
- **Pivot**: At 1 mismatch narrow the input before any write. Stop at 1 repeated action.
- **Anchor**: Python command implementation in `src/careerbrew/cli.py` (2026), issue #1697.

Checkup can read stored goals and projects on a personal machine.
It skips archived projects and reference sources when checking freshness.
An offline report names the stalest source and flags a notes path that points to a memory index.
An ambiguous age or unreadable input goes to Python before collection.
The online run makes the source refresh itself (#2129): it repairs old refs, reads each stale source, writes the notes, marks, stamps and proposals.
It checks the plugin policy `secret_backends` before it reads a token, and reads `env:`, `keychain:` and `op://` tokens as Python does.
A failed read is recorded as Python records it, with or without an HTTP status.
`work project absorb` uses the same readers, so it records the same reasons.
Every read happens before the first write; the writes then load the records again under the locks, so a change made during the reads is kept.
A web page that is no GitHub item, a memory source while project memory sync is on, or a connector over plain HTTP, a proxy or an `api` with a query still goes to Python, before the first request (#2194).
The cases are in `crates/cbcli/tests/checkup_refresh.rs`.
An error opening the evidence lock or saving coverage now fails that step and leaves the other checks in the report.
The live comparisons in `step_checkup_records.rs` use synthetic homes.

#### Review cases for checkup (#1715)

- **Hypothesis**: Hand over an unchecked source with a plugin reader before writing coverage.
- **Measurement**: Compare with Python on hosted native-cli using an offline checkup with an agent reader for repositories.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1715 and the Python CLI in this checkout (2026).

#### Review cases for ambiguous project rows (#1715)

- **Hypothesis**: Leave an age tie and a policy-dependent URL to Python before writing coverage.
- **Measurement**: Compare with Python on hosted native-cli using two sources aged 7.20 and 7.25 days and a URL outside a plugin host list.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1715 and the Python CLI in this checkout (2026).

### Native work team feed with stored records (#1678)

- **Hypothesis**: Rust can show the selected team member’s stored events with the same privacy limits without a second run in Python.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=native-cli` with a matching event, an unrelated event and a private term. Compare output, exit code, stored files and event rows with the Python command.
- **Success**: At least 1 populated home served natively with 0 parity differences and 0 writes on refusal.
- **Pivot**: At 1 mismatch narrow the input before any write. Stop at 1 repeated action.
- **Anchor**: Python command implementation in `src/careerbrew/cli.py` (2026), issue #1678.

`work team feed` now reads stored events, including their project matches and outstanding links.
A pipe gets counts only. A terminal shows the newest rows up to `--top`, with each line redacted.
The totals cover all eligible rows. Selected teams, plugin priority defaults and agent access to business text still go to Python.

#### Review cases for team feed (#1713)

- **Hypothesis**: Match a project ticket in the original title before case folding.
- **Measurement**: Compare with Python on hosted native-cli using a ticket prefix in a project match and a mixed-case title.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1713 and the Python CLI in this checkout (2026).

Ticket patterns use the original title to find uppercase ticket keys.
Channel comparisons still use the lowercase title.

#### Review cases for configured ticket prefixes (#1713)

- **Hypothesis**: Treat a standard as a ticket only when the configured project patterns name its prefix.
- **Measurement**: Compare with Python on hosted native-cli using ISO-42 with and without a configured prefix.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1713 and the Python CLI in this checkout (2026).

Team feed uses all configured project patterns to recognize ticket prefixes. A standard such as ISO-42 counts as a ticket when a project names ISO-*.

### Native work feed retriage with stored records (#1677)

- **Hypothesis**: Rust can apply rules to stored events and preserve manual decisions without a second run in Python.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=native-cli` with stored originals, a changed rule and a user-marked event. Compare output, exit code, stored files and event rows with the Python command.
- **Success**: At least 1 populated home served natively with 0 parity differences and 0 writes on refusal.
- **Pivot**: At 1 mismatch narrow the input before any write. Stop at 1 repeated action.
- **Anchor**: Python command implementation in `src/careerbrew/work/feed.py` (2026), issue #1677.

`work feed retriage` checks both event files, the rules and the roster before acquiring the feed lock.
It reclassifies only rows with retained originals. It keeps owner marks, reviews and research on links still present.
Rows with no origin use `user`, as in Python. A roster can include plugin members. A broken roster or other unsupported input still hands over before locking.

#### Review cases for retriage (#1711)

- **Hypothesis**: Keep repeated wildcards equivalent to one star and exclude meeting notes from launch signals.
- **Measurement**: Compare with Python on hosted native-cli using an alerts channel with two stars and a meeting note about a launch.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1711 and the Python CLI in this checkout (2026).

Repeated stars in a channel rule match as one wildcard.
Meeting notes cannot become a launch or a check-in.

#### Review cases for open brackets (#1711)

- **Hypothesis**: Apply a personal rule with a literal unmatched opening bracket.
- **Measurement**: Compare with Python on hosted native-cli using a title starting with an external tag and a trailing wildcard in the pattern.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1711 and the Python CLI in this checkout (2026).

A personal feed rule can start with an unmatched opening bracket. It matches the literal bracket and keeps later wildcards active.

### Native work feed pull with stored records (#1672)

- **Hypothesis**: Rust can read a configured connector into a populated feed once and preserve earlier events without a second run in Python.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=native-cli` with a recorded connector response, an existing event and a denied connector. Compare output, exit code, stored files and event rows with the Python command.
- **Success**: At least 1 populated home served natively with 0 parity differences and 0 writes on refusal.
- **Pivot**: At 1 mismatch narrow the input before any write. Stop at 1 repeated action.
- **Anchor**: Python command implementation in `src/careerbrew/work/feed.py` (2026), issue #1672.

A single Slack or PagerDuty connector with an environment reference and the default API can ingest into an existing feed.
The CLI checks the stored rows, policy, batch and team inputs before starting the pull.
It uses the live source declaration, tracks promises from new rows and runs project memory sync.
Plugin evidence or team files, team ranking defaults, multiple feed connectors, a custom API, other secret backends and Outlook still go to Python.
Once a pull starts, an error ends that attempt without another pull.

#### Review cases for feed pull (#1683)

- **Hypothesis**: Preserve whole numbers in stored originals, use the two default searches for an empty query list, show the token hint and match the saved cycle identity.
- **Measurement**: Compare with Python on hosted native-cli using the page and chat fixtures, a revoked token, a large integer and the existing cycle comparison.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1683 and the Python CLI in this checkout (2026).

The live cycle identity uses the same comma and colon separators as Python.
Stored originals retain large integers. Empty search lists use the default searches.
A rejected token reports the connector code and the user token hint.

#### Review cases for proxy and local dates (#1683)

- **Hypothesis**: Hand proxied requests to Python before any write and resolve today on the local date of the message.
- **Measurement**: Compare with Python on hosted native-cli using a synthetic HTTPS proxy and a Toronto promise made at 02:00 UTC.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1683 and the Python CLI in this checkout (2026).

Feed pull checks the proxy for the connector host before ingest. A promise due today uses the date of the message in the configured time zone.

### Native work feed add with stored records (#1675)

- **Hypothesis**: Rust can ingest valid events alongside stored events and keep their originals without a second run in Python.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=native-cli` with a new event, an update and a rejected input. Compare output, exit code, stored files and event rows with the Python command.
- **Success**: At least 1 populated home served natively with 0 parity differences and 0 writes on refusal.
- **Pivot**: At 1 mismatch narrow the input before any write. Stop at 1 repeated action.
- **Anchor**: Python command implementation in `src/careerbrew/work/feed.py` (2026), issue #1675.

`work feed add FILE` checks all JSON lines before storing a batch, including a plugin's namespaced events.
Ingest uses the same stored-event reader, promise tracking and memory sync as a pull.
A malformed later line hands over before the first row is written.
Python still handles stdin, raw tool replies, unsupported field types and plugin-provided rosters.

#### Review cases for feed import (#1714)

- **Hypothesis**: Keep a whole number above 64 bits and fall back from a null project title to its name on a repeat import.
- **Measurement**: Compare with Python on hosted native-cli using a repeated import with a null title and a nested large integer.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1714 and the Python CLI in this checkout (2026).

Import keeps large integer fields in the original JSON. A missing, empty or null project title falls back to the project name.

#### Review cases for imported meeting notes (#1714)

- **Hypothesis**: Keep the signal empty for meeting notes that say a pilot is live.
- **Measurement**: Compare with Python on hosted native-cli using a plugin import with the owner as author.
- **Success**: 0 output, file or event differences on supported inputs and 0 writes before hand-over.
- **Pivot**: On 1 difference, narrow the supported input before any write.
- **Anchor**: Review of PR 1714 and the Python CLI in this checkout (2026).

Imported meeting notes keep an empty signal even when the author writes that a pilot is live.

## Day inbox with linked and grouped tasks (#1750)

`day inbox` prints the native inbox view as Python prints it (#1750).
Groups, links and agent tasks are served, piped and on a terminal with no plugin.
`--group <id>` shows one group.
Not ported yet: a printed text of more than one line on a terminal, a team ranking file, and a task link with a port, a user name or brackets in its host.

`day inbox` with more than 100 open items is native since #1835: it lists 100 groups and 100 other items, as Python does, and one line counts the rest.

`day inbox` in normal use is native since #1835: results of today, a home Jira source, three dismissed feed asks from one place, proposed project sources and muted questions.
It hands a home to Python when a saved value has another type, and when a Jira summary is null.
A done assigned ticket leaves the list, and its key is matched as it is, so a project such as `SHA` is not read as a standard (#2181).
The inbox reads and checks its files before the Jira request.
A feed event with a stored agent review is native too (#2154).
The reasons are the `day.inbox` rows of `config/handover-ledger.csv`.

## The order of `work/projects.yaml` (#2006)

A native writer keeps the order of the saved file, as Python does.
New projects and new keys go to the end, and the text is PyYAML's.
A writer that starts from JSON records must use `careerbrew_projects::projects::file_value`.
The order matters: `day inbox` asks its memory questions in file order.

## The work feed with stored events (#1730)

`work feed show` stays with Python when a plugin or the saved team sets the ask hours, the work hours or the ranked projects and `settings.yaml` does not.
It also stays with Python when the time zone cannot be read.

`work feed show` and `work feed links` now run natively when events are stored.
`open_asks` now follows the agent review of an event, as Python does.
The live feed and notifications share it.

Not ported yet: a plugin terminal, a terminal that is not UTF-8, and a stored row with another shape, because the plugin policy and those readings are not ported.

- **Hypothesis**: the two commands need no Python on a normal day.
- **Measurement**: `cargo test --locked -p careerbrew-cli --test step_feed_read` on hosted CI.
- **Success**: 0 differences from Python in 7 forms, piped and on a terminal.
- **Pivot**: if 1 or more form still differs after 2 fix rounds, that form stays not ported yet, with the reason named.
- **Anchor**: census `config/python-need.csv`.

## Setup and receipt recovery (#1834)

- **Hypothesis**: A used home can keep its existing machine settings and report receipt and pairing failures without retrying a write in Python.
- **Measurement**: Run `gh workflow run ci.yml --ref <branch> -f part=native-cli` and compare synthetic used-home output, status and files.
- **Success**: 0 output or file differences on supported inputs and 0 changes to saved data on a recovery refusal.
- **Pivot**: At 1 changed effect, keep the affected input class open.
- **Anchor**: Setup and storage handover inventory (2026), issue #1834.

Personal role updates keep existing machine fields and accept labels that need YAML quoting.
If initialization hits a storage error, `init` stops and tells the user to check the data folder and key.
A retry skips the files that already exist.
Receipt commands report validation errors or name the receipt file and the key to check.
They check the receipt and lock before starting a write, and a read cannot create a key.
Both pairing commands save a complete mode-0600 key before replacing the old file.
A blocked pairing destination stops before a write and before reading a key from a pipe.
Pair join follows an existing key link only when the resolved file is outside the data root.
Unusable receipt encryption reports the Python recovery message and records the same error class.
The missing-key recovery names the configured key path and leaves the ciphertext in place.

## Backup and sync on configured homes (#1834)

- **Hypothesis**: Local corporate backups and settings transfers can run natively with the same effects as Python.
- **Measurement**: Run `gh workflow run ci.yml --ref refactor/1834-native-transfers -f part=native-cli` and compare synthetic archives, settings, output and exit codes.
- **Success**: 0 differences on supported fixtures, 0 writes into prohibited destinations and 0 settings outside the sync allowlist transferred.
- **Pivot**: At 1 difference or prohibited write, keep the corresponding input class open.
- **Anchor**: Setup and storage handover inventory (2026), issue #1834.

Corporate backup creation checks cloud locations before applying the plugin's target list.
Corporate restore verifies the archive, checks each member against the job-hunt policy and marks a fresh local destination before writing records.
A bad archive or a blocked destination stops with recovery instructions.
Personal sync export keeps the saved ladder and target values, including JSON-compatible values an importer would ignore.
Corporate import reads the base, plugin and user ladders through the shared ladder reader and keeps unrelated settings.
The import rejects corporate exports and payloads that carry personal data.
Corporate import retains finite decimal settings, and sync reads pairing keys stored in standard or URL-safe Base64.
Sync export can update a file through a link when the target is outside the data folder.
A missing backup restore input reports the original file path and the file-not-found error class.

## Team settings and terminal secrets (#1834)

- **Hypothesis**: Team time zones, structured settings and an interactive secret prompt can run through the native CLI with the same attention and privacy controls.
- **Measurement**: Run `gh workflow run ci.yml --ref refactor/1834-native-settings -f part=native-cli` on synthetic team files and a fake Keychain process attached to a test terminal.
- **Success**: 0 differences in supported settings and 0 occurrences of the synthetic secret in command arguments or command output.
- **Pivot**: At 1 changed settings effect or 1 exposed secret, keep the affected input class open.
- **Anchor**: Setup and storage handover inventory (2026), issue #1834.

Team defaults and direct settings writes use the native IANA time zone validator.
The settings table shows nested values and uses UTF-8 for international text when the caller supports it.
The terminal secret prompt reads from the controlling terminal with echo off.
It sends the value to the Keychain tool through stdin without including the value in arguments or output.


### Used day views (#1831)

Saved day-log links decode before date validation. Calendar dates and ISO week
dates select the same canonical filename as Python while preserving the input
label in the response. The CLI's `web_daylog_links` fixture compares these
responses with Python, including missing logs and invalid week days.
Overview validates installed manifests and returns the
lock's name, version and base plugin fields. Inbox uses the same plugin source
inventory as the work feed and resolves inherited project ranks.

The day-log rebuild accepts expired inbox suggestions and skips them when
collecting open questions. The web reopen action uses the shared locked inbox
decision, writes the keep flag, clears expiry fields and rebuilds the log.
Before saving a reopen, Rust builds the complete inbox view and its day-log
questions from the changed rows while the inbox lock is held. A view that
needs Python hands over before any record changes.
The `web.python_handoff` event tracks requests that still use Python.


### Dashboard writes after a wait or failure (#1831)

Inbox decisions read the rebuild inputs and confirm the current suggestions
under the inbox lock. A request that waited for another writer checks the
saved state it will act on. If the native day-log child cannot finish after a
write, the web server stops with an error. A clean refusal can still hand off.
An unreadable or malformed PM delivery record returns HTTP 503 before the
server attempts to send. The page asks for a second send only when the server
reports a duplicate with HTTP 409.

Configured source health uses the shared Rust reader for validated receipts.
Notifications resolve titles and actions against current feed and inbox
records. Agent activity reads the published event fields and leaves out
extra record metadata. The native promise and notice controls decode the
target id and verify the current record under its write lock.

Focus and Work read promotion defaults from the selected team. Personal
settings still set the final ladder and level. Work uses the same resolved
project priority when it orders its tree and ranks tasks.

The Interviews list and detail read company loops from supported installed
plugin knowledge files. They join the loop to saved prep scores and
source-change warnings.

Today, Week and Focus can read a configured Microsoft Graph calendar with
a stored static token. The Rust transport checks the permitted host and
keeps the token on that origin. Device sign-in, custom Graph hosts, plugin
Outlook sources and proxy routes still use the existing handover.

The notice buttons can accept or dismiss a supported inbox suggestion.
They check its status under the inbox lock. If it was already decided,
the notice is resolved and the inbox stays the same.

Job selection stages the updated choices and strategy snapshot together.
If the snapshot path is blocked, the response names the strategy record
to check and the saved choices stay intact.

The web planner and daily log use the saved project ranking when scoring
open tasks. Consecutive wildcards match as a single wildcard, as in Python.
The native planner hands over a pattern it cannot read before an inbox
decision saves a plan. The inbox fixture compares the full response, saved
files, and events for ranked projects and for an empty project map.

The web day log takes its five oldest housekeeping entries from the same
stale source reader as Focus.

Native PM delivery dates Tomorrow promises using the selected team's work
days when personal settings do not supply them.

## Native plugin release sources (#1834)

- **Hypothesis**: Native plugin installation, refresh and update can verify SSH-signed releases without changing plugin metadata or relaxing signature and pin checks.
- **Measurement**: Run `gh workflow run ci.yml --ref refactor/1834-native-plugin-sources -f part=native-cli` on synthetic local Git repositories and release tags.
- **Success**: 0 plugin file or metadata differences for supported releases and 0 changes to the installed plugin on a verification failure.
- **Pivot**: At 1 mismatch or unverified install, keep the affected input class open.
- **Anchor**: Setup and storage handover inventory (2026), issue #1834.

The Git installer checks an SSH-signed annotated tag against the trusted signer before selecting its commit.
The installer uses the shared plugin lock path when it locks the data directory.
Git fetches use a private directory under the data root. A failed staging copy leaves the next install free to retry.
Plugins that deploy commands still use the Python installer.
Signed refresh hands over before checkout if the verifier search path is relative or Git overrides its tool directory.
Unsigned remote sources outside the supported local Git transport use the Python installer.
An unreadable sealed plugin lock leaves removal, refresh, update and team selection with Python. Team selection checks the sealed inputs before it takes the settings lock.
Refresh checks the stored tag object ID again. A moved tag fails before the installed copy changes.
A fresh Git-backed install and reinstallation of one compatible plugin reuse the local installer and keep the original installation timestamp.

## Native data visibility and storage recovery (#1834)

- **Hypothesis**: Native data reads honor installed business visibility rules and storage failures stop before rewriting saved data.
- **Measurement**: Run `gh workflow run ci.yml --ref refactor/1834-native-data-policy -f part=native-cli` on separate granted and denied synthetic homes.
- **Success**: 0 business values in denied output and 0 changes to saved records from storage refusals.
- **Pivot**: At 1 leaked value, changed record or unexpected dispatch, keep the affected row open.
- **Anchor**: Setup and storage handover inventory (2026), issue #1834.

`data show --keys` uses the same restricted key outline as the component reader.
A piped request can print business text only when the installed policy grants it, and a denied request can still print a restricted outline.
Bulk encryption checks old records before changing the mode marker.
Receipt, profile, plugin and evidence recovery keep damaged files available for repair.
An unreadable profile returns the existing recovery message before creating an update lock.
The synthetic fixture compares the recovery output, stored bytes and failure events with Python when the hosted gate sets up Python.
Encryption creates the configured private key when no encrypted records exist. Decryption preserves a sealed replay when its key is missing.
The missing-key fixture compares the decryption message with Python and checks that both commands leave the records and mode marker intact.
The terminal data reader applies the installed plugin's redaction terms.
When more than one plugin is installed, new-user setup uses the first plugin in the same order as Python.
New-user setup checks readiness inputs before it writes and stops locally if a later write fails.
Bulk encryption skips symlinks. Damaged installed files can still go through the Python plugin removal path.

**Active local Indie checkouts (#1831).** The native Indie board reads Git history, task backend settings, TASKS.md, the goal, the license, workflow folders, and Cargo from a checked-out repository. It stages the same six-hour cache record as Python and writes it after building the board and goal. The same cache also holds GitHub facts from `gh`, including CI status, language share, and open task issues. The board reads saved metric samples from a fresh cache. A cold command runs in the checkout without a shell wrapper and stores the last decimal it prints together with its cache entry. The Stripe reader adds active subscription items using monthly prices through the shared host policy. The red pull request picker checks ownership, repository, and the latest check state through the configured GitHub source. Both readers send their request through an HTTP proxy, and stop with a clear message when the proxy settings cannot be used (#1838). The red pull request read looks only at the proxy for api.github.com over https: NO_PROXY applies, and ALL_PROXY alone is read directly, as urllib does. The populated feed and active checkout with a saved income goal have separate Python comparisons. The ledger records the special proxy state for the live Stripe and GitHub readers.

**Indie saved inputs (#1894).** The board adds MRR, users, revenue and hours with the same compensated sum as Python, so a half cent rounds the same way. It reads every deadline form of `date.fromisoformat`, ISO weeks included. It keeps a saved checkout under a relative `indie_roots` folder, resolved against the working folder as in Python. A bet with an empty path still goes to Python. `web_indie_saved_inputs.json` holds Python's answer for each of the three cases.

**Job selection with saved staff or team settings (#1831).** The native strategy reads the effective target level and the saved tutor gap items before rebuilding a selection. Accented company names use the same company key as interview history. The native CLI and web server lock the selection directory before they read and update it, so two native decisions can preserve each other’s selections.

**Day log with static Outlook credentials (#1831).** A standalone day-log request reads the same supported Graph calendars as Week before it writes the log or shown PM draft. Inbox decisions keep their first calendar snapshot through both log builds, so saving a decision starts no second live read. The standalone log also has a comparison with a saved team ladder. Today, Week, Focus and the standalone log also share the device credential reader. A refresh clears the reconnect flag after success. An expired sign-in shows the same reconnect note as Python. Requests defer before refresh when the configured proxy applies. Focus reads a replacement ladder installed through a plugin, as checked with a changed competency name.

**Standup across daylight saving (#1831).** A window can span an offset change. Standup compares a local evidence or proof time on the wall clock and an offset-bearing time by instant. Its proof freshness cutoff moves on the wall clock.

**Inbox requests waiting on the decision lock (#1831).** The group dismissal comparison covers a confirmed member dismissed while waiting and checks the response, files, and events against Python. The single-decision checks also verify that replacing the target under the lock returns 409 before any write.

A memory question for a regular project can use a file path in the native Inbox. The handler checks the updated project and Inbox before saving.

Closing a saved task can read a numeric text estimate and migrate a legacy link. The request compares the selected task under the write lock and returns 409 if it changed while waiting.

A saved Standup time with no offset uses the calendar zone. Commitments format a typed due date as the same date string as Python, then use that string for the due-day sort and overdue flag.

The interview guide resolves a saved id directly and reports sorted ids when several companies share the requested name. Career-ops history inputs outside the native reader remain in the saved Jobs and source history row.

The Work and Standup comparisons cover installed ladders, project rank and source policies, typed Commitment dates, and a clock-change window. Damaged ranking, quiet and evidence fields have their own refusal entries.

The task and approval comparisons preserve existing records when adding a task or deciding a pending receipt. A repeated approval is refused before a write and keeps the first answer.

Week, Today and Right now use the offset before the clock change for a skipped or repeated local hour. A fixed-offset clock pin that changes elapsed work time still hands over.

When Today already decided a suggestion, Notifications compares the saved resolution and refusal with Python. Notifications for goal and feed changes stay open in the ledger.

An Inbox plugin suggestion without a task can be acknowledged natively. The acknowledgement keeps the task list and rebuilds the same day log.

An analyzed feed task accepted from Notifications checks the current ask under the feed lock before adding the task. The refusal for changed analysis keeps the task and notification files intact.

The web day log can rebuild in a home with saved Indie records, job selections, job strategy, approval receipts and cache entries. The comparison checks that it leaves those records alone. The ledger lists a required Outlook proxy as a special machine state. A device refresh keeps the same reconnect receipt bytes when the saved value and format already match. That keeps the next planner response on the same cache key. Inbox decisions that change more records remain on the Inbox decision row.

A single Inbox decision can add or close a task and rebuild the day log. Rust checks the next Inbox and planner views from the staged task rows under the same lock before it saves. The comparison covers ordinary task, plugin and analyzed feed suggestions. Group accepts check the final view before saving the first member. A completed-task suggestion refuses when its target has a different title under the task lock.

Jobs Search can use the native command registry and parser to check saved study measurements. It sends the words to a parse-only helper and reports invalid help flags or malformed quoting without running the command. Saved commands can abbreviate a long option when its prefix is unique. The helper also checks root flags, option separators, numeric values, and arguments passed through to an ops script.

Career-ops application history accepts UTF-8 names and notes with Windows line endings. The fixture compares a tracked application that moved through Spanish status names. Strategy still hands over before saving when a tracker or status ledger contains unexpected control characters.

Accepting a feed rule in Today or Notifications stages the recalculated feed under its lock. The new rule keeps the owner’s existing comments and takes priority. Rust builds the next view from the staged feed before saving it.

Accepting a learning goal in Today or Notifications uses the same queue edit as the Goals page. Rust prepares the new queue and daily plan before it saves. Today also checks the day log with the staged study blocks.

Today can preview attached sources for a dated prep project or a promise. The planner checks prep gates and the PM draft uses the staged project record. The grouped acceptance test compares all resulting sources, the rebuilt log, and the event order.

The interview goal planner uses the same sourced and default practice rounds as the interview guide. The Inbox and Notifications comparisons include a named company whose interview plan uses default rounds.

Goal acceptance uses the web planner when an exported calendar or a prep project affects the schedule. The comparisons include both sources in the same home. The Outlook comparison covers a goal decision and its saved plan.

Jobs matches the saved URL after normalizing host case and one trailing dot, and keeps an explicit port distinct from the default. Career-ops reports can use UTF-8 names and Windows line endings.

A new profession search applies the shared privacy rules to the source, target and supplied meaning words before it can start the public reader. The refusal leaves the search words and the sensitive match inside Careerbrew. Rust checks the query before saving submitted preferences. The Python comparison uses its own home because Python saves those preferences before its refusal.

The native profession reader builds reports from O*NET, exchange rates, job postings and Hacker News replies. It classifies location and eligibility, reads pay, education and tool facts, and draws the same seeded samples as Python. The existing career-ops posting tool runs with an empty home and receives only public search fields. The native route keeps each public cache and reuses it on the next request. The comparison checks the response, samples and saved report for an empty result and for postings and replies with pay and qualification details.

The Jobs strategy ignores liveness rows without a supported timestamp or verdict. The newest valid verdict still controls the posting.

## Feed and connector input audit (#1833)

The train X baseline leaves 17 port rows on #1833. This table names the input
boundaries to cover or keep open. A supported input must have a Python
comparison before its ledger row can close. A missing plugin tree remains
a handover while an interrupted install could leave records incomplete.

| Area | Inputs to check |
| --- | --- |
| Connector setup and collection | Proxy-aware verification and collection, interactive Outlook device sign-in, and connector kinds without a native reader. |
| Mail and review | IMAP and mixed mailboxes, Outlook sources declared by a plugin, configured proxies, and terminal review output. |
| Notification queue | Accepting or dismissing an inbox suggestion, settings inherited from a plugin, and unreadable or unusual queue records. |
| Plugin scaffolding | Interactive setup, prior plugins with resources that can conflict, and an interrupted installation. |
| Feed import and analysis | Standard input, home-relative paths, ordinary tool replies, and malformed input or unavailable records. |
| Feed views and roster | Research files and standard input, plugin policy grants, configured plugin rosters, and malformed saved rows. |
| Coverage and live cycles | Explicit source requirements, plugin sources, setup files, and cycles with a saved standup. |
| Promotion and inbox | Installed ladders, saved team priorities, plugin proof and evidence files, and inputs whose model route is unavailable natively. |

The routine cases in this package include home-relative feed inputs and live
source files, explicit first-cycle requirements, dismissal of a goal proposal
from the notification queue, and invalid Unicode promotion levels.

The draft ledger has 14 ports. The broader configured live cycle,
promotion and inbox, plugin roster actions, and team priority and source rows
stay open until their inputs have Python comparisons. The rows for an interrupted plugin install and
a notification action that risks losing work stay open. The other ports name
standard input, proxy settings, missing source adapters, initial Outlook
device sign-in, installed plugin resource overrides, interactive scaffolding,
notification settings and actions, and live acquisition or standup publishing.
The refusal notes cover damaged notification and feed records and paths to
another user's home. Research checks saved records before creating its lock.
If the feed changes under the lock or the save fails, Rust reports the error
without replaying the operation in Python.

Plugin creation reloads the installed registrations after Git initializes the
scaffold. A plugin registered while Git runs keeps its entry. Research waits
on the feed lock when the first import is still saving its events. Live
cycles keep the fractional time in the saved cycle and its state, and review
asks continue to the next CODEOWNERS location if the first file is empty.

The native team feed reads inherited project priorities before it reports an
empty feed. The plugin source fixture also compares a first feed cycle that
needs a required source from the plugin, including the missing-coverage output
and saved receipts.

Draft #1909 records two hosted comparisons that passed in #1901
(run 51429722801). The configured live cycle preserves the file-backed
coverage receipt and fractional time. Team removal changes the local roster
when an installed plugin also supplies members. The narrower rows for
remaining live acquisition and populated plugin feed states stay open.
The next draft has 12 open #1833 rows.

A configured live cycle can run with a validated installed roster and a
saved standup. Intake uses the merged roster. The team list shows the local
roster and can read a plaintext home without an encryption key. An authorized terminal shows pull hints on live start and available
follow-up details during a cycle. The native link reader checks each
redirect and connects only to the public addresses it validated. Live link
opening through a proxy hands over before the cycle writes. Native
publication rebuilds the standup page under the cycle lock for adapter and
direct feed cycles when rows match newly stored events, the report is stale,
or standup is near in its configured time zone. An unreadable standup file also hands over
before the cycle writes.

Team edits load the current roster under its lock, then retriage with the
feed lock. With an installed business-read grant, team add shows the name
after saving the local roster. Inbox refresh likewise merges against the decisions it reads
under the inbox lock. If a later operation fails, Rust reports the error
without retrying the writes in Python.

The inbox accepts installed proof files and inherited priorities. It reads
assignments from the first installed Jira source when plugin policy permits.
An assignment already named in an open task does not create a proposal.
Feed pull reads distinct configured connector kinds in parallel. It stores
their results in configuration order, including plugin sources with an
existing Outlook sign-in. Mail scan reads plugin Outlook through the Graph metadata reader
and keeps job-hunt writes disabled on corporate homes.

Notification status, checks, and lists use installed team defaults when no
user setting takes precedence. An agent can show notification titles only
when the installed policy grants business access. Complex inbox actions
still use the pre-write handover.

Connectors can use an HTTP tunnel proxy for HTTPS requests. Outlook uses the
same transport to refresh an existing sign-in and fetch the calendar. When
both proxy variables are set, HTTPS uses `https_proxy` and plain loopback HTTP
uses `http_proxy`. The bypass list applies to both on every request and
redirect. With macOS system settings, its exceptions match address ranges and
wildcard names as Python matches them. An empty proxy variable is no setting. Plain HTTP proxy authentication still hands over. Unsupported
proxy settings still hand over before a connector reads a token or starts a
request. Notification actions that affect multiple records keep the inbox
and task locks and stop locally on a write error. Task edits retain the saved
YAML field order, and an already completed task leaves the suggestion open.

The #1833 ledger has no open port row. Hosted Python comparisons covered
terminal device sign-in, mixed mail and command sources, and live link
opening with standup publication. They also covered all five forms of
standard input and replay on handover. A plugin run sends business
text to a remote model only over HTTPS, with the route and its host granted
in the plugin policy, and without a proxy. Other remote routes stop before
the first write.

The console launcher buffers piped input in memory for the work commands that
accept `-`. Native handlers for feed add, analyze and research, live start,
and review checking use the same validation as their file or inline forms.
When Rust hands over before a write, Python receives the same input bytes.
Review checking reports approval counts under a plugin business grant, even
when the plugin defines sensitive terms. The grant also allows Rust to show
the draft. Nonterminal output redacts matching terms across the whole draft.
Promotion reports use the fixed summary when models are off, including
when a plugin configures a remote route.

Outlook device sign-in streams the browser prompt to the owner's terminal.
It checks the connector and proxy policy before asking for the code. The
refresh token goes to the Keychain, and the connector file keeps its reference.
Mail scan can combine Graph with a read-only IMAP session. It examines the
mailbox and fetches only the selected headers. Command evidence sources run
only for an installed plugin with execution permission. Collection stops
locally if it cannot finish after running a plugin command.

The notification action reads the current inbox item while holding the queue
lock. Project-source proposals use the same locked decision plan as
`day accept`, and read the reference as `work project source` does: a source
added by hand meanwhile stays, and another spelling takes its saved form.
A snooze keeps the wall clock across a zone change. A record that no command
writes stops the action with its next step, before any write. Accepting a generated feed-rule suggestion puts its rule first
and keeps the comments in an existing block-style rules file. Inline lists
are rewritten in the same order as Python. The feed
is retriaged before the inbox and notification record the decision. A stale feed-task suggestion remains open if its analysis changed.
An accepted plugin task uses the same task and inbox locks as other proposed
tasks. A link's display label is computed at read time unless the suggestion
supplied its own label. Feed and promotion commands stop on an incomplete
plugin install before writing, including when its folder exists without
its manifest.

The work parity suite compares proof saves from standard input and indexed
text snapshots with Python. Promise outcomes and stats take the sent-day
lock before the feed lock, including in a new home where neither exists.
A session draft with no saved project reports an unknown project and leaves
the session and draft unchanged.

Project parity covers a repository check and absorb through a configured
GitHub API, source notes in the project's own or inherited memory file,
and removal of a personal feed note from a memory file outside the data
root. Public Sheets imports can use the HTTP CONNECT proxy configured by
`https_proxy` or `HTTPS_PROXY`. The shared transport still checks target
hosts and redirects on each request.

The connector comparisons include Jira, Slack, Google Docs and a GitHub
pull request on a configured host. Sheets imports also accept a CSV path
in a named Unix home. A saved PM receipt with an invalid field keeps the
proposal stale and records the same receipt errors as Python.

The LinkedIn proof pack filters evidence and writes its private HTML and
content-free summary natively. The LinkedIn block can use an explicitly
granted HTTPS model route under the existing business model policy.

The #1914 review comparisons cover evidence-backed project sync,
structured snapshots, empty caches and claimed draft names on a terminal.
Promise acceptance and source addition recheck the selected records under
the project lock. Absorb takes the memory lock before the project lock and
keeps both through the append and source stamp. Project import takes the
project lock before it reads the spreadsheet.
Project sync also handles saved sources without a memory file. It checks
the locks first and leaves the sync state file absent when no memory changed.

## Argument forms (#1835)

A step command no longer hands its arguments to Python.
`args::read` first takes the forms whose meaning is certain.
It reads the rest as CPython 3.12's `argparse` does: ambiguous prefixes, `--`, Python's number syntax, split lists, extra words, and `-h` among other words.
Help from this path is the 80-column page at any terminal width.

One rule is native only.
A number that is below zero, not finite or too large stops with a usage error before any write.
`report list --top` and `jobs interview-gaps --top` still take a negative number.
`indie measure --value` and `indie bet --success` and `--pivot` take one too.
argparse's own errors and the help page come before this refusal.

`crates/cbcli/tests/argparse_parity.rs` compares 200 generated argument lists for every command with Python's parser.
The `actions` command and the routes outside `steps` keep their own readers.

- **Hypothesis**: The native binary can read every argument list of a step command as Python does.
- **Measurement**: `cargo test --locked -p careerbrew-cli --test argparse_parity` on hosted CI.
- **Success**: 0 differences in 57,000 generated lists.
- **Pivot**: 1 accepted value or error text that differs. Keep the ledger row open.
- **Anchor**: https://docs.python.org/3.12/library/argparse.html (2026).

### Project sync note writer parity (#1765)

`work project sync` writes notes from feed events and evidence natively (#1930).
The native writer now reads a work item time as Python's `fromisoformat` does, so a date alone and a time without seconds are no longer dropped.
Two shapes stay not ported yet, before the first write:

- A work item time in a compact or week form, or a printed field that is not text.
- A memory file with `\r` or another line break that only Python splits at.

`work/projects.yaml` and the sync state match Python in their values, not in their order.
The shared Rust reader sorts projects and keys by name, and Python keeps the order of the file.
This is true for every native project write, not only for sync (#2006).

- **Hypothesis**: `work project sync` with stored work items needs no Python on a normal day.
- **Measurement**: `cargo test --locked -p careerbrew-cli --test step_rust24` on hosted CI.
- **Success**: 0 differences from Python in output, memory files, sync state values and event rows, piped and on a terminal.
- **Pivot**: If 1 or more shape still differs after 2 fix rounds, that shape stays not ported yet, with the reason named.
- **Anchor**: census `config/python-need.csv`; [Strangler Fig, Fowler (2024)](https://martinfowler.com/bliki/StranglerFigApplication.html).

## Day end with goal records (#1835)

`day end` stays native while `goals.yaml` or `work/tasks.yaml` holds records in the shape that the app writes.
A goal, task or growth day record that cannot be read stops it before the first write.
With a grow goal, a first end, a repeated end and an end by clock save the day's counts to `growth/days.jsonl`, with the events Python writes.
A repeated end stays native after the first end saved the day's plan file (`day/plan-<date>.json`): it reads none of them.
A first end also stays native after `day plan` saved that file: the day log reads it as Python does.

- Hypothesis: the native day end can save the growth counts as Python does.
- Measurement: `cargo test --locked -p careerbrew-cli --test step_rust16 growth_goal` on hosted CI.
- Success: 0 differences in output, events and files over the 3 ways to end a day.
- Pivot: 1 difference; then the ledger row stays open.
- Anchor: Feathers, "Working Effectively with Legacy Code", 2004 (compare with the old behavior).

## The daily send (#1947)

`main` makes Python's `telemetry.maybe_send()` after any command that reached
its `cli.run` row, with events on or off. `telemetry` commands and `backup`
send nothing, as in Python. A help page, a hand-over and an error Python
catches send nothing. The native watcher cycle (`steps/rust29f_refresh.rs`)
sends too, as `watch._telemetry` does. A saved `telemetry_consent` or
`telemetry` setting no longer hands a quiet watcher turn or a start with a
refresh to Python (`GAP_KEYS` and the planner's `UNREAD`). A handler that writes its `cli.run` row
without `events::emit_command` calls `events::ran()` beside it. Tests:
`a_native_command_makes_the_daily_send` (`ported_inputs.rs`) and
`a_watcher_turn_makes_the_daily_send` (`watch_loop.rs`).

## Company data changes in the start's refresh (#1835)

An update of careerbrew can change the shipped company data.
The next `careerbrew start` or quiet watcher cycle then notes each change itself: the change events, one result row for each change, a new day log and the pop-up.
A changed ladder or plugin set needs a re-plan, and the refresh runs it too, as `changes` does.
It re-assesses the promotion case, writes `out/promo-*.md` and its coverage row, builds the plan and adds one result row for each change.
A changed plugin set is served only when every installed plugin is terms-only; a removed plugin is the tested case.
A later start serves the home with those files while the plan is empty.
A model reply that gives no summary marks the `changes` source failed in `day/cursors.json`, and the start goes on.
As in Python, that cycle adds no result row, counts 0 new items and keeps a saved log.
The page is made before the model call, so a start whose rebuilt goal differs from the stored one hands over.
The suite runs a ladder change, a removed plugin and both together with `CAREERBREW_LLM=off`, and a watcher turn with tasks after a ladder change.
It runs a start and a watcher turn with a model that fails, and a folder at the promotion document, which hands the start over.

The watcher's turn in a home with tasks, goals or results is native on such a day too.
A row the cycle adds rebuilds the inbox and the saved log, as `watch._rebuild` does.
The rebuild reads result rows by their kind, so a pivot row changes no text in it.
The suite runs the turn of both sides in a plaintext and a sealed home, and the turn after it.

`careerbrew changes --fetch` is native too.
It fetches the source pages of the companies in the saved job strategy, as `research.page` does.
A page that differs from the last fetch rebuilds the strategy and marks prep stale.
A page that does not answer is left out, as in Python.
The pages go through the proxy that Python's `urllib` picks; a proxy the Rust client cannot use, such as SOCKS, still runs in Python (#1835).
A plugin home is served too, and keeps the plugin policy's `allowed_hosts`.
It runs in Python only when a page change would rebuild the job strategy from scored reports, because that rebuild reads plugin files.
The check is `-f suites=step_rust25`.
A fetch run reads every input before the first request, so a hand-over never follows a saved page.
A snapshot that cannot be written after the pages ends the run with exit 2.
One difference: the native run reads the stored snapshot before the fetch, Python after it.
Broken state files (a page record, `prep/stale.json`, the events log, a snapshot section, a strategy of another shape) and a re-plan the native planner cannot read go to Python at that point.

- Hypothesis: a start after a company data update needs no Python when it notes the change as Python does.
- Measurement: `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites=step_rust29f_changes`.
- Success: 0 differences from Python in output, files and events over 3 synthetic homes.
- Pivot: 1 difference after 2 fix rounds; then that start stays in Python.
- Anchor: [Strangler Fig, Fowler (2024)](https://martinfowler.com/bliki/StranglerFigApplication.html).

## Terminal start after a telemetry yes (#1835)

A bare start on a terminal handed over to Python after every saved yes, so
each start of a user who said yes needed Python. The binary already runs the
daily send after `start`, so the start now stays native (since #1947 the
send follows every native command; see "The daily send (#1947)"). A yes that
`config set` saved has no time yet: the start stamps one, as
`telemetry.consent()` does, so nothing from before it is sent. Settings, a
role or a telemetry state that cannot be read still hand over. The parity
case is `a_start_on_a_terminal_after_a_yes_is_served` in
`crates/cbcli/tests/ported_inputs.rs`.

## A start over a broken or old state file (#1835)

A start handed these states to Python: an old or unusable `day/web.json`, an unreadable `day/watch.json`, and a watcher lock or log that is a folder.
An old web file needs no step now: with no token stored, the start settles one as `careerbrew open` does, adopts an old per-run token and starts the server.
The other states are rare, so the start stops with one sentence that names the fix and writes nothing: a cut `day/web.json`, `day/web-token.json` or `day/watch.json`, a watcher lock or log that is a folder, and a `day/watch.state.lock` that cannot be written.
When `CAREERBREW_WEB_BIN` names a server that cannot run, the start stops and says so.
With no built web app the start leaves the web step out, says so, names a cut web file if there is one, and does the rest; Python starts its own server there.
A half-made or partly deleted data folder is served as before.

- Hypothesis: a start over these files needs no Python.
- Measurement: `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites="step_rust29f step_rust28j"`.
- Success: exit 2, the fix in the output and 0 writes in each synthetic home that stops; exit 0 in the 2 homes with an old web file (`step_rust28j`).
- Pivot: 1 home where Python is still needed; then that state keeps its handover.
- Anchor: Feathers, "Working Effectively with Legacy Code", 2004.

## A start in a home in daily use (#1835)

A start in a home with planned tasks, goals or results handed over, because the first start of a day rebuilds the log.
The native start now runs the watcher's work turn as its refresh, saves the log as `day log` does, and lists the overdue tasks, open questions and open proposals on the run page, at most 12 next actions.
The page keeps each text as it is stored. Only the JSON summary, which an agent reads, is redacted and cut to 300 characters, as Python's `report` does.
A start with a refresh also serves a long task title and a profile term, when `work/tasks.yaml` is as careerbrew writes it. A hand-edited file still uses Python there.
It serves saved evidence, feed events and feed rules, with the checks of a watcher turn.
A start that turns a paused watcher on ends the pause and refreshes.
A home with projects or promises still uses Python.
A connector file is served only when it lists no connector, and saved notifications only when each item has a text `id` and `key`.
This also holds for a later start of the day. Before, that start said "refreshed" and skipped the configured source.
Two damaged states stop the start with their fix and write nothing: a `day/watch.json` that Python cannot read, and a `day/watch.lock` folder.
Python cannot read a cut file, a non-empty value that is no map, or a `version` that `int()` rejects.
An empty value such as `[]`, `0` or `false` reads as off and is served.
Another odd `version` or `pid`, such as `"2"`, uses Python.
A second web token in `day/web.json` still stops the native start; Python starts there, so that port is open (#1835).

- Hypothesis: the first start of a day in a home with tasks needs no Python.
- Measurement: `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites=step_rust29f_used`.
- Success: the answer, events and files equal Python's in 9 synthetic used homes.
- Pivot: 1 difference that the rebuild cannot reproduce; then that input keeps its handover.
- Anchor: Feathers, "Working Effectively with Legacy Code", 2004.

## Four saved inputs (#1835, #1995)

Four inputs no longer hand over to Python.
`GET /api/jobs/search` reads broken and odd job-switch files, and a week setting that holds text.
`config set` saves `jobs_weakest_first` and `jobs_last_funnel`.
`work live status` shows a saved direct cycle.
Some shapes still go to Python, and each has an open row in `config/handover-ledger.csv`.
They are, next to a direct cycle: saved cycle rows, other time forms and a relative, missing or linked inbox.

`GET /api/jobs/search` answers more job-switch and target files itself.
It reads every date form of `date.fromisoformat` in Python 3.12 and a surrogate pair.
It names these on the page and does not read them: a job-switch file past its limits or with the text `$serde_json`, a second byte-order mark, a week setting with digits outside ASCII and a week or hours integer past 64 bits.
These still hand over: a `target.yaml` that is not valid YAML or has duplicate or non-text keys, a study week that starts after 1 December 9999 and a job-switch file that cannot be read.

- Hypothesis: these 4 inputs need no Python and get the same answers.
- Measurement: `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites="step_rust14 web_config_inputs"`.
- Success: 0 differences from Python in the recorded cases.
- Pivot: 1 difference after 2 fix rounds; then that row stays `port`.
- Anchor: [Strangler Fig, Fowler (2024)](https://martinfowler.com/bliki/StranglerFigApplication.html).

`work promise list` and `day handoff show` read a bare date in a saved promise as text, in memory only (#2109).
An older writer left such dates, and both commands handed them to Python.
Neither command writes the ledger.
A native `teach` read makes no `teach` folder, as in Python (#2152).

### Damaged files and the piped Outlook sign-in (#2116, #2128, #2150)

`settings team` and `config show` name an installed plugin whose manifest or team file turned invalid, with the fix, on stderr (#2128).
A team file that only Python's YAML reader can read, or that neither reads, is still handed over.
`connect outlook` with piped output answers that the one-time code needs your own terminal (#2150).
The damaged inputs of `learn list` and `work feed transcript` are not ported; their ledger rows stay `port`.

### A task with a text `impact`

`work focus` and the other planner commands read a text or null `impact` as Python does: `float(value)`, else 3, and the reason prints the raw value.
These are still handed over:

- an `impact` that is a list, a mapping, a bool, a decimal number (`4.5`) or an integer beyond 64 bits;
- an unquoted `.nan`, `.inf`, `-.inf`, an overflowing float or a timestamp;
- a text `impact` with `_`, a control character (tab, line break) or a numeral that is not ASCII, or with a value of 1e15 or more either way;
- a text `urgency` or `estimate_h`.

### `jobs levels`: where native differs from Python

- A redirect to the same address (301, 302 or 303): Python follows it as a GET; native says `levels.fyi answered HTTP <code>` and follows nothing.
- A network failure other than a name lookup, a refused or reset connection, or a bad certificate: native says `(OSError)`.
- A proxy the native client cannot use: the command is handed to Python before the token is read.
- A company name with vowel signs in a non-Latin script may get a different slug.

## Plugin command rows the native collect refuses (#2162)

A plugin command row whose `title` is not text, or whose `tags` are not a list, rejects the whole command source.
The native collect stores no row of that source, keeps the other sources and counts one source error.
`careerbrew work collect` prints the reason.
Python differs: it stops the whole collect on a title that is not text and on tags that are a number, true, false or null, and it reads tags given as text or a map.

## The first-run telemetry question is native (#1835)

The native start already asked the question. `ported_inputs.rs` compared a "no" and an empty line with Python; a yes and an unclear answer had no test.
`crates/cbcli/tests/step_start_question.rs` now compares the screen, the saved consent and the events for a yes, a no, an empty line and an unclear answer.
A yes is saved before any count is sent, and the test points the send at a closed local port.

- Hypothesis: the question and its four answers need no Python.
- Measurement: `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites=step_start_question`.
- Success: 0 differences from Python over 4 answers in a synthetic fresh home.
- Pivot: 1 difference that 2 fix rounds do not remove; then that answer stays on Python.
- Anchor: Feathers, "Working Effectively with Legacy Code", 2004.

### `CAREERBREW_EXTRA_KNOWLEDGE=0` in the planner (#2167)

Python reads this variable only for the company and source files.
So `start`, `day next`, `day plan` and `day log` serve a home that sets it to `0`, as the browser tests do.
Any other value still goes to Python.
The `seeded` census rows of `start` and the watcher stay: saved files of that home still need Python.

## Four more hand-overs (#2171)

Four normal commands no longer hand over to Python.
`work task --link` saves a value that is not a plain web address as text, with the same warning.
A link with non-ASCII text, a control character (tab, newline) or a bracketed host still goes to Python.
`checkup` on a corporate machine prints the pull-only, cloud-sync and readiness rows.
`work project check --since` reads a URL source with no plugin installed.
A checked tracker, chat, doc or repo source saved as a URL still goes to Python.
`day send` with a task that holds an impact builds the saved day's update, which prints the impact.
An `expected_impact` or `measured_impact` that is not a map of text, lists of text and nulls still goes to Python, before anything is written.
So does `day send` with an impact in a home that sets `CAREERBREW_EXTRA_KNOWLEDGE`, also to `0`.

- Hypothesis: these 4 inputs need no Python and get the same answers and files.
- Measurement: `gh workflow run ci.yml --ref <branch> -f part=native-cli -f suites="step_handover_2171"`.
- Success: 0 differences from Python in the recorded cases.
- Pivot: 1 difference after 2 fix rounds; then that row stays `port`.
- Anchor: Feathers, "Working Effectively with Legacy Code", 2004.
