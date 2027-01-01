# Study coach (US-130)

The coach asks one question at a time on a personal machine.
It records two predictions before you answer.
The first uses FSRS for reviewed items and the group's recent results for unseen items.
The second learns from your answers.
During an active job search, `/work` follows the plan and lesson with practice.
Use [the study coach](../skills/careerbrew-study-coach/SKILL.md) for one question with a forecast or `careerbrew-interview-drill` for a full round.
The coach waits for your answer, asks for confidence from 1 to 4 and records one grade against the question ID before showing what you missed.
`careerbrew jobs week` counts screen answers as drill time and card answers through card reviews. Do not log either by hand.
A partial answer counts as a miss. Ask “How is my studying going?” to see the recorded scores and reasons for any missing values.

## Prediction for #1783

- **Hypothesis**: Serializing answers and replaying the winning row prevents duplicate grades and reviews.
- **Measurement**: Hosted native-cli suite `study_coach` and `careerbrew study stats --json`.
- **Success**: 20 of 20 pairs give exactly 1 graded answer, and 20 card reviews in all. After 50 real answers, skill > 0, Brier <= 0.20 and retention at review >= 0.80.
- **Pivot**: Any 1 missed or duplicate grade or review requires a recovery change. If skill <= 0 after 100 real answers, use FSRS alone.
- **Anchor**: Brier 1950 and Ye, Su and Cao 2022.

## Choosing a question

Use the [practice commands](practice.md#study-coach-us-130).
You grade the answer. Give `--correct yes` when the answer meets every rubric line.
An unanswered question keeps its ID and both forecasts.
If its card is suspended or its item disappears, `study next` closes the question and asks a new one.
If nothing is available, the question stays open until a replacement is available.
Add a card or run `careerbrew cards unsuspend <id>`.
Closing a question leaves the schedule, model and answer count unchanged.
Without a search start date, the phase is null and the first mix guides selection.

| Days from start | Phase | Screen | Behavioral | Design | Coding |
|---|---|---:|---:|---:|---:|
| 0–14 | screen-first | 60% | 20% | 10% | 10% |
| 15–49 | applying | 30% | 20% | 30% | 20% |
| 50 onward | loops | 15% | 20% | 35% | 30% |

Misses in the last 30 days raise a group's target.
The largest gap between target and share in the past week gets priority.
Cards share the existing FSRS schedule. Screen prompts have their own FSRS state.

## Predicting recall

The group rate includes one extra success and one extra miss, so it starts at 50%.
The logistic model starts with weights [0, 1, 0, 0] for the intercept, log odds of recall, run of correct answers capped at three and scaled to one, and a miss after a success.
Each answer updates the weights with a learning rate of 0.05.

Brier is the mean squared distance between each forecast and its outcome (1 or 0).
Lower is better. Skill is one minus the model Brier divided by the FSRS Brier on the same answers.
Retention counts repeat attempts. Weekly volume counts answers in the last seven days.
Minutes per workday divides recorded weekday time by the ten weekdays in the last 14 days.
A missing measurement has a null value and a reason.

## Interruptions

The first saved answer wins.
The next study command that can write finishes that answer first, even if it then refuses the new request.
A refusal makes no further changes to study or card records.
Stats reads the record without taking a lock or repairing files.
If a file is damaged, restore the named file before trying again.
