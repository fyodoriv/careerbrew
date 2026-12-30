# Learn a project

Compare the attention needed for a [cited explanation](feature-inventory.md#project-explain) and [deeper codebase study](feature-inventory.md#learn) in the [ranked feature guide](features.md).

`careerbrew learn` keeps what you study about a project, what you get right, and what is
due next, so the knowledge lasts past one chat. The `careerbrew-learn-project` skill teaches; this
command keeps the state. Agents start it with `/work learn <repo or topic>`.

## Two depths

| Depth | When | What you get |
|---|---|---|
| Quick | "explain X", "the five-minute version" | one cited doc that passes `work project explain --check` (US-56); the `careerbrew-project-explainer` skill writes it |
| Deep | "teach me", "onboard me", "quiz me" | staged sources, cited concepts, a practice loop across days (US-80) |

## The deep loop

Export text files as UTF-8. Repository imports reject invalid text before saving it.

With `learn start --consume`, choose distinct labels. For example, use
`cpp` and `csharp`. Both `C++` and `C#` become `c`, so the import stops before writing either file.
Before removing an original, the command reads the saved copy and checks both
files against the imported bytes. If the copy is missing or damaged, keep the
original and import it under a new label.

`learn concepts` and `learn note` also check the source before removing it with
`--consume`. If it changed, review the retained file and import it again.
If the source disappeared, restore it before retrying.

If the old concepts YAML cannot be parsed or contains invalid UTF-8, the CLI and web action save it beside the deck as `concepts-YYYY-MM-DD-HHMMSS.yaml` before importing a valid replacement.
The message names the backup. JSON includes it in `backup`. Title comparison is unavailable for this import.
The answer log stays intact. If the backup fails or the name is taken, the import stops and keeps the input. Check the destination and retry. If a later write fails, the error names the backup.

```
careerbrew learn start <project> --repo PATH --doc "Design:$TMPDIR/design.md" --consume
careerbrew learn note <project> 01-core/queue.md --set FILE --consume
careerbrew learn concepts <project> concepts.yaml --consume
careerbrew learn next <project>            # pretest, teach, quiz, task, review, or retest
careerbrew learn answer <project> <concept> --result correct --confidence high --level apply
careerbrew learn status <project>          # known % per section, what is due, retest and calibration
careerbrew learn list
```

`learn next` picks, in this order: a due retest, a due spaced review, a pretest for an
untouched section, then the weakest section's next concept whose prerequisites are mastered.

- Use the level shown by `learn next`. A missing level earns no extra credit.
  Teach and quiz use the lowest question at or above the target, then fall back to the highest at apply or above.
  Mastery needs two correct answers including one at apply or higher.
  See `skipped` for open concepts and missing levels. When none can proceed, `build` asks for more questions.
  Add them and run `careerbrew learn concepts <project> concepts.yaml`.
  Existing mastery stays in place. Reviews and retests use the nearest question and credit its actual level.
- Keep the concept ID and title when rewording a prompt or adding a question.
  Case and spacing in the title do not matter. Change the title or ID for a new subject.
  Import lists affected concepts in `changed_titles` with `--json`. Restore the old title to count those answers again.
  Old answers stay in the log. Entries made before subject tracking still count by ID.
  A saved review or retest stays due when its answer history is missing.
- A missed retest or review takes mastery away. Only answers after the miss count again, and
  re-mastery schedules new retests.
- A card forgotten 8 times (a leech) is not suspended here: answering it again is the re-teach,
  and `learn answer` says to rewrite its note and questions.
- `status` lists as stale only sources that changed after they were taught, until the next
  `learn concepts` import. Re-importing concepts drops the retests of removed concepts.
- Before you import lessons, `learn start --repo` checks the repository documents.
  A file citation checks that file. A folder citation checks the files Git tracks in that folder.
  If Git cannot list any tracked files there, staging checks the repository documents.
  A trailing slash on the repository name alone also means the whole repository.
  An edit to an uncited README outside that folder leaves the lesson current.
  A whole-repository citation checks the repository documents, as does a repository
  with no citations of its own. A note citation alone does not narrow that check.
  If `concepts.yaml` cannot be read, staging skips cited file checks and keeps their saved baselines.
  Repair the file or import the deck again. Document checks still run for other repositories.
  Older lessons without a file baseline report a change once and explain why.
  Restaging keeps your answers, scores and review dates.

## Replay a PR

Start runs the tests before saving an exercise. An already passing suite or a failure
to run the tests leaves no exercise. Check requires the suite to pass, including the
specific test that failed at start. Skipping that test earns no credit.

Starting the same exercise resumes your checkout. To restart or replace a legacy task
without a recorded failure, move both the checkout and its sibling task file to a safe
location and run the same start command again.

`learn replay list <project>` lists the newest small squash-merged PRs (at most 12 files
and 500 changed lines) in the project's staged repo. `learn replay start <project> <pr>`
makes a shared clone at the PR's parent with only the PR's tests brought in; you make them
pass, and `learn replay check` grades it.
Start and measure require a failing run before the PR and a passing run on the PR in a separate temporary clone.
Start reports each stage on stderr. When pytest is missing, measure reports the missing dependency in the JSON `why` field.
If Python reports that pytest is missing, choose an interpreter with pytest using `--python PATH`. Start leaves no task.
A missing import can qualify. Check needs a passing suite including the test that first passed on the PR.
A 300-second timeout counts as a failed check. Measure reports the timeout and continues.
To restart an older task without this evidence, move both paths in the message aside and run start again. The PR title is the brief; the diff stays hidden.
Replay uses the Careerbrew checkout's interpreter when available, then tries each `python3` on PATH until one can run pytest.
Automatic selection skips the learned project's `.venv` and recognizes pytest installed with `pip install --user`.
If no interpreter qualifies, replay stops before cloning and shows an example path.
Use `--python PATH` to select an interpreter with pytest and the project's test dependencies.
Use an interpreter that imports code from the replay clone. An editable install
of the original checkout can make the tests pass without your changes.
Doing the real change is the strongest test of understanding: it is the `apply` and
`analyze` levels with the project's own grader.

`learn replay measure --repo PATH` uses the same interpreter order. It reports how many of the last 50 small PRs make a
runnable task: their tests fail before the PR and pass after it. Python tests only for now.

## Code tours

A tour is JSON with a staged `repo`, a `title`, and `steps` (`file`, `line`,
`description`, and an optional `concept`). `learn tour add` checks every file and line.
`learn tour export` writes a [CodeTour](https://github.com/microsoft/codetour) file to
`private/out/tours/`; open it in your editor with "CodeTour: Open Tour File" from the repo's
folder. A step whose concept you mastered asks you to predict instead of explaining
(fading worked examples, Renkl & Atkinson 2003). A maintainer runs `learn tour approve
--by NAME`; once a toured file changes after that commit, the export says so on step 1.
An untracked step makes the export stale even before an edit.
Step 1 names the file and says Git cannot check for changes.
It lists changes to tracked files separately.

## What it measures

| Number | Meaning | Why |
|---|---|---|
| `scheduled_share` | taught concepts with a spaced review scheduled | forgetting is steep without spacing (Cepeda et al. 2006) |
| `retest_retained_7d` | mastered concepts still right at +7 days | only a delayed test shows learning (Soderstrom & Bjork 2015) |
| `retention_7d` | FSRS reviews recalled in the last 7 days | the scheduler's own target |
| `brier` | gap between your confidence and your results (0 is perfect) | high-confidence errors are the ones to fix first (Butterfield & Metcalfe 2001) |
| known % per section | concepts mastered / concepts | coverage, not accuracy |

Mastered means two correct answers that were not low-confidence, one at Bloom `apply` or
higher. A Bayesian Knowledge Tracing model was tested against this rule before it shipped
and lost (the no-false-mastery check is in `crates/cbcli/tests/learn_rows.rs`).

The rest of the method, with sources, is in `skills/careerbrew-learn-project/references/pedagogy.md`.

## Where the data lives

Everything is under `private/learn/<project>/`, encrypted ([privacy.md](privacy.md)).
Nothing is written into the repo you learn. Learn cards have their own deck per project, so
they never mix with interview flashcards, and `learn` works on a corporate machine.
