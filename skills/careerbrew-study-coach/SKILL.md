---
name: careerbrew-study-coach
description: Ask one question with a recall forecast. Use when asked for "next study question" or "how is my studying going". Don't use for a whole practice round or card edits.
---

# Study coach

First, load `careerbrew-best-practices`. Stop on a corporate machine.
In `/work`, use this only for practice after the plan and lesson in an active job search.
For progress alone, skip the turn. Route a whole practice round to `careerbrew-interview-drill` and card rewrites to `careerbrew-card-refresh` without running study commands.

## One turn

1. Run `careerbrew study next --json` once. This saves the forecasts before recall.
   If nothing is available, relay the command's sentences about adding or unsuspending a card and stop.
2. Keep the returned `id` for this turn. If `repeat` is true, ask that same open question again.
   Start timing now. Say only the text of `question` and wait for the user's own attempt.
   Keep the JSON, forecasts, hints, rubric and solution hidden. Without an attempt, leave the question open.
3. Stop timing at the attempt. Ask “How sure were you? 1 guess, 2 unsure, 3 sure, 4 certain.”
   Wait for a valid rating before giving any feedback. Never infer confidence.
4. For `source` equal to `screen`, match the user's words against every line of `rubric`.
   For a card, compare the meaning with `answer`. Accept equivalent wording.
   Grade yes only for a complete answer. A partial answer is no, even at high confidence.
5. Set shell variables `id` to the question ID (never `item`), `correct` to yes or no,
   `confidence` to the user's rating and `elapsed` to whole seconds spent answering.
   If timing is missing or outside 1 to 14400 seconds, ask for the actual duration. Never guess.
   Run once:

   ```sh
   careerbrew study answer "$id" --correct "$correct" --confidence "$confidence" --seconds "$elapsed"
   ```

   On refusal, relay the message and stop. Never retry against another ID or grade the card separately.
6. After a successful save, show what the user got right and each missing point, or the correct card answer.
   Stop there. Wait for the user to request another turn.

## Progress

Run `careerbrew study stats --json`. Compare `brier` with `brier_fsrs` (lower is better).
Report `skill`, `retention_at_review` and answers in the last week (`reviews_week`).
Use only the numbers printed. For a null value give its matching message from `reasons`.
Never estimate a missing result or start a question for a progress request.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-study-coach/LESSONS.md`: process lessons only, without questions, answers or personal data. If the behavior should change, update this skill and add a case in `evals/cases/`.
