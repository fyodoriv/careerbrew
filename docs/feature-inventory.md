# Feature inventory

Use this index to find the workflow for a CLI action, web view, user story, agent skill or agent command. The [ranked guide](features.md) explains the benefits, attention estimates and scoring.

Snapshot coverage is 44 workflows, 305 registered actions, 19 web views, 140 user stories, 42 skills and 1 repo-owned agent command.

Each entry has one primary home. Other workflows can reuse the same action or view. The shared action catalog lists command arguments, browser availability, confirmation requirements and agent notes. A command in the catalog may have role or policy checks when it runs.

[Read errors](web.md#read-errors-3274) lists the views that distinguish unavailable records from empty results.

## Panel places

The selected [work panel](user-stories.md#one-work-panel) has **Today**, **Jobs**, **Practice** and a **Menu**.
Each workflow below names its one primary place.
The web view IDs stay as old links into those places.
This is the target design; see the [pre-registration](agent-hosts-development.md#one-desktop-work-panel-us-115-us-124).

## Source maps

- CLI action IDs come from the [generated registry](../crates/cbcli/registry/registry.json). Read `.actions` from `careerbrew actions --json` for the live catalog and `careerbrew <command> --help` for usage.
- The native [version and checkout queries](agent-commands.md) run before action dispatch. They have no web form or event.
- Web view IDs come from the [router](../web/src/router.ts). View controls, blocked views and detailed routes are in the [web guide](web.md). [Request recovery](web.md#recovering-from-a-failed-request-3275) covers deadlines, retries and stale views.
- Acceptance and metric IDs come from the [user stories](user-stories.md). Read the story for its test, outcome metric and linked skills and views.
- Agent skill and command names come from [skills/](../skills/) and [commands/](../commands/) (see [Agentfile.yaml](../Agentfile.yaml) and [host setup](agent-hosts.md)). The [skill description checks](agent-hosts-development.md#skill-descriptions) cover length and request matching.

## By workflow

<a name="standup"></a>
### Evidence-backed standup

**Work · Rank 1.** Standup, `careerbrew work standup`. [Workflow guide](integrations.md).

**Setup (3/5)** — Configured reports and evidence.

- **Panel** — Today
- **Actions** — `work.standup`
- **Web views** — `standup`
- **Stories** — `US-65`, `US-95`
- **Skills** — `careerbrew-work-companion`

<a name="search"></a>
### Job-search command center

**Job search · Rank 1.** Command center flags study weeks over your hours. Set your pace with `careerbrew jobs search-start --hours-per-week`. [Workflow guide](web.md).

**Setup (2/5)** — Personal role and search target.

- **Panel** — Jobs
- **Web views** — `search`
- **Stories** — `US-117`

<a name="data"></a>
### Local data, role boundaries and private browser access

**Foundation · Rank 1.** `careerbrew data status`, `careerbrew privacy scan`. [Workflow guide](privacy.md).

**Setup (1/5)** — First setup. Backups and pairing have their own setup.

The native privacy scanner can check an explicit checkout or just its staged changes.

- **Panel** — None; it protects every tab
- **Actions** — `data.status`, `data.encrypt`, `data.decrypt`, `data.edit`, `data.set`, `data.show`, `privacy.scan`, `web.rotate-token`
- **Stories** — `US-13`, `US-37`, `US-43`, `US-71`
- **Skills** — `careerbrew-privacy-guard`

<a name="today"></a>
### Today, Dashboard and day planning

**Work · Rank 1.** Today, Dashboard, Week, `careerbrew day next`. Week and the morning notice show the calendar repair. Study times stay visible as unconfirmed. Week hides task limits if a workday has missing calendar data. Accepting a goal from a notification keeps the saved schedule and explains why. Free time is an upper bound after a partial read and unknown if all calendars fail. [Workflow guide](web.md).

`day next` can suggest a higher-ranked task due today or overdue if it fits the free slot. It keeps the saved plan.

With a study goal and no tasks yet, `day plan` and `day next` can schedule study without creating a task file.

Today's plan uses the time left in the workday, including when you approve a goal. An owner can use `goals set` to queue a later goal while the nearer one still drives today’s plan, and `goals remove` to drop one by its title. `goals add-long-term` leaves that plan unchanged. The `day plan` report lists tasks that need to be split or moved.

The native planner and work focus use the selected team's work hours, work days, and project priorities when there is no personal override.

The native PM grade uses the selected team's target level on the generic ladder and keeps the command's usual output visibility.

**Setup (2/5)** — Projects and calendar improve the plan.

- **Panel** — Today; week and longer horizons under Menu
- **Actions** — `day.plan`, `day.next`, `work.plan`
- **Web views** — `today`, `dashboard`, `week`
- **Stories** — `US-24`, `US-25`, `US-36`, `US-41`, `US-63`, `US-3013`, `US-3051`
- **Skills** — `careerbrew-day-planner`, `careerbrew-meeting-invite` (a chat thread to an invite you approve), `careerbrew-meeting-deck` (slides for a meeting, checked and reviewed)

<a name="connect"></a>
### Connectors and corporate setup

**Foundation · Rank 5.** `careerbrew connect`, `careerbrew plugin verify`, `careerbrew machine ready`. [Workflow guide](corporate-machine.md).

**Setup (5/5)** — Employer-approved provider, tool permissions, sign-ins and plugin policy.

- **Panel** — Menu (settings)
- **Actions** — `plugin.add`, `plugin.remove`, `plugin.list`, `plugin.refresh`, `plugin.new`, `plugin.verify`, `connect`, `secret.set`, `connectors.list`, `machine.ready`, `machine.split-plugin-evidence`
- Today shows one Outlook reconnect command above the plan. Setup keeps the connector steps.
- **Native connector inputs** — Explicit secret references for verification, and existing Outlook device sign-ins for collection.
- **Stories** — `US-12`, `US-14`, `US-22`, `US-40`, `US-42`, `US-55`, `US-81`
- `plugin list --json` reports Python use and scan coverage. Checkup also flags user LaunchAgents that need the launcher.
- Plugin checkups read and record local history with `careerbrew checkup-runs`.
- **Skills** — `careerbrew-corporate-plugin`, `careerbrew-corporate-setup`

<a name="handoff"></a>
### Day wrap, handoff and session recap

**Work · Rank 5.** `careerbrew day wrap`, `careerbrew day handoff`, `careerbrew day sessions-page`. [Workflow guide](integrations.md).

**Setup (2/5)** — Workday logs and session records.

Native `day wrap` uses the selected team's end time and wrap duration when there is no personal override.

`day handoff add lessons <text> --skill <name>` saves a skill's run lesson. On a pull-only or corporate checkout it goes to your private store, so the checkout stays clean.

- **Panel** — Today
- **Actions** — `day.handoff`, `day.end`, `day.wrap`, `day.sessions-page`
- **Stories** — `US-85`, `US-106`, `US-115`

<a name="backup"></a>
### Encrypted backup and machine pairing

**Foundation · Rank 5.** `careerbrew backup create` writes a verified restic snapshot. Pairing shares permitted settings through `careerbrew sync export`. Use `--scores` on export and import to move public AI lesson scores by hand in either direction. [Workflow guide](privacy.md#backups).

**Setup (4/5)** — Backup key or trusted pairing material and second machine if needed.

- **Panel** — Menu (settings)
- **Actions** — `backup.create`, `backup.verify`, `backup.restore`, `pair.init`, `pair.join`, `sync.export`, `sync.import`
- **Stories** — `US-08`, `US-15`

<a name="indie-dashboard"></a>
### Indie dashboard

**Indie · Rank 5.** Indie, `careerbrew indie dashboard`. [Workflow guide](indie.md).

**Setup (3/5)** — Personal role, project list and metrics sources.

- **Panel** — Menu; personal machine only
- **Actions** — `indie.dashboard`
- **Web views** — `indie`
- **Stories** — `US-119`
- **Missing checkouts** — The owner's web view still shows saved bets, measurements, and income.

<a name="job-scan"></a>
### Job discovery, reports and shortlist

**Job search · Rank 5.** Job hunt, `careerbrew ops run scan`, `careerbrew jobs levels`, `careerbrew jobs market`, `careerbrew jobs choose`. [Workflow guide](career-ops.md). [Pay facts and cashcast](cashcast.md).

**Setup (2/5)** — Personal role, career-ops setup and any required source sign-ins. The `ops.install` result shows Git and npm diagnostics.

- **Panel** — Jobs; personal machine only
- **Actions** — `jobs.choose`, `jobs.unchoose`, `jobs.levels`, `jobs.levels-sign-in`, `jobs.market`, `ops.coverage`, `ops.install`, `ops.mode`, `ops.run`, `ops.status`
- **Web views** — `jobs`
- **Stories** — `US-48`, `US-126`, `US-128`, `US-132`
- **Skills** — `careerbrew-job-hunt`, `careerbrew-career-ops`, `careerbrew-linkedin-search`, `careerbrew-job-market`

<a name="promises"></a>
### Personal commitments

**Work · Rank 5.** Dashboard, `careerbrew work promise list`. [Workflow guide](web.md). It also keeps the questions you sent and nobody answered: record one with `careerbrew work promise add "<question>" --ask --to <who> --link <message link>`.

**Setup (3/5)** — Tracked projects and approved message sources for detection.

Native promise scan recognizes owner plans, team commitments and short replies. A scope clarification in the same thread updates the open promise. The day plan puts overdue and current-week chat promises before PM promises. The scan can add a promise from a retained outgoing message. It keeps the matching thread recipient and source link and skips an event that already has a promise. The promise list follows the installed plugin’s business-reading policy.

- **Panel** — Today
- **Actions** — `work.promise.list`, `work.promise.scan`, `work.promise.add`, `work.promise.accept`, `work.promise.stats`, `work.promise.done`, `work.promise.dropped`, `work.promise.step`
- **Stories** — `US-99`

<a name="pm"></a>
### PM update, ladder grade and promise outcomes

Clear a saved PM update and leave the box to restore the generated draft after saving.
If you change the message or destination while Slack replies, Today shows “Changes not sent”.
Dashboard keeps the day visible while it refreshes and enables Copy update when fresh text arrives.
Today can still copy unsaved edits.
If you keep typing after you click Answer, only the submitted words are saved. Use Copy answer to keep the longer version.

If saved PM records are unreadable, restore them before recording what you sent with `day pm-sent`. The native command checks the saved draft, receipt, and edit history before it replaces sent text or updates linked promises.

**Work · Rank 5.** Today, `careerbrew day send`, `careerbrew day pm-grade`, `careerbrew work promise outcomes`. [Workflow guide](integrations.md).

**Setup (3/5)** — Projects, ladder and evidence improve the draft.

Native PM send and PM grade use a saved edit when one exists. PM grade can build its draft from the supported saved calendar, project and evidence records used by the day log. Slack send checks for earlier attempts under the send lock. The native PM send checks the saved day log, shown draft and Slack send state before writing a new draft. If a record is unreadable, the command names the affected record and asks you to restore it before retrying.

Slack confirmation stops if the destination or message differs from the latest visible CLI preview for that day. A successful post clears the preview.

The send command uses the selected team's PM settings and saved draft. On a terminal or under a plugin grant, it shows the lines behind content checks. The send command checks the feed and sent-state locks before rebuilding the log. A blocked lock leaves the current log and send records untouched. PM reference checks use the same word boundaries for pasted Unicode text as the Python command.

Today has one Copy update beside the daily draft. Dashboard opens the draft in Today. The copy action waits for a fresh day log and uses the text in the editor.

- **Panel** — Today
- **Actions** — `day.send`, `day.pm-sent`, `day.pm-grade`, `work.promise.outcomes`
- **Stories** — `US-59`, `US-88`, `US-110`

<a name="proof"></a>
### Private proof pack and LinkedIn draft

**Work · Rank 5.** `careerbrew work linkedin --pack`. [Workflow guide](privacy.md).

The native LinkedIn draft uses the plugin’s public metrics policy. It uses a
remote business model when the plugin explicitly allows the route and the
HTTPS host. The native proof pack keeps approved links on the private
report and lists only counts in the report summary.

**Setup (3/5)** — Work evidence. A plugin can supply extra proof rows.

- The public draft keeps ordinary phrases such as “help desk triage” and checks the result for sensitive terms before saving.
- **Panel** — Menu (work evidence)
- **Actions** — `work.linkedin`
- **Stories** — `US-16`, `US-118`
- **Skills** — `careerbrew-linkedin-profile`

<a name="projects"></a>
### Project registry, priorities and source checks

**Work · Rank 5.** Work, `careerbrew work project list`, `careerbrew work priority show`. [Workflow guide](web.md).

Native priority commands use saved project links and daily work results in their counts. A saved ranking takes precedence over a plugin or team default. The native ranking accepts simple bracket classes and repeated stars.
`work project set <name> --goal <text>` puts a project under a goal; the Work day page groups by it and shows the line that `day update --goal --goal-line` saves.
`work project set <name> --focus focus|background|none` sets which projects matter now; lists, the session list and the day brief put focus first.
`work project set <name> --window-before <text> --window-days <n>` opens sessions only before a matching calendar meeting. Public holidays count as workdays when they are in `work_days`.
`work project source --remove` prints a command that restores the last source removed from that project.
On a pipe without a business access grant, `work project list --json` lists active sources in `.projects` without project titles, check messages or update text.

**Setup (2/5)** — Project names, priorities and optional linked sources.

A confirmed `work project remove` deletes the record and keeps its notes,
tasks and priority entry. Resolve parent and link references first.
Use `work project rules-set` with `--yes` and either `--text` or `--clear`
to replace a project's standing instructions.
If another writer saves while `data edit work/projects.yaml` is open,
the editor refuses the stale save. Reopen the file and apply the edit again.

`work project check <name> --since` lists sources to read without changing their check times. For a local document or memory source it checks the file timestamp.

`work project source <name> doc <ref> --crucial on` marks a document that each watch pass checks: a local file by its content, a remote document by the change time of the Google Drive connector or `--changed-at`. A change adds one dated project update, and the live session of the project is told once. A document that cannot be read is named with its reason. A given time counts for the next pass only, so an old time never hides a failed read. The text of a document is only hashed.
Rust can also read changes through the configured GitHub, Jira, Slack or
Google Docs connector when business reading is on. Absorb can save the
fetched notes in the project's memory or the nearest parent's memory.

- **Panel** — Menu (work evidence)
- **Actions** — `work.priority.show`, `work.priority.set`, `work.priority.remove`, `work.project.add`, `work.project.set`, `work.project.import`, `work.project.source`, `work.project.check`, `work.project.list`, `work.project.archive`, `work.project.unarchive`, `work.project.remove`, `work.project.show`
- **Stories** — `US-50`, `US-60`, `US-70`, `US-77`, `US-82`

<a name="collect"></a>
### Work evidence and day watcher

`day history` sums manual asks by local day from the event log. The target is zero. A new reply request must name a thread and use the `manual` source or the `operator-pointed` tag. Each live cycle counts a thread once and separately counts matches in the watcher’s prior follow-ups. Only the counts enter the log. A day without work steps appears only for a positive count. It is labeled “asks only” and excluded from the workday total.

**Work · Rank 5.** `careerbrew work collect`, `careerbrew day watch`, `careerbrew day results`. [Workflow guide](integrations.md).

After a restart, choose **Resume** in Setup to start a paused watcher again. If no watcher is running, `careerbrew day watch resume` exits 1 and keeps the checkpoint. Run `careerbrew day watch on` to start it. A quiet cycle catches up a daily log that is older than its saved results.
Today warns once if the watcher could not update. Run `careerbrew day watch status` for the reason. The warning clears after a successful reload.
On a permitted terminal, `day results --show` lists titles in chronological order with local times. Undated rows come first.

**Setup (3/5)** — Repositories or approved work sources and watcher setup.

If a linked day folder holds a sealed results log, restore the original
key before reading it. Neither the results reader nor watcher status creates a key to read the log.
A dated count of plaintext results works even when linked settings need a key.

- **Panel** — Menu (work evidence) and Today (new results and update warnings)
- **Actions** — `work.collect`, `work.note`, `day.watch`, `day.results`, `day.log`, `work.proofs.save`, `work.proofs.import`, `work.proofs.list`, `work.proofs.view`, `work.proofs.correct`, `work.proofs.retire`
`work proofs list --check <draft>` gives each claim of a draft a status and the manager's rating first ([rules](proofs.md#check-a-draft)).
`work proofs list --one-to-one` shows the manager-review predictions and their misses; off by default ([how](proofs.md#predict-a-one-to-one)).
`work proofs list --week-page` puts the last sent update on the week page and corrects a draft that claims more; off by default; a `directions.yaml` of your own groups it by direction, with an index of the weeks ([how](proofs.md#week-page-of-the-one-to-one)).
`work proofs list --prep` writes a one-screen page for the next one-to-one; off by default ([how](proofs.md#prep-page-of-the-one-to-one)).
`work proofs view monthly --month YYYY-MM --fill` drafts one month row of a grading document, with its coverage and no score ([month row](proofs.md#the-row-of-one-month)).
Proof intake accepts YAML lists and cache folders with a local index. Select those files with a home-relative path when they live under your home directory.
- **Stories** — `US-07`, `US-23`, `US-129`
- **Skills** — `careerbrew-day-watch`
- At priority 5, the watcher can still show direct messages and review requests that get the extra point for the top-ranked project.
- Bare start and the Setup control can launch the native watcher. The manual cycle also runs natively in quiet homes with terms-only plugins. A watcher turn also runs natively with planned tasks, goals or results of today.

<a name="job-plan"></a>
### Job-search strategy and measurement

**Job search · Rank 15.** `careerbrew jobs strategy`, `careerbrew jobs week`, `careerbrew jobs metric`. [Workflow guide](web.md).

`careerbrew jobs search` shows how to find openings or start tracking. It leaves the search clock unchanged.

**Setup (2/5)** — Personal role, goals, a target and regular search inputs. With a preferences file, [save dated weeks](career-ops.md) before running `jobs plan`.

- **Panel** — Jobs; personal machine only
- **Actions** — `jobs.strategy`, `jobs.log`, `jobs.search-start`, `jobs.hours`, `jobs.metric`, `jobs.week`, `jobs.plan`
- **Stories** — `US-04`, `US-116`

<a name="project-push"></a>
### Project push, memory sync and prep gates

**Work · Rank 15.** `careerbrew work project next`, `careerbrew work project gate`, `careerbrew work project sync`. [Workflow guide](integrations.md).

`careerbrew work project update` keeps the latest 20 changes per project.
The [native command](rust-migration.md#native-project-updates-1538-303) saves printable ASCII updates in plain and encrypted homes.
Native project commands list populated records, respect business-read grants for lists and standing rules, and edit parent links and prep dates. They report prep readiness and apply gate and quiz results under the project lock. See [project tracking](integrations.md).

**Setup (3/5)** — A tracked project, source links and any memory file or gate. Include the event's local start time for same-day prep.

- **Panel** — Menu; push stays in the terminal
- **Actions** — `work.project.reference`, `work.project.absorb`, `work.project.memory`, `work.project.rules`, `work.project.rules-set`, `work.project.sync`, `work.project.next`, `work.project.gate`, `work.project.quiz`, `work.project.update`
- **Stories** — `US-51`, `US-68`, `US-69`, `US-93`
- **Skills** — `careerbrew-project-push`

The [native archive commands](rust-migration.md#project-archive-and-unarchive-1542-303) take an ordinary project off the watch list and put it back. The record and notes stay in place.

<a name="promotion"></a>
### Promotion case and ladder gaps

**Work · Rank 15.** Work, `careerbrew work promo`, `careerbrew work gaps`. [Workflow guide](plugins.md).

Native gap and level views use the effective ladder and level from the selected team and local overrides.

**Setup (4/5)** — Evidence and your actual promotion ladder.

- **Panel** — Menu (work evidence)
- **Actions** — `work.promo`, `work.gaps`, `ladder.list`, `ladder.import`, `ladder.levels`
- **Native ladder inputs** — Installed plugin ladders, inherited promotion settings, and imports with Windows line endings.
- **Web views** — `work`
- **Stories** — `US-09`, `US-28`
- **Skills** — `careerbrew-promo-research`

<a name="inbox"></a>
### Proposal inbox and decisions

**Work · Rank 15.** Today, `careerbrew day inbox`, `careerbrew approvals list`. [Workflow guide](feedback-signals.md).

**Setup (1/5)** — Suggestions or approvals available.

Accepting a suggestion to mark a task done closes it without recording hours.

- **Panel** — Today
- **Actions** — `approvals.request`, `approvals.list`, `approvals.guidance`, `approvals.show`, `approvals.decide`, `day.inbox`, `day.accept-all`, `day.dismiss-all`, `day.reopen`, `day.accept`, `day.dismiss`, `day.answer`, `day.suggest`, `day.suggestions`, `signals`
- **Stories** — `US-74`, `US-84`

Inbox groups use saved or inherited project priorities. Group previews show suggestion details when the current output can show business text.

<a name="workday"></a>
### Role-aware runner and workday orchestration

**Work · Rank 15.** `/work` repairs missing connections and shows four daily checks on the work machine. See `careerbrew day run --json`, `careerbrew day check --json`. [Workflow guide](agent-hosts.md).

**Setup (4/5)** — Agent host, configured steps and any needed plugin access.

If the native loop command reports an unreadable loop record, restore `day/loops.json` from a good backup. Loop control accepts existing UTC stamps and keeps a busy pass from running twice. When the day watcher holds the shutdown lock, `careerbrew day loop end` uses the existing watcher shutdown path.

The native handoff can read existing promise links in project files written in YAML flow style. Promise scans and plugin suggestions accept the line breaks used in saved feeds. Inbox commands use the local clock on clock-change days, and adding a suggestion preserves numbers in earlier suggestion records. Wrap controls work with an explicit plugin business-reading grant. Promise writers accept checked flow-style project files and can record a step or close a promise while a plugin is installed. A manual promise accepts compact and ISO week dates. Promise lists keep pasted whitespace in saved titles and recipients. Promise commands use the local date and time on a clock-change day. Work plans and the daily schedule use saved or inherited project priority when ranking tasks. Work plans also use the team's promotion target and show titles when the plugin policy allows them. A dated day plan uses the selected team's schedule and accepts compact and ISO week dates. Daily planning reads supported Outlook calendars and ICS links stored as secret references. An ICS series can include extra dates and exclude individual occurrences, and an event can give its duration instead of an end time. A series can also list an extra date as a period or move all later occurrences, and event titles keep escaped commas and line breaks. Accepting a feed task or feed rule suggestion and answering with a memory folder also work without Python. Accepting a project source link, the desktop wrap-up reminder, team work hours and the review-ask step of the watcher work without Python too. A damaged or hand-edited inbox or loop file gets one sentence that says what to do. A floating calendar time uses the planner’s local zone. An Outlook source needs a credential reference before the native planner can use it. When no task fits, the next-step command and Focus can remind you to record shipped work or suggest an open ask. Focus and recorded PM grades use the selected promotion ladder and level. A missing promotion target leaves a saved PM draft untouched. A plan with no tasks or calendars uses the full local work window for a day other than today. Standup accepts YAML row files with project fields and source links and clears notes from the previous standup window. The `--show` flag includes failed proof titles and agent reasons when business text is visible. The standup window uses the selected team's schedule when the owner has not set one. One input can come from stdin, with the rest supplied as files. Work plans keep legacy task links and use compact or ISO week due dates for ranking.

A native late catch-up that another pass already completed stays current. Loop status and registration work with an inherited team schedule.

`careerbrew day next` can name a task that fits outside the saved plan. A terminal or an explicit plugin policy grant can show task titles, handoff text, focus details, and PM grade hints. A dated plan can use projects that have saved source links. Day next and Work focus list the oldest tracked sources before their planning advice.
A PM email preview uses the owner's recipient and the team's subject and opens as a draft in the mail app. You can select email in saved settings or pass the route on the command line.
A dated day log keeps a saved log or builds the requested day if its log is missing. Its focus advice still uses today's plan. The terminal and permitted plugins can show the log text. A dated plan keeps its saved blocks when the work and duration stay the same. Closing a handoff promise preserves other project updates, and standup keeps notes saved while it builds the report.

- **Panel** — Today
- **Actions** — `day.run`, `day.update`, `day.check`, `day.start`, `day.active`, `day.history`, `day.render`, `day.question.add`, `day.question.list`, `day.question.recheck`, `day.question.close`, `day.question.due`, `day.loop`, `day.budget`
- A monthly AI budget warning on Today links to Setup for the command to check amounts privately.
- **Watch loop** — `day loop pass`, `run`, and `catch-up` use the Rust executor in [supported configurations](plugins.md#work-steps).
- **Web views** — `workday`
- **Questions** — `day question due --json` returns rechecked asks at 09:00 and 16:00. `day question add plan` accepts `--urgent leak` or `--urgent main-broken` (after an hour). `day question list --all` includes closed questions. `day question recheck --json` shows saved fields to the owner and to agents with permission to read business data. Restricted JSON hides question text and command recheck reasons. `day question close --already-done <id>` records that the work was already done and reports an event log failure if the close was saved.
- **Stories** — `US-52`, `US-94`, `US-96`, `US-100`, `US-102`, `US-103`, `US-104`, `US-105`, `US-124`, `US-127`, `US-139`
- **Start** — [Update installed parts and check the loaded chat](agent-hosts.md#update-before-work) before reading the plan. Reread changed commands and skills in the same chat. [Go back one version](agent-hosts-development.md#one-version-back-on-the-work-machine) and hold it until the person resumes updates (#3166).
- **Skills** — `careerbrew-work-day`, `careerbrew-work-plan`. Personal plan workers use `scripts/worker-merge.sh` to check the merge setting and reviewed commit before merging.
- **Agent commands** — `/work`

<a name="prep"></a>
### Targeted interview checks and story preparation

**Learning · Rank 15.** `careerbrew prep check`, `careerbrew prep story`. [Workflow guide](practice.md).

**Setup (1/5)** — A company, stage, interview context or story.

- [US-130](study-coach.md) combines cards and screen questions and measures recall.
- **Panel** — Practice
- **Behavioral check** — Six complete stories covering four distinct competencies.
- **Actions** — `prep.check`, `prep.story`, `jobs.interview-gaps`
- **Stories** — `US-18`

<a name="feed"></a>
### Unified work feed and proactive follow-up

**Work · Rank 15.** `careerbrew work feed show`, `careerbrew work live status`. [Workflow guide](integrations.md).

**Setup (4/5)** — Approved sources and source or plugin setup.

- **Panel** — Today
- **Actions** — `work.feed.show`, `work.feed.pull`, `work.feed.add`, `work.feed.transcript`, `work.feed.cycle`, `work.feed.mark`, `work.feed.rules`, `work.feed.retriage`, `work.feed.links`, `work.feed.research`, `work.feed.open`, `work.live.start`, `work.live.cycle`, `work.live.status`, `work.live.stop`, `work.team.add`, `work.team.remove`, `work.team.list`, `work.team.feed`, `draft.fit`, `draft.replace`, `draft.show`, `draft.check`, `draft.route`, `draft.judge`
- **Stories** — `US-61`, `US-78`, `US-97`, `US-98`, `US-101`
- **Skills** — `careerbrew-live-feed`
- **Native feed inputs** — Raw tool replies, mapped session transcripts, and analysis of stored events.

<a name="surfaces"></a>
### Browser controls and shared action catalog

**Foundation · Rank 22.** Actions, `careerbrew actions --json`. The Actions view flags failed runs and marks gaps in long output. [Workflow guide](web.md).

The Actions view shows the command’s exit code and any error message it gives when it stops.

**Setup (2/5)** — A running local web app or compatible agent host.

- **Panel** — Today, Jobs, Practice and Menu
- **Actions** — `actions`
- **Web views** — `actions`
- **Stories** — `US-35`, `US-53`, `US-64`, `US-72`, `US-73`, `US-75`, `US-76`

<a name="setup"></a>
### Install, start, settings and update

**Foundation · Rank 22.** `/work app`, `careerbrew config`, Setup. [Workflow guide](../INSTALL.md).

**Setup (3/5)** — Local dependencies and machine role at first install.

- **Panel** — Menu (settings)
- **Actions** — `init`, `start`, `checklist`, `config.show`, `config.set`, `config.unset`, `machine.show`, `machine.new-user`, `machine.set`, `serve`, `changes`
- **Web views** — `setup`
- **Stories** — `US-01`, `US-29`, `US-30`
- **Skills** — `careerbrew-start-session`

<a name="research"></a>
### Interview research and common patterns

**Job search · Rank 22.** Interviews, `careerbrew interview`, `careerbrew interview-patterns`. [Workflow guide](integrations.md).

**Setup (1/5)** — Company or role. Fresh research needs source access.

Today on a personal machine links to changed companies in Interviews ([US-31](user-stories.md#us-31-pivot-when-the-company-or-its-promotion-process-changes)). Each company keeps one interview plan under Jobs.

- **Panel** — Jobs; personal machine only
- **Actions** — `interview`, `interview-patterns`, `research.page`, `research.stale`
- **Web views** — `interviews`
- **Stories** — `US-17`, `US-26`, `US-32`, `US-33`
- **Skills** — `careerbrew-company-research`, `careerbrew-browser-research`

<a name="reports"></a>
### Run reports and agent activity

**Foundation · Rank 22.** Reports, `careerbrew report latest --json`, `careerbrew work agent show`. [Workflow guide](web.md).

**Setup (1/5)** — A run or agent emits a record.

- **Panel** — Menu (history)
- **Actions** — `report.latest`, `report.list`, `open`, `work.agent.event`, `work.agent.show`
- **Web views** — `reports`
- **Stories** — `US-58`, `US-67`, `US-91`

<a name="learn"></a>
### Codebase study, replay and tours

**Learning · Rank 26.** `careerbrew learn start`, `careerbrew learn replay list`. [Workflow guide](learn.md).

**Setup (3/5)** — Local checkout, suitable history or source links.

- **Panel** — Menu
- **Actions** — `learn.list`, `learn.start`, `learn.note`, `learn.concepts`, `learn.next`, `learn.answer`, `learn.status`, `learn.replay.list`, `learn.replay.start`, `learn.replay.check`, `learn.replay.measure`, `learn.tour.add`, `learn.tour.approve`, `learn.tour.export`
- **Stories** — `US-80`, `US-83`
- **Skills** — `careerbrew-learn-project`
- **Ready-made course** — the [AI engineering track](ai-engineering.md): cited concepts over open-source guides, with cards and drills.

<a name="indie-run"></a>
### Income bets, independent day and review

**Indie · Rank 26.** `/work` indie track, `careerbrew indie review`. [Workflow guide](indie.md).

Undo a reading with `careerbrew indie measure <bet> --remove-last --yes`.

**Setup (4/5)** — Personal projects, income goal, signals and active bets.

- **Panel** — Menu; personal machine only
- **Actions** — `indie.goal`, `indie.income`, `indie.scan`, `indie.bets`, `indie.bet`, `indie.decide`, `indie.measure`, `indie.review`, `indie.run`, `indie.end`, `peer.status`, `peer.experiment`, `peer.export`, `peer.import`
- **Stories** — `US-112`, `US-113`, `US-114`
- **Skills** — `careerbrew-indie`, `careerbrew-bet-options`

<a name="drills"></a>
### Interview drills and voice practice

**Learning · Rank 26.** `careerbrew drill session`, `careerbrew drill speak`. [Workflow guide](practice.md).

**Setup (3/5)** — Practice material. Voice needs local transcription setup.

The native drill picker can use saved attempts and cards to show a due review before a new lesson.
It uses the active AI engineering goal and the saved staff level when choosing the next lesson.
With closed input, `drill session` shows the next prompt and records no grade.
Use `drill next --item ID` to repeat a lesson without changing its review date.
After practice, `drill progress` can build the readiness chart from saved attempts and reviews in Rust.
Practice explains how to install ffmpeg when a local speech tool needs WAV recordings.

- **Panel** — Practice
- **Actions** — `drill.next`, `drill.answer`, `drill.speak`, `drill.session`, `drill.progress`, `drill.list`
- **Native coverage** — `drill answer` can save a first grade for a built-in
  item. Repeated grades and installed plugins still use Python.
  Both writers lock the tutor directory before updating the schedule.
- **Stories** — `US-05`, `US-06`, `US-57`
- **Skills** — `careerbrew-interview-drill`, `careerbrew-interview-coach`

<a name="switch"></a>
### Staff-level switch plan, company shortlist and study schedule

**Job search · Rank 26.** `/work` job-switch study track, `careerbrew jobs profession`. [Workflow guide](../commands/work.md).

**Setup (4/5)** — Personal role, target level, availability and fresh sources.

- **Panel** — Jobs; personal machine only
- **Actions** — `jobs.profession`
- **Study measures** — `careerbrew jobs metric --help` lists the available commands. Keep manual checks in the weekly plan.
- **Stories** — `US-121`, `US-122`, `US-123`, `US-131`
- **Skills** — `careerbrew-switch-strategy`, `careerbrew-company-shortlist`, `careerbrew-study-plan`, `careerbrew-profession-switch`
- The job-switch skill uses the local Rust helper `switch-report` to check each week and render the ranked stage board. Before saving, the same helper names practice gaps, lines that send you to your employer, and job-search words in text for work.

- The native Job hunt view reads and labels saved profession reports in Rust. A new check starts one child for public sources and stages both the settings and the report before saving them.
- The profession check combines the job scan’s boards with the public examples and counts each board once. It recognizes skills covered by other tools and explains wide ranges in the verdict.

<a name="notice"></a>
### Actionable notifications

**Work · Rank 30.** Notifications, `careerbrew notify status`. [Workflow guide](integrations.md).

**Setup (3/5)** — Active feed or watched source and notification setup.

- **Panel** — Today
- **Actions** — `notify.status`, `notify.check`, `notify.list`, `notify.act`, `notify.open`
- **Native queue inputs** — Open feed asks and saved notification state. An unreadable queue stops actions before they change a record.
- **Web views** — `notifications`
- **Stories** — `US-62`

<a name="project-explain"></a>
### Project explanation and PRD

**Work · Rank 30.** `careerbrew work project explain`, `careerbrew work project prd`. [Workflow guide](learn.md).

**Setup (2/5)** — A tracked project and evidence sources.

- **Panel** — Menu; the chat stays in the desktop app
- **Actions** — `work.project.explain`, `work.project.prd`
- **Stories** — `US-56`
- **Skills** — `careerbrew-project-explainer`
- **Native coverage** — Rust checks ASCII requirements documents and writes
  outlines for ordinary projects with no sources or one unchecked source.
  Python still orders multiple sources and handles checked sources.

<a name="job-mail"></a>
### Recruiter and interview mail triage

**Job search · Rank 30.** `careerbrew mail scan`. [Workflow guide](integrations.md).

The scan reads later inbox pages and names each account where the scan stopped early.

**Setup (3/5)** — Personal role and authorized mailbox access. For Outlook, run `careerbrew connect outlook` once to set up automatic refresh.

- **Panel** — Jobs, with alerts on Today; personal machine only
- **Actions** — `mail.scan`
- **Native mailbox inputs** — Graph and JMAP metadata pages.
- **Stories** — `US-21`
- **Skills** — `careerbrew-inbox-triage`

<a name="review-ask"></a>
### Review requests

**Work · Rank 30.** `careerbrew work review-ask`. [Workflow guide](integrations.md).

**Setup (3/5)** — GitHub access and repository rules or reviewer configuration.

- **Panel** — None; release step
- **Actions** — `work.review-ask`
- **Native review inputs** — Configured GitHub connector reads with the connector's host policy.
- **Stories** — `US-90`

<a name="checks"></a>
### Recurring checks

**Work · Rank 30.** Actions, `careerbrew work check list`, `/work`. [Workflow guide](plugins.md).

**Setup (1/5)** — One line per check: a name and an interval. A company plugin can ship the list.

Records when each check last ran, what it found and what is pending. Waiting checks show in the day plan, the day log and `/api/checks`.

- **Panel** — Menu (settings)
- **Actions** — `work.check.add`, `work.check.done`, `work.check.list`
- **Stories** — `US-138`

<a name="task"></a>
### Task ranking, focus and impact

**Work · Rank 30.** `careerbrew work focus`, `careerbrew work task`, `careerbrew work impact`. [Workflow guide](feedback-signals.md).

Native impact updates accept accented text and preserve the saved evidence links.
Focus, PM grading and the daily update preserve the full impact integer in plan reasons. Ranking uses the numeric score even when the task stores it as text.
Week and Today show legacy YAML due values in plan reasons. Only a date that the planner can read changes urgency. Viewing the plan leaves the task file unchanged.
Week keeps the full task title and accepts estimates from 0.05 to 200 hours, including six minutes (0.1 hours).

**Setup (2/5)** — Tasks, project context and impact estimates.

Native task changes report damaged records and invalid lock paths with a repair step. A task proposal and its inbox item are staged together. Finishing a task with actual hours stages the task and its estimate metric together. See [the task workflow](feedback-signals.md).

- **Panel** — Today
- **Actions** — `work.focus`, `work.task-set`, `work.impact`, `work.task`, `work.done`
- **Stories** — `US-10`, `US-87`

<a name="review"></a>
### Weekly review and time saved

**Cross-track · Rank 30.** Review, `careerbrew review`, `careerbrew metrics time-saved`. [Workflow guide](metrics.md).

**Setup (2/5)** — Baseline and outcome records for meaningful comparisons.

- **Panel** — Menu (history)
- **Actions** — `review`, `metrics.weekly`, `metrics.time-saved`, `time.baseline`
- **Web views** — `review`
- **Stories** — `US-11`, `US-31`, `US-86`
- **Skills** — `careerbrew-weekly-review`

<a name="gains"></a>
### Career gains with blind judges

**Cross-track · Rank 36.** `careerbrew career gains`. [Workflow guide](indie.md).

**Setup (3/5)** — A real outcome, evidence and judge inputs.

- **Panel** — Menu (history)
- **Actions** — `career.gain.add`, `career.gain.judge`, `career.gains`
- **Stories** — `US-120`
- **Skills** — `careerbrew-career-gains`

<a name="cards"></a>
### Flashcards and public deck

**Learning · Rank 36.** Practice, `careerbrew cards review`. [Workflow guide](practice.md).

**Setup (2/5)** — Practice deck. Publishing needs a public-content check.

- Practice and `cards next` put goal topics first among new cards, after due reviews.
- After recall, use `cards next --answer ID` to reveal one answer without grading.
- **Panel** — Practice
- **Terminal commands** — `study.next`, `study.answer`, `study.stats`
- **Actions** — `cards.review`, `cards.next`, `cards.grade`, `cards.add`, `cards.stats`, `cards.unsuspend`, `cards.explain-queue`, `cards.publish`, `cards.public-check`
- **Web views** — `practice`
- **Stories** — `US-39`, `US-44`, `US-130`
- **Skills** — `careerbrew-card-explainer`, `careerbrew-study-coach`

<a name="goals"></a>
### Goals, teacher and learning feedback

**Learning · Rank 36.** Goals, Teach me, `careerbrew teach next`. [Workflow guide](practice.md).
Teach me shows the current step when another tab already saved the answer.
An exercise solved after three failed tries returns for review, including after a passing terminal submission.
Daily plans rotate activities by date when ten minutes per activity would exceed the goal budget.
With `daily_lesson` on, Today and `careerbrew teach next --daily` show [one lesson a day](practice.md#one-short-lesson-a-day).

**Setup (2/5)** — An owner-set goal and learning context.

- **Panel** — Practice; goal editing under Menu
- **Actions** — `goals.show`, `goals.set`, `goals.remove`, `goals.add-long-term`, `work.growth`, `teach.next`, `teach.complete`, `teach.improvements`, `teach.feedback`
- **Web views** — `goals`, `teach`
- **Stories** — `US-45`, `US-47`, `US-49`, `US-133`, `US-134`, `US-135`, `US-136`
- **Skills** — `careerbrew-teacher`, `careerbrew-ai-lessons` (the AI lesson lane of `/work`, [start guide](ai-growth-at-work.md))

<a name="sessions"></a>
### Project sessions and claims

**Drafts waiting for you** lists saved replies in the main session footer and on the work-day page.
Set `operator_sends_drafts` to `true` to skip send-only questions.

**Work and Indie · Rank 36.** [Desktop sessions and Interview Vim](work-desktop.md). `careerbrew work session list`, `careerbrew work claim list`. [Workflow guide](agent-hosts.md). The native session list includes recorded agent activity and open questions. An [update keeps the earlier panel open](work-desktop.md#updates) while its worker links still live in the old bridge. The owner can confirm its data folder to keep that list current.
The claim list marks ended issue holders and shows how another chat can return their tasks.
The running watcher returns claims after confirmed exits unless the chat shows recent activity or a newer live process.
Turn off `work_repair` to keep reports only. Step 6 counts watcher handovers followed by a finish on the same issue. Two returns before one finish count as two.
Enable `work_restart` on a personal machine to resume an eligible return in its original checkout or send one short repair chat for a persistent restart problem. Step 6 counts repair launches (`fixers`), later handovers or finishes by the first non-watcher chat to claim that task within 30 minutes of saving the attempt (`fixers_ok`) and chats above the requested 100,000 tokens (`fixers_over`). This last count excludes cache reads and is unknown if usage is missing. It spends subscription usage and defaults to off. Check returned issues in `work claim list` for the outcome. Step 6 reports `restarts` and `restarts_ok` for launches and subsequent finishes of the same issue.

**Setup (3/5)** — Agent host controls or sequential fallback and tracked projects.

Use the session ID from the agent tool. The first character must be an
ASCII letter or digit. The ID can also contain dots, underscores, colons
and hyphens, up to 64 characters in total.

`work start` checks Codex hook approvals before printing a worker launch. [Launch tests](../crates/cbcli/tests/step_work_start.rs) cover both hosts.
`work chat` checks token counts and saves encrypted notes. For GitHub issues it posts the handover on the board and reads it there if the note expires or is evicted. `work start` identifies the open handover and `work measure --step 4` counts covered days. [Chat tests](../crates/cbcli/tests/step_work_chat.rs) cover both hosts.

Numbered issue claims protect handovers. Workers post and read one encrypted message at a time. [Board tests](../crates/cbcli/tests/step_work_board.rs) cover competing chats.
Plan queue handovers use the held place's latest handle to continue an open PR. Goal places use current model labels, owner corrections and local matches saved before a stronger call reached its deadline. [Plan queue guide](agent-commands.md#preview-the-plan-queue-3163).

With `work_daily_budget` above zero, `work brief` warns at 80% of the daily list-price cost limit for AI chats on this machine.

The [work teacher tests](../crates/cbcli/tests/step_work_teacher.rs) cover the daily terminal, public change lessons, self-graded AI engineering skills, repeat scores and who can answer.

- **Panel** — Today
- **Actions** — `work.session.open`, `work.session.list`, `work.session.ask`, `work.session.handoff`, `work.session.end`, `work.claim.take`, `work.claim.release`, `work.claim.list`, `work.tokens`, `work.measure`, `work.brief`, `work.start`, `work.chat`, `board.add`, `board.next`, `work.rank`, `work.label`, `work.teacher`
- **Stories** — `US-107`, `US-137`, `US-3159`, `US-3160`, `US-3163`, `US-3161`

<a name="exercises"></a>
### Coding exercises

**Learning · Rank 40.** `careerbrew exercises list`, `careerbrew exercises list --number 016` (web `/exercises`), spaced retries in Teach me, `careerbrew exercises submit`. [Workflow guide](practice.md). A goal with the `ai engineering` topic teaches the [AI engineering track](practice.md#the-ai-engineering-track) first.

**Setup (3/5)** — Language tools and exercise files.

- **Panel** — Practice
- **Actions** — `exercises.check`, `exercises.list`, `exercises.sync`, `exercises.submit`
- **Stories** — `US-46`

<a name="quality"></a>
### Checkup, repo health and quality checks

**Maintainer · Rank 41.** `/work checkup`, `/work grind`, `careerbrew checkup`. [Workflow guide](ci.md).

US-111 checks the installed launcher with retired routing settings and a missing program.

**Setup (3/5)** — Contributor checkout, and hosted CI where applicable.

- **Panel** — Menu (tools)
- **Actions** — `checkup`, `report.public`
- **Stories** — `US-27`, `US-34`, `US-66`, `US-79`, `US-111`
- **Skills** — `careerbrew-best-practices`

<a name="notion"></a>
### Notion import and local library

**Learning · Rank 41.** Library, `careerbrew import notion`. [Workflow guide](practice.md).

**Setup (3/5)** — Notion access and an export or connector.

- **Panel** — Menu (tools); imports land under Jobs, Practice and work evidence
- **Actions** — `import.notion`, `library.list`, `library.show`
- **Web views** — `library`
- **Stories** — `US-38`
- **Skills** — `careerbrew-notion-import`

<a name="metrics"></a>
### Opt-in team and field signals

**Maintainer · Rank 41.** `careerbrew telemetry status`, `careerbrew metrics field`, [`careerbrew metrics field --handovers`](observability.md#python-hand-overs). [Workflow guide](observability.md). A company plugin can send anonymous counts to Splunk HEC (US-282, [plugin contract](plugins.md)).

**Setup (3/5)** — Consent and role/policy eligibility.

- **Panel** — None; content-free counts
- **Actions** — `telemetry.status`, `telemetry.on`, `telemetry.off`, `telemetry.send`, `telemetry.users`, `telemetry.record-install`, `metrics.field`
- **Stories** — `US-54`, `US-89`, `US-282`
