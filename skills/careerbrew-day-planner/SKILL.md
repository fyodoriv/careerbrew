---
name: careerbrew-day-planner
description: Schedule tasks around meetings. Use when asked to "plan my day", "rank my tasks" or "what should I do next". Fit work into free time. Don't use to run the whole work day.
---

# Day planner

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

On weekends, plan only if asked. Use Outlook or ICS meetings, deadlines, impact, task size and promotion gaps. Adjust estimates by the user’s actual time ratio. For longer-term strategy use `careerbrew-job-hunt` or `careerbrew-work-companion`.

Morning:
1. `careerbrew day plan`, then `careerbrew report latest` (the run prints only its page path and one summary line). Read back the plan in one short list from its `done` lines: time block, task id, reason. Name meetings and focus minutes (the summary line).
2. If tasks were left out (a "No room today" next item), ask whether to split the biggest one, or move it to tomorrow.
3. If a calendar blocker appears, give the fix (store the ICS link with `careerbrew secret set`, or reconnect Outlook).

During the day, when asked "what next" (or when the watcher notifies):
1. `careerbrew day next`. Say the suggestion and its reason in two lines.
2. If the user picks something else, accept it; do not argue twice.
3. After a task ends: `careerbrew work done <id> <actual hours>`. That keeps calibration honest. It takes task ids only:
   - A `goal:*` study block has no done command. Do its step (`careerbrew teach next` names it); the block closes at its planned end.
   - A `gate:<project>:<gate>` block closes when the gate passes: `careerbrew work project gate <project> tool` or `questions` after the user says they did it, `careerbrew work project gate <project> links <ref>` after they say they read it, or a quiz with no miss (`careerbrew work project quiz <project> --asked <n> --missed 0`).

When the user asks why a suggestion ranks low, or whether careerbrew learns from their choices, run `careerbrew signals`: each line names a decision pattern and what it changes now (see docs/feedback-signals.md).

Rules: plan only inside work hours from settings.yaml; never add meetings; never invent tasks. Add one only after the user agrees: `careerbrew work task "<title>" --source agent --why "<what prompted it>"`. It is not in the plan yet: it waits in `careerbrew day inbox` until the owner accepts it (in the web app, or `careerbrew day accept <inbox id>` after the user says yes). Say that; then run `careerbrew day plan` again.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-day-planner/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
