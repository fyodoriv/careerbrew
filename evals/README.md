# Evals

Evals prove the assistant still does its job after a prompt, skill, or model change.

- `cases/`: one YAML file per skill, holding one or more cases as YAML
  documents (`---`), synthetic data only. Each case has the input, the
  expected outcome, and whether the assistant should act (`should: act`) or
  hold back (`should: refrain`). Write cases from real failures first.
  The case loader rejects duplicate mapping keys, including nested keys, with
  the source file and line. Valid YAML merge overrides keep safe-loader behavior.
  Separate cases with `---`; repeated fields in
  different documents remain valid. Run `heavy-run cargo test -p careerbrew-voice
  --test eval_cases` to check this boundary without a model.
- `rubric.md`: binary pass/fail criteria. The same rubric drives the
  assistant's own feedback and the judge, so feedback quality is under test too.
- Graders: prefer code checks (regex, schema). Use an LLM judge only for open
  quality, one criterion per call, on the local route in `config/models.yaml`.
- Two suites: `regression` (must stay near 100%; run on every prompt or skill
  change) and `capability` (new, harder cases; may fail).
- Runner: `evals/run.sh`. `CHECK_EVALS=1 scripts/check.sh` runs it and fails
  when it is missing. Wire it to `promptfoo eval` for an LLM app, or to your
  coding agent's skill-eval runner for a skills-only assistant.

The clean privacy CLI eval stages one synthetic file in a temporary Git
checkout. Git index refreshes in the checkout that launched the eval cannot
affect the scan. A change to the fixture's own index still reports
`scan-incomplete`. The gate's separate leak check scans the real checkout.

## The frozen set

`evals/frozen.yaml` lists 60 cases that a person labels to check the judge: 30 to tune with and 30 held out.

```
evals/run.sh grade          # show the next case
evals/run.sh grade pass     # record your verdict and show the next one (or: grade fail)
evals/run.sh grade skip     # put this case at the end of the queue
evals/run.sh report         # after the last grade: write .metrics/evals/report.md
```

The judge never runs while you grade. Before you start, write down what makes an answer wrong.
`report` and `agreement` give no verdict until all 60 are graded.
`show` and `label` of a frozen case use the same native path as `grade`, and `grade pass|fail` records the case shown last.
If the question, expected behavior, criteria or answer changed, run `grade` again and read the new case before grading.
A case whose answer is refused twice moves to the end of the queue by itself. The report still needs all 60.
`EVALS_LLM=1 evals/run.sh` leaves the frozen cases out: it prints no verdict for them and counts no label of them.
The wrapper passes their IDs in `EVALS_SKIP`. The native `eval-cases --cli` runner also accepts this whitespace-separated list.
It checks every label and counts all cases before it excludes the listed IDs from model requests and agreement.
Claude Code answers these cases (`judge.frozen_answer_model` in `config/models.yaml`), because the coding agent is what runs the skills for users.
The judge stays on the local route.
Commit `evals/labels.jsonl`. Publish a result only after the owner says yes.

What the answering agent receives: it runs in safe mode, with no tools, in an empty folder, so your instructions, memory and files are not loaded.
Claude Code still adds context about the signed-in account, including its email address, and the model can repeat it. A probe on Claude Code 2.1.354 found the address with these flags, with attachments turned off and with a stand-in email variable, so the refusal of such an answer is the protection.
An answer that holds an email address outside `example.com`, `example.org` and `example.net` is never shown, cached or saved; the error names the case.
The check also reads escaped, line-broken and spelled forms such as "name at corp dot com". It can miss others, so read an answer before you commit it.

A label counts when its answer came from Claude Code and the case's `input`, `should`, `expect` and the answer text are unchanged.
A changed skill file does not stale a label: the answer and the label stay as a dated result for that skill version, and the report names its hash.

Trust comes from the held-out half only: at least 85% agreement and at least 70% of failed answers caught.
Until all 30 are graded, the report says "not measured yet".

The rule that chose the cases (`eval-cases freeze`, `crates/voice/src/frozen.rs`):

1. Leave out a case that one reply cannot show: `should` is not `act` or `refrain`, or a criterion says `at the next`, `later`, `next pass` or `each pass`.
2. Order the skills and each skill's cases by a hash with a fixed seed.
3. Take one case from each skill in turn, act and refrain by turns, until there are 30 of each.
4. Put the cases of each kind in the two halves by turns, so each half has 15 act and 15 refrain.

The list is frozen: cases added later do not change it. Tune only with the `tune` half.

Bias that stays: some criteria describe a loop, a wait or an action ("until it passes", "waits for your answer").
One reply can only say that it would do so, so these cases are graded on the stated plan, not on the behavior.
Cases about a later turn are not in the set at all.

In the report, a missed failure is an answer you failed that the judge did not fail. A false alarm is an answer you passed that the judge did not pass.
The 95% range is the Wilson score interval.
The `EVALS_LLM=1` run below keeps its older rule (20 labels, 85%) and is not the frozen measure.

## LLM judge (`EVALS_LLM=1`)

`EVALS_LLM=1 evals/run.sh` also runs every `input:` + `expect:` case on the
routes in `config/models.yaml` (`judge.answer_route` answers with the case's
skill as its prompt; `judge.route`, the local one, grades each criterion in its
own call). Code: `crates/voice/src/judge.rs`.

