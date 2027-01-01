# Practice: flashcards for interview knowledge

Compare flashcards, drills, coding exercises and interview prep checks in the [ranked feature guide](features.md).

## Study coach (US-130)

On a personal machine, run `careerbrew study next --json`.
Answer the question before checking the rubric or card.
Record the result with `careerbrew study answer s1 --correct yes --confidence 3 --seconds 60 --json`.
Use the ID from your question. Time is optional.
A miss gets “again”. A correct answer with confidence 1 or 2 gets “hard”, 3 gets “good” and 4 gets “easy”.
Run `careerbrew study stats --json` to compare your [recall forecasts](study-coach.md).

## Practice modes

- **Drill** (`careerbrew drill`): open questions graded with binary rubrics, for coding, system design and behavioural answers.
- **Cards** (`careerbrew cards`, web **Practice** view): short question and answer flashcards, for facts and concepts you must recall fast.

Both use spaced repetition. Cards come from your own decks (`careerbrew cards add`) and from imports (the Notion import fills the `notion` deck).

## Revisit a coding exercise

On desktop, [open the exercise in Interview Vim](work-desktop.md#interview-vim) in the app running /work.

Run `careerbrew exercises list --number 016`, or open `/exercises` on your signed-in local web server and enter 016.
Both show the prompt and starter without a saved answer or solution.
Use the exercise ID with `careerbrew exercises submit` to check your attempt.

Teach me brings a solved exercise back after four weeks.
After three failed attempts, solve it in Teach me or submit a passing solution with `exercises submit`.
The wait starts when your solution passes.
A later failed attempt on a pending retry starts the three-day retry wait again.
Each local day, it offers at most one solved exercise, the hardest one due on your goal's track.
If a try fails, you can keep working on the same exercise with a new hint.
When the editor reloads, Teach me restores unfinished work and hides drafts that match a previous passing answer.
Another comment or blank line does not make a passed answer new.
In a review, a draft shows only when you saved it after your last pass.
A pass or skip ends that day's review.
Each success extends the gap with the card scheduler.
Showing the solution still starts a three-day retry.

## How a session works

Practice and `careerbrew cards next` keep due reviews first.
For new cards, the teacher checks the current goal's topics against card topics and tags.
Matching cards come first, then the rest fill any open slots.
Without goal topics, the usual rotation stays the same.

1. Open **Practice** (or run `careerbrew cards review`).
2. Read the question and answer it from memory, out loud or on paper.
3. Press Space to see the answer.
4. Grade yourself with keys 1–4: again, hard, good, easy.
5. The next card appears. Due reviews come first, then new cards.

When two reviews overlap, the second waits for the first to save its schedule and log entry. The web app, CLI and Python share a lock on the folder that holds `card-state.json`. Each project deck has its own folder.

The **Progress** card shows three numbers: the topic of the open question, the reviews of the last 7 days and the next topic.
**All numbers** opens the rest, with the reviews of the last 4 weeks and the minutes per study day.
The page reads them from `/api/study`, which only reads your stored cards and reviews.

## The practices behind it

| Practice | What careerbrew does | Source |
|---|---|---|
| Retrieval practice | the answer stays hidden until you recall it | Roediger & Karpicke 2006 (`doi-roediger-karpicke-2006-test-enhanced`); Roediger & Butler 2011 |
| Spaced repetition | FSRS picks each card's next review from your grade | Cepeda et al. 2006 (`doi-cepeda-pashler-vul-wixted-rohrer-200`); ABC of FSRS (`github-abc-of-fsrs-open-spaced-repetitio`) |
| Interleaving | consecutive cards come from different topics | Rohrer & Taylor 2007 (`rohrer-taylor-2007-interleaving`) |
| Daily new-card limit | at most `cards_new_per_day` new cards a day (settings.yaml, default 20) | Anki Manual, Daily Limits (`anki-manual-daily-limits`) |
| Leech handling | a card you forget 8 times after you had learned it (failing while still learning does not count) is suspended until you rewrite it; after an unsuspend, the next warning comes after 4 more lapses | Anki Manual, Leeches (`anki-manual-leeches`) |
| Small cards | one fact per card; rewrite leeches smaller | Wozniak, Twenty rules (`wozniak-twenty-rules`) |

Full citations and URLs are in `knowledge/sources.yaml`.

"Today" (the daily new-card cap, reviewed today, the streak) is your local calendar day. A streak still counts yesterday until today ends.

In the terminal, type `q` (or press Ctrl-D) at any prompt to end a session.
A drill keeps completed grades and discards an unfinished answer. The CLI
shows the next review in your configured time zone. Practice uses the
browser's local date. The stored due time stays in UTC.

For an unknown interview loop, ask the agent to run
`careerbrew-company-research`. For local voice practice with `stt_model`,
check that the model file exists and `whisper-cli` is on PATH. A custom
`stt_command` takes precedence.
If the speech tool needs WAV, install ffmpeg to convert browser recordings (`brew install ffmpeg` on macOS).
Tools that read the original recording work without ffmpeg.

### Daily study time

Each activity needs at least ten minutes.
If your daily budget cannot fit all activities, they take turns by date.
For example, a 30-minute interview plan fits three ten-minute blocks.
Opening the plan again on the same date keeps the same selection.

### Explaining a lesson back in Teach me

A lesson asks you to explain the pattern in your own words before **I understand it**. careerbrew keeps that text: it is saved encrypted in `teach/explanations.jsonl` with the lesson's pattern and the time, and the teacher's reply says "Your explanation is saved." Nothing grades it yet; it stays for you, or a later judge check, to read back. **Not yet** saves no text.

### One short lesson a day

`careerbrew config set daily_lesson true` turns on Today, the daily command and the reminder. They are off by default.
An open growth lane in `/work` offers the same lesson by default. Run `careerbrew config set daily_lesson false` to stop it.
`careerbrew teach next --daily` shows the lesson of your local day, and Today shows the same one.
It takes the first of: a mistake of the last week, a due review card, the next lesson for your goal, a new card.
The pick stays for the whole day. A missed day is not kept, so lessons never pile up.
The day watcher reminds you once, when notifications are on, and waits for the end of quiet hours.
A work machine gets general engineering topics only: AI patterns and published cards, no job-hunt goal.
A card counts as published only when it is in the public cards and passes the publish check, whatever its deck is called.
`teach/daily.json` keeps the pick of the day.

### Finishing a step from an agent chat

`careerbrew teach next --json` gives the current step and its `id`.
`careerbrew teach complete <id> ... --seconds N` finishes it, so a whole session can happen in a chat.
Teach me and the command save one step at a time per data folder.
You can finish an open lesson or exercise even if another tab skips an approval or repeated mistake.
If a review falls due while you answer a card or drill, you can still finish that item once while it remains eligible.
Only finishing or skipping that same lesson or exercise makes its id expire.
You can still open Teach me while another tab saves.
If saving stays busy for 5 seconds, wait a moment and try again.
If another tab finished the step, Teach me shows the refusal and loads the current step automatically.
In the command, ask for the next step.
Time counts back at most 2 hours, to the last step with a valid timestamp, or to the first valid local time today, whichever is most recent.
The command records that exact credit. Time spent processing the answer adds no credit.
A skipped step earns no time, even if an older log recorded seconds for it.
A skipped lesson comes back tomorrow.
On a corporate machine, only the cards of the AI areas show.
The progress and the hours are the same as in Teach me on the web.

| Step | What to pass |
|---|---|
| lesson | `--confirm yes` with `--explain-file F`, or `--confirm not-yet` |
| exercise | `--code-file F` |
| card | `--rating again\|hard\|good\|easy` |
| drill | `--answer-file F --met id,id`, or `--skip` |

`-` reads standard input, for one file.
`--seconds` is the time you spent.
A second submission of a used id saves nothing and earns no extra time.
If a card falls due while you work, you can still submit the step offered when you started, including a card check or a résumé task.
For this, pass `--seconds`: the command finds your start time from it.
An exercise marked for retry still waits three days, even when you supply its id.
Agents pass your own answer and never answer for you.
Only you approve an agent's request.

### Drills in Teach me

A drill step shows a short lesson and a question.
You answer, then tick the points your answer covered.
The score is saved once, with your time.

- On a personal machine, a saved job-switch plan can name a drill for the week. Teach me offers it after the day's exercise, once that week.
- Without such a plan, and always on a corporate machine, Teach me offers at most one AI drill a week: first from the areas whose lesson you confirmed, then system design.
- A drill that does not fit the day's minutes comes first on the next study day.
- A corporate machine never reads a plan and only offers AI drills.

### Checking your own cards in Teach me

Teach me checks each card in your `mine` and `notion` decks once against its explanation before you memorise it. **Save my fix** updates the card in place by its id, so no second card is created and its review schedule stays. For a Notion card, the fix is also saved encrypted in `tutor/card-overrides.json` and reapplied when you re-import Notion; editing that card's answer in Notion replaces the local fix.

## Staff+ interview drills

The drill bank (`knowledge/topics.yaml`, run with `careerbrew drill next` or `careerbrew drill session`) covers the staff+ loop. Each round has a binary rubric in `knowledge/rubrics/`.

| Round | Items | Rubric | How it is built |
|---|---|---|---|
| System design at staff scope | 6 (`sd-staff-*`) | `staff-system-design`: scoping, numbers, design, trade-offs, 10x and migration, operations | one worked example (news feed), the same problem with steps faded twice, then new problems alone (`stage: worked`, `faded`, `solo`) |
| Staff behavioral signals | 5 (`beh-staff-*`) | `staff-behavioral`: scope, ambiguity, influence, multiplier, result, reflection | one prompt per signal |
| Project deep-dive | 3 (`deep-dive-*`) | `deep-dive`: context, architecture, decisions, own role, metrics, hindsight | overview, then decisions, then hindsight on the same project |
| Coding | the graded exercises in `knowledge/exercises/` | `coding` plus tests and a complexity check | timed, checked by running your code |
| **Total** | **14 new items, plus the coding exercises** | **3 new rubrics** | |

Why it is built this way. Each line is a rule in `knowledge/strategy.yaml` with its source:

| Rule | What you do | Source |
|---|---|---|
| `drill-retrieval` | answer before you see the model answer | Roediger & Karpicke 2006 |
| `drill-spacing` | reviews spread over days | Cepeda et al. 2006 |
| `drill-interleave` | the weekly plan rotates rounds and topics | Kornell & Bjork 2008 (categories); Rohrer & Taylor 2007 (choosing a method); Dunlosky et al. 2013 rate it moderate evidence |
| `drill-deliberate` | after due reviews, the next new drill comes from your weakest topic and is graded on binary criteria at once | Ericsson, Krampe & Tesch-Roemer 1993; Macnamara et al. 2014 (it explains part of skill, not all); Hattie & Timperley 2007 |
| `drill-fading` | system design goes worked, faded, then alone | Renkl & Atkinson 2003; Atkinson et al. 2000 |
| `weekly-calibration` | each week, compare your "ready" rating with your scored drills and mocks | Dunlosky & Rawson 2012 (overconfidence leads to less study; the weekly check is careerbrew's response, not their finding) |

### A weekly drill block

One week covers all three parts of the staff+ loop. Mix them across the week; do not do one part all week (`drill-interleave`).

| Day | Loop part | Drill | Command | Rule it uses |
|---|---|---|---|---|
| 1 | System design | one `sd-staff-*` item at your current stage (worked, faded or solo) | `careerbrew drill speak sd-staff-<id> --audio <file>` | `drill-fading` |
| 2 | Behavioral: scope and influence | one `beh-staff-*` item, answered out loud before you read the rubric | `careerbrew drill speak beh-staff-<id> --audio <file>` | `drill-retrieval` |
| 3 | Technical deep dive | one `deep-dive-*` item on your own project | `careerbrew drill speak deep-dive-<id> --audio <file>` | `drill-deliberate` |
| 4 | Mixed | due reviews first, then the weakest of the three parts | `careerbrew drill next` (one item) or `careerbrew drill session` (several) | `drill-spacing`, `drill-deliberate` |
| 5 | Check | compare your "ready" rating with the week's scores | `careerbrew drill progress` (scores per attempt in its chart) | `weekly-calibration` |

- Days 1 to 3 need an item of one part. `drill next` and `drill session` cannot pick one: they give due reviews first, then a new item in your weakest topic.
- Find the day's ids with `careerbrew drill list` (the first column).
- `drill speak` prints the question, then proposes a grade for your answer. Use `--text "<answer>"` when you have no microphone. If you pass both `--audio` and `--text`, the audio takes priority. The native CLI uses the same local speech settings and discards the temporary audio after each answer.
- The proposal is a keyword match: a cue you negate ("no edge case") does not count, and a hyphen matches a space. It still misses some paraphrases, so nothing is recorded until you check it: run the `drill answer` line it prints, with the criteria you really met. In the web app, tick them and press **Record grade**.
- To grade yourself, run `careerbrew drill answer <id> --met <criterion,ids>` instead.

Self-test methods (retrieval, spacing) rank highest in Dunlosky et al. 2013. `careerbrew jobs plan` (US-116) schedules these drills, timed mocks, and the weekly calibration over the 13-week search.

## The public study deck

Your private explanation takes priority even when a public card repeats your question exactly.
If an old skip covers both “B tree” and “B+ tree”, both stay private and show no answer hint.
Explaining one leaves the other in your private queue.
Private notes stay with the original question even if you reword it and add the other spelling later.
If an older link could mean either question, you see the notes on both. Both stay in the queue until you explain them separately.
Each new explanation gets its own ID. The older note stays in your library, and editing it does not assign it to either question.
A public card with the other spelling does not reopen a completed private question.
If a deck cannot be read during publication, the error names the file and hides private terms.

Every card can have a full explanation: the idea in plain words, how it works, an example, common mistakes, and what to say in the interview. Explanations live in `knowledge/cards/`, are public, and are shared by everyone who uses careerbrew; your own cards stay private and simply show the matching explanation. The link between your card and the public one is saved only in `private/`; the public files hold nothing from your cards. An older checkout held that link in the card files; careerbrew reads it once from the git history, so a card you learned does not return as new. A shallow clone has no such history, so there a linked public card can show as new. Questions that are personal (they name an employer or your own work) get an explanation too, but it is saved only in `private/` (encrypted) and never published. In the web app, open **Explanation** after you reveal the answer, or read a whole topic in **Library → Interview knowledge**.

The deck keeps improving: the `card-explainer` skill writes cards with `prompts/card-explainer.md`, `careerbrew cards publish` checks each card against the bar and for personal data, and `careerbrew cards explain-queue` brings cards back when the prompt improves, a card fails the bar, or learners keep grading it "again", or you report a problem with it ("Report a problem with this explanation" under every explanation in Practice and Library; reports stay in `private/`).

### Refresh every card

The `careerbrew-card-refresh` skill keeps the whole deck small and current: public and private cards alike. It checks each card against `prompts/card-rules.md` (five hard rules a script checks, and judgment rules with a source each: Wozniak's twenty rules, Matuschak, the Tech Interview Handbook, staff-engineer guides), then keeps, rewrites, merges, deletes, or adds cards.

- Run `scripts/card-refresh.sh check` for native review counts. Add `--list` for IDs and reasons. Exit 1 means cards need review. Exit 2 means the command could not read the inputs or options.
- Replace `check` with `export --deck public --needs` to print the cards that need work. The private deck contains personal text. Export it only to a trusted local destination. The reader never creates a missing key. Without `CAREERBREW_HOME`, it uses the default data folder. Run `check --help` for options. A numeric answer and its text form count as the same review.
- Run `scripts/card-refresh.sh apply --help` to see the plan options. A linked public deck file stops the plan before either deck changes.
- Use `reapply --dry-run` after an import to count cards to remove and rewrite. Run `reapply` to save only the changed decks. The native command refuses linked destinations or names that would select another file. It saves numbers and booleans as text and preserves the deck field order. For example, a private review plan with `answer: yes` saves the text `True`. Quote `"yes"` to keep the word. It stops before writing if `Mine.yaml` would overwrite `mine.yaml`.
- `scripts/card-refresh.sh check` ends with `rules <hash>: N change(s) needed`. The version still uses the full text of the rules file, including the original script name.
- `apply <plan> --dry-run --keep` validates a plan and prints counts per action; `apply <plan>` writes it.
- A rewrite or a merge target keeps its id, so its review history stays. A merged or deleted card stops being scheduled.
- A private card that a public card already answers is deleted, so you practise the refreshed public card. Your own stories stay private, shortened to a cue.
- Decisions on private cards are saved encrypted in `tutor/card-refresh.json`. After a Notion import, `reapply` puts them back.
- Changing `prompts/card-rules.md` sends every card back for review; the hosted checks fail until the public deck is reviewed again.

The Rust checks in `crates/tutor/tests/card_refresh.rs` run the native binary against a separate temporary vault for each test. US-125 checks a dry run, a merge, a personal card and re-import recovery. The public deck check reads the committed cards without changing them.
A plain `cargo test -p careerbrew-tutor` or `-p careerbrew-voice` needs the program first, or it fails or uses an old one: `cargo build --locked -p careerbrew-cli --bin careerbrew-native` (#2463).

### Company names in public cards

- `cards publish` refuses a card whose question asks why one company, when that company is not a sample in `knowledge/companies/`. The forms it checks: "Why do you want to join X?", "Why did you apply to X?", "Why are you interested in X?", and a whole question "Why X?".
- It also refuses a question that names a company from your application log, spelled as you logged it ("Linear" blocks "Linear", not "linear search"). This check runs only on your machine and prints no name. If the application log is unreadable, publish warns once and continues with the other checks. A missing log is normal on a new installation.
- Ask such a card as "Why this company?" instead.
- `cards public-check` (a gate step, native and Python alike) checks only the first rule, so it gives the same answer on every machine.
- Known limit: a whole question "Why Redux?" also counts as a company question; ask it as "Why use Redux?".

## Measures

- `careerbrew cards stats`: due now, new, reviewed today, 30-day retention, streak, leeches, per-topic counts.
- `retention` in `careerbrew review` counts card reviews and drill attempts. Target 0.8; below 0.6 the review says to shorten sessions.

### Concurrent card reviews (#1294)

- **Hypothesis**: Two reviews can read the same old state and replace each other's changes. Holding the same lock across the read, update and review log append will preserve both changes.
- **Measurement**: On hosted Linux, run `cargo test --locked -p careerbrew-tutor --test component concurrent_card_reviews`. Start 20 reviews together on a fresh deck in each of 50 rounds. Check each saved card and review row.
- **Success**: All 20 states and 20 matching reviews survive in 50 of 50 rounds.
- **Pivot**: If even 1 state is lost, stop and assess one state file per card.
- **Anchor**: Bernstein, Hadzilacos and Goodman (1987), [Concurrency Control and Recovery in Database Systems](https://www.microsoft.com/en-us/research/people/philbe/book/), chapter 2 on locking.

## Commands

| Task | Command |
|---|---|
| Review in the terminal | `careerbrew cards review [--count 20]` |
| See the queue | `careerbrew cards next [--json]` |
| Grade one card (agents) | `careerbrew cards grade <id> again\|hard\|good\|easy` |
| Add a card | `careerbrew cards add "question" "answer" --tags "System design"` |
| Stats | `careerbrew cards stats` |
| Bring a leech back | `careerbrew cards unsuspend <id>` |

Cards are personal-only: a corporate-role machine refuses them, like the rest of interview prep.

## The AI engineering track

Add the topic `ai engineering` to a goal and careerbrew teaches AI engineering first:

```
careerbrew goals set "AI Engineer" --kind job-search --topics "ai engineering" --date <YYYY-MM-DD>
```

Only you can set goals.
The topic works with the job-search, interview, learn and custom kinds.
A goal without it keeps the usual order, and never offers these exercises.

With the topic set:

- Teach me and `careerbrew teach next` give these patterns first, in this order: `python for ai work`, `calling a model`, `prompts and context`, `search and retrieval`, `evals`, `agents and tools`, `safety`, `cost speed and logs`, `how models work`. The classic patterns follow.
- After each exercise you solve, Teach me shows one new flashcard from an area whose lesson you confirmed. The area you just practiced comes first. A second card follows where the area has at least as many unseen cards as unsolved exercises, so all its cards are out by its last exercise. System design cards open with your first finished design drill, or after the last lesson. The daily new-card limit still applies.
- `careerbrew drill next` picks new items from `llm system design`, `ai debugging` and `ai project deep-dive` first, after due reviews.
- The default card topics include `ai engineering`.

The track has 52 exercises (ids 201 to 252) in `knowledge/exercises/`.
They use only the Python standard library, with no network or model call.
A lesson can carry up to two `guides` (`title` and an `https://` `url`), shown as "Read more" links under the lesson.
The native exercise reference runner covers only the classic curriculum, so `careerbrew exercises check` checks these solutions in Python.

## Coding exercise checks

`careerbrew exercises check` validates reference solutions and their scaling.
Practice runs your own Python: the checkout's `.venv`, else `python3` from `PATH`.
With neither, the command says to install Python 3.
Python 3.9, the system Python of macOS, is enough: the runner leaves annotations such as `dict | None` unevaluated.
A run that prints more than 4 MB ends at once with "too much output".
The runner program is `crates/exercises/src/harness.txt`; Python reads the same file.
The growth estimate uses the lowest of five CPU timings at each input size: a busy machine only adds time.
The runner times each size once, then each size again, so a slow spell reaches all sizes and not one.
A scaling row still shows the median as `ms`, and all timings as `runs`.
A count of executed lines cannot replace the timings: it does not see the work inside `max()`, `list.remove()` or `in`.
A failed scaling run now names the observed failure: wall timeout, signal exit,
nonzero exit, malformed result, scale execution error, or numeric growth rejection.
The diagnostic includes the test/scale stage, observed exit code or signal, and
configured wall, CPU, and memory limits. SIGKILL alone does not establish CPU
exhaustion or an out-of-memory cause. A configured memory limit is not proof that
the operating system enforced it.

These diagnostics do not change scaling thresholds, timing, or verdicts. They
exclude child output and exception text. Existing learner error fields stay
available. The check validates every exercise on each run. Old saved passes are not
reused because validation and runtime inputs are not fully bound.

For `last-stone-weight`, the grader fits CPU time across five sizes from 1,000
to 100,000 stones. The wider range reduces the effect of a single slow timing
on the fitted slope. The limit for an O(n log n) solution is 1.6.
A quadratic solution whose extra work is only list shifts (`list.pop(0)`, then
`bisect.insort`) can still pass on a fast machine. Its shifts copy memory so fast
that a hosted Linux runner measured a slope of 1.59 (#900). A quadratic that scans
the list each round fails at the CPU limit.

For `longest-consecutive-sequence`, the grader uses five sizes from 2,000
to 200,000 numbers. This gives a slow final sample less weight in the fit.
The O(n) slope limit stays at 1.5.

Exercise 052 times the search on fresh balanced trees. Each timed batch uses up
to two trees so setup fits the CPU budget. The timer excludes disposal of the previous batch. Once the largest search takes at
least 1 ms of CPU time, its growth must meet the logarithmic limit. Other
exercises use the default 50 ms floor unless they declare their own.

### Checking the interview guide

Expect one gap per task, one history for common spellings, no saved run on a
bad confirmation, and a source for every tip and trap. Unknown interview goals
must identify the shared default. Run the native `owner_rules`, `step_rust19`,
`step_map_d_more` and `step_map_d_final` suites
in CI. Revisit matching or grouping on any failure. See #757–#760 and #783.

The check asks once per step and shows one readiness gap per topic.
Repeated rounds still count toward the score. Equal weights follow loop order.
A changed process comes first. Confirm only manual IDs from the checklist.
The CLI lists valid IDs on error and leaves history unchanged. The check
saves new results under the researched name, including runs started by alias.
Older files saved under other spellings stay in place. Goals label an
unresearched target as a shared default loop.

### Drill grading checks

We expect one review per confirmed voice grade, at least a day before a good
drill repeats, and the same readiness in progress and history. The JSON rubric
must support grading with spaced IDs. Run `scripts/native-suites.sh run port_drill_focus`
in CI. Revisit the scheduler or topic selection on any failure.
See the staff loop above and issues #771, #772, #774 and #775.

Set `target_level` to `staff` or `principal` to include staff design,
staff behavioral and project deep-dive in the drill rotation, progress
and job-search gates. New history points use the target at grading time.
Drills skip short learning steps. Flashcards keep them.
`drill next --json` lists criterion IDs and text. Check a voice proposal
before using `drill answer` once, for example with `--met "clarify, approach"`.
The native tutor also skips short steps when grading a spoken answer.
A hard first drill waits at least a day, even when a hard flashcard
would return in minutes.

The tutor comparison uses a named synthetic plugin. Its lock entry needs
the plugin name so the settings lookup can resolve the target level.

### Daily practice regression checks

Prediction for #761, #773, #777 and #778. The guide should direct users to the
loop builder. Review days should match the local calendar. Quitting should
discard the unfinished question. Voice setup should identify the missing part.
Run `scripts/check.sh` on hosted CI. Expect zero wrong days or setup hints,
zero attempts from quits and one shared skill name. Revisit the prompt and
display logic if any case fails. See US-05, US-17 and US-39.

### Native source checks (#303)

- **Hypothesis**: The Rust source checker will preserve missing citation errors, company loop validation and date warnings in source order. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test check_sources` on public base knowledge and synthetic fixtures including optional data, stale dates, missing files, unknown references and incomplete interview steps.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/check-sources.py`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

The migration check `cargo run -p careerbrew-xtask --bin check-sources`
reports missing sources and unknown interview steps. It warns when a
source was last checked more than 180 days ago. Set
`CAREERBREW_EXTRA_KNOWLEDGE=0` to check only the public base set.

### Card refresh test migration (#303)

- **Hypothesis**: Rust can verify the same refresh decisions and encrypted history through the real command and detect drift after a synthetic re-import.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-tutor --test card_refresh`, `heavy-run bash tests/e2e/us-125-card-refresh.sh` and `git ls-files '*.py' | wc -l`.
- **Success**: Cover all nine unit cases and all five story stages. Retain all four hard-rule refusals. Require zero unintended writes on a rejected plan or dry run, zero lost reviews after a rewrite and zero plaintext canaries in the ledger. Remove two Python files (461 to 459 at `823d511f4`).
- **Pivot**: Retain the affected Python check on one missed rejection, changed outcome, leaked canary, lost review or unexpected write.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998). The reference is the US-125 story and refresh tests at `823d511f4` (2026).
