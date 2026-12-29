# Observability

How to see what the program did, what broke, and how fast it is, without
reading user data. Built in from the first commit, not added later.

## Logs

- Gate and e2e timings: `.metrics/events.jsonl`. App events: `private/logs/events.jsonl` (writer: `src/careerbrew/events.py`). Neither is committed.
- Fields: `ts`, `event` (`component.action`, for example `setup.done`), `story`
  (the user story id, such as `US-01`, when the event belongs to one), `ok`,
  `seconds`, and ids or counts only.
- Content-free: never log user text, file contents, or secrets. Log a hash or a
  count instead. An error message that could quote user content is dropped.
  Enforce it in the writer: a string field is kept only when its key is in
  `events.ALLOWED_STRING_KEYS` and its value matches `^[a-z0-9_.:-]{1,48}$`;
  any other string field is dropped without a warning. A new string field
  (such as `action`) needs its key in that list, with fixed values only.
  `test_work_project_event_fields_are_allow_listed_short_ids` fails when a
  literal string field would be dropped or an `action` is not a fixed short id.
- Tests turn the log off with `CAREERBREW_EVENTS=off` (or point `CAREERBREW_HOME` at a temp dir), so
  a test run never writes the user's log. Assert that in a test.

| Event | When | Fields |
|---|---|---|
| `check.step` | each step of `scripts/check.sh` | `name`, `seconds`, `ok` |
| `cli.start`, `cli.launcher` | the installed `careerbrew` launcher started a command (`cli.start`), or `scripts/install-launcher.sh` changed its mode (`cli.launcher`) (#2245); local log only | `status` (`native` or `python`: the side the launcher started). Days with native starts: `jq -r 'select(.event=="cli.start" and .status=="native").ts[:10]' private/logs/events.jsonl \| sort -u`. Switches back: `grep -c '"cli.launcher", "status": "python"' private/logs/events.jsonl`. A `native` row does not prove that no Python started: `start` and `checkup` hand a refused input to Python. A day without Python has no `cli.start` row with `python`, and no `python` line in [the hand-over log](#hand-over-count). Its days with one (dates in local time; `cli.start` is UTC): `grep -l 'python$' ~/.local/state/careerbrew/handovers/*`; the web app's hand-overs are `web.python_handoff` rows |
| `cli.run`, `cli.error` | every command | `command`, `status` / `error` (exception class, lowercase), `via` (where it ran: `cli` a terminal, `ui` the web app's Actions, `agent` an agent's shell, read from `CLAUDECODE` or `CODEX_SANDBOX`); `cli.run` also `ms` (duration) and, for an action that replaces manual work, `saves` (its id in `time_saved.ACTIONS`; read by `careerbrew metrics time-saved` and `metrics field`) |
| `cli.native_fallback`, `cli.native_unsupported` | The console could not launch the binary, the native command refused with exit 64, or it delegated execution to Python | `command`, `via`, fixed `reason` from [the local report](#python-hand-overs) |
| `web.python_handoff` | The native web server wrote a request to the Python handler | `command` from the static route table and fixed `reason`. No request values. |
| `web.timing` | the web app shows a PM update, a standup, or a suggestion (`open`), and on Copy, Send, or Accept (`POST /api/timing`) | `saves` (`pm_update`, `standup`, `inbox`), `step` (`open`, `copy`, `send`, `accept`), `seconds` (open: the wait for the data; the others: your visible-tab time since the open, or since the last Accept); read by `careerbrew metrics time-saved` |
| `workday.update` | `careerbrew day update` wrote a `/work` status row (US-94) | `status` (the row's status), `needs_you` (true or false), `error_class` (a failed row's class, absent on other rows; US-100), `step_kind` (`builtin` for careerbrew's own step, else `workflow`), `seconds` (the run time, sent only on the move from `running` to done, blocked, or failed), `changed` (false on an edit that keeps the status); a timeout that moves a running row sends one too; never the step name or its text |
| `workday.verify` | `careerbrew day update <step> --status done` ran the step's `verify` command (US-100) | `ok` (true or false); never the command, its output, or the step name |
| `workday.start` | `careerbrew day start` refreshed the checkouts, checked the shell, and probed sign-in (US-102) | `checkouts`, `fast_forwarded`, `not_touched`, `traps` (counts), `signin` (`ok`, `failed`, `no-probe`, `none-needed`); never a path, a commit, or a step name |
| `workday.question` | a work-day question record was saved (`action` `add`) or closed (`close`) (US-104) | `action`, `source` (`agent`, `owner`, `row`, `careerbrew`, `plugin`), `recheck` (`none`, `url`, `signin`, `command`), `options` (a count); never the step name, the text, or the recheck |
| `workday.recheck` | `careerbrew day question recheck` ran the batched ask (US-104) | `checked`, `ask`, `dropped`, `agent`, `unknown` (counts) |
| `workday.loop` | a work-day watch pass ran or was skipped, a loop was recorded, or end of day ran (`careerbrew day loop`, US-103) | `status` (`ok`, `failed`, `skipped`, `added`, `ended`), `steps`, `failed`, `seconds`, `interval`, `stopped`, `left` (counts), `kind_owned`; never a step name, a command, or a loop id |
| `workday.end` | the work day switched to wrap-up by clock (`phase` `wrap-up`) or ended (`ended`, `careerbrew day end` or the clock) (US-106) | `status` (`wrap-up`, `ended`, `held`, `moved`), `action` (`remind`, `end`, `control`), `by_clock` (true: the clock ended the day), `reminded` (true: the pop-up showed), `prs`, `questions`, `loops_left` (counts), `pm_edited`, and at `end` how the day's `/work` steps ended: `steps_done`, `steps_blocked`, `steps_failed`, `steps_waiting`, `steps_running`, `needs_you` (counts); never item text or the draft |
| `workday.morning` | `careerbrew day start` reran each item of the last handoff (US-106) | `items`, `closed`, `open` (counts) |
| `workday.timeout` | `careerbrew day check` found a running step past its timeout (US-100) | `retry` (true: set back for its one retry; false: marked failed), `status`; never the step name |
| `draft.fit` | `careerbrew draft fit` judged a reply draft (US-98) | `status` (the kind: `none`, `emoji`, `ack`, `stop`, `reply`), `stale`, `deploy_started` (true or false); never thread or draft text |
| `draft.judge` | `careerbrew draft judge --scores` gave a verdict (US-98, issue #223) | `status` (`pass`, `fail`); never scores, ids or text |
| `draft.replace` | `careerbrew draft replace` saved a reply draft (US-98) | `status` (`ok`, `mismatch`, `not_cleared`, `busy`, `claimed`: another project session claimed the target, US-107, `unjudged`: an agent's text had no PASS record), `chars` or `line` (counts only); never the target or the text |
| `telemetry.send` | each telemetry send (US-89) | `status`, `count`, `error` |
| `careerbrew.install` | once per data folder, at the yes after setup (US-89): setup only saves the numbers locally (`careerbrew telemetry record-install`) | `duration_ms` (setup start to its end), `ok` (true: setup finished and the doctor passed), `tier` (`personal` or `corporate`), `story` |
| `careerbrew.upgrade` | once when the careerbrew version changes, at the daily send after a yes (US-89); the first version seen is only the baseline | `from_version` (the old release version), `story`; the new one is `app_version` |
| `web.act` | the owner clicked a web control that changes data (a POST that passed the token and host check, to a route in `telemetry.WEB_ACTS`; never the page's own timing beacon) | `route` (a name from `telemetry.WEB_ACTS`, such as `promises.done`, `inbox.accept`, or `actions.run`; the id in the path never), `status` (`ok`, `refused`, or `error` when an unhandled exception answered 500, issue #840), `ms`; an action run from the web app also logs its own `cli.run` with `via` `ui` |
| `web.view` | the web app served a view, at most once per view per day in one server process (US-89) | `route` (a name from `telemetry.VIEW_ROUTES`, such as `today` or `interviews.company`; a company or page name in the path is never part of it), `story` |
| `careerbrew.week` | at most once per ISO week, for the last finished week, just before the watcher's daily send (US-89) | `days_active` (days with a user-run command), `cards_reviewed`, `exercises_solved` (distinct exercises), `work_days_started`, `evidence_items` (counts only; a count that cannot be read is left out), `story` |
| `growth.idea`, `growth.day` | `careerbrew work growth --propose` put one idea in the inbox; `careerbrew day end` kept the day's counts for a `grow` goal (US-133) | `status`; `ai_h`, `hours`, `target` (numbers); never a title |
| `jobs.strategy`, `jobs.application` | job-hunt steps (career-ops scans and scores jobs) | `status`, `tier` |
| `jobs.levels` | `jobs levels` ran with a levels.fyi sign-in (issue #414) | `status`: the pay bands were `kept`, `reused` or `failed`; never a company or a token |
| `jobs.levels_sign_in` | `jobs levels-sign-in` signed in or out (issue #414) | `status` (`login` or `ended`) |
| `jobs.profession` | a profession-switch report was saved (US-131) | `rows`, `meanings`, `rules`, `checked` |
| `jobs.scan.daily` | the day watcher ran career-ops's scan for the day, with `jobs_scan_daily` on (US-126, issue #644) | `status` (`ok`, `failed`), `error` (`not-installed`, `timeout`, `cannot-start`, `no-receipt`), `added` (new postings that passed the filters), `story`; never a URL or a company |
| `search.start`, `search.hours`, `search.plan`, `search.week` | the job-search measure (US-116): the search clock started, hours logged, the week plan written, the weekly page shown | `action`, and numbers only: `baseline_hours`, `baseline_weeks`, `hours_per_week`, `hours`, `weeks`, `offers`, `applied`, `screen`, `onsite`, `lines` (pivot lines crossed); never a company, a kind of hour, or a note |
| `career.gain`, `career.judge` | career gains (US-120): a gain added, a judge round run | numbers only: `gains`, `stage_index`, `tool_index`, `answered`, `confirmed`, `rejected`, `rounds`; never the owner's `--how`, the evidence pointer, or a judge's reason |
| `linkedin.start`, `linkedin.tool`, `linkedin.list` | the read-only LinkedIn MCP proxy (US-128) writes `linkedin.start` with `status` `ok` only after the first allowed call starts and initializes the upstream. Personal discovery and refused tools produce no start event. Corporate refusal, login and status keep their own statuses (`refused`, `login`, `status`). A `failed` event names the error, including `upstream_exit` for a failed handshake or unexpected exit and `upstream_stuck` for a forced stop after SIGTERM. Tool events record the tool name and verdict (`allowed` or `refused`). List events count `shown` and `hidden` tools. | never a tool's arguments, results, a profile path, or a page; `linkedin.tool` with `status: refused` is the write-call count the issue #554 pivot reads |
| `tutor.attempt` | each graded drill | `status` (FSRS rating), `score` |
| `tutor.voice` | a voice or typed answer graded by `drill speak` or the web app (a proposal; the confirmed attempt is a `tutor.attempt`) | `status` (`audio` or `typed`), `words` (count only), `score` (the proposed share) |
| `cards.add`, `cards.review` | a flashcard added or graded | `status` (the grade) |
| `notion.import` | a Notion bundle imported | `status`, `items` (count only) |
| `cards.publish` | public study cards published | `status`, `items` (cards published) |
| `teach.step` | a teacher step finished | `status` (outcome), `seconds` |
| `teach.feedback` | written feedback for the teacher | `status` |
| `exercise.submit` | an exercise attempt graded | `status` (pass or fail), `seconds` |
| `exercise.sync` | solved problems synced from a public LeetCode profile | `status`, `items` |
| `goals.update` | the owner changed goals | `status` (upcoming or long_term), `items` |
| `jobs.choose` | the owner chose a job | `tier`, `status` |
| `approvals.request`, `approvals.decide` | an agent asked; the owner decided | `status` |
| `data.encrypt` | encryption at rest turned on or off | `status` (`on` or `off`), `items` (files changed) |
| `data.show` | `careerbrew data show` read one data file | `status` (`text`, `keys`, or `hidden`: business text refused), `items` (lines or key paths printed) |
| `data.set` | profile fields updated without an editor, or update refused | `status` (`ok` or `fail`), `items` (fields updated; success only) |
| `work.collect`, `work.collect.error`, `work.note`, `work.promo`, `work.plan` | work steps | `new`, `errors`, `coverage`, `source_kind`, `story` |
| `connector.run`, `secret.missing` | each connector call | `source_kind`, `items` |
| `connector.reconnect` | Microsoft refused an Outlook refresh token: the owner must run `connect outlook` | `source_kind`, `status` |
| `connector.feed` | a connector read for the work feed | `source_kind`, `items` |
| `work.feed.ingest`, `work.feed.pull`, `work.feed.error` | events stored in the work feed; a pull of every feed connector; a source that failed | `source_kind`, `new`, `updated`, `pruned`, `sources`, `errors`, `error`, `story` |
| `work.agent.event` | a background agent reported one step (`work agent event`, issue #272); `status` is running, done, or failed | `status`, `story` |
| `work.session` | a project session was opened, reused, or refused, asked a question, wrote its handoff, or ended (`careerbrew work session`, US-107) | `action` (`open`, `ask`, `handoff`, `end`, `sweep`), `status` (`ok`, `reused`, `refused`, `missing_handoff`, `stale_page`), `error` (`cap`, `one_per_project`), `live`, `ended`, `missing`, `stale` (counts); never a project name, a session id, or text |
| `indie.scan`, `indie.decide`, `indie.measure`, `indie.end`, `indie.review`, `indie.run` | independent mode (`careerbrew indie`, US-112): a scan, an owner decision, a reading, the day's record, the weekly review, the day plan | counts only (`found`, `added`, `missing`, `bets`, `active`, `keep`, `pivot`, `sessions`, `questions`, `weeks`, `outcomes`, `hours`, `asks`); never a bet name, a hypothesis, an amount, or a reading's value; local log only, not in the telemetry send |
| `indie.dashboard` | the Indie dashboard was read (`careerbrew indie dashboard` or the Indie view, US-119) | counts only (`projects`, `cached`, `unknown`, `refresh`); never a project name, a user count, or an amount; it also goes in the telemetry send when telemetry is on |
| `peer.status`, `peer.experiment` | `/work indie` and `/work` reviewed each other or ran a trial (`careerbrew peer`, US-113) | `unreviewed`, `commits`, `trials`, `started`, `closed`, `keep` (counts); never a lesson's text or a change's text |
| `work.claim` | a project session took, renewed, or released a claim, or found it held (`careerbrew work claim`, US-107) | `status` (`taken`, `renewed`, `held`, `released`, `none`), `minutes`; never the resource or the session |
| `work.feed.cycle` | an explicit direct batch ended (`work feed cycle`); `stored` counts physical stored sources, while `not_stored` counts required completion-coverage gaps, including unknown clocks; `status` is `gap` when coverage fails | `status`, `required`, `stored`, `not_stored` (counts), `story` |
| `work.feed.transcript` | tool replies stored from an agent session transcript (issue #234); `status` is `gap` when a mapped source stored nothing | `status`, `new`, `updated`, `skipped`, `errors`, `gaps` (a count), `story` |
| `work.live.listen` | a live cycle did the follow-up work for its new events (issue #266, US-101): drafts, link research, review notes, project updates | `status`, `events`, `needs_you`, `operator_pointed_asks`, `already_tracked_asks` (counts), `story` |
| `work.live.start`, `work.live.stop`, `work.live.cycle`, `work.live.error` | the live feed started (issue #267) or stopped; one cycle closed (`status` is `failed` when required acquisition is missing, invalid, unknown or stale; unchanged fresh validated replies do not count as a new store); one source's adapter failed | `status`, `sources`, `required`, `was_running`, `not_stored` (a count), `stored`, `source_kind`, `error`, `story` |
| `work.standup`, `work.standup.rows` | the standup report was built and its page written; a plugin or agent passed the rows | `status`, `rows` (rows shown; for `.rows`, rows passed), `hidden` (rows with no update), `actions`, `on_rows`, `groups`, `gated`, `passed`, `failed` (rows that passed or failed the proof check, issue #271) |
| `work.standup.notes` | an agent passed talking points, extra actions, or proofs for the current standup window (issues #229, #271) | `status`, `talk` (talking points kept), `extra` (extra actions kept), `gated` (proofs were passed: rows are gated on them), `proofs` (rows with a proof check) |
| `work.review_ask`, `work.review_ask.check` | a review ask was built for a PR (issue #270); a draft was checked | `status` (`ready`, `short`; for `.check`: `ok`, `refused`), `needed`, `named`, `groups` (counts), `files`, `source` (`branch protection`, `rulesets`, or `unknown`) |
| `work.team` | a teammate was added (`add`), had ids filled in (`set`), or was removed (`remove`) from the roster; a plugin's roster file is not YAML and was skipped (`plugin-roster`, `status` `error`) | `status`, `action`, `count` |
| `work.feed.replies` | the Slack reader read the replies of the threads it found (`count`, `skipped` threads it could not read), or stopped (`error`, such as `missing_scope` or `ratelimited`) | `status`, `count`, `skipped`, `error` |
| `work.feed.team_search` | a teammate search stopped on an error (`error`, such as `ratelimited`); the pull keeps what it found | `status`, `error` |
| `work.feed.research` | what each link of one kept event says was stored | `status`, `count`, `opened` |
| `work.feed.retriage`, `work.feed.mark` | the rules ran again over kept originals; the owner marked an event personal or work, or an ask `not-ask`, `done`, or `ask` again (`action`, issue #185) | `status`, `count`, `changed`, `personal`, `dropped`, `action` |
| `backup.create`, `backup.restore` | backups | `targets`, `files`. A missing restic executable records `backup.create` with `status=fail` and `error=restic_missing`. |
| `cli.error` with `command=backup.verify` or `backup.restore` | backup verification or restore failed after preflight | `error` and `via`. The event leaves out the archive path. |
| `plugin.add`, `plugin.remove` | plugin lifecycle | `status`, `purged` |
| `machine.split_evidence` | per-person sources and connectors moved from a plugin's evidence file to private files | `status` (`ok`, `none`, `dry_run`), `moved`, `skipped` (plugins with no folder here), `left` (plugin files still flagged) |
| `checkup` | `careerbrew checkup` finished | `status`, `failed` |
| `report.public` | `careerbrew report public` built the repo health export, or refused it | `status` (`ok` or `refused`), `steps`, `days` (counts) |
| `report.write` | a long run wrote its run page (Blockers, Next, Done) | `command` (the run: `repo-checkup`, `start`, `review`, `work-collect`, `day-plan`, `checkup`, `machine-ready`, `machine-new-user`, `plugin-new`), `status` (`ok` or `blocked`), `done`, `blockers`, `next` (counts) |
| `work.focus` | `careerbrew work focus` ranked the horizons | `status`, `horizons` |
| `work.ladder_grade` | a PM update was graded against the next ladder level (`day pm-grade`) | `status`, `lines`, `strong`, `none` (counts only), `story` |
| `work.task` | a task was added (`work task`, the web app, or an accepted suggestion) | `status` (`open` or `proposed`), `source_kind` (`user`, `agent`, `proposal`), `links`, `web_links` (counts: links given, and how many are full http(s) URLs the web app links), `story` |
| `work.task` | a task was added (`work task`, the web app, or an accepted suggestion), regraded (`action` `regrade`), or its impact recorded (`action` `impact`, `work impact`) | `status` (`open` or `proposed`), `source_kind` (`user`, `agent`, `proposal`), `links`, `web_links` (counts: links given, and how many are full http(s) URLs the web app links), `story` |
| `day.log` | the daily log was rebuilt | `status`, `items` |
| `day.inbox`, `day.inbox.accept`, `day.inbox.answer` | proposals and questions regenerated, accepted, or answered | `status`, `items`, `kind` |
| `day.inbox.suggest` | an agent task or a plugin suggestion was put in the inbox at once | `status` (`new`, `updated`, `decided`), `source_kind` (`agent`, `plugin`) |
| `day.inbox.group` | Accept all or Dismiss all decided a group of alike suggestions (issue #147) | `status` (`ok`, or `partial` when a member failed and stays open), `action` (`accept`, `dismiss`), `source_kind` (the group's kind: `source`, `new-task`, `agent-task`, `plugin`), `items` (decided), `failed`, `story` (`us-74`) |
| `day.inbox.expire` | a cycle found asks that data careerbrew already reads shows done elsewhere (issue #147) | `status`, `expired` (hidden, kept), `maybe` (left open, marked maybe done), `story` |
| `day.inbox.reopen` | the owner brought back a suggestion hidden as done elsewhere | `status`, `story` |
| `config.set` | a setting was changed | `status` |
| `web.untracked` | a start of the web app (`careerbrew open`, `careerbrew`, a notification click) stopped careerbrew servers on its port that `day/web.json` did not track (issue #118) | `status` (`stopped`), `count` |
| `web.token` | a new web sign-in token was made (issue #141); never the token itself | `status` (`first`; `request`: `web rotate-token`; `age`: past `web_token_max_days`; `adopted`: the per-run token an older version kept in `day/web.json`) |
| `web.session` | a tab signed in (issue #141) | `route` (`set`: a tab with the token got the cookie; `restore`: a tab got the token back from the cookie; `open`: the sign-in page's button opened a signed-in tab), `status` (`ok`, `refused`), `code` (the HTTP status of a refusal), `cookie` (the request carried the sign-in cookie) |
| `notify.check` | a notification check (each watcher cycle, or `notify check`) | `status` (`sent`, `scheduled`, `not_sent`, `quiet`, `cap`, `batch`, `off`, `ok`: nothing new to pop up), `source_kind` (the notifier: `alerter`, `terminal-notifier`, `osascript`, `none`), `new`, `sent`, `batched`, `held`, `capped`; for detached alerter, `sent` means the presenter was scheduled, not that display was confirmed |
| `notify.act` | the owner acted on a notification | `status` (`read`, `accept`, `dismiss`, `snooze`, `open`), `source_kind` (`popup`, `ui`, `cli`) |
| `notify.remind` | a one-off reminder pop-up showed (the work day's wrap-up, US-106) | `status`, `source_kind` |
| `notify.error` | the notifier failed, a click came after the item was decided elsewhere, or a clicked Open did not open the web app (`error`: `weblaunch`, also in shared counts) | `source_kind`, `error`, `story` |
| `metrics.weekly`, `metrics.weekly.skip` | the opt-in weekly metrics file was written, or one metric could not be measured | `status`, `items`, `source_kind`, `error` |
| `day.pm.send` | the PM update was posted to Slack | `status`, `source_kind` |
| `day.pm.draft` | the owner saved (or reset) the day's PM update; `status: refused` when a save or send named a PR or ticket key outside a link (issue #227) | `status`, `edited`, `unlinked` (count of lines) |
| `day.pm.learned` | after an edit was saved or a sent update was learned (issue #238): how many PM lessons the edits make (lines cut, labels renamed, parts cut, kinds of added lines) over how many edited days | `status`, `source_kind` (`web` or `sent`), `cut`, `rename`, `parts`, `added`, `count` |
| `signals.reset` | the owner reset one feedback signal (`careerbrew signals reset`) | `status`, `count` |
| `work.project` | a project was added, got a source, was checked or edited (`set`), its standing rules changed (`rules`), a sheet was imported, a source was marked a reference or tracked again (`reference`), `check --since` listed what changed (`since`; `count` is how many sources changed), a project was archived or watched again (`archive`, `unarchive`), or a change on it was noted (`update`) | `status`, `action`, `count`, `added`, `updated`; never standing rule text |
| `work.promise` | promises you made were found in new feed events (`track`; `count` is how many; `status` is `error` with the error's type when the projects file could not be written, and the feed events are kept), added by hand (`add`), synchronized from sent Tomorrow bullets (`pm-update`; count is the sent bullet count, emitted only when promise records change), worked (`research`, `draft`, `status`), or closed (`done`, `dropped`) | `status`, `action`, `count`, `error` |
| `work.prep` | a prep project's gate was marked (`gate`; `step` is `tool`, `links`, or `questions`, `undo` true when opened again) or a quiz result was stored (`quiz`; `status` is `fail` when it had a miss) | `status`, `action`, `step`, `undo`, `asked`, `missed` |
| `work.priority` | a project was ranked, moved, or removed in `project_priority` | `status`, `action`, `projects` |
| `work.memory.in` | a changed project memory file updated its project (only when a file changed or failed to read) | `status`, `files`, `sources`, `proposed`, `links`, `count` (status lines), `errors` |
| `work.memory.out`, `work.memory.forget` | work items written into project memory files as dated notes; notes of events that became personal removed | `status`, `notes`, `projects`, `errors`, `dropped` |
| `learn.start`, `learn.concepts`, `learn.answer` | a learn project staged its sources, imported its concepts, or recorded one answer (US-80) | `status` (an answer's result), `mode`, `sources`, `changed`, `concepts` (counts) |
| `learn.replay`, `learn.tour` | a merged PR became a replay task, its tests were run on your change, or replay coverage was measured; a code tour was added, approved, or exported | `action`, `status` (`pass`/`fail`, or a tour's `approved`/`unreviewed`/`stale`), `files`, `prs`, `share`, `steps`, `faded` |
| `work.explain` | a project explanation outline was written, or a doc was checked | `status`, `problems` (-1 when only the outline was written) |
| `work.prd` | a PRD outline was written, or a PRD was checked (issue #223) | `status`, `problems` (-1 when only the outline was written) |
| `sync.export`, `sync.import` | machine sync | `source_kind` (role), `items` |
| `llm.call`, `llm.unavailable` | model routing | `route` |
| `review.run` | outcome review | `pivots` |
| `work.linkedin` | LinkedIn block built | `bullets`, `route` |
| `work.proofs` | the proof store (US-129): a save, an import, a correction, a retirement or a use view | `action` (`save`, `import`, `correct`, `retire`, `view`) and numbers only: `added`, `merged`, `unchanged`, `skipped`, `snapshots`, `count`; never a claim, a project or a link |
| `day.cycle`, `day.source.error`, `day.watch.start`, `day.watch.stop` | each watcher cycle and lifecycle; an invalid sent-message receipt is preserved and ignored with `source_kind: pm-receipt`, `error: InvalidReceipt` (never its contents) | `added`, `cpu_ms`, `rss_mb`, `source_kind`, `error`, `story` |
| `day.plan` | daily plan built | `tasks`, `meetings` |
| `web.api` | the web app's API answered a read, or a request failed on a broken file or a bug (`status: error`, answered 500, issues #841, #840) | `status`, `error` (the error class, on a failure), `route` (the view, such as `daylog` or `feed.asks`, the write control, such as `promises.done` or `actions.run`, or `session`; a company, page name, or run page id in the path is never logged), `cached` (answered from memory, reads only), `ms` |
| `web.warm` | the web server built its warm views at start or after new data (issue #142) | `status` (`ok`, `fail` when one or more warm views raised, or `error` when a warm cycle failed), `views`, `rebuilt` (how many were not in memory yet), `failed` (how many warm views raised, issue #840), `ms` |
| `calendar.error`, `mail.fetch`, `mail.error` | calendar and mail reads | `source_kind`, `messages`, `error`; `mail.fetch` has `status=partial` if an account failed or had unread pages |
| `prep.check` | preparation check run | `score`, `gaps` |

A cold PM read can create an empty sent-day control lock. That file is not a
business input and must not force a second cache miss. The version scanner
excludes only an empty canonical lock directly under `day/`; real sent-source
and receipt edits still invalidate the response. `crates/cbcli/tests/pm_projection.rs` pins
this boundary without reading or logging lock contents.

## Field telemetry (US-89)

Setup records its outcome locally only when this checkout has a native release program.
If the program is missing or fails, setup keeps its own exit code. The recorder never tries a virtual environment or another checkout's launcher.

The event log is also the source of field telemetry. The default adapter sends allowlisted fields to PostHog EU on eligible personal machines. A company plugin can send the same usage counts through the native Splunk HEC sender (US-282). See the [company log sink contract](plugins.md#company-log-sink).
A plugin can also name a [local file](plugins.md#local-file-sink) (#1823). Nothing is sent over the network then.
The HEC sender reports the HTTP status even when redirect policy rejects the destination or an error body ends early.
It never forwards the POST to a redirect destination or prints the server's error text.
When a redirect is blocked, the transport retains both the HTTP status and the local policy reason.
Connector checks use the policy reason so they do not report an invalid token on a blocked redirect.

- **One opt-in answer.** The `telemetry_consent` setting is `unset`, `yes`, or `no` (default `unset`). Nothing is sent unless it is `yes`. careerbrew asks its own question once, when `careerbrew` starts on a real terminal (stdin, stdout and stderr all terminals). It never asks with no terminal (an agent, a script, the watcher), in CI, or with an off switch; unanswered, it asks at most once a day and 3 times. `careerbrew telemetry on` saves `yes`, `careerbrew telemetry off` saves `no`. A corporate machine defaults to `no`. Any state from before the question counts as `unset`, as in agentbrew: such an install is asked once on its next terminal run, and a read (`telemetry status`, the send check) never writes an answer. A saved `no` is the word `no` in any case, a YAML false (a bare `no`, `off` or `false` typed by hand), or an old `telemetry: false` with no `yes`. With no key the question is skipped, since nothing could be sent. A file lock (`telemetry-ask.lock`) keeps two terminals from both asking. If the answer cannot be saved, the question prints which file to check.
- **A yes covers only what comes after it.** The yes records `telemetry_consent_time` in `telemetry.json` and moves the cursor to the end of the log. An event stamped before that time never leaves. One step runs around each save of the answer (`telemetry.consent_saving` and `consent_saved`, native `careerbrew_web::consent::around`): `telemetry on` and `off`, `config set` and `unset`, the start question and the settings page. A new yes gets a new time, and every other answer removes the time. Saving another answer after `no` restarts the company sink's cursor. The old time and cursor change before the new answer is saved, so you can retry a failed step. A send that is still running does not write its cursor over the new one. A yes typed into `settings.yaml` by hand runs no step: with no saved time, the first read stamps it, so events before that read stay. If a send was already tried that day, run `careerbrew telemetry status` to start the time at once. A `no` typed by hand runs no step either, so each ordinary command that runs under it takes the step: it removes the time and, when the log grew, restarts the company sink's cursor. A command does not wait for the settings lock for this; the next command takes the step. Limit: this needs a command between your two edits. `telemetry` and `backup` commands and a failed command do not always count. With no such command, careerbrew cannot see the `no`: use `careerbrew telemetry off` and then `on`. The company sink can also get events that are logged after the last such command, for example by the web app.
- **Off switches**, each stops every send: `DO_NOT_TRACK` (set and not `0`), `CAREERBREW_TELEMETRY=0`, `CI` (any value), `no`, a plugin policy `telemetry: false`, and the plugin host policy (`allowed_hosts`).
  If a plugin sets `telemetry: false`, the daily send leaves the consent time and log offset unchanged, even when a saved `yes` has no timestamp.
- **The key.** `CAREERBREW_POSTHOG_KEY` when set (empty means no key), then the Keychain (`careerbrew secret set posthog_key`, once on each machine). No key is committed to the repository. With a yes and no key, events are recorded locally and nothing is sent; `careerbrew telemetry status` says "no key: set one with `careerbrew secret set posthog_key`". A PostHog project key can only write events; it cannot read data. A value that is not one `phc_` key is no key. No output, log, or error prints it; the dry run shows `<posthog_key>`.
- **What leaves.** Event names from a fixed list (`telemetry.EVENT_NAMES`; a test checks every `events.emit` in the code). String fields only from fixed lists: `command` (names from the CLI parser), `status` (job funnel stages included), `error` (Python and careerbrew exception classes; any other is `other`), `story` (`us-<n>`), `source_kind`, `tier`, `route` (`telemetry.VIEW_ROUTES` or `telemetry.WEB_ACTS`), `step_kind` (`builtin` or `workflow`), `error_class` (`telemetry.STEP_ERRORS`), `action` (`telemetry.ACTIONS`), `via` (`cli`, `ui`, or `agent`), `signin` (`telemetry.SIGNIN`), `source` (`telemetry.ASK_SOURCES`), `recheck` (`telemetry.RECHECKS`), `from_version` (a release version), `tool` (`telemetry.LINKEDIN_TOOLS`: the LinkedIn proxy's pinned read and blocked tools; any other name stays local, its verdict still leaves). Numbers only when finite and at most 10^12; `ms` is sent as `duration_ms`. Every event also carries `app_version` (the version that logged the line, kept in its `v` field; else the sender's release version, else `0.0.0`), `os`, `arch`, `runtime` (`python`), `$geoip_disable: true` and `$process_person_profile: false`. The lists are checked again at send time, so an old or edited log line cannot carry text.
- **Sends.** Batches of 500. At most the newest 2,000 events from the last 30 days. The cursor moves only after a 2xx answer. A file lock (`telemetry.lock`) keeps two sends from overlapping. After an ordinary command (any but `telemetry`) and in the watcher, careerbrew tries at most once a day (a dead network costs one try), with 3 s shared by the Keychain lookup and all batches. A late key leaves events queued. An explicit `careerbrew telemetry send` allows 10 s per batch. A failed send never fails a command. The native binary does the same since #1947: after every command that writes a `cli.run` row (`telemetry` and `backup` excepted), and in the native watcher cycle.
- **Outcome events.** `careerbrew.install`, `careerbrew.week`, `careerbrew.upgrade`, `web.view` and `web.act` (table above), the `step_kind`, `seconds`, `error_class` and `changed` of `workday.update` (`changed` is false on an edit that keeps the status, which then sends no `seconds`), the step counts of `workday.end`, and the `via` of `cli.run`. Setup (`scripts/setup.sh`, `scripts/install.sh`, through `scripts/telemetry-install.sh`) saves its time and result locally; a yes emits them once. Nothing is recorded with `CI`, `DO_NOT_TRACK`, `CAREERBREW_TELEMETRY=0`, or `CAREERBREW_EVENTS=off`.

Careerbrew rejects malformed collector addresses before connecting. It drops nonfinite fields in an otherwise valid log line and keeps the other allowed fields.

Read the total back: `careerbrew telemetry users --days 28` (issue #365, the careerbrew bet's measure) asks the read-only PostHog query API (`POST /api/projects/<id>/query/` on `eu.posthog.com`, a HogQL `count(DISTINCT distinct_id)` of `cli.run` events in the window) and prints that one number on its last line. One stderr line says it counts public installs only: a corporate machine never sends to PostHog, so corporate use is never in it. It needs a PostHog personal API key with scope `query:read`, which you type once with `careerbrew secret set posthog_personal_key` (`CAREERBREW_POSTHOG_PERSONAL_KEY` overrides it; empty means no key). It prints no id, event, or key; with no key it exits 2 and names the fix, and on any other failure it exits 1 with no number. `--project <id>` picks the project (default: the key's current project, `@current`). Tests read a recorded answer (`tests/fixtures/http/eu.posthog.com/`).

The checkup reads `__telemetry-brief` without creating or showing an install ID. It removes host names and malformed dates and keeps errors off the page. A plugin sink or unreadable policy turns telemetry off.

Check it: `careerbrew telemetry status` (on or off and why, the answer, where the key comes from, events waiting, last send), `careerbrew telemetry send --dry-run` (the exact request; `--json` prints only the JSON). Tests set `CAREERBREW_POSTHOG_KEY=""` and a dead `CAREERBREW_TELEMETRY_URL`, and the hosted runners set `CI`, so no test reads the Keychain key or sends anything.

Across installs: the PostHog dashboard "careerbrew: product and performance" has one tile per tile section of [`telemetry-tiles.md`](telemetry-tiles.md) (its last section is the four command timing tiles). This machine's own totals: `careerbrew metrics field`. Agents (`/careerbrew`) send the owner here for these answers.

## Errors

- Every caught error writes an event with `ok: false`, the `story` it breaks, and an error code.
- External error reporting (for example Sentry) sits behind one adapter and is
  off unless `ERROR_REPORTER` is set in `.env`. Local file first.
- A failure that maps to a user story is a broken story: fix it before new work.
- This profile keeps personal data: errors stay local unless `docs/privacy.md` allows a service.

## Metrics

Each metric has a goal and a pivot (the value at which we change approach).
Show missing data as `(stub)`, never as a silent zero. Some sources answer 0
for a thing that does not exist (for example `gh` for an unknown label): check
that the thing exists first. Pin the exact query in the Command column; one
missing qualifier can change the number several times over.

| Metric | Goal | Pivot | Command |
|---|---|---|---|
| Success metric: share of outcome metrics in KEEP (see `docs/VISION.md`) | >= 75% | < 50% after 12 weeks | `careerbrew review` |
| Capability coverage (build) | 17/17 | < 15/17 | `scripts/metrics.sh capability-coverage` |
| Errors per day, by story | 0 broken stories | any story failing 2 days running | `grep '"cli.error"' private/logs/events.jsonl \| cut -c1-11 \| sort \| uniq -c` |
| Speed of `work collect` (wall time) | < 10 s with cache | > 60 s | `time careerbrew work collect` |
| Watcher CPU per cycle (p95) | < 500 ms | > 2000 ms | `grep '"day.cycle"' private/logs/events.jsonl` (field `cpu_ms`) |
| Watcher peak memory | < 120 MB | > 300 MB | same events, field `rss_mb` |
| Notifications acted on (opened, accepted, or dismissed) per pop-up | >= 0.5 | < 0.5 after 2 weeks: pop up pages only, keep the rest in the web app | `grep -c '"notify.act"' private/logs/events.jsonl` against the sum of `sent` in `"notify.check"` events |
| Web view shown again (a cached repeat, US-64) | < 100 ms | > 1000 ms | `heavy-run --exclusive cargo run --quiet --locked -p careerbrew-xtask --bin api-timing --` (seed); `grep '"web.api"' private/logs/events.jsonl` (fields `cached`, `ms`) |
| Warm views answering their first open from memory, at start and after new data (US-64, issue #142) | 14/14 | < 12/14 | `heavy-run --exclusive cargo run --quiet --locked -p careerbrew-xtask --bin api-timing --` (seed); `grep '"web.warm"' private/logs/events.jsonl` (fields `rebuilt`, `ms`) |
| Gate time (`scripts/check.sh`) | under the gate budget | 2x the budget | `scripts/metrics.sh` |
| Cost per run (tokens or money) | $0 (local route or fallback) | any paid call without an ADR | `grep '"route": "paid"' private/logs/events.jsonl \| wc -l` |
| LLM judge agreement with the owner's labels (US-66) | >= 85% on >= 20 labels | < 70%: switch to code graders per criterion | `evals/run.sh agreement` |

The US-23 CLI smoke test checks the 120 MB goal. The isolated watcher unit
test requires less than 120 MB on Linux and macOS and 160 MB elsewhere.
On Linux, `rss_mb` is `VmHWM` from `/proc/self/status`, not `ru_maxrss`:
exec copies the parent's peak into `ru_maxrss`, so a watcher started by a
large process reported that process's peak (#892). The hosted 160.1–162.3 MB
readings (#893) were pytest's peak; the watcher's own peak was 44.3 MB.
If Linux reaches 120 MB, profile imports and shared pages before raising the
limit.

Compare the main metrics with the closest competitor in `docs/VISION.md` → Prior art.

## Hand-over count

The native program counts, on this machine only, how often a command stayed native and how often it went to Python (#1682).
It writes one file per day in `~/.local/state/careerbrew/handovers/` (or under `XDG_STATE_HOME`), outside the data folder, and keeps 30 days.
A line holds the command, the caller (`terminal`, `pipe`, `web`, `watcher`) and the side: no argument, path, text or id.
Nothing sends it anywhere, and `CAREERBREW_EVENTS=off` stops it.

Run `target/release/careerbrew-native __handovers` for the last 7 days, most frequent first.
The Review view of the web app shows the same count with the 10 most frequent commands, on the Rust web server only (a home without team settings).
`scripts/doctor.sh` prints the summary line.

The count does not include these calls:

- a command that `config/native-routes.txt` routes to Python,
- a run with `CAREERBREW_NATIVE=off` or with no built binary,
- a web view that the native web server forwards to the Python server,
- a web program that `careerbrew open` starts from `CAREERBREW_WEB_BIN`: it is not counted as `serve`.

## Health check

`scripts/doctor.sh` prints one `ok` or `FAIL` line per check, each with its fix.
In code, make the fix part of the failing check's type, so a check without a
fix does not compile (or fails a test).
Add a check for every new dependency and for each way the main story can break.

## Checkup and caching

`scripts/checkup.sh` is the one repo-wide checkup. It ends with a run page
(`private/out/reports/repo-checkup-*.html`: Blockers, Next, Done, and each
section's text folded under Details) and prints only the page path and one
summary line; `careerbrew report latest --json` gives agents the same facts with
no page text. `scripts/check.sh` skips a
cache-eligible step that passed while its declared inputs are unchanged (an input hash, like the
nx cache). The leak scan, `merges`, format, lint, `types`, unit, exercises, `web-types`, e2e and Rust steps do not reuse cache entries.
The `types` step runs each available root checker; an unavailable Python checker
is still skipped. The separately named `web-types` and e2e steps also run each time: synthetic
external-input changes can make their old cached passes stale. With per-task caching (Nx, Turborepo), list every file a task
reads as its input, including root files a package's tests open, and prove it:
edit one file and check that the tasks reading it miss the cache. Cache hits log `"cached":true`. Use `NO_CACHE=1` after a tool
upgrade. For big suites, add affected-only test selection per stack
(`references/stacks.md` in the new-project skill).
Run `scripts/native-program.sh` before checkup. The native renderer (`careerbrew-native __report-html` in `crates/cbcli/src/steps/report_html.rs`) writes the page. Without a built program, `scripts/report-html.sh` exits 127 and leaves any previous page untouched.

The input hash covers file content only (tracked and untracked files that git
does not ignore). It is the same for `fast` and full mode, and the same before
and after `git add` or `git commit`. So a second `scripts/check.sh
fast` reuses eligible checks on the same files (the pre-push hook runs no gate since 2026-11-13; see [ci.md](ci.md)). Format, lint and unit checks (Python and root
JavaScript), exercise checks, web type checks, end-to-end tests, Rust checks, `leaks`, and `merges` always
run because their external inputs are not fully keyed. The `rust-inventory` step checks tracked
source assignments against the staged Git index on every Rust gate. A changed file reruns each affected cached step. Sensitive
terms and plugin sources can change outside the tracked tree. The `secrets`
step (gitleaks reads commits) also keys on `HEAD`, so each new commit
is scanned. The key copies the index with its mtime (`cp -p`): git re-reads a
file as new as the index (racy git), so a same-size edit in the second of a
`git add` still changes the key. Each cacheable step has one
file in `.metrics/cache/`, scoped to one checkout or worktree
(`xtask/tests/gate_cache_runtime.rs`). `scripts/input-key.sh` computes the key.

Some steps have inputs, like nx targets: `inputs_of` in `scripts/check.sh`
gives them git pathspecs that leave out notes no code reads (`TASKS.md`,
`RECURRING.md`, `docs/learnings/`), and `scripts/input-key.sh <pathspec>...`
hashes only the matching files. So a notes-only change re-runs the doc steps
and `unit` (which reads every file). End-to-end and web type checks still run;
other eligible steps can reuse a pass. `scripts/check.sh inputs <step>...` prints a step's pathspecs.
`xtask/tests/gate_inputs.rs` greps every code file such a step runs for a
left-out path and for walks over the whole repo, and fails on any hit not on its
reviewed list. This check does not qualify external runtime inputs. A cached step logs
`check.step` with `cached: true`, as before. `.metrics/e2e-results.json` still
uses the key over every file.

`scripts/e2e.sh` records each story file's result (`ok` or `fail`) under the
same key in `.metrics/e2e-results.json`, only when the key did not change
during the run. `scripts/metrics.sh capability-coverage` runs each distinct story once per
report, even after a green gate. It shares a result only among duplicate rows
in that report; external inputs can change between runs without changing the
repository key. It prints the number of distinct stories run
(`xtask/tests/story_batches.rs`). Other saved-result consumers still report
their recorded run and are not qualified as fresh by this rule.

### Native repository monitoring (#303)

- From the repository root, `cargo run -p careerbrew-xtask --bin repo-checkup` runs the eleven checkup sections. It checks hosted CI and refuses `CHECKUP_LOCAL_GATE=1`. Existing tools still provide health and repository reports. The native checkup-runs command records history. The native renderer reads the page setting and writes the page. The checkup calls `__telemetry-brief` to avoid creating an install ID. The checkup records its result in the same machine state file.
- `cargo run -p careerbrew-xtask --bin watch-upstream -- OWNER/REPO` polls GitHub with `gh`. It reports changes after the first snapshot. Set `--interval` and `--timeout` in seconds. They default to 60 and 1800. A rate limit keeps the last complete snapshot and delays the next read by at least five minutes.

- **Hypothesis**: Rust can report the same upstream changes and checkup verdicts without starting a local gate or reading real user data. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test repo_monitor --bin watch-upstream` on synthetic paginated responses, a virtual deadline and scratch checkouts with stub commands comparing text, page handoff and exit codes.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/checkup.sh`, `scripts/watch-upstream.py` and `tests/unit/test_watch_upstream.py`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

## Speed review

Each week (`RECURRING.md`), run `scripts/metrics.sh`. If a step got slower or
the gate is over its budget, file a task to make it faster.

- **Gate budget**: `scripts/check.sh` finishes in under 120 seconds on this machine.

### Native timing and proof reports (#303)

- **Hypothesis**: Rust can reproduce the timing table and README proof block while preserving all text outside the markers. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test proof_report` on synthetic step logs with empty, failed, cached, tied and slow runs, the committed proof data, synthetic field totals, missing fields and marker drift (exact output, exit status and README bytes).
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/metrics.sh` and `scripts/proof.py`. The native collector below replaces the Python entry point.
Resource measurements wait for the hosted migration batch.

From the repo root run `cargo xtask metrics` to summarize step timings.
`cargo xtask proof check` verifies the required metric fields and the
README proof block. `cargo xtask proof render` updates that block using
the existing proof JSON. Neither command collects fresh measurements.

#### Native proof collection (#303)

Use `cargo xtask proof collect` to update the report without editing the README.
The collector owns its counts for one invocation. It reads the last story results
and gate events, then asks the existing test, eval and privacy tools for counts.
Set `PROOF_EVENTS` to a colon-separated list of extra event files.
Each metric keeps one value per local day. A second run replaces that day's entry.

Only `PROOF_FIELD=1` requests local usage totals from the CLI. Use it only in
a local copy. A default run drops those metrics and their history from the
generated report. The public report never needs an account or a machine label.


- **Hypothesis**: Rust can collect the same README metrics and history without requesting local usage totals unless the owner opts in.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test proof_report` with synthetic commands, story results, gate events and field totals. Compare metric JSON, history, command calls and README output. Count `git ls-files '*.py' | wc -l`.
- **Success**: 100% agreement except for the new repair command, 0 unexpected field queries, 0 disclosed machine labels and 491 to 490 Python files from `00a3c0297`.
- **Pivot**: Retain the script for 1 difference, unrequested field query or leaked label.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998).

### Native gate regression checks (#303)

- **Hypothesis**: Rust tests can preserve batch decisions and cache invalidation even when the file tree stays unchanged. This retires two Python test modules.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test gate_cache_runtime --test batch_gate` against temporary repositories with stub steps. Compare statuses, merge order, event flags and G01 to G03 failure evidence. Count `git ls-files '*.py' | wc -l`.
- **Success**: 0 lost refusals, 0 hidden failures, 3 of 3 native failures observed, 0 surviving fixture groups and 491 to 489 tracked Python files from `00a3c0297`.
- **Pivot**: Keep the affected module for 1 missed invalidation, refusal, cleanup or evidence check.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998).


## Python hand-overs

Run `careerbrew metrics field --handovers` with native routing enabled.
The Rust binary reads the local event log without updating the field report
or sending anything. It shows two tables sorted by count, then by command
and reason. Each covers the preceding 7 or 28 days up to the current UTC
second. The lower boundary is exclusive. The clock matches event stamps.
An empty window shows a total of 0.

Native workday records use UTC event timestamps ending in `Z`, as the usage reader expects.

| Reason | What ran in Python |
|---|---|
| `arguments`, `registry`, `route` | The parser, registry lookup or command dispatch could not serve the input. |
| `home`, `redaction`, `team`, `policy`, `terminal` | A data root, output, team settings, business access or terminal check declined the command. |
| `handler` | The command handler declined without a more specific guard. |
| `stream`, `delegate` | A command sharing the console streams refused, or the native process replaced itself with Python. |
| `binary`, `legacy` | The binary could not start, or the refusal had no recognized reason. |
| `webroute`, `webguard`, `unmapped` | Python owns the route, the native handler declined it, or the server forwarded an unknown route. |

The table only prints names from the compiled routing tables. For example,
`web.post.inbox.item` groups all inbox records. Unknown forwarded routes
share `web.other`. No path parameter, query, argument or body is a label.
Malformed rows, future timestamps and unrecognized names or reason words
are skipped. Older CLI refusals without a reason appear under `legacy`.

A hand-over counts once at dispatch, even if Python then fails.
A native answer, a direct Python invocation, a disabled native route and
a web request with no reachable handler do not count. Logging off leaves
no observations. A failed hand-over log write also leaves a gap and
does not stop dispatch. Starting the Rust CLI directly skips the console
counter. A zero only describes the recorded window.

## Native checkup pages (#2463)

The list of the Python callers in train BZ (`ad8f142cf`, 26 December 2026) is in commit `2f7e9b221`.
It lists direct calls, shared test helpers, migration recorders and related fixtures.
Recorded suites replay saved answers without an interpreter. A live comparison still runs the reference.
Rows for hooks and simulated commands describe text fixtures only.
The last column marks files also changed by one of the seven migration PRs reviewed for this pass.

The repository checkup and deployment tests use a fresh temporary home per case.
Each test process caches the renderer path returned by Cargo.
The deployment test reads the saved blocker command even when the Python package is absent.

The shell checkup reads telemetry through `__telemetry-brief` even when a project interpreter is installed.
It uses the release program for the page setting and HTML, with `scripts/native.sh` to try an already installed alternate build when needed.
A failed HTML write is final. Only exit 64 permits another renderer attempt.
The launcher skips the release that returned 64. With no pinned Rust, set `CAREERBREW_NATIVE_BIN` to a compatible installed build or update with `scripts/native-program.sh`.
The report scripts do not install updates. If the launcher declines (64) or cannot start the renderer because the program and Cargo are missing (127), the shell writes recovery steps without any log or title text.
This plain page does not enter the report history. A write error still makes the checkup print the sections as text.
The shell cases in `map_2531_run_pages.rs` cover page output, P0 lookup failures, wrap-up actions, text mode and telemetry privacy.

For a shareable repository checkup, the native renderer shortens the home folder to `~` and redacts private paths and configured names before building the page.
For quoted private paths, it removes the whole path, including spaces, from the saved page, latest page and checkup copy.
The indexed HTML, latest page and checkup copy use the same bytes.
A standalone log remains personal.
If the native renderer exits 64 before writing because HOME is missing, the Rust checkup retries once with the account home for that child alone.
Both attempts use the same native path filter. In the shell checkup, only exit 64, before the renderer writes anything, permits a retry through the native launcher.
Other failures do not trigger a second write.

- **Hypothesis**: Using the native renderer for repository checkups removes live Python from the report fixture while preserving page content and exit codes.
- **Measurement**: Run `cargo test --locked -p careerbrew-xtask --test repo_monitor` on hosted Linux and count `rg -n 'Command::new\("uv"\)|project-python|careerbrew\.report' xtask/tests/repo_monitor.rs xtask/src/bin/repo-checkup.rs`.
- **Success**: 0 live interpreter calls for reports and 0 failing checkup cases.
- **Pivot**: At 1 page, privacy or exit-code mismatch, separate the affected case before rollout.
- **Anchor**: issue #2463 of this repository.

### Native entry points (#2767, step 5)

The doctor fails on a missing program during normal setup. When setup explicitly skips dependencies or the release build, the doctor reports the skipped native checks and still checks backup key permissions, deployment and tracked private files.

- **Hypothesis**: Requiring a built program for reports, install telemetry, LinkedIn MCP and doctor prevents stale environments from running. Setup keeps its exit code.
- **Measurement**: On hosted Linux run `cargo test --locked -p careerbrew-cli --test step_report_html --test step_map_telemetry_open --test ready_program --test step_linkedin_mcp --test map_2531_run_pages` with synthetic launchers.
- **Success**: 0 interpreter starts and 0 failures across the five suites.
- **Pivot**: Investigate any 1 unexpected start, changed setup status or missing build hint.
- **Anchor**: Python removal plan, step 5 (#2767) (2026).

### Run-page test retirement (#2276)

- **Hypothesis**: Native checks can catch a wrong newest page, an unreadable date or a private detail in a summary after the Python suite retires.
- **Measurement**: On hosted Linux run `cargo test --locked -p careerbrew-cli --test map_2531_run_pages --test open_report --test step_report_html --test step_day_plan_tasks --test step_unowned`. Compare all 29 Python test functions with their proof rows and count `git ls-files -- '*.py' | wc -l`.
- **Success**: 29 of 29 functions have native coverage, 0 failed tests, and 279 tracked Python files become 278.
- **Pivot**: Retain the suite for 1 missing proof or 1 unaddressed regression.
- **Anchor**: Retire proven tests (#2276), Feathers (2004).
