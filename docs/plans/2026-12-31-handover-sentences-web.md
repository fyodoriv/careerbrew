# Web handovers before Python removal (#3491)

- **Hypothesis**: Comparing each documented web request with the ledger and the server finds valid requests that nobody planned for before Python removal.
- **Measurement**: Count native, decided, missing and old text below. Run `cargo test -p careerbrew-web --test handover_sentences` on hosted Linux.
- **Success**: Every sentence has a result, 0 missing requests lack a repair or issue, and 0 sentences say Python answers a native request.
- **Pivot**: Above 10 missing requests, stop repairs and group issues by route before removal.
- **Anchor**: #3488, #3490, the input handover ledger (#1828) and #2767, December 2026.

## Results

The 78 entries include 31 native, 33 decided, 8 missing before repair and 6 old text sections. Seven missing rows belong to #3491 and one to #3494.
Each row groups related inputs with the same outcome. Counts describe the server before the repairs.
An error from a native handler counts as native unless it implements a recorded refusal.
A no-Python reply alone does not prove a valid request.

The requested search returned 358 lines across the migration notes and command reference.
Command handovers belong to #3490. The web claims below come from rust-migration.md.
I excluded the dated serve history at 9465 (rust-28i, one direct search hit)
and five adjacent completed steps at 9500, 9522, 9543, 9569 and 9631
(rust-29i, rust-29c, rust-29d, rust-29j and rust-29e).
The later route sections and the server branches supply additional cases.
Migration notes and initial probes use 8bc11a3f2. Server and ledger lines use dd77aaed1.

## How to check a row

- Probe means a single request to the native server with Python disabled, a temporary synthetic home and a separate key path. The number is the HTTP status.
- L numbers point to refuse decisions in [the ledger](../../config/handover-ledger.csv). For example L29 covers a planner view that cannot be built. An injected invalid clock is a process setting.
- Web is `web_inputs_without_a_python_handler` in [handover_sentences.rs](../../crates/web/tests/handover_sentences.rs). It checks the new behavior for the repaired reads. The Inbox test runs the native child that owns the write.
- Week is `the_planner_views_answer_as_python_or_hand_over`. Focus is `the_focus_blocks_answer_as_python`. Named is `a_web_read_names_the_one_cause_of_its_refusal`. Recorded answers do not require a fallback process.
- GET planner means `/api/week`, `/api/today`, `/api/focus` and its today, week, month, tomorrow and now blocks. A named subset narrows the row.

