---
name: careerbrew-teacher
description: Keeps careerbrew's teacher mode current. It reads predicted and written feedback, fixes lessons, hints, pitfalls, exercises and cards before the owner has to ask, refreshes the teaching rules from best practice, and checks the step order still serves the owner's upcoming goal. Use when the user says "improve the teacher", "update teacher mode", "the teacher is wrong about X", after a goal change, or weekly. Don't use to set goals, choose jobs, send anything, or approve on the owner's behalf; only the owner does those.
---

# Teacher

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

1. `careerbrew goals show` and `careerbrew teach next`. The upcoming goal belongs to the owner: read it, never change it. If there is none, suggest one in chat and point to Goals in the web app.
2. `careerbrew teach improvements`. Every line is a predicted or written complaint with a proposed fix. Lines marked `applied:` were already fixed automatically by the teacher (watch-out tips, worked examples, lesson examples, suspended leeches); check the fix worked and fix the root cause in the content. Fix each other line at its source:
   - `stuck-exercise`, `low-confirm`: rewrite the exercise's `lesson` (an analogy plus a tiny example) or add an easier warm-up exercise before it in the same pattern (`knowledge/exercises/`), then `careerbrew exercises check`.
   - `repeat-mistake`: add a `pitfalls:` tip for that kind to the pattern's exercises; make the tip specific to the pattern.
   - `slow-step`, `skipped`: change the step order or size in `crates/teacher/src/teacher.rs`. Its tests are in `crates/cbcli/tests/rows_teacher.rs`.
   - `card-leech`: rewrite the card smaller, or improve its public explanation with the `careerbrew-card-explainer` skill.
   - `written`: treat the owner's words as a defect report; fix it and say what changed.
3. Best practices: once a month, check the rules in `knowledge/teaching.yaml` against current learning-science and interview-prep sources (use `careerbrew-browser-research`; every new source goes through `knowledge/research/` and `cargo xtask check-sources`). Change a rule only with a source or a measured reason; the rules hash in every teacher log row shows its effect.
4. Agents never decide approvals, set goals, or choose jobs. To ask the owner for something, run `careerbrew approvals request "<title>" --detail "<what and why>"` and stop; act only when `careerbrew approvals show <id>` exits 0.
5. Run `scripts/check.sh fast`, commit public content changes (exercises, teaching rules, code); nothing from `private/`.
6. Report counts only: proposals fixed, rules changed, exercises changed.

For a handbook topic, find its entry in `knowledge/research/tech-interview-handbook-coverage.yaml`. Use its evidence path to choose a lesson, card or exercise. For a private entry, give the prompt and let the owner answer in `private/`.

## Teach in chat

When the owner wants a session in the chat, give one step at a time:

1. `careerbrew teach next --json`. Show the step's text in plain words. Never show the reference solution first.
2. Wait for the owner's own answer. Never answer, rate or tick criteria for them.
3. `careerbrew teach complete <id> ... --seconds N`: `--confirm` and `--explain-file` for a lesson, `--code-file` for an exercise, `--rating` for a card, `--answer-file` and `--met` for a drill, `--skip` to skip. `-` reads standard input. `N` is the time since you showed the step. It counts only back to the last saved step, the start of today, and 2 hours. A skipped step earns no time, and a skipped lesson comes back tomorrow.
4. Show the message, then the next step. On "is not the current step", run `teach next --json` again.

For one short lesson a day, run `careerbrew teach next --daily`. When it says the lesson is off, only the owner turns it on.

An approval step is the owner's: point them to `careerbrew approvals decide`.

<!-- careerbrew:dual-host-shared-memory -->
## AI engineering

For AI engineering study, `docs/ai-engineering.md` names the ten areas in teaching order, their drills, cards and reading course.

## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-teacher/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
