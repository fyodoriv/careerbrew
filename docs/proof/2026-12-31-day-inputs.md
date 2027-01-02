# Day inputs (#3494)

R reads (including conditional reads), – does not read. D is a valid calendar date in YYYY-MM-DD form.
The watcher uses plan, next, log and end for the corresponding steps.
Grade means pm-grade, focus means work focus. Run includes JSON growth.
Feed means a due feed step only (#3484). Learn means learning sent updates.
A lock or output written without reading its contents does not count.

| Record | plan | next | focus | log | grade | send | end | run | check | history | render | feed | learn |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `.plaintext` | R | R | R | R | R | R | R | R | R | R | R | R | R |
| `goals.yaml` | R | R | R | R | R | R | R | R | R | R | R | – | – |
| `machine.yaml` | R | R | R | R | R | R | R | R | R | R | R | R | R |
| `metrics.jsonl` | R | R | R | R | R | R | R | R | – | – | – | – | – |
| `plugins.lock.json` | R | R | R | R | R | R | R | R | R | R | R | R | R |
| `profile.yaml` | R | R | R | R | R | R | R | R | R | R | R | R | R |
| `sensitive-terms.txt` | R | R | R | R | R | R | R | R | R | R | R | R | R |
| `settings.yaml` | R | R | R | R | R | R | R | R | R | R | R | R | R |
| `work/checks.yaml` | R | R | R | R | R | R | R | – | – | – | – | – | – |
| `work/connectors.yaml` | R | R | R | R | R | R | R | – | – | – | – | R | – |
| `work/evidence.jsonl` | R | R | R | R | R | R | R | R | – | – | – | – | – |
| `work/live-sources.yaml` | – | – | – | – | – | – | – | – | – | – | – | R | – |
| `work/outlook-auth.json` | R | R | R | R | R | R | R | – | – | – | – | R | – |
| `work/projects.yaml` | R | R | R | R | R | R | R | R | R | R | R | – | – |
| `work/sessions.json` | – | – | – | – | R | R | R | R | R | R | R | – | – |
| `work/sources.yaml` | R | R | R | R | R | R | R | – | – | – | – | R | – |
| `work/standup.json` | – | – | – | – | – | – | – | – | – | – | – | – | – |
| `work/tasks.yaml` | R | R | R | R | R | R | R | R | – | – | – | – | – |
| `work/team.yaml` | – | – | – | – | – | – | – | R | – | – | – | – | – |
| `work/update-chat.json` | – | – | – | – | – | – | – | – | – | – | R | – | – |
| `work/board.jsonl` | – | – | – | – | – | – | – | – | – | – | – | – | – |
| `work/.board.jsonl.lock` | – | – | – | – | – | – | – | – | – | – | – | – | – |
| `work/feed/direct-cycle.json` | – | – | – | – | – | – | – | – | – | – | – | R | – |
| `work/feed/events.jsonl` | – | R¹ | R¹ | R | R¹ | R | R | R | R | R | R | R | R |
| `work/feed/feed-cycle.json` | – | – | – | – | – | – | – | – | – | – | – | R | – |
| `work/feed/originals.jsonl` | – | – | – | R | R¹ | R | R | R | R | R | R | R | R |
| `day/calendars.yaml` | R | R | R | R | R | R | R | – | – | – | – | – | – |
| `day/inbox.json` | – | – | – | R | R | R | R | R | – | – | – | – | – |
| `day/loops.json` | – | – | – | – | – | – | R | R | R | R | R | – | – |
| `day/signal-resets.json` | – | – | – | R | R | R | R | – | – | – | – | – | – |
| `day/suggestions.jsonl` | – | – | – | – | – | – | – | – | – | – | – | – | – |
| `day/work-history.json` | – | – | – | – | – | – | R | R | R | R | R | – | – |
| `growth/days.jsonl` | – | – | – | – | – | – | R | R | – | – | – | – | – |
| `jobs/search.json` | R | R | R | R | R | R | R | R | R | R | R | – | – |
| `jobs/search-plan.json` | R | R | R | R | R | R | R | – | – | – | – | – | – |
| `jobs/target.yaml` | R | R | R | R | R | R | R | – | – | – | – | – | – |
| `tutor/exercise-attempts.jsonl` | R | R | R | R | R | R | R | – | – | – | – | – | – |
| `tutor/synced-solved.json` | R | R | R | R | R | R | R | – | – | – | – | – | – |
| `plugins/<folder>/*` | R | R | R | R | R | R | R | R | R | R | R | R | R |
| `ladders/<name>.yaml` | R | R | R | R | R | R | R | – | – | – | – | – | – |
| `work/agents/events.jsonl` | – | – | – | – | R | R | R | R | R | R | R | – | – |
| `work/agents/*.{json,jsonl}` | – | – | – | – | – | – | – | – | – | – | – | – | – |
| `work/live/*.{json,jsonl}` | – | – | – | – | – | – | – | – | – | – | – | R | – |
| `day/handoff-D.json` | – | – | – | – | – | – | R | – | – | – | – | – | – |
| `day/log-D.md` | – | – | – | R | R | R | R | – | – | – | – | – | – |
| `day/plan-D.json` | R | R | R | R | R | R | R | – | – | – | – | – | – |
| `day/pm-D.md` | – | – | – | – | R | R | R | – | – | – | – | – | – |
| `day/pm-sent-D.md` | – | – | – | – | R¹ | R² | R | R | R | R | R | – | R |
| `day/pm-sent-outcome-D.json` | – | – | – | – | R¹ | R | R | R | R | R | R | – | R |
| `day/pm-sent-receipt-D.json` | – | – | – | – | R¹ | R | R | R | R | R | R | – | R |
| `day/pm-sending-D.json` | – | – | – | – | – | R | – | – | – | – | – | – | – |
| `day/pm-shown-D.json` | – | – | – | – | R¹ | R | R | R | R | R | R | – | R |
| `day/pm-edits.jsonl` | – | – | – | – | R | R | R | – | – | – | – | – | R |
| `day/pm-resets.json` | – | – | – | – | R | R | R | – | – | – | – | – | – |
| `day/work-D.json` | – | – | – | – | R | R | R | R | R | R | R | – | – |
| `day/D.jsonl` | – | R³ | R³ | R | R | R | R | – | – | – | – | – | – |
| `out/reports/job-switch-*` | R | R | R | R | R | R | R | – | – | – | – | – | – |

¹ The table describes reads. The fixed link checks below cover a narrower set. The marked cases exit 64 without changing records. Some stops with exit 2 in `day send` and `day end` add only the final `cli.run` event, as on main.
² Send keeps exit 2 and its existing message for a linked previous sent update, even with a malformed receipt.
³ Next and focus name today’s unreadable log and exit 1. A link or folder keeps exit 64.

The agent wildcard excludes the events file listed above it.
A watcher turn also rebuilds the inbox from suggestions and signal resets.
It ranks open questions after dismissals and checks the PM edit and reset paths even before a sent update exists.
The manual turn also checks the board path for links and folders without reading board rows.
It reads the team file before collection. It checks the log timestamp first and opens the log only for a rebuild.
The plugin fixture has an empty lock so the uninstalled plugin's README does not simulate an interrupted install.
The plan pins the local clock before the run and check walkers select dated records.
Workday plans validate loops, sessions, agent events and project promises.
The PM commands check the dated work files for carried questions. Focus skips that window.
Log and end rank saved questions with signal resets. They do not regenerate suggestions.
History reads the saved history after building its plan. Malformed JSON counts as empty history.
Startup without refresh reads the latest nonempty earlier handoff and saves a log.
A refresh also learns sent messages and rebuilds a stale inbox. Bad suggestions fail that rebuild without stopping startup.
Log readers open originals for matching meeting notes. PM recovery and refresh can also open originals.
PM recovery uses the native workday walk from #56. It looks back at most 14 calendar days, stopping at the first sent update.
A link at a candidate text, receipt or shown record stops that walk before writing. Older links have no effect.
Send previews skip sending marks. The separate sources view keeps its own recent-message lookup.
The link matrix in `day_inputs` specifies the expected refusals by command. Its negative control flips one expectation.
Render checks work/update-chat.json for stale output. It tolerates damaged JSON and skips links (exit 0).
Only start reads work/update-success.json.
The startup test checks 38 fixed names and 20 samples in both modes without Python (116 cases).
The stray file test compares 17 names across 7 commands with a clean home (119 cases).
Run 53097923624 matched 108 of 112. Both startup modes stopped on an undated handoff and history stopped on two loose plugin files.
Two log replays compare the answer with Python beside unknown files. One watcher case checks that a folder at today's dated work file stops the turn and names the file.
The focused refusal test checks the exit code, data folder and target. Dangling current handoff and work links make `day end` exit 2 and name the unreadable file. Links to existing records in the matrix give the day input refusal (64).
Python stops at `day/handoff-old.json` with “Invalid isoformat string”. Native commands ignore it because it has no valid date.
`day handoff done` still names a dated copy and skips names without a valid date silently.
Native commands ignore `ladders/.yaml` because it has no ladder name. Python stops if that file is damaged.
With an empty work week, PM grading uses yesterday and exits 0. Sending keeps exit 64.
Start with refresh, web and watch disabled skips work/live-sources.yaml when building the day log.
Next and focus can read feed events to suggest an ask in a free window (day/planner.py:340,447 and work/focus.py:190).
Check, history, render and run can recover a sent update from the shown draft and both feed files (day/pm_learn.py:223–242).
Without a saved update, this lookup needs pm_slack and a shown draft to search the feed.
A saved update with an exact receipt can also select an event.
The sent-day walk checks links silently. After the input checks, grading and sending log a `day.source.error` for a malformed receipt on the selected update. Building the draft can log it again, as on main.
The recorded input-link refusal stays in config/handover-ledger.csv at row 1198.
Personal job search inputs do not apply on a corporate machine.
The `search-text` replay uses a job-search goal and a version 1 job-switch plan so focus and PM grading check the damaged `jobs/search.json`.

## Reader keys under src/careerbrew

- Plan and next use day/planner.py build:155 and next_step:387. Focus uses work/focus.py build:346 and the calls at 146–201.
- Log, grade and send use day/log.py build:53, render:249, PM edits:290 and send marks:740. See cli.py:2083,2931,2993.
- End uses workday/end.py finish:217. The watcher calls the planner at day/watch.py:432,441 and learns sent updates at 281–289.
- Run, check, history and render call workday/plan.py build:76 from cli.py:3624,3727,4138,4204. This includes day/pm_promises.py view:461 for the previous workday and workday/timing.py history:49.
- The planner asks work/growth.py due_checks:159 for the native check list at day/planner.py:202. Use `every: 1w` for a week. The damaged case is `every: weekly`.
  Next can use a saved plan. Focus treats a failed due check as an empty list.
  Neither command should reject a damaged interval. Plan, log and end name the bad field.
  The valid interval test uses `day send --via email` to build a mail link. The default transport exits 2 without confirmation.
- day/watch.py run_cycle:332 controls intake. day/pm_learn.py:125,143,223,274 separate send attempts from sent records and learned edits.
- Sync copies and other unmatched siblings of dated files have no reader.

## Prediction

Hypothesis: One table of readers prevents valid day records from stopping unrelated commands.

Measurement: Run the day_inputs matrix and writer cases on hosted Linux and compare the newly native cells with Python.

Success: 0 valid records stop a command and 0 changed answers against Python.

Pivot: If more than 6 cells each need over 150 new lines, land ignored records first and file the remaining groups.

Anchor: #2168, #3490 and #2767 (2026).

## Follow-up prediction

Hypothesis: Removing the two extra interval checks restores the answers for next and focus without losing any repaired answer.
Measurement: Run the hosted day_inputs suite on Linux with the clock fixed. Compare with the 82 previously repaired answers.
Success: All 13 commands exit 0 for `every: 1w`. Next and focus exit 0 for damaged `every: weekly`. The watcher ignores 4 stray work samples and keeps both suggestion diagnostics.
Pivot: Stop if more than 6 of the 82 repairs would be lost.
Anchor: #3494 and #3489 (2026).

## Older links (#2767)

The day walkers check links in today's log and handoff, the plans for today and yesterday, work records for today plus 14 preceding dates, the newest study report and the named single files above.
The PM walk and the startup handoff lookup have their own stopping points.
The plan loader can go back over workdays, history can use a longer range and study can continue past empty weeks.
Those loaders treat older links as regular files.

Each native program ran once per case in fresh synthetic homes on the same machine.
The clock was Monday 2026-12-07 at 10:00 UTC. All three refusals on main are known differences.
Exit 64 is the native answer before any launcher fallback.

| Command and linked record | main `469dcab2a` | #3474 `6a3e6df6a` |
|---|---|---|
| `day plan`, Friday's plan dated 2026-12-04 | 64, refused | 0, carried task t1 forward |
| `day history --days 30`, work record dated 2026-11-17 | 64, refused | 0, history from 2026-11-08 to 2026-12-07, 0 days and 0 steps |
| `day plan`, job-search goal and report dated 2026-12-03 behind empty weeks on 2026-12-04 | 64, refused | 0, scheduled an exercise from 10:00 to 10:40 |

## Link prediction (#2767)

Hypothesis: Restricting link checks to the inputs each command opens will remove false refusals without writing through links.
Measurement: Run the hosted day_inputs matrix and compare the refusal sentence, home and link target before and after a refused command.
Success: 0 unexpected link refusals, 0 writes on exit 64 and 0 missed planted errors.
Pivot: Revisit the reader at the first mismatch or 1 write before refusal.
Anchor: #3494 reader matrix and the 2027 rehearsal of #3474 (174 linked cells and 6 damaged cells).
