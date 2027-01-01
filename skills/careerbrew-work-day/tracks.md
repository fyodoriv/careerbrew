# The tracks of `/work`

## Start

Every track follows the one-panel rule in [Dashboards](#dashboards).

On a plain personal start, the brief can add a configured plan after study.
Set `CAREERBREW_WORK_LEGACY=1` to use the full plan instead.
Reuse the full plan if already read at this start with the same arguments.
Read it again only after an update or a change to the plan.
Outside `work-day`, fetch missing details only when needed.
Use the growth and Lanes rules in `commands/work.md` with the growth report when indicated.

- `mode.tracks`: the tracks to run, in order. Each has `why`, its `skills` (load each before the track's first step), its `start` command, and `done_when`.
- `mode.skipped`: the tracks that do not run here, each with why. Say them in one line when the owner asks why a track did not run.
- `$ARGUMENTS`: when its first word is a key of `mode.arguments` (`work`, `job`, `study`, `interview`, `indie`, `learn`, `plan`, and the others listed) or a selectable track id, run only that track; the other words go to it (`/work learn <repo or topic>`). The words in `mode.pass_through` ("end of day", "review") go to each track that runs. Only the automatic repair track cannot be requested by name. Other tracks can be requested on any machine, except that a corporate machine refuses `job-switch`, `indie` and `plan`. When `mode.refused` is set, say it in one line and run `mode.tracks`, which is empty for an unknown word: then start nothing. A corporate machine never runs `job-switch`, `indie` or `plan`.

`commands/work.md` follows the brief in planner order (US-124). The brief counts as the plan read except for `work-day`. Before its first step read `careerbrew day run --json` once with the same arguments. Its text fields are your instructions. A track ends when its `done_when` line holds.

On a work machine the brief handles the four daily checks. Never rerun them in chat or copy results into a report, log, issue or board. Only the owner decides what leaves. Relay the compatibility line once if present and continue the normal start. If the brief asks for a token, relay that question once. Do not ask for a value or repeat a finished step.

## Dashboards

A start shows one page at most: the Careerbrew panel.

On Claude Code Desktop, Codex Desktop and Orca, read `docs/work-desktop.md` in the Careerbrew checkout after the brief. Then run this once per coordinator:

```sh
node "$(careerbrew where)/web/src/desktop/work.ts" start
```

- The panel is one app with Today, Jobs and Practice. Show it in this app's own browser pane. The `/careerbrew` step and `/work app` use the same panel: do not start it again.
- When its tab is open, reuse it and do not repeat its address in chat: a sent local address can open a second tab.
- The owner uses one of these apps at a time. Never start another app or a browser for this. Keep controls and sign-in here. Switch apps only when the owner clicks an existing worker.
- Follow the guide for sign-in. A panel failure never blocks work and never falls back to another browser: say so in one line.
- Open nothing else unasked: no Chrome or other outside browser, no dashboard tab, no day or report page. Run `careerbrew open` only when the owner asks for that page.
- In chat, give decisions and blockers first. Do not repeat the panel's task list or list its workers. Replies and approvals stay in the session that asked.
- Every `/work` coordinator registers each child worker with `work.ts track` and removes it with `work.ts end`, as the guide shows.
- Every coding exercise uses Interview Vim in this same app. Give one ready command when the owner must run it.
- On a work machine, never run a job or personal query to fill the panel.
- Outside these apps, start no panel. Give paths and links, and open one only when asked.

### Machine pages, on request

Only when the owner asks for the dashboards, show these local pages. An open port proves nothing: any server can hold it. So link a page only when it passes every proof in its row.

| Page | URL | Proof, after `dotfiles-mac-dashboard check` |
|---|---|---|
| Mac workload | `http://127.0.0.1:8765/` | `check` does not name `mac-dashboard` |
| Agent sessions | `http://127.0.0.1:8080/` | `check` does not name `agentsview`, and `curl -sf -m 10 http://127.0.0.1:8080/api/v1/sync/status` returns JSON with `startup_pending` |
| Agent message board | `http://127.0.0.1:8766/` | `agent-board status --json` says `on`, `check` does not name `agent-board`, and `curl -sf -m 10 http://127.0.0.1:8766/api/board` returns JSON with `schemaVersion` |

- Run `dotfiles-mac-dashboard check` once. It prints `all dashboards answer`, or `down:` with the names that failed. It can take 30 seconds on a busy Mac.
- When `dotfiles-mac-dashboard` is not installed, show no dashboard link. Say in one line that the pages are not set up here.
- Give the links that passed in one line. Open one as a tab in this app only when the owner asks, and reuse a tab that shows it. Never open the user's own browser.
- For a page that failed, say so in one line and go on. It never blocks a step. The pages come from dotfiles: its `dashboards` setting turns them on, and its `mac-dashboards` skill reads and checks them.
- The pages stay on this machine. Never publish, tunnel or screenshot-share them.

## `corporate-setup`

When: corporate machine with no working company plugin.

Follow `docs/corporate-machine.md`. Load `skills/careerbrew-corporate-setup/SKILL.md` for the role, tokens and pairing, and `skills/careerbrew-corporate-plugin/SKILL.md` for the plugin. Start with `careerbrew machine ready` as the baseline; the track ends when its summary line says `corporate readiness: N/N` (failed checks and their fixes: `careerbrew report latest`). Never ask for a token in chat: give the owner just the first missing `careerbrew secret set` command to run in their terminal. Never push from this machine, and never put company content in the careerbrew repo. Report the before and after readiness counts, each FAIL you fixed, and what the owner still has to type.

## `work-day`

When: corporate machine.

Load `$(careerbrew where)/skills/careerbrew-work-day/SKILL.md` and follow it. `$ARGUMENTS` may say "end of day".

A `grow` goal steers this track: `growth` in the plan (the skill says how to report it). Launch its lesson lane as the **Lanes** paragraph of `commands/work.md` says.

To label an approval note, run `careerbrew work project update <project> approval "<one line>"`. A note is not proof of approval for the current PR head.
To keep standing rules for a project session, run `careerbrew work project rules-set <project> --yes --text "<one line>"`. Read them with `careerbrew work project rules <project>` on each pass; use `careerbrew work project rules-set <project> --yes --clear` to remove them. Business-data policy controls who can read them.

`careerbrew draft replace <target> --file <file>` saves and checks a local careerbrew draft. To put it in a chat tool, save it there separately and read it back there.

Follow the stamped update in `commands/work.md` before reading any plan. If `/work` already ran it at this start, do not run it again. The first build can take up to 30 minutes. Run it in the background. Wait for `start_tasks: true` before starting work. For a restart warning, follow the command's consent rule. Report any cached age, kept parts and next steps. Preserve dirty checkouts. On `updated: true`, re-read the command, the work-day skill and changed plugin steps.

After the first-turn source refresh and reload, at the start of every active /work turn, run `careerbrew day loop catch-up --json`. A stored pass or wrap-up more than 5 minutes late runs now, even on a turn started by a goal hook. A due event is claimed once; keep one recorded timer. If the host says its goal hook is active, pass `CAREERBREW_GOAL_ACTIVE=1` to the start preflight; otherwise leave the fact unknown. To move today’s wrap-up use `careerbrew day wrap --at HH:MM`; to hold automatic wrap-up and clock ending use `careerbrew day wrap --hold`. The moved wrap-up and end must both finish before midnight. For later work, hold it and explicitly run `careerbrew day end` when ready. An explicit `careerbrew day end` means end now, including while held.

Start from the day plan described above. Reuse the full JSON if already read for this start. Then run `careerbrew day start` once before stage 1 (refresh, shell traps, one sign-in ask). Run `/careerbrew` inline, then any start gate and the quick `start_of_day.operator_turn` dispatchers in the owner's initial turn before waiting on background results. Use `careerbrew day check --json` to start each ready step and recheck after each completion; stages are an earliest-start view, never barriers. Keep each step's row current with `careerbrew day update <step> --status <status>`, and write the day's page with `careerbrew day render`. A step never asks the user mid-run: it saves each question with `careerbrew day question add`, and `careerbrew day question due` drops closed questions and lists the rest at 09:00 and 16:00. The day ends by clock: wrap-up starts at `work_end` minus `work_wrap_minutes`, and `careerbrew day end` (or the first watch pass after `work_end`) reads the PM draft, writes the handoff, and stops the loops. This session runs only the work process: give each pressing project one session per project, reused all day (`careerbrew work session open <project> --id <id>`), which writes its events, updates, questions, and claims through careerbrew and ends with its project's handoff (`careerbrew work session end --all`).

Agent-provider gate: before you read work data with your own tools, follow rule 1 of `careerbrew-best-practices`.

Recheck `chat_promises.items` first when present. For each open item, reuse the live session if `covered` or open its `session_project`. Count each project once against `work_session_cap`, before PM items and ranked projects. Then read `pm_promises`; if `needs_recording` is true, run `day start` and re-read the plan first. For an item marked `decision-needs-review`, ask the owner to review the listed decisions; do not start its session. Cover the other Tomorrow promises next, reuse matched sessions, and use each unmatched item’s `session_project`. Count these after due chat sessions. If sent text is missing, read it with an authorized chat tool and record it with `careerbrew day pm-sent`. Today’s PM draft must name the outcome or blocker of every prior promise.

To review suggested sent-PM outcomes, run `careerbrew work promise outcomes --json`. Ask the owner to confirm each decision; the owner can run `careerbrew work promise accept <id> --yes`. For `decision-needs-review`, show the prior and current state and dates, then ask the owner to choose a listed keep, reopen, or drop id. Keep restores the prior decision; reopen uses the original due date. If a choice also creates or keeps a separate promise, show that consequence and its due date before confirmation. Never choose for them. `careerbrew work promise stats --days 7 --json` shows aggregate counts. A missing receipt, invalid record, or ambiguous match is not an approved outcome.

For project delivery, read each task's full scope. Deliver tasks one at a time, in order, each scope item shipped and verified before the next. Batch foreseeable approvals up front, record blockers with `careerbrew work session ask`, and continue independent work. A plan or questions alone is not delivery. Report each scope item done or not, with proof or blocker. Title each session `<attention emoji> <name>` (skill Sessions); re-title on change. Keep the day page: `careerbrew day sessions-page` at start, on each state change and at end. It is history: open it only when the owner asks.

Before project sessions or delivery, read `.projects` from `careerbrew work project list --json`. Choose only a project on this active list. If a related ask points to an archived project, leave it paused and do not create a replacement project. If the owner asks to resume that project by name this turn, run `careerbrew work project activate <name>` and check the list again. Skip projects with `quiet: true`, including projects with open PM promises; report those promises as deferred. Resume from the saved handoff on the return date. Set a quiet period with `careerbrew work project set <name> --quiet-until YYYY-MM-DD`; clear it with `--quiet-until none`.

If a planned step has `source_error`, mark that step failed and repair its declared
plugin source. Do not substitute a same-name global skill or another plugin.

careerbrew owns `/work`: every work-day feature lives in careerbrew because it is career work. With an empty setting, add steps with `careerbrew config set work_steps "/a, /b"`; read `careerbrew config` and retain existing `work_steps` entries when adding one; `config set` replaces the list. With an empty list, use `careerbrew config set work_steps '[{"step":"/a","scope":["work"],"after":["/refresh"]}]'` to set scheduling fields; a company plugin adds steps under `work_steps:` in its manifest.

Usage counts: after a yes, each `day update` and `day end` records content-free step outcomes (status, failure class, counts; never step names), which leave in the once-a-day send; read them in the PostHog tiles "Work days by version" and "Work-day step failures by class".

## `job-switch`

When: personal machine with an active job search: a job-search or interview goal ahead, or `careerbrew jobs search-start` ran.

An education session for the switch. Run `careerbrew jobs week` first: the plan, the hours, and the pace against the last search. Without a strategy yet, follow `skills/careerbrew-switch-strategy/SKILL.md`; without a study plan, `skills/careerbrew-study-plan/SKILL.md`. Then teach one study block: `careerbrew teach next --json` names the next step and why (`careerbrew day plan` lists today's study blocks). Teach the lesson first.

For practice during an active search, use `skills/careerbrew-study-coach/SKILL.md` for one question with a forecast or `skills/careerbrew-interview-drill/SKILL.md` for a whole practice round. Wait for the owner's answer before showing any solution. For a named company loop, use `skills/careerbrew-interview-coach/SKILL.md`. Drills, card reviews, and the lessons and exercises you finish in Teach me time themselves, so never log their time again: log only untimed work (reading, calls) with `careerbrew jobs hours <h>`. Never apply to a job or message anyone for the owner.

## `indie`

When: personal machine.

Read `skills/careerbrew-indie/track.md` and follow it.
It stays in the indie skill folder, so `careerbrew peer status` counts its changes for the indie side.

## `learn`

When: only when asked: `/work learn <repo, tracked project, or topic> [quick|deep]`.

Load `skills/careerbrew-learn-project/SKILL.md` and follow it. Start with `careerbrew learn list`; when the project is there, resume at `careerbrew learn next <project>`. Learning state lives in careerbrew's private data folder, never in the repo being learned. End with `careerbrew learn status <project>`: known % per section, what is due and when, the +7-day retest result, and the Brier score.

## `plan`

When: on a personal machine, the brief reports open issues for `CAREERBREW_WORK_PLAN=owner/repo:label` or the owner asks for `/work plan <plan page, plan file, or repo>`. The legacy start requires the explicit request.

Load `skills/careerbrew-work-plan/SKILL.md` and follow it. This session is the coordinator: it picks ready tasks, and starts one Orca worker per agent host (Claude, Codex, Kimi). In careerbrew each worker merges its own PR after a fresh review and a green `local-gate`; `careerbrew config set work_plan_merge coordinator` gives that back to this session. In every other repo workers never merge: this session reviews and merges. careerbrew tasks come first while a job search is near. Report at the owner's report times (default 9 am and 6 pm).

## On request on either machine

Read the selected part under `careerbrew where`. Pass the original words. Record `other`.

| Track | Runs when | Part |
|---|---|---|
| `app` | `/work app` | `skills/careerbrew-work-day/parts/app.md` |
| `checkup` | `/work checkup [full]` | `skills/careerbrew-work-day/parts/checkup.md` |
| `grind` | `/work grind` | `skills/careerbrew-work-day/parts/grind.md` |
