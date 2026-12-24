---
description: careerbrew's one main command - it reads this machine and your settings and runs the right tracks - corporate setup and the plugin work day, a job-switch study session while you look for a job, your indie projects, or learning a project (careerbrew-work-day, careerbrew-indie, careerbrew-corporate-setup, careerbrew-study-plan, careerbrew-learn-project skills)
allowed-tools: Bash(uv run careerbrew:*), Bash(careerbrew:*), Bash(curl -sf -o /dev/null -m 3 http://127.0.0.1:8765/), Bash(curl -sf -o /dev/null -m 3 http://127.0.0.1:8080/), Bash(curl -sf -o /dev/null -m 3 http://127.0.0.1:8766/)
---

`/work` is careerbrew's one main command (US-124). It replaced the older indie, corporate and learn entry commands: each is now a track of `/work`. `/careerbrew` still starts the app; `/careerbrew-checkup` and `/careerbrew-grind` are for working on careerbrew itself.

Read `$(careerbrew where)/skills/careerbrew-work-day/tracks.md` and follow it: what each track does, starting with the work-day source refresh (`careerbrew day start --update-only --json`) before any plan. For `/work --force`, add `--force` to the update-only command. When that refresh returns `updated: true`, re-read this file, `tracks.md` and each track's skill before going on.

## Dashboards

On every `/work` run, on every machine, show three local pages before the first track. Check each with `curl -sf -o /dev/null -m 3 <url>`:

| Page | URL |
|---|---|
| Mac workload | `http://127.0.0.1:8765/` |
| Agent sessions | `http://127.0.0.1:8080/` |
| Agent message board | `http://127.0.0.1:8766/` |

- Give the links that answer in one line. In Orca, also open each one as a tab, unless `orca tab list` already shows it. Never open the user's own browser.
- For a page that does not answer, say so in one line and go on. It never blocks a step. The pages come from dotfiles: its `dashboards` setting turns them on, and its `mac-dashboards` skill reads and checks them. The board page runs only while the message board is on.
- The pages stay on this machine. Never publish, tunnel or screenshot-share them.

## Pick the tracks

Run `CAREERBREW_WORK_ARGS="$ARGUMENTS" careerbrew day run --json` and read its `mode` field. Put the words in single quotes, with each `'` written as `'\''`, so no word runs as shell. careerbrew decides it from this machine and your settings, so never pick tracks yourself:

- `mode.tracks`: the tracks to run, in order. Each has `why`, its `skills` (load each before the track's first step), its `start` command, and `done_when`.
- `mode.skipped`: the tracks that do not run here, each with why. Say them in one line when the owner asks why a track did not run.
- `$ARGUMENTS`: when its first word is a key of `mode.arguments` (`setup`, `work`, `job`, `study`, `interview`, `indie`, `learn`, `plan`, and the others listed), run only that track; the other words go to it (`/work learn <repo or topic>`). The words in `mode.pass_through` ("end of day", "review") go to each track that runs. Any track can be asked for by name on any machine, except that a corporate machine refuses `job-switch`, `indie` and `plan`. When `mode.refused` is set, say it in one line and run `mode.tracks`: a corporate machine never runs `job-switch` or `indie`.

Read `growth` from the same plan each run (US-133). `error`: say it. No `goal`: offer its `suggest` command once a day, in one line. With a goal, open the morning summary with three lines: `share.now` against `share.target`, the first of `tasks`, today's idea. A task or idea with no `title` is hidden from you: say its `id` and `area`. Empty `tasks`: say no AI task is open. For the idea, run `careerbrew work growth --json` after `careerbrew day start` and read `idea.state`: `proposed today`, `already proposed today`, `three are waiting` or `none`. Work the open tasks in `order`, first one first. Only the owner sets a goal or accepts a proposal.

**Lanes.** A lane is a standing session beside the day's work. The only one is `growth.lane`, the day's AI lesson. Only this paragraph says how to launch it.

- `state` is `open`: open it once, right after the day plan, with `lane.skill`, then go on without waiting for it. `$ARGUMENTS` with `teach` or `lesson` runs it now with `lane.start`.
- `lane` is `null`: there is no lesson. For `teach` or `lesson`, say so in one line.
- `state` is `done for today`: the minutes are used up, so stop. The person can raise them with their own `careerbrew goals set` command.
- It never blocks a step or a deadline. A deadline within 2 hours is one the person or the calendar step names: open the lane after that work. When nothing names one, open it now.
- `moves` or `tasks` is empty: say there is none. `order` holds only the first five open tasks.

Run the tracks one after another. Report each track's result in one line before the next starts.

| Track | Runs when | Skills |
|---|---|---|
| `corporate-setup` | corporate machine, no working company plugin | `skills/careerbrew-corporate-setup/SKILL.md`, `skills/careerbrew-corporate-plugin/SKILL.md` |
| `work-day` | corporate machine | `skills/careerbrew-work-day/SKILL.md`: one session per project, reused all day (`careerbrew work session open <project> --id <id>`) |
| `job-switch` | personal machine, a job search is active | `skills/careerbrew-switch-strategy/SKILL.md`, `skills/careerbrew-study-plan/SKILL.md`, `skills/careerbrew-interview-drill/SKILL.md` |
| `indie` | personal machine | `skills/careerbrew-indie/SKILL.md` |
| `learn` | only when asked: `/work learn <topic>` | `skills/careerbrew-learn-project/SKILL.md` |
| `plan` | only when asked, personal machine: `/work plan <plan>` | `skills/careerbrew-work-plan/SKILL.md` |

After each subtask, state the goal status in one line and start or name the next goal step. End an owner reply with ranked next steps they can approve or pick now. If no owner action is needed, say so and name the next autonomous step; do not invent an ask. Before ending a turn, watch each external wait with a real monitor, scheduled wakeup, or the existing work-day loop with a recheck that covers it. Record new loops with `careerbrew day loop add`; do not create a second work-day timer. If the host cannot register a watch, say the wait is unwatched and why. Stop watching when work is done, blocked on the owner, or the work day ends.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.