| Line | Method and route | Input | Result | Proof |
| --- | --- | --- | --- | --- |
| 9598 | `GET /api/indie` | Live checkout and repository facts | native | `three_checkouts_keep_their_facts_and_refresh_once_each` |
| 9608 | `GET /api/standup` | Window starts on a clock change | native | `recorded_standup` |
| 9616,9620 | `GET /api/teach` | Interview company is the empty string | native | Probe 200, Web |
| 9616,9620 | `GET /api/teach` | Malformed goals YAML, whitespace-only or numeric company | decided | Probe 502, Web, L15/665 |
| 9624 | `POST /api/teach/complete` | Empty object without a step | decided | Probe 502, L668 |
| 9659,9668 | `POST /api/goals` | Interview company, staff target, plugin projects or calendar settings | native | `goal_saves_match_the_python_handler` |
| 9668 | `POST /api/goals` | Empty object | decided | Probe 502, Web, L60 |
| 9670 | `POST /api/goals` | Extra knowledge folder enabled | decided | `goal_saves_match_the_python_handler`, L672 |
| 12679 | `POST /api/watch/on` | Idle watcher with version stored as text and a PID that is not a number | native | `a_cold_watch_on_takes_an_odd_version_and_pid` sends `"2"` and `"x"`. Version 2 is current (`watch_acts.rs:78–96`). |
| 12680 | `POST /api/watch/pause` | Broken watcher JSON | decided | Probe 502, L74 |
| 12691 | `GET /api/setup` | Malformed settings YAML | native | Probe 200, Web |
| 12691 | `GET /api/setup` | Invalid machine YAML | native | Probe 500, invalid YAML for role |
| 12691 | `GET /api/setup` | Broken plugin lock or missing plugin version | decided | Probe 500 for lock, `setup_answers_as_python_on_every_home`, L636 |
| server.rs 1145 | `GET /api/setup` | Sealed home with locked key | decided | `setup_answers_as_python_on_every_home`, locked-key, L636 |
| 12735 | `POST /api/jobs/choose, /api/jobs/unchoose` | Non-ASCII company, aliases, staff target or damaged picks | native | `choose_and_unchoose_match_the_python_handler` |
| 12735 | `POST /api/jobs/choose` | Extra field `n: 1.5` with posting ID and tier | decided | `choose_and_unchoose_match_the_python_handler`, L49 |
| 12804 | `GET /api/daylog` | Saved day through native child | native | `api_daylog_is_native_and_matches_python` |
| 12804 | `GET /api/daylog` | Broken inbox JSON | decided | Probe 500, L21 |
| 12849 | `GET /api/review` | Malformed goals YAML | decided | Probe 500, Web, L638 |
| 12977 | `GET /api/focus/*` | Team plugin, selected team, replacement ladder and ticket links | native | Focus |
| 12981 | `GET /api/focus/*` | Unexpected team or evidence types and non-text project task IDs | decided | Focus for team and evidence. `focus_views.rs::joined_projects` for task IDs, L29/523 |
| 12982 | `GET /api/focus/quarter, /api/focus/year, /api/focus/company` | A task and a ladder item share an ID | native | Focus, `step_web_focus.rs:939–953` |
| 12983 | `GET /api/focus/stale` | Uppercase HTTPS link | native | Focus, `step_web_focus.rs:965–974` |
| 12983 | `GET /api/focus/stale` | Source check timestamp without offset | decided | Probe 500, Web, L29 |
| 12984,13027,13052,13070,13106 | `GET planner` | Local clock changes, skipped or repeated blocks and repeated pins | native | Week, Focus |
| 13026 | `GET /api/week, /api/focus/week, /api/focus` | Missing calendar or Outlook connection with an error note | native | Week |
| 13026 | `GET /api/today` | Unreadable calendar configuration | decided | Week, L29 |
| 13026 | `GET planner` | Recorded remote and recurring calendar events | native | Week |
| 13026 | `GET /api/today` | Proxy prevents Outlook refresh | decided | `outlook_proxy_hands_over_before_refresh`, L536 |
| server.rs 1278–86 | `GET planner` | Build fails after a calendar link was read | decided | Server returns 500 to prevent another fetch, L29 |
| 13028 | `GET planner` | Selected team, plugin hours, missing or replacement ladder | native | Week covers team and ladder selection. `check_team_schedule` checks plugin hours on `GET /api/week?days=2` (`step_web_focus.rs:332–383`). |
| 13029 | `GET planner` | Broken task links, plan or metric rows | decided | Week, L29 |
| read_task_context | `GET /api/today, /api/focus/*` | Short links with unreadable terms or an unreadable or malformed profile | native | Today and eight Focus blocks returned 200 on main. The regression test covers all 27 requests. |
| read_task_context | `GET /api/today, /api/focus/*` | A label over 80 characters or address over 300 needs unreadable privacy terms | decided | Today and eight Focus blocks return 500. See the task link refusal in the ledger. |
| 13030 | `GET planner` | Long map and text links. Keep whole addresses and limit supplied or generated labels to 80 characters (#3182) | missing | Probe /api/week 502 vs 200 at 80 and 300, Web |
| 13031 | `GET /api/week` | Signed, escaped, underscored or large day counts and extra knowledge off | native | Week |
| 13031 | `GET /api/week?days=soon` | Invalid day count | native | Named, 400 |
| 13031 | `GET planner` | Extra knowledge directory enabled | decided | Week, L537 |
| 13032,13034 | `GET planner` | Nonexistent pinned time, injected clock offset incompatible with local hours or an offset pin across the change | decided | Week, L29 |
| 13033 | `GET planner` | Dangling day folder symlink | decided | Week, L522 |
| 13052,13123 | `GET /api/focus/tomorrow, /api/focus` | Empty workday list gives no next workday | decided | Week, probe tomorrow 500, L29 |
| 13071–72,13108 | `GET /api/today, /api/focus/now` | Task outside plan, free slot with open ask or results without a fitting task | native | Week, `an_open_ask_stays_native` |
| step_week_view.rs 939,971 | `GET /api/today` | Invalid daily result row `[1]` | decided | `today_hand_overs_write_nothing` checks refusal without writes. Today reads results before feed health (`today_view.rs:407,420`), L29. |
| 13073 | `GET /api/today` | With no live configuration, a numeric `status` in `work/feed/direct-cycle.json` | decided | `GET /api/feed/health` refuses the invalid field (`views.rs:851–866,885–895`, L24). Today stops when the same reader fails (`today_view.rs:420`, L29). No Today test covers this input. |
| 13107,13123 | `GET /api/focus/now, /api/focus` | Saved schedule contains a number instead of a block | decided | Week, L29 |
| 13300 | `GET /api/work` | Legacy link, plugin teams or ladder selection | native | `work_answers_as_python_on_every_home` |
| 13300 | `GET /api/work` | Damaged work file | decided | `work_answers_as_python_on_every_home`, L45 |
| 13302 | `GET /api/work` | Text priority, bad quiet date, offset-free evidence or numeric team | decided | Named for priority, evidence and team. `work_answers_as_python_on_every_home` for `quiet_until: soon`, L574–577 |
| 13383 | `POST /api/pm/send` | Plugin and ranked project select a Slack source | native | `configured_plugin_and_ranked_project_choose_the_expected_slack_source` |
| 13385 | `POST /api/pm/send` | Proxy or host policy | decided | `a_proxy_or_a_host_policy_is_handed_over`, L570 |
| 13385–86 | `POST /api/pm/send` | Unresolved credential or unreadable connection list | decided | `what_python_must_do_is_handed_over`, L571–572 |
| 13795 | `POST /api/jobs/profession` | Check with public sources | native | `the_profession_report_from_the_public_reads_to_the_verdict` |
| server.rs 1543–48 | `POST /api/jobs/profession` | Public reader requires a proxy | decided | `profession/public.rs::collect` at 666–68 declines the read, L67 |
| 13797 | `GET /api/jobs/profession` | Damaged report or dotfile | native | `profession_routes_answer_as_python_does`, 500 |
| 13797,13808 | `GET, POST /api/jobs/profession` | Unsupported report timestamp such as a leap second | decided | `profession_routes_answer_as_python_does`, L32 |
| 13821 | `POST /api/inbox/*/reopen` | Expired suggestion or unusual ticket link | native | `an_expired_suggestion_reopens_and_rebuilds_the_day_log`, `reopening_a_ticket_or_an_unusual_link_is_served` |
| 13821 | `POST /api/inbox/*/accept` | Unusual task titles | native | `an_accept_serves_the_titles_that_python_serves` |
| 13825–26 | `POST /api/inbox/*, /api/inbox-group/*` | Open proposals, ranked or empty projects and staged decisions | native | `decisions_with_open_proposals_match_python`, `ranked_and_empty_project_accepts_match_python`, `staged_inbox_decisions_rebuild_the_log_as_python_does` |
| 13826 | `POST /api/inbox/source-sample/accept` | New source for prep without an event date | missing | Probe 502 vs dated 200, `an_undated_prep_project_accepts_a_source_without_adding_an_event` |
| 13827 | `POST /api/inbox/*/answer` | Competency question | native | `a_competency_answer_is_saved_natively` |
| 13828 | `POST /api/inbox/*/dismiss` | Numeric `text: 7` | decided | `what_python_must_do_is_forwarded_unwritten`, L49 |
| 14702 | `GET /api/indie` | Proposed bet with empty checkout path. Read repository facts and skip both metric commands | missing | Probe 502 vs dot 200, Web |
| work_views.rs | `GET /api/priority` | 420-character address in a map, with and without a ranked project | missing | `saved_links_rank_tasks_by_the_whole_address` |
| work_views.rs | `GET /api/priority` | Plain text link, with and without a ranked project | missing | `saved_links_rank_tasks_by_the_whole_address` |
| 15160 | `GET /api/jobs/search` | Duplicate YAML target keys | native | Probe 200, Web |
| 15160 | `GET /api/jobs/search` | Invalid YAML, numeric key or week starting 9999-12-02 | decided | Probe 502, Web, L36 |
| 15160 | `GET /api/jobs/search` | Unreadable job-switch file | decided | `the_command_center_answers_like_python_or_forwards`, L36 |
| server.rs 1420,1442 | `GET /` | Static index with no Python owner | native | Probe 200, Web |
| server.rs 1420,1442 | `GET, POST /api/not-a-route` | Unknown route with no Python owner | native | Probe 404, Web |

## Valid files across GET routes

Run `cargo test -p careerbrew-cli --test port_map_2088_web valid_sample_matrix` on hosted Linux.
The [test](../../crates/cbcli/tests/port_map_2088_web.rs) takes all 34 [samples](../../crates/cbcli/tests/broken_inputs/samples.json)
and two versions of `work/tasks.yaml` with the Priority links above.
It expands the 48 GET entries in `server::ROUTES` to 56 targets by visiting all nine Focus blocks.
The session read brings the total to 57 targets and 2,052 cells.
Each cell starts with a fresh plaintext test home and server cache. A read can write a plan.
Hosted run 53030373330, job 164205038515, reported these three handovers on 83229f621.
The other 2,049 cells answered in Rust. The test fails on any new handover and reports its route, file, link form and step.

| Step | Method and route | Input | Result | Proof |
| --- | --- | --- | --- | --- |
| rust-20 | `GET /api/library` | `tutor/private-explanations.yaml` | missing | The card lacks `explanation`. Python returns 500 before it builds the index. |
| rust-20 | `GET /api/library/sample` | `tutor/private-explanations.yaml` | missing | Python builds all cards before looking up a page. The same field stops the lookup. |
| rust-17 | `GET /api/daylog` | `work/live-sources.yaml` | missing | #3494 owns the file list. `rust28c::home` rejects this unread input through `day_input` and `extra`. |

The Library sample is valid YAML for the file tests. It lacks a field required by `tutor/public.py::_page`.
The matrix checks the exact Python 500 reply on both routes (L665).
It allows only the recorded Day Log handover pending #3494. Remove this exception when that repair lands.

## Server branches without their own sentence

In `crates/web/src/server.rs`, the profession read at 1192 has a separate report check.
The cached read at 1385 and ordinary read at 1417 can both give up.
The stale timestamp and Teach probes exercise those paths. The native action at 1441 gives up on an empty goal change.
The registry contains no Python-owned route for 1420 or 1442. Web checks the registry as well as the page and unknown paths.
At 1870 dispatch uses `no_python` (1924) when no fallback exists. Web checks the literal change refusal and verifies that no goals were saved.
