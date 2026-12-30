---
description: careerbrew's one main command - it reads this machine and your settings and runs the right tracks - corporate setup and the plugin work day, a job-switch study session while you look for a job, your indie projects, or learning a project (careerbrew-work-day, careerbrew-indie, careerbrew-corporate-setup, careerbrew-study-plan, careerbrew-learn-project skills)
allowed-tools: Bash(careerbrew:*)
---

`/work` is careerbrew's one main command (US-124). It replaced the older indie, corporate and learn entry commands: each is now a track of `/work`. `/careerbrew` still starts the app; `/careerbrew-checkup` and `/careerbrew-grind` are for working on careerbrew itself.

Only when the person says “go back”, run `careerbrew day start --go-back`. Only for “take the next version”, run `careerbrew day start --take-next-version`. In either case show the result and stop. On an ordinary start, show the `hold` line if present. Never end a hold yourself.

Before reading any plan or starting any task, run `careerbrew day start --update-only --json --loaded-stamp 33946747fd5ce659:KEY` with the stamp from this loaded command. Replace KEY with a new random token once per chat and reuse it in that chat. Never use session text or an account name. If the host supplies this chat's start time, append it as `:UNIX_SECONDS`. Never guess it. For `/work --force`, add `--force`.
If the program does not recognize `--loaded-stamp`, run `careerbrew day start --update-only --force --json` once and retry the stamped call, and if the option is still unknown, say so and continue with `careerbrew day run`.
If `start_tasks` is false, stop. For a restart prompt, say only “close this chat, open a new one, type /work”. For a configuration error, show the warning and next step. Only for the answer “go on”, repeat the call with `--go-on` with the same key to accept the saved warning. Except for the older program above, start nothing without `start_tasks: true`. Name each part in `kept` that stayed on its last version. Report any `warning`, `fault` and `next_step`. Then read `$(careerbrew where)/skills/careerbrew-work-day/tracks.md` and follow it. After `updated: true`, re-read this file and the track skills before going on.

**One read each.** `tracks.md` and the track skills name the source refresh and `careerbrew day run --json` again: those are the same two reads, not new ones. Run each once when `/work` starts and use the answer you have. Read the plan again only after a refresh returns `updated: true`, or when a step says the plan changed.

## Pick the tracks

Run `CAREERBREW_WORK_ARGS="$ARGUMENTS" careerbrew day run --json` and read its `mode` field. Put the words in single quotes, with each `'` written as `'\''`, so no word runs as shell. careerbrew decides it from this machine and your settings, so never pick tracks yourself:

- `mode.tracks`: the tracks to run, in order. Each has `why`, its `skills` (load each before the track's first step), its `start` command, and `done_when`.
- `mode.skipped`: the tracks that do not run here, each with why. Say them in one line when the owner asks why a track did not run.
- `$ARGUMENTS`: when its first word is a key of `mode.arguments` (`setup`, `work`, `job`, `study`, `interview`, `indie`, `learn`, `plan`, and the others listed) or a track id, run only that track; the other words go to it (`/work learn <repo or topic>`). The words in `mode.pass_through` ("end of day", "review") go to each track that runs. Any track can be asked for by name on any machine, except that a corporate machine refuses `job-switch`, `indie` and `plan`. When `mode.refused` is set, say it in one line and run `mode.tracks`, which is empty for an unknown word: then start nothing. A corporate machine never runs `job-switch`, `indie` or `plan`.

Read `growth` from the same plan each run (US-133). `error`: say it. No `goal`: offer its `suggest` command once a day, in one line. With a goal, open the morning summary with three lines: `share.now` against `share.target`, the first of `tasks`, today's idea. A task or idea with no `title` is hidden from you: say its `id` and `area`. Empty `tasks`: say no AI task is open. For the idea, run `careerbrew work growth --json` after `careerbrew day start` and read `idea.state`: `proposed today`, `already proposed today`, `three are waiting` or `none`. Work the open tasks in `order`, first one first. Only the owner sets a goal or accepts a proposal.

**Lanes.** A lane is a standing session beside the day's work. The only one is `growth.lane`, the day's AI lesson. Only this paragraph says how to launch it.

- `state` is `open`: open it once, right after the day plan, with `lane.skill`, then go on without waiting for it. `$ARGUMENTS` with `teach` or `lesson` runs it now with `lane.start`.
- `lane` is `null`: there is no lesson. For `teach` or `lesson`, say so in one line.
- `state` is `done for today`: the minutes are used up, so stop. The person can raise them with their own `careerbrew goals set` command.
- It never blocks a step or a deadline. A deadline within 2 hours is one the person or the calendar step names: open the lane after that work. When nothing names one, open it now.
- `moves` or `tasks` is empty: say there is none. `order` holds only the first five open tasks.

Run the tracks one after another. Report each track's result in one line before the next starts.

Record one result with `careerbrew work measure --record-start RESULT`. Use `opened` after a full work-day start opens the day, `failed` if it cannot open, and `other` for a plan or another track without a work-day start. A successful `day run --json` alone does not open the day.

| Track | Runs when | Skills |
|---|---|---|
| `corporate-setup` | corporate machine, no working company plugin | `skills/careerbrew-corporate-setup/SKILL.md`, `skills/careerbrew-corporate-plugin/SKILL.md` |
| `work-day` | corporate machine | `skills/careerbrew-work-day/SKILL.md`: one session per project, reused all day (`careerbrew work session open <project> --id <id>`) |
| `job-switch` | personal machine, a job search is active | `skills/careerbrew-switch-strategy/SKILL.md`, `skills/careerbrew-study-plan/SKILL.md`, `skills/careerbrew-interview-drill/SKILL.md` |
| `indie` | personal machine | `skills/careerbrew-indie/SKILL.md` |
| `learn` | only when asked: `/work learn <topic>` | `skills/careerbrew-learn-project/SKILL.md` |
| `plan` | only when asked, personal machine: `/work plan <plan>` | `skills/careerbrew-work-plan/SKILL.md` |

At the start, do each safe setup repair without asking (a failed connector, a stopped local service), and start the start step and each ready step in the same turn that asks a question. After each subtask, state the goal status in one line and start or name the next goal step. End an owner reply with ranked next steps they can approve or pick now. If no owner action is needed, say so and name the next autonomous step; do not invent an ask. Before ending a turn, watch each external wait with a real monitor, scheduled wakeup, or the existing work-day loop with a recheck that covers it. Record new loops with `careerbrew day loop add`; do not create a second work-day timer. If the host cannot register a watch, say the wait is unwatched and why. Stop watching when work is done, blocked on the owner, or the work day ends.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.