- **Trust**: judged failures fail the run only once the judge agrees with your
  labels on at least 85% of at least 20 labeled cases. Until then they are
  listed with `[judge not trusted yet]`. Below 70%, switch to code graders.
- `evals/run.sh` uses the Rust runner for regression and owner commands.
  With no arguments it runs CLI cases through the checkout's native program.
  Set `EVALS_CLI_BIN` to select another CLI executable for those cases.
  Use `EVALS_BIN` to select a built `eval-cases` binary.
- **Label** (you, the owner): `evals/run.sh show` prints the next unlabeled
  case, its criteria, and its answer. Read it, then run
  `evals/run.sh label <case> pass` (it meets every criterion) or `... fail`.
  `evals/run.sh agreement` prints the frozen set's label count, and its agreement after the last grade. Commit
  `evals/labels.jsonl`.
- **Labels file** `evals/labels.jsonl`, one JSON object per line: `case`,
  `label` (`pass` or `fail`), `answer` (the text you read), `answer_sha`,
  `expect_sha` (hashes of the answer and the criteria), and `labeled`
  (the date). An edited answer fails the evals; fix it with
  `evals/run.sh show <case>`, then `evals/run.sh label <case> pass|fail`,
  which replaces that line. A case whose criteria changed has a stale label,
  left out until you label it again.
- **Cache**: model replies are kept in `.metrics/evals/`, keyed by a hash of
  their inputs, so a rerun calls no model for an unchanged case. The first run
  of all cases on a busy machine can take a long time. HTTP responses must report
  `finish_reason: stop`; truncated responses and responses without a completion
  reason fail before grading or caching. Older text-only cache entries are not
  reused because they do not prove completion.
- **Environment**: `EVALS_LABELS` (labels file), `EVALS_CACHE` (cache folder),
  and `EVALS_LLM_URL` (another OpenAI-compatible server on this machine;
  US-66 points it at the Rust `fake-judge` fixture). 
  For the frozen set, `EVALS_FROZEN` names another list (`off` turns it off) and `EVALS_CLAUDE` another agent program. Cache and label paths must be
  outside the careerbrew data root, including its plaintext output folders.
  Move any existing eval files outside the root before setting these paths.
  Case and skill files must also resolve within their own repository folders.
  The designated source directories must be real directories. A file symlink
  is allowed when its target stays in that file's repository folder.
- A missing model is an error that names the fix (for example
  `ollama pull <model>`, or a model you have for the `local` route).

### Native US-66 judge fixture (#303)

- **Hypothesis**: A loopback Rust fixture can replace the synthetic HTTP judge in isolation while preserving answer text, criterion grading and request logs The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-voice --test fake_judge` on US-66 answer, first-line criterion, extra message, PASS and FAIL requests (compare JSON responses and exact log bytes, ignoring ephemeral ports).
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The responses and exact request log in `crates/voice/tests/fake_judge.rs`
come from the Python fixture at 1c3718c4439ca235220f204453b908fc38e5e3c6.
Resource measurements wait for the hosted migration batch.

From the repo root run `cargo run --locked -p careerbrew-voice --bin fake-judge -- <port-file> <request-log>`
with fresh scratch paths. The process publishes its loopback port after binding.
Use synthetic prompts only. Stop the process after the story. The log contains
the request path, answer or judge kind, and model name. US-66 builds this fixture and waits for the child to exit before removing
its temporary files.

### Eval harness migration (#303, 2026-12-17)

- **Hypothesis**. Can the Rust harness catch the same invalid cases, skill declarations and incomplete replies while serving US-66? Compare the case documents, rejection points, response bodies, request logs and cache hits.
- **Measurement**. Run `heavy-run cargo test -p careerbrew-voice --test eval_cases --test fake_judge`, `heavy-run bash tests/e2e/us-66-llm-evals.sh` and `git ls-files '*.py' | wc -l`.
- **Success**. Preserve all assertions with zero extra model calls on a cache hit, zero accepted incomplete replies and zero differences in valid fixture responses or request logs. Remove four Python files from the 491 at 00a3c0297.
- **Pivot**. Keep the affected file on one missed control, response mismatch or failed story.
- **Anchor**. [McKeeman, 1998, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Native runner cutover prediction (#1803)

- **Hypothesis**: The Rust orchestration preserves the regression and owner reports when both runners use the same CLI fixtures and fake judge.
- **Measurement**: Run the hosted `checks` and `xtask` parts. The US-66 fake-judge story compares the full report from Rust with the pinned Python runner on the same fixtures.
- **Success**: 100% of the compared synthetic report rows agree and 1 Python eval entry point is removed.
- **Pivot**: Keep the original path if 1 report mismatch persists after 2 fixes or a synthetic data boundary fails.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### US-66 judge report (#2767)

The hosted record-steps job accepts the suite name `us66`.
It combines the runner from `ad7f8335` with the locked package from `58dc01c8` and current skills, cases and model settings.
It runs the fake judge twice with separate caches and checks that both reports match.

Run `gh workflow run ci.yml -R fyodoriv/careerbrew --ref <branch> -f part=record-steps -f suites=us66` after merging main.
Download the changed `us66.json` from the `step-answers` artifact to `crates/voice/tests/common/oracle/`.
The story checks both revision IDs and compares every report line before checking the case counts, calls and labels.
