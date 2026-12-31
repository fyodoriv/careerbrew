---
description: careerbrew's one main command - it reads this machine and your settings and runs the right tracks - corporate setup and the plugin work day, a job-switch study session while you look for a job, your indie projects, or learning a project (careerbrew-work-day, careerbrew-indie, careerbrew-corporate-setup, careerbrew-study-plan, careerbrew-learn-project skills)
allowed-tools: Bash(careerbrew:*), Bash(scripts/checkup.sh:*), Bash(NO_CACHE=1 scripts/checkup.sh:*), Bash(scripts/native.sh report:*), Bash(scripts/native.sh config), Bash(scripts/native.sh config set checkup_artifact_url:*), Bash(scripts/native.sh open:*), Bash(scripts/native.sh privacy scan:*), Bash(gh issue list:*), Bash(gh pr list:*), Bash(gh repo view:*)
---

`/work` (US-124) chooses tracks. For `/work app`, `/work checkup [full]` or `/work grind`, open the matching part in tracks.md.

Only on request run `careerbrew day start --go-back` for “go back” or `careerbrew day start --take-next-version` for “take the next version”. Show the result, reread this file and track skills, then stop.

Before work run `careerbrew day start --update-only --json --loaded-stamp 16e4edf02befb714:KEY` as loaded. Use one random KEY per chat, never session text or account names. Append `:UNIX_SECONDS` only for a host-supplied chat start time. Pass `--force` for `/work --force`.
If `--loaded-stamp` is unknown, run `careerbrew day start --update-only --force --json` once and retry the stamped call, then if still unknown say so, skip the brief and use the `Legacy` start below.
Otherwise start nothing without `start_tasks: true`. If `start_tasks` is false, stop. For a restart prompt say only “close this chat, open a new one, type /work” and stop. Only after “go on” retry with `--go-on` and the same key. Show configuration errors and next steps. Report `hold`, `kept` parts on their last version, `warning`, `fault` and `next_step`. On `updated: true`, reread `commands/work.md` and track skills from `careerbrew where` in this chat. Stop on missing files. Continue at the brief without another refresh.

Run `CAREERBREW_WORK_ARGS="$ARGUMENTS" careerbrew work brief` (US-3160). Put the words in single quotes, with each `'` written as `'\''`, so no word runs as shell. Relay notices and the token question once. Never copy daily checks into chat or logs. Run each once when `/work` starts (refresh, then brief). Reuse the refresh and `careerbrew day run --json` in tracks and skills. Reread the plan only on `updated: true` or a reported plan change.

Follow Start in `$(careerbrew where)/skills/careerbrew-work-day/tracks.md` and load each section as needed. Only `work-day` requires `careerbrew day run --json` once with the same arguments before its first step. Its text fields are your instructions.

For the `Legacy` start, read all of tracks.md, run `CAREERBREW_WORK_ARGS="$ARGUMENTS" careerbrew day run --json` and read its `mode` field. Use single quotes for the words as above.

## Both starts

In both modes, never pick tracks yourself. Follow each in order through `done_when`. Explain `mode.skipped` when asked. Pass remaining words unchanged to an explicit track. The words in `mode.pass_through` ("end of day", "review") go to each track that runs.

Read the plan's `growth` each run (US-133). `error`: say it. No `goal`: offer its `suggest` command once a day, in one line. With a goal, start the morning summary in three lines: `share.now` against `share.target`, the first of `tasks`, today's idea. For hidden tasks or ideas (no `title`), say `id` and `area`. Empty `tasks`: say no AI task is open. For the idea, run `careerbrew work growth --json` after `careerbrew day start` and read `idea.state`: `proposed today`, `already proposed today`, `three are waiting` or `none`. Work open tasks in `order`. Only the owner sets a goal or accepts a proposal.

**Lanes.** Launch the only standing session, `growth.lane` (today's AI lesson), as follows.

- When `state` is `open`, run `careerbrew work teacher` after the day plan. It handles one daily chat. Use it for `teach` or `lesson` too. Relay manual start commands or failures in one line and continue. Never start a second chat, answer inline or watch for replies.
- `lane` is `null`: no lesson. Say so briefly for `teach` or `lesson`.
- `state` is `done for today`: open no lane. Only the owner can raise the minutes: `careerbrew goals set`.
- Never block steps or deadlines. If the person or calendar names a deadline within 2 hours, open the lane after that work. Otherwise open it now.
- `moves` or `tasks` is empty: say there is none. `order` holds only the first five open tasks.

Report each track's result in one line before starting the next.

Record one result with `careerbrew work measure --record-start RESULT`. Use `opened` after a full work-day start opens the day, `failed` if it cannot open, and `other` for a plan or another track without a work-day start. A successful `day run --json` alone does not open the day.

| Track | Runs when | Skills |
|---|---|---|
| `corporate-setup` | corporate machine, no working company plugin | `skills/careerbrew-corporate-setup/SKILL.md`, `skills/careerbrew-corporate-plugin/SKILL.md` |
| `work-day` | corporate machine | `skills/careerbrew-work-day/SKILL.md`: one session per project, reused all day (`careerbrew work session open <project> --id <id>`) |
| `job-switch` | personal machine, a job search is active | `skills/careerbrew-switch-strategy/SKILL.md`, `skills/careerbrew-study-plan/SKILL.md`, `skills/careerbrew-interview-drill/SKILL.md` |
| `indie` | personal machine | `skills/careerbrew-indie/SKILL.md` |
| `learn` | only when asked: `/work learn <topic>` | `skills/careerbrew-learn-project/SKILL.md` |
| `plan` | personal machine with open issues in the configured plan or `/work plan <plan>` | `skills/careerbrew-work-plan/SKILL.md` |

At the start, do each safe setup repair without asking. On work machines follow `careerbrew-corporate-setup` even with a plugin. Fix only missing parts. Start the start step and all ready steps in the turn that asks. After each subtask give one line of goal status and start or name the next goal step. End with ranked next steps to approve or pick. If no owner action is needed, say so and name your next step. Do not invent an ask. Before returning, watch each external wait via monitor, scheduled wakeup or existing work-day loop with a recheck that covers it. Record new loops with `careerbrew day loop add`. Never duplicate timers. Report unwatched waits and why. Stop watching when work is done, blocked on the owner, or the work day ends.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.
