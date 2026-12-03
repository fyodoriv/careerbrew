---
name: careerbrew-study-coach
description: Runs the study session that every `/work` run keeps open on a personal machine for the job switch (US-125). Each turn it records a predicted recall probability, teaches one short lesson, asks one question the owner answers in chat, grades the answer, and records it so FSRS schedules the next review and the learner model and teaching plan update. Use when `/work` opens its study session (`mode.study.runs`), or when the owner says "teach me something", "quiz me", "next study question", "how is my studying going", or "study stats". Don't use to drill one coding problem end to end (use careerbrew-interview-drill), to plan study hours (use careerbrew-study-plan), or to write or rewrite cards (that is the card-refresh work).
---

# Study coach

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

One question at a time, on a cadence, while the owner works. The goal: a remote staff+ job. The HR screen leaked hardest last time, so screen practice (pitch, why now, scope, remote, pay range) comes first; then system design, coding and behavioral, as the plan's phase says.

## One turn

1. **Predict first.** Run `careerbrew study next --json`. It records the predicted recall (`p`) and FSRS's own (`p_fsrs`) before the owner sees anything. Never change a prediction after the answer. If `repeat` is true, the last question is still open: ask it again.
2. **Teach briefly.** Say the `explain` lesson in two or three short sentences (for a card, a one-line hint of the idea, never the answer). Skip it when the item was answered before (`answers_before > 0`): retrieval comes before review.
3. **Ask one question.** Say the `question` and nothing else. Note the time. Let the owner try first; never give the answer before they do (Learning mode: guide, do not tell).
4. **Grade with evidence.**
   - Screen item: check each `rubric` line and quote the words that meet it. Correct only when every line is met.
   - Card item: compare with `answer`. Correct when the key idea is there, in any words.
   - Ask the owner how sure they were: 1 guess, 2 unsure, 3 sure, 4 certain.
5. **Record it.** `careerbrew study answer <id> --correct yes|no --confidence <1-4> --seconds <N>`. It schedules the next review with FSRS, updates the learner model, and rewrites the teaching plan.
6. **Close the loop.** Show the right answer or the missing rubric lines. After a confident miss (confidence 3 or 4, wrong), explain why the answer is right: those errors stick best once corrected. After a right answer, ask one "why does that work?" follow-up (elaboration); it is not graded.
7. **Wait.** The next turn starts after `mode.study.cadence_minutes` (30) minutes, or at once when the owner asks.

## Numbers

`careerbrew study stats` (add `--json` for the fields) shows:

- calibration: Brier score and log loss of the predictions, the same for FSRS alone, the skill score (above 0 means the learner model beats FSRS alone), and a table of predicted against observed by bin;
- retention at review, answers this week, minutes per work day;
- theories with predicted and observed rates: a run of 3 right answers predicts a 4th, a lapse lowers recall, unsure right answers fade faster;
- the plan: phase, target mix per group, and the next group.

At the end of the work day, report these in three lines. Card answers also count in `careerbrew jobs metric card-retention`.

## Rules

- **Grade honestly.** A half answer is wrong. Never round up to keep a streak.
- **One question per turn.** Never batch questions; never ask during a track's own ask.
- **Never edit cards** or `knowledge/study/screen.yaml` here; note a bad item in `LESSONS.md`.
- **Personal machine only.** The commands refuse on a corporate machine.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

At the end of each study day, add one line to `skills/careerbrew-study-coach/LESSONS.md`: answers, Brier against FSRS alone, and one item that was unclear (its id only, never the owner's answer). If the behavior should change, update this skill and add a case in `evals/cases/`.
