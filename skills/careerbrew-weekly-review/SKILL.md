---
name: careerbrew-weekly-review
description: Check outcomes against targets. Use when asked for a "weekly review" or "how am I doing". Explain what to keep, watch or change and propose memory edits for approval.
---

# Weekly review

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

Once a week, compare all outcomes with the pre-registered thresholds, explain KEEP, WATCH and PIVOT, and refit Want weights. Skip this review for a single drill or task.

1. `careerbrew review --html`, then `careerbrew report latest` (the run prints only its page path and one summary line). Show the table: metric, value, status, pivot action. KEEP and no-data metrics are `done` lines, PIVOT metrics are blockers, and WATCH metrics are next items.
2. For each PIVOT, propose the pivot action as one concrete task with a date. Never quietly lower a threshold. A threshold change is a separate, explicit decision with a reason in `private/goals.yaml`.
3. Job hunt: rebuild the strategy from the newest career-ops reports (`careerbrew jobs strategy`).
4. Work: compare promo coverage with last week (`gap_closure`). If flat, ask which competency the manager wants to see.
5. Propose memory and knowledge clean-ups in `private/memory/MEMORY.md` for the user to approve. Never rewrite silently.
6. Run `careerbrew backup create`.

Follow "Claim rules" in `careerbrew-best-practices` for every claim in a review, promotion or manager draft.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-weekly-review/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.

Team metrics (opt-in): if the user wants their team lead to see what careerbrew gains them, show the numbers first with `careerbrew metrics weekly --dry-run`, then `careerbrew config set metrics_share true` only after they agree. Only numbers leave, through agentbrew's `metrics share`; careerbrew sends nothing itself.
