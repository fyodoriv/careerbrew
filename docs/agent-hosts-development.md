# Agent host development

For people and agents who change careerbrew, or who repair a command or a step.
A running session reads [agent hosts](agent-hosts.md) instead.

## Skill descriptions

Write a request someone would say and its result in the first 100 characters of
each skill description. Put steps and safety rules in the body. Use one
exclusion only when a similar skill could handle the same request.

- **Hypothesis**. Short, distinct descriptions keep the choice visible when a host limits the skill list (#3271).
- **Measurement**. Hosted `cargo test -p careerbrew-xtask --test check_stories skill_description -- --nocapture` reports the count, longest description, total characters and request matches. Each request must appear before “Don't use”. The test ignores exclusions and ranks skills by the number of distinct meaningful words shared with the request. At equal counts, a skill that quotes the entire request wins over one that does not. A remaining tie fails. This checks phrase coverage. Actual skill selection depends on the host.
- **Success**. At most 250 characters each and 10,000 total. All 72 requests must have one winner. Each published skill needs a request with at least two meaningful words. Short triggers such as “practice” are extra cases. Preserve every rule.
- **Pivot**. If more than 4 of 40 requests cannot match within 250 characters, document which need up to 300.
- **Anchor**. On 29 December 2026 the 41 descriptions used 24,185 characters. Some appeared as only two words (#3271).

## Step source lookup

Work steps resolve the owning checkout's declared command files and skill
directories before host mirrors. The lookup keeps exact-file selection and
checks ownership again before reading. A plugin step stays within its declared
plugin source. A Codex legacy `prompts/*.md` file can supply a resource; this does
not make the legacy prompts picker available in the native GUI.
Legacy names such as `/team:review` can read a nested resource under a selected
source directory. They do not publish that nested file as a native entrypoint.
An exact-file declaration admits only that selected file, never its siblings.
Resource names must stay relative to that selection. Empty or absolute names
and `.`/`..` path parts return a source error before any file is read.
Implicit nested resources stay within the selected directory after symlinks are
resolved. Explicitly selected source aliases keep their existing checkout scope.

## Command names shadowed by skills

A host can choose an installed skill over a command with the same name. For
example, a skill named `work` can answer `/work` instead of careerbrew's command.
The deployed-command doctor checks the command file; it does not detect this
collision. From the careerbrew repo root, list direct matches in the user and
project skill folders below without reading their contents:

```sh
for command in commands/*.md; do
  name=${command##*/}; name=${name%.md}
  for root in "$HOME/.agents/skills" "$HOME/.claude/skills" "$HOME/.codex/skills" \
              .agents/skills .claude/skills .codex/skills; do
    if [ -f "$root/$name/SKILL.md" ]; then printf '%s: %s\n' "$name" "$root/$name"; fi
  done
done
```

This check does not cover nested, plugin-provided, or aliased skills. Check those
and the project skill folders of the directory where you invoke the command if
it differs from this repo. Rename the conflicting skill in its source,
sync it through its owner, and start a new session. Then invoke `/work` again and
check that careerbrew's work-day runner starts.

## Source deployment

Repository commands come from `Agentfile.yaml`. Installed private plugins provide
canonical selected command files, declared by Careerbrew's private `agentbrew/Agentfile.yaml`
under its data root. A normal `agentbrew sync --only commands` runs with that private
folder as cwd: its source ownership prunes only removed file declarations belonging to
that fragment and preserves other owners. Agentbrew alone performs host transforms
and emits native command-skill wrappers. Never register generated agent mirrors.
No private plugin content belongs in the public repo or a global public catalog.

During `careerbrew day start --update-only`, the `agentbrew sync` child runs
without `VIRTUAL_ENV` or that environment's `bin` directory on `PATH`.
Careerbrew looks up the executable first and launches it by absolute path, including when it lives in that `bin` directory.
This lets Agentbrew check its macOS LaunchAgent when Careerbrew starts under `uv run`.

Legacy plugin-owned Claude copies migrate only if the prior canonical source is
available and byte-identical. The encrypted private command archive is read back
and verified before leaf removal. Owner edits/untracked copies remain unchanged and
stop migration for attention. The private archive receipt records a restore path;
restore through the source workflow, never overwrite an edited target.

The deployed-command doctor checks native source-reference bytes, explicit-only
invocation policy and wrapper safeguards, as well as transformed legacy prompts.
An edited target is reported for source adoption; it is not force-overwritten.
Work steps resolve repository, shared `.agents`, native `.codex`, then `.claude`
sources in that order for non-plugin steps. A plugin-owned step resolves only the
declared plugin's canonical resource. A missing resource returns `source_error`;
mark that step failed and repair its source, without using another owner's copy.
Private plugin skills remain work-step resources, not globally published `$skill`
catalogue entries. Published repository skills use `careerbrew-*` names and
`skillDirectories` for direct discovery on both primary hosts.

### Update before work

After editing `commands/work.md`, replace its stamp with the first 16 hex digits of the file's SHA-256 with the stamp replaced by literal `STAMP`. Update the matching constant in the `work_update` test.

The update lock covers the comparison, including a cached start. Independent Git checkouts refresh together.
These include local plugins, configured sources and installed agentbrew and dotfiles checkouts under the tooling folder.
Tooling stays on its branch. It can advance on the default branch named by origin/HEAD (main if absent) when it tracks that branch on origin.
A tracked edit prevents a tooling update. Git protects untracked files that an update would overwrite.
A tracked edit in careerbrew can stay through a safe fast-forward. A refused source checkout skips repairs.
If a tooling checkout stays on its last version, `kept_details` gives the reason and next step. Repairs and agent sync still run. A failed success stamp warns and leaves the update eligible for retry.
Invalid checkout settings stop the stamped start with a native explanation. If validation rejects the checkout list before the update starts, the JSON includes the repair command and zero elapsed seconds.

The program, dependencies, launcher and web repairs run together.
The launcher keeps using the installed program while its replacement builds.
If compilation stops or the source changes, the previous program and build key stay together.
The next update retries the build. If the installed program cannot start either,
fix the reported problem and run `scripts/build-native.sh` from the checkout root.
Plugin refresh waits for the native program and its environment. Agent sync follows plugin deployment.
The JSON keeps the redacted checkout and repair details, names failed parts in `kept` and gives a next step.

Each chat compares the installed parts with its first snapshot, taken before its first update.
Two existing chats can each need a prompt for the same change.
The [private record](privacy.md#where-data-lives) supplies `update_seconds` to `careerbrew work measure --step 8 --json`.

Before a pull, each installation saves its working program, digest and commit in `target/work-version`.
A failed build leaves that version available. A refresh that changes nothing keeps the earlier copy.
Plain day start also saves the program before advancing the source. Untracked files block switching but allow capture.
The hold check runs before the update cache and refresh. Cached starts still list kept tools and their reasons.
Compare each kept tool by commit and report its saved refusal reason separately.
The saved switch direction lets the next start finish an interrupted checkout or program install and repeat an interrupted agent sync.
If a go-back sync fails, the program restores `main` and the prior program and clears the switch before syncing again.
If that sync also fails, run `agentbrew sync` before asking to go back again. The next ordinary start updates normally.
A missing program can be rebuilt from its saved commit. Release checks out `main` and runs the usual update without reading a saved program.
A damaged JSON document moves to `state.json.bad-*` once edits and commits are safe. The start names the file and resumes updates.
If the cache is gone and the checkout is detached, say “take the next version” to return to `main`.

#### Consecutive updates on restart (#3166)

- **Hypothesis** — A fresh chat that loads the last prompted versions can reread new commands and skills if its own refresh changes them again. The current check treats each new version as a first warning.
- **Measurement** — Run `cargo test -p careerbrew-cli --test replay_08 step_rust28b::work_update::` on hosted CI. Count stops across two successive updates and check the next start in the same chat.
- **Success** — Exactly 1 stop for 2 consecutive instruction updates, 0 repeat stops on an unchanged retry and 0 missed first warnings or runtime changes.
- **Pivot** — If any count differs, keep the restart check and narrow the conditions for rereading instructions.
- **Anchor** — [Update before work](agent-hosts.md#update-before-work) requires one warning and records a repeated stale start as a fault.

The owner extended the goal to every background update before the first hosted result. This replaces the one-stop target above.

- **Hypothesis** — Rereading commands and skills in the current chat avoids even the first interruption. Comparing only runtime parts on consent keeps a later instruction change from invalidating the decision.
- **Measurement** — Run the same hosted suite for the first start, two consecutive updates, an already open chat, consent, and concurrent runtime changes.
- **Success** — 0 stops for readable instruction changes, 0 skipped runtime warnings and 0 approvals transferred to another runtime version.
- **Pivot** — On 1 missed runtime change, stop the rollout and separate runtime approval from the instruction check.
- **Anchor** — [US-124](user-stories.md#update-before-work-3166-part-of-us-124) covers updates during startup and version-specific consent.

#### One version back on the work machine

Say `/work go back` or run `careerbrew day start --go-back` in a clean installation.
The saved program, commands and skills return together. The company plugin and shared tools stay put.
Start a fresh `/work`. Even `--force` keeps the version it names.
Say `/work take the next version` or run `careerbrew day start --take-next-version` to resume updates.
Check `careerbrew work measure --step 8 --json` for `revert_tested` equal to 1 after that trial.

### Native deployment diagnostics (#303)

Run `cargo run -p careerbrew-xtask --bin deployment-doctor -- command STATE MANIFEST SOURCE` with the state YAML, deployment manifest JSON and one source command. It checks copies and native prompt and skill wrappers without changing the files. For a full deployment check, use `check STATE MANIFEST REPO` after `--`. Rust selects the registered checkout by its shared Git directory, checks branch drift against the local origin/main ref and compares declared skill resources.

Use `runtime STATE` after `--` to check configured CLI status. A known sign-in prompt is a warning because a desktop host can use its own login. A missing required CLI or an unknown response still fails. Each status probe has a two-second deadline. It reports only the status category and the fix. It skips authentication checks for optional or opted-out clients.

- **Hypothesis**: A Rust doctor can identify command drift and classify local CLI status without leaking account output or modifying deployed files. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test deployment_doctor` on synthetic homes, manifests and agent commands covering edited, missing and stale copies, prompt transforms, explicit invocation, opt-out, login failures and unknown responses.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/check-deployed-commands.py`, `src/careerbrew/agent_workflows.py` and `tests/unit/test_deployed_commands.py`. The cutover below replaces the first and third files.
Resource measurements wait for the hosted migration batch.

### Deployment doctor cutover (#303)

- **Hypothesis**: Rust can report the same deployment failures and recovery commands across linked checkouts without showing account responses.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test deployment_doctor --test offline_doctor`. Compare output and exit status in synthetic homes. Count tracked files with `git ls-files '*.py' | wc -l`.
- **Success**: 100% agreement on reference cases, 0 lost rejection cases, 0 disclosed markers and 491 to 489 Python files from `00a3c0297`.
- **Pivot**: Keep the affected Python file for 1 mismatch, lost rejection or exposed marker.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998).

The doctor compares 69 recorded results from synthetic homes. Each invocation reads the current manifest and state once. It preserves extra files in deployed skills and checks each required resource. A stale copy suggests `agentbrew sync`. A hand edit suggests `agentbrew status --verbose` so the owner can preserve the edit first.

On a fresh home without client folders or deployment metadata, the shell reports optional clients without probing their accounts or building Rust. Otherwise `scripts/doctor.sh` uses the verified Cargo toolchain with locked, offline dependencies. Run `scripts/setup.sh` to fetch them first. The first deployment check may compile the helper. A missing helper, a crash or a malformed response fails the check.

## Feed and connector adapters

Feed transcript ingestion normalizes supported Claude and native call/result rows
before existing source mapping, time filtering and deduplication. Only same-folder
saved-output pointers may be followed. Unsupported input fails explicitly; quiet
empty results and tool errors remain distinct. Use `work feed add` for a supported
host-independent JSON event route. Tests use synthetic payloads only.

MCP preflight returns a sanitized host-scoped failure for present unreadable or
malformed config, including enabled server entries, boolean enabled flags,
header maps and invalid URL parsing. Explicitly disabled entries are skipped
before their payload is checked. Absent optional host config is allowed;
permissive server discovery retains its existing behavior. It labels Claude
and Codex config scopes. It checks local wiring, not successful OAuth or account access. No auth
value is printed. The CLI and GUI can have different effective permissions.

The existing doctor/checkup also reports configured CLI availability and local
credential status. See [the install playbook](../INSTALL.md#5-check-and-fix) for
bounded probes, optional-client behavior and repair steps. A signed-in CLI does
not prove service access or replace required shared-memory recall.

## Future additions and verification

Every story declares `dual-host-shared-memory`; every skill and command carries
the matching source contract marker and a runtime route via careerbrew where to this guide. The existing story
checker rejects omissions, including newly added workflow files. Existing action
parity tests retain parser/catalog/UI equality, argument validation, confirmation
and terminal-only reasons. Native adapters have paired synthetic fixtures and
owner-file, privacy and failure-path tests. After a prompt, skill or model change, run the
regression evals alone with `evals/run.sh`; the hosted checks run the gate ([ci.md](ci.md)). Available catalogues are not a claim that every
real career workflow has been executed; account authorization stays separate.

The checker and required-entrypoint doctor share one inventory from this
checkout's `Agentfile.yaml`: `commands` selects folders or individual Markdown
files; `skillDirectories` selects published skill collections. Custom folders and
nested command paths receive the same contract and health checks as the default
folders. A selected file never includes its unselected siblings. Each source keeps
its declared command or skill role; a file declared both ways must pass both.
Story `Skill` references name their declared repository-relative skill folder.

Both a declared path and its current target must stay inside the owning checkout.
An outside alias is rejected even if it points back inside; use the checkout's
path instead. Internal command aliases retain their selected filename. The current
selection is checked before body reads, so an external or retargeted pointer
fails closed. Empty/comment-only Agentfiles retain the legacy-folder fallback;
malformed nonmapping YAML still fails. Private plugin resources keep their separate canonical plugin
route; this inventory never scans them. Deployment state stays owned by agentbrew.

Native transcript fixtures follow the installed Codex 0.166 schema and
[OpenAI's versioned protocol](https://github.com/openai/codex/blob/rust-v0.166.0/codex-rs/protocol/src/protocol.rs):
ResponseItem function calls/output (including input_text content) and event_msg
MCP completion records. They do not depend on a live account transcript.

Careerbrew repository command basenames use the generic bridge's direct-name
subset: lower-case letters/digits with single hyphens, no reserved `x-` prefix,
and at most 64 characters including `agentbrew-command-`. The story gate rejects
new names outside that subset before the own-repo doctor could misidentify them.
Private plugin names are handled by agentbrew provenance and its generic adapter.

## A ready queue for /work (#3163, #3160)

Prediction against 0546e2aef before changing selection.

- **Hypothesis** — Reading readiness before proposing an issue and carrying the upkeep allowance across starts will leave more time for AI engineering work. The brief currently reads the first open issue. Every small ranking call grants another upkeep slot.
- **Measurement** — Run `gh pr checks` for the planted blocked and assigned candidates, repeated small batches and emergency cases. Read `careerbrew work measure --step 5 --json` for the share after seven days. Check the share again without the rebuild itself.
- **Success** — Zero blocked or assigned suggestions. At most one ordinary upkeep start per five weekly slots, including partial batches. Zero slots spent on a preview or repeated receipt. At least 40% goal work after seven days with at least ten completed non-rebuild tasks.
- **Pivot** — One excluded project starting, one missed emergency or one extra upkeep start stops rollout. Under 20% goal work after seven days calls for reviewing the supply of ready tasks. Missing readings stay unknown.
- **Anchor** — [Plan queue](agent-commands.md#preview-the-plan-queue-3163), #3163 and #3195. The owner controls the goals and can correct each label.

### Simultaneous launch attempts (#3163)

- **Hypothesis** — Reserving a place under the data folder lock before launching prevents two coordinators from spending the last upkeep place.
- **Measurement** — Run the hosted `step_work_rank` suite with competing reservations, a failed launch and a stale confirmation.
- **Success** — One winner out of two contenders. One retry after release. Zero starts counted before confirmation. Zero stale approvals.
- **Pivot** — One duplicate launch, one lost retry or one unconfirmed start counted stops rollout.
- **Anchor** — [Plan queue](agent-commands.md#preview-the-plan-queue-3163). Checking the allowance only after launch can leave a live worker without a receipt.

### Preserve ready work after screening or a partial merge (#3163)

- **Hypothesis** — An unavailable classifier currently writes a fallback upkeep label. The weekly cap then hides linked goal tasks. A merge can also look like completion while the issue stays open. Separating those cases keeps ready work visible.
- **Measurement** — Run the hosted `step_work_rank` and `step_work_label` suites and the US-3163 story. Compare fallback, explicit owner labels, stopped workers, stale snapshots and a partial delivery.
- **Success** — Two linked tasks still start without the strong route. Zero owner labels are overridden. Zero held tasks take a preview place. An open issue after a partial delivery gets zero finishes. A stale snapshot never starts a closed task.
- **Pivot** — Any duplicate launch, bypass of a blocked task or silent loss of a correction stops rollout. Keep the reservation and report the repair.
- **Anchor** — US-3163 calls for four goal starts per upkeep start. A failed screen gives no evidence that the task is upkeep.

### Rank a local match without private goal text (#3163)

- **Hypothesis** — When the stronger route is absent, a successful local match is discarded. Retaining that match for the same input lets the planner start goal work without copying the owner's goal into a task file.
- **Measurement** — Run the hosted `step_work_label` suite. Pass the same private snapshot through screening, preview, reservation and start with only a local screen.
- **Success** — Two matching tasks start as goal work. Zero private goal values in the output. Editing the issue or goal invalidates the match.
- **Pivot** — If any stale match counts, a failed local screen supplies evidence or an owner correction loses, keep the queue on hold.
- **Anchor** — US-3163 and the default visibility rule in the work plan.

### Keep goal evidence through a failed retry (#3163)

- **Hypothesis** — A failed local retry rebuilds the fallback row from scratch. Keeping a previous match for the same task text, visibility and goal will prevent a temporary failure from spending an upkeep place. A confirmed start alone cannot prove a worker is still running.
- **Measurement** — Run hosted `gh workflow run ci.yml --ref feat/work-queue-91dc -f part=native-cli -f suites='step_work_rank step_work_label step_work_measure'`. Compare the first match, a failed retry, changed inputs and a valid negative. Check the warning, no-start reading, place state and refusal reasons.
- **Success** — Zero lost matches for unchanged inputs, zero stale matches after a change or negative decision and zero false warnings for a matched task. Every tested refusal explains what to check. No worker activity claim from a saved start.
- **Pivot** — One wrong admission or lost match calls for separate evidence storage. One misleading message calls for tracking the cause closer to the decision.
- **Anchor** — US-3163 limits weekly upkeep starts. An unreliable retry can stop the next goal task.

### Protect a newer match during an overlapping retry (#3163)

- **Hypothesis** — A failed check that started before a successful local match can overwrite it because the write lock protects only a full model answer. Checking the saved row again under the same lock will keep the newer evidence.
- **Measurement** — Run hosted `gh workflow run ci.yml --ref feat/work-queue-91dc -f part=native-cli -f suites='step_work_label step_work_rank step_work_measure'`. Save a match during an in-flight check, then fail that check. Include a changed task, an owner decision and a full model decision as controls.
- **Success** — Zero matches lost to a failed concurrent write, zero stale matches applied to a changed task and zero lost owner decisions.
- **Pivot** — One lost decision or stale match calls for revision tracking per task.
- **Anchor** — US-3163 and the local match retry prediction above. A failed check cannot disprove a concurrent successful check.

## Repository control history

### Shared repository controls (#303)

`xtask/tests/repo_controls.rs` checks the reporting instructions in
`/work app`, the Agentfile and the contributor guide. It also verifies
that the setup guide offers an existing plugin first and the work-day
guide explains quoted shell input and whole-line network checks.

The hosted `repo_controls` integration test checks the installation instructions, setup health output, command permissions and order, ownership statements, merge markers and Linux browser workflow. It tests the health assertion with up to 300,000 synthetic lines. It does not install anything or run a browser.

- **Hypothesis**: Native tests will preserve the installer, ownership, agent command, merge marker, setup health and hosted workflow checks. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test repo_controls` on tracked files and planted broken markers, failed health output and missing instructions, covering the clauses and order in the seven Python test modules.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `tests/unit/test_{install_prompt,ownership_docs,checkup_command,grind_command,no_conflict_markers,setup_story_health_check,hosted_ci}.py`. The cutover below replaces the first and third files.
Resource measurements wait for the hosted migration batch.

#### Python control tests retired (#302, 2026-12-16)

`repo_controls` is now the only owner of ten checks. This change deletes `tests/unit/test_{ownership_docs,checkup_command,grind_command,setup_story_health_check,agent_guide,careerbrew_command,metrics_report,block_local_tests_hook,e2e_us52_pipes,open_prs}.py`.

- The first four already had a full Rust twin in the component above.
- The other six are ported in the same change: the agent guide and `/work app` size budgets, the telemetry consent lines, the speed report maximum, the hook fixture run, the daily-log selections with a 100,000-line inbox, and the open pull request list with a fake `gh`.
- `test_install_prompt.py` stayed pinned by the #327 safety test until #303 removed that pin. `install_prompt_and_steps` in `xtask/tests/repo_controls.rs` owns its checks. The hosted workflow and conflict marker checks moved to Rust in the next slice below.

- **Hypothesis**: Deleting these ten modules loses no assertion, because each one has a Rust owner in `xtask/tests/repo_controls.rs`. Tracked Python files fall from 614 to 604 (-10, -1.6%).
- **Measurement**: the hosted `cargo test` run of `repo_controls` (12 tests), and `git ls-files '*.py' | wc -l` before and after. Negative control, run by hand on the script: an early-exit reader in a daily-log selection exits 141 where the test expects 0.
- **Success**: 12 of 12 tests pass on hosted CI, each ported assertion has one Rust line, and the count is 604.
- **Pivot**: 1 assertion with no Rust owner keeps its Python module in the tree.
- **Anchor**: DeMillo, Lipton and Sayward (1978), [Hints on Test Data Selection: Help for the Practicing Programmer](https://doi.org/10.1109/C-M.1978.218136).

#### Hosted check coverage (#303, 2026-12-16)

- **Hypothesis**. Rust can own all checks for hosted workflow pins,
  conflict markers, browser test receipts and Linux picture transfer
  without losing any failure cases at `2e20ad3c9`.
- **Measurement**. Run
  `heavy-run cargo test -p careerbrew-xtask --test repo_controls --test browser_test_receipts`,
  `heavy-run cargo test -p careerbrew-web --test visual_pictures`
  and `git ls-files '*.py' | wc -l`. Exercise both workflows with a fake
  download, including a damaged cache and an invalid digest.
- **Success**. Preserve 100% of the old assertions and reject all planted
  faults. Reduce tracked Python files from 524 to 520.
- **Pivot**. Retain a module for any missed control. Keep the browser
  receipt script for the separate JSON depth comparison.
- **Anchor**. [McKeeman, 1998, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The Rust tests run each workflow's actual archive installation script with
a local download stub. Each test owns its temporary cache and runner
folders. The picture tests reject a cut log before writing any file.
The shell reports a checksum error. The native parser reports the missing
end marker. Both reject a complete block with a wrong checksum.

#### Install and doctor regression tests (#303, 2026-12-16)

- **Hypothesis**. Rust can drive the installer on a terminal and without
  one, detect an invalid toolchain before fetch and verify doctor output
  for each machine role. These checks can replace three Python modules
  at `7527a2aec`.
- **Measurement**. Run `heavy-run cargo test -p careerbrew-xtask --test terminal_install --test offline_doctor`
  and `git ls-files '*.py' | wc -l`. Use temporary checkouts and tool
  stubs to count calls to the selected and unverified Cargo programs.
- **Success**. Preserve 100% of the assertions with zero calls to an
  unverified Cargo and zero leaked terminal handles. Reduce tracked
  Python files from 517 to 514.
- **Pivot**. Retain any module with even one lost control.
- **Anchor**. [McKeeman, 1998, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

#### Repository checkup tests (#303, 2026-12-17)

- **Hypothesis**. The native test harness can verify open branches, the
  two hosted workflows and the commands on the checkup page in place
  of three Python test modules at `1e8ffe89c`.
- **Measurement**. Run `heavy-run cargo test -p careerbrew-xtask --test open_work --test hosted_status --test repo_monitor`
  and `git ls-files '*.py' | wc -l`. Use disposable Git histories, fake
  workflow results and the real report renderer in a synthetic home.
- **Success**. Keep all 19 cases. Accept zero false passes on pending or
  failed runs. Reduce the Python file count from 511 to 508.
- **Pivot**. Retain a module for even one missed branch classification,
  status, report command or output check.
- **Anchor**. [McKeeman, 1998, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Setup and command test retirement (#303, 2026-12-16)

- **Hypothesis**. The Rust suite can replace five test modules at `b9ad611b0`
  and reduce tracked Python files from 614 to 609.
- **Measurement**. Run `heavy-run cargo test -p careerbrew-xtask --test repo_controls -- ownership_and_plugin_source checkup_filing grind_ownership setup_health fresh_worktree`
  and `git ls-files '*.py' | wc -l`. Use the tracked instructions, the
  large and missing health lines, and disposable web projects with and
  without dependencies. Compare every clause, ordering rule, exit predicate,
  timeout and diagnostic from the source tests without normalizing output.
- **Success**. Preserve 100% of the 44 parameterized cases and reject all
  missing health lines and missing dependencies.
- **Pivot**. Keep each Python module with one or more unmatched cases.
- **Anchor**. [Munafò et al., 2017](https://doi.org/10.1038/s41562-016-0021)
  on registering tests before measuring outcomes.

The gate now checks a fresh worktree twice, once with the shell script
and once with the native runner. Missing web dependencies must produce
the setup hint. With dependencies present the selected task check must
pass. The health check gets ten seconds, including the failure case
that prints all 200,000 input lines.

The five Rust tests cover 15 checkup cases, 14 grind cases, 10 ownership
cases, 3 health cases and 2 worktree cases. The base moved to `679fdc412`
before retirement. The same five deletions take that base from 599 to 594.

Four of those deletions also landed in #1063. Against `c77cbd714`,
the fresh-worktree test accounts for the remaining change from 542 to 541.
The setup check uses the same timeout helper as the other repository tests.

#### Browser harness tests (#303, 2026-12-17)

- **Hypothesis**. Rust can own browser story coverage, server readiness,
  seed isolation and fixture cleanup without dropping a failure case
  from the four Python test modules at `8d142e8f2`.
- **Measurement**. Run `heavy-run cargo test -p careerbrew-xtask --test story_controls --test browser_fixtures --test repair_fixture`
  and `git ls-files '*.py' | wc -l`. Hold a loopback port, damage one
  temporary compile cache entry and inject cleanup errors in the test
  process. Check the exit status, diagnostics and surviving children.
- **Success**. Keep 100% of the assertions. Expect zero false ready
  signals, zero leaked children and zero leaked diagnostic canaries.
  Reduce tracked Python files from 499 to 495.
- **Pivot**. Keep any module with a single missed assertion, surviving
  child or unverified runtime dependency.
- **Anchor**. [McKeeman, 1998, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

A queue pause outlasted the original 25-second wall-clock limit. Killing
the worker left its synthetic launcher and one child running. The next
trial keeps a budget of 25 seconds of short waits and gives the synthetic
child an owner-lifetime check. Run `heavy-run cargo test -p careerbrew-xtask --test repair_fixture interrupted_worker`.
After the worker exits, both process IDs must disappear within five
seconds. One surviving process keeps the Python module in place.

A concurrent run found two surviving processes at the five-second limit.
The launcher announced readiness before the child installed its worker check.

- **Hypothesis**: Have the child signal readiness after installing its check. The interruption will then exercise a running child.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test repair_fixture` and repeat the `interrupted_worker` test five times.
- **Success**: Zero survivors within five seconds on all six runs. Both the early exit and ignored termination controls still pass.
- **Pivot**: One survivor or missed control stops the push. Keep the five-second limit.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

## One desktop work panel (US-115, US-124)

Prediction recorded against 97555bc51, before the change.

- **Hypothesis** — A single Today entry point keeps decisions and nested workers visible while each desktop app owns its conversations. The current startup instructions ask for three extra dashboards, and the standalone roster has no paths to the daily plan, job search or practice.
- **Measurement** — Run `gh pr checks` for the story, browser and desktop checks. On each Mac app, start twice, count panels and extra tabs, follow a worker and reopen one saved draft in Interview Vim. Check the 139 existing stories and old links against the navigation map.
- **Success** — One panel after two starts, zero extra dashboard tabs, zero duplicate sessions, zero overwritten drafts, all existing stories and links preserved. Jobs and Practice each take one tap on a personal machine. No personal requests run on a corporate machine.
- **Pivot** — One lost workflow, duplicate, unsafe request or changed draft stops rollout. If a host lacks direct focus, keep its verified destination and explain the remaining action. A simulated host does not prove a live handoff.
- **Anchor** — The [desktop guide](work-desktop.md), [user stories](user-stories.md) and [agent hosts](agent-hosts.md) define the checks.

### Recover in the existing desktop panel (#3460)

- **Hypothesis** — Expiry falls through to browser sign-in because the panel handles only the initial load. A deleted HTML entry also disables story validation. Using the current session and router keeps recovery in the app and makes the check run on this build.
- **Measurement** — Run hosted web unit tests, `check-stories` and its negative controls. Reload an isolated desktop panel after expiry. Check that refreshing a lesson or starting the next build preserves work.
- **Success** — One replacement code after expiry, zero outside windows, all 139 current stories checked and a missing Panel line rejected. No lost drafts.
- **Pivot** — Any unapproved access, second window, skipped validation or overwritten answer stops rollout. Keep the original chat usable.
- **Anchor** — US-124 requires one app. US-115 keeps sessions with their tasks.

### Recover in the same panel (#3460)

- **Hypothesis** — An early timeout loses links during a slow restart. A late cookie check can replace a newer sign-in. Offline recovery sends the owner outside the original app.
- **Measurement** — Run `cd web && npm test -- desktop api.test` on hosted CI. Delay the replacement by three seconds. Complete a cookie check after a new link arrives.
- **Success** — One coordinator and child after the delay, zero lost sign-ins, zero external browser instructions in an offline panel.
- **Pivot** — Any missing row or stale session blocks release. Keep the nine-second worker lock wait bounded.
- **Anchor** — US-30 and US-124 cover updates and one-app recovery.

### Keep work feed repairs in the current app (#3460)

- **Hypothesis** — Two source warnings name one assistant even in another app. Referring to the current work chat lets the owner request either repair without switching apps.
- **Measurement** — Run `cd web && npm test -- feedHealth` on hosted CI and inspect Today in Orca with no sources set up.
- **Success** — Each of five warning states keeps the request text. Neither repair asks for a named assistant.
- **Pivot** — If one warning points outside the current chat or loses the repair request, revise it before release.
- **Anchor** — US-124 keeps the work day in one app.

### Keep the desktop bridge current during updates (#3460)

- **Hypothesis** — A live panel keeps the daemon running past the idle limit. Checking its build on the next start will load new behavior without losing active worker links or moving the user's draft.
- **Measurement** — Run the hosted desktop tests with two builds under the same data root. Start the panel twice before and after an update. Inspect the number of tabs, linked workers and draft contents.
- **Success** — One panel, one current bridge and every active worker after the update. No approved code transfers to a new daemon. Zero outside terminals and zero lost drafts.
- **Pivot** — A missing link or stale build blocks rollout. Never stop an unrelated process. Give a recovery action in the current app.
- **Anchor** — US-30 requires background updates and US-124 keeps the session in the calling app.

## Desktop session panel and interview practice (US-115, US-124)

- **Hypothesis**. A single live view of the existing project records plus host worker locations will let an owner find work across three desktop apps without starting a second session. Routing exercises through the host terminal will preserve answers across repeated starts.
- **Measurement**. Hosted `cd web && npm test -- desktop` checks mixed hosts, reuse, stale rows, navigation, pairing and practice files. On the Mac, open the panel twice and count tabs. Check the terminal command and the saved answer before and after a second start.
- **Success**. One row per active session, one panel per workspace, zero unrelated rows and zero new sessions on navigation. Zero lost edits and zero outside terminals. Where a host cannot open a chat, show where to find it.
- **Pivot**. Stop automatic navigation on any wrong destination or duplicate launch. Keep the original work session running on a failed panel or terminal start.
- **Anchor**. US-115 merges host and project rows by id in a day report. US-124 starts work from one command. The report alone has no route back to a live worker.

### Open one Interview Vim terminal from chat and Practice (US-46, US-124)

- **Hypothesis** — Two paths can each see an empty terminal list. Sharing
  the launch lock should let the second request find the first terminal.
- **Measurement** — Run `gh workflow run ci.yml --ref <branch> -f part=checks`.
  Use the desktop test with the local server, a command process and a
  synthetic Orca workspace. Count terminal creations and switches, then
  compare the existing answer before and after both requests.
- **Success** — Two requests for one exercise create one terminal, select
  it once and leave every byte of the draft intact.
- **Pivot** — Stop on one duplicate, a missed return or a changed draft.
  Inspect the workspace and exercise identity before changing the retry time.
- **Anchor** — [Interview Vim](work-desktop.md#interview-vim) and the
  repeat-start promise in [US-46](user-stories.md).

### Keep unrelated Interview Vim launches independent (#3521)

- **Hypothesis** — A single lock makes unrelated launches wait. Removing a
  lock by its age alone can also remove a newer owner's claim. Using the
  workspace and draft as the key and checking ownership on release should
  keep separate launches independent and keep one editor for a shared draft.
- **Measurement** — Run `gh workflow run ci.yml --ref <branch> -f part=checks`.
  Hold one simulated terminal lookup and count other lookups that can start
  before it ends. Race two requests after an abandoned launch.
- **Success** — Both unrelated lookups overlap. Two requests for the same
  target after an interruption complete with one create and one switch.
- **Pivot** — Stop on one blocked independent lookup, failed recovery, extra
  creation or missed switch. Inspect the identity and lifetime of each claim.
- **Anchor** — US-46 and the first review of #3521 on the initial repair.

### Preserve one exercise across a desktop update (#3521)

- **Hypothesis** — An earlier panel cannot see a newer terminal lock.
  Letting its accepted requests finish before another automatic launch
  should preserve one terminal across the update.
- **Measurement** — Run `gh workflow run ci.yml --ref <branch> -f part=checks`.
  Start the prior desktop adapter from Git. Pause an empty lookup in that
  process, then request the same draft from the updated command.
- **Success** — One creation, one return to that terminal, no draft changes
  and no leaked or repeated request when a launch cannot be confirmed.
- **Pivot** — Stop on one duplicate or changed byte. If the old process
  cannot be identified, hand the command back to the same app.
- **Anchor** — US-124 and the second review of #3521 on b0567c556.

### Hold the previous launch path during a new request (#3521)

- **Hypothesis** — Sampling the previous lock misses a queued command.
  Holding that path until all current lookups finish should exclude the
  old command while unrelated new lookups continue together.
- **Measurement** — Run `gh workflow run ci.yml --ref <branch> -f part=checks`.
  Pause a previous command at its first lock attempt and release it during
  the new panel lookup. Also leave an older empty lock in place.
- **Success** — One creation, one switch and no draft changes. No automatic
  launch over an unverified older lock. All three independent pairs overlap.
- **Pivot** — Stop on a duplicate, interference between different targets,
  a changed byte or one removal of a previous command’s lock.
- **Anchor** — US-46 and both reviews of #3521 on a3d2f17dd.

### Recover an interrupted compatibility lock (#3521)

- **Hypothesis** — A crash can leave a new empty directory that looks like
  an older command’s lock. Publishing a distinct link in one operation
  should prevent older directory removal and let the next request recover.
- **Measurement** — Run `gh workflow run ci.yml --ref <branch> -f part=checks`.
  Interrupt a real command at publication or final release. Age its locks
  and request the exercise again. Try removing the published path as an
  older directory owner would.
- **Success** — Two recoveries, zero successful removals by an older caller,
  one terminal per draft and no changed answers.
- **Pivot** — One stranded lock, duplicate creation or lost answer stops rollout.
- **Anchor** — US-46 and both reviews of #3521 on 395480b5f.

### Recover a refused request inside the panel (#3460)

- **Hypothesis** — Generic errors still suggest opening another browser. A hidden approval tab keeps requesting codes, preventing the desktop service from going idle.
- **Measurement** — Run hosted `cd web && npm test -- api.test WorkPanel.test`. Refuse a session and an action, disconnect an exercise and switch away from approval for three poll intervals.
- **Success** — All three panel recoveries direct the owner to the same app. No outside-browser instruction. Zero pairing requests while hidden and one fresh check on return.
- **Pivot** — Any duplicate request on return, change to plain browser recovery or leaked server detail blocks this approach.
- **Anchor** — US-124 keeps one panel per active app. Approval codes expire after two minutes.

### Startup during a busy update (#3460)

- **Hypothesis** — One delayed reply can stop startup even if the same daemon is ready immediately afterwards. A terminal confirmation can also report sign-in before the hidden panel collects it.
- **Measurement** — Run hosted `cd web && npm test -- desktop.test`. Withhold the first ping on a live socket. Let a pending synthetic approval expire before the tab returns.
- **Success** — Exactly two pings after a timeout, one after a prompt response, zero extra launches and zero repeated approvals. The message says to return within two minutes.
- **Pivot** — Any repeated write, extra process or false sign-in claim blocks the change.
- **Anchor** — US-124 keeps one panel on a repeat launch. The service gives the tab two minutes after approval.

### Run the native Today check in its fixture time zone (#3460)

- **Hypothesis** — The no-Python server fixture pins a UTC clock but inherits the machine zone. The planner rejects mismatched offsets before it can build Today or Week. Naming the zone in this fixture should make both responses independent of the host.
- **Measurement** — Run hosted `gh workflow run ci.yml --ref feat/work-tabs-91dc -f part=native-cli -f suites=step_rust28a`. Open the synthetic native server twice per home with UTC and non-UTC system zones. Check Today and Week on both starts.
- **Success** — Zero HTTP errors across at least ten starts per zone. The original server, authorization and shutdown assertions must all pass.
- **Pivot** — One failed response with the fixture zone pinned requires tracing a separate cause. Never relax the response checks.
- **Anchor** — US-124 opens Today in the same panel after an update. The server check pins 10:00 UTC on 20 November.

**Correction after the clock experiment.** The local reproduction inherited the host zone. The replay did not. Its `oracle::prepare_setup` sets `TZ=UTC` for the server. Both zones passed locally with the explicit fixture setting, but this does not explain the hosted HTTP 500. Keep the original clock setup and test concurrent first requests separately.

### Concurrent first requests for Today (#3460)

- **Hypothesis** — The first Today request can see a missing work directory, then reject the directory that a concurrent builder just created. Treating a concurrent directory creation as success will remove this refusal. The hosted response alone does not identify its cause.
- **Measurement** — Run `gh workflow run ci.yml --ref feat/work-tabs-91dc -f part=native` for the shared directory helper and `gh workflow run ci.yml --ref feat/work-tabs-91dc -f part=native-cli -f suites=step_rust28a` for the server. Compare simultaneous creators of fresh directories with error cases.
- **Success** — Zero refusals for successful concurrent creation, zero files or broken links accepted as directories, and HTTP 200 from Today and Week with no interpreter.
- **Pivot** — One failure with valid input requires a separate trace. Do not retry failed HTTP responses to hide them.
- **Anchor** — US-124 opens Today on first launch. The background day log and the foreground panel can both prepare the same workspace.

### Keep an Orca chat with its workers (US-124)

- **Hypothesis** — The current panel accepts both spellings of an Orca
  session ID, but looks up a parent and removes a link by exact spelling.
  Matching both spellings for the same Orca chat should prevent a detached
  worker and a stale row after the chat ends.
- **Measurement** — Run `gh workflow run ci.yml --ref <branch> -f part=checks`.
  Register a parent and child, change the spelling on the next report,
  then end the chat. Check both directions, including after a handover.
  Compare the parent keys, labels, attention and remaining rows.
- **Success** — One row per chat, one correct parent, zero stale links
  after closure and zero unrelated changes in each case.
- **Pivot** — Stop if even one unrelated session changes, a child moves to
  the wrong parent or a finished row returns. Check the host and the target
  of each link before accepting an alternate spelling.
- **Anchor** — [Register locations](work-desktop.md#register-locations)
  and the worker handoff in [US-124](user-stories.md).
