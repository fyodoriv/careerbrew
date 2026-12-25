# Agent command reference

Run every command from the repo root.

Native commands that use the generated argument parser accept both
`report list --top=3` and `report list --top 3`. Use switches such as
`--json` alone. Repeat a list option for each value.

| Task | Command |
|---|---|
| Start everything (watcher, web app, refresh) | `uv run careerbrew` (agents: `/careerbrew`) |
| Check the native build version or its checkout | `target/release/careerbrew-native --version` or `target/release/careerbrew-native where` |
| Check which commands, routes and watcher need Python (#1237) | `cargo xtask python-need` (add `--write` to record a reduction) |
| Capture the bounded synthetic HTTP handler contract (local receipt) | `cargo xtask migration capture-http --python "$PWD/.venv/bin/python" --out "$PWD/.metrics/http-contract.json"` |
| Capture the bounded synthetic DATA API contract (developer receipt) | `cargo xtask migration capture-data --python "$PWD/.venv/bin/python" --out "$PWD/.metrics/data-contract.json"`; use a new local output, not a user data route |
| List every action (web app, agents; CLI where it helps) | `uv run careerbrew actions [--json]` |
| Show or change a setting | `uv run careerbrew config` · `uv run careerbrew config set <key> <value>` |
| One-line setup (idempotent) | `scripts/setup.sh` |
| Health check | `scripts/doctor.sh` |
| Checkup (whole repo: when it last ran here and the commits since, open PRs and branches, health, the hosted gate on main, broken stories, speed, P0s, monthly audit) | `scripts/checkup.sh` (ends with a run page and one summary line; a copy stays at `.metrics/checkup.html`; it reads the gate from `scripts/hosted-gate.sh`, and `CHECKUP_LOCAL_GATE=1` runs `scripts/check.sh` here instead); agents: `/careerbrew-checkup`, which ends by filing each problem found (duplicate search first, drafts checked with `careerbrew privacy scan --file`) |
| What a long run did, its blockers, and next commands (content-free, for agents) | `uv run careerbrew report latest --json` (open the page: `uv run careerbrew open --report latest`) |
| Install | `uv sync` |
| One test (hosted CI only; the `block-local-tests` hook blocks it here) | `uv run pytest tests/test_file.py::test_name -q` |
| Select Python tests while iterating | `cargo run --quiet --locked -p careerbrew-xtask --bin tests-affected -- [<ref>]` lists modules. Add `--run` in a trusted checkout and Python environment. The hosted checks run the full gate for the pull request. |
| Check that the exercise tests refuse a nearly right answer | `cargo xtask mutate-exercises [--root <dir>] [exercise-id ...]`; controls: `xtask/tests/mutate_exercises.rs` |
| Several related test files (hosted CI only) | `heavy-run uv run pytest -q -n 8 <files>` |
| Lint and format | `uv run ruff check --fix . && uv run ruff format .` |
| Type check | `uv run pyright` |
| Fast gate (hosted CI only; unit tests run in parallel with pytest-xdist, `UNIT_JOBS=0` runs them one by one) | `scripts/check.sh fast` |
| Full gate with e2e (optional on your machine: the hosted checks run it for every pull request, [`docs/ci.md`](ci.md); eligible steps cache by their inputs; leak scan, format, lint, `types`, unit, exercises, `web-types`, e2e and Rust steps do not reuse cache entries) | `scripts/check.sh` (`NO_CACHE=1` for a full rerun) |
| Run only some gate steps, or one share of the e2e stories (the hosted parts do this, [`docs/ci.md`](ci.md) "Parallel parts") | `CHECK_STEPS="unit exercises" scripts/check.sh` · `CHECK_STEPS=e2e E2E_SHARD=1/2 scripts/check.sh` |
| A gate step's inputs (git pathspecs, like nx target inputs; empty means every file) | `scripts/check.sh inputs <step>...` (change them in `inputs_of`; `xtask/tests/gate_inputs.rs` must pass) |
| E2E tests only (in parallel; a failing file's log prints at the end; `E2E_JOBS=1` runs them one by one) | `scripts/e2e.sh` |
| Which runs count as browser runs on this Mac (all projects share `heavy_run_browser_slots`, default 1, dotfiles #887) | The full `scripts/check.sh`, `scripts/e2e.sh` and `scripts/batch-gate.sh` queue as `heavy-run --browser` when heavy-run knows the flag; `check.sh fast`, a part without the `e2e` step, and the hosted runner (no heavy-run) do not. A browser started inside a slot does not count by itself, so the outer run carries the flag (test: `xtask/tests/browser_queue.rs`) |
| Frozen eval set: grade it, report on it ([rules](../evals/README.md#the-frozen-set)) | `evals/run.sh grade` · `evals/run.sh grade pass\|fail\|skip` · `evals/run.sh report` |
| LLM-judged evals and owner labels | `EVALS_LLM=1 evals/run.sh` · `evals/run.sh show` · `evals/run.sh label <case> pass\|fail` · `evals/run.sh agreement` |
| Capture the current Python action catalog in two synthetic homes | `cargo xtask migration capture-actions --python "$PWD/.venv/bin/python" --out "$PWD/.metrics/action-contract.json"` after `uv sync --locked --offline`; output must be a new local file; receipts include local paths and observe retained owned changes only |
| One owned command's CPU time and peak RSS, child and its process-group descendants (`tree_*` fields; `tree_rss_metric` names the peak metric of each part) | `cargo xtask migration resources --cmd <absolute-path> [args]`; exit codes and calibration: [`docs/rust-migration.md`](rust-migration.md) "Owned-child resource accounting" and "Process-tree resource accounting" |
| Baseline one migration step (runs its Python oracle N times in fresh synthetic homes; writes a content-free JSON record with raw samples, p50 and p95) | `heavy-run --exclusive cargo xtask migration baseline --step rust-03 --python "$PWD/.venv/bin/python" --out "$PWD/.metrics/baseline-rust-03.json"`; unknown steps, a nonzero oracle and an empty `CAREERBREW_HOME` are refused |
| Decide one migration step from its baseline, verify and measure records (content-free verdict: `activate`, or `keep-python` with named reasons; exit 0, 1, or 2 for refused input) | `cargo xtask migration decide --step rust-03 --baseline <absolute-file> --verify <absolute-file> --measure <absolute-file> --out "$PWD/.metrics/decide-rust-03.json"`; record shapes in [`docs/rust-migration.md`](rust-migration.md) "Current state" |
| Measure one migration step: paired, interleaved runs of its Python oracle and Rust candidate in a cold and a warm regime (the record `decide` reads; a step with no Rust candidate fails) | `heavy-run --exclusive cargo xtask migration measure --step rust-NN --python "$PWD/.venv/bin/python" --pairs 30 --out "$PWD/.metrics/measure-rust-NN.json"`; a step without a registered candidate fails clearly |
| Verify one migration step's Rust candidate against its Python oracle (stdout and exit code per case, fresh synthetic home per side; writes a content-free JSON record with pass or fail per case) | `heavy-run cargo xtask migration verify --step rust-03 --python "$PWD/.venv/bin/python" --out "$PWD/.metrics/verify-rust-03.json"`; a step with no Rust candidate yet is refused (exit 1); a differing case names itself and exits 1; each step declares which contracts it checks (`http_contract`, `data_contract`, `role_contract`, `registry_projection`, `no_python` in `xtask/src/baseline.rs`), and `decide` requires its `missing_contracts` to equal that scope |
| Check a vector-driver step: one generated vector file feeds the Python and Rust drivers (rust-04a; content-free record; a Unicode version mismatch fails before any case runs; generator, driver and test script must be inside the repo; exit 0 pass, 1 a case failed, 2 refused) | `heavy-run cargo xtask migration vector-check --python "$PWD/.venv/bin/python" --generator <repo-path> --driver <repo-path> --candidate <absolute-binary> --out <new-file>`; controls: `xtask/tests/vecdriver.rs` |
| Propose a migration step's noise floor from one baseline record (bootstrap interval of the judged statistic; prints JSON with `registrable`, writes nothing; register it in `xtask/src/noise_floor.rs`) | `cargo xtask migration noise-floor --baseline <absolute-file>` |
| Fixed Linux observer preparation | `cargo xtask migration observer-probe --image <frozen-image-id>`; follow the fixed observer protocol, retain receipts locally, and obtain release before actual execution |
| Linux gate story exec inventory | `cargo xtask migration inventory --story-exec-check <strace-file> --root <dir>`; see [gate story exec observation](rust-migration.md#gate-story-exec-observation-316-pre-registered-2026-12-21) for the capture and planted control |
| Native repo leak scan over a synthetic terms file (rust-27b slice 1; not yet behind `scripts/leak-check.sh`) | `cargo xtask leak-check [--staged] [--repo <dir>] --terms-file <file>`; exit 0 clean, 1 finding, 2 usage; prints term ids only |
| Native gate cache key (rust-27 slice 2; behind `scripts/input-key.sh`) | `cargo xtask input-key [--repo <dir>] [--] [pathspec...]`; prints the same 16 hex characters as the script; exit 1 outside a checkout or on a git error; the script runs it when `target/debug/careerbrew-xtask` is newer than every file it is built from and than the script itself (`CAREERBREW_NATIVE_TOOLS=0` forces the old code; `CAREERBREW_XTASK_BIN` must pass the same check; parity and selection: `xtask/tests/native_dispatch.rs`); a leading `--` pathspec always runs the old code |
| Native docs drift check (rust-27b slice 3; behind `scripts/check-docs.sh`) | `cargo xtask check-docs [--repo <dir>]`; prints the same lines and exit code as the script (0 match, 1 drift, 2 usage); the script runs it when `target/debug/careerbrew-xtask` is newer than every file it is built from and than the script itself (`CAREERBREW_NATIVE_TOOLS=0` forces the old code; `CAREERBREW_XTASK_BIN` must pass the same check; parity and selection: `xtask/tests/native_dispatch.rs`) |
| Native browser-test receipt check (rust-27b slice 4; US-72 runs it from `tests/e2e/lib.sh`) | `cargo xtask browser-test-receipts <discovery.json> <execution.json>`; compares exact identities and passed-once results; optional `CAREERBREW_BROWSER_RECEIPT` writes a no-clobber mode-0600 receipt; controls: `xtask/tests/browser_test_receipts.rs`, `story_controls.rs` |
| Native learnings table and check (rust-27b slice 5; the `learnings` gate step) | `cargo xtask learnings-table [--repo <dir>] [--check]`; the retired `scripts/learnings-table.py` output is pinned in `xtask/tests/fixtures/oracle/learnings_table.json`; controls: `xtask/tests/learnings_table.rs` |
| Native gate checks (rust-27b; the `sources`, `stories` and `handbook` gate steps) | `cargo xtask check-sources`, `cargo xtask check-stories`, `cargo xtask handbook [--gaps \| manifest]`; the retired Python output is pinned in `xtask/tests/fixtures/oracle/`; controls: `xtask/tests/check_sources.rs`, `check_stories.rs`, `handbook.rs` |
| Rebuild the knowledge files from the research files | `cargo xtask import-research [--root <dir>]`; builds every file before the first write; controls: `xtask/tests/import_research.rs` |
| Run the built program from a script or hook (the leak check does) | `scripts/native.sh <args>`; it needs the pinned Rust, and the first run in a fresh checkout compiles the program, which can take minutes |
| Regenerate the action registry and the native route table after a CLI change (a command, an argument, a help string, or a terminal-only, confirm or agent note) | `cargo xtask gen-registry --python .venv/bin/python` (the `registry` gate step runs `--check` with no Python: it checks that the committed files agree) |
| Regenerate the policy Unicode tables after a Python upgrade | `cargo xtask gen-policy-tables --python .venv/bin/python crates/policy/src/tables.rs` |
| Fix a merge conflict in `crates/cbcli/registry/registry.json` or `config/native-routes.txt` after merging `main` | Never merge the generated files by hand. Take main's copy (`git checkout --theirs -- crates/cbcli/registry/registry.json config/native-routes.txt`), run `cargo xtask gen-registry --python .venv/bin/python`, and stage both files. The command rebuilds them from the CLI parser, so the result holds main's actions and yours. |
| Speed report | `scripts/metrics.sh` |
| README Proof numbers from hosted CI ([`metrics.md`](metrics.md), "README proof") | `gh workflow run ci.yml --ref <branch> -f part=proof`, then `scripts/metrics.sh proof <run-id>` |
| Capability coverage (runs each distinct story once per report; cross-run reuse is unqualified) | `scripts/metrics.sh capability-coverage` |
| One local full gate for up to 4 ready PRs, then merge them in order (optional since the hosted checks; exit 0 merged, a PR that conflicts left out and named; 1 failed and nothing merged, 2 refused, 3 stopped after a merge; `--dry-run` merges nothing) | `scripts/batch-gate.sh <pr>...` (`/careerbrew-grind` step 3, "Batch the full gate") |
| Batched migration measurement on hosted runners (baseline, verify, measure and decide per step; owner decision 2026-11-27: these no longer block a step's merge) | `gh workflow run migration-measure.yml --ref <branch> -f steps="rust-14 rust-15"` (empty `steps`: every registered candidate; `-f macos=true` adds macos-15), then `scripts/migration-records.sh fetch <run-id>` (writes `.metrics/migration/<step>/`, one summary line per step); [`docs/ci.md`](ci.md) "Batched migration measurement" |
| Hosted checks of a pull request (the gate on clean GitHub runners; rules in [`docs/ci.md`](ci.md)) | `gh pr checks <pr>`; a failed run: `gh run view <run-id> --log-failed` |
| Open work to continue first (PRs, branches, unpushed changes) | `scripts/open-work.sh` |
| Cut a release (automatic on green `main` for `feat`/`fix`/`perf`/breaking commits; `pyproject.toml` holds the installed version `careerbrew.__version__` reads) | `.github/workflows/release-on-need.yml` tags `vX.Y.Z` and publishes notes from commit subjects after green CI + `public-readiness`; retry with `gh workflow run release-on-need.yml`. To move `pyproject.toml`: `scripts/release.sh <x.y.z>` on a branch, then a PR (version, `uv.lock`, `CHANGELOG.md`); the workflow tags it (`scripts/release.sh tag` is the manual fallback) |
| Public-readiness baseline for the open-source release (one line per exposure surface S1 to S22: id, kind, status, count; reads a git ref, never prints matched text; exit 0 only when no surface is `fail` or `error`) | `scripts/public-readiness.sh [--tree <git-ref>]`; owner mode on the owner's Mac: `--release` (adds the private pattern, the privacy scan, the guard, plugin-name and owner-place checks, and the review signatures in `docs/proof/public-readiness.md`); `--tree-hash` prints the hash a signature must carry; `--list-binaries` prints the path and hash of each non-text file for the S7 inventory (one row file per file, `docs/proof/public-readiness-binaries.d/<path>.tsv`); `--first-run` makes S17 run setup, doctor and the fast gate in a scratch copy that holds one commit, like a clone (slow; a failed S17 names each failing command by its place and script, and for the gate its failed step ids from the copy's `.metrics/events.jsonl`, for example `failed=4:check.sh(unit)`; never a line a command printed); `--allow-home-override` lets S16 and S20 read the data folder that `CAREERBREW_HOME` names (without it they are `unmeasured` when it is set) |
| The public release tree (the ref without the paths in `config/public-release-exclude.txt`; every readiness check and the signature hash read this tree, and the summary line says `excluded=<files>`) | `scripts/public-readiness.sh --write-release-tree <new-dir> [--tree <git-ref>]` writes it; `--release-tree-id` prints its git tree id for `git commit-tree`; `--list-dangling` prints each file that points to a left-out path (surface S21), with its count of paths; add `--released` to every run on the release commit itself |
| Work the whole queue, then keep watching it (agents) | `/careerbrew-grind`: checkup and its HTML page, open work, every open issue by the owner and unblocked task, a batch report, then the agentbrew `watch-issues` skill (polls every 5 minutes) |
| Web app (TypeScript) | `uv run careerbrew serve`; dev: `cd web && npm run dev`; checks: `npm run typecheck && npm run lint && npm test && npx playwright test` |
| Visual tests (approved pictures of each story's screens) | hosted only: the Linux gate compares the `*-linux.png` pictures, the only approved set (`npm run visual` stops on a Mac). After a change on purpose: `gh workflow run visual-pictures.yml --ref <branch>`, then `scripts/visual-pictures.sh fetch <run-id>`, then open every changed picture ([`docs/web.md`](web.md), "Linux pictures"). After a merge of `main`: `scripts/visual-pictures.sh rows` makes the picture rows of the S7 inventory match the pictures |

### Native eval case and label checks (#303)

- **Hypothesis**: Rust can load the same cases and reproduce the owner-side judge commands without accepting duplicate keys, unsafe tags or stale labels The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-voice --test eval_cases` on the committed case stream and synthetic multi-document, merge, duplicate-key, invalid-tag, unknown case, unanswered label and empty agreement controls (exact parsed values, command output and exits).
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 1c3718c4439ca235220f204453b908fc38e5e3c6 is `evals/run.py` and `src/careerbrew/judge.py`. The native dispatch now runs through `evals/run.sh`.
Resource measurements wait for the hosted migration batch.

The tests replay recorded outputs and exit statuses for isolated skills,
act and refrain cases, setup and CLI output, bad output patterns and a
blocked override of each synthetic safety variable. Keep only 100% agreement
on the registered output and exits. A single missed refusal blocks activation.
An invalid CLI regex names the case and reports the parser error before running the command.
The privacy case ignores indexes inherited from the caller and fails if its own fixture index changes during the scan.

Build the component with `cargo build --locked -p careerbrew-voice --bin eval-cases`.
Run `target/debug/eval-cases --list` to read the public cases or
`target/debug/eval-cases --cli target/debug/careerbrew-native` to check
skills and run each CLI case with its own scratch data. A handoff fails the
case. The component accepts the same `show`, `label` and `agreement`
commands as the eval script. Only the owner supplies real labels.
The wrapper uses the checkout’s app CLI for regression cases while native CLI coverage grows.

US-66 clock control. The label flow currently panics once because the native
clock requires seconds while the story pins a local minute.
- **Hypothesis**: accepting the story's minute precision removes this panic and preserves the label date.
- **Measurement**: `heavy-run cargo test -p careerbrew-voice --test eval_cases shown_answer_label_and_cached_agreement`.
- **Success**: 0 panics, identical label and agreement output, and exactly 3 requests on each side including the repeated agreement.
- **Pivot**: 1 panic, date mismatch or additional request blocks rollout.
- **Anchor**: [US-66 clock fixture](../tests/e2e/us-66-llm-evals.sh) (2026).

### Native eval output anchors (#303)

- **Hypothesis**: Python accepts a dollar anchor just before a final newline. Rust currently rejects the empty project list because the CLI prints `[]` with one newline. Matching this boundary removes one false failure without hiding extra data.
- **Measurement**: `heavy-run cargo test --locked -p careerbrew-voice --test eval_cases` compares both runners with one newline, extra text, a repeated newline and an escaped dollar. Repeat the synthetic native CLI probe.
- **Success**: 0 mismatches on anchor cases. The probe loses exactly 1 false failure, leaving the same 22 unsupported invocations.
- **Pivot**: 1 accepted extra line, changed handoff count or diagnostic mismatch blocks rollout.
- **Anchor**: [Python 3.12 regular expression syntax](https://docs.python.org/3.12/library/re.html#regular-expression-syntax) (2023).

The runner reads Python’s strict end anchor `\Z` as Rust’s `\z`.
It preserves an escaped backslash.
CLI evals accept one final newline at the end of an anchored match.
The runner checks the complete output first. A blank line or more text
after an exact match still fails. Use the
[native eval probe](ci.md#native-docs-privacy-and-eval-gate-steps-303)
to check which invocations still require the reference implementation.

### Python source checks in Rust (#303, 2026-12-19)

- **Hypothesis**. Can a native source reader preserve affected test selection and detect the same unpinned clock calls? Compare selected paths, refusal and cancellation status, and read counts by scope.
- **Measurement**. Run `heavy-run cargo test -p careerbrew-xtask --bin tests-affected --test affected --test clock_reads` and `git ls-files '*.py' | wc -l`. Compare both selectors on synthetic repositories before removing the script.
- **Success**. Match all seven histories, select no unsafe test, leave zero child processes after cancellation and preserve every clock count and alias control. Retire three Python files from the 491 at 00a3c0297.
- **Pivot**. Keep the affected Python implementation or test at one missed reader, unsafe access, orphaned child or missed clock read.
- **Anchor**. [McKeeman, 1998, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Run `cargo run --quiet --locked -p careerbrew-xtask --bin tests-affected --`
at the checkout root to list affected Python test files. Append a Git ref
to include committed changes since that ref. The selector reads public
tests and scripts without importing them. Unknown non-document changes
and unreadable dependencies select every safe test.

Only use `--run` in a trusted checkout when local tests are permitted.
Activate the project's Python environment first. The selector uses
`$VIRTUAL_ENV/bin/python` when active and `python3` on PATH otherwise.
One selector process owns up to four separate pytest sessions. On interrupt
it stops the active sessions and returns 130. The local test hook covers
both the binary and Cargo invocation.
