---
name: careerbrew-work-plan
description: Runs the plan track of careerbrew's `/work` - this session coordinates a multi-repo plan with one Orca worker per agent host (Claude, Codex, Kimi). Picks ready tasks from the plan, launches each worker with `orca worktree create --agent <host>`, checks each worker is live, reviews each green worker PR, merges it, and reports twice a day. Workers stop at a green PR and never merge. Use when the user says "/work plan", "run the plan with workers", "launch a worker per host", or "keep the plan moving". Don't use for the employer's work day (use careerbrew-work-day), for income bets (use careerbrew-indie), or to merge a PR whose checks are not green.
---

# The plan track of `/work`

First, load `careerbrew-best-practices` (privacy, machine role, never send, measure, iterate).

This session is the **coordinator**. Workers do the tasks. Only the coordinator merges.

## 0. Check the machine

Run `careerbrew day run --json` first. When `mode.refused` is set (a corporate machine refuses `plan`), say that line, launch no worker, and run the tracks in `mode.tracks` instead.

## 1. Read the plan

1. Take the plan from `$ARGUMENTS`: a plan page, a plan file, or a repo with a task backend. With none, ask the owner once which plan to run.
2. List the plan's ready tasks: open, unassigned, not labelled `blocked`, and whose stream or milestone the plan says can start. Read each repo's task backend (`AGENTS.md` names it); for GitHub issues: `gh issue list --label tasks.md --state open`.
3. Order them: careerbrew tasks first while a job search is near (`careerbrew jobs week` shows it), then by priority label.
4. Run `scripts/open-work.sh` (or the repo's open-work check) in each repo first. A worker's open PR is continued, never started again.

## 2. Pick one task per host

- **Claude**: the most important task, often careerbrew work. The coordinator may do it itself.
- **Codex**: deep tasks (gates, judges, migrations). Pass `--model` and `--effort` when the owner set them.
- **Kimi**: small, well-scoped tasks. Launch it through Orca directly (`--agent kimi`), with nothing in between. Skip Kimi when its quota shows under 10% left (`kimi-usage` or the host's usage page); say so in the report.
- One worker per host at a time. Check which agents Orca knows: `orca agent installed --json`.

## 3. Launch and check each worker

```
orca worktree create --name <host>-<issue> --repo path:<repo> --agent <host> \
  [--model <id> --effort <level>] --issue <N> --base-branch origin/main --prompt "<prompt>" --json
```

The prompt names: the tasks in order; claim each issue; one PR per issue with the issue's Hypothesis, Measurement, Success and Pivot in the body; run only affected tests locally (hosted CI is the full gate); stop at a green PR and comment "ready for coordinator"; never merge; never bypass a hook or leak gate; write a blocker as a PR or issue comment and stop.

Before launch, check that every file the prompt names exists on the base branch (`git ls-tree origin/main <path>`): a worker told to read a missing file stops and waits.

A launch is live only when `orca agent list --json` shows that agent `working` in that worktree. Quote the line. A created worktree alone is not proof.

## 4. Review and merge

- Watch each worker PR's checks with a real watch, not a status nudge. A red check: read its log, then send the worker the exact failing line (`orca` terminal send, or a PR comment).
- A green PR: review the diff against its issue. Merge when the checks are green and the review is clean; otherwise comment what to change.
- After a merge, give that host its next ready task (step 2).

## 5. Report

Report at the owner's report times (default 9 am and 6 pm). One table: host, task, PR, state (working, green, merged, blocked), and what the owner must do, if anything. Keep the owner's time small (about 30 minutes a day): batch every ask into one list.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-work-plan/LESSONS.md`: what worked, what failed, and why.
