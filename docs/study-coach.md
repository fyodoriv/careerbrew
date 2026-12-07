# Study coach: one study session on every `/work` run (US-125)

Date: 2026-12-03. The research and design behind the study coach (US-125). How to use it: [practice.md](practice.md#study-coach-us-125). Status: shipped the data, scheduler, predictor, metrics, CLI, skill and `/work` wiring; the web view comes next.

## The ask

Every `/work` run on a personal machine opens one study session for the job switch
(remote staff+ role). The session teaches on a cadence. Each turn:

1. explains one item briefly;
2. records a pre-registered predicted recall probability;
3. asks one question the owner answers in chat;
4. grades the answer, records the outcome, and updates the learner model and the teaching plan;
5. schedules the next review with FSRS.

The numbers must prove it works: calibration of the predictions, retention at review,
reviews per week, and minutes studied per work day.

## Research

### Scheduler: FSRS, behind a small adapter

- careerbrew already uses [py-fsrs](https://github.com/open-spaced-repetition/py-fsrs) (`fsrs>=6.3.2`) for flashcards (`src/careerbrew/tutor/cards.py`). We reuse it: no new dependency.
- FSRS models each item with difficulty, stability and retrievability (the DSR model). Ye, Su and Cao 2022, "A Stochastic Shortest Path Algorithm for Optimizing Spaced Repetition Scheduling" (KDD); Su et al. 2023 (IEEE TKDE).
- The open [srs-benchmark](https://github.com/open-spaced-repetition/srs-benchmark) compares FSRS, SM-2, HLR and neural models on Anki logs with log loss, AUC and binned RMSE ([summary](https://expertium.github.io/Benchmark.html)). FSRS beats SM-2 on log loss in nearly every collection. SuperMemo's authors dispute log loss as a scheduler metric; we report log loss **and** Brier **and** a calibration table, so no single metric decides.
- Anki ([fsrs4anki](https://github.com/open-spaced-repetition/fsrs4anki)) ships FSRS by default since 23.10; SuperMemo's SM-18/19 use the same two-component memory model (stability, retrievability) from Woźniak's work.
- Rust port [fsrs-rs](https://github.com/open-spaced-repetition/fsrs-rs) exists; the Rust migration can swap the adapter later.

Decision: `tutor/study.py` calls py-fsrs `Scheduler.review_card` and `get_card_retrievability`. Card items go through `cards.review`, so one FSRS state per card stays the single truth and `card-retention` counts study answers too.

### Learner model: knowledge tracing, kept small

- Bayesian Knowledge Tracing: Corbett and Anderson 1994, "Knowledge tracing: Modeling the acquisition of procedural knowledge" (UMUAI 4).
- Deep Knowledge Tracing: Piech et al. 2015 (NeurIPS). Needs far more data than one person makes; rejected.
- Half-life regression: Settles and Meeder 2016, "A Trainable Spaced Repetition Model for Language Learning" (ACL, [code](https://github.com/duolingo/halflife-regression)). A per-learner regression on history features; 45% less error than Leitner baselines.

Decision: a per-learner online logistic regression on top of FSRS, in the HLR spirit. Features: logit of the FSRS recall (or the item group's recall rate for a new item), the item's run of correct answers, and a lapse flag. Weights start at "trust FSRS" (p = FSRS recall) and move with each outcome (SGD, learning rate 0.05). The streak weight is the owner's own theory ("after 3 right answers, predict the 4th is right, even if the first was wrong"): the data sets how much it counts.

The FSRS-only probability is recorded beside the model's. The Brier skill score of the model against FSRS alone shows whether learning about the owner helps.

### How to teach: retrieval, spacing, interleaving, elaboration

- Retrieval practice beats rereading: Roediger and Karpicke 2006 (Psychological Science 17). Each turn asks before it shows.
- Desirable difficulties: Bjork 1994; Bjork and Bjork 2011. Spacing and interleaving feel harder and stick better.
- Dunlosky et al. 2013, "Improving Students' Learning With Effective Learning Techniques" (PSPI 14): practice testing and distributed practice rate high; elaborative interrogation and self-explanation rate moderate. The skill asks "why" after a correct answer.
- Confidence ratings and calibration: Brier 1950 (Monthly Weather Review); hypercorrection effect (Butterfield and Metcalfe 2001): a confident error, once corrected, sticks well, so the skill always explains confident errors.

### How Claude should tutor

- Anthropic's Learning mode ([Claude for Education, April 2025](https://www.anthropic.com/news/introducing-claude-for-education)) guides with Socratic questions instead of handing over answers. Claude Code has a Learning output style that leaves parts for the learner.
- careerbrew's own `careerbrew-teacher` and `careerbrew-interview-drill` skills already teach first and let the owner try before any solution. The new `careerbrew-study-coach` skill keeps that rule and adds the predict, ask, grade, record loop.

## Design

- Items: the owner's flashcards (every deck; read only, card content is not changed here) plus recruiter-screen prompts in `knowledge/study/screen.yaml` (pitch, why now, remote and time zone, scope, pay range). Screen prompts are graded on rubric lines, not on an exact answer.
- Groups and phases: `screen`, `behavioral`, `design`, `coding`. The phase comes from the job-search start (`careerbrew jobs search-start`): days 0 to 14 `screen-first` (the HR screen leaked hardest last time), days 15 to 49 `applying`, then `loops`. Each phase has a target mix; a group's weight grows with its error rate. The next group is the one furthest under its target this week.
- Within a group: due items first (FSRS), then new items, then the lowest recall.
- Storage under `tutor/` in the data root: `study-log.jsonl` (ask and answer rows), `study-model.json` (weights), `study-state.json` (FSRS state of screen items), `study-plan.json` (the teaching plan, rewritten after each answer). All go through `store`, so they are encrypted at rest.
- CLI: `careerbrew study next`, `careerbrew study answer`, `careerbrew study stats`. Personal-only, like `cards`.
- `/work`: `day run --json` gets `mode.study` on every personal machine. `/work` opens one study session (reused all day) that runs the skill on a cadence (default every 30 minutes).

## Pre-registration

- **Hypothesis**: the learner model predicts the owner's recall better than FSRS alone after 50 answers, and spaced review keeps retention at review at or above 0.80.
- **Measurement**: `careerbrew study stats --json` fields `brier`, `brier_fsrs`, `skill`, `retention_at_review`, `reviews_week`, `minutes_per_workday`; the code is tested by `tests/unit/test_study.py` and `tests/e2e/us-125-study-coach.sh` on hosted CI.
- **Success**: after 50 answered asks, `skill > 0` (model Brier below FSRS-only Brier) and `brier <= 0.20`; `retention_at_review >= 0.80`; `reviews_week >= 25`.
- **Pivot**: after 100 answered asks, `skill <= 0` → drop the learner model and use FSRS recall alone; `reviews_week < 10` for 2 weeks → the cadence is wrong, move study into the `jobs week` block instead.
- **Anchor**: Brier 1950; Settles and Meeder 2016; Ye et al. 2022; Roediger and Karpicke 2006; Dunlosky et al. 2013.
