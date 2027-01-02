# Web app

careerbrew's main interface is a local web app. The CLI and agent skills stay for automation.

Use the [ranked feature guide](features.md) to choose a workflow, or find a web view in the [feature inventory](feature-inventory.md).

```bash
careerbrew serve            # in a terminal, prints http://127.0.0.1:8765/#token=...
```

Or run `careerbrew open [--view week | --report latest]`: it starts the app if needed and opens your default browser with the sign-in link, without printing the token. The token lasts across restarts (issue #141, [decision 0009](decisions/0009-web-token-lasts-across-restarts.md)): it is kept encrypted in `day/web-token.json`, reused by every start, and changed only by `careerbrew web rotate-token` (it signs out every open tab and bookmark at once; the web app's Actions view asks to confirm) or after `web_token_max_days` (default 30; the next `careerbrew open` makes a new one). The link carries it once as `#token=`; the app moves it into the tab's sessionStorage and sends it as a header. The tab then gets an HttpOnly, SameSite=Strict cookie for 127.0.0.1 and a separate proof stored in localStorage for this port, so a reload, a new tab, or a bookmark of `http://127.0.0.1:<port>/` signs in by itself, also after a restart. A tab that cannot sign in (a new browser, a rotated or expired token) shows a sign-in page with the one command, `careerbrew open`, and an **Open a signed-in tab** button: the server opens the link in your default browser, and the old tab signs in again by itself. `careerbrew serve` prints the link with its token only in a terminal. Everything you typed (exercise drafts, PM drafts) is saved in the encrypted data folder, not in the tab. A start checks the listener’s process, user and `serve` command before sending the token to `/api/ping`; `day/web.json` tracks its pid, port, kind (`python` or `native`) and build (the size and change time of the server program). The Rust server is the only web server (#1952). A server that an older version started (kind `python` or none, no saved build, or a build changed before this program's; the file time orders builds, so a copied or rebuilt older checkout counts as newer, and two builds can replace each other in turns only on a developer's Mac) is named on stderr, stopped and replaced by the next start. It is stopped only when the tracked pid runs a `serve` of this user (careerbrew's, or the front that `CAREERBREW_WEB_BIN` names, under any file name) and holds 127.0.0.1 on that port (`lsof`), checked with its start time before each signal, and the new server has started on a spare port, so a check that fails before that stop leaves the old app running. If the last start fails after it, the error says so and the next start tries again. With no built web app no server starts, and the error says how to build it. A careerbrew server on the port that nothing tracks (left by a crash, a test run, or another data folder) is stopped and replaced, so the link always works; a program that is not `careerbrew serve` is never stopped, and the error names its pid. Starts take a lock (`day/web.lock`), so two at once share one server. On Linux, sign-in checks match the listening socket in `/proc/net/tcp` to a file descriptor under `/proc/<pid>/fd` and check that the process and socket belong to the current user. On macOS, they use `lsof` in `/usr/bin` or `/usr/sbin`. If you rename the server program, set `CAREERBREW_WEB_BIN` to its current path. A start also binds the port before it launches a server: while the port is busy it looks again for up to 3 s, then fails, so an old server never answers for a new one (issue #1200). The server listens on 127.0.0.1 only and checks the Host header. Data API requests need the token header. The cookie is limited to `/api/session`. Restore also requires the proof from this origin. The exercises form uses the token header. Sign-in or legacy restore deletes the old root cookie. When the browser sends `Sec-Fetch-Site`, restore requires `same-origin`. Cookie names distinguish ports, but browsers do not limit cookie delivery by port. See [decision 0009](decisions/0009-web-token-lasts-across-restarts.md). Every response is `Cache-Control: no-store`, so your pages never land in the browser's disk cache, `frame-ancestors 'none'`, so no other site can embed the app, and `Cross-Origin-Resource-Policy: same-origin`, so no other page can load a response.

When `open` replaces a tracked server, it retries a failed `lsof` or `ps` check once.
Each lookup gets up to 10 seconds per attempt and 15 seconds total.
A timeout after 10 seconds leaves at most 5 seconds for the retry.
When `lsof` exits with status 1 and both output streams are empty, it found no match.
That answer needs no retry. A timeout, launch failure, signal or diagnostic requires another check.
A failed command's partial output cannot prove ownership.
After a signal, each poll gets at most 2 seconds per attempt and 4 seconds total.
The tracked server gets 5 seconds after each signal, plus up to 4 seconds to finish the final poll.
The stop step allows up to 163 seconds of waits, excluding scheduling and process launch overhead.
That covers up to nine lookups at 15 seconds each, a 10-second ping and two signal waits of up to 9 seconds each.
After a signal, an empty or failed lookup needs a successful bind to prove the port is free.
If the port is busy and the check fails twice, `open` stops trying without sending another signal.

| View | What it shows | Actions |
|---|---|---|
| Dashboard | the most efficient work action right now, today, this week, this month, this quarter, this year, and at this company, each with a why that shows the numbers behind the rank (task score, due date, gap priority, ladder weight); empty horizons name the action that creates their data. A Tomorrow card lists the proposed plan for the next workday (time, task title, project, links) and links to Today's plan; it is Week's next workday, planned from now: a task today's plan still holds is not repeated there, and what no longer fits today moves there. Every task row also shows the task's links (`work task --link`, issue #143; only full http and https addresses are links, each opens in a new tab, anything else shows as text) and its own why as Context, beside the computed score line, with each URL in it linked. At the top, Open daily update opens and focuses the draft section in Today; under it, for a new user, Getting started (issue #147): six first steps (connect a work tool, turn on the day watcher, add a task, set a goal, accept or dismiss one suggestion, say where the PM update goes), each ticked from data careerbrew has (never by hand), with why it matters, a link to the view that does it, and its command (`careerbrew checklist` prints the same list); it goes away when every step is done or you press Hide checklist (the `first_run_checklist` setting). Under Tomorrow, Commitments (US-99, issue #268, shown only while one is open): each promise you made in a sent message ("I'll look into the timeout") or added with `careerbrew work promise add`, overdue first, then by due day, 5 at a time: the promised action linked to the message where you made it (http and https only), who you made it to, its due day, and the next step the work-day cycle takes on it (research, draft the follow-up, report status); Done closes a kept promise and Not a promise drops a wrong one, and either way it leaves this block and the handoff at once. At the bottom, the stale project sources to check, 5 at a time (issue #146), then Time saved (US-86): this week's minutes saved, the last 4 weeks (runs, minutes saved, your time, and how many runs were timed in the web app), and how many manual times are yours (`careerbrew metrics time-saved` builds the same numbers). Each card (and the stale sources list) loads on its own and shows as soon as its data arrives | Open daily update (opens the draft in Today); Hide checklist (runs `careerbrew config set first_run_checklist false`); Done and Not a promise on a commitment (POST `/api/promises/<name>/done` or `dropped`, the same handler as `careerbrew work promise done` or `dropped`) |
| Teach me | with no upcoming goal, only a "Set a goal first" step; otherwise one step at a time toward the upcoming goal: lessons to confirm, exercises in a code editor (run locally, graded on tests, complexity, and readability, timed; typed code saves to the encrypted `teach/drafts.json` as you type, and a failed save shows "Not saved: \<reason\>" with its fix by the editor until the next keystroke saves; Tab indents, and Escape then Tab leaves the editor), due cards, cards to validate, resumes to send for chosen jobs, agent approvals; drills (read, answer, then tick what the answer covered, or skip); the teacher's message after each step; today's steps and minutes; a feedback form and what the teacher noticed | confirm, submit code, grade, keep/fix/drop a card, I sent it / skip, approve / reject, send feedback |
| Goals | the upcoming goals (kind, title, date, company, topics, minutes a day), with the one that drives today marked (the nearest still ahead), and long-term goals; only the owner sets them. A save from a page whose list is old (a goal was added elsewhere) is refused, saves nothing, and shows the newest list. The weekly Dashboard card can load during the first Goals save. If the planner fails, the server logs a fixed category without goal text or paths. | add, edit, or remove any upcoming goal (today's schedule changes in the same response); add or remove long-term goals |
| Today | With `daily_lesson` on, Today's lesson: [the one pick of the day](practice.md#one-short-lesson-a-day) with a Practise now link on a personal machine. On a corporate machine, Next step shows the lesson and `careerbrew teach next --daily` for general practice. Active now under the day's heading once a project is ranked (the ranked projects with their controls, as on Work; hidden while loading or with no ranking, it stays visible with its error and Retry when `/api/priority` fails, issue #854); at the top, the day's heading with Copy update: one click copies the current PM update (the body only when `pm_send_via` is slack, the subject line first when it is email) with labeled links in the rich Slack clipboard payload and delimited URLs in the plain fallback (`•` and `◦` bullets and indentation kept), a toast says "Copied, paste it in Slack", and a browser that refuses the clipboard gets the text selected to copy by hand; next to it, whether the update is the generated draft or your edit and when it last changed ("updated 15:45"); then the PM update draft (see below); then next step and why (with the task's Context and links); then open asks from the work feed (act, no later reply of yours; personal ones left out), newest first (issue #275; past 50, "Showing 50 of N" and Show all N load the rest): source, the title linked to the event in its tool (only http and https links), how long it has waited in work hours (`work_start` to `work_end` on `work_days`; nights and weekends do not count), and an "over 8 work hours" mark past `feed_ask_overdue_hours`; with no feed yet, how to connect one; then careerbrew's questions (answer inline); then careerbrew's suggestions (issue #147): one paragraph on top says what a suggestion is, who adds them (careerbrew, a plugin, an agent), and that nothing changes until Accept; each row shows its whole title (wrapped, never cut), "Why this is suggested" (the evidence, never the title again: a research row names the parent ticket its project follows), its source, its links (the ticket, the parent, the task's own links; http and https only, in a new tab), the view Accept lands it in, and "Accept will …" and "Dismiss will …" before the click; a row whose source may show it done says "Maybe done already" with the signal; three or more alike rows (`inbox_group_min`: one tracker's children for one project, one agent's tasks for one reason, one plugin's suggestions with one Accept) show as one group ("Add 36 trackers to project <name>") with Accept all, Review each (every row with its own buttons), and Dismiss all, and Accept all and Dismiss all ask to confirm first; filter by kind, project, and priority (the rank of the row's project in `project_priority`), sort best first (the default: what you accept, then oldest), by age, priority, project, or kind; a folded Done elsewhere list holds the rows careerbrew hid because data it already reads shows them done, each with the signal and Bring back (goal suggestions are approved here only); then one time-ordered agenda of meetings and planned work, meeting/free/focus/estimate tiles (with no calendar connected: a "Calendar not connected" note with the setup step instead of 0 meetings and a focus number; Week says the same per day), results of the day; then the daily log (done today, plan for the next workday, after what the rest of today's plan holds (click any Done or Plan row for its source link, project, why, related tickets and PRs, and history), Blockers (overdue tasks), Risks (tasks due by the next workday), Housekeeping (folded: stale project sources; a reference, such as a link that opens a sign-in page, never shows)); then earlier days. The order and the page sizes of each list are in "Block order and paging" below (issue #146). The PM update draft: one line per project in `project_priority` order (no line cap, issue #214): the plain titles of done work (up to 8 per line, then "and N more") with their counts, next, and overdue tasks, with no task ids, ticket keys (of the ticket projects `project_priority` names, so UTF-8 stays), or PR numbers; edits are saved per day after a short pause in typing and when the box loses focus, Reset to draft drops them; an edit that names a PR (`#12`) or a ticket key outside a link is not saved or sent, and the error names each such line (issue #227); under the box, "Why it matters, per line": one owner-only note per deliverable in a saved edit, in the order shown. An unchanged generated line keeps its impact evidence. A changed or new line says "Not sure:" when it has no checked impact. Section headings get no note. Copy and Send use the draft body alone (issues #226 and #372); under it, "Content checks": each line of the shown text that breaks a rule a machine can check (a time estimate, a percent or "3x" claim with no link and no source title that names it, a `next:` item done today), with its fix, for the owner only (a check never blocks a save); Copy (the same text as Copy update), Send: posts it to Slack `pm_slack` by default, or opens a mail draft to `pm_email` when `pm_send_via` is email. | Show all N under open asks when there are more than 50 (loads the rest from `/api/feed/asks?limit=N`, up to the answer's `limit`, 1,000: past it the button reads "Show 1000" and the oldest ones are named with `careerbrew work feed show --show --open --top N`; issue #275), Not an ask and Done on an open ask (the `work.feed.mark` action with `not-ask` or `done`; Undo opens it again), Mark personal on an open ask (runs the `work.feed.mark` action, the same handler as `careerbrew work feed mark <id> personal`; Undo marks it work again); Accept, Dismiss, Accept all and Dismiss all (each confirmed, and each decides only the rows its confirm counted: rows that joined the group since stay open; when a confirmed row fails, the group stays open and an alert names each failed row and its error — the count and first three errors past three — plus the rows added since, issue #848; preview with `careerbrew day accept-all|dismiss-all <group>`, then repeat with `--yes --count <n> --review <code>` if the members still match), Review each (`careerbrew day inbox --group <group>`), Bring back (`careerbrew day reopen <id>`) |
| Work day | `#/workday`: one page for the work day with a fixed section order (Needs you, Goals, Commitments, Projects, Steps, Updates), read from `GET /api/workday` and the views of each feature. Needs you comes first; finished steps and the project list are folded. Steps lists the day's plan in order, with untouched steps as waiting; a step of another team than `selected_team` is left out, as in the commands, and so are its saved row and open question; if the plan fails, Steps and Needs you warn and hide unchecked rows. A failed draft read warns in Needs you. Missing project links after a read failure warn in Commitments and Projects. A question you closed stays closed until the step is blocked again. The page refreshes on each write, when the data or a running step turns 30 minutes old, and at midnight (at most once a minute for the timer). It shows the age of the data (the newest write of the day file or of a row), and warns when the data or a running step is 30 minutes old. It reads only and sends nothing: [these commands write](#work-day-write-paths), `careerbrew day render` exports |
| Standup | the report since the last standup (`work standup`, US-65): one window subheading below the title, with comparison day, times, action count, and update time; the zone shows only when it differs from your browser. Items you report on comes first: each row shows speaking bullets, status and owner, then evidence and live proofs. A single bullet stays a paragraph; 2–5 bullets show as a list. Agent-written text is marked. Failed proof rows never show. Empty and failed-proof callouts follow the subheading. Other work follows by group; rows without an update are counted as hidden. The file path remains in CLI output; the web view has no file fold (#306, #307). | Copy standup beside the title; titles with nested speaking bullets, ready to paste (US-86 timing is kept) |
| Notifications | important new events (opt-in, `notify_events`): open ones first (unread, then by priority), each with its title (local only), what happened, why it matters, the next step, its priority and why (naming your rank-1 project; a suggestion's title names its plugin; pop-ups name neither), how many times it came, and whether it popped up (or was held for quiet hours, the batch window, or the daily cap); closed ones (answered, decided, dismissed) below, folded, with their count in the header; 10 at a time each. A pop-up click opens `#/notifications/<id>`, which marks and scrolls to that one. When off, a Turn on button | Open (the Slack, PagerDuty, or Outlook link, or Today for a suggestion; marks it read), Accept or Approve goal and Dismiss (a suggestion: decided in the inbox too), Dismiss (an ask), Snooze |
| Week | the next 5, 7, or 14 days (kept in the URL: `#/week?days=14`) as day columns (two rows of 7 for 14 days), each with the same agenda as Today; today starts from the free time left now. When a calendar fails, Week, Dashboard’s This week card and `careerbrew work focus` show the repair. Week keeps the plan and shows work hours if all calendars fail. With a partial read, it keeps known meetings and labels free time “at most”. If any workday has a failed read, Week marks study times on affected days as unconfirmed and hides both task warnings. It explains once that it cannot tell which tasks fit. With complete calendar information, a task bigger than any one day's focus time is listed as "Too big for one day" with its hours and the day's most focus time (split it); "No room in these N days" names only tasks that wait for room. Tasks show their title, project, Context, and links (as on Dashboard), never a raw id; the id is in each task's closed Details view (also on Today, Work, and Dashboard) | add a task (title, hours, due date) |
| Command center | US-117: job search details from Jobs (`/api/jobs/search`, built from saved data by `crates/career/src/center.rs`, with the Python handler for job-switch plans and unsupported inputs). Jobs shows the pipeline and the next 3 actions, picked from these details, each with why and its command (a shortlist checked 7 or more days ago, even if a newer file updates only the study plan, or a passed ask-by or open-question date, adds "Re-check the shortlist", naming how many dates passed, issue 831); the target role and the day the new job starts (the nearest job-search goal), with milestones planned back from that day (applications, screens, onsites, offer, the longest gap you accept; lead times in `jobs/target.yaml`), and a warning when your plan ends after the offer date (the job-switch study plan's last week when the file has weeks, else the week plan from `jobs plan`; with study weeks, no generic `jobs plan` step shows beside them, issue 825); the pipeline (funnel, stage pass rates (– until a company reaches the stage, 0% if none advance), the pivot lines `jobs week` checks, and up to 12 live applications with the omitted count and where to see all entries, each with its last change and a follow-up mark after 7 quiet days; suggested follow-ups put the longest waits first at every list size, with ties in table order; it reads career-ops's tracker and `jobs log`, docs/career-ops.md "One application tracker"; a screen or onsite recorded in the last 14 days puts a "Prep for <company> <stage>" action first, with `careerbrew ops mode interview-prep`); the latest openings from your career-ops evaluation reports, best score first (a scan writes no report: the next action asks to evaluate the postings a scan left in career-ops's inbox `data/pipeline.md`, and asks for a scan only when the inbox is empty and the last scan, dated from `data/scan-history.tsv` and `pipeline.md`, is 7 days old), and, while `jobs_scan_daily` is on, the day watcher's last daily scan (issue #650: its day and time, how many new postings passed your filters, and the ok and failed days of the last 7. A warning with `careerbrew ops status` shows when it has not run yet, failed, has not run for 3 days, or cannot be read. The page reads it by running `ops status`, only while a fresh read of the setting says on, and again when the app reports new data and every 10 minutes while the page is visible); the companies to apply to: with a job-switch file (the newest `out/reports/job-switch-<date>.json`, written by the `careerbrew-company-shortlist` and `careerbrew-switch-strategy` skills; when it has no companies, or no study plan, that part comes whole from the newest older file that has it, and a problem line names that file, so a shortlist re-run never empties the plan or moves the target, issue 823) a table of at most 6 columns ranked by goal fit in code (unconfirmed pay earns zero points in both the total and the tie-break; a company whose `misses` names `post`, no matching post today, ranks below the rest, and one that names `pay`, posted pay under your floor, ranks last) (#, company and role, goal fit with its points, where you can work remotely, Remote in Canada with its word Yes or Region, a link to the post and its publication date (or “Post date unavailable”), and when to apply), one expandable card per company (rounds, what they judge, AI rule, prep, your story, next step, proof quote), the Ask-first companies with their ask-by day ("passed: re-check" once it has passed), and the excluded ones with their evidence; without the file, your target companies by expected value; the study plan (phases, this week marked, the next 4 weeks, all weeks behind Show all; after its last week, "The plan ended" and its last weeks; open questions, each with its by-date ("passed: re-check" once it has passed); which weeks drill each interview-loop part (system design, behavioral, technical deep dive); the learning rules the plan follows, each with its source; what to study, with cost and time) and its measures (now, target, what to change if it misses, the command that checks it). The file's own problems show in their block with the skill that fixes them: a bad or repeated row, a measure without its baseline, target, pivot or command, a pivot with no number, a ranked (Yes or Region) company with no `https://` proof page in `canada_url`, a measure command that is not a `careerbrew` command or that careerbrew's own parser refuses (an unknown `jobs metric` name, say; checked even when the pivot is wrong too), a loop part no week drills, a loop week entry that is not a whole number, a learning rule with no `https://` source, a study week over the pace you set with `jobs search-start --hours-per-week`, a week whose `hours` is missing or is not a number above 0 (`weeks[N].hours`, issue 829: the plan's target then falls back to the default), and a file whose name holds no real day. The where-remote and when-to-apply cells keep about 15 words; the company card shows the whole text. With a job-switch file the shortlist, the study plan and the measures come right after Next 3 actions; their tables use body-size text and 44 px links; this week's job news (the newest `out/reports/job-trends-<date>.html`); hours this week against the plan, the total with the share of its target used (the target shown beside it: the saved plan's hours, else a third of the last search's; no share when the target is 0 h), and income per hour. Every block always shows; an empty one names the command that fills it. Reading it changes no file | open a posting or a company link (new tab); open Goals or Job hunt from an action |
| Job hunt | season phases as steps with the current one marked, readiness, tiers (dream, target, practice), the Notion board with stages tinted by outcome; suggestions from your career-ops reports you can choose (careerbrew never fills a tier on its own); at the end, "Is another profession realistic?" (US-131, `/api/jobs/profession`, `web/src/profession.tsx`): one estimated range for each meaning of the job, the sample rows behind each count, and the same tables as the CLI report page | choose a suggestion as dream, target, or practice; remove a chosen job; open a posting; open its interview loop; ask about a profession (only the job names and the country leave this machine); mark each sample row right or wrong, then save the marks (only the rows you marked are sent) |
| Interviews | unknown loops point to `careerbrew-company-research`. Every company beside the shared patterns and AI-policy counts; a company page shows its loop as numbered steps, with AI policy, values, and sources beside it | typing filters the companies; Enter or Open loop opens any company name, unsourced ones as the shared default loop with shared AI guidance; a "process changed" note shows when `careerbrew changes` marked it; Practice by voice: Read question aloud (browser speech), Record answer (transcribed on this machine, then a proposed rubric grade), or type the answer; tick the criteria you really met and press Record grade, as nothing is recorded before that (#770) |
| Practice | a link to continue your lesson and the Interview Vim start come first; a corporate or unknown machine shows only those. On a personal machine: the next review uses the browser's local day. Flashcards: one card at a time, answer hidden until you ask, then the full explanation (how it works, an example, common mistakes, what to say in the interview) one click away; grade keys 1–4, the study numbers first (open question, reviews this week, next topic), and behind **All numbers** the new count, 30-day retention, streak, reviews by week, minutes per study day and the per-topic list | Space shows the answer; 1 again, 2 hard, 3 good, 4 easy. After a grade, no key or button grades or opens a card until the new queue is there, and a view opened again in that time does not show the graded card ([practice.md](practice.md)) |
| Library | pages imported from Notion, grouped by section (career, how-to, experience, current employer, job search plan, saved articles, past job, interview stories, job notes) plus the public **Interview knowledge** study cards (one page per card, grouped by topic) and your private explanations of personal questions; a reader pane renders markdown (headings, code, tables; raw HTML is never rendered) beside the list | filter by title, open a page; report a problem with a study card's explanation |
| Indie (US-119) | every personal project at once, the ones that need you first: a table with users, MRR, revenue, CI, open tasks, and outcomes in 28 days, with a totals footer; then one card per project with every fact and its source: users and MRR (from the bet's `--users-command`, `--mrr-command`, or read-only `--mrr-stripe` key, else a value you typed), last month's revenue (`indie income`), each with its % change; open source and license (gh, else the LICENSE file); CI (free on a public repo, plan minutes on a private one, and the default branch's check state); Rust and its share of the code; the task backend (agentbrew's order: `Agentfile.yaml`, `.agents/tasks.config.yaml`, `.tasksmd.json`, `TASKS.md`) and its open tasks; the bet with its state, kind, hypothesis, metric, latest reading, and deadline; the next goal (the bet's, else `VISION.md` or a roadmap); stars, open PRs, outside issue authors, last release, last commit, and agent hours per outcome. An unknown fact says why and how to fill it. Repo facts are cached for 6 hours by their inputs | Refresh (runs `careerbrew indie dashboard --refresh`: reads every repo again; a failed refresh keeps the board visible and shows the masked command output, #3275) |
| Work | promotion coverage per competency, gaps by priority, ranked tasks, watched projects (one section per active project: its sources with stale ones first, when one was last checked, and the latest change noted with `work project update`; an agent reads the same list with `work project list --active --json`), Active now (the ranked projects, rank 1 first, with open tasks and today's items, the numbers of `work priority show`; Up, Down, and Remove run `work priority set` and `remove`, Put back undoes a remove and goes away once a fresh answer shows the ranking changed elsewhere), Agent activity (issue #272: background agents' runs by project, a project with a running agent first, each run with its state (running, quiet after `agent_quiet_minutes` with no event, done, failed), its last event as a link, and when it started; it updates within seconds of each `work agent event`), projects (ranked ones first with a `#rank` badge, each with its whole subtree of children; a ranked child of a ranked project stays nested under it with its badge, a ranked child of an unranked one leads its own subtree; then by group, archived ones tagged, each child nested under its parent, with its title, links, and source and stale counts), recent evidence. **Active & inactive** opens the Projects page (`#/work/projects`, data from `/api/work/projects`, issue #520): every project once in two groups, Active (by name) and Inactive (most recently paused first), each row with its name, title, group, parent, last update, and source counts, and for inactive rows the reason and the date it went inactive (an archived record from before the change shows as inactive since its archive day) | Import a sheet opens the `work project import` action; on `#/work/projects`, Deactivate asks for a one-line reason and runs `work.project.deactivate`, and Activate runs `work.project.activate` |
| Review | how many metrics are in KEEP, a status bar, then every metric with PIVOT first, then WATCH, KEEP, and no data, with its pivot action; then, when the Rust server serves the page, how many commands on this machine still needed Python in the last 7 days | — |
| Reports | one page per long run (`scripts/checkup.sh`, `careerbrew`, `review`, `work collect`, `day plan`, `day render`, `checkup`, `machine ready`, `machine new-user`, `plugin new`), newest first, each with its status (ok or blocked) and its done, blocker, and next counts; the chosen page (the newest by default, or `#/reports/<id>`) shows in a sandboxed frame, what needs you first: Blockers with the fix, Next with the exact command, then Done with evidence. `careerbrew open --report latest` (or a run name, or a page id) opens it here | open a page |
| Actions | run any careerbrew command from the browser: every careerbrew action (generated from the CLI): filter, pick one, fill its generated form, run it, and read its output. A failed run keeps the reason or the check report in an alert. For successful output over 20,000 characters, you see the first and last 10,000 and a count of the characters omitted in between. Decimal (`float`) fields such as hours, amounts, and values accept any number (`1.5` works, issue #844), while whole-number (`int`) fields keep whole steps; actions that change or send something hard to undo ask to confirm; terminal-only ones (hidden prompts, interactive sessions) show the command to run instead. A new address such as `#/actions/work.task` (typed, back or forward) changes the shown form while the view is open (issue #3089) | run any action |
| Setup | the day watcher state first, then connectors (yours and the plugins') with ready / needs setup and the steps that finish each, settings folded by topic (Work day, PM update, Notifications, Standup, Work feed and projects, Web app, Data and backups, Voice practice, General; Work day open, each with how many you changed), machine role, plugins, merged policy (collapsed) | only the watcher actions that apply: on → pause or turn off; paused → resume or turn off; off → turn on |

On the native server both requests to `/api/jobs/profession` run in Rust. Opening a saved report and saving sample marks work without the Python handler. A refused non-object POST records `web.act`. A report with truncated JSON returns a 500 and records `web.api`. A check that cannot decrypt its saved settings or profile records both `web.api` with the error class and `web.act` with the failed action. With a configured Python environment, the native GET uses the Python `Server` header when the version is available. A new search uses the existing Python source reader in a short-lived child. The child receives the two profession names, country, workplace, meanings, and freshness flag. The native server joins the public facts with private inputs and saves the report.

A reply on the same pull request, merge request or issue closes a waiting ask. A space after a pull request link does not prevent that match.

The web app is one panel with three tabs: **Today**, **Jobs**, and **Practice**. The first screen of Today shows what waits for your decision (open asks, questions, suggestions), then the next step and your live work sessions (the desktop panel shows the sessions first). A decision block with nothing waiting folds to one line. In the desktop panel that `/work` opens, at any width, a waiting decision block also folds: it shows its count and the first two items, one line each, and your work sessions come right under the three blocks, before the next step. One tap, Enter or Space opens a block in place with the same controls, and typed drafts stay. A block opens by itself on a failed read or action, an answer it kept for you, or a link to one of its pages. The plan, projects, and daily update open on demand, stay open for the next visit, and read nothing until opened.

Every other page has one home. Detail links sit under their tab: Standup and Notifications under Today, Interviews under Jobs, Library under Practice. The menu button (“History, tools and settings”) holds **History and plans** (Dashboard, Goals, Week, Review, Reports), **Work evidence** (Work), and **Tools and settings** (Indie, Actions, Setup). Work day, Command center, and Teach me repeat part of their tab, so navigation leaves them out: “Commitments and today’s steps” (in Plan for today), “Target, openings, news and hours” (on Jobs), and “Continue your lesson” (on Practice) open them. Every old address still works. Each page starts with a one-line hint of what it is for. The places live in `web/src/router.ts` (`VIEWS`).

Practice opens coding exercises in Interview Vim. The default page is Today (`#/today`).

On the native server, a Goals save returns the same queue it used to build today's plan. For a repeated or skipped local time, the plan keeps the offset from before the clock change. Review can load the Hand-overs to Python card when its ping fails, as long as the summary endpoint responds.

On a corporate-role machine, Command center, Job hunt, Interviews, Library, and Indie answer 403. The app hides each of them and never calls their endpoints; a direct link shows why. The Jobs tab opens the Job hunt page on a personal machine. The tab disappears on a corporate machine. Practice stays with the general lesson and Interview Vim only, and asks for no cards or study hours. The navigation waits for the machine role (`/api/overview`), so a blocked link never flashes. The rule lives in `web/src/router.ts` (`personalOnly`, `tabsFor`, `menuFor`).

The PM update's cut banner follows the current text in the editor. Restoring a
known label or its known rename removes the flag while you type. If the text
uses a form the comparison cannot read, the banner says it cannot verify
which labels are absent. An omitted label's date comes from its recorded cut
time when known. An older record can name the update's day or say the date
is unavailable. The banner stays on this screen, outside the copied or sent
update.

On Today, Copy update and the PM box share one day log. A first visit shows no refresh note or extra space. On a return visit, the PM box and Active now keep the space used by their refresh notes so the controls stay in place.

The Goals date picker starts at today in the configured time zone for new or changed dates. Keep a saved date to edit an expired goal's daily minutes. The server checks new dates against the configured local day before saving any part of the request. An expired goal can stay in the queue when you add another goal.

### Outlook and monthly usage on Today (US-81, US-139)

If the default Outlook sign-in has expired, run `careerbrew connect outlook` in the current app’s terminal. Today shows this step once above the plan, even if the calendar also requests it. Sign in there and return to Today. The panel asks for no password or code. After a successful sign-in, the next live refresh clears the old instruction in Setup. If a feed pull failed before sign-in, run `careerbrew work feed pull` to check the source again. The earlier failure stays visible until that pull succeeds. Standup keeps the command when sign-in is required. With separate feed, calendar or mailbox sign-ins, the shared flag cannot say which one recovered. Setup keeps the last failed feed’s repair until a new pull succeeds. If the only possible repair is the default one, Setup lists it once under the first Outlook connection. An older panel can still read that step.

For multiple Outlook feed entries or a work source with its own sign-in, use the [work feed settings](integrations.md#outlook-sign-in). The default command could replace another connection. Today and Standup keep the dates of both failures with one repair step. Setup can also show separate calendar or mailbox guidance when a feed repair is present.

Careerbrew counts the work feed connections across all settings files. If one calendar needs sign-in, a later calendar in the same read cannot clear the warning. A successful retry clears it. An unreadable mailbox file cannot hide a known calendar repair.

If a calendar or mailbox uses its own sign-in, renew it in that account’s settings. The default command leaves that credential unchanged. If several connections could have failed, check which read failed first. Today and Setup clear the reminder when the last device connection is removed, even if the saved sign-in flag remains set. Editing the mailbox settings refreshes open views.

The monthly budget reminder uses your saved readings and the same calendar and projection as `careerbrew day budget`. At 90% spent, or earlier if projected to exceed the limit, Today links to **Setup**. Setup explains how to check usage privately. The panel receives a category only. The next successful live refresh clears a recovered or expired warning, even if you leave Setup open. The reminders skip linked files and linked folders under the data root. No warning appears for a stale or unreadable reading. A quiet panel does not guarantee remaining funds.

**Hypothesis.** A reconnect request in a folded plan can go unseen. The budget projection is easy to miss between work sessions. Showing a single step for each on Today should let the owner see both without opening a second page or exposing usage amounts.

**Measurement.** Run `gh workflow run ci.yml --ref <branch> -f part=batch -f parts="checks native"` and `gh workflow run ci.yml --ref <branch> -f part=e2e -f suites="us-35-web-app us-81-outlook-sign-in us-139-ai-budget"`. Check an isolated signed-in panel with a saved reconnect flag, the same calendar note, a fresh reading at 90% of the monthly limit, a projection over the limit, recovery and a stale reading. Compare the saved files before and after.

**Success.** One terminal instruction for an expired Outlook sign-in, one budget warning when usage reaches 90% or the current projection exceeds the limit, zero warnings after recovery or for stale usage. No new requests on opening Today, zero usage amounts or sign-in codes in the responses, and zero changes to either record.

**Pivot.** Stop on one duplicate step, one changed record, one missing or false warning, or one leaked value. Trace the source record and the freshness check before changing the threshold.

**Anchor.** [Outlook](user-stories.md#us-81-sign-in-to-outlook-once-and-stay-connected-for-weeks), [monthly budget](user-stories.md#us-139-know-before-the-monthly-ai-budget-is-gone) and the [existing projection](../crates/workday/src/budget.rs).

**Follow-up hypothesis.** A decimal product can round above the exact threshold. A file version alone cannot signal the end of a reading’s 72 hours. A path check followed by a second lookup can select a different folder. Allowing for product rounding, sending the current category with the existing live poll and reading relative to a pinned directory should correct these three cases.

**Measurement and thresholds.** Repeat the two commands above. Include 18.09 of 20.10, 9.27 of 10.30 and a cent below each. Leave both views open through a change or expiry. Check a linked parent and a linked file. Require four correct decimal decisions, zero obsolete warnings after the first successful poll and zero reads through a link. Stop at one miss, one extra startup request or one escaped read. See the [freshness rule](../crates/workday/src/budget.rs) and [directory reads](../crates/reports/src/sink/file.rs).

**Recovery hypothesis.** An old feed error can repeat the current Outlook step. The last pull can also predate a new sign-in. An unchanged file stamp can hide a change to a link. Matching the saved repair to the current Outlook state and distinguishing a linked path in the refresh version should keep the panel current.

**Measurement and thresholds.** Use the same hosted commands. Leave Setup open after a simulated device sign-in with an unread Outlook source. Replace the budget record or its parent with a link to the same object. Require one reconnect instruction per view before recovery, zero after recovery and no budget warning at the next poll for either link. Stop on one duplicate, one missed current sign-in failure or one stale warning. Keep the last pull visible until a new pull succeeds. See [unread sources](../crates/feed/src/unread.rs) and the [refresh version](../crates/web/src/version.rs).

**Connection scope hypothesis.** A successful device refresh clears a shared flag. Another calendar or mailbox can clear it while a feed still needs sign-in. A shared failure can also mark a healthy feed as broken. Use the last pull to identify a failed feed. Keep its repair if a different sign-in could have cleared the flag.

**Measurement and thresholds.** Repeat the hosted commands above, including US-37. Check separate Graph calendar and mailbox references, two Outlook feeds with one failure, and a failure with no matching row. Expect one command per view, zero false failures on the healthy feed, and zero changes to the saved errors. Stop at the first mismatch. See [device refresh](../crates/sources/src/transport.rs) and the [calendar reader](../crates/day/src/meetings.rs).

**Live scope hypothesis.** Setup can miss a standalone Graph sign-in when it checks only feeds. An open page can keep a stale instruction if only the mailbox configuration changes. Watch its metadata like the calendar configuration and show the shared instruction even with zero feed rows.

**Measurement and thresholds.** Repeat the checks above. Require one sign-in instruction with no feed, one live version change after editing only the mailbox configuration and zero changes with the same files. Stop on one missing instruction or stale version. See the [live view inputs](../crates/web/src/version.rs).

**Sign-in target hypothesis.** The reconnect flag can outlive a device connection. A separate Graph sign-in keeps its own credential when the default Outlook connection is renewed. Checking active connections before choosing a repair should prevent stale prompts and incorrect advice.

**Measurement and thresholds.** Run the same hosted checks and US-37. On both Today and Setup require zero reconnect steps after the last device is removed with a stale flag. For a separate calendar or mailbox, show one instruction for that account, zero default sign-in commands and zero reference names. Verify the instruction clears on a successful refresh. Keep the default instruction for the normal Outlook connection. Stop on any mismatch. See [Outlook sign-in](integrations.md) and [the CLI writer](../crates/cbcli/src/steps/rust28c_policy.rs).

**Independent repair hypothesis.** A saved feed failure can hide a separate calendar or mailbox repair. One successful calendar refresh can clear a different calendar’s flag. The default command rewrites Outlook entries in the connector file and leaves separate sources unchanged. Selecting the instruction from the current read and the connection’s settings should preserve each necessary repair.

**Measurement and thresholds.** Repeat the hosted checks above. Require the standalone US-81 browser case in the selected run. Check one separately configured work source, a feed failure alongside an expired mailbox, two feeds and a calendar failure with a later successful refresh. Expect zero ineffective or destructive default commands, one instruction per distinct repair and zero changes to saved errors. Stop at any mismatch. See [the connector writer](../crates/cbcli/src/steps/rust28c_policy.rs) and [the refresh path](../crates/sources/src/transport.rs).

**Calendar refresh hypothesis.** One successful token refresh clears the shared failure even if a different calendar just failed. Keeping the failure through the whole calendar read should make Today and Setup agree. Counting feeds across all files and reading calendar and mailbox settings independently should prevent a damaged or split configuration from choosing the wrong repair.

**Measurement and thresholds.** Repeat the hosted checks above and the synthetic Outlook replay. Check both calendar orders, a clean retry, invalid mailbox settings with a valid calendar, and feeds split between files. Require one safe repair on Today and Setup during failure, zero after a successful retry, and zero extra token requests. Stop on one mismatch. See [calendar acquisition](../crates/day/src/meetings.rs) and [the sign-in marker](../crates/setup/src/oauth.rs).

**Shared views hypothesis.** Standup lacks Today’s separate reminder. Removing the command in the shared response can leave it without a repair. A different device connection can clear a shared reconnect flag. Keeping the failure detail, suppressing only a duplicate visible command and requiring one matching connection before assuming recovery should preserve the right action.

**Measurement and thresholds.** Repeat the hosted checks above with the same saved failure in Standup, Today and Setup. Include two Outlook connections with different outcomes. Require one command in each affected view, one explanation in Setup, and zero failed sources hidden by another connection. Stop at one missing command, repeated instruction or concealed error. See [device refresh](../crates/sources/src/transport.rs) and [Standup](../web/src/standup.tsx).

### Last review on Today (US-11)

Today shows one link if the latest saved review recommends changing course, even if several metrics missed their thresholds.
Follow the link to run a fresh Review and see the actions in **Menu → History and plans → Review**.
Opening Today alone leaves the history untouched.
An unreadable last record shows a warning. Earlier recommendations stay hidden.
The shared saved-time reader checks that the timestamp specifies a time zone.
Today rejects a link or folder in place of the history file, even after caching a result.
Measurements must be numbers or null. A goal with `no-data` can have a null or absent
measurement. A recorded number for that goal makes the entry inconsistent.
Saving another review refreshes an open Today panel through its existing change poll.

**Hypothesis.** A change of approach is easy to miss in the Review table.
One link from Today when the last saved review recommends a change should make it one tap away.
A visit to Today must never run a review or create another recommendation.

**Measurement.** Run `gh workflow run ci.yml --ref <branch> -f part=e2e -f suites="us-11-review us-35-web-app"`
and the hosted native checks. Open a narrow desktop panel with two saved pivot results.
Check the link count, destination and saved history before and after an update.
Try a later review without a pivot and an unreadable last record.
With Today already open, replace the history with a link to the same file or a broken link.
Check that a missing measurement with a recorded value also shows a warning and zero links.
The [US-11 browser case](../web/e2e/work-panel.spec.ts) runs in the US-35 browser story.
Run the hosted `us-64-fast-views` and `us-75-visual-stories` cases too.
Review saves a result even on a GET. Expect the change version to move during
Review and stay fixed across all other reads. Give Review pictures their own
seed so they cannot add a recommendation to another picture. Stop on one
unexpected version change or one different pixel.
The [initial sample review](../xtask/src/bin/web-seed.rs) already recommends
a change. Expect that link in Today pictures before anyone runs Review.

**Fixture stability.** A request can start a separate
[day log process](../crates/web/src/day_views.rs). The server can close
while a last write still races with removal of its temporary directory.
Measure with the hosted US-35 interview confirmation case and a disposable
directory with a late writer. Expect zero cleanup errors on a single late
write and zero directories left. Stop on one leak or a persistent write.
Keep persistent errors visible.

**Success.** Exactly one link for one or more pivot results and none for a clean review.
Zero calls to Review before the person follows the link, zero changed history lines,
zero metric names in the reminder and zero changes to the draft or worker list.

**Pivot.** Stop after one extra review, one duplicate reminder, one stale decision after recovery
or one exposed metric. Check how the last record is read and how Today refreshes.

**Anchor.** [US-11](user-stories.md#us-11-know-when-to-pivot) and
[the saved review](../crates/reports/src/run.rs).

### Review changed interviews from Today (US-31)

On a personal machine, Today links to the changed interview in **Jobs → Interviews**. For several changes, expand the count and choose a company. The desktop panel keeps the workers above this reminder. Opening a link leaves the mark in place. After checking the new process, answer yes to `company:changed` in the prep check. Reopen Today to see the remaining changes.

A signed-in Today page requests `/api/interviews?changed=1` once per visit after the role resolves to personal. It keeps company names and link targets in the mounted view only. Links use the saved company ID, even if the display name matches another company’s ID. A company without a saved loop uses its name. If the link uses an ID different from the company name, the interview detail shows the ID to use with `careerbrew prep check "<id>"`. Use that same ID to answer `company:changed`. If you open the loop by an alternate name, the hint shows that name instead. The prep check accepts both. If two saved companies share a display name, Today flags the gap and keeps every other verified link. Older servers return the regular catalog without the `changed` field, so the panel shows no reminder. If the check fails, Today says it could not check and offers a retry by reopening the view.

**Hypothesis.** A changed interview process is easy to miss because the warning is inside the company detail. A single reminder on a personal Today panel should take the owner to that detail without a second copy of the interview plan.

**Measurement.** Run the hosted native checks and `gh workflow run ci.yml --ref <branch> -f part=e2e -f suites="us-31-changes us-35-web-app"`. In an isolated panel, open Today with zero, one and two changed companies. Check the company link, clear the marks and reopen Today. Trace personal requests with a corporate or unknown role.

**Success.** One reminder for one or more changes. One link per affected company. Zero reminders for current prep, zero lost drafts and zero interview requests until the machine is known to be personal.

**Pivot.** Stop on one corporate request, one wrong company or one duplicate reminder. Recheck the role guard and the saved prep record before changing any display threshold.

**Anchor.** [US-31](user-stories.md#us-31-pivot-when-the-company-or-its-promotion-process-changes) and the [interview detail](../crates/web/src/jobs_views.rs).

### A watcher update on Today (US-30)

**Hypothesis.** A failed watcher update can leave the old code running without a warning on Today.
The watcher records the failure in `day/watch.json`, which the live version correctly skips on idle cycles.
Reporting just the failure on the existing change poll should show one warning without reloading the draft.

**Measurement.** On the branch run `gh workflow run ci.yml --ref <branch> -f part=batch -f parts="checks native"`
and `gh workflow run ci.yml --ref <branch> -f part=e2e -f suites="us-30-hot-reload us-35-web-app"`.
Exercise a failed reload, a repeated poll and recovery with a draft in the 360 by 780 panel.

**Success.** One warning by the first successful poll after failure, zero after recovery,
zero private error strings in the response, zero changed drafts and zero view refreshes due to idle watcher writes.
The waiting worker remains visible with all three decision lists folded.

**Pivot.** If any warning repeats, an edit changes, or one idle cycle refreshes the views, separate the notice from view invalidation.
Keep the CLI status and the existing updater intact.

**Anchor.** [US-30](user-stories.md#us-30-update-careerbrews-code-while-it-runs), the idle watcher check in
[US-64](../tests/e2e/us-64-fast-views.sh) and the crowded panel check in [US-124](../web/e2e/work-panel.spec.ts).

The signed-in browser page sends `X-Careerbrew-Watcher: 1` on the usual `/api/changes` poll.
Older clients still get only the version. Their requests skip the watcher read.
The field `watch_reload_failed` is true after a failed reload, false after a healthy read and null for an absent or unreadable file.
The panel and `careerbrew day watch status` check the same state, process ID, reload count and last cycle.
A damaged field such as a list in the reload count makes the result unknown. Optional fields from older watchers can be absent.
An unknown result leaves the last confirmed status in place. A new page starts quietly. The error text stays on the machine.
Today shows one warning below Work sessions in the panel. Run `careerbrew day watch status` in a terminal for the reason.
The page keeps the warning through a network outage and clears it on the next healthy result or at sign-out.
Watcher writes alone do not change the view version or reload a draft.

The original browser check found zero warnings where it expected one.
The [panel check](../web/e2e/work-panel.spec.ts) kept the worker visible and the draft intact through failure and recovery.

#### Keep older change checks stable (US-30)

**Hypothesis.** Including watcher state in every reply changes the answer for older clients on idle cycles. Letting the panel request the field should keep those replies stable and still show the warning.

**Measurement.** Run the US-30 checks above and the full pull request gate. Compare signed-in replies with and without the panel header as the watcher fails and recovers.

**Success.** Zero byte changes for older clients, zero changes to the three recorded replies and one panel warning until recovery.

**Pivot.** If one older reply changes or the panel misses one failure, trace the request headers and response before changing the contract.

**Anchor.** The [view version check](../crates/cbcli/tests/rows_map_2088_view_versions.rs) and the [recorded replies](../xtask/tests/support/web_answers.rs).

#### An unreadable watcher result (US-30)

**Hypothesis.** A failed read currently looks like a successful reload. A distinct unknown result should keep a confirmed warning visible without alarming a page that has no result yet.

**Measurement.** Repeat the US-30 commands above. On a disposable panel fail a reload, damage the status file for one poll, then restore it. Check the authenticated poll through a real rejected update with a draft open.

**Success.** One warning across a failed reload, an unreadable result and a network outage. Zero warnings on a new page without a known failure, after sign-out or after confirmed recovery. Zero lost drafts and zero raw reasons.

**Pivot.** If a single unknown result clears a confirmed failure or opens a new warning, revise how the page tracks the last readable result.

**Anchor.** The [change poll](../crates/web/src/server.rs) and the existing [watcher update story](../tests/e2e/us-30-hot-reload.sh).

### Incomplete work connections on Today (US-42)

Today checks the saved configuration in the same order as **Menu → Setup**.
An Outlook sign-in request comes first. Otherwise Today shows one missing field
or asks you to connect an account. Follow the link to see all steps in Setup.
Saving a change to a work connection refreshes the open panel.
While the link is visible, the getting started list keeps its progress count
and the work feed keeps its health warning. Both omit the generic setup request.
The checklist counts a saved connection even if it still needs a field.
Open asks omits its example Slack command while there is a specific repair.
An Outlook sign-in step in the visible feed warnings also takes priority.

In Setup, follow the instructions for the source that needs attention.
For a separate user source, check its entry in `work/sources.yaml`.
Keep personal fields such as an email address or username in a private
connector entry. Restore missing local credentials on this machine.
For a shared configuration error, request a correction from the maintainer
and refresh the plugin. The open panel watches the plugin lock and installed files.
When several accounts share a tool in `work/connectors.yaml`, check that
entry directly. The connect command would replace every account for that tool.
Feed warnings keep the failure and date and point to Setup when the saved
command could replace another account. This includes a partial read of
Slack thread replies. If an Outlook account was removed, pull again before
using an old sign-in reminder. Setup leaves the remaining account alone.
The same rule retires a plugin’s saved credential command when its
Outlook source disappears. A fresh pull replaces the saved record.
After adding or removing a workspace, pull again before using an old instruction,
even for a partial Slack read. Open asks and the checklist hide the
generic connection tip while a specific repair is visible, including a
request to retry later.
A separate mailbox or calendar keeps its own reminder. Renew manual
Outlook sources in their feed settings. The terminal command writes
to the managed connector file. The first four warnings include Outlook
sign-in or, if none is due, the connection that needs Setup. A plugin
credential command waits until the first repair clears.

The reminder uses the connector guide without testing credentials. Only the tool
label and the required field name enter the Today response and its server and
browser caches. Open Setup to check a credential that has already been saved.

**Hypothesis.** A saved connection with a missing field can look complete after the
getting started step goes away. One link to Setup should make the next repair visible.

**Measurement.** Run `gh workflow run ci.yml --ref <branch> -f part=e2e -f suites="us-42-connect us-35-web-app"`
and the hosted native checks. In a narrow panel start with two incomplete connections.
Complete one, then the other, with Today open. Inspect the response for private values.
Check the worker list, the existing Outlook reminder and the full list in Setup.
The US-35 browser story runs the [US-42 panel case](../web/e2e/work-panel.spec.ts)
with a missing Jira email and an incomplete Slack configuration.
Repeat with the same tool in a plugin and the personal connector file.
Verify that the repair targets the right file and a plugin update clears the notice.
Expand Open asks and check an Outlook sign-in error from the feed alone.
Put four other warnings above it. Check a second Slack account whose local
credential is missing. Expect zero commands that replace multiple accounts
in both Setup and feed health. A private username or credential must never
be sent to a plugin maintainer.
Repeat the four-warning case with Slack. In `feed_source_errors`, let
thread replies fail after a successful search and remove a failed Outlook
account before the next pull. A partial read can carry a command in its
note. An old position can point at a different account after removal.
Keep the failure date, offer a fresh pull for a stale position and check
for zero replacement commands. Defer a plugin credential command while
Today shows a field repair. Stop on one lost date or competing repair.
Repeat after removing the second device while the shared Outlook flag
still requests a sign-in. Expect zero reconnect prompts for the remaining
device in Today and Setup. A separate mailbox must keep its own prompt.
Repeat with only a manual token in `work/sources.yaml` and a Jira gap.
Expect a single Outlook feed instruction until a successful pull, then
the Jira step. A default connect would write the wrong file. Stop on one
incorrect destination.
Repeat the removal with a plugin device whose expired Keychain sign-in
saved a credential command. The command differs from a managed sign-in
but the failed group still shrank. In the hosted `feed_source_errors`
suite check both values of the shared flag. Require a ready survivor,
one dated pull instruction in each health view, zero retired credential
or reconnect commands and an unchanged saved record. Stop on one
mismatch. See the [feed repair writer](../crates/feed/src/unread.rs).
In the same two suites, remove a failed Slack workspace before a
new pull and clear the last missing field while a plugin token is
expired. A smaller group makes Setup lose the old row. An empty feed
can suggest connecting again while another repair is in view.
Require one dated pull instruction and zero empty Setup links after
removal. With no events, show one plugin repair and zero generic Slack
commands. Restore the generic help once the warning clears. Stop on
one missing or competing instruction.
Repeat with a second Slack workspace added after a failed pull. Setup
cannot match a saved position when the group grows either. In the same
hosted suites require one dated pull and zero stale Setup links in each
health response. Stop at one failure. When a rate limit delays the next
pull, expect one retry and zero generic connection tips until recovery.
The [thread reader](../crates/feed/src/sources.rs) adds “again later”
after the command.
Two failed workspaces can need the same pull after one is removed.
Both dated explanations should stay visible. In the hosted web unit
suite, count pull instructions across the whole warning and after
reversing the order. Check the same change on a disposable panel.
Require two dates and one shared command. Keep “again later” when
either row asks for a delay. Stop at one duplicate or lost explanation.
See [the list of visible failures](../web/src/feedHealth.tsx).

**Success.** One repair link while a required field or token reference is missing,
zero once both configurations are complete and zero extra credential lookups by the reminder.

**Pivot.** Stop after one duplicate instruction, lost worker, exposed value or false alert
on a complete configuration. Never guess that a saved credential has expired.

**Anchor.** [US-42](user-stories.md#us-42-connect-a-work-tool-by-following-only-what-careerbrew-prints)
and [the Setup checklist](../crates/sources/src/connectors.rs).

### Today refresh regression (#1032)

Hypothesis: Sharing one day log prevents the second block from treating a first load as a return visit.
Measurement: Run the hosted views unit tests and US-75 visual stories, including US-61 and US-64.
Success: Both mount orders issue 1 day-log read, leave 0 note rows on a cold visit and keep the PM controls within 0 px of their cached positions on refresh.
Pivot: Revisit cache handling if either order adds 1 row or any PM control moves by more than 0 px.
Anchor: https://web.dev/articles/cls (2020).

When Slack delivery is uncertain, check the conversation. If the update is missing,
tick “I checked Slack and the update is missing” and choose “Send again”.
Ticking the box alone sends nothing.
Work day tells you when it hides saved steps and questions. For unreadable drafts,
check access or repair the drafts and run `careerbrew work session list`.
Standup and its saved HTML page show failed proof counts even when other rows pass.
Command center names the unreadable report or invalid weeks in Study plan.
A borrowed plan names both reports so you can copy it into the newer one.

## Read errors (#3274)

Notifications, Agent activity and Setup show a retry step when records cannot be read.
Reports counts skipped summaries. Review flags incomplete hand-over totals.
Library distinguishes a missing import from an empty page.
Work only reports no gaps after a successful assessment.
Job hunt reloads saved choices even when the strategy page needs to be rebuilt.

## Design

On Work, Work day, Practice, Setup, Interviews and Teach me, each independent request has its own loading line and Retry (#3276).
If the day record fails, commitments and projects remain available without goal grouping.
Practice remembers a failed grade on this browser page. It shows the question alongside the next card's result if the queue changes order.
After a lost reply, server error or schedule conflict, Practice refreshes the queue before allowing another grade.
After a schedule conflict (409), Practice names the question and says the grade was not saved.
The queue shows at most 30 cards. If a card disappears after an unclear reply, Practice says the grade may not be saved.
If the server refuses a grade, Practice says it was not saved and why.
The server checks the schedule under its Practice lock before any handover. It refuses a second queue grade if the card is due later (#3288).
Card and voice errors show a short summary followed by the server's reason and repair.
Voice practice keeps a failed recording in memory for the mounted question. Retry sends the captured audio, including a partial recording only when you choose Retry.
An earlier proposal and its selected criteria remain available beside Retry. You can type instead. Successful grading or leaving the question clears the recording.

Today and Standup share `feedHealth.tsx`. It reads uncached
`GET /api/feed/health`, shows distinct acquisition states and fixed CLI repairs,
and labels the saved row bundle's review age separately. While the first read is
in flight it says "Checking work source freshness…". If `/api/feed/health` itself
fails, the reason and repair stay above the last known status through Retry.
The last check uses past tense. Each source shows its condition in words and its age when known (#3288).
An unconfigured feed shows the setup request. A missing required file calls for restoring the file and running `careerbrew work live cycle`.
A successful check restores the status. If the machine role blocks access, the warning points to Setup.
Only a missing or invalid answer with no read error says "Work source freshness is
unknown" (#855). Healthy direct coverage
does not pretend adapters are running. Today result ages use explicit canonical
source provenance, never an id prefix or event time. The browser-view timer uses
server-relative expiry, rechecks within one visible minute, pauses while hidden,
refreshes on visibility return and cleans up on unmount. It adds no clock to
`/api/changes` or the shared cache version. The real-clock synthetic test is
`web/e2e/live-source-health.spec.ts`; `feedHealth.test.tsx` covers state text,
visibility, expiry, retry and cleanup.

The layout borrows from the products people already use for each job, then trims them to what careerbrew needs:

| Pattern | Borrowed from | What careerbrew changes |
|---|---|---|
| Three tabs and one menu, quiet neutrals, one accent | Linear | the same top bar at every width; the menu closes on Escape, an outside press, or opening a page |
| One agenda: meetings and planned tasks in one time-ordered list beside the day's numbers | Sunsama, Akiflow | the next step sits above it with the reason, so the list never has to be read to know what to do |
| Job tables with stage colors and report scores | Teal, Huntr | stages tinted by outcome (red for a "No:" stage, green for hired or offer); Latest openings links each role to its listing and shows the career-ops report number and score out of 100, plus location and advertised pay when reported, and marks a posting career-ops's liveness check found closed |
| Recall card: question, reveal, four grades with keys | Anki, Mochi | colour sits on the grade's edge, not the whole button, so Again is not alarming |
| Competency coverage with ranked gaps | brag-doc tools | each gap shows how to close it |

No web fonts and no CDN: the page loads nothing from the network. Light and dark follow the system setting.

**Main color: tangerine.** The owner chose it on 2026-10-27, after the Hallmark redesign moved the accent from indigo. It is `--accent` in `web/src/styles.css`: `oklch(72% 0.17 45)` in light and `oklch(77% 0.14 50)` in dark. A redesign keeps this hue. A hue change needs the owner's yes first.

The look follows the Hallmark design skill (task `hallmark-design`, 2026-10-27): its Furrow material, a field book of work records. Warm manila paper, near-black ink, one tangerine fill (with ink on it) for the primary action, the current view and the focus ring, and a grass green for what is on track. Links are ink with a tangerine underline; the accent is never text. The next step and the study card are notebook cards: an ink ring and a soft lift (in dark, a hairline ring and no shadow). Every colour, size, radius and gap is a token in the `:root` block of `web/src/styles.css` (one 4 px spacing scale, `--space-*`); dark re-derives the same tokens with the same hues. The stylesheet starts with the Hallmark stamp: its waivers and dismissals say why each kept finding stays. The audits are in [`docs/design/`](design/): run `/hallmark audit web/` again after a large style change and compare.

Every block says what it is (issue #147): a short "What is this?" line under its title opens one or two sentences. The answers live in `ABOUT` in `web/src/order.ts`, keyed by the block ids of `VIEW_BLOCKS`; `web/src/order.test.ts` fails when a block has none, and `web/e2e/inbox.spec.ts` opens every view and fails on a block without the line. An answer renders only while its line is open, so a folded line adds no words to the page.

### Comfort budget

The crowded Today fixture also checks desktop target sizes and full-length agenda
project tags (`comfort-targets.spec.ts`, `comfort-tag.spec.ts`). US-59 runs these
eight cases through the owned geometry runner, using both PM states, phone and
desktop, light and dark, with reduced motion. The measured repair reduced desktop
target failures from 28 to zero and phone spill flags from nine to zero. All 29
rendered controls remain in each scan, including disabled and offscreen controls.
The complete long label wraps inside its parent; no smaller text or clipping is
used. These geometry results do not qualify the separate paint or PM timing
proofs. The paint cases (`comfort-paint.spec.ts`, `comfort-paint.ts`) use axe-core
for color parsing and WCAG ratios, and real full-page browser pictures for the
painted background. They include below-viewport text and disabled controls.
Disabled controls keep their text opaque; their fill, cursor and native state
still distinguish them without fading the label below the contrast budget.
Fixed simple, gradient and group-opacity controls run before every actual scan.
The controls also check inherited colors and require transparent, filtered, and
gradient-filled glyphs to produce unknown records. The adapter reads authored
colors before hiding glyphs, so nested labels keep their place in the scan and
`currentColor` backgrounds keep their paint. Each report identifies the disabled
Send button, all visible panel tabs and text with a gradient on its element or an ancestor.
The panel has solid backgrounds. Fixed gradient examples must include both a pass and a failure.
The scan hides glyphs, shadows and underlines while it samples the background.
An underlined black label on white must still measure 21:1.
The layout cases close the seeded plan by clicking its summary and reopen it with Space.
Unknown results and measured ratios below 4.5:1 fail the proof. Captures and
temporary styles have browser-page scope. The original DOM and synthetic data
are restored before assertions. US-59 runs these checks
(`web/playwright.pm-layout.config.ts`) on the crowded day of `pm-cut-seed`, served by the native program.
The state check compares only the files under the fixture's `data/` folder, and no server-side record of refused calls or of shutdown is kept.
The seeded day has saved PM edits.
The native day log accepts `day/pm-edits.jsonl` and `day/pm-resets.json`, so no Python is needed for them.
The geometry check admits the same-origin, query-free source-health GET.
Its boundary test rejects writes, other origins, queries and neighboring paths.
Each check also breaks one button on purpose and requires a failure.

Comfort browser contexts have test-fixture scope. `comfort-fixtures.ts` uses `comfort-screen.ts` to close only the contexts its own screen calls create, including body or new-page failure. The original viewport, media, permission and project options carry over. The final browser-only context-count probe records one numeric value and requires zero; it does not diagnose the original page stall.

Every view is built to a measured comfort budget (goal 2026-10-22, the `ui-ux-rankings` comfort patterns). `web/e2e/comfort.spec.ts` opens every view, a company page, and an action form on a phone (375 px) and a desktop (1280 px), in light and dark, with reduced motion, after the view has loaded and every `<details>` is open. It fails on:

The comfort budget and the control inventory only read, so each walks its pages in three browser pages at once (`web/e2e/lanes.ts`, #3056).
A new walk that changes the seeded server must not use these lanes.

| Check | Budget |
|---|---|
| Serious or critical axe problems (WCAG 2.2 AA) | 0 |
| Text under 14 px | 0 (body 15 px, card headings 16 px) |
| Click and touch targets under 44 px, on a phone and a desktop | 0 (an inline link gets an invisible 44 px tap area that does not move the text; a link inside a sentence needs the height only, as WCAG 2.5.8 exempts it). |
| Text that spills out of its box (an id over a Week column, a number broken over two lines) | 0 |
| Raw ISO dates in app text (code, typed values, and imported notes excepted) | 0: a day reads "Wed Oct 21", another year's "Sun Jan 17, 2027" (`keepDates` in `web/src/text.tsx`, `friendlyDay` in `web/src/dates.ts`; a run page's heading too, `report._words`) |
| Pages that scroll sideways | 0 |
| Taps per everyday job, on a phone | open Today from another view 2, copy the PM update 1, show a flashcard's answer 1 |

Each run writes what it found and a screenshot per view to `test-results/comfort/<mode>/` (`found.json`). Before → after on 2026-10-22: axe 3 → 0, kinds of small text 212 → 0, phone targets under 44 px 1,115 → 0. A blind judge (a fresh agent with A/B screenshot pairs in random order, the key kept from it) preferred the new design on 32 of 36 screens; the two real losses (text spilling out of the Week columns, a number broken in Review) became the spill check, and its other findings were fixed: Library sections fold to their heading and count (a section with more than 10 pages starts folded unless you filter or it holds the open page), Setup's settings fold by topic (Work day open; each fold says how many you changed), Practice lists each topic in two lines, Standup folds the report file's path under "Also as a file", a Teach me card shows its question once (the block is "Recall this card"), a goal in another year shows its year ("Sun Jan 17, 2027"), and a run page puts Blockers first, then Next, then Done. Headings show friendly days ("Plan for Mon Oct 19", "Monday, Oct 19"), never an ISO date: use `shortDay` and `longDay` from `web/src/dates.ts`. A number drawn on a bar sits on a soft tint of the accent, so it keeps its contrast in both themes. A link inside running text is underlined, not told apart by colour alone.

Actions gives the event date field room for the full date and optional time hint. The input wraps below its label when the row is too narrow. `web/e2e/project-quiet.spec.ts` checks the hint in both themes on phone and desktop.

Nothing scrolls sideways at any width (issue #67): not the page, and not any part of it. Long text (URLs, paths, ids, code) wraps. A table stacks into one block per row, each value beside its column name, when its box is narrower than 560 px; build every table with `DataTable` (`web/src/views.tsx`), which labels the cells. `web/e2e/app.spec.ts` ("fits its width") opens every view, a company page, a library page with code, and an action's output at 375, 768, and 1280 px, opens every `<details>`, and fails on any element whose content is wider than its box.

## Recovering from a failed request (#3275)

A read normally stops after 30 seconds. A write stops waiting after 120 seconds.
Check whether the change was saved before trying again. The browser never repeats the write.
Read-only actions get the read advice even when the browser uses POST.
`changes` is a read. `changes --fetch` saves a network refresh, so it gets 11 minutes and the write advice.
Profession and pay research, project scans, collection, backups, plugin updates and day runs get 11 minutes.
That same limit covers checkup, feed and live cycles, Notion imports, mail scans, exercise checks and voice drills.
Career-ops scripts get 16 minutes. Installation allows a day per Git or npm step plus a minute for the response.

If tab storage is blocked, allow it and retry sign-in. A broken link offers a return to Today.

During a sign-in or role retry the button keeps focus and says “Retrying…”.
When the machine role cannot load, Retry checks it again. Personal pages stay closed until the role is confirmed. A new sign-in link checks the role again.

A failed refresh marks the old settings, action catalog, hand-overs, checklist or teacher observations as outdated.
Retry keeps the warning until a fresh answer arrives, even when the last answer was empty.
The shared Retry button keeps keyboard focus, looks disabled and ignores clicks while a request runs (#3288).
If a signals reset times out, run `careerbrew signals` to check the result before trying again.
After a timeout on `settings.team <name>`, `metrics.weekly` or `drill.progress`, check whether the change was saved before repeating it.

## Architecture

- `web/`: TypeScript, React 19, Vite. Hash routing (`#/today` is the default, `#/dashboard`, `#/interviews/<company>`). Typed client in `web/src/api.ts`.
- `src/careerbrew/server.py`: stdlib HTTP server, with a listen backlog of 128 so a page's parallel reads are never reset (the stdlib default of 5 was not). JSON endpoints `/api/session` (POST with the token header: sets the sign-in cookie; GET: the token back from that cookie, for careerbrew's own pages only) and POST `/api/session/open` (the sign-in page's button: opens a signed-in tab in the default browser; needs `Sec-Fetch-Site: same-origin`, never returns the token), `/api/ping` (`{ok: true, warm}` behind the token: a start checks the tracked server with it; `warm` is `done`, `busy`, or `off`, see the warmer below), `/api/tab-key` (the key the page encrypts its per-tab cache with; `null` with `web_tab_cache` off), `/api/focus/<block>` (one Dashboard block: `now`, `today`, `week`, `month`, `quarter`, `year`, `company`, `tomorrow`, `stale`), `/api/inbox` (careerbrew's open suggestions and questions, the fast part of the day log, with `groups` of alike suggestions and the suggestions hidden as done elsewhere, `expired`; `/api/daylog` carries the same three), `/api/checklist` (Getting started: each step, done or not, and whether Dashboard shows it), `/api/changes` (a content-free version over file names, inodes, sizes, and mtimes in `work/` and `day/`, without the watcher's bookkeeping `day/watch.json` and `day/cursors.json` (`CHANGE_SKIP`); the page polls it every 5 s while visible and refetches Today, Week, Dashboard, and the day log when it moves; reading a view or a watcher cycle that finds nothing new never moves it), `/api/overview|focus|feed/asks|daylog|daylog/<date>|standup|config|actions|notifications|today|week|jobs|interviews|interviews/<company>|cards|library|library/<id>|study|work|work/projects|review|setup`, `/api/promises` (Dashboard's Commitments: open promises, overdue first; POST `/api/promises/<name>/done|dropped` closes one and returns the list), `/api/time-saved` (Dashboard's Time saved: `time_saved.compute()`, numbers and action ids only, never cached and never written), `/api/reports` (every kept run page's content-free summary) and `/api/reports/<id|latest|run>` (`{summary, html}`; any other name answers 404, so no path reaches the disk), and POST `/api/actions/<name>` (any action: `{values, confirm}`), `/api/notifications/<id>/read|accept|dismiss|snooze` (the same actions as a pop-up; returns the list), `/api/timing` (`{saves, step, seconds}`: one content-free `web.timing` event; anything else is 400; it keeps every cached view, since it changes no data), `/api/pm/send`, `/api/pm/draft` (`{day, text}`; empty text resets), `/api/inbox/<id>/accept|dismiss|answer|reopen`, `/api/inbox-group/<group>/accept|dismiss` (`{yes: true, ids}`, which the page sends only after you confirm, with the ids of the rows it showed; without either the answer is 400, and a row that joined the group since stays open, counted in `left`), `/api/config`, `/api/tasks`, `/api/tasks/<id>/done`, `/api/cards/<id>/review`, `/api/explanations/<id>/flag`, `/api/teach/complete`, `/api/teach/draft` (`{id, code}`: exercise code typed in the editor, saved to the encrypted `teach/drafts.json` so it survives a reload or restart), `/api/teach/feedback`, `/api/goals`, `/api/jobs/choose`, `/api/jobs/unchoose`, `/api/approvals/<id>/decide`, `/api/watch/<action>`. It serves `web/dist`.
- All logic and privacy guards stay in the tested Python core (ADR 0006).
- **Rust server, the only web server (#1952):** the native CLI (`careerbrew serve`, `careerbrew open`, `careerbrew notify open`, `careerbrew`) serves the web app itself. It needs a built web app and no Python to start. It starts a `careerbrew serve` on a private free port only when a request needs a view that Rust does not build. With no interpreter that view answers 502 and says to run `uv sync`. A home with team settings is served the same way: every ported view reads the plugin and team defaults under the saved settings, with no interpreter (#1979). `GET /api/ping` answers in Rust. A saved `web_server: python` is ignored, and `config set` refuses the value. To run a separate build of the front, also export `CAREERBREW_WEB_BIN=<checkout>/target/release/web-component`; without it every start uses `target/release/careerbrew-native` itself. `CAREERBREW_WEB_DIST` names a built web app (default: `web/dist`); only the native command reads it, so a Python start ignores it. The variable alone selects that build, so a start says so on stderr (`unset CAREERBREW_WEB_BIN` goes back); the build script does not rebuild it. The server listens on the same port with the same backlog of 128 and answers the host check, the token and its expiry, the sign-in cookie and `/api/session*`, the corporate path block, the security headers, `/api/changes`, `/api/tab-key`, unknown GETs and the static files itself. For supported Actions requests it runs `careerbrew-native` next to the web binary. These include the machine role, plugin listing and verification, connectors, encryption status and latest backup verification. Other requests go to the private `careerbrew serve`. The table `ROUTES` in `crates/web/src/server.rs` names the migration step that will port each one. The parity checks are `cargo xtask migration verify --step rust-25` and `scripts/web-oracle.sh replay` plus the Rust suite `rows_2088_web_component` ([`rust-migration.md`](rust-migration.md), rust-25).

## How the pages get built

`scripts/build-web.sh` builds `web/dist`.
The installer and the daily refresh (`careerbrew day start --update-only`) run it.

- It builds only when the content that goes into the pages changed: `web/src` without tests, `web/public`, `web/index.html`, the package manifest and lockfile, the TypeScript and Vite settings, and `web/.env*`.
- A deleted or cut page is built again, also inside the 30-minute window of a successful refresh.
- The build goes to `web/.dist-build` and replaces `web/dist` only when it is whole. A failed or stopped build keeps the old pages.
- A failed build does not stop the work day. The refresh reports it as the `web pages` repair and tries again at the next start.
- `scripts/build-web.sh --check` exits 0 when the pages are current.

The first refresh that pulls this script still runs the old update step, so it builds nothing. Run `scripts/build-web.sh` once, or wait for the next refresh.

## Develop

In a linked git worktree, run `scripts/native.sh serve`: `careerbrew` runs the installed checkout.

```bash
careerbrew serve            # API on 8765
cd web && npm run dev              # Vite on 5173, proxies /api to 8765
npm run typecheck && npm run lint && npm test   # tsc, eslint, vitest
npx playwright test                # browser e2e over a synthetic data root (tests/e2e/web-seed-and-serve.sh)
```

A direct run serves on port 8799 and writes traces and screenshots to `web/test-results/`. Set `CAREERBREW_E2E_PORT` and `CAREERBREW_E2E_OUT` to change them, for example to run it in two checkouts at once. The story scripts in `tests/e2e/` call `browser_story` (`tests/e2e/lib.sh`), which picks a free port and `web/test-results/<story>/` for each, so `scripts/e2e.sh` runs them in parallel and `scripts/check.sh` needs no port. A run counts its server as ready only when that server prints its address, after it holds the port. So two runs on one port never test one data root: the second stops with "Address already in use" (`web/playwright.config.ts`).

The generated `day.start` repair form has a real-effect test in `web/e2e/mcp-repair.spec.ts`, with explicit `fix` and `yes` entries in the control inventory. The test checks that withdrawing confirmation leaves settings unchanged, an approved repair writes once, and a repeat changes nothing. Each test owns one minimal Python server process group and synthetic client folder, with a settings symlink and fake authentication tools. Cleanup waits for the direct child to exit, confirms the group has stopped, then removes its own folder; unit regressions cover normal shutdown and startup failure. The browser keeps its own HOME for binary discovery. Four comfort modes and US-102's phone and desktop visual cases also cover the form. Browser execution and reviewed visual snapshots remain required before delivery. These cases target configuration behavior; they do not establish live GitHub authentication.

`browser_story` also builds the `live-health-fixture` helper and hands its path to Playwright in `CAREERBREW_LIVE_HEALTH_BIN`. Playwright gives a server 180 seconds to start, and a build in there can wait longer for the build of another story (#2003). A direct `npx playwright test` still builds the helper itself. US-59 does the same for `pm-cut-seed`: it hands the path over in `CAREERBREW_PM_CUT_SEED_BIN` to its two PM configs (#2025).

`browser_story` also gives each story a Playwright compile cache of its own (`PWTEST_CACHE_DIR` in the story's temp folder). Playwright 1.59 writes each cache entry in place. Before this, a run that started beside another one on a cold cache (a fresh worktree, or a changed spec) could read an entry while it was still empty. That spec then listed 0 tests, with exit 0 and no error. A config read empty stopped the list with a `TypeError`. A story that counts its tests uses `pw_total <test dir> [args]` (`tests/e2e/lib.sh`). It fails and shows the list, stderr included, when the list leaves out any spec file in that folder. Playwright 1.62 fixed this upstream (microsoft/playwright#41739). After an upgrade, `test_a_spec_read_back_empty_from_the_compile_cache_fails_the_count_by_name` (`xtask/tests/story_controls.rs`) fails and says to remove the per-story cache.

The PM draft reload story waits for the matching save response and a fresh Day log before checking the saved text. Its controlled delay proves the reload does not outrun that test save; it does not promise that arbitrary navigation waits for a save.

**Today filter stability (US-72).** Signing in opens Today and can read the seeded inbox before a filter test supplies its rows. Clicking the current tab can keep that first answer.

- **Hypothesis.** Supplying the 14 suggestions before sign-in should make the filter independent of the first request's timing.
- **Measurement.** Run `gh workflow run ci.yml --ref <branch> -f part=e2e -f suites=us-72-every-control` and the full pull request gate. Check the [project filter case](../web/e2e/inbox.spec.ts) in both.
- **Success.** Both runs show all four options with counts 14, 6, 5 and 3. Zero timeouts and no retries or longer waits.
- **Pivot.** On one miss, capture which inbox response arrived first and check the view cache before changing any assertion.
- **Anchor.** The [sign-in route](../web/src/api.ts) opens Today by default.

The gate runs the functional Playwright suite in the two US-72 stories.
`tests/e2e/us-72-every-control.sh` and `tests/e2e/us-72-more-controls.sh`
use Playwright's two file-level shards. Each story has its own seeded server,
port and compile cache. Neither limits the set by title or spec name.
`test_browser_shards_cover_full_discovery_once` checks that the two discoveries
include every test exactly once. Each story compares its executed tests with
its own discovery report. Specs must set up the state they need through the
API or their fixtures. Visual tests use the separate US-75 story and config.
Other stories can still run focused tests with a different seeded day or state.

The seed also keeps the day before's log (for Today's "Earlier day"), and connects Slack with a synthetic token while the server reads recorded answers (`CAREERBREW_HTTP_FIXTURES=tests/fixtures/http`), so "Send to Slack" really sends.

The seeded server's clock is pinned: `CAREERBREW_NOW`, default `2026-10-19T09:00` (`NOW` in `web/playwright.config.ts`). Tests derive every date from `NOW`, and the seed dates its notification events on the pinned day, so the suite passes on any pinned day, weekends included; `npm run lint` fails on a fixed date in `web/e2e/`. The seed moves the open asks fixture (`tests/fixtures/feed/web-asks.jsonl`, dated around Monday 2026-10-19) to the pinned day: each ask keeps its local time and its distance in workdays, so `web/e2e/feed.spec.ts` sees the same work-hour waits on any day. Seed events use local time, not UTC: in UTC a winter day sorts them in a different order. `tests/e2e/us-63-today-open-asks.sh` runs that test on a winter Saturday too. A check that holds only on a workday asks `isWorkday(TODAY)` first: the sample calendar's standup repeats Monday to Friday. To keep it that way, `tests/e2e/us-47-goals.sh` runs the Goals test on a later Friday, and `tests/e2e/us-35-web-app.sh` runs every view and Today on a Saturday.

## Browser test receipts

The US-72 story compares Playwright discovery and execution identities from
local synthetic JSON reports. Every discovered test must pass exactly once;
missing, duplicate, skipped, failed or retried tests fail the story. The raw
reports stay in the story's temporary folder. The existing control inventories
and route-error probe still run.

## Controls and their tests

Every control works, and a test proves it (US-72). `web/e2e/controls.spec.ts` opens every view on a personal and a corporate machine, opens each folded part, shows each state the seed lacks (each teacher step, an edited PM draft, notifications off, the watcher on or paused, a refused clipboard, a block whose read failed, a signed-out tab, more suggestions than a page) by patching a GET answer, and lists every input, select, textarea, checkbox, button, button-styled link, and form by its accessible name. It waits until no block still shows its cached answer ("refreshing…"), so it lists the controls of the fresh one. It fails on a control with no name, a control with no entry in `web/e2e/controls.json`, an entry whose test does not exist, and an entry no view shows. `test-results/controls-<personal|corporate>.json` lists what it found and the test that covers each one. The sign-in page shows inside any view, so its controls are named `Sign-in page: …`.

To add a control:

1. Give it an accessible name: a button's text, or an `aria-label` or `<label>` on an input, select, or textarea.
2. Make it say something on every click: a button with nothing to act on yet is disabled (Add task with no title), and a failure shows an alert with a **Fix:** step (see Loading and errors).
3. Write a Playwright test in `web/e2e/` that uses the control and checks its real effect: the server's state read back through the API, the view after the server answered, or the error with its fix. A test that only sees it render is not enough. Set up the state it needs in the test; the suite shares one seeded server.
4. Add its entry to `web/e2e/controls.json`: `"<view>: <role> <name>": "<spec file> › <test title>"`. A test made in a loop is named as Playwright runs it (`blocks.spec.ts › Today: loading label at once, …` for `` `${v.name}: loading label at once, …` ``). Roles: `textbox`, `combobox` (select), `spinbutton` (number), `date`, `checkbox`, `button`, `link` (a link styled as a button), and `form` or `search`, named `submits "<its submit button>"`. Only a control made per row, action, or setting gets a pattern under `generated`, with its why.
5. If the control shows only in a state the seed does not have, add a visit to `VISITS` in `controls.spec.ts` that patches the GET answer (it never sends a POST to the server).
6. Run `npx playwright test e2e/controls.spec.ts` and the test you wrote; `npx playwright test` runs them all, as the gate does.

## Visual tests: approved pictures of every story's screens

US-75. Each user story with web views (its **Web views** line in `docs/user-stories.md`) has a visual test, `web/visual/us-NN-<slug>.spec.ts`. It opens the story's key screens and compares each one with its approved picture, `web/visual/__screenshots__/<spec>/<name>-<desktop|phone>-linux.png`, pixel for pixel. `cargo xtask check-stories` fails when a story with web views has no spec, or a picture the spec names is missing at either width. The gate runs them in `tests/e2e/us-75-visual-stories.sh`.

The pictures are drawn and compared only on the hosted Linux runner, so a screen change needs no Mac and no local command. `npm run visual` (and `visual:update`) stops at once on any OS but Linux: a Mac draws fonts its own way, so it could only fail every picture, or overwrite the approved ones with pixels the runner never draws. Only listing the tests works there (`npx playwright test -c playwright.visual.config.ts --list`).

What is fixed, so a picture changes only when the screen does (`web/playwright.visual.config.ts`, `web/visual/helpers.ts`):

- **Clock**: the server runs at `CAREERBREW_NOW=2026-10-19T09:00` (a Monday), and the browser's clock stands still at the same moment, both in Etc/GMT+4. The config fixes the day, whatever your shell exports.
- **Data**: the e2e seed (`tests/e2e/web-seed-and-serve.sh`, which runs the seed program `xtask/src/bin/web-seed.rs`, one `careerbrew` command for each step) on a fresh temporary data root, never your `private/`. A state the seed lacks is a GET answer patched in the page, never a write to the server, so the tests run side by side. The visual fixture stops every write that a test does not answer itself with `answer()` (the sign-in posts pass), even one sent while a page closes: one stray write changed every later picture (2026-11-27).
- **Screen**: desktop 1280 × 800 and phone 390 × 844 (touch), scale 1, light colours, en-US, reduced motion, no animations, no caret, and the pointer moved away.
- **Fonts**: the Mac system font (on Linux: Liberation Sans), pinned in the picture's page, so a font installed on one machine never moves a picture.
- **Saved Reports measurements**: only the visual config sets `CAREERBREW_VISUAL_SEED=1`. The seed pins watcher CPU history to 120 ms before saving the review report, matching the existing Review page fixture. Functional tests keep the measured CPU history and its 500 ms decision boundary.
- **Values that change on every run**: the watcher's CPU time on Review, the PM update's "updated" time (a file's write time), the standup page's path (a temporary folder), and the `stt_command` setting (the checkout's path to the fake speech-to-text script) are pinned in the page. Nothing is masked; `shot(target, name, { mask })` masks a part only when nothing can pin it.
- **Paths that differ per checkout or machine**: before each picture, `shot` fails when the page's text holds the checkout folder or the seed's temporary data folder, anywhere on the page, not only in the picture. A line with a path wraps differently in another worktree, and the line height (20.25 px) is not a whole pixel, so every block below it moves by part of a pixel and its picture comes out 1 px taller or shorter. Pin such a value with `patch()` in the `visual` fixture.
- **Live refresh**: `/api/changes` answers one version, so no refetch starts while a picture is taken.

For a picture of one block, Playwright keeps the tab bar in normal flow while it captures that block. Otherwise a tall card can scroll under the sticky bar and the picture loses the title. Full-page pictures keep the sticky behavior.

Each platform draws fonts its own way, so there is one set of pictures, `*-linux.png`, drawn and compared with no pixel of slack on one machine: the hosted Linux runner (`local-gate`, which sets `CAREERBREW_VISUAL_PICTURES=hosted`), with Liberation Sans, which Playwright installs there. Anywhere else US-75 checks that every story has its pictures and that Playwright lists every visual test, says so, and compares nothing: a hosted Mac runner draws each screen 50 to 160 pixels off, and a Linux machine of your own has other fonts than the runner.

Why not draw them in Playwright's Docker image on a Mac (`mcr.microsoft.com/playwright:v1.59.1-noble`)? On an Apple silicon Mac that image runs an arm64 Chromium, and the gate compares with `maxDiffPixels: 0` against an x86-64 runner: no run has shown that the two draw the same pixels. The runner itself draws them in about 3 to 5 minutes, with no step on your machine. (Darwin pictures were kept until 2026-12-02, issue #494; no hosted job ever compared them.)

The project add and set forms show `YYYY-MM-DD[THH:MM]` for the event.
The bracketed time is optional. Enter a local time without the brackets.
A date alone schedules preparation on the prior workday.

### Linux pictures: update them on purpose with the hosted drawing run

A runner uploads no artifact, so the pictures come back through the run's log.

1. Push the branch. Start the drawing run: `gh workflow run visual-pictures.yml --ref <branch>` (about 3 to 5 minutes). It redraws the pictures that differ or are missing, compares every screen again in a fresh run, and prints each new or changed picture as base64 with its SHA-256. Add `-f update=all` after a layout change (see the faint-edge trap in `AGENTS.md`), or `-f update=none` to compare only. Add `-f grep="US-117"` (a Playwright test name pattern) to draw only the tests of the changed screens.
2. Find the run: `gh run list --workflow visual-pictures.yml --limit 3`. When it is green, run `scripts/visual-pictures.sh fetch <run-id>`. It checks each picture's path and SHA-256, writes the files, and writes the row file of each picture in `docs/proof/public-readiness-binaries.d/` (`<picture path>.tsv`: one file per picture, so two branches that draw different pictures change different files). A cut or changed log writes nothing.
3. Open every picture it wrote (`git status web/visual/__screenshots__`) and read it for wrong content: wrong dates or times, repeated or reordered rows, empty blocks that should have data, text cut off at an edge, a date split over two lines. A picture is approved when you have read it.
4. Commit the pictures and their row files with the change, and push. The drawing run already compared every screen twice (a drawing run, then a fresh one), so a picture that differs between runs fails it: that points to a wall-clock read (use `calendar.now()`; `xtask/tests/clock_reads.rs` catches a new one in Python), a list built from a set (sort it), or a value to pin in `helpers.ts`. A plain run never writes a picture (`updateSnapshots: "none"`): a missing or different one fails and names its file.

After a merge of `main` into your branch, run `scripts/visual-pictures.sh rows`: it writes the row of every Linux picture in the checkout from the picture's bytes and removes the row of a picture that is gone. When both sides drew the same picture, keep either side first, then start the drawing run again. If the merge kept `docs/proof/public-readiness-binaries.tsv` (the single inventory file of before 2026-12-15), delete it: nothing reads it, and the `S7` check counts it.

The gate fails with all Linux pictures at once when the runner image gets another font or Playwright another Chromium. The drawing run prints what it drew with (`visual-environment` lines); compare them with the lines in [`docs/ci.md`](ci.md), then redraw with `-f update=all`.

To add a story's visual test: give the story a **Web views** line, write the spec with the helpers (`open`, `region`, `shot`, `patch`, `answer`, `teachStep`, `hold`; `splitDates` and `overflowing` check for a date split over two lines and for content cut off at a card's edge), then follow the steps above (the drawing run writes the new pictures). A story that names the web app but shows no screen of its own says why: `**Web views**: none (...)`.

## Speed: views answer a repeat from memory

Issue #117 (US-64). The server keeps the last response of each slow view in memory: Today, each Dashboard block (`/api/focus/<block>`, and `/api/focus` for the whole), open asks (`/api/feed/asks`), Week, the day log, Work, Job hunt, the Command center, and Actions (`CACHED_VIEWS` in `src/careerbrew/server.py`). A repeat request answers from memory while its inputs are the same; the `X-Careerbrew-Cache` header says `hit` or `miss`.

- **Key**: a hash of the view and its query, the clock (the minute for views that count minutes: Today's next step, how long an ask waited, and the plans that start from the free time left today: Week, the day log, Tomorrow; the day for the rest), and a version of the whole data root (file names, inodes, sizes, and mtimes, without `logs/`). That version covers every folder `/api/changes` covers, so when the live views see new data on a poll, their refetch is a miss and shows it.
- **Expiry**: `web_cache_seconds` (default 300; `careerbrew config set web_cache_seconds 0` turns the cache off; a hand-edited value that is not a number counts as 300) bounds inputs that no file shows, such as calendar feeds read over the network.
- The Rust server's Projects view reads standard saved active, inactive and
  legacy archived records in Rust and uses the shared day-keyed response cache. Prep records and sources that need plugin
  policy still go to Python.

- **Writes**: any POST clears every entry. The Day log writes only when its text changes. Today returns live minutes and task times on every rebuild. The first read saves a snapshot. Changes to ordered tasks, planned durations, unplaced tasks, meetings or calendar state update that snapshot. A clock-only shift leaves `/api/changes` unchanged (#1234). A watcher cycle that finds nothing new moves no version either: the notification list, the project memory sync state, and the hourly change snapshot are written only when they change, and the watcher's state and checkpoints (`day/watch.json`, `day/cursors.json`), which every cycle rewrites, are left out of both versions (`server.CHANGE_SKIP`). No cached or live view may read a file on that list (test: `test_no_cached_or_live_view_reads_a_file_the_versions_skip`).
- **Not cached**: the watcher state (overview), keychain checks (Setup), the teacher's step timer, Review (it records history), Settings, the inbox (a fast file read), Getting started (`/api/checklist`: it reads the watcher state, which the change version skips, so the page reads it when Dashboard opens, not on each change), and `/api/changes`.
- **Warm** (issue #142): the web server starts a warmer thread (in Python `server.Warmer`, server-instance scope). At start, and whenever the data version moves (a watcher cycle, the CLI, a plugin; it looks every 2 s), it builds the work views a page opens first (`WARM_VIEWS`: the day log, Today, open asks, Week of 7 days, Work, and every Dashboard block), so the first open after a start or after new data answers from memory too. The day log and Today go first: their first rebuild can write a file, which moves the version the others are keyed by. Views keyed by the minute (Today's next step, open asks, Week, the day log, the first four Dashboard blocks, and Tomorrow) stay warm until the minute changes. `/api/ping` says `warm: done` once every warm view is built for the current data. With `web_cache_seconds 0` it does nothing. Each warm logs a content-free `web.warm` event (`status: fail` with a `failed` count when a warm view raised; that view's own request then answers 500, issue #840).
- **Rust server** (#1073, #1952): the server a start launches warms the same
  work views in the same order, with its own server-instance cache of at most
  64 entries, and logs the same `web.warm` event. It also keeps `priority`,
  `agents`, `jobs` and `actions` in memory. A team-plugin home warms the same
  views.

- **Dashboard blocks** (issue #142): the blocks a page asks for at once share one `focus.Build` (kept per minute and data version on the server's cache), which computes each shared input (the ranked tasks, the day and week plans, the ladder assessment) once, even for parallel requests.
- **Lifecycle**: one `ResponseCache` per server (server-instance scope); it holds one entry per view and query (at most 64, oldest out first) and goes away with the server. Two requests for the same view wait for one rebuild. Responses stay `Cache-Control: no-store`, so nothing lands in the browser's disk cache.
- **Measure**: `heavy-run --exclusive cargo run --quiet --locked -p careerbrew-xtask --bin api-timing --` seeds the e2e data root in a temp folder, waits for the start warm, and prints two requests per endpoint (`--check` fails when a cached view's second request is not a hit, a warm view's first open is not a hit at start or after new data (a CLI note and a watcher cycle), a read moved `/api/changes`, or an idle `careerbrew day watch once` moved it or cost a cached view its hit). On your own machine, `grep '"web.api"' private/logs/events.jsonl` gives `route`, `cached`, and `ms` per request.

### Today reads during work hours (#1234, 2026-12-21)

The saved schedule records when the work last changed. The comparison keeps
task order, titles, reasons, carry-over flags and block metadata. It compares
the duration of each task and both timestamps of each meeting. Today uses
the live plan for its next step, so a study block that is still open on
screen stays eligible. Standalone `day next` uses the saved deadline so the
block can expire (#811).

- **Hypothesis**: Saving only meaningful plan changes keeps the live version stable when a minute passes without new work.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test synthetic_fixtures today_read_keeps_version`. Read Today at 10:00 and 10:01, then add a task and read Today again.
- **Success**: Both minute counts update with zero changes to `/api/changes` during the idle minute. After adding a task, the next read shows one new version and the saved schedule includes that task.
- **Pivot**: If one view needs the saved minutes to be current, separate the live counters from the saved plan.
- **Anchor**: PR 1233 (2026).

**Scheduled-task prediction (PR #1235).** Repeat the same measurement with a
one-hour task already scheduled at 10:00. At 10:01 the response should move
both endpoints by one minute, with zero version changes. Adding another task
at 10:01 must update the saved schedule once. If either check fails, inspect
the ordered task fields and durations before changing the comparison.

## Blocks: loading, errors, the page's cache, and spacing

When the first live change check succeeds, open live blocks refresh once. This catches updates made while the page was opening. Later checks refresh them only when the version changes.

Issue #142 (US-58, US-64). A page is a stack of blocks, and each block loads, fails, and refreshes on its own (`State` in `web/src/views.tsx`, data from `useData` in `web/src/useData.ts`):

- **Loading**: a visible skeleton that says what it loads ("Loading the next step…"), plus the seconds once it takes 3 s or more. A page is never blank.
- **Errors**: a block that fails shows its own error with the fix (the same `explain` text as actions) and a **Retry** button; the other blocks stay. When a refresh fails, the block keeps its last data, marked "not refreshed". On Teach me and Goals this includes "What the teacher noticed" and "Growing into AI engineering" (issue #3101).
- **Live refresh stopped** (issue #842): the page polls `/api/changes` every 5 s (`web/src/live.ts`). One failed poll (a server restart) shows nothing. After 3 failed polls in a row (about 15 s), one page notice says "Live refresh stopped: careerbrew is not answering" with the time of the last good poll, so live views are not taken as current. The next good poll removes it (tests: `web/src/live.test.tsx`, `web/src/App.test.tsx`).
- **A new day** (issue #3101): when the browser's local date changes, the next good poll refreshes the live blocks as a file change does, so Today and Dashboard do not keep yesterday in a tab left open.
- **Parallel blocks**: heavy views ask for their parts at once. The Dashboard asks for each horizon, Tomorrow, and the stale sources on their own (`/api/focus/<block>`). Today asks for the next step and plan (`/api/today`), the open asks, the day log, and the inbox (`/api/inbox`) at once; the inbox shows before the day log, which rebuilds the log.
- **The page's cache** (`web/src/cache.ts`): the last answer of each view's endpoint stays in the page's memory (browser-page scope), so a view switch shows it at once, and in the tab's `sessionStorage` (tab scope), so a reload does too. The block shows it with "Updated hh:mm · refreshing…" and replaces it when the fresh answer arrives (stale-while-revalidate). When `/api/changes` moves, every cached answer is marked stale ("new data, refreshing…"). The tab's copy is encrypted (AES-GCM) with a key that only the running server holds in memory (`/api/tab-key`); entry names are hashes, so the endpoint (a company or page name) is not readable either. The browser may keep `sessionStorage` on disk to restore a session; without the server's key that copy cannot be read, and a restarted server's new key drops it. The token is never in it. When the `/api/tab-key` call fails (a 401 right after `careerbrew web rotate-token`), the page keeps the cache in memory and asks for the key again on its next read, so after a fresh sign-in the tab's copy works again without a reload. `careerbrew config set web_tab_cache false` keeps the cache in memory only, and the page asks for the key only once.
- **Forms in a cached block** keep what you type when the fresh answer (or a live refresh) replaces the cached one. A form is never keyed on freshness or on a value each read changes, so it does not mount again: the Goals form takes the fresh lists and keeps the goal you are typing (an edit stays on its goal, found by id, or becomes a new goal when that goal was removed elsewhere), so a save never drops a goal added elsewhere; a Teach me step is keyed on what it is (`stepId`), not on the `started` time the server stamps on every read, and its exercise editor saves typed code to `teach/drafts.json` 500 ms after the last keystroke, showing "Not saved: \<reason\>" with the fix when a save fails until a later save succeeds (issue #857); the PM update box takes a new draft only while it holds no unsaved typing. After an Accept, Dismiss, or answer on Today, the day log that the POST returns shows until each read brings its next answer; both reads start again at once, so an answer sent before the POST never replaces it (issue #847). Settings, Week's new task, and the other forms keep their state outside the cached block.
- **Spacing**: one token, `--space-4` (16 px), is the gap between every stacked card, grid row, and column (`.stack`, `.grid`, `.split`, `.columns`); every view sits in one `.stack`, so no two blocks touch.
- **Tests**: `web/e2e/blocks.spec.ts` (run by `tests/e2e/us-58-action-feedback.sh`) opens every view with its reads held and checks a visible loading label within 100 ms (300 ms on hosted CI, whose shared runners add scheduling delay), then fails them and checks an error with Retry, retries, checks a gap of at least 8 px between neighbouring cards, then reloads with every read held and checks the cached data and its "Updated" note. On Dashboard and Today it holds one block's read and checks that the other blocks show their data meanwhile, then fails it and checks that only that block shows the error and Retry loads it. It also moves `/api/changes` while a view is closed and checks that switching back says "new data, refreshing…". Unit tests: `web/src/blocks.test.tsx` (the block states, the stale note after `/api/changes` moved, and the encrypted tab copy), `web/src/cache.test.ts` (a failed tab-key call is asked again; an off answer is not), `crates/cbcli/tests/port_map_2088_web.rs` (block endpoints, the shared build, the tab key, the warmer). Typed text across the swap: `web/src/teach.test.tsx` (Goals and a Teach me step, plus exercise draft save failure, retry, and stale-save race), `web/src/daylog.test.tsx` (the PM update box), and `web/e2e/inputs.spec.ts` ("Goals: a title typed while the view shows its last answer…", which holds the fresh read while it types, and "a failed exercise draft save says Not saved with the fix, and the next keystroke saves it").
- **Link navigation** (issue #311): an unmodified click on a navigation link sets the hash and notifies the route store (`followLink` in `web/src/router.ts`) inside the click itself. `useRoute` reads the URL with `useSyncExternalStore` (subscribed to `hashchange` and `careerbrew:route`), so React commits the destination and its loading label in the click's own task before paint, instead of waiting for the browser's queued `hashchange` event and then scheduling a yieldable concurrent render. Modified clicks (Cmd, Ctrl, Shift, Alt, middle button) and Back/Forward still go through the browser and `hashchange`.
- **Loading-label timing**: the original macOS run recorded 118.2 ms from click to label. It did not record when the browser delivered the hash change. The hosted e2e job records click-to-hash-change, click-to-visible-label, a same-page layout probe, and how many API reads started before the label for each view while its reads are held (`CAREERBREW_US58_RECORD`, printed in the job log and summary). Goals opens 20 times from a cold cache and checks each open against the 100 ms product target; the other views keep the 300 ms CI hang guard. The label sample measures visible text in the DOM, not physical screen paint. The target is zero misses of 100 ms in 20 hosted macOS runs. If two or more runs miss, compare with the same-page layout probe.

Week clears **New task** only if the saved title still matches the field.
If the save fails, the title stays available for retry.
The explanation report form also keeps edits made while a report is sending (#3378).

## Block order and paging

Opening a report link shows the page that contains it.
Previous keeps the report open in the reader.
The URL keeps an explicit first page (`runs=1`) when the open report is on a later page (#3379).

Today’s Show all stays available while open asks refresh. A response for the older, shorter list cannot replace the expanded result.

Issue #146 (US-73). Each view puts the block you act on first at the top, and no list of live data makes a page grow without limit.

- **Order**: the table below lists each view's blocks, top to bottom, by what you act on first. Each block carries `data-block="<id>"`. The ids and their order live in one place, `VIEW_BLOCKS` in `web/src/order.ts`. `web/src/order.test.ts` fails when this table and `VIEW_BLOCKS` differ. `web/e2e/order-paging.spec.ts` opens every view and fails when its first block, or the order of its blocks, differs from `VIEW_BLOCKS`.
- **Paging**: a list of live data shows one page of rows, a "Showing 1–10 of 48" line, and Previous and Next. The rows per page are in the last column (`PAGE_SIZE` in `web/src/order.ts`). A list that fits on one page shows neither. The most important rows come first: by priority where a row has one, then by time. A page past the end (for example after you accepted rows) shows the last page. `web/e2e/order-paging.spec.ts` answers every paged list, view by view, with more rows than its page, and fails when one shows no pager or more than one page of rows. The control inventory (US-72) shows Today with more suggestions than a page, so Previous, Next, and each filter button need their entry in `web/e2e/controls.json`.
- **Filter**: a list with a filter (careerbrew's suggestions, by kind; Job hunt's suggestions, by tier) shows one button per value, with its count. Choosing one goes back to page 1. A list can add filters as selects and a sort (issue #147): careerbrew's suggestions filter by project and priority (`suggestions-project`, `suggestions-priority`) and sort by age, priority, project, or kind (`suggestions-sort`). Each filter counts the rows the other filters keep. A group of alike suggestions counts as one row.
- **The URL keeps your place**: each list's page and filter live in the hash after `?`, for example `#/today?suggestions=2&suggestions-filter=agent-task`; Week keeps its day count there too (`days=14`). A reload keeps them; a link to a view starts on page 1. The app changes the hash in place (`history.replaceState`), so paging adds no Back steps. The app owns this part of the hash and writes bare tokens only: each key and value is 1 to 40 of `a-z`, `0-9`, and `-` (`parseState` and `withState` in `web/src/router.ts`); anything else is dropped. Typed text (a Library or Actions filter, a company name) never goes there, because the URL lands in the browser's history.
- **Folded blocks**: a folded block shows its count in its header, for example "Closed (12)". Notifications' Closed and Today's Housekeeping start folded. A notification link (`#/notifications/<id>`) opens the fold and the page that holds it; Reports opens the page of the run it shows.
- **Not paged**: reference lists with their own filter box (Library pages, Interviews companies, Actions), fixed lists (Review's metrics, Settings, the goals), lists you build one click at a time (Job hunt's chosen dream, target, and practice companies), a sample you mark row by row (Job hunt's profession samples, 30 rows at most, folded), and lists that one day bounds (a day's agenda, Tomorrow, the next workday's plan, a horizon's top tasks). Interviews' company page keeps its order: the loop, AI tools, values, sources.
- **One pager**: `Paged` and `Fold` in `web/src/pager.tsx`, with the page math and `usePaging` (the hash) in `web/src/paging.ts`. A new list uses them. The filter buttons show only for a list longer than one page, or while a filter is chosen, so All can clear it. `web/src/pager.test.tsx` covers the page math, the hash, the filter, the focus page, and the fold.

| View | Blocks, top to bottom | Paged lists: rows per page, order |
|---|---|---|
| Dashboard | `pm-draft-link` Open daily update in Today · `first-run` Getting started, until every step is done or you hide it · `horizons` Right now, then Today to This company · `tomorrow` Tomorrow · `commitments` promises you made, until you close them (US-99; shown only when one is open) · `stale-sources` stale project sources · `time-saved` minutes saved per week (US-86) | `commitments` 5, overdue first, then by due day · `stale-sources` 5, never checked first, then the stalest |
| Teach me | `step` the current step · `goal` Upcoming goal · `today-steps` today's steps and minutes · `feedback` Help the teacher improve | none |
| Today | `open-asks` open asks · `questions` Questions for you · `suggestions` careerbrew suggests · `next-step` Next step · `first-run` Getting started, until every step is done or you hide it · `plan` today's plan (agenda, tiles, results of the day) · `active-now` Active now · `pm-update` the PM update draft (edit, Copy update, Send) · `day-log` Done today and the next workday's plan (Blockers, Risks, Housekeeping) · `earlier-days` Earlier days | `open-asks` 10, newest first (issue #275; the server sends the 50 newest, Show all the rest); `questions` 5, best first (kinds you answer, then oldest; see feedback-signals.md); `suggestions` 10, best first (what you accept, then oldest; kinds and sources you keep dismissing sink), filter by kind, project, and priority, sort (best, oldest, newest, priority, project, kind), a group as one row; `done-elsewhere` 10, folded, newest first; `results` 10, newest first; `done` 10 per group, in time order; `blockers` 5; `risks` 5; `housekeeping` 5, folded, stalest first |
| Work day | `workday-needs-you` Needs you · `workday-goals` Goals · `workday-commitments` Commitments · `workday-projects` Projects · `workday-steps` Steps · `workday-updates` Updates | none |
| Standup | `rows` each row you report on · `groups` your other work, by group | `rows` 10, in report order; `group` 10 per group, in report order |
| Notifications | `open` Open · `closed` Closed, folded · `rules` the rules line (first while notifications are off: Turn on is then the one action) | `open` 10, unread first, then by priority; `closed` 10 |
| Goals | `upcoming` Upcoming goals · `long-term` Long-term goals | none |
| Week | `plan-ahead` the days to show and Add a task · `days` the day columns | none (the day count is in the hash) |
| Command center | `search-companies` Companies to apply to (Target companies without a job-switch file) · `search-study` Study plan · `search-measures` Measures · `search-target` Target and timeline · `search-openings` Latest openings · `search-news` This week's job news · `search-hours` Hours | none (each list shows its top rows: 3 actions, 8 openings, 12 companies, 12 live applications with prep and follow-ups selected before the cut, 4 study weeks then Show all) |
| Job hunt | `search-next` Next 3 actions · `search-pipeline` Pipeline · `board` Jobs board from Notion · `strategy` Season strategy · `tiers` your dream, target, and practice companies · `job-suggestions` Suggestions: you choose · `profession` Is another profession realistic? (US-131) | `job-suggestions` 10, dream first, then target, then practice, filter by tier; `board` 10, by Want |
| Interviews | `companies` Companies · `patterns` shared patterns · `voice` Practice by voice | none |
| Practice | `card` the card to recall · `progress` Progress | none |
| Library | `pages` Pages · `reader` the open page | none |
| Indie | `indie-summary` All projects, the ones that need you first, with a totals footer · `indie-projects` one card per project | none (every project shows: the list is your own bets) |
| Work | `promotion` Promotion case · `gaps` What is missing · `tasks` Tasks by priority · `watched` Watch list (a prep project's card shows its readiness gates, issue #276) · `active-now` Active now · `agents` Agent activity · `projects` Projects · `projects-active` and `projects-inactive` (on `#/work/projects`, issue #520) · `evidence` Recent evidence | `tasks` 10, by score; `watched` 5, by name; `agents` 5 projects, a project with a running agent first, then newest event first; `projects` 10, ranked projects first in rank order, then each parent before its children; `projects-active` 10, by name; `projects-inactive` 10, most recently paused first; `evidence` 10, newest first |
| Review | `metrics` Outcome metrics · `handovers` Hand-overs to Python (only when the Rust server serves the page) | none |
| Reports | `runs` Run pages · `reader` the open run page | `runs` 10, newest first |
| Actions | `list` Actions · `runner` the chosen action | `data.set` hides profile values in the result; the local request carries them. `work.project.set` accepts a quiet date or `none`. `work.project.rules` reads standing rules; `work.project.rules-set` confirms replacement or removal. A confirmed action's checkbox supplies its CLI `--yes` flag, so the form does not ask twice. Each run clears the tick (success or failure), so a second send needs a new tick (issue #845). `float` (`number`) fields render `step="any"` and `inputMode="decimal"` so decimals like `1.5` pass browser constraint validation; `int` fields keep `step="1"` (issue #844). A list field keeps its raw text while you type and splits on commas (trimmed, empty parts dropped) only when you press Run; `Add <field>` switches it to one input per item with add and remove rows, where a comma inside one input stays in that item (issue #843). |
| Setup | `watcher` Day watcher · `connectors` Connectors · `settings` Settings · `machine` This machine · `plugins` Plugins · `policy` Merged policy | none |

## Loading and errors

Live reads for the same selection can overlap (#3377). Week shows the first completed schedule even if the next poll has started another read.
An older answer cannot replace a newer schedule on screen or in the page cache. If the latest read fails, the schedule stays visible with a warning.
Changing the selection, reloading after a save or leaving the view discards outstanding answers.

The PM update block exposes a content-free `data-daylog-fresh` state. Copy update is disabled until the current read succeeds and live refresh is available. Pending, cached, failed and superseded loads are not fresh. The source-health expiry story waits for the marker and the observed setup requests before its baseline, then checks for later writes (`health-setup.spec.ts`, `live-source-health.spec.ts`).

Every form, button, and inline answer shows a "working" note (Saving…, Sending…, Adding…, Running…) and disables its button while the request runs. When it fails, an alert shows the server's message and a **Fix:** step: start careerbrew (`careerbrew`) when the server does not answer, reopen the link (`careerbrew open`) on 401, see Setup on 403, reload on 404, check the input on other 4xx, and check the server log or `scripts/doctor.sh` on 5xx. What you typed stays in the box. A block whose data fails to load shows the same alert, with Retry (see Blocks above). A button with nothing to act on yet (Add task with no title, Open loop with no company, a long-term goal's Add with nothing typed) is disabled, so no click does nothing. The shared pieces are `web/src/act.ts` (`useAct`, `explain`) and `web/src/act-status.tsx`; `web/e2e/feedback.spec.ts` checks both states in every view. Quick input loses nothing (issue #3101): the PM update is called saved only when no later save waits, and Earlier days shows the log of the day chosen last. Text typed just before the box goes away (a new day, another view) is saved for its own day. A view control that reloads its data only when an action succeeds calls `api.runActionOrThrow` inside `useAct().run`: `POST /api/actions/<name>` answers 200 with `exit !== 0` when the CLI fails, and `runActionOrThrow` turns that into the alert (issue #856). The Actions runner shows arguments only on success. A failed check keeps its report with private parts removed.

### Source-health expiry stability (#1144, 2026-12-21)

- **Hypothesis**: Rebuilding Today across a minute boundary during working hours changes the saved plan even without new intake. Starting synthetic work after the test window should keep the version stable while real time still advances.
- **Measurement**: Compare watched file metadata across the boundary. Run `npx playwright test live-source-health.spec.ts --grep "both views expire"` from `web/` on five fresh Linux runners.
- **Success**: All five runs keep the initial version through both views’ expiry and change it after intake. No retry and no change to the timeouts.
- **Pivot**: If one version changes early, trace the changed path to its writer before changing the fixture again.
- **Anchor**: [Playwright, Best Practices (2026)](https://github.com/microsoft/playwright/blob/v1.59.1/docs/src/best-practices-js.md#make-tests-as-isolated-as-possible) and the original expiry failure (Actions run 50943710936, 2026).

The live fixture uses the real clock near local noon to keep both incidents on the same date.
Its workday starts at 14:00. Starting later keeps the remaining work minutes constant
when Today rebuilds the plan after a minute boundary. After both views expire, the test
reads Today again to exercise that rebuild. If the version moves, the test reports the
relative paths, sizes, modification times in nanoseconds and inodes that changed under
the fixture’s `work/` and `day/` folders. It reads no file contents for that comparison.

For five isolated Linux samples, run
`gh workflow run visual-pictures.yml --ref <branch> -f source_health=true`.
This mode runs just the expiry case in each job and skips picture generation.

## Words, not ids

A page shows words, never an id or a setting value (#1624).
The web app sends the header `X-Careerbrew-Labels: 1`.
The server then adds `<field>_label` next to each id in a JSON answer.
`crates/web/src/labels.rs` is the one place that turns an id into words.
Web code shows `x_label ?? x` and never maps an id itself.
A setting value gets words only when that setting has a fixed list of choices; every other value shows exactly as saved, in `code`.
A project id is what you type in commands, so its readable name never comes from the word list, and the exact id shows beside it.
The id stays in links, keys, and text in `code` that a person types.
The Goals form posts its lists back, so the web code drops the `_label` fields before it sends them.
`web/e2e/labels.spec.ts` opens every view and fails when an id shows as text.

## Bad input

Actions keeps the exit code and shows the reason that a command failed (#3275).
For example, an invalid number of hours shows the allowed range. An empty title says what is missing.
When a check returns exit 1, the report still shows which checks failed and what to do.
On failure, the server keeps all standard output and the reason lines from standard error. It omits the argument list.
It masks home paths, absolute paths, data folder paths and email addresses. Time zones, web links and repository paths stay readable.
A refusal that says nothing changed still returns HTTP 400 with its repair.
The server masks the report before keeping its first and last 10,000 characters if it exceeds 20,000 characters.
The browser applies the same mask to replies from older servers. Alerts outside Actions trim whitespace and drop the leading `error: `.
An empty answer shows the exit number and a next step.

The API returns 400 with an `error` message for bad input: a bad due date, hours that are not a number from 0.05 to 200 (NaN and Infinity included), a non-number `days`, a body that is not a JSON object, deeply nested JSON, or a bad `Content-Length`. An unknown task id answers 404. A read (GET) takes no input but its query and path, so when a view fails on a broken data file or a code bug it answers 500 `server error: ...`, not 400: the page then says to check the server, not what you entered. Any other unexpected exception (`yaml.YAMLError`, `OSError`, `EOFError`, a subprocess timeout) in a GET, a POST, or `/api/session` also answers 500 `server error: ...` instead of closing the connection, so the page shows the 5xx fix ("careerbrew hit an error") rather than "careerbrew is not answering" (issue #840). That failure writes a `web.api` event with `status: error` and the error class, and logs the class with its code frames (never the exception message, which can quote a data file) to the server's stderr, `private/logs/web.log` for a background server (issues #841, #840). For a POST that passes the guard and targets a known control, the server writes `web.act` before it sends the reply. A client can read the event immediately, even for a 500 response with `status: error` (#1053). When a command run from Actions (`POST /api/actions/<name>`) raises past `cli.main`, `actions.run` keeps everything the command printed, appends `error: <class>: <message>`, and returns exit code 2 to the owner's browser (issue #840). Responses are strict JSON: a non-finite number is sent as `null`. It never drops the connection.

## Test resources

When a web test controls a reply, wait for the request handler to install its callback (#3393). The grade alert can appear before the second card read starts.
When checking the initial values of live and static views, start polling after both appear. The first successful poll immediately refreshes the live view (#3377).

Web unit tests use one to two file workers, clamped to available CPU parallelism.
The Node-only Vite config uses the development-only `@types/node` declarations
for its built-in CPU query. This bounds the test process pool; it does not change application behavior,
assertions or waits. Vitest CLI worker options still override the default. Run
`cd web && npm test -- --run` normally. For the full gate on this Mac, use
`UNIT_JOBS=2 E2E_JOBS=2 CHECK_EVALS=1 heavy-run scripts/check.sh` from the repo root. The
E2E runner default is unchanged.

Source notices explain that recent work may be missing and give a plain request
to Claude for setup, restart, or refresh. Technical repair commands stay in the
health API for agents; the notice asks for no file path.

For a local comparison, `CAREERBREW_BROWSER_RECEIPT` may name a new private file. It holds test and project identifiers, so keep it local. The file records the identity comparison only; keep the story exit status as separate evidence. A failed write does not publish a partial receipt. Build the current web app before running US-72 directly.

In Interviews, open **Tips and traps** to see the source links beside
each piece of advice. **Open loop** checks alternate names even when
the list filter has no matching display name.
Link numbers follow the order of the Sources list. Hover over a number for the source title.

### Browser shard and native readiness coverage (#303, #1225)

- **Hypothesis**: Two shard lists cover the full Playwright list once. The launcher chooses the requested backend and signals readiness only for its own port after the handler responds.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test story_controls --test browser_fixtures --test repair_fixture`. Compare the controls with `test_e2e_lib.py` and `test_playwright_server.py` at `1568e3797`. Count `git ls-files '*.py' | wc -l`.
- **Success**: More than 60 distinct discovered identities, 100% coverage, zero duplicates, both backends selected correctly, zero false ready signals and four fewer Python files.
- **Pivot**: Keep the affected tests on any lost assertion, missing identity, duplicate, backend mismatch or premature signal.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

### Native visual picture transport (#303)

- **Hypothesis**: Rust can preserve hosted screenshot transfer, failure logs and inventory rows while rejecting bad checksums and untrusted paths before writing pictures. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-web --test visual_pictures` on temporary screenshots and stubbed GitHub and browser commands comparing statuses, output, inventory bytes and negative controls for paths, checksums, run origin and missing pictures.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/visual-pictures.sh`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

The candidate `cargo run -p careerbrew-web --bin visual-pictures --`
accepts `print`, `fetch`, `failures`, `rows` and `draw`. Run `draw` on
the hosted Linux runner only. The comparison run decides the result.
The importer validates the drawing run and all picture paths, hashes
and PNG signatures before writing. It refuses links at output paths.
Review the pictures before committing them. The workflow stays on the
existing script during migration.

### API timing tool migration (#303)

- **Hypothesis**: A Rust probe can check all 28 endpoints (19 fixed and nine focus blocks) and both watcher cycles without missing cache regressions or treating load-dependent latency as a pass criterion.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --bin api-timing` with planted misses and version changes. Compare `--json --check` from the old and new tools on separate synthetic seeds under `heavy-run --exclusive`. Check the table and count `git ls-files '*.py' | wc -l`.
- **Success**: Preserve all endpoint names and ordering, HTTP statuses, cache decisions and report fields. Both first-open passes must hit all 14 warm views. Reads and the idle watcher must cause zero version changes. Require zero missed negative controls, no surviving server and one fewer Python file (459 to 458 at `65e9a2def`).
- **Pivot**: Keep the Python probe for one lost assertion, different cache result, changed version, exposed token or surviving server. Inspect timings without asserting exact times or response sizes.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998). Compare the US-64 probe at `65e9a2def` (2026).

The hosted US-64 comparison in #1178 matched the stable fields of both
reports on independent synthetic seeds. The story now runs the Rust table.
For JSON, run the probe from the repository root with
`heavy-run --exclusive cargo run --quiet --locked -p careerbrew-xtask --bin api-timing -- --json --check`.
Omit `--json` for the table. Each run owns its temporary home, server process
group and loopback token. The probe still calls the existing seed and CLI.
The native tests check the JSON fields and endpoint order.

#### Retire the reference probe (#303)

- **Hypothesis**: US-64 can use the Rust table alone and preserve the JSON contract in a deterministic test.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --bin api-timing`, hosted US-64 and `git ls-files '*.py' | wc -l`.
- **Success**: Keep 28 ordered endpoints, all eight report fields, all six fields per row, both 14-view warm checks and every negative control. Reduce the Python count from 457 to 456 at `12c8879e8`.
- **Pivot**: Keep the reference if one field, endpoint or cache assertion loses coverage or the story fails.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998). US-64 compared independent synthetic servers in #1178 (2026).

### US-59 PM editor seed (#303)

- **Hypothesis**: A Rust fixture can prepare the same encrypted records and learned omission for the real editor, without the Python seed or its shell launcher.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-day --test pm_cut_seed` (refusals), hosted `xtask/tests/pm_cut_seed_app.rs` (the drafts), hosted US-59 and `git ls-files '*.py' | wc -l`. Compare the raw and displayed drafts with the fixed assertions at `949327ba7`.
- **Success**: Three saved edits remove exactly the Other line from the two-line draft. One editor case restores the line with zero saves or file changes. Reject every invalid fixture root before seeding. Reduce tracked Python files from 456 to 455.
- **Pivot**: Retain the old seed on one changed draft, missing warning, unowned write, bypassed check or failed editor case.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998). The US-59 fixture and browser assertions at `949327ba7` (2026) specify the expected drafts.

Playwright starts `pm-cut-seed` from the repository root in its own US-59
directory. The directory must be empty except for the ownership marker.
The process sets an isolated home and clock, then writes an encrypted
review, task, project and three edits. The app's email preview prints a
draft link to a discarded stream. It sends nothing. The seed checks the
raw and displayed drafts saved by the app before starting the server.

The browser test requests Day log, Today and Day log again before it takes
a snapshot. It checks the learned omission and restores the line in the
editor. All records and the server token belong to this story invocation.
The release program (`target/release/careerbrew-native`) still provides the CLI preview and web server.

### Seed and server helpers without Python (#2463)

`pm-cut-seed`, `live-health-fixture` and the commands of `api-timing` run the release program.
A route that still hands over goes to Python through the program's own fallback.
One command still starts Python: the watcher cycle of `api-timing`, until the program serves a cycle after a `work note` (#2509).
Build the program first: `scripts/build-native.sh`.
Each helper stops with that command when the program is missing or, for a release build, old.
The check of the US-59 seed with the real program is `xtask/tests/pm_cut_seed_app.rs`.

### Browser fixture timeouts (#303)

**Hypothesis.** Killing only the direct child can leave its server running.
Give each harness command its own process group and stop the group on drop,
including when the harness unwinds after a timeout. The detached repair
launcher must also watch its original Node owner.

**Measurement.** Run `heavy-run cargo test --locked -p careerbrew-xtask --test repair_fixture timeout_removes`
five times. The command ignores TERM and starts another process.

**Success.** All five runs time out as planned and leave zero group members
within five seconds. **Pivot.** Any surviving process or missed timeout fails
the check. **Anchor.** [POSIX.1-2024, kill](https://pubs.opengroup.org/onlinepubs/9799919799/functions/kill.html)
defines group delivery.


### Saved day links and inbox reopen

The native server accepts compact calendar dates and ISO week dates in saved
day-log links, including URL-escaped dates. It keeps the decoded label in the
response and uses the calendar date to read the saved log. The Dashboard lists
installed plugins and reads the inbox with the shared plugin source inventory.

Reopening a suggestion hidden as done elsewhere saves the owner's choice to
keep it open and rebuilds the day log. The same control rejects a suggestion
that is already open.


Today and Right now can suggest an open feed ask that fits before the next
meeting or workday end. They leave out future asks and links with credentials.
Today can also suggest a task that fits in the free time outside its plan.
Week accepts the URL-escaped day counts a browser can send.


The Jobs view refreshes a stale strategy in memory when career-ops reports
change. It leaves the saved strategy in place. Job selection, task and
approval controls stop before a write when they cannot read their saved
records. A task edit also upgrades links stored in the older single-link field.

## Work day write paths

The Work day page only reads. Each part of it has one command that writes it.
Needs you uses the current question on a blocked step, even after an interrupted replacement.
Clearing the ask closes the question when the step is saved. Restarting a step keeps the previous result in history until the new run finishes.
If the draft or feed cannot be checked, verify delivery in the thread before sending.
Goal updates keep the full line after collapsing whitespace. Adding the first goal refreshes an open page.

| What the page shows | Command |
|---|---|
| A step's status, summary, link and needs-you text | `careerbrew day update <step>` |
| A question in Needs you | `careerbrew day question add` |
| A draft in Needs you (you send it yourself) | `careerbrew draft replace <target>` |
| A goal in Goals | `careerbrew goals set` |
| The goal a project or promise is under | `careerbrew work project set <name> --goal "<text>"` (`none` clears; a child takes its parent's goal) |
| A goal's status line for today | `careerbrew day update <step> --goal "<text>" --goal-line "<line>"` (an empty line clears) |
| A commitment | `careerbrew work promise add` |
| A project's last update | `careerbrew work project update` |

Projects and Commitments group their rows by goal once one of them has a goal. The rows with none are under "Not under a goal". A goal with no status line and no project update today starts folded.
