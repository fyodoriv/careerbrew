# User stories

See the [feature inventory](feature-inventory.md) to find the ranked workflow for a story ID. The [feature guide](features.md) gives its user benefit and attention estimate.

Each story is something you can do end to end. Every story has:
- a **Mode**: job search, job helper (your current job), or platform;
- acceptance criteria written as "Given …, when …, then …";
- an outcome **Metric** you feel (not a test count) with a **Target**;
- the **Panel** place where the user meets it: `Today`, `Jobs`, `Practice`, `Menu`, or `None` with the honest reason;
- the **Skill** an agent follows for it;
- the **Web views** it shows (or `none`), and for those, approved pictures of its key screens in `web/visual/` (US-75);
- its e2e test, which names the story id.

`cargo xtask check-stories` (a gate step) fails when any of these is missing. `scripts/check-docs.sh` fails when this file and `tests/e2e/` drift apart. The persona throughout is one programmer who wants the best next role, ideally remote, and wants to grow at the current job until then.

## One work panel

Careerbrew has one panel: **Today**, **Jobs**, **Practice**, and a **Menu** for history, infrequent tools and settings.
Today shows decisions first, then tasks, with each worker under its task.
Chats and approvals stay in the original desktop app.
Coding exercises open in Interview Vim in that same app.
A corporate machine shows no personal data and runs no job query.

The panel criteria describe the selected design, not proof that it has shipped.
A criterion marked **Not shipped** has that part in neither code nor test yet.
The [pre-registration](agent-hosts-development.md#one-desktop-work-panel-us-115-us-124) sets its success and pivot thresholds.
**Web views** names the existing screens; old links to them lead to these places:

| Existing view (`#/…`) | Panel place | Corporate machine |
|---|---|---|
| `today`, `workday`, `standup`, `notifications` | Today | work data only |
| `search`, `jobs`, `interviews` | Jobs | blocked |
| `teach` | Practice | general material only |
| `practice` | Practice | general Interview Vim only, personal cards and hours blocked |
| `library` | Practice | blocked |
| `dashboard`, `week`, `goals`, `review`, `reports` | Menu: history and plans | work data only |
| `work` | Menu: work evidence | work data only |
| `actions`, `setup` | Menu: tools and settings | role rules apply |
| `indie` | Menu | blocked |

## Shared host acceptance

Every story explicitly inherits `dual-host-shared-memory`:
- Given Claude Code or ChatGPT Work/Codex, when its CLI, agent or UI entry runs,
  then the existing action registry supplies the same action or a clear terminal-only
  reason; host controls use available native tools or a sequential alternative.
- Given shared semantic memory, when an agent starts and finishes a workflow,
  then it bootstraps/searches relevant procedures and records reusable decisions;
  private career records remain in Careerbrew under its existing policy.
- Given configured shared-memory tool failure, when an agent is asked to continue
  context-dependent work from docs alone, then it names the unavailable tool,
  blocks context-dependent readiness until repair, and offers deterministic CLI-only
  work. Intentionally unconfigured memory remains an explicit no-recall limit.
- Given a new story, command or skill without this contract, when the existing
  story gate runs, then it fails. Native account connections and privacy opt-ins
  are not copied; missing tools or authorization remain explicit limits.

See [Agent hosts](agent-hosts.md) for runtime, deployment and regression details.

# Platform

## US-01: Set up the project with one command

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** a new user or agent, **I want** one command that sets careerbrew up and opens the panel, **so that** I see what to do first within minutes.
- **Acceptance criteria**:
  - Given a finished setup, when I first open the panel, then Today shows the first decision or says nothing needs me, and Menu > Setup holds any step still open.
  - Given a fresh clone, when I run `scripts/setup.sh`, then it installs everything and ends with `doctor: all checks passed`.
  - Given a missing tool, when the doctor runs, then the failing line names the exact fix.
- **Metric**: time from clone to a passing `scripts/doctor.sh`. **Target**: under 5 minutes.
- **Skill**: `skills/careerbrew-start-session`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-01-setup.sh` | `check.step` |

## US-12: Install and remove a corporate plugin

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** an employee, **I want** to add and remove my company's rules from panel settings, **so that** company content shapes my panel without entering the base repo.
- **Acceptance criteria**:
  - Given an installed or removed company plugin, when I open Menu > Setup in the panel, then it names what the plugin changed, and a tampered file shows as a Today decision without company terms.
  - Given a plugin folder or git URL, when I run `plugin add`, then its ladder and policy apply and `plugin verify` reports it intact.
  - Given two teams in a plugin, selecting either team applies its defaults. A saved personal setting wins until the owner unsets it.
  - Given a changed plugin file, when I run `plugin verify`, then it reports TAMPERED.
  - Given an installed plugin, when I run `plugin remove --purge-data`, then its files, its origin-tagged records, and derived outputs are gone (drafts and project updates made from them stay).
- **Metric**: failed `plugin.add` events per month. **Target**: 0.
- **Skill**: `skills/careerbrew-corporate-setup`
- **Web views**: Setup

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-12-plugin.sh` | `plugin.add`, `plugin.remove` |

## US-13: Keep private and business data from leaking

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (background protection for every tab)
- **As** a user, **I want** every panel tab, log and export to keep my sensitive terms private, **so that** I can use careerbrew at work safely.
- **Acceptance criteria**:
  - Given a canary term in my data, when any panel tab, its error message or its log is produced, then the term appears nowhere outside the places that are allowed to show it to me.
  - Given canary terms in my data, when every command runs, then no canary appears in output, logs, or backups.
  - Given a staged file with a sensitive term or under `private/`, when I commit, then the leak check blocks it without printing the term.
  - Given business content and a piped stdout, when I pass `--show`, then careerbrew refuses.
  - Given a draft issue (from the `/work checkup` last step) that names a sensitive term or a `private/` path, when the agent runs `privacy scan --file` on it, then the scan fails without printing the term, and the agent posts only a draft that passes.
- **Metric**: leak findings from `careerbrew privacy scan` in the gate. **Target**: 0.
- **Skill**: `skills/careerbrew-privacy-guard`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-13-privacy.sh` | `cli.error` |

## US-15: Use a corporate and a personal machine together

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (machine role limits every tab)
- **As** an employee who job-hunts, **I want** each computer's panel to show only its own data and actions, **so that** two machines help me without mixing them.
- **Acceptance criteria**:
  - Given a corporate machine, when I open the panel, then the panel shows no Jobs tab and runs no job query, an old Jobs link says why, and Today and Practice hold no personal data.
  - Given a corporate-role machine, when I run a job-hunt command, then it refuses and points to the personal machine.
  - Given paired machines, when I export settings from the corporate machine, it refuses. A personal machine also refuses corporate settings.
  - Given a paired machine, when I move a score file with `--scores` in either direction, the next first lesson skips mastered topics. A note or unknown topic causes refusal without replacing the previous import.
  - Deleting the imported record restores local choices immediately for `teach next`. Today keeps its saved pick until the next day. If the record is damaged, teaching continues with local progress and shows how to import again.
  - Given a corporate machine, when the data folder or a backup target is in a cloud-synced folder, or a model route is hosted, then readiness fails or the exit refuses.
  - Given a bundle from the personal machine, when the corporate machine imports it, then only known settings apply.
- **Metric**: job-hunt records found on corporate-role machines. **Target**: 0.
- **Skill**: `skills/careerbrew-corporate-setup`
- **Web views**: none (US-37 shows how the web app hides job-hunt views on a corporate machine)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-15-machines-sync.sh` | `sync.export`, `sync.import` |

## US-22: Set up a plugin for a new job in one command

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** someone starting a new job, **I want** one command that sets up the company plugin and hands its steps to my panel, **so that** day one takes minutes.
- **Acceptance criteria**:
  - Given a new plugin with tokens still missing, when I open the panel, then Today shows one setup decision with the terminal command to type and never asks for a token in a panel field or chat.
  - Given a company name and tools, when I run `careerbrew plugin new <company> --connect jira,github`, then a private plugin repo is created with a ladder, terms, connectors, and safe policy, and it is installed.
  - Given the plugin, when setup finishes, then I see one copyable `careerbrew secret set` command per token, with no company name in it.
  - Given a non-empty target folder, when I run it again, then it refuses.
- **Metric**: `plugin_setup_minutes` in `careerbrew review` (first install to first collected evidence; `plugin refresh` keeps the first install time, and evidence older than it is skipped, so the value is never negative). **Target**: under 10.
- **Skill**: `skills/careerbrew-corporate-setup`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-22-plugin-new.sh` | `plugin.add` |

## US-26: Trust every recommendation because it cites a source

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Jobs
- **As** a job seeker, **I want** every tip and company fact in my panel to carry its source, **so that** I can check it before I rely on it.
- **Acceptance criteria**:
  - Given a company note opened from the Jobs tab of the panel, when a tip or rule shows, then its source link is beside it and a line without a source is never shown.
  - Given the knowledge files, when the gate runs `cargo xtask check-sources`, then any rule, tip, or company fact without a known source fails the gate.
  - Given a company guide, when I run `careerbrew interview <company> --show`, then each company-specific line shows its source URL.
- **Metric**: unsourced claims in the gate. **Target**: 0.
- **Skill**: `skills/careerbrew-company-research`
- **Web views**: Interviews

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-26-sources.sh` | `check.step` |

## US-27: Every story has a skill and a test

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (development contract)
- **As** a user who works through an agent, **I want** every panel action to have a skill and a test, **so that** the agent does the right thing from any tab.
- **Acceptance criteria**:
  - Given a story that names a panel place, when the story gate runs, then a missing place, criterion, skill or test fails it before a release reaches my panel.
  - Given the stories, when `cargo xtask check-stories` runs, then a story without a mode, criteria, metric, skill, or test fails the gate.
  - Given the skills, when `evals/run.sh` runs, then each skill has an act case and a refrain case, and CLI cases pass.
- **Metric**: stories without a skill or test. **Target**: 0.
- **Skill**: `skills/careerbrew-start-session`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-27-stories-skills.sh` | `check.step` |

# Job search mode

## US-04: Get a season strategy

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Jobs
- **As** a job seeker with one loop per company per season, **I want** the Jobs tab to show my current phase and which companies to practice on first, **so that** I never spend a dream loop unprepared.
- **Acceptance criteria**:
  - Given a saved season strategy, when I open the Jobs tab of the panel, then the current phase and the next company decision come first and the full tier list opens under it.
  - Given career-ops evaluation reports, when I run `jobs strategy`, then each company sits in exactly one tier and the current phase is marked.
  - Given readiness below the gate, when I ask about dream companies, then the plan keeps me in practice.
  - Given a company whose loop I already used (it reached a screen or a later stage), when the plan rebuilds, then that company is listed as used this season.
  - Given a company that rejected my application before any interview, or one I withdrew from before any interview, when the plan rebuilds, then the company stays in its tier, is not listed as used, and counts as no loop in the pass rates (issue 835).
  - Given suggestions, when I run `jobs strategy`, then the terminal lists each one by report number, suggested tier and Want (the companies stay in `out/strategy.md`), so I can choose without opening a file (issue 839).
  - Given a career-ops report scored after the last `jobs strategy`, when I open Job hunt, then it is among the suggestions I can choose, with no CLI call (the view computes the strategy again in memory and writes nothing). A posting whose newest career-ops liveness verdict is `expired` is never suggested, and a chosen one stays in its tier marked "posting closed".
- **Metric**: share of dream applications sent with readiness >= 0.8. **Target**: 100%.
- **Skill**: `skills/careerbrew-job-hunt`
- **Web views**: Job hunt

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-04-strategy.sh` | `jobs.strategy` |

## US-05: Drill with spaced repetition and rubric grading

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a job seeker, **I want** today's drill in the Practice tab, **so that** I work on what I miss most.
- **Acceptance criteria**:
  - Given a due drill, when I open the Practice tab of the panel, then it offers that drill first, and a coding drill opens in Interview Vim inside the same desktop app.
  - Given a new item, when I run `drill next`, then the lesson comes before the question.
  - Given my answer, when I grade it with `drill answer --met`, then the FSRS rating and the missed criteria come back.
  - Given an unknown criterion, when I grade, then careerbrew refuses.
- **Metric**: retention (reviews not rated "again", 30 days). **Target**: >= 0.8.
- **Skill**: `skills/careerbrew-interview-drill`
- **Web views**: none (voice practice in Interviews grades drill items: US-57)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-05-drill.sh` | `tutor.attempt` |

## US-06: See my readiness as charts

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a job seeker, **I want** my readiness trend beside practice, **so that** I know when I am ready.
- **Acceptance criteria**:
  - Given attempts or none, when I pick readiness in the Practice tab of the panel, then it opens the progress page and an empty history says "No data yet".
  - Given attempts, when I run `drill progress`, then a self-contained HTML file with SVG charts and table views is written.
  - Given no attempts, when I run it, then charts say "No data yet" instead of failing.
- **Metric**: readiness on core topics. **Target**: >= 0.7 before target companies.
- **Skill**: `skills/careerbrew-interview-drill`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-06-progress-chart.sh` | `cli.run` |

## US-17: Know every step of a company's interview, with tips

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Jobs
- **As** a candidate, **I want** each company's interview steps under that company in Jobs, **so that** nothing in the loop surprises me.
- **Acceptance criteria**:
  - Given a company in my pipeline, when I open it from the Jobs tab of the panel, then every step of its loop shows and a default loop is marked as the default.
  - Given a seeded company, when I run `careerbrew interview <company> --show`, then every step of its sourced loop appears with company notes, tips, traps, its own sources (never replaced by the company's whole source list), and the loop's `Loop checked` date from `meta.researched_on` (never the file's modified time).
  - Given a company with no sourced loop, when I run it, then the shared default loop for my level appears, marked as the default.
  - Given a sourced loop whose sources name no coding, system design or behavioral round and that is not marked `complete: true`, when I run it, then it is marked a partial loop, and my interview goal's study keeps the default loop's practice for those rounds.
  - Given my pipeline, when I run `careerbrew jobs interview-gaps`, then every pipeline company without a sourced loop is listed, best first, with the research step.
- **Metric**: `loops_sourced` in `careerbrew review` (share of dream and target companies with a sourced loop). **Target**: 100%.
- **Skill**: `skills/careerbrew-interview-coach`
- **Web views**: Interviews

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-17-interview.sh` | `cli.run` |

## US-18: Check my preparation interactively before an interview

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a candidate, **I want** a step-by-step readiness check I can start from Practice, **so that** I fix the biggest gap first.
- **Acceptance criteria**:
  - Given an upcoming company loop, when I start its readiness check from the Practice tab of the panel, then the check ends with one next exercise and keeps my earlier answers.
  - Given a company, when I run `careerbrew prep check <company>`, then every step's checklist is asked (or read from `--yes`), a readiness score is shown, and gaps are sorted by weight with the action that closes each.
  - Given drill readiness and my story bank, when the check runs, then those items are measured, not asked.
  - Given saved stories, the behavioral check counts stories with a situation, action, and result. It ignores case and surrounding spaces when counting distinct competencies from those stories.
  - Given repeated checks, when I run it again, then the score trend shows.
- **Metric**: `prep_score` in `careerbrew review` (latest prep score, companies checked in 14 days). **Target**: >= 0.8.
- **Skill**: `skills/careerbrew-interview-coach`
- **Web views**: Interviews

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-18-prep.sh` | `prep.check` |

## US-21: Catch interview emails in Outlook, Fastmail, and Proton

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Jobs
- **As** a candidate, **I want** interview and recruiter mail to reach the panel, **so that** I never miss a reply that needs me.
- **Acceptance criteria**:
  - Given a new interview message on a personal machine, when the panel refreshes, then Today shows one decision that opens the matching company under Jobs, and a failed account is named.
  - Given Outlook (Graph), Fastmail (JMAP), and Proton (Bridge IMAP) accounts, when I run `mail scan`, then messages are classified as LinkedIn alerts, applications, interview emails, or other, from metadata only.
  - Repeated scans keep one row per interview message id and count it once in the follow-up rate.
  - Given an account that cannot connect, when I scan, then the error is reported and the other accounts still work.
  - Given the legacy Outlook entry, a static-token 401 names the sign-in command. After device sign-in for the same mailbox, a scan reads it once.
  - Given more messages than fit in one page, when I scan, then later pages are included up to the provider's limit. If mail remains, the summary marks the scan as partial and names the account and cutoff.
  - Given a corporate-role machine, when I scan, then personal accounts are skipped and job mail is not processed.
- **Metric**: `interview_followup` in `careerbrew review` (interview emails followed by a logged stage within 2 days). **Target**: >= 90%.
- **Skill**: `skills/careerbrew-inbox-triage`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy, cutoff and error | `tests/e2e/us-21-mail.sh` | `mail.fetch`, `mail.error` |
| Outlook sign-in and legacy entry | `tests/e2e/us-81-outlook-sign-in.sh` | `mail.fetch`, `mail.error` |

# Job helper mode

## US-07: Collect evidence of my work

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** my work evidence to collect in one place behind the menu, **so that** nothing I do is forgotten.
- **Acceptance criteria**:
  - Given a source that fails during collection, when I open Menu > Work evidence in the panel, then it names the failed source and keeps the evidence already collected.
  - Given git sources, when I run `work collect` twice, then the second run adds nothing.
  - Given a broken source, when I collect, then it is counted with its reason and the others still collect.
- **Metric**: evidence_freshness_days. **Target**: <= 7.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Work

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-07-evidence.sh` | `work.collect`, `work.collect.error` |

## US-08: Back up my data encrypted and restore it

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** backup state in settings and a warning only when it needs me, **so that** a lost laptop does not lose my case.
- **Acceptance criteria**:
  - Given a failed or damaged backup, when I open the panel, then Today asks me to fix it, and a good backup stays quiet in Menu > Setup. (**Not shipped** on Today.)
  - Given my data, when I run `backup create`, then each configured repository gets an encrypted snapshot that verifies.
  - Given a damaged snapshot, when I verify it, then verification fails.
  - Given `backup_icloud` set to true, when I run `backup create`, then an encrypted snapshot also lands in iCloud Drive/careerbrew and restores (off by default; refused on a corporate machine).
- **Metric**: share of `backup.create` runs that verify. **Target**: 100%.
- **Skill**: `skills/careerbrew-weekly-review`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-08-backup.sh` | `backup.create`, `backup.restore` |

## US-09: Write my promotion doc and see what is missing

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** my promotion document and its gaps in the work record, **so that** I file the strongest case and know what to do next.
- **Acceptance criteria**:
  - Given a ranked gap list, when I open Menu > Work evidence in the panel, then the document opens from there and at most one top gap task reaches Today.
  - Given evidence and a ladder, when I run `work promo`, then a doc with evidence per competency and a priority-sorted gap list is written.
  - Given an unknown level, when I run it, then I get a clean error.
- **Metric**: promo_coverage. **Target**: >= 0.8.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Work

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-09-promo.sh` | `work.promo` |

## US-10: Rank my tasks

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** my tasks on Today in ranked order, **so that** I work on what matters.
- **Acceptance criteria**:
  - Given ranked tasks, when I open the Today tab of the panel, then decisions come before tasks, tasks follow their rank, and any worker on a task shows under it.
  - Given tasks, when I run `work plan --hours N`, then the plan fills N hours with the best-ranked tasks that fit.
  - Given a finished task, when I run `work done <id> <hours>`, then the actual hours feed calibration.
- **Metric**: estimate_ratio (actual / planned). **Target**: <= 1.3.
- **Skill**: `skills/careerbrew-day-planner`
- **Web views**: Work

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-10-plan.sh` | `work.plan` |

## US-11: Know when to pivot

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** a user, **I want** outcome labels with their pivot action behind the menu, **so that** careerbrew changes course from real data.
- **Acceptance criteria**:
  - Given a metric past its pivot threshold in the last saved review, when I open the panel, then Today offers one decision. Menu > History and plans > Review runs the full review. A later clean result clears the reminder. A damaged last entry shows a warning.
  - Given a metric past its pivot threshold, when I run `review`, then it shows PIVOT and the action.
  - Given no data, when I run `review`, then it shows no-data, never zero.
- **Metric**: share of metrics in KEEP. **Target**: >= 75%.
- **Skill**: `skills/careerbrew-weekly-review`
- **Web views**: Today, Review

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-11-review.sh` | `review.run` |
| saved review, bad record and recovery | `tests/e2e/us-35-web-app.sh` | `web.api` |

## US-14: Connect Slack, Google Docs, Jira, GitHub, Zoom, and Outlook securely

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** to connect my work tools from panel settings with tokens kept safely, **so that** evidence collects itself.
- **Acceptance criteria**:
  - Given a connector that is not working, when I open Menu > Setup in the panel, then it lists the steps and gives the terminal command for any secret.
  - Given six connectors with secret references, when I run `work collect`, then each adds tagged evidence.
  - Given an Outlook connector and no `calendars.yaml`, when I plan the day, then its Microsoft Graph calendar events count as meetings.
  - Given a literal token in config or a piped token, when I connect, then careerbrew refuses.
- **Metric**: share of `connector.run` events with `ok:false` per week. **Target**: 0.
- **Skill**: `skills/careerbrew-corporate-setup`
- **Web views**: Setup

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-14-connectors.sh` | `connector.run`, `secret.missing` |

## US-16: Get a LinkedIn block of my results

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** a paste-ready LinkedIn block from my work record, **so that** my profile shows impact without anything confidential.
- **Acceptance criteria**:
  - Given collected evidence, when I choose the LinkedIn block in Menu of the panel, then it runs the existing action and on a corporate machine it follows the business-reading policy.
  - Given evidence, when I run `work linkedin --show` in my terminal or the web app (or a policy sets `agent_may_read_business: true`), then impact-first bullets under 2,000 characters appear, scrubbed of terms, ids, links, and paths, plus a list of suspect words to review; on an agent's pipe it prints counts only.
  - Given equal-score results, when I run it, then the newest results win; and my `--role` keeps its words (scrubbed, never put in past tense).
  - Given results that describe building a feature or handling help desk triage, when I run it, then those phrases stay in the draft.
  - Given a policy with `public_metrics: false`, when I run it, then no digit or number word stays in the block or in the proof pack.
- **Metric**: runs blocked by the final leak check. **Target**: 0.
- **Skill**: `skills/careerbrew-linkedin-profile`
- **Web views**: none (the owner runs it in the Actions view or their terminal; there is no LinkedIn screen)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-16-linkedin.sh` | `work.linkedin` |

## US-23: A light background watcher fills my results-of-the-day list

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** a light watcher that keeps Today up to date, **so that** my results fill themselves and cost almost nothing.
- **Acceptance criteria**:
  - Given the watcher is paused or failing, when I open the Today tab of the panel, then it says so once, and new results appear under their task without a reload or a new tab.
  - Given `day watch on`, when work happens, then new evidence, finished meetings, and interview emails are appended to today's list, once each, and mail and calendars are read at most every 15 minutes.
  - Given `day watch pause`, when work happens, then nothing is appended until `day watch resume`, which continues from the last checkpoint.
  - After a break the watcher checks up to 14 days of mail and skips known messages. An open prep gate that fits the next free window triggers a suggestion when the next step changes.
  - Given a killed watcher, when it starts again, then it resumes without duplicates; each cycle stays under 500 ms CPU and 120 MB memory.
  - Given results with UTC, explicit-offset, or local timestamps, when I run `day results --show`, then the times use my configured time zone and rows follow chronological order; malformed or missing times stay listed with a blank time (issue #334).
- **Metric**: `watcher_cpu_ms` in `careerbrew review` (p95 CPU per cycle, last 50 cycles). **Target**: < 500.
- **Skill**: `skills/careerbrew-day-watch`
- **Web views**: Setup, Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-23-day-watch.sh` | `day.cycle`, `day.watch.start` |

## US-24: Know what to work on next

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** the panel to name my next step, **so that** every free slot goes to the right work.
- **Acceptance criteria**:
  - Given no open decision, when I open the Today tab of the panel, then one next task or practice step is first with its reason.
  - Given a meeting within 10 minutes, when I ask `day next`, then it says to prepare for the meeting.
  - Given a free slot, when I ask, then it names the best-ranked task that fits the slot, with the reason.
  - Given a saved plan and a higher-ranked task outside it that is due today or overdue, when I ask for the next step, then it can take the next task slot if it fits. The saved plan itself stays intact (#812).
  - Given an upcoming goal whose study blocks open today's plan, when I ask (or the watcher suggests), then it names the first study block whose planned end has not passed and that fits the slot, before any task, and points to `careerbrew teach next` (Teach me in the web app) (#811, test: `crates/cbcli/tests/port_day_peers.rs`, `crates/cbcli/tests/watch_loop.rs`).
  - Given no earlier recommendation fits and an open ask fits the time left, when I open Today, then Next step shows the oldest eligible ask with its source link. The CLI gives the action without revealing the source link (#374).
  - Given the end of work hours, when I ask, then it says to review the day.
  - Given the watcher is on, when the first cycle of a workday runs, then it builds the plan and notifies "Today's plan is ready" with counts only.
- **Metric**: `suggestion_follow_rate` in `careerbrew review` (suggested tasks done the same day). **Target**: >= 60%.
- **Skill**: `skills/careerbrew-day-planner`
- **Web views**: Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-24-day-next.sh` | `day.plan` |

## US-25: Plan my day from facts

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** a time-blocked plan on Today, **so that** my plan survives the day.
- **Acceptance criteria**:
  - Given a saved plan, when I open the Today tab of the panel, then its blocks show in time order under any open decision, and a task that no longer fits is named.
  - Given Outlook or ICS calendars, when I run `day plan`, then tasks are placed in free blocks only, inflated by my real estimate ratio, with yesterday's unfinished tasks first.
  - Given a plan for today, when I run it at 15:00 with no meetings and a 17:30 work end, then it uses the 150 minutes left. Any task that no longer fits shows under “No room today.” Plans for other dates use their full work hours.
  - Given a literal private ICS link in config, when I plan, then it is refused.
- **Metric**: `plan_done_rate` in `careerbrew review` (last workday's planned tasks done). **Target**: >= 70%.
- **Skill**: `skills/careerbrew-day-planner`
- **Web views**: Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-25-day-plan.sh` | `day.plan`, `calendar.error` |

## US-28: Import my company's real promotion criteria

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** to import my company's real promotion criteria once, **so that** the gaps in my work record use the real bar.
- **Acceptance criteria**:
  - Given a ladder file with a missing expectation, when I import it from Menu > Setup or the terminal, then the panel keeps the previous ladder and names the competency.
  - Given a ladder YAML from my company's criteria, when I run `careerbrew ladder import <file>`, then it validates and appears in `ladder list`, and `work gaps --ladder <id>` uses it.
  - Given a ladder missing an expectation for a level, when I import it, then careerbrew refuses and names the competency.
- **Metric**: share of promotion docs graded against a company ladder (not the generic one). **Target**: 100% at companies with published criteria.
- **Skill**: `skills/careerbrew-promo-research`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-28-ladder-import.sh` | `cli.run`, `cli.error` |

# Platform (v3)

## US-29: A second person installs careerbrew on personal and corporate machines

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** a colleague at the same company, **I want** one install that gives me my own panel, **so that** I get the same company rules without sharing data.
- **Acceptance criteria**:
  - Given two people with the same company plugin, when each opens their panel, then each sees only their own tasks, chats and records.
  - Given a clean clone, when I run `scripts/install.sh --role corporate --plugin <company> --plugin <team>`, then both plugins install, the team ladder becomes my default, and the strictest policy applies.
  - Given a team plugin that `extends` the company plugin, when the company plugin is missing, then install refuses, and the company plugin cannot be removed while the team plugin needs it.
  - Given two people, when both use careerbrew, then neither data root contains the other's data.
  - Given Apple Silicon and an x86_64 `.venv`, or a CLI that does not start, when I run install, then it rebuilds an arm64 venv or exits non-zero with the fix, never a silent exit 0.
- **Metric**: failed `plugin.add` events during installs. **Target**: 0.
- **Skill**: `skills/careerbrew-corporate-setup`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-29-second-person.sh` | `plugin.add` |

## US-30: Update careerbrew's code while it runs

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Today
- **As** a user or an agent improving careerbrew, **I want** updates to take effect while the panel and watcher run, **so that** improvements land with nothing lost.
- **Acceptance criteria**:
  - Given an update while the panel is open, when the new code starts, then the same single panel reconnects and drafts stay unchanged.
  - Given a failed watcher reload, when the panel next checks for changes, then Today shows one warning with `careerbrew day watch status`. Repeated failures, a damaged status file and connection loss keep that warning. A confirmed recovery clears it. The open draft stays unchanged.
  - Given a running watcher, when an update replaces the executable, then between cycles it checks the new executable for watcher support, re-executes in place (same pid), and keeps its state, pause, lock, and results.
  - Given an update that fails the check, the previous watcher keeps collecting results and reports the failure in `careerbrew day watch status`.
  - Given `careerbrew day watch reload`, when the watcher reaches a safe point, then it loads the current code.
- **Metric**: `watcher_cpu_ms` in `careerbrew review` (reloads must not raise the cost per cycle). **Target**: < 500.
- **Skill**: `skills/careerbrew-day-watch`
- **Web views**: Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-30-hot-reload.sh` | `day.watch.reload` |

## US-31: Pivot when the company or its promotion process changes

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Jobs
- **As** an employee, **I want** to hear when a company's hiring or promotion process changes, **so that** my prep and case follow the new rules.
- **Acceptance criteria**:
  - Given a changed interview process, when I open the Today panel on a personal machine, then one reminder links to that company in Jobs → Interviews. The detail shows what changed and when.
  - Given several changed companies, when I expand the reminder, then I see one link per company and keep my unsent answer. When the machine role is unknown or corporate, Today makes no interview request.
  - Given an updated ladder, when `careerbrew changes` runs (or the watcher's hourly check), then the change is recorded, the promotion case is re-assessed, and today's plan is rebuilt.
  - Given a changed company loop or source page, when changes run, then the job strategy is rebuilt and that company's prep is marked stale.
  - If the watcher cannot write the strategy or prep marks, it records the source error and finishes the cycle. The old snapshot keeps the change available for the next check.
  - Given a stale mark, when I run the prep check for that company, then the first gap is `company:changed`; answering it yes clears the mark.
- **Metric**: `promo_coverage` in `careerbrew review` (always graded against the current ladder). **Target**: >= 0.8.
- **Skill**: `skills/careerbrew-weekly-review`
- **Web views**: Today, Interviews

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-31-changes.sh` | `changes.pivot` |
| personal reminder and role guard | `tests/e2e/us-35-web-app.sh` | `web.api` |

## US-32: Keep company and hiring information fresh, including AI policies

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Jobs
- **As** a candidate, **I want** to see how fresh a company's interview facts and AI policy are, **so that** I do not prepare from old rules.
- **Acceptance criteria**:
  - Given a changed or old source page, when I open that company from the Jobs tab of the panel, then its checked date and stale mark show beside the facts.
  - Given a public page, when I run `careerbrew research page <url>`, then its text hash and fetch time are stored and a later change is flagged.
  - Given sources older than the limit, when I run `careerbrew research stale`, then they are listed, pipeline companies first; the gate fails on any source without a checked date.
  - Given a company guide, when I run `careerbrew interview <company> --show`, then its AI policy (allowed, partial, no) shows with the date and source.
- **Metric**: stale sources in `cargo xtask check-sources` output. **Target**: 0.
- **Skill**: `skills/careerbrew-browser-research`
- **Web views**: Interviews

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-32-research.sh` | `research.page` |

## US-33: See what interview loops share

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a candidate, **I want** practice ordered by the patterns that repeat across company loops, **so that** each hour of practice covers more interviews.
- **Acceptance criteria**:
  - Given several target loops, when I open the Practice tab of the panel, then the suggested exercise names the pattern it covers and opens in Interview Vim when it needs code.
  - Given the sourced companies, when I run `careerbrew interview-patterns`, then step frequency, the typical order, common transitions, AI-policy counts, and shared AI patterns appear.
  - Given an unknown company, when I open its interview guide, then I see majority steps plus system design from level 3 and offer negotiation, trimmed to the median complete loop length unless that would remove the last round of a kind.
- **Metric**: `loops_sourced` in `careerbrew review`. **Target**: 100%.
- **Skill**: `skills/careerbrew-interview-coach`
- **Web views**: Interviews

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-33-patterns.sh` | `cli.run` |

## US-34: Every skill starts from best practices and improves itself

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (development contract)
- **As** a maintainer, **I want** skills behind panel actions to follow current best practices, **so that** agents act the same from every tab.
- **Acceptance criteria**:
  - Given a skill that breaks a checked practice, when the gate runs, then it fails and no panel action or text changes.
  - Given any skill, when `evals/run.sh` runs, then a skill that does not load `best-practices` before its first step, or does not end with an Iterate section and a LESSONS.md, fails.
  - Given the browser-research skill, when it runs, then it also loads the playwright-best-practices and agent-browser skills and records site lessons.
- **Metric**: skills failing the best-practices or Iterate checks in evals. **Target**: 0.
- **Skill**: `skills/careerbrew-best-practices`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-34-skill-practice.sh` | `check.step` |

## US-66: Grade the assistant's answers with a local judge I have checked against my own labels

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (terminal only: owner grading of the local judge)
- **As** the owner, **I want** to grade frozen cases in my terminal and keep that work there, **so that** the local judge is trusted only when it agrees with me.
- **Acceptance criteria**:
  - Given a grading session, when I open the panel, then it offers no grading control and shows no frozen answer or judge verdict.
  - Given the `input:`/`expect:` cases and the `local` route in `config/models.yaml`, when I run `EVALS_LLM=1 evals/run.sh`, then every case outside the frozen set is answered with its skill as the prompt and graded one criterion per call (PASS, FAIL, or UNKNOWN with evidence), and a rerun with unchanged inputs calls no model.
  - Given fewer than 20 labels, or under 85% agreement, when a case is judged a failure, then it is listed as `[judge not trusted yet]` and the run still passes; once the judge agrees on >= 85% of >= 20 labels, a judged regression failure fails the run.
  - Given a case, when I run `evals/run.sh show` and then `evals/run.sh label <case> pass|fail`, then `evals/labels.jsonl` keeps my label with the answer I read and hashes of the answer and criteria, and `evals/run.sh agreement` reports the frozen set's label count, then after the last grade both halves and the trust line (with no frozen list: agree/total, each disagreement, and KEEP, CALIBRATE, PIVOT, or COLLECT).
  - Given an edited labeled answer, an unknown case, or a judge that does not answer (no server, or the model is not installed), when the evals run, then they fail and name the fix (`ollama serve`, `ollama pull <model>`, or `evals/run.sh show <case>`).
  - Given the frozen list, when I run `evals/run.sh grade`, then the next frozen case shows with its number out of 60 and no judge verdict, an answer with an email address outside the example domains is refused, and only after the last grade does `evals/run.sh report` write a local page whose trust line reads the held-out half (test: `crates/voice/tests/frozen.rs`).
  - Given a cache or label path inside the data root, then evals refuse it before reading or writing and name the external-path repair; synthetic CLI cases restore the caller environment before labels are checked (#423). Case and skill sources must stay in their repo folders and outside the data root.
- **Metric**: judge agreement with the owner's labels on the held-out half (`evals/run.sh agreement`). **Target**: >= 85% agreement and >= 70% of failed answers caught on 30 held-out labels; pivot to code graders below 70% agreement.
- **Skill**: `skills/careerbrew-best-practices`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-66-llm-evals.sh` | none (a dev tool: it writes no app events) |

# Web app

## US-35: Use careerbrew as a web app with several views

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** a user, **I want** one panel with Today, Jobs, Practice and a menu, **so that** I never choose between many pages.
- **Acceptance criteria**:
  - Given an old link to any earlier view, when I open it, then the panel shows the matching tab or menu item, keeps the link's filters, and says why a view is blocked on this machine.
  - Given `careerbrew serve`, when I open the printed URL, then the app loads with my token and every view opens from the navigation with real data.
  - Given an interview company link, when I open it, then its loop, AI policy, tips, traps, and sources show.
  - Given a view that is blocked on this machine, when I open it, then a clear message explains why.
  - Given the panel navigation, when I open the app, then it shows Today, Jobs, Practice and Menu; history, infrequent tools and settings sit under Menu, and Actions says under its title that it runs any careerbrew command from the browser.
  - Given a screen 375, 768, or 1280 px wide, when I open each view, then nothing scrolls sideways: not the page and not any part of it (tables stack into one block per row, long text wraps, the top bar wraps).
  - Given any view, when it shows two or more cards, then one spacing token (`--space-4`, 16 px) separates every stacked card, grid row, and column, so no two cards touch (issue #142; test: `web/e2e/blocks.spec.ts`, run by `tests/e2e/us-58-action-feedback.sh`).
- **Metric**: browser console errors during the e2e walk through all views. **Target**: 0.
- **Skill**: `skills/careerbrew-start-session`
- **Web views**: all

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-35-web-app.sh` | `web.api` |

## US-36: Plan ahead in the web app

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** the week behind the menu, **so that** Today stays short and I can still plan ahead.
- **Acceptance criteria**:
  - Given a task added to the week, when I return to the Today tab of the panel, then it appears in order, and Menu > Week holds the full week.
  - Given calendars and tasks, when I open Week, then each day shows its meetings, free minutes, and scheduled tasks, for 5, 7, or 14 days.
  - Given a new task added in Week, when the view refreshes, then the task appears in a free slot, and future days are planned without writing plan files.
  - Given a task bigger than the focus time of any one day, when I open Week, then it is listed as too big for one day with its hours and the most focus time a day has (split it), and "No room" names only the tasks that wait for room (tests: `test_plan_week_says_a_task_is_too_big_for_one_day_not_no_room`, `web/e2e/app.spec.ts` "Week plans ahead").
- **Metric**: `plan_done_rate` in `careerbrew review`. **Target**: >= 70%.
- **Skill**: `skills/careerbrew-day-planner`
- **Web views**: Week

| Case | Test | Log event |
|---|---|---|
| happy | `tests/e2e/us-36-plan-ahead.sh` | `day.plan` |

## US-37: The web app's API stays local and private

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (private local server behind every tab)
- **As** a user, **I want** every panel tab to read through a private local server, **so that** nothing leaves my machine.
- **Acceptance criteria**:
  - Given a stopped local server, when the panel refreshes, then one notice says live refresh stopped, and on a corporate machine the Jobs tab makes no request for job data.
  - Given a request without the token (it lasts across restarts, US-71), when it reaches the API, then it gets 401; a foreign Host header gets 403.
  - Given a corporate-role machine, when the app asks for job-hunt views, then the API answers 403 and the app explains it.
  - Given a corporate-role machine, when the app opens, then the panel shows no Jobs tab and no blocked menu item, not even while the role loads, and the app never calls their endpoints.
  - Given any response, when the browser receives it, then it is `Cache-Control: no-store` and cannot be framed by another site.
  - Given evidence, the inbox, or a day log written by any process, when the app polls `/api/changes`, then the version moves and the open Today, Week, and Dashboard views refetch without a reload (polling pauses while the tab is hidden).
  - Given the server stops or `/api/changes` fails 3 polls in a row, when I look at the page, then one notice says "Live refresh stopped: careerbrew is not answering" with the time of the last good poll; a single failed poll shows nothing, and the next good poll removes the notice (tests: `web/src/live.test.tsx`, `web/src/App.test.tsx`, issue #842).
  - Given `careerbrew open`, when I run it, then my default browser opens the running app with its token, and the token never prints to the terminal.
  - Given a careerbrew server on the web app's port that careerbrew does not track (a crash, a test run, or another data folder left it), when I run `careerbrew open` (or `careerbrew`, or click a notification), then it stops that server, starts a tracked one, and opens a link that works (never "missing or wrong token"); given two starts at once, then one server runs and both get its link; given a program that is not a careerbrew server on the port, then it is never stopped and the error names its pid and the fix (tests: `crates/cbcli/tests/step_map_c6_serve.rs`).
  - Given an app that is already open, when I run `serve` on its port, then it names the busy port and exits with code 1 without printing a token.
- **Metric**: API guard failures in `web_rows_server` and `web_rows_views`. **Target**: 0.
  Native code refuses damaged records before dispatch. These tests check the refusal, privacy and unchanged files in place of Python's exact exception events and its 200 attempts to check that `web.act` preceded the reply.
- **Skill**: `skills/careerbrew-privacy-guard`
- **Web views**: Job hunt

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-37-web-api.sh` | `web.api` |
| untracked server on the port | `tests/e2e/us-37-web-api.sh` | `web.untracked` |


## US-38: Merge my Notion career workspace into careerbrew

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** a job seeker moving from Notion, **I want** imported items to land in their panel places, **so that** I lose nothing when I switch.
- **Acceptance criteria**:
  - Given an imported bundle, when I open the panel, then job items are under Jobs, cards under Practice, and work evidence under Menu > Work evidence.
  - Given a Notion bundle with a manifest, when I run `careerbrew import notion`, then every kind lands in its feature (Library, Jobs board, application log, practice deck, profile skills, story bank, work evidence) and `--check` prints N/N.
  - Given the same bundle again, when I re-import, then nothing is duplicated and my practice history is kept; given a manifest whose counts do not match the files, when I import, then it refuses and names the kind.
  - Given a corporate-role machine, when I import, then it refuses: interview prep stays personal.
- **Metric**: items present / items in the bundle (`careerbrew import notion --check`). **Target**: 100%.
- **Skill**: `skills/careerbrew-notion-import`
- **Web views**: Job hunt

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-38-notion-import.sh` | `notion.import` |

## US-39: Practise interview knowledge with flashcards

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a candidate, **I want** flashcards in the Practice tab, **so that** short review fits any break.
- **Acceptance criteria**:
  - Given due cards, when I open the Practice tab of the panel, then one card is offered and grading it keeps me in the same tab.
  - Given due and new cards, when I open Practice or run `careerbrew cards review`, then due cards come first, new cards are mixed by topic and capped per day, and the answer stays hidden until I ask.
  - Given my grade, when I press 1–4, then FSRS schedules the next review, and a card failed 8 times is suspended as a leech until I unsuspend it.
  - Given reviews over 30 days, when I open stats, then I see due, new, retention, streak, and per-topic counts.
  - Given reviews, when I open Practice, then the open question, the reviews this week and the next topic show first, and **All numbers** opens the rest. With no reviews, one line says what to do next, and a damaged review record shows an error.
- **Metric**: `retention` in `careerbrew review`. **Target**: >= 0.8.
- **Skill**: `skills/careerbrew-interview-drill`
- **Web views**: Practice

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-39-flashcards.sh` | `cards.review` |

## US-40: Get a fresh corporate machine ready and build its company plugin

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** an employee on a corporate machine, **I want** a panel that works safely there, **so that** work help never carries my personal data.
- **Acceptance criteria**:
  - Given a failed readiness check, when I open the panel on the corporate machine, then Today shows the first blocker with its fix, and no tab shows job or personal items. (**Not shipped:** Today shows no readiness blocker. `careerbrew machine ready` names it on its run page.)
  - Given a git bundle, when I follow `docs/corporate-machine.md`, then the clone blocks pushes and the install sets the corporate role.
  - Given a fresh install, when I run `careerbrew machine ready`, then each failed check is a blocker on its run page and names its fix.
  - Given a filled plugin (real ladder, terms, target level, policy), when I run `plugin refresh` and `machine ready`, then its summary line says `corporate readiness: N/N`, never shows the company name, and job-hunt commands stay blocked.
- **Metric**: readiness checks passed on the corporate machine (`careerbrew machine ready`). **Target**: N/N.
- **Skill**: `skills/careerbrew-corporate-plugin`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-40-corporate-rehearsal.sh` | `plugin.add` |

## US-41: See the most efficient work action for every horizon, with why

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** my longer horizons behind the menu, **so that** Today holds only what I can act on now.
- **Acceptance criteria**:
  - Given ranked horizons, when I open Menu > History and plans in the panel, then each shows its top action, and Today repeats only the one for today.
  - Given ranked tasks, a calendar, and a ladder, when I open the Dashboard (or run `careerbrew work focus`), then each of the 7 horizons shows its top action and a why with the numbers behind the rank.
  - Given no tasks, when I open it, then empty horizons name the action that creates their data, and nothing is invented.
  - Given ranked tasks with hours, when I open the Dashboard, then a Tomorrow card lists the next workday's proposed tasks with time, title, and project, and links to Today's plan.
  - Given tasks that today's plan holds, when I open the Dashboard, then Tomorrow does not repeat them: it is Week's next workday planned from now, so late in the day the unfinished tasks move to it (tests: `the_focus_blocks_answer_as_python`, `web/e2e/app.spec.ts` "Dashboard shows the best action").
  - Given a company plugin ladder, when I open it, then "This company" names the company ladder's highest-weight competencies.
- **Metric**: horizons with an action and a why on the seeded data (`npx playwright test -g Dashboard`). **Target**: 7/7.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Dashboard

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-41-focus-dashboard.sh` | `work.focus` |

## US-42: Connect a work tool by following only what careerbrew prints

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** a new user, **I want** one connect flow in settings, **so that** every tool works without reading docs.
- **Acceptance criteria**:
  - Given a saved connection with a required field or token reference missing, when I open the panel, then Today shows one next step and links to Menu > Setup for the full list. If Outlook needs me to sign in, that step comes first. Each repair reveals the next missing step until the reminder clears.
  - Given `careerbrew connect jira`, when a field such as the email is missing, then it asks for it (or names the flag when not in a terminal).
  - Given a token that fails `/rest/api/3/myself`, when I connect, then it says FAIL with the fix and saves nothing.
  - Given a scoped Atlassian token, when the site URL refuses it, then careerbrew finds the cloud id and saves the `api.atlassian.com` gateway as the base URL.
  - Given connectors that are not working, when I open the Setup view, then each one lists the steps that finish it.
- **Metric**: connectors saved that fail their first collect. **Target**: 0.
- **Skill**: `skills/careerbrew-corporate-setup`
- **Web views**: Today, Setup

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-42-connect.sh` | `cli.run` |
| two incomplete connections and live repair | `tests/e2e/us-35-web-app.sh` | `web.api` |

## US-43: Keep my data encrypted on disk

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (protection for data behind every tab)
- **As** a user, **I want** the data the panel shows to stay encrypted on disk, **so that** a lost or shared computer exposes nothing.
- **Acceptance criteria**:
  - Given encrypted records, when the panel reads them for a tab, then no plaintext copy is written, and an unreadable record shows a repair step instead of an empty list.
  - Given any careerbrew command that writes data, when I look at the file on disk, then it is ciphertext and careerbrew still reads it.
  - Given older plaintext files, when I run `careerbrew data encrypt`, then `careerbrew data status` shows every file encrypted.
  - Given the wrong key, when careerbrew reads a file, then it stops with an error that names the key, never garbage.
  - Given an encrypted data file, when I run `careerbrew data show <file>`, then it prints the file decrypted (sensitive terms redacted) and no file changes; given an agent, when it runs `data show <file> --keys`, then it gets key names and value types only, and the text of any file outside the top of the data root and `jobs/`, `tutor/`, `prep/`, `linkedin/` (in any letter case) is refused to a pipe (exit 3) unless the plugin policy allows agents to read business data; for such a file, `--keys` never prints a name that keys a map, such as a project name (issue #103). A root-relative path and the same path with one leading `private/` behave alike, including business refusal and structure-only output; path traversal and symlinks outside the data root remain refused (#366).
  - Given a profile and owner-supplied name or employer, when the owner uses `data set profile.yaml`, then the selected fields change without an editor, the result hides their values, and the file remains encrypted when encryption is on (#412).
- **Metric**: plaintext files under the data root outside `logs/` and `out/` (`careerbrew data status`). **Target**: 0.
- **Skill**: `skills/careerbrew-privacy-guard`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-43-encryption-at-rest.sh` | `data.encrypt` |
| read-only show and `--keys` | `tests/e2e/us-43-data-show.sh` | `data.show` |

## US-44: Learn from a public study deck that keeps improving

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a learner, **I want** the study deck in the Practice tab, **so that** I can read an explanation and report a bad card.
- **Acceptance criteria**:
  - Given a revealed card, when I report a problem in the Practice tab of the panel, then the card leaves review for a rewrite and the next one shows.
  - Given my private cards, when I run `careerbrew cards explain-queue`, then it lists the questions no public card explains yet, and behavioural answers never appear in it.
  - Given generated cards, when I run `careerbrew cards publish <file>`, then cards that meet the bar are merged into `knowledge/cards/`, personal questions get a private, encrypted explanation instead of a public card, and a card below the bar or with personal data is refused.
  - Given a better prompt or a card learners keep failing, when I run `explain-queue`, then those cards come back for a rewrite.
  - Given the public deck, when I open Library or reveal a card in Practice, then I can read its explanation and report a problem, which sends the card back for a rewrite.
- **Metric**: share of the owner's non-personal cards with a public explanation (`careerbrew cards explain-queue` count of new cards). **Target**: 100%.
- **Skill**: `skills/careerbrew-card-explainer`
- **Web views**: Library

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-44-public-study-deck.sh` | `cards.publish` |

# Teacher mode

## US-45: Learn one step at a time in teacher mode

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a learner, **I want** one teacher step at a time in Practice, **so that** I always know what to study next and why.
- **Acceptance criteria**:
  - Given no upcoming goal, when I open the Practice tab of the panel, then it offers to set a goal and shows no lesson, and with a goal it shows one step with its reason.
  - Given an upcoming goal, when I open Teach me, then I see one step with the reason it is next, and finishing it shows the teacher's short message and the next step.
  - Given no upcoming goal, when I open Teach me, then I see only a "Set a goal first" step, never a lesson.
  - Given an agent's approval request, when I open teacher mode, then it comes first, and the agent can act only after I approve it.
  - Given my written feedback or signals the teacher sees (slow steps, stuck exercises, repeated mistakes), when I run `careerbrew teach improvements`, then each becomes a proposal with a fix.
  - Given my own or an imported Notion card to check, when I save a fix in Teach me, then the card is updated in place by its id (no second card, review schedule kept) and the fix survives a Notion re-import until the answer changes in Notion (issue #846, test: `crates/cbcli/tests/teach_fix.rs`).
  - Given a lesson, when I explain it back in my own words and press "I understand it", then my explanation is saved encrypted in `teach/explanations.jsonl` with the lesson's pattern and the teacher says so (issue #858, tests: `crates/cbcli/tests/teach_flow.rs`, `crates/cbcli/tests/rows_teacher.rs`, `crates/sources/src/leetcode.rs`, `web/e2e/app.spec.ts` "Teach me: confirm a lesson").
  - Given a step from `careerbrew teach next --json`, when an agent runs `careerbrew teach complete <id>` with the learner's answer and time, then the progress and hours match the web app, and a stale id writes nothing (#1310).
  - Given a week whose plan names a drill, or one AI drill a week without a plan (always on a corporate machine), when I reach it in Teach me, then I answer, tick what I covered, and the score is saved once (#1330).
  - Given the AI engineering topic, when I solve exercises, then all cards of each area are out by its last exercise, and design cards open with the first design drill (#1329).
- **Metric**: `teacher_steps_done` per day (event `teach.step`). **Target**: >= 8.
- **Skill**: `skills/careerbrew-teacher`
- **Web views**: Teach me

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-45-teacher.sh` | `teach.feedback` |

## US-46: Practise coding exercises in the right order with time and quality measured

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a learner, **I want** coding exercises to open in Interview Vim in the same desktop app, **so that** I practice as I will in the interview.
- **Acceptance criteria**:
  - Given a coding exercise, when I start it from the Practice tab of the panel, then Interview Vim opens in that app's terminal, keeps my draft on a second start and submits nothing by itself.
  - Given the curriculum, when I list it, then the first 150 roadmap exercises run from arrays and hashing to bit manipulation, followed by the handbook tree exercise.
  - Given a goal with the topic `ai engineering`, when the teacher picks the next step, then the AI engineering patterns come first and each lesson shows its guide links; without the topic the order stays as above and no AI exercise is offered (`crates/cbcli/tests/ai_track.rs`, `web/src/teach.test.tsx`).
  - Given a goal with the topic `ai engineering`, when I solve an exercise, then one new flashcard follows it (due reviews go first) from an area whose lesson I confirmed, the area I just practiced first; it comes back when it is due. A failed exercise, a full daily card limit or cards I rated low bring no new card (`crates/cbcli/tests/teach_flow.rs`).
  - Given a submission, when it runs, then I see tests passed, whether it meets the expected complexity, readability findings, and a score; time is stored.
  - Given that Python exercises are the practice language, when I run one, then it uses my own `python3` and careerbrew itself starts no Python. Without `python3` I read one sentence that names the fix (#2633).
  - Given a correct solution on a busy machine, when the complexity check runs, then it still passes: each run is timed in CPU time (time spent waiting for a CPU does not count as growth, and does not cut the run off as too slow), growth is fitted over 3 sizes from the median CPU time of 5 runs at each size, and only a wrong class (for example quadratic for linear, or cubic for quadratic) fails.
  - Given problems I solved elsewhere, when I sync a public LeetCode profile or list slugs, then those exercises are skipped.
  - Given a coding step in a desktop panel, when it shows, then I read the statement and have no browser code field: Interview Vim holds the answer (with my saved browser draft when the file is new), and the step names what to type in the /work chat to grade the saved file. Only I submit. On a work computer the chat opens the exercise, because the panel button opens general practice there (`web/src/teach.test.tsx`).
  - Given code I type in the exercise editor of a plain browser, when it saves, then it goes to the encrypted `teach/drafts.json` so a reload or restart keeps it; a failed save shows "Not saved" with the fix by the editor until a later save succeeds (issue #857; tests: `web/src/teach.test.tsx`, `web/e2e/inputs.spec.ts`).
- **Metric**: `exercise_pass_rate` (first-try passes over attempts, event `exercise.submit`). **Target**: rising week over week.
- **Skill**: `skills/careerbrew-teacher`
- **Web views**: Teach me

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-46-exercises.sh` | `exercise.submit` |
| draft save failure and retry | `web/src/teach.test.tsx`, `web/e2e/inputs.spec.ts` (run by `tests/e2e/us-72-every-control.sh`) | `web.api` |

## US-47: Set my own goals and have the schedule follow them

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** a user, **I want** to set and change goals behind the menu, **so that** Today and Practice follow what I am working toward.
- **Acceptance criteria**:
  - Given a changed goal, when I return to Today or Practice in the panel, then the next step follows the new goal and Menu > Goals keeps the others.
  - Given an agent without a terminal, when it tries to set a goal, then it is refused.
  - Given a new upcoming goal, when I save it, then today's plan starts with its study blocks in the same response.
  - Given a different goal, when I save it, then the old goal's blocks are gone.
  - Given several upcoming goals, when I change any of them, then the nearest goal still ahead drives the schedule, and the next takes over when its date passes.
  - Given a job-search goal and a saved job-switch plan (`out/reports/job-switch-<date>.json`), when the day is before the plan's first application week (stage Warm-up, Applications, Top pick, Stretch, Interview loops or Negotiation), then the goal blocks are exercise and then cards, with no applications block; on and after that week, or with no plan or no such week, the order is applications, exercise, cards (issue #1595, tests: `crates/cbcli/tests/day_plan_phase.rs`, `crates/cbcli/tests/goal_rules.rs`).
  - Given a dated current goal, when I (or the switch-strategy skill) set a goal dated after it, then the new goal joins the queue behind it and the output names the goal that stays current; a goal dated before it replaces it, and the output names the goal it replaced (issue #828).
  - Given a goal I renamed, when I add a new goal with its old title, then both goals save: the renamed goal keeps its id and the new one gets a free id such as `learn-graphs-2`. Only two goals with the same title are refused (issue #859, test: `crates/cbcli/tests/goal_identity.rs`).
- **Metric**: `goal_replan_seconds`. **Target**: < 1 s.
- **Skill**: `skills/careerbrew-teacher`
- **Web views**: Goals

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-47-goals.sh` | `goals.update` |

## US-48: Choose the jobs I want

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Jobs
- **As** a job seeker, **I want** to choose the jobs I am after in the Jobs tab, **so that** the panel only pushes work I want.
- **Acceptance criteria**:
  - Given suggested jobs, when I accept or dismiss one in the Jobs tab of the panel, then it leaves the suggestions once and nothing is applied or sent.
  - Given career-ops evaluation reports, when the strategy runs, then tiers are empty and suggestions are listed until I choose.
  - Given a report number, when I choose it, then any spelling of that number works (`2` and `002`), and an unknown number is refused.
  - Given a report with no score, a company that used its loop this season, or a number two reports share, when I choose it, then `jobs choose` refuses with the reason (a shared number names both files), so every choice shows in a tier (issues 836, 837).
  - Given my choice, when the strategy runs, then the job is in the tier I chose, and I can take it back.
- **Metric**: chosen jobs with a sourced interview loop (`loops_sourced`). **Target**: >= 1.0.
- **Skill**: `skills/careerbrew-job-hunt`
- **Web views**: Job hunt

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-48-job-choice.sh` | `jobs.choose` |

## US-49: Never make the same mistake twice

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a learner, **I want** my past mistakes to come back in Practice, **so that** I stop repeating them.
- **Acceptance criteria**:
  - Given a missed idea that is due, when I open the Practice tab of the panel, then it returns before new material and says why.
  - Given a failed attempt, when it is graded, then the mistake has a kind and a prevention tip, and a card joins the `mistakes` deck.
  - Given the same mistake again in the same pattern, when it is graded, then it is marked as a repeat and becomes the teacher's next step.
- **Metric**: `mistake_repeat_rate`. **Target**: < 15%.
- **Skill**: `skills/careerbrew-teacher`
- **Web views**: Teach me

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-49-mistakes.sh` | `exercise.submit` |

## US-50: Know which project sources are stale before I work from them

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** to hear only about sources that have gone stale, **so that** I act on current facts.
- **Acceptance criteria**:
  - Given a stale source I can read, when I open the panel, then one housekeeping item sits under Today's tasks, the watch list is in Menu, and a reference-only link is never counted.
  - Given a project, when I add sources and run `work project check <name> [<ref>]`, then `checked_at` (UTC) is stamped on one source or all of them, with an optional one-line status.
  - Given `--stale-after 7d`, when a source was never checked or is older than 7 days, then `show`, `list`, `checkup`, `day next`, and `work focus` (and the Dashboard) list it first.
  - Removing one exact source drops it from the watch list. The printed undo command restores its position, check status and reference setting until the next removal in that project. Links with a path starting in `/pages/` keep the full URL.
  - Given an unknown project or a duplicate source, when I run a command, then it refuses and names the fix.
  - Given the record, when it is on disk, then it is encrypted at rest and holds pointers and dates only.
  - Given `--memory` naming an agent memory index (`MEMORY.md`), when I add the project, then it refuses and suggests `<project>-research-log.md`; a folder gets that log; checkup flags old records that point at an index.
  - Given a company plugin with `agent_reads`, when checkup runs, then stale sources of those kinds are labeled "agent reads this" instead of failing; `agent_reads: [url]` covers `url` sources, and careerbrew never fetches a source of any kind the agent reads (test: `step_map_c.rs`). `work project show` gives such a stale source the agent step (read it with the agent's tools, then `careerbrew work project check <name> <ref> --status "<one line>"`), never a connector to set up (test: `step_map_c3.rs`).
  - Given a source careerbrew cannot read (a link that opens a sign-in page: Google Docs, Sheets, or Drive, Outlook or Microsoft 365, Slack), or one I mark with `work project reference <name> <ref>`, when its limit passes, then it is a reference: never read, never stale, so never in Housekeeping, `checkup`, `day next`, or `work focus`; `show` says why, and `--off` tracks it again (test: `step_map_c.rs`).
  - Given a `url` source on a host outside the plugin policy `allowed_hosts` (for example a company web app behind single sign-on) and no `agent_reads: [url]`, when checkup runs, then it is a reference read by you, not a failure; `show` names the host and the policy (test: `step_map_c.rs`).
- **Metric**: sources older than their limit when an agent starts work (`careerbrew checkup` "project sources fresh"). **Target**: 0.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Dashboard

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-50-work-projects.sh` | `work.project` |

## US-51: Hand anything to a project, and let checkup research what changed

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (development record)
- **As** the owner, **I want** features absorbed from other tools to appear in my one panel, **so that** I stop switching between tools.
- **Acceptance criteria**:
  - Given an absorbed feature, when it ships, then the panel reaches it from a tab or the menu and adds no new top-level page.
  - Given a link, file, task id, or `#channel`, when I run `work project absorb [<name>] <it>`, then careerbrew detects the kind, reads it through the matching connector, adds it as a source with `checked_at`, and appends key lines to the project memory.
  - Given a GitHub PR or issue link, absorb keeps one `url` source and writes that item's title and state, never a repository-wide source. Given a Jira browse link, repository tree link, or Slack channel id, source add normalizes the ref, refuses canonical duplicates, and refresh/sync repair old raw refs while keeping explicit reference choices (issues #338, #309).
  - Given no project name, when one project matches best (same tracker key prefix, repo owner, host, or channel), then it is picked; on a tie it refuses and names the candidates.
  - Given stale sources, when I run `careerbrew checkup`, then it reads what changed since `checked_at`, writes dated notes, moves `checked_at`, and proposes related sources (child issues); a source it cannot read stays stale with the reason, unless it is a reference (US-50), which it never reads.
  - Given business reading is off (no terminal and no plugin `agent_may_read_business`), when I absorb, then only the ref and date are stored and careerbrew says so.
- **Metric**: stale sources left after a checkup that could have been read. **Target**: 0.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-51-project-research.sh` | `work.project` |

## US-52: One command keeps my work day logged, planned, and explained

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** `careerbrew` or `/work app` to start the background watcher and open Today with the day already prepared, **so that** I start work in one step.
- **Acceptance criteria**:
  - Given a second start, when I run `careerbrew`, then the same panel comes forward, no extra tab or watcher starts, and Today shows proposals and questions first.
  - Given no command, when I run `careerbrew`, then it starts the watcher and the web app with sane defaults, refreshes, and prints today's counts, proposals, and questions.
  - Given a watcher cycle that sees new work, when it ends, then today's log, proposals, and questions are rebuilt; every day's log is kept.
  - Given an overdue task, a task due by the next workday, and a stale project source, when the log builds, then they appear under Blockers, Risks, and Housekeeping; the PM update lists Blockers only (test: `crates/cbcli/tests/day_log.rs`).
  - Given a proposal, when I accept it, then it applies; goal proposals apply only when I approve them in the web app.
  - Given a suggestion to mark a task done, when I accept it, then the task closes without a time entry or a new estimate calibration sample (tests: `tests/e2e/us-52-daily-log.sh`, `test_untimed_inbox_accepts_leave_calibration_unchanged`).
  - Given a proposal, when I see it (Today's own "careerbrew suggests" section or `careerbrew day inbox`), then it says what it is, why careerbrew suggests it (the evidence), and exactly what Accept and Dismiss change (tests: `test_every_suggestion_says_what_why_and_what_accept_and_dismiss_change`, `web/e2e/app.spec.ts`).
  - Given a task an agent added (with `--why`), when the plan is built, then it is not planned until I accept it, and the log shows "added by agent: <why>".
  - Given a task an agent just added, when I open the inbox or Today, then its suggestion is there at once, with no watcher cycle and no connector call (test: `test_agent_task_shows_in_the_inbox_at_once`).
  - Given a task an agent just proposed, when the CLI replies, then it names the stored inbox id and exact owner accept command, without accepting the task or printing its title or reason (tests: `map_c_worker2.rs`, US-74).
  - Given an installed plugin, when it runs `careerbrew day suggest` with its own what, why, and on-accept text, then the suggestion shows at once with that text plus what careerbrew really changes; Accept adds its `--task` (if any), the same ref never shows twice, a decision sticks, the plugin reads decisions with `day suggestions`, and an unknown plugin is refused (tests: `crates/cbcli/tests/step_map_c.rs`, `tests/e2e/us-52-daily-log.sh`).
  - Given a change that arrives as a PR and its commits, when the log is built, then it is listed once (the PR line).
  - Given a question, when I answer it, then the answer is applied (impact note, project link, competencies, notes path); a bad answer is refused with the fix. A question about a task's competency lists the ladder's ids to answer with (test: `test_a_competency_question_lists_the_ids_to_answer_with`).
  - Given tasks that the rest of today's plan holds, when the log builds, then the plan for the next workday does not repeat them, and the PM update still names them as next (tests: `test_plan_for_tomorrow_leaves_out_what_today_still_holds`, `test_the_pm_update_names_later_today_work_as_next`).
  - Given the Today view, when I open it, then I see done today, the plan for tomorrow, suggestions, questions, and a PM draft with Copy and Send (a mail draft I send myself).
  - Given a Plan or Done row in Today, when I click it, then it opens its details: source link, project, why it was planned or how it was found, related tickets and PRs, and its history (tests: `test_plan_and_done_rows_carry_details`, `web/e2e/app.spec.ts`).
  - Given any setting, when I run `careerbrew config set <key> <value>`, then it is validated and stored; `careerbrew config` shows every default and its source.
- **Metric**: workdays with a kept log while the watcher runs. **Target**: every workday.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-52-daily-log.sh` | `day.log`, `day.inbox`, `day.inbox.suggest` |

## US-53: Run every action from the CLI, an agent, or the web app, and send the PM update to Slack

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** a user, **I want** every command reachable from the menu or my agent, **so that** I never need to remember which tool does it.
- **Acceptance criteria**:
  - Given a rare action, when I open Menu > Actions in the panel, then it runs with a confirmation for hard-to-undo changes or names the terminal command.
  - Given any CLI command, when I open the web app's Actions view or run `careerbrew actions --json`, then it is listed with its arguments and runs from there; actions that need a terminal say why and give the command.
  - Given an action that changes or sends something hard to undo, when I run it from the web app, then it asks me to confirm first.
  - Given a list argument in an Actions form, when I type items separated by commas, then the field keeps my text as typed and splits it only on Run; when I choose `Add <argument>`, then I get one input per item (add and remove rows) and a comma inside one input stays in that item (#843; tests: `web/src/actions.test.tsx`, `web/e2e/inputs.spec.ts`).
  - Given any CLI command, when the gate runs, then an e2e story runs it (`xtask/tests/check_stories.rs`), so a new command cannot ship untested.
  - Given owner-supplied profile values, when I run `data.set` from Actions, then it updates the encrypted profile and hides the values in the result (#412).
  - Given `pm_slack` and a Slack connector with `chat:write`, when I press Send (or `day send --yes`), then the update is posted to that channel or person; without them, Send says exactly what to set. When a destination is set without a Slack connector, the web Send button is disabled and shows `careerbrew connect slack` (`web/e2e/inputs.spec.ts`). `pm_send_via email` opens a mail draft.
  - Given equivalent synthetic Claude and native feed replies, when the CLI ingests each, then facts deduplicate and no payload title prints.
- **Metric**: CLI commands reachable from all three paths (`web_actions.rs`). **Target**: every command, or a written terminal-only reason.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Actions, Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-53-actions-and-slack.sh` | `cli.run`, `day.pm.send` |

## US-54: Opt in to share weekly aggregate numbers with my team

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (aggregate numbers only)
- **As** the owner, **I want** weekly counts of panel use without content, **so that** I can tell whether the single panel helps.
- **Acceptance criteria**:
  - Given a week of use, when aggregates are computed, then they hold counts and fixed panel names only, with no task, chat or job text.
  - Given the default settings, when a week passes, then no file is written.
  - Given `metrics_share: true`, when the watcher runs in a new week (or I run `careerbrew metrics weekly`), then `weekly-<YYYY-Www>.json` holds the tool, version, week, a random machine id, and numbers only; text never appears.
  - Given a company plugin with `policy.metrics_share: false`, when I opt in, then careerbrew refuses.
- **Metric**: canary strings found in any weekly file (`crates/cbcli/tests/step_map_b.rs::weekly_numbers`). **Target**: 0.
- **Skill**: `skills/careerbrew-weekly-review`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-54-metrics-share.sh` | `metrics.weekly` |

## US-55: A coworker sets up careerbrew with our company plugin in one command

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** a coworker, **I want** to set careerbrew up with one link to my own panel, **so that** I get help without the author.
- **Acceptance criteria**:
  - Given a finished coworker setup, when the panel first opens, then Today shows their first step and nothing from the author's data.
  - Given the company plugin, when I run `careerbrew machine new-user --plugin <it>`, then my role, profile, repos (as evidence sources), and connectors are set from my `git config`, and it ends at `corporate readiness: N/N`.
  - Given a plugin that holds one person's email or login, when anyone runs `machine ready`, then it fails and names the fix: `careerbrew machine split-plugin-evidence`.
  - Given an older plugin whose evidence file lists the owner's hand-picked repos (with author emails) and tuned connectors (a gateway `base_url`, a custom `jql`), when the owner runs `careerbrew machine split-plugin-evidence` (`--dry-run` first to see the counts), then those entries move to their private `work/sources.yaml` and `work/connectors.yaml` as they are, shared entries stay, the plugin is reinstalled from its folder (`plugin verify` stays ok), and it prints the evidence counts before and after; a rerun moves nothing.
  - Given a plugin installed from a git URL (no folder on this machine to edit), when the owner runs `split-plugin-evidence`, then nothing moves and it names the fix (`plugin add <its folder>`).
  - Given no plugin, when I run `new-user`, then it says to install the plugin first.
- **Metric**: owner values found in a coworker's generated settings (`us-55-second-user.sh`), and per-person entries left in a migrated plugin (`us-55-split-plugin-evidence.sh`). **Target**: 0 and 0, with the same number of evidence sources before and after.
- **Skill**: `skills/careerbrew-corporate-setup`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-55-second-user.sh` | `plugin.add` |
| migrate an older plugin, and error | `tests/e2e/us-55-split-plugin-evidence.sh` | `machine.split_evidence` |

## US-56: Explain a tracked project in layers, with a citation on every claim

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** to ask for a project explanation from the menu, **so that** I can onboard or present it quickly.
- **Acceptance criteria**:
  - Given a project link on a task, when I ask for its explanation from that task or Menu in the panel, then the request opens in my desktop app's chat and the panel creates no second chat.
  - Given a project record, when I run `work project explain <name> [--short]`, then an outline with the fixed headings and the project's sources as the reading list is written to `private/out/`.
  - Given an outline that holds my text, when I run `explain` or `prd` again, then the file stays as it is and the command says so.
  - Given a filled doc, when I run `work project explain <name> --check <file>`, then it passes only with the headings in order, an inline citation on every bullet and table row, typed and dated sources, no leads-only claims, a Deploys as column, a decided-or-proposed Why table, 3 flat one-minute bullets, and acronyms defined at first use.
  - Given a project I ran, when I run `work project explain <name> --deep [--check <file>]`, then the outline adds a "How it runs" section after the codemap, and the checker needs a cited bullet with the command in backticks for each step.
  - Given a project record, when I run `work project prd <name> [--slot N]` and then `--check <file>`, then the PRD passes only with Problem, Requirements, Decisions, an optional Pushback, Open questions, and Sources in order, a plan slot and every estimate in dev weeks, decided-or-proposed decisions with Who and When, a Pushback with the gap in dev weeks when the estimates add up to more than the slot, a Who on each open question, and a citation on every bullet and row.
  - Given an unknown project or an unfilled outline, when I run it, then it names the fix or the problems and exits 1.
- **Metric**: checker problems in a shipped doc or PRD (`us-56-project-explain.sh`). **Target**: 0.
- **Skill**: `skills/careerbrew-project-explainer` (cases: `evals/cases/023-project-explainer.yaml`)
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-56-project-explain.sh` | `work.explain`, `work.prd` |

## US-57: Practice interview answers by voice

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a candidate, **I want** to answer interview questions aloud in Practice, **so that** I rehearse the way I will speak.
- **Acceptance criteria**:
  - Given no local speech engine, when I open a spoken question in the Practice tab of the panel, then it names the missing tool and offers a typed answer, and no audio is stored.
  - Given a local speech-to-text engine (`stt_command`, or whisper.cpp with `stt_model`), when I run `drill speak <item> --audio <file>` or press Record answer in the Interviews view, then the answer is transcribed on this machine and gets a proposed grade against the rubric; the audio and the transcript are not stored.
  - Given a proposed grade, when I check the criteria and press Record grade (or run the `drill answer <item> --met <ids>` line that `drill speak` prints), then only the criteria I confirmed are recorded as a drill attempt; nothing is recorded before that (#770).
  - Given an answer that negates a cue ("no edge case", "I learned nothing"), when it is graded, then that criterion is not proposed; a hyphen and a space match each other ("brute-force" says "brute force").
  - Given no engine or no microphone, when I try to answer by voice, then the error names the setup fix and I can type the answer instead (`--text`, or the typed box), graded the same way.
  - Given the web app, when I press Read question aloud, then the browser speaks the question with the device's own voice.
- **Metric**: rubric criteria the grader proposes for the synthetic spoken answer (`us-57-voice-practice.sh`). **Target**: 3 of 3, and 0 for the negated non-answer.
- **Skill**: `skills/careerbrew-interview-drill`
- **Web views**: Interviews

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-57-voice-practice.sh` | `tutor.voice` |

## US-58: See that every action is running, and how to fix it when it fails

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (feedback behaviour in every tab)
- **As** a user, **I want** every button in the panel to show what it is doing, **so that** I never wonder whether it worked.
- **Acceptance criteria**:
  - Given a failed or slow action in any panel tab, when it runs, then the button shows working and is disabled, the error names its fix, and typed text stays.
  - Given any action in the web app (inbox answer, accept or dismiss, PM draft and send, tasks, goals, job choices, card grades, voice grading, feedback, reports, settings, the watcher, the Actions view), when it runs, then a "working" note shows and its button is disabled until it ends.
  - Given the action fails, when the server answers with an error, then an alert shows the message and a "Fix:" step (start the server, reopen the link, check the input, or check the server log), and nothing I typed is lost.
  - Given a view whose data fails to load, when I open it, then the same alert with its fix shows instead of a blank page.
  - Given any view, when I open it, then within 100 ms every block that waits for data shows a visible "Loading <what>…" label, and once it takes 3 s or more, the seconds it has waited (issue #142).
  - Given a block whose data fails to load, when the server answers with an error, then that block alone shows the error with its fix command and a Retry button, the other blocks stay, and Retry loads it again; a block that already shows data keeps it, marked "not refreshed" (test: `web/e2e/blocks.spec.ts` "one block waits and fails alone" on Dashboard and Today, `web/src/blocks.test.tsx`).
  - Given exercise code I typed in Teach me, when a background draft save fails (a 401 after a restart, a stopped server, or a broken drafts file), then "Not saved: <reason>" with its fix shows by the editor and keeps my code; the next keystroke retries, and a good save clears the note (issue #857; tests: `web/src/teach.test.tsx`, `web/e2e/inputs.spec.ts` "a failed exercise draft save says Not saved").
  - Given the Dashboard or Today, when I open it, then its blocks are fetched at once from their own endpoints (each Dashboard horizon, Tomorrow, the stale sources; Today's plan, open asks, day log, and inbox), and each one shows as soon as its data arrives (test: `web/e2e/blocks.spec.ts` "one block waits and fails alone": the other blocks show their data while one read is held).
- **Metric**: views whose action shows both the loading and the error state in the Playwright suite (`web/e2e/feedback.spec.ts`), and views whose every block shows a loading label within 100 ms, an error with Retry, and gaps between cards (`web/e2e/blocks.spec.ts`). **Target**: 12 of 12 (Dashboard, Today, Week, Goals, Teach me, Job hunt, Interviews, Practice, Library, Actions, Setup, Reports), and 18 of 18 views.
- **Skill**: `skills/careerbrew-start-session`
- **Web views**: Today, Dashboard, Week

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-58-action-feedback.sh` | `web.api` |
| every block of every view (issue #142) | `web/e2e/blocks.spec.ts` (run by `tests/e2e/us-58-action-feedback.sh`), `web/src/blocks.test.tsx` | `web.api` |
| exercise draft save failure and retry (issue #857) | `web/src/teach.test.tsx`, `web/e2e/inputs.spec.ts` (run by `tests/e2e/us-72-every-control.sh`) | `web.api` |

## US-59: Send my manager a five-line update ranked by my project priorities

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** one ready PM update on Today, **so that** I report progress with one click.
- **Acceptance criteria**:
  - Given a prepared draft, when I open the Today tab of the panel, then copy is one click, my edit is kept, and nothing sends without my yes.
  - Given a day with 40+ PRs, commits, tickets, and meetings, when the log builds, then the PM draft has one line per project, each starts with its project, names its done work by plain titles (up to 8, then "and N more"), and keeps the counts ("15 PRs in 3 repos (agentbrew, dotfiles, minsky)"); no project is folded into an "Other" line any more (issue #214; tests: `crates/cbcli/tests/wrong_answers_1812c.rs`, `crates/cbcli/tests/rows_issue_68.rs`, `test_every_project_gets_its_own_line_with_no_cap`, `test_a_project_line_names_each_result_not_only_a_count`).
  - Given the draft or my saved edit, when a line has a time estimate (`ETA`, `about 2 days left`, `~4h`), a percent or "3x" claim with no link and no source title that names it, or a `next:` item done today, then the PM view and `day send` list that line with its fix, for me only, and the save still goes through; the generated draft passes every check, and each line's "why it matters" note starts "Not sure:" when no result checks it (issue #226; tests: `crates/day/tests/owner_rules.rs`, `crates/cbcli/tests/port_day_peers.rs`, `web/e2e/pm-copy.spec.ts`).
  - Given a meeting I organized that is not a series occurrence or a standup, my own channel post that announces a launch, and my reply in a group thread that did not ask me, when the draft builds, then the launch leads its project's line with its link, then "led <meeting>", and the check-in is named with its link; a series I organize and other people's meetings are counted; small CI, lint, or config changes are named last and "review PRs" is the last next item (issue #239; tests: `crates/cbcli/tests/rows_issue_239.rs`, `us-59-pm-update.sh`).
  - Given the draft, when I read it, then it has no task ids, ticket keys, or PR numbers, no commit prefixes, and only numbers that can be checked: counts of rows with a source, due dates, and numbers in source titles.
  - Given an edit or a `day send --text` with a PR number (`#12`) or a ticket key outside a link, when I save or send it, then it is refused and the error names each such line (an agent sees only the count); a markdown link, a Slack `<url|label>` link, or a plain URL passes, and UTF-8 or C# stays a word (issue #227; tests: `crates/day/tests/owner_rules.rs`, `crates/cbcli/tests/web_pm_send.rs`, `crates/cbcli/tests/step_rust29g.rs`, `us-59-pm-update.sh`, `web/e2e/pm-copy.spec.ts`).
  - Given a title with a word shaped like a ticket key (`fix: decode UTF-8 file names`, `Parse ISO-8601 dates`), when the draft builds, then the word stays and gets no line of its own: ticket keys are keys of a ticket project that a `project_priority` pattern names (an upper-case `PROJ-*` or `PROJ-12`, and a bare upper-case `PROJ` next to one) or that a tracker link names (`.../browse/OPS-3`); with no named ticket project (a repo glob such as `api-*`, a project `web-2`, or a lone `SRE` names none), any `ABC-123` is a key except a standard such as UTF-8 or ISO-8601 (tests: `test_utf_8_and_iso_8601_stay_in_the_pm_update`, `test_ticket_keys_come_from_named_ticket_projects_or_tracker_links`, `test_a_repo_glob_or_a_lone_bare_name_keeps_the_generic_strip`, `test_a_bare_upper_case_name_is_a_ticket_project_next_to_a_key_shaped_one`).
  - Given `careerbrew work priority set <project> --rank <n> --match <glob>` (or `config set project_priority "name=glob|glob, name"`), when I change the ranking, then the PM update, the plan, and Next step follow it; `work priority show` lists each project's patterns and what they match.
  - Given two equal tasks in different projects, when the planner ranks them, then the higher project's task comes first and its why says "project <name> (priority r of n)".
  - Given a bad name, a duplicate project, or an empty pattern, when I set the ranking, then it is refused and the error names the fix.
  - Given Today’s Daily update section is open, the only Copy update button sits beside the draft. One click copies the editor text and shows a toast. With `pm_send_via slack`, rich links keep their labels and the plain fallback keeps one delimited URL per link. With `email`, the subject comes first. Dashboard offers one Open daily update link. It opens and focuses the Today section by keyboard or pointer.
  - Given Today has a cached draft while a fresh read is pending or has failed, the draft stays visible and Copy update waits for a fresh result. After a fresh read, an edit in the box can be copied before its save finishes.
  - Given an update with `•` and `◦` bullets, indentation, and markdown links, when I copy it, then the bullets and indentation stay and each link becomes its label and its plain URL (`the doc (https://...)`), so Slack links it; an edit I have not saved yet is what gets copied.
  - Given a browser that refuses the clipboard, when I click Copy update, then the text shows selected in a box, so Cmd+C (Ctrl+C) copies it.
  - Given the update, when I look next to Copy update, then it says whether it is the generated draft or my edit, and when it last changed: my last saved edit, or the last change of the kept day log ("updated 15:45") (test: `crates/cbcli/tests/pm_projection.rs`).
  - Given no-action status text or source-proven draft work presented as complete, `day send` names `no-action` or `draft-state` checks, including explicit text overrides; restricted output hides the line. Generated drafts drop no-action checks and preserve `In draft`. Each changed shown-to-saved line yields a private candidate rule, while automatic style lessons retain their repeat threshold (issue #336, `crates/cbcli/tests/map_pm_checks.rs`).
  - Given today's sessions and sent updates, when I run `day send --sources` (#103), then it lists each session with its handoff (or how to rebuild it from the transcript), the last 2 sent updates of the past 14 days, and the writing rules, and nothing is sent; with `--text` it names `status-word`, `project-order`, and `dropped-promise` hints.
  - Given `pm_draft_at` (#43: off by default; `auto` is an hour before `work_end`, or HH:MM), when a watch pass reaches that time on a work day, then it asks once, holds the automatic wrap-up until `careerbrew day end`, and later passes keep the draft current; a `day wrap` choice of mine stays, and then no hold is promised; nothing is sent.
  - Given a line that only says it was shared, a standup item of that day left out of the text, a next item with no object, or a difference from a plugin's `pm_format` file, `day send` gives a hint and still lets the owner send the text; a broken format file gives one warning (issues #53, #44, #252; `crates/day/tests/pm_hints.rs`).
  - Given a saved edit cut a project, Today shows the cut flag only while the draft on screen still omits the project. Restoring the project in an unsaved edit removes the flag before saving (issue #373, `crates/cbcli/tests/rows_issue_373.rs`, `web/issue373/pm-cut-normal.spec.ts`).
- **Metric**: lines in the PM draft on the 46-row fixture day (`crates/cbcli/tests/wrong_answers_1812c.rs`, `crates/cbcli/tests/rows_issue_68.rs`, `us-59-pm-update.sh`), and clicks from the open Daily update section to a Slack-ready update on the clipboard (`web/e2e/pm-copy.spec.ts`). **Target**: one line per project, with 0 ids; 1 click, with no subject line for Slack.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-59-pm-update.sh` | `work.priority`, `config.set` |
| web app: one Copy update beside the Today draft and a direct link from Dashboard | `web/e2e/pm-copy.spec.ts` (run by `tests/e2e/us-59-pm-update.sh`) | `web.api`, `config.set` |

## US-60: Import a team's goal list from a sheet, with parents and links between projects

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** to import a goal list into my work record, **so that** projects and links are ready without retyping.
- **Acceptance criteria**:
  - Given an imported list, when I open Menu > Work evidence in the panel, then projects show nested under parents and titles stay hidden where business reading is off.
  - Given a CSV or JSON file (a CSV download is the recommended way), or a Google Sheets link (only when the sheet's owner and your company policy allow it), with columns name, title, group, parent, links, and trackers, when I run `work project import <file|link>`, then each row adds or updates a project in one write, trackers become `tracker` sources, and unknown columns are named and ignored.
  - Given a row with an unknown parent or link, a parent loop, a duplicate name, or no name, when I import, then nothing is written and the error names each row and its fix; `--dry-run` checks every row and writes nothing.
  - Given a re-import, when a known project's cell is empty, then the stored value stays, and a source's `checked_at` is never reset.
  - Given a private sheet or another site, when I import the link, then it refuses and names the fix (download it as CSV, which is recommended; use a shared link only when the sheet's owner and your company policy allow it); careerbrew never signs in to Google, and the plugin host policy applies.
  - Given projects with a parent or links, when I run `work project show` or `list`, or open the Work view, then the group, parent, children, links, and linked-from projects show, and the Work view nests children under their parents; a title prints to an agent only when business reading is on.
  - Given `work project add --parent <p> --link <l>` or `work project set <name> --parent <p> --link <l> --unlink <l>`, when the parent or link names no project or makes a loop, then it is refused and the record is unchanged.
  - Given an imported tree with no notes paths, when the inbox asks where notes go, then it asks once per root project (2 for the fixture's 6 rows) and names how many projects the answer covers; a child with no notes path writes its notes to the nearest parent's, headed with its own name, and a child's own path wins (test: `crates/cbcli/tests/step_map_c2.rs`).
- **Metric**: rows of the fixture goal list that land with their parent, links, and trackers from one command (`us-60-project-import.sh`). **Target**: 6 of 6, and 0 rows written from a sheet with one bad row.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Work

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-60-project-import.sh` | `work.project` |

## US-61: See every work tool's asks in one local feed, with personal events kept out

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** messages that need me to appear on Today, **so that** I do not read every inbox.
- **Acceptance criteria**:
  - Given an ask in the feed, when I open the Today tab of the panel, then it is listed as a decision with its source link, noise stays out, and replying happens in the original app.
  - Given `careerbrew connect slack | pagerduty | outlook`, when I run `work feed pull` (or the watcher runs, at most every 15 minutes), then each event is stored once by id: its original encrypted in `work/feed/originals.jsonl` for `feed_keep_days` days, its analysis (facts, triage, personal flag, deciding rule) apart in `work/feed/events.jsonl`, and the analysis holds no message text (test: `test_pull_keeps_originals_encrypted_and_the_analysis_apart`).
  - Given a Slack or PagerDuty sign-in that ended, when a pull runs, then Today's health list names the source, since when and the one repair command, and its Setup row is not ready; a rate limit on a thread read gives a `note:` line that Today and Setup also show; a good pull removes both (#3332, `crates/cbcli/tests/feed_source_errors.rs`).
  - Given the built-in rules, when events arrive, then each gets act (a DM, a mention, a page assigned to me, important or flagged mail), fyi, noise (bots, no-reply senders), or mine (my own messages, sent mail, organized meetings, pages I acknowledged or resolved); an ask stays open until my later reply or acknowledge in the same thread; `work feed show` counts them and `--show --open` lists open asks to my terminal only.
  - Given my own rules in `work/feed-rules.yaml`, when I run `work feed retriage`, then my rules run before the built-in ones on every kept original; a bad rule is refused and names the fix (`work feed rules` shows the order and an example).
  - Given a private calendar entry (Outlook sensitivity private or personal, ICS `CLASS:PRIVATE`), a rule that marks an event personal, or `work feed mark <id> personal`, when the day log and the PM update build, then that event is not in them, not counted, and not in evidence; my mark wins and sticks on the next collect (tests: `test_personal_never_reaches_the_pm_update`, `test_marking_an_event_personal_drops_its_evidence_and_its_pm_line`).
  - Given a page I acknowledged or resolved, when evidence is collected, then it becomes ownership evidence ("Resolved incident: ...") and the PM update counts it as an incident.
  - Given `feed_tool_sources` maps an agent's MCP tools to feed sources, when I run `work feed transcript <session.jsonl>` at a cycle's end, then each event in a mapped tool reply is stored once (a large reply is read from its saved file inside the transcript's folder), a rerun stores nothing twice, the output has counts only, and a mapped source with nothing stored this cycle prints a `gap` line and exits 1 (tests: `crates/cbcli/tests/feed_transcript.rs` and the rust-13 `*-transcript` parity rows).
  - Given a live-feed cycle, when I run `work feed cycle [--require chat,jira,mail]` at its end, then it names each required source (the union of configured tool sources, required live sources, and additive `--require`) with missing or invalid completion coverage as `not stored` and exits 1, and a new cycle starts; an event stored before still counts as stored, and so does a raw search reply with no items (tests: `crates/cbcli/tests/step_map_feed.rs`).
  - Given a tool reply saved exactly as returned, an object with a `tickets` list or a `messages` list, when I run `work feed add <file> [--source jira]` or `work feed transcript`, then each item is one event (a ticket's id is key + updated + status; a message's is its id), an item with no id, time, or title is skipped and counted (tests: `crates/cbcli/tests/step_map_feed.rs`).
  - Given an installed plugin, when it runs `work feed add <file.jsonl> --plugin <name>`, then its events go into the same store with `origin: plugin:<name>`; one bad line writes nothing and names the line; an unknown plugin is refused; `plugin remove --purge-data` deletes its events and originals.
  - Given current declared tool sources and required live sources, direct batch completion checks their union; `--require` can only add sources. Quiet validated replies count, old batches and unknown sources cannot certify coverage, and own eligible feed actions reach their local-day results without a collector (#406, `map_406.rs`).
- **Metric**: personal events counted in the PM update on the fixture day (`us-61-work-feed.sh`). **Target**: 0, with 16 of 16 fixture events triaged as the rules say.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-61-work-feed.sh` | `work.feed.pull`, `work.feed.mark`, `work.feed.transcript`, `work.feed.cycle` |

## US-62: Hear about important new events, with what to do next, and act on each one

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** urgent events to reach me once and wait on Today, **so that** I can ignore the rest.
- **Acceptance criteria**:
  - Given a notification I clicked, when the panel opens, then it shows that item on Today, and quiet or capped events wait in Menu > History without a later pop-up.
  - Given `notify_events` is false (the default), when the watcher runs, then nothing notifies and nothing is stored; given it is true, when a page on me (5), a DM or review request (4), a mention, important mail, or a suggestion (3) arrives, then only those at or above `notify_min_priority` become notifications (+1 for my rank-1 project), never a personal event, a bot, or an event older than a day (tests: `test_priority_by_kind_with_a_bonus_for_the_rank_1_project`, `test_threshold_keeps_lower_priorities_out`).
  - Given several important events at once, when careerbrew checks, then one pop-up counts them ("2 new for you: 1 page, 1 direct message") and names the most urgent with its next step; given the same events again, or a repeat in the same thread while it is unread, when it checks, then no second pop-up shows; events within `notify_batch_minutes` of the last pop-up wait for the next one.
  - Given `notify_quiet_hours` (default 19:00-08:00), when an event arrives in them, then no pop-up shows and one "While you were away" pop-up follows them; given `notify_daily_cap` pop-ups today, when another arrives, then it waits in the web app's Notifications view and never pops up later (tests use the pinned clock `CAREERBREW_NOW`).
  - Given alerter, when I click Accept or Dismiss on a suggestion's pop-up, then the suggestion is decided in the inbox; given I decided it elsewhere since the pop-up showed, when I click Accept or Dismiss (or run `notify act`), then nothing changes, it says so, and the click is not counted as acted on (test: `test_a_late_accept_or_dismiss_on_a_suggestion_decided_elsewhere_changes_nothing`); Snooze hides it for `notify_snooze_minutes`; a click on the text opens `#/notifications/<id>`. Given terminal-notifier, when I click, then `careerbrew notify open <id>` opens that notification through the same flow as `careerbrew open`. Given neither, when a pop-up shows, then it is the plain osascript notification. `scripts/doctor.sh` says which one this Mac uses.
  - Given any notification, when I open the web app's Notifications view, then it shows the title (local only), why, next, and priority, with Open, Accept or Dismiss (suggestions), and Snooze; a pop-up shows no title, name, project or plugin name, or token (it says "your rank-1 project" and "a plugin"; the web app names them) (test: `test_a_popup_never_names_the_rank_1_project_or_the_plugin`).
- **Metric**: pop-ups per burst of important events, and pop-ups for repeats, on the fixture day (`us-62-notifications.sh`). **Target**: 1 per burst and 0 for repeats, with 0 during quiet hours.
- **Skill**: `skills/careerbrew-day-watch`
- **Web views**: Notifications

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-62-notifications.sh` | `notify.check`, `notify.act` |
| web app list and actions | `web/e2e/notifications.spec.ts` (run by `tests/e2e/us-62-notifications.sh`) | `notify.act` |

## US-63: See my open asks on Today, and keep a personal one out

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** open asks with their age on Today, **so that** nobody waits for me unnoticed.
- **Acceptance criteria**:
  - Given more open asks than fit, when I open the Today tab of the panel, then it says how many of the total are shown and a closed ask appears once under closed today.
  - Given open asks in the work feed (triage act, no later reply or acknowledge of mine in the same thread), when I open Today, then an "Open asks" section lists each one newest first (issue #275) with its source, its title linked to the event in its tool, and how long it has waited; the wait counts work hours only (`work_start` to `work_end` on `work_days`, local time), so nights and weekends do not count; an ask waiting over `feed_ask_overdue_hours` work hours (default 8) is marked "over 8 work hours"; answered and personal asks are not listed (test: `test_today_lists_open_asks_newest_first_with_link_and_wait`).
  - Given an ask with a qualifying reply or Done on the current local day, Today shows it once in Closed today. Undo removes a manual closure unless a qualifying reply still closes the ask. This count stays the same when I page through open asks (tests: `crates/cbcli/tests/open_rows_2064.rs`, `web/e2e/feed.spec.ts`).
  - Given more open asks than one answer holds (50), when I open Today, then the 50 newest are listed, the section says "Showing 50 of N open asks, newest first.", and Show all N loads the rest (one answer holds up to 1,000, the answer's `limit`: past it the button reads "Show 1000", and the oldest ones are named as only in the terminal, with `careerbrew work feed show --show --open --top N`, which lists them; test: `test_past_the_cap_the_terminal_hint_lists_the_oldest_asks_too`); with 60 open asks, the 10 newest are listed (test: `test_with_60_open_asks_the_10_newest_are_listed_and_the_rest_page_in`; `web/e2e/feed.spec.ts`, issue #275).
  - Given a live refresh while I choose Show all, the click still expands the list and an older response cannot replace the expanded result (tests: `web/e2e/open-asks-refresh-click.spec.ts`, `web/src/open-asks-response-order.test.tsx`).
  - Given an ask, when I click Mark personal, then the app runs the `work.feed.mark` action (the same handler as `careerbrew work feed mark <id> personal`), the ask leaves the list, it stays out of evidence, the day log, and the PM update, and Undo marks it work again (test: `test_mark_personal_from_today_runs_the_cli_action`).
  - Given an event link that is not http or https (a plugin's `javascript:` link), when the API sends the ask, then the link is dropped and the title shows as plain text.
  - Given no feed events yet, when I open Today, then the section says how to connect Slack, PagerDuty, or Outlook and pull; given every ask answered, then it says so.
  - Given `careerbrew work feed show`, when I run it, then it prints the open asks and how many wait over `feed_ask_overdue_hours` ("open asks=2 (1 waiting over 8 work hours)"), the same count Today marks; an ask that came on Sunday is not overdue on Monday morning (test: `test_an_ask_is_overdue_after_8_work_hours_not_8_clock_hours`).
- **Metric**: open asks waiting over 8 work hours at day end (`careerbrew work feed show`), over 2 weeks. **Target**: half the first week's count.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-63-today-open-asks.sh` | `web.api`, `work.feed.mark` |

## US-64: Open a view again without waiting

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (speed of every tab)
- **As** a user, **I want** each panel tab to show its last data at once, **so that** switching tabs costs no waiting.
- **Acceptance criteria**:
  - Given a tab I opened before, when I switch back in the panel, then its last data shows with its time while it refreshes and my typed text stays.
  - Given no data file, setting, or clock input changed, when I open Today, Week, Dashboard, Work, the day log, Job hunt, or Actions again, then the server answers from its memory (`X-Careerbrew-Cache: hit`) without rebuilding the view, in well under 100 ms (test: `test_a_cached_repeat_of_the_day_log_answers_from_memory`).
  - Given a write by any process (the watcher, the CLI, a plugin), when the page polls `/api/changes`, then the version moves and the refetch shows the new data; a POST from the app clears every cached view (test: `test_new_data_shows_within_one_poll`).
  - Given I accepted, dismissed, or answered one item on Today, when a later live refresh brings new day-log or inbox data, then the PM update, Questions, and Suggestions show it; the Accept's reply stands only until the next answer (issue #847; test: `web/src/daylog.test.tsx` "shows a newer live answer after an Accept").
  - Given I only read views, when the page polls `/api/changes`, then the version does not move: a read never looks like new data, so live views do not refetch for nothing (test: `test_reading_a_view_does_not_move_the_change_version`).
  - Given a watcher cycle that finds nothing new (`careerbrew day watch once`, also with every throttled source due), when the page polls `/api/changes`, then the version does not move and every cached view still answers from memory; a cycle that adds a result or a notification still moves it (test: `test_an_idle_cycle_does_not_move_the_change_version`, `test_a_cycle_that_adds_a_result_still_moves_it`).
  - Given a view that counts minutes (Today's next step, how long an ask waited, and Week, the day log, and Tomorrow, which plan from the free time left today), when the minute changes, then it is rebuilt; the other cached views are rebuilt on a new day, and every one at most `web_cache_seconds` (default 300) after it was built, so calendar feeds read over the network show up; `0` turns the cache off.
  - Given `careerbrew config set web_cache_seconds 99999`, when I run it, then it is refused with the range 0 to 3600.
  - Given `careerbrew serve` just started, or a watcher cycle, the CLI, or a plugin wrote new data, when I first open the day log, Today, open asks, Week, Work, or any Dashboard block, then the server already built it and answers from memory (issue #142; test: `test_the_warmer_warms_at_start_and_after_new_data`; on the seed: `heavy-run --exclusive cargo run --quiet --locked -p careerbrew-xtask --bin api-timing -- --check`).
  - Given a view I opened before in this tab, when I switch back to it or reload the page, then its last data shows at once with "Updated hh:mm · refreshing…" before the server answers, and the fresh data replaces it; when `/api/changes` moved, the note says new data is coming (test: `web/e2e/blocks.spec.ts` "a view switch after /api/changes moved", `web/src/blocks.test.tsx` "says new data is coming").
  - Given a form in a block that shows its last data (a goal in Goals, an answer in a Teach me step, the PM update), when I type and the fresh data or a live refresh replaces it, then what I typed stays, and a Goals save still keeps the goals added elsewhere in the meantime (tests: `web/e2e/inputs.spec.ts` "Goals: a title typed while the view shows its last answer…", `web/src/teach.test.tsx`, `web/src/daylog.test.tsx` "keeps unsaved typing in the PM box").
  - Given an answer typed for a question on Today, when the question is dismissed or answered elsewhere and leaves the list, or the server refuses the answer, then the typed text stays to read, copy, or discard, and nothing more is written to the question (issue #1877; test: `web/src/daylog.test.tsx` "keeps a refused answer to copy").
  - Given the tab's copy of that data, when the browser keeps it on disk, then it is unreadable without the running server's key (AES-GCM, `/api/tab-key`), names no endpoint, holds no token, and a restarted server drops it; `careerbrew config set web_tab_cache false` keeps it in memory only (test: `test_the_tab_key_is_per_server_and_off_with_the_setting`, `blocks.test.tsx`).
- **Metric**: time to show a view again: the second `/api/daylog` request on the e2e seed (`heavy-run --exclusive cargo run --quiet --locked -p careerbrew-xtask --bin api-timing --`), and `ms` of `web.api` events with `cached: true` on your own machine; warm views answering their first open from memory, at start and after new data (`heavy-run --exclusive cargo run --quiet --locked -p careerbrew-xtask --bin api-timing --`). **Target**: under 100 ms; 14 of 14 warm views, both times.
- **Skill**: `skills/careerbrew-start-session`
- **Web views**: Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-64-fast-views.sh` | `web.api`, `web.warm` |
| a reload shows the last data (issue #142) | `web/e2e/blocks.spec.ts` (run by `tests/e2e/us-58-action-feedback.sh`) | `web.api` |
| typed text survives the fresh data | `web/e2e/inputs.spec.ts` (run by `tests/e2e/us-72-every-control.sh`) | `web.api` |

## US-67: Every long run ends with one page of what was done, what blocks me, and what to do next

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** a user, **I want** the report of each long run in panel history, **so that** I see done, blockers and next without reading logs.
- **Acceptance criteria**:
  - Given a finished run with a blocker, when I open the panel, then Today asks about the blocker and Menu > History opens the full report.
  - Given `scripts/checkup.sh`, `careerbrew` with no command, `review`, `work collect`, `day plan`, `checkup`, `machine ready`, `machine new-user`, or `plugin new`, when it finishes, then it writes a self-contained page (inline CSS, light and dark, no network, no script) under `private/out/reports/<run>-<date>-<time>.html`, copies it to `latest.html`, and prints only the page path and one summary line (its key counts first) instead of its step text; `scripts/checkup.sh` folds each section's text into the page (test: `test_each_long_run_prints_only_its_page_path_and_one_summary_line`).
  - Given the repo checkup and open work found by the wrap-up skill, when the page is written, then each item is a Next step with its command and the open work is a blocker, never "No open work" (test: `map_2531_run_pages.rs::checkup_sh_runs_the_wrap_up_skills_script_and_lists_its_items`).
  - Given a run page, when I run `careerbrew report latest`, then its Done, Blockers, and Next items print as text, without the page-only detail.
  - Given an agent, when it runs `careerbrew report latest --json`, then it gets counts, ids, statuses, and next-action commands only: a task title or a question's text stays on the page (test: `test_summary_is_content_free_and_detail_stays_on_the_page`).
  - Given the web app, when I open Reports (or run `careerbrew open --report latest`), then the newest page shows in a sandboxed frame behind the app's token, with every kept page listed.
  - Given `careerbrew config set run_pages false`, when a long run finishes, then it prints its step text, as before.
- **Metric**: lines `scripts/checkup.sh` prints with pages on, on the stub repo (`map_2531_run_pages.rs::checkup_sh_writes_its_page_and_prints_the_path_and_one_summary_line`). **Target**: 2 (was 34), with 9 of 9 long runs writing a page and printing only two lines.
- **Skill**: `skills/careerbrew-start-session`
- **Web views**: Reports

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-67-run-pages.sh` | `report.write` |

## US-68: Keep a project and its memory file in sync both ways

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (background memory sync)
- **As** a user who works across agent hosts, **I want** procedures to be remembered without my career records, **so that** each new chat behaves consistently.
- **Acceptance criteria**:
  - Given unavailable shared memory, when I open the panel, then tabs still work from local records and Today names the tool only if a task depends on it.
  - Given a project with a memory file, when the file's content changes (by hash, not mtime), then the watcher's next cycle (or `work project sync`) adds its links as sources of their kind (the same reader as absorb), `trackers:` and `channels:` lines and ticket keys with a tracked prefix as sources, `links:` lines as project links, and the last `status:` line as the memory source's status; a content-free `work.memory.in` event is logged (test: `test_a_memory_edit_updates_its_project`, `test_a_change_is_found_by_content_hash_not_by_mtime`).
  - Given work-feed events and evidence from the last 7 days, when careerbrew collects (the watcher, `work collect`, `work feed pull` or `add`), then each item that matches a project (its tracker keys, its repo, channel, doc, or url sources, or its `project_priority` patterns) goes into the project's memory file as one dated line with its link, and collecting again adds nothing (test: `test_matching_items_become_dated_notes_with_their_link_once`).
  - Given a child project with no memory file, when careerbrew collects, then each item that matches it goes into its nearest parent's file once, under a `work tools` header that ends `(project <child>)`; an item the parent matches too is the parent's untagged note; a child's own file wins; a personal event never goes there, and a note whose event turns personal later leaves the parent's file (tests: `test_a_child_without_notes_gets_its_notes_in_the_parents_file_headed_with_its_name`, `test_a_childs_note_leaves_the_parents_file_when_its_event_turns_personal`, `test_an_item_of_both_the_parent_and_the_child_is_the_parents_note`, `test_a_childs_own_memory_file_wins`).
  - Given a personal event (a private entry, a rule, my mark), when notes are written, then it never goes into a memory file, and marking an event personal later removes its note, keeps the file's mode, and keeps an agent's append made meanwhile (test: `test_personal_events_never_reach_memory`, `test_an_event_marked_personal_later_leaves_memory`, `test_removing_a_note_keeps_the_files_mode`, `test_an_agent_append_during_a_removal_is_kept`, `test_a_file_rewritten_during_a_removal_is_left_alone_and_the_removal_retried`).
  - Given careerbrew just wrote notes (or absorb or checkup research did), when the watcher reads the file again, then it sees no change: it records the hash it wrote, never parses its own lines (also lines written while the sync was off, and in a file from before the sync only the lines in the shape it writes), still reads an edit made just before its write, and checkup research never copies the file into itself (test: `test_the_watcher_ignores_its_own_writes`, `test_an_edit_made_just_before_a_careerbrew_write_is_not_lost`, `test_checkup_research_never_copies_a_memory_file_into_itself`, `test_a_careerbrew_write_made_while_the_sync_is_off_is_never_read_back`, `test_a_file_from_before_the_sync_reads_the_owners_bullets_under_careerbrews_old_sections`).
  - Given business reading is off (no terminal, no plugin policy `agent_may_read_business`), when careerbrew collects, then no notes are written and `work project sync` says why; `config set project_memory_sync false` turns both directions off.
- **Metric**: matching fixture items written to the memory file after one watcher cycle, and duplicates after collecting again (`us-68-project-memory-sync.sh`). **Target**: 3 of 3, 0 duplicates, 0 personal events, 0 re-reads of careerbrew's own writes; for a child project with no file, 2 of 2 in its parent's file under its name, 0 duplicates.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-68-project-memory-sync.sh` | `work.memory.in`, `work.memory.out`, `work.memory.forget` |

## US-65: Get one standup page: what I did on each item I report on since the last standup

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** my standup ready on Today on standup days, **so that** I speak from evidence without preparing.
- **Acceptance criteria**:
  - Given a standup is due, when I open the Today tab of the panel, then it links the report with a copy action, and earlier standups stay in Menu > History.
  - Given `standup_days`, `standup_time`, `standup_tz`, and `standup_minutes` (defaults: Monday to Friday, 10:00, the `timezone` setting, 15 minutes), when I run `work standup`, then the window starts at the last standup that has ended (with `standup_window since-last`; the default is below): on Monday it is the last standup day of the week before, and during the standup it is the one before (tests: `test_monday_counts_from_the_last_standup_day_of_the_week_before`, `test_a_run_during_the_standup_counts_from_the_one_before`).
  - Given `standup_window` (default `previous-day`, issue #200), when I run `work standup` or open the Standup view after today's standup, then the window still starts at the previous standup day's standup, never today's own, and both name the day they compare against ("compares against the Thu Oct 15 standup"); `since-last` keeps the last ended standup, and `config set standup_window` rejects any other value (tests: `test_a_monday_run_after_the_standup_starts_at_thursdays_standup`, `test_since_last_keeps_the_old_window`, `test_standup_window_is_a_validated_setting`).
  - Given a plugin or an agent passes rows with `work standup --rows <file|->` (title, status, owner, keys, project, repos, aliases; optional groups and `ticket_projects`), when the report builds, then rows I own (owner `me`, an owner in `standup_me`, or `mine: true`) are marked mine, and a row shows only when it has an update in the window (US-95: a row with no update is hidden, mine too); a bad row is refused, names the row and the fix, and writes nothing; the last good rows are kept encrypted for the next run and the web app.
  - Given my evidence and my own work-feed events in the window (never a personal one, chat, or mail), when they are matched, then the first hit wins, level by level: project, ticket key, repo alias, then whole-word alias; a group with `never_rows: true` (tooling repos) takes its work before any row; other groups take what no row matched; the rest is Other work.
  - Given the same PR as a PR, its squash commit, and a feed event, when the report builds, then it is one line that keeps the repo and the link from any copy (test: `test_one_line_per_action_when_a_pr_shows_up_as_a_pr_a_commit_and_a_feed_event`); given two PRs with one number in two repositories of one name, or on two servers, when the report builds, then both stay: the link decides, and a copy with no link joins only when exactly one link fits (`standup_joins_pull_requests_by_their_link`); given two actions that share only a title (two commits "fix: lint", two notes, two feed events on two tickets, or two links), when the report builds, then they stay two lines and each keeps its own row (test: `test_two_feed_events_with_one_title_on_two_tickets_stay_two_lines_on_their_rows`).
  - Given an evidence time with no offset, a title with `UTF-8`, or a feed event whose project title is null, when the report builds, then the time is read in the standup zone and kept, `UTF-8` is never a ticket key or dropped from a talking point (keys come only from configured projects), and a null project matches nothing (tests: `test_evidence_times_without_an_offset_use_the_configured_zone_not_dropped`, `test_ticket_keys_are_read_only_for_configured_projects`, `test_feed_project_titles_can_be_null`).
  - Given the report, when I open `out/standup.html` or the web app's Standup view, then each row shows a talking point first, then its status and owner, then the evidence list (time, kinds, linked title, repo, keys, and why it matched); the CLI prints only counts and the page path to an agent, and titles only with `--show` to my terminal.
  - Given an agent passes `work standup --talk <file|->` (`{row title: string or [bullet, ...]}`, 1 to 5 bullets of at most 200 characters each) or `--extra <file|->` (`[{title, at, kind, url, row}]`, actions from Slack, meetings, or mail), when the report builds in the same standup window, then a talking point replaces the row's generated line and says "written by an agent", and an extra action joins the row's evidence ("via an agent") and counts as new work, so a row with no other work shows that work; a bad input names the fix and writes nothing; in a new standup window both are gone (issue #229; tests: `test_a_talking_point_from_an_agent_replaces_the_generated_line`, `test_an_extra_action_turns_a_no_new_work_row_into_a_row_with_work`, `test_a_new_standup_window_clears_both`).
  - Given a row with three speaking bullets, the web view, HTML page, and Copy standup keep all three; a string remains a paragraph, and invalid counts or bullets over 200 characters are refused (#307; `crates/cbcli/tests/standup_contracts.rs`).
  - Given `standup_prep_minutes` (default 0, off; 30 is usual), when the day watcher looks inside that many minutes before the standup of the day, then it builds `out/standup.html` once, also after a restart. The time is today's calendar meeting with a standup title, else `standup_time` when you or the team set it. A moved meeting moves the window until the page is built. A calendar subscription is read at most once in 15 minutes outside the work cycle, which shares its read. `day watch status` dates the line in the standup zone. A turn that needs Python builds the page only after the Python turn. After the standup ends with no page, the watcher builds nothing, and its log and `day watch status` say `missed` with the reason. With no such meeting and no setting it does and prints nothing (#39, #100; `crates/cbcli/tests/watch_standup.rs`).
  - Given the Standup view, its window appears once as a subheading, Copy sits beside the title, Items you report on (or a callout) comes first, and no file path appears (#306; `standup.spec.ts`).
  - Given Today or Standup, the same source notice separates acquisition age, actual adapter running state, saved-row facts supplied age, and per-row proof age. Visible views expire without a data write and refresh after outside intake; rendering and new activity never renew saved-row review (#406, `live-source-health.spec.ts`). While the first health read loads it says "Checking work source freshness…", and a failed `/api/feed/health` read shows the explained error with Retry (keeping the last answer on a failed refresh) rather than "freshness unknown" (#855, `feedHealth.test.tsx`, `live-source-health.spec.ts`).
- **Metric**: standup lines for one PR seen as a PR, a commit, and a feed event, and fixture rows reported correctly (`us-65-standup-report.sh`). **Target**: 1 line per action, and 4 of 4 fixture rows shown or hidden as the update rule says.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Standup

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-65-standup-report.sh` | `work.standup`, `work.standup.rows`, `work.standup.notes` |
| web app view | `web/e2e/standup.spec.ts` (run by `tests/e2e/us-35-web-app.sh`) | `web.api` |

## US-69: Push one work project forward in one pass

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (terminal only: project push checks)
- **As** an employee, **I want** to compare local project files with their remote pages from my terminal, **so that** I publish only when I decide to.
- **Acceptance criteria**:
  - Given a pending project push, when I open the panel, then it offers no push button and at most a Today reminder that names the terminal command.
  - Given a project whose sources were checked at different times, when I run `work project check <name> --since`, then each source prints as changed (with a count of changes), unchanged, never read, unknown (with the reason), or reference (skipped), it says how many to read, and no `checked_at` moves (test: `test_since_names_changed_unchanged_never_read_and_references_and_stamps_nothing`).
  - Given business reading is off (no terminal and no plugin `agent_may_read_business`), when I run it, then local files are still compared by their modified time and every remote source is unknown with that reason; a url is unknown without a fetch, since a page has no change date.
  - Given tools that write times with different offsets (Jira `-0400`, GitHub `Z`), when changes are compared, then times are compared, not strings, and a date it cannot parse counts as a change (test: `test_after_compares_times_not_strings`).
  - Given a chat or tracker source, whose search filters by whole day in the searcher's own time zone (Slack's `after:` also leaves out the named day), when changes are counted, then the search starts days early and only a message or child updated after the check counts: a reply later on the day of the check is a change, and a child updated before the stamp is not (tests: `test_a_chat_reply_after_the_check_is_a_change_whatever_the_day_or_time_zone`, `test_a_tracker_counts_its_own_update_and_each_child_updated_after_the_check`).
  - Given an unknown project, an unknown ref, or `--since` with `--status`, when I run it, then it refuses, stamps nothing, and names the fix.
  - Given the `project-push` skill, when the agent runs it, then it reads the replies where each PR or ticket was posted, verifies each review claim before a fix, drafts every reply and posts none without a yes, asks before any change in another repo, stamps only the sources it read (never a reference), rewrites the memory note's `## State` block, and ends with the next blocker, its owner, and one action (cases: `evals/cases/022-project-push.yaml`).
- **Metric**: sources reported unchanged that did change, on the fixture project (`us-69-project-push.sh`). **Target**: 0, with every unchanged source skipped (1 of 4 on the fixture).
- **Skill**: `skills/careerbrew-project-push`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-69-project-push.sh` | `work.project` |

## US-70: Open a task's file, ticket, or channel from its row

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** every task in the panel to keep its links, **so that** I open the ticket or page in one tap.
- **Acceptance criteria**:
  - Given a task with links, when it shows in the Today tab of the panel, then each safe link opens in a new tab and an unsafe value shows as plain text.
  - Given a task added with `work task --link <url>` (repeat it for more; `LABEL=URL` names a link), when I open Dashboard, Today (its plan and Next step), or Week, then every row of that task shows each link as an anchor that opens in a new tab (`target=_blank`, `rel="noreferrer noopener"`); a link with no label shows its host and last path part (tests: `test_today_week_next_step_and_dashboard_rows_carry_links_and_the_tasks_own_why`, `web/e2e/task-links.spec.ts`).
  - Given a task with its own `--why`, when its row shows, then that text shows as Context next to the computed score line, and each http(s) URL in it is a link; the rest stays text, HTML included (tests: `web/src/links.test.tsx`).
  - Given a `--link` value that is not a full `http(s)://` URL (a path, `#channel`, `javascript:`, `data:`, `file:`), when I add the task, then it is kept, the CLI warns and names the fix, and the web app shows it as text, never as a link (tests: `test_link_repeats_keeps_labels_and_warns_on_a_value_that_is_not_a_full_url`, `test_a_link_is_url_or_label_equals_url_and_only_http_is_web`).
  - Given a task saved before this change with one `link`, when careerbrew reads it, then it reads as `links`, every view shows it, and the next save stores the new shape; the day log's source link is the first http(s) link only (tests: `test_an_old_task_with_one_link_reads_as_links_and_a_save_keeps_the_new_shape`, `test_the_day_log_shows_the_first_web_link_and_never_a_script_link`).
- **Metric**: seeded task links shown as anchors that open in a new tab on Dashboard, Today, and Week, and anchors with a `javascript:`, `data:`, or `file:` address (`us-70-task-links.sh`); on your own machine, `web_links` / `links` of `work.task` events. **Target**: 3 of 3 on every view, and 0 script anchors.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Dashboard, Week

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-70-task-links.sh` | `work.task` |
| web app view | `web/e2e/task-links.spec.ts` (run by `tests/e2e/us-70-task-links.sh`) | `web.api` |

## US-71: Stay signed in to the web app across restarts

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (sign-in for the whole panel)
- **As** a user, **I want** the panel to stay signed in across restarts, **so that** a reboot does not lock me out.
- **Acceptance criteria**:
  - Given a tab that cannot sign in, when it opens, then it names the one command to run, and after it the same panel tab and filters return.
  - Given the web app runs and a tab is open, when the server ends (an update, a crash, a reboot) and the next `careerbrew open` or `careerbrew` starts it again, then the start reuses the token from `day/web-token.json` (encrypted at rest), and a reload of the old tab shows its data (tests: `test_a_restart_keeps_the_token_so_an_open_tab_keeps_working`, `web/e2e/signin.spec.ts`).
  - Given a tab that sent the token, when it signs in, then it gets a host-only cookie for 127.0.0.1 (HttpOnly, SameSite=Strict, Path=/api/session, Max-Age until the token expires) and a separate proof in localStorage for this origin. A new tab or bookmark needs both to restore the token from `GET /api/session` (`Sec-Fetch-Site: same-origin`). Another port cannot read the proof. Every other data API route still needs the token header (tests: `test_a_tab_with_the_token_gets_an_httponly_strict_cookie_for_127_0_0_1`, `test_every_other_api_route_still_needs_the_token_header`).
  - Given blocked site storage, when a signed-in tab opens or submits the exercises form, then it uses the tab token. The exercises and sign-in pages explain how to allow storage or continue in the signed-in tab. Failed requests show the server’s reason (test: `web/e2e/signin.spec.ts`).
  - Given another web page (another site, or another port on 127.0.0.1), when it requests `/api/session`, then the browser sends no cookie from another site, and the server refuses both with 403 and `Cross-Origin-Resource-Policy: same-origin` (tests: `test_the_cookie_restores_the_token_for_this_apps_own_pages_only`, `web/e2e/signin.spec.ts`).
  - Given `careerbrew web rotate-token --yes` (or Run with confirm in the web app's Actions view), when it runs, then the old token, tab, and cookie stop working at once without a restart, the open tab shows the sign-in page within one live-refresh poll, and no token prints; without `--yes` it refuses (tests: `test_rotate_token_signs_out_the_old_token_at_once`, `test_rotate_token_runs_from_the_web_app_only_when_confirmed`).
  - Given a token older than `web_token_max_days` (default 30, 1 to 365), when a tab uses it, then the API answers 401 with the fix, and the next `careerbrew open` makes a new one (test: `test_the_token_expires_after_web_token_max_days`).
  - Given a tab that cannot sign in, when it opens, then the sign-in page names the one command (`careerbrew open`), and its button opens a signed-in tab in the default browser (the server opens the one-time link; the reply never holds the token), after which the tab signs in again by itself (test: `test_the_sign_in_page_button_opens_a_signed_in_tab_without_returning_the_token`).
  - Given any of these flows, when the logs, `day/web.json`, `careerbrew serve` without a terminal, and `rotate-token` are read, then none of them holds the token (tests: `test_web_token_events_are_content_free`, `test_serve_prints_the_token_only_to_a_terminal`).
- **Metric**: sign-in pages shown after one restart, for the old tab and a bookmark (`us-71-web-sign-in.sh`). **Target**: 0 of 2, with 2 of 2 cross-site attempts refused and 0 tokens in the logs.
- **Skill**: `skills/careerbrew-privacy-guard`
- **Web views**: Sign-in page

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-71-web-sign-in.sh` | `web.token`, `web.session` |

## US-72: Every control in the web app does what it says

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (test coverage of every control)
- **As** a user, **I want** every panel control to do what it says, **so that** nothing on the panel is a dead button.
- **Acceptance criteria**:
  - Given a new control on any panel tab or menu item, when the control test runs, then it fails unless the control's real effect or error is checked.
  - When another client saves the queue and long-term goals together, the Goals form shows both lists and keeps those changes on the next save.
  - After sending a PM update through Slack, switching to email still opens a draft and Today still shows the day log.
  - Given every view on a personal and a corporate machine, with each folded part open and each state the seed lacks shown (each teacher step, an edited PM draft, notifications off, the watcher on or paused, a refused clipboard behind Copy update, a block whose read failed, and the sign-in page of a signed-out tab), when the control inventory (`web/e2e/controls.spec.ts`) lists each control by its accessible name, then each one has an entry in `web/e2e/controls.json` naming the Playwright test that exercises it, that test exists, and a control with no name, no entry, or a missing test fails the run with the fix.
  - Given a control, when its mapped test clicks, types, or picks, then the test checks the real effect: the server's state read back through the API, the view after the server answered, or an error that names the fix.
  - Given a button that has nothing to act on yet (Add task with no title, Open loop with no company, a long-term goal's Add with nothing typed), when I look at it, then it is disabled instead of doing nothing on a click.
  - Given the Actions filter, when I type a name in capitals, then the action still matches.
  - Given the Goals view showed its last answer from the page's cache, when the fresh answer has goals added elsewhere (the CLI, an agent), then the view shows them, and a save from the view keeps them.
  - Given `scripts/check.sh`, when its e2e step runs, then it runs the whole Playwright suite (no `-g` filter) on its own port, so a new browser test runs in the gate the moment it exists.
- **Metric**: controls in the inventory with no passing test (`controls.spec.ts`, run by `us-72-every-control.sh`). **Target**: 0, with every Playwright test run by the gate.
- **Skill**: `skills/careerbrew-start-session`
- **Web views**: Week, Interviews

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-72-every-control.sh`, `tests/e2e/us-72-more-controls.sh` | `web.api` |

## US-73: Find the block I act on first at the top of every page, and page through long lists

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Today
- **As** a user, **I want** long lists on the panel to stay short and keep my place, **so that** the first screen is the part that matters.
- **Acceptance criteria**:
  - Given a list longer than a page, when I filter or page it and reload the panel, then the same tab, page and filter return and an impossible page shows the last one.
  - Given any of the 19 views, when it opens, then its blocks show top to bottom in the order docs/web.md lists ("Block order and paging"); on Today the decisions come first, with the desktop worker list before Next step. The plan and projects come before Daily update, the day log and earlier days (tests: `web/e2e/order-paging.spec.ts` per view, `web/src/order.test.ts` for docs and code).
  - Given a list of live data longer than its page (suggestions, questions, open asks, results, the day log's lists, stale sources, notifications, standup rows, Work's tasks, projects, and evidence, Job hunt's suggestions, the jobs board, run pages), when it shows, then it shows one page, "Showing 1–10 of N", and Previous and Next, most important rows first (by priority where a row has one, then by time); a list that fits shows neither.
  - Given a page or a filter I chose, when I reload, then the view keeps it: the hash holds it after `?` (`#/today?suggestions=2&suggestions-filter=goal`), and a link to a view starts on page 1.
  - Given a hand-edited link with a page past the end or text that is not a bare token, when it opens, then the list shows its last page, and the app never writes typed text or a non-token value into the URL (error case).
  - Given a folded block (Notifications' Closed, Today's Housekeeping), when it is folded, then its header shows the count ("Closed (12)"); a notification link opens the fold and the page that hold it.
- **Metric**: views whose first block and block order match docs/web.md, and long lists that show one page with "Showing" and keep their place across a reload (`us-73-page-order-and-paging.sh`). **Target**: 19 of 19 views; 0 lists that grow the page past one page of rows.
- **Skill**: `skills/careerbrew-start-session`
- **Web views**: Today, Notifications

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-73-page-order-and-paging.sh` | `web.api` |

## US-74: Understand every suggestion in my inbox, decide alike ones at once, and drop the ones already done

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Today
- **As** a user, **I want** suggestions under decisions on Today, each with its reason, **so that** nothing changes until I accept it.
- **Acceptance criteria**:
  - Given several alike suggestions, when I open the Today tab of the panel, then they are one group with accept, review and dismiss, and none is applied by itself.
  - Given the Today view, when the suggestions block shows, then one paragraph at its top says what a suggestion is, who adds them (careerbrew, a plugin, an agent), and that nothing changes until Accept; and every block of every view has a "What is this?" line (tests: `web/e2e/inbox.spec.ts`, `web/src/order.test.ts`).
  - Given any suggestion, when it shows, then it has its whole title (wrapped, never cut), "Why this is suggested" (a research row names the parent ticket its project follows, never the title again), its source, at least one link (the ticket, the parent, the task's own links, or the view Accept lands it in), and "Accept will …" and "Dismiss will …" before the click (tests: `crates/cbcli/tests/map_issue_147.rs`, `web/e2e/inbox.spec.ts`).
  - Given 3 or more alike suggestions (`inbox_group_min`: one tracker's children for one project, one agent's tasks for one reason, one plugin's suggestions with one Accept), when the inbox shows, then they are one group ("Add 3 trackers to project <name>") with Accept all, Review each, and Dismiss all; Accept all and Dismiss all ask to confirm first, Cancel changes nothing, and Yes decides every row the confirm counted, while a row that joined the group since stays open (the page sends the ids it showed; the CLI prints a review code and exits 2 without deciding anything. Confirm with `--yes --count N --review CODE`. A missing or stale code exits 1 and asks for another preview, and a `--count` other than the group's size exits 1 and changes nothing: error cases). When any confirmed row fails, the group stays open and shows an alert with the decided and failed counts, each failed row's id and error (the count and first three errors past three), and how many rows joined since the confirm, matching the CLI's report (issue #848; test: `web/src/daylog.test.tsx`).
  - Given the suggestions, when I filter by kind, project, or priority (the rank of the row's project in `project_priority`) or sort them, then the list shows those rows one page at a time and the URL hash keeps the choice across a reload.
  - Given restricted CLI output, agent-task rows show canonical ASCII task ids beside their inbox ids without titles, reasons, links or arbitrary legacy task references. An explicit `day inbox --group` shows every member, including groups over 100; the normal list budget stays unchanged (test: `map_c_worker2.rs`).
  - Given an ask whose PR got merged, a review I gave, or CI that went green, in data careerbrew already reads (evidence and the work feed), when the next cycle runs, then a sure match leaves the list for Done elsewhere (kept, never deleted, with Bring back that keeps it for good) and an unsure one stays with "Maybe done already" (`inbox_expire_done`).
  - Given a new user, when Dashboard opens, then Getting started lists the first steps, each ticked from data careerbrew has, with a link and a command, until every step is done or I press Hide checklist (`careerbrew checklist` prints the same list).
- **Metric**: suggestions that show a source, a link, and what Accept and Dismiss will do; rows a 36-tracker research inbox shows; asks done elsewhere still open after a cycle (`us-74-inbox-for-new-users.sh`). **Target**: every row; 1 group row instead of 36; 0 sure matches left open, none deleted.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Today, Dashboard

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-74-inbox-for-new-users.sh` | `day.inbox.group`, `day.inbox.expire` |

## US-75: Catch a broken screen before it ships: every story's screens are approved pictures

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (approved pictures of panel screens)
- **As** the owner, **I want** to see each panel screen in pictures before it changes, **so that** a layout change never surprises me.
- **Acceptance criteria**:
  - Given a changed panel layout, when the visual check runs, then it fails until the new desktop and phone pictures are approved.
  - Given a story with web views (its **Web views** line), when `cargo xtask check-stories` runs, then it fails unless `web/visual/us-NN-*.spec.ts` exists and each picture it names is approved at desktop (1280 × 800) and phone (390 × 844) width; given **Web views**: none on a story that names the web app or a view, then it fails unless the line says why, `none (...)` (tests: `tests/unit/test_check_stories.py`).
  - Given the visual tests, when the gate runs them (`tests/e2e/us-75-visual-stories.sh`), then every screen matches its picture pixel for pixel on the synthetic seed, with the server and the browser clock pinned at Monday 2026-10-19 09:00 in Etc/GMT+4, system fonts, no animations, and no caret; the three values that change on every run (a CPU measurement, a file's write time, the temporary data folder) are pinned in the page, so no part of a picture is masked.
  - Given a screen that differs from its picture, or a picture that is missing, when the visual tests run, then the run fails, names the picture, and writes nothing; given a screen changed on purpose, when I start the hosted drawing run (`gh workflow run visual-pictures.yml --ref <branch>`) and fetch its pictures (`scripts/visual-pictures.sh fetch <run-id>`), then the changed linux pictures are redrawn with no step on a Mac, and I open each one before I commit it (docs/web.md, "Linux pictures"); given a visual run on any OS but Linux, then it stops before it compares or writes a picture.
  - Given the server's own answers, when one lists items from a set (a company's sources), then its order is the same on every start, so a picture never changes on its own (test: `test_a_company_page_lists_its_sources_in_one_order_every_start`); given a pinned clock, when Review, the Work view, a task's history, Teach me's today, cards and drills, approvals, goals history, the job cooldown, mistakes, prep runs, or any other stored stamp reads the time, then it reads the pinned one (tests: `crates/cbcli/tests/pinned_outputs.rs`); given a new `datetime.now()` or `date.today()` in `src/careerbrew` outside the allow list of real elapsed-time reads (the watcher's throttles, the step timer, event and backup stamps, each with its reason), when the unit tests run, then they fail and name the file and line (test: `xtask/tests/clock_reads.rs`).
- **Metric**: stories with web views whose pictures are missing or differ (`cargo xtask check-stories`, `us-75-visual-stories.sh`), and pictures that change between two runs with the same inputs. **Target**: 0 of 49, and 0.
- **Skill**: `skills/careerbrew-start-session`
- **Web views**: none (it checks the pictures of the other stories)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-75-visual-stories.sh` | `web.api` |

## US-76: Read and tap every view comfortably on a phone and a desktop

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (comfort of every tab)
- **As** a user, **I want** the panel to be comfortable on a phone and a desktop, **so that** I can act without zooming or hunting.
- **Acceptance criteria**:
  - Given a 375 px screen, when I open the panel, then Today, Jobs and Practice are one tap each, the rest is behind one Menu button, and nothing scrolls sideways.
  - Given every view, a company page, and an action form, on a 375 px phone and a 1280 px desktop, in light and dark, with reduced motion and every folded part open, when the comfort spec (`web/e2e/comfort.spec.ts`) checks the loaded page, then it finds no serious or critical axe problem, no text under 14 px, no sideways scroll, and no click or touch target under 44 px.
  - Given a phone, when I open the app, then one top bar shows Today, Jobs, Practice and a Menu button; the button opens history, tools and settings, and opening an item (also the one I am on) closes it.
  - Given the everyday jobs on a phone, when I do them, then opening Today from another view takes 2 taps, copying the PM update takes 1, and showing a flashcard's answer takes 1.
  - Given any app text that names a day (a heading, a why, a history row, a due date, a run page's title), when it shows, then it reads "Mon Oct 19" or "Monday, Oct 19" (another year's with its year), never an ISO date; a value that is not a day stays as it is, and code, typed values, and imported notes keep theirs.
  - In a narrow Week card, a date from another year can wrap only before the year. The weekday, month, day and comma stay together (#3504).
  - Given manually created comfort-test contexts, when a test succeeds, its body fails, or opening a page fails, then its test-scoped fixture closes only its own contexts; the final browser-only probe finds zero residual contexts. This resource check does not establish the cause of an unrelated stalled page.
- **Metric**: comfort budget problems over 19 pages and 4 modes (`comfort.spec.ts`). **Target**: 0 (baseline on 2026-10-22: 3 axe, 212 kinds of small text, 1,115 small phone targets).
- **Skill**: `skills/careerbrew-start-session`
- **Web views**: none (it measures every view itself, 19 pages in 4 modes: `web/e2e/comfort.spec.ts`)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-76-comfort-budget.sh` | `web.api` |

## US-77: Watch every active project from one list

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** the projects and sources I watch behind the menu, **so that** I notice changes without rereading them.
- **Acceptance criteria**:
  - Given a watched project with a new change, when I open Menu > Work evidence in the panel, then its latest change shows, and only a change that needs me reaches Today.
  - Given projects with sources, when I run `work project list --active --json`, then each active project prints once with its group, parent, last check, stale count, latest update, and each source's kind, ref, last check, stale and reference flags, and reader; titles, statuses, and update text print only when business reading is on (test: `test_without_business_reading_the_list_holds_no_titles_statuses_or_update_text`).
  - Given `work project archive <name>`, when I list projects (`list` and `list --json` show the active ones; `--all` adds archived ones), then it is gone, its sources are never stale in checkup, `day next`, or `work focus`, the watcher's memory sync skips it, and `unarchive` watches it again; adding a project adds it to the list (tests: `test_archiving_a_project_changes_what_the_active_json_list_returns`, `test_the_watcher_skips_an_archived_projects_memory_file`).
  - Given `work project remove <name>`, when I run it without `--yes`, then nothing is removed and it names `--yes` and archive; with `--yes` the record is deleted and its memory file stays; it is refused while another project names it as a parent or link (tests: `test_remove_needs_yes_and_keeps_the_memory_file`, `test_remove_is_refused_while_another_project_names_it`).
  - Given `work project update <name> <company|project|team|other> "<one line>"`, when it is noted, then it is the project's latest change in the JSON list and the Work view; the last 20 are kept, and a bad kind, an empty line, or two lines is refused with the fix.
  - Given the Work view, when it opens, then Watch list shows one section per active project with its sources (stale ones first, 5 then "Show N more"), when one was last checked, and the latest change, and archived projects carry an "archived" tag in Projects (test: `web/src/views.test.tsx`).
- **Metric**: projects an agent's routine must hard-code to watch. **Target**: 0.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Work

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-77-project-watch.sh` | `work.project` |

## US-78: Keep my teammates' work in the feed, with every link read

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** a teammate of the owner, **I want** an install path that leads to my own panel, **so that** I can trust what it reads before I use it.
- **Acceptance criteria**:
  - Given a teammate's first open, when the panel shows, then Menu > Setup says what is read and where it stays, with no one else's records.
  - Given `work team add <name> [--chat <id>] [--email <addr>] [--login <login>]`, when I add, fill in, or `remove` a teammate, then the roster (`work/team.yaml`, encrypted) changes, every kept event is triaged again, and `work team list` prints names only to my terminal (agents see which ids are set, never names) (test: `test_an_agent_sees_no_teammate_names_or_links`).
  - Given an event whose actor is a teammate (chat id, login, email, or name), or whose text names one (a whole-word name, `<@chat-id>`, or `@login`), when it is triaged, then its analysis carries `team` (the names) and it is `fyi` by rule `teammate` where another rule would make it noise; an owner rule that names `team` in its `when` wins (tests: `test_a_teammates_event_is_fyi_not_noise_and_names_the_teammate`, `test_an_owner_rule_that_names_team_wins_and_team_is_a_rule_key`).
  - Given a kept event (not noise, not personal) with links in its text (Slack's `<url|label>` or bare URLs), when I run `work feed links --pending`, then each link not yet researched is listed (to my terminal); `work feed research <id> <file>` stores a one-line summary per link, or `opened: false` with the reason, and is refused when a link is missing; research survives a retriage (test: `test_research_is_refused_unless_it_covers_every_link`).
  - Given a Slack connector and teammates with chat ids, when the feed pulls, then it also searches each teammate's messages and mentions of them, and reads every reply of each thread it found as its own event whose `thread` is the parent's id; without the history scope the replies are skipped, the pull still works, and a `work.feed.replies` event names the error (tests: `test_each_reply_of_a_thread_is_its_own_event_under_the_parent`, `test_without_the_history_scope_replies_are_skipped_and_the_pull_still_works`).
  - Given kept teammate events, when I run `work team feed`, then each lists with the project it matches (or none) and its link research, titles only to my terminal; a teammate's note in a project's memory file names them (`<date> slack: Sam Lee: <title> <link>`) (tests: `test_team_feed_groups_teammate_events_by_project_and_shows_research`, `test_a_teammates_note_line_names_them`).
- **Metric**: links in kept teammate events with no research entry (`work feed links --pending`). **Target**: 0 after an agent's daily pass.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: none (CLI and agent actions; teammate events reach a project's memory file)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-78-team-feed.sh` | `work.team`, `work.feed.research`, `work.feed.replies` |

## US-79: Share how the careerbrew repo is doing at one stable link

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** the maintainer, **I want** repo health as an item in the menu, **so that** it does not crowd my daily work.
- **Acceptance criteria**:
  - Given a red check after a checkup, when I open the panel, then Today carries one decision only if it blocks my work, and Menu links the health page.
  - Given the gate's `check.step` events, when I run `careerbrew report public`, then it prints one summary line (gate runs, failed step runs, e2e passing, checkup status, open PRs) and the steps that fail most; `--json` prints the whole export and `--out <dir>` writes `summary.json`, `steps.json`, and `daily.json` as `{rows: [...]}` (test: `test_cli_prints_json_and_writes_the_dashboard_row_files`).
  - Given events that name a step `scripts/check.sh` does not define, e2e story names, or a checkup whose labels hold business text, when the export is built, then none of that text is in it: only fixed keys, numbers, gate step names, days, times, and statuses (tests: `test_the_export_counts_gate_steps_and_holds_no_text`, `test_the_checkup_gives_its_status_and_counts_never_its_words`, `test_the_allowlist_refuses_anything_it_does_not_know`).
  - Given one of my sensitive terms in the export, when it is built, then it is refused with exit 1 and nothing is written (test: `test_a_sensitive_term_refuses_the_whole_export`).
  - Given `/work checkup` on any machine, when it finishes, then it refreshes the Dashboard at `checkup_artifact_url`, or creates one from `config/repo-health-dashboard/` and saves its link with `careerbrew config set`; the page reads only columns the export writes (test: `test_the_tracked_dashboard_reads_only_what_the_export_writes`).
- **Metric**: the e2e gate step's failure rate over 28 days (`careerbrew report public --json`, `steps[e2e].failure_rate`). **Target**: 5% or less within 4 weeks (was 14.9% on 2026-10-25).
- **Skill**: `skills/careerbrew-privacy-guard` (what may be published; the steps are in `skills/careerbrew-work-day/parts/checkup.md`)
- **Web views**: none (a claude.ai Dashboard, not the local web app)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-79-repo-health.sh` | `report.public` |

## US-80: Learn a project so it sticks, and see that it stuck

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee new to a project, **I want** a learning task I can start from my work, **so that** I understand the project fast.
- **Acceptance criteria**:
  - Given a learning request from Menu or a task in the panel, when it starts, then the worker shows under that task and its chat stays in my desktop app.
  - Given a local repo and a fetched doc, when I run `learn start <project> --repo PATH --doc LABEL:FILE --consume`, then the repo is recorded by path and commit, the doc is stored encrypted under `private/learn/`, my plaintext copy is deleted, and nothing is written inside the repo; a second run names the sources that changed (tests: `test_start_reads_repos_in_place_and_stores_fetched_text_encrypted`, `test_freshness_names_the_sources_that_changed`).
  - Given a concepts file with a missing citation, a prerequisite cycle, more than 30% pure-recall questions, or an untagged wrong option, when I run `learn concepts <project> FILE`, then it names each problem and imports nothing (test: `test_the_concept_check_blocks_bad_cites_cycles_recall_heavy_decks_and_untagged_options`).
  - Given imported concepts, when I run `learn next`, then a new section starts with an unscored pretest and a concept waits for its prerequisites; when I record `learn answer`, then every taught concept gets a spaced review, mastery needs two confident correct answers with one at Bloom `apply` or higher, and a mastered concept gets retests at +1 and +7 days (tests: `test_next_starts_each_section_with_a_pretest_then_teaches_prerequisites_first`, `test_mastery_needs_two_confident_correct_answers_one_at_apply`, `test_mastery_schedules_retests_at_one_and_seven_days`).
  - Given a corporate machine, when I run any `learn` command, then it works, and learn cards never enter the interview deck (tests: `test_learn_runs_on_a_corporate_machine`, `test_learn_cards_stay_out_of_the_interview_deck`).
  - Given an unknown project or concept, when I run `learn status` or `learn answer`, then it names the command that fixes it and exits 1.
- **Metric**: the share of taught concepts with a spaced review scheduled (`learn status --json`, `scheduled_share`, `us-80-learn-project.sh`). **Target**: 100% (was 0%: the agentbrew skill had no scheduler).
- **Skill**: `skills/careerbrew-learn-project`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-80-learn-project.sh` | `learn.answer` |

## US-81: Sign in to Outlook once and stay connected for weeks

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** a user, **I want** Outlook sign-in from panel settings, **so that** my calendar and mail stay readable without a pasted token.
- **Acceptance criteria**:
  - Given an expired default Outlook sign-in, when I open the panel, then Today shows one sign-in step above the folded plan. It names `careerbrew connect outlook` and never asks for a password. Opening the plan keeps one copy.
  - Given a separate Outlook calendar or mailbox sign-in, Today and Setup direct me to that account’s settings. If another calendar succeeds in the same read, both views keep the failed sign-in step. When more than one connection could have failed, I can check the failed read before renewing it. Removing the last device connection clears the reminder on the next refresh.
  - Given two Outlook feed connections or a work source with its own sign-in, the panel directs me to work feed settings. The failed feed keeps its date and a separate calendar or mailbox keeps its own repair step.
  - Given an app registration's client ID (the `outlook_client_id` setting or a company plugin's `connector_defaults.outlook.client_id`), when I run `careerbrew connect outlook`, then it shows a link and a code, waits for my sign-in, and keeps only the refresh token, in the Keychain; no token reaches a file, stdout, or the event log (test: `test_connect_signs_in_with_a_device_code_and_keeps_only_the_refresh_token`).
  - Given no client ID, when I connect, then it names the setting, and says a manual token must be one your admin issued or allows, and that it expires after about an hour (test: `test_connect_without_a_client_id_names_the_setting_and_the_manual_token`).
  - Given a signed-in connector, when careerbrew reads the calendar, mail, or feed, then it refreshes the access token first, once per hour per process, and keeps the new refresh token (test: `test_each_read_refreshes_the_token_once_and_keeps_the_rotated_one`).
  - Given Microsoft refuses the refresh token, when careerbrew reads, then Today, the day plan, the work feed, and Setup show one step, "Reconnect Outlook", not empty data; a new sign-in clears it (tests: `test_an_expired_sign_in_shows_one_reconnect_step_not_empty_data`, `test_a_new_sign_in_clears_the_reconnect_step`).
- **Metric**: `connector.reconnect` events per signed-in connector per 30 days. **Target**: at most 1.
- **Skill**: `skills/careerbrew-corporate-setup`
- **Web views**: Today, Setup

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-81-outlook-sign-in.sh` | `connector.reconnect`, `connector.run` |
| one warning and recovery in the panel | `web/e2e/work-notices.spec.ts`, `crates/web/tests/day_week_rows.rs` | existing page reads |

## US-82: See my ranked projects at a glance and change the ranking where I see it

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** to rank my active projects in settings, **so that** Today follows what matters most now.
- **Acceptance criteria**:
  - Given a changed project rank, when I return to the Today tab of the panel, then task order and the next step follow it, and Put back restores a removed project.
  - Given a ranking, when I open Today or Work, then Active now lists the ranked projects in rank order, each with its open tasks and today's items, the same numbers as `careerbrew work priority show` (tests: `test_the_active_now_numbers_match_work_priority_show`, `web/e2e/active-now.spec.ts`).
  - Given Active now, when I tap Up, Down, or Remove on a project, then the web app runs the same `work priority set` and `remove` actions as the CLI, the ranking changes, and the PM update, the plan, and Next step follow it; Put back sets a removed project again at its old rank with its old patterns (tests: `test_move_and_remove_from_the_web_run_work_priority_set_and_remove`, `web/src/views.test.tsx`).
  - Given the Projects list on Work, when it opens, then ranked projects come first in rank order with a `#rank` badge, and every other project stays listed in its usual order (test: `test_the_projects_list_puts_ranked_projects_first_with_their_rank`).
  - Given no ranking, when Active now shows, then it says how to rank a project and the Projects list keeps its order (test: `test_with_no_ranking_the_view_is_empty_and_the_projects_keep_their_order`); given an unknown project, `work priority remove` names the projects it has.
  - Given Today's ranking request fails, when Active now loads, then the block shows its error and Retry instead of disappearing, and hides again once an empty ranking loads (test: `web/src/views.test.tsx`, issue #854).
- **Metric**: taps from opening Today to moving a project up one rank. **Target**: 1.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Today, Work

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-82-active-now.sh` | `work.priority` |

## US-83: Learn a repo by redoing its real changes and walking its code

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (replay and tour aid)
- **As** a new user, **I want** a tour made from synthetic data that matches the panel, **so that** I can learn it without exposing anything.
- **Acceptance criteria**:
  - Given the replay or tour, when it runs, then it shows the panel with Today, Jobs, Practice and Menu filled with made-up data only.
  - Given a staged repo with squash-merged PRs, when I run `learn replay list <project>`, then I see the newest small PRs (12 files and 500 lines at most) with their test files (test: `test_candidates_are_small_squash_merged_prs_with_their_tests`).
  - Given a PR with tests, when I run `learn replay start <project> <pr>`, then I get a clone in my data folder at the PR's parent with only its tests; `learn replay check` fails until I make the change and passes after; the learned repo and its `.git` are unchanged (test: `test_a_replay_task_fails_until_the_change_is_made_and_writes_nothing_in_the_repo`).
  - Given a PR without tests, when I start it, then it says nothing can grade it and exits 1 (test: `test_a_pr_without_tests_cannot_be_a_task`).
  - Given a tour with a missing file, a line past the end, or an unknown concept, when I run `learn tour add`, then it names each problem and stores nothing; when I export a valid one, then mastered steps ask me to predict, and step 1 says when no maintainer approved it or when a toured file changed since approval (tests: `test_a_tour_is_checked_against_the_staged_repo`, `test_a_tour_fades_mastered_steps_and_flags_review`).
- **Metric**: the share of the last 50 small merged PRs that make a runnable task (`learn replay measure --repo PATH`). **Target**: 70% on careerbrew (was 56% on 2026-10-26: 28 of 50; 17 changed no test, so 66% is this repo's ceiling).
- **Skill**: `skills/careerbrew-learn-project`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-83-learn-replay-tour.sh` | `learn.replay` |

## US-84: Every decision I make changes a later one

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an owner, **I want** the panel to learn from my choices, **so that** it suggests better next steps over time.
- **Acceptance criteria**:
  - Given an accepted or dismissed decision on the Today tab of the panel, when the next one is ranked, then my choice counts and the history stays in Menu.
  - Given proposals from one plugin or kind that I keep dismissing, when the inbox lists open proposals, then they rank below ones I accept or have not judged; with no decisions the order is unchanged (test: `test_a_plugin_the_owner_keeps_dismissing_ranks_below_one_with_no_decisions`).
  - Given 3 questions of one kind about one source that I skipped in a row (a project, a tool such as GitHub, a tracker or repo, who added a task), when new questions are picked, then no new question of that kind is asked about that source; an answer ends the run, and other sources are still asked (tests: `test_a_question_kind_skipped_three_times_for_one_project_is_not_asked_again`, `test_skipping_one_tools_impact_questions_mutes_only_that_tool`, `test_an_answer_ends_a_run_of_skips`).
  - Given more questions than `questions_per_day`, when the budget fills, then the kinds I answer come first (test: `test_the_question_budget_goes_first_to_the_kinds_the_owner_answers`).
  - Given a plugin's suggestions I decided, when it reads them back (`day suggestions`), then each row carries the weight its next suggestions get (test: `test_a_plugin_reads_back_the_weight_its_next_suggestions_get`).
  - Given my decisions, when I run `careerbrew signals [--json]`, then each signal says what it changes now (test: `test_signals_say_what_each_decision_changed`).
  - Given PM updates I edited and saved, when the next draft is written, then a line I cut on 2 days is left out, a label I renamed twice is written my way, a part I cut twice is dropped, and unranked lines follow my order; one edit is not a rule, and the raw draft stays as it was (tests: `crates/cbcli/tests/port_pm_lessons.rs`).
  - Given the PM update I sent (recorded with `careerbrew day pm-sent <file>`, or my own message in the `pm_slack` channel that day), when careerbrew learns, then it learns from the sent text like a save, the sent text wins over a web save of that day, the same text is learned once, a kind of line I added on 2 days shows in `signals`, and the text is never printed; with no shown draft it says so (tests: `crates/cbcli/tests/map_pm_sent_learn.rs`).
  - Given a sent Slack update is edited, when a watcher cycle adds no result rows, then its original sent day learns the latest text without duplicating that day's history or rewriting an unchanged repeat. A sent DM requires exact recipient metadata. App sends follow only their saved response identity; a manual sent record remains authoritative (tests: `crates/cbcli/tests/map_c_pm_receipts.rs and watch_loop.rs`).
  - Given my goals and Teach me choices, when the next step is picked, then new cards on the goal's topics come first, a long-term goal that names a competency raises its gap, a card I drop leaves review, an exercise I saw the solution for comes back after 3 days, and a step kind I rated low twice moves later (tests: `crates/cbcli/tests/owner_rules.rs`).
  - Given the smaller inputs (a task I regrade, tasks I finish, notifications I snooze, notes on approvals), when careerbrew next plans, notifies, or ranks, then each one changes it as `docs/feedback-signals.md` says (tests: `crates/cbcli/tests/step_proofs.rs`, `crates/day/src/planner.rs`, `crates/live/src/notify.rs`, `crates/cbcli/tests/step_inputs.rs`, `crates/cbcli/tests/step_rust05.rs`, `crates/cbcli/tests/open_rows_2064.rs`).
  - Given an open ask, when I mark it not an ask or done (Today's buttons or `work feed mark <id> not-ask|done`), then it leaves my open asks, stays closed after the next pull, and Undo opens it; 3 not-ask marks or dismissed ask notifications from one channel or sender, or 3 personal marks, propose a feed rule I can accept (tests: `crates/cbcli/tests/step_map_mail_marks.rs`, `web/e2e/feed.spec.ts`).
- **Metric**: inbox items of a kind I dismissed 3 or more times in a row that still reach the top of my list. **Target**: 0.
- **Skill**: `skills/careerbrew-day-planner`
- **Web views**: Today

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-84-decision-signals.sh` | `day.inbox` |

## US-85: The first session each morning starts from what yesterday's session left

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an owner who switches sessions, **I want** handoffs to show under their task, **so that** the next session continues without retelling.
- **Acceptance criteria**:
  - Given a saved handoff, when I open the Today tab of the panel, then it shows under its task with one way back to the original desktop session.
  - Given items added with `careerbrew day handoff add <section> <text> [--link]`, when the next day starts (`careerbrew` or `day handoff show`), then the latest earlier handoff shows first, grouped by section, with "verify each one live before acting" (tests: `test_the_next_day_shows_the_latest_earlier_handoff`, `test_start_shows_the_handoff_first`).
  - Given an item, when it is done (`day handoff done <id>`), then it leaves the handoff; adding the same item twice keeps it once; every change rewrites the whole file (tests: `test_done_drops_an_item_and_a_repeat_is_kept_once`).
  - Given an unknown section, empty text, or text over 200 characters, when I add it, then it is refused and names the story (test: `test_bad_items_are_refused`).
  - Given an agent (stdout not a terminal) with no plugin policy that allows business text, when it reads the handoff, then it sees ids, sections, and links, not item text (test: `test_an_agent_sees_ids_not_text`).
- **Metric**: mornings whose first session shows the earlier handoff before any other step. **Target**: every morning that has one.
- **Skill**: `skills/careerbrew-day-planner`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-85-handoff.sh` | `cli.command` |

## US-88: A PM update is graded against the next ladder level

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (grading of drafts)
- **As** an employee, **I want** my PM update graded against the target level before I see it, **so that** the draft on Today is already strong.
- **Acceptance criteria**:
  - Given a weak draft, when it reaches the panel, then Today shows the improvement with the draft and keeps my own wording unless I accept.
  - Given any configured ladder, when I run `careerbrew ladder levels --level <id> --json`, then it prints each dimension's id, name, description, and looks-like / doesn't-look-like examples (tests: `test_levels_lists_each_dimension_with_its_description_and_examples`, `test_cli_levels_json`).
  - Given today's PM update, when I run `careerbrew day pm-grade`, then each line is tagged with its dimensions and I see coverage strong / some / none, plus one hint per weak dimension that quotes only my own lines or names the work that would create a true fact (test: `test_each_line_is_tagged_and_coverage_is_strong_some_or_none`).
  - Given `--record`, when it runs twice, then each tagged line counts once as promo evidence (test: `test_recorded_lines_count_in_promo_once`).
  - Given a task with no competencies, when tasks are ranked for the plan, Week, or Next step, then the ladder reads its title and a task that closes a ladder gap ranks higher (test: `test_an_untagged_task_gets_the_ladder_bonus_from_its_title`).
  - Given the PM report, then it carries the grading for the owner's view, and its body stays free of tags (test: `test_the_pm_report_carries_the_owner_only_grading_but_not_in_its_body`).
  - Given an agent caller, then it sees coverage counts but no line text; the sent update never holds tags (test: `test_agents_see_coverage_but_no_line_text`).
  - Given an unknown ladder or level, then it is refused and names the story (tests: `test_an_unknown_level_is_an_error`, `test_cli_levels_error_names_the_story`).
- **Metric**: ladder dimensions with coverage "none" in the week's updates. **Target**: falls week over week.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-88-ladder-grade.sh` | `work.ladder_grade` |

## US-86: See how much time careerbrew saves me each week

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** an owner, **I want** time saved kept behind the menu, **so that** I can judge whether the panel pays off.
- **Acceptance criteria**:
  - Given timed copy or accept actions in the panel, when I open Menu > History, then saved time counts them without logging any text.
  - Given a run of an action that replaces manual work (PM update send, standup, day log, day plan, evidence collect, promotion doc, job scan, inbox accept), when it finishes, then `cli.run` logs its `saves` id and `seconds`, and nothing else about it.
  - Given a PM update, a standup, or a suggestion open in the web app, when I press Copy update, Copy, Send, Copy standup, or Accept, then `web.timing` logs the action id, the step, and my seconds from the open (visible tab time only), and nothing else; `careerbrew metrics time-saved` counts that run with my time, labeled `web`, and a CLI run keeps its run time, labeled `cli` (tests: `crates/cbcli/tests/pinned_outputs.rs`, `crates/cbcli/tests/rows_time_saved.rs`, `web/e2e/time-saved.spec.ts`).
  - Given timed runs, when I open Dashboard, then Time saved shows this week's minutes saved and the last 4 weeks, with how many runs used my own time.
  - Given no baseline of mine, when I run `careerbrew metrics time-saved`, then each action uses its default estimate, labeled `estimate, <source>`; an estimate is never shown as measured.
  - Given `careerbrew time baseline <action> <minutes>`, when I run `careerbrew metrics time-saved`, then that action's baseline is labeled `measured`, and the minutes saved per local week are the baseline minus each run's time.
  - Given an unknown action, when I record a baseline, then careerbrew refuses it.
  - Given real runs on this machine, when I run `careerbrew metrics field`, then it writes this machine's totals (runs, success rate, errors, run time, time saved) to a local file under a salted-hash label; the host name never appears, and nothing is sent.
- **Metric**: measured baselines out of 8, PM update and standup runs with my own time (`time` `web`), and minutes saved per week (`careerbrew metrics time-saved --json`). **Target**: 8/8 measured; every PM update and standup run from the web app timed; minutes saved above 0 every week of real use.
- **Skill**: `skills/careerbrew-weekly-review`
- **Web views**: Dashboard, Standup

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-86-time-saved.sh` | `cli.run` |

## US-87: Each task carries its expected and measured impact

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** each update line to say why it matters, **so that** readers see impact rather than activity.
- **Acceptance criteria**:
  - Given a task with a checked result, when its draft shows on the Today tab of the panel, then the why-it-matters line sits beside it and is never added to a send by itself.
  - Given a task, when I run `careerbrew work impact <task> --expect ... --who ... --metric ...`, then the task keeps the hypothesis, who benefits, and the metric (test: `test_expected_then_measured_impact_is_kept_on_the_task`).
  - Given a delivered task, when I add `--result ... --evidence <link>` (or `--not-sure`), then the task keeps the result and links, a result that cannot be checked starts with "Not sure:", and promo evidence gets a note with the result and links (tests: `test_expected_then_measured_impact_is_kept_on_the_task`, `test_a_result_that_cannot_be_checked_is_marked_not_sure`).
  - Given a result recorded today, when the daily update is drafted, then its line says `impact: <result>` (test: `test_the_daily_update_names_todays_measured_impact`).
  - Given a shipped PR whose link is a task's evidence, when open questions are picked, then no "What was the impact of" question is asked about it (test: `test_an_impact_question_is_answered_from_the_record`).
  - Given a PM update line whose tasks have an expected impact, a checked result, or a ranked project, when the draft is shown (the Today view, `day send`), then a "why it matters" sentence for the owner sits beside it: who benefits, the expected change, the checked result with its evidence count (or the metric), and the rank; a line with none of these has no note (tests: `test_a_line_gets_a_why_note_from_the_tasks_expected_and_measured_impact`, `test_no_note_when_nothing_is_known`, `web/e2e/pm-copy.spec.ts`).
  - Given a saved PM edit, Today shows one impact note for each displayed deliverable in order. Reset restores the generated notes (test: `web/e2e/inputs.spec.ts`, issue #372).
  - Given a note, when the update is copied, posted to Slack, or opened as a mail draft, then the note is not in the text; an agent sees only how many notes there are (tests: `test_the_why_note_never_reaches_the_sent_or_copied_text`, `test_the_send_preview_shows_the_notes_apart_from_the_text`, `web/src/daylog.test.tsx`).
  - Given nothing to record or an unknown task, when I run it, then it is refused and names the story (test: `test_empty_or_unknown_impact_is_refused`).
- **Metric**: delivered tasks with a measured result. **Target**: every delivered task with expected impact.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: none (the notes show in Today's PM update block, whose pictures US-59 owns)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-87-impact.sh` | `work.task` |

## US-89: Show the owner how careerbrew does in real use, with no content

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (content-free telemetry)
- **As** the owner, **I want** only fixed names and numbers to be measured from the panel, **so that** I learn what helps without sharing content.
- **Acceptance criteria**:
  - Given telemetry is on for a personal machine, when I switch tabs in the panel, then only a fixed tab name is sent, and on a corporate machine nothing goes to the owner's analytics.
  - Given no answer yet (`telemetry_consent: unset`) or a `no`, even with a key, when a send runs, then nothing is sent (tests: `test_consent_unset_sends_nothing`, `test_no_sends_nothing_even_with_a_key`).
  - Given a yes at time T, when telemetry sends, then no event stamped before T leaves (tests: `test_a_yes_never_sends_an_event_from_before_it`, `test_a_yes_saved_with_config_set_still_starts_at_its_own_time`).
  - Given `careerbrew` starts on a real terminal with no answer, then it asks one question that names what is sent, what is never sent, and where it goes, and saves the answer; with no terminal, in CI, or with an off switch it never asks and sends nothing (tests: `test_the_question_names_what_and_where_and_saves_the_answer`, `test_no_terminal_means_no_question_and_no_send`, `test_the_question_is_never_asked_in_ci_or_with_an_off_switch`, `test_no_answer_asks_again_at_most_once_a_day_and_three_times`).
  - Given a corporate machine, then the answer defaults to `no`; given an install from before the question (a Keychain key), then `telemetry status` leaves the answer unset and sends nothing, and two terminals never both ask (tests: `test_a_corporate_machine_defaults_to_no`, `test_status_on_an_install_from_before_the_question_leaves_consent_unset_and_sends_nothing`, `test_an_old_telemetry_false_still_means_no`, `test_two_terminals_never_both_ask`).
  - Given the key lookup, then `CAREERBREW_POSTHOG_KEY` and the Keychain are read in that order, no key is committed, a yes with no key records locally, sends nothing, and status names `careerbrew secret set posthog_key`, a value that is not one `phc_` key is no key, and no output, log, or error prints the key (tests: `test_the_key_lookup_order_and_shape`, `test_no_key_file_is_committed_or_packaged`, `test_with_a_yes_and_no_key_events_stay_local_and_status_names_the_fix`, `test_the_key_never_appears_in_output_logs_or_errors`).
  - Given events in the log with business text, paths, host or user names in fields, when telemetry sends, then only fixed-list event names and string values, bounded numbers, a random install id, and the machine fields leave (tests: `test_only_allowlisted_fields_leave_the_machine`, `test_a_canary_path_host_or_user_name_never_leaves`, `test_every_emitted_event_name_is_on_the_fixed_list`, `test_command_values_come_from_the_cli_parser`).
  - Given `DO_NOT_TRACK`, `CAREERBREW_TELEMETRY=0`, `CI`, `careerbrew telemetry off`, a missing key, or a plugin policy `telemetry: false`, when a send runs, then nothing is sent (tests: `test_off_switches_send_nothing`, `test_no_key_sends_nothing`, `test_a_plugin_policy_forbids_telemetry`).
  - Given a plugin host policy (`allowed_hosts`) that does not list the telemetry host, or a telemetry address that redirects to an unlisted host, when a send runs, then nothing is sent there (tests: `test_a_host_policy_without_the_telemetry_host_sends_nothing`, `test_a_telemetry_redirect_to_a_host_outside_the_policy_sends_nothing_there`).
  - Given a sent event, when the next send runs, then it is not sent again; a half-written line waits; batches hold at most 500 and a send at most the newest 2,000; a second send waits for the lock (tests: `test_nothing_is_sent_twice_and_a_partial_line_waits`, `test_batches_of_500_and_the_backlog_cap`, `test_a_second_send_waits_for_the_lock`, `test_a_failed_batch_keeps_the_cursor`).
  - Given a dead or failing endpoint, when the watcher or `telemetry send` runs, then no other command fails, the events stay queued, and an ordinary command or the watcher tries once a day with 3 s in all (tests: `test_a_failed_send_never_raises_and_keeps_the_events`, `test_an_unreachable_endpoint_never_fails_the_watcher`, `test_the_watcher_sends_once_a_day_with_a_short_timeout`, `test_an_ordinary_command_sends_once_a_day_with_the_short_timeout`, `test_the_whole_auto_send_ends_within_its_timeout`).
  - Given setup ran, then it writes no event; the next yes emits one `careerbrew.install` event with its time and result, stamped after the yes; a second setup emits none, a failed setup sends `ok: false`, and nothing is recorded in CI or tests; a setup trap with no `careerbrew` command writes nothing and keeps the exit code (tests: `test_setup_alone_writes_no_event_line`, `test_a_yes_after_setup_emits_the_install_event_once_stamped_after_the_yes`, `test_a_second_setup_of_the_same_data_folder_emits_none`, `test_a_failed_setup_then_a_yes_emits_ok_false`, `test_record_install_does_nothing_in_ci_or_tests`, `test_the_setup_trap_with_no_careerbrew_writes_nothing_and_keeps_the_exit_code`).
  - Given a finished ISO week after the yes, then the watcher records one `careerbrew.week` event of counts only, even when a send fails, and a planted name never leaves; with consent unset neither outcome event leaves (tests: `test_the_week_event_carries_only_numbers_and_no_planted_name`, `test_the_week_event_is_recorded_once_even_when_the_send_fails`, `test_a_week_that_ended_before_the_yes_is_never_recorded`, `test_with_consent_unset_neither_outcome_event_leaves`).
  - Given a job stage, a web view, a work-day step, or a new version after a yes, then each leaves only a name from a fixed list or a number: every funnel stage as its `status`, a view's fixed name once a day, a step's kind and seconds (never its name), and one `careerbrew.upgrade` with the old version (tests: `test_every_job_funnel_stage_leaves_as_its_status`, `test_a_web_view_leaves_only_its_fixed_name_once_a_day`, `test_a_route_off_the_view_list_never_leaves`, `test_a_work_day_step_leaves_its_kind_and_seconds`, `test_a_new_version_emits_one_upgrade_event`, `test_a_from_version_that_is_not_a_version_never_leaves`).
  - Given `careerbrew telemetry send --dry-run`, then it prints the exact JSON with the key as a placeholder and sends nothing; `--json` prints only the JSON (tests: `test_dry_run_prints_the_exact_body_without_the_key_and_sends_nothing`, `test_dry_run_json_prints_only_the_json`).
  - Given a PostHog personal read key, when the owner runs `careerbrew telemetry users --days 28`, then it asks for the distinct installs with a `cli.run` event in the window and prints only that number on stdout, plus one stderr line that it counts public installs only; with no read key, a refused key, a host policy without PostHog, or an answer with no whole count it prints no number and never the key (tests: `test_users_prints_only_the_count_from_the_recorded_answer`, `test_users_asks_for_distinct_cli_run_installs_in_the_window_with_the_key_as_a_bearer`, `test_users_with_no_read_key_names_the_fix_and_prints_no_number`, `test_the_read_key_lookup_order_and_shape`, `test_users_refuses_an_answer_with_no_whole_count`, `test_users_names_a_refused_key_without_printing_it`, `test_users_is_refused_by_a_host_policy_that_leaves_out_posthog`).
- **Metric**: requests with a canary, path, host, or user name in the body, and events sent from before a yes. **Target**: 0 and 0.
- **Skill**: `skills/careerbrew-privacy-guard`
- **Web views**: none (Actions lists `telemetry status`, `on`, `off`, `send`, `users`, and `record-install`)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-89-field-telemetry.sh` | `telemetry.send`, `careerbrew.install` |

## US-90: A review ask names enough people for the required approvals

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (release-time review request)
- **As** the maintainer, **I want** an independent review asked before release, **so that** the panel does not ship unreviewed changes.
- **Acceptance criteria**:
  - Given a release candidate, when the review is requested, then the panel shows nothing new and no approval is taken from a panel button.
  - Given a PR whose base branch requires two approvals (branch protection or a ruleset, the higher wins), when I run `careerbrew work review-ask <PR link>`, then the draft names two people, code owners of the changed paths first, and says which paths each one reviews (test: `test_a_repo_that_needs_two_approvals_gets_a_draft_with_two_named_people`).
  - Given a draft that names one person plus a group handle such as `@org/team`, when I run it with `--check <file>`, then it is refused and names the story; group handles and the PR's author never count (test: `test_a_draft_with_one_person_plus_a_group_handle_is_refused`).
  - Given a branch that requires no approvals, or rules this token cannot read, when the draft is built, then it still names two people (tests: `test_never_fewer_than_two_people_even_when_no_approval_is_required`, `test_recent_reviewers_fill_in_and_a_short_draft_says_how_many_are_missing`).
  - Given too few code owners, when the draft is built, then recent reviewers of the same folders fill in, and if people are still missing it is refused with how many more to add with `--reviewer` (test: `test_recent_reviewers_fill_in_and_a_short_draft_says_how_many_are_missing`).
  - Given an agent runs it, when the draft is built, then it sees counts only, never names or paths (test: `test_the_cli_prints_counts_to_an_agent_never_names`).
- **Metric**: review asks that name fewer people than the required approvals. **Target**: 0.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-90-review-ask.sh` | `work.review_ask` |

## US-91: See what my background agents do while they work

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** running agents to show under their tasks, **so that** I see who is working on what without opening each chat.
- **Acceptance criteria**:
  - Given an agent reports a step, when the Today tab of the panel is open, then the worker updates under its task within 10 seconds and its chat stays in the original app.
  - Given an agent at work, when it runs `careerbrew work agent event <agent> "<what it did>" [--status running|done|failed] [--project <name>] [--url <link>] [--run <id>]`, then one row is stored under `work/` (encrypted), `/api/changes` moves at once, and the event log gets the status only (tests: `test_one_event_moves_the_change_version_at_once_so_live_views_refetch`, `test_events_are_encrypted_at_rest_and_the_event_log_gets_the_status_only`).
  - Given an open Work view, when an agent reports a step, then Agent activity shows it within 10 s with no reload, in its project's group, with the event's title as a link, and `--status done` ends the run (tests: `web/e2e/agents.spec.ts`, `test_the_view_groups_runs_by_project_each_with_its_last_event_and_link`, `web/src/agents.test.tsx`).
  - Given a run whose last event is `running` and older than `agent_quiet_minutes` (default 60), when Work shows it, then it is `quiet`, never running forever; a `running` event after `done` starts the run again; one agent's parallel jobs keep apart by `--run` (tests: `test_a_running_run_that_goes_silent_shows_as_quiet_and_a_new_running_event_restarts_a_finished_run`, `test_parallel_runs_of_one_agent_keep_apart_by_run_id`).
  - Given a bad agent name, status, empty or over-200-character title, or a link that is not http(s), when an agent reports it, then it is refused with the fix, names the story, and writes nothing (tests: `test_bad_input_is_refused_names_the_fix_and_writes_nothing`, `test_a_bad_event_from_the_cli_names_the_story`).
  - Given an agent runs `work agent show`, when it reads the runs, then it sees counts, states, agents, and projects, never titles or links (test: `test_the_cli_reports_one_step_and_prints_titles_only_where_business_data_may_show`); rows older than `agent_keep_days` (default 7) are never shown and are dropped at the next write (test: `test_rows_older_than_agent_keep_days_are_dropped_and_never_shown`).
- **Metric**: seconds from an agent's `work agent event` to the row on an open Work view. **Target**: under 10.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Work

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-91-agent-activity.sh` | `work.agent.event` |

## US-94: Run my work day from one plan, with a row per step and one page

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** the work day's steps and their results on Today, **so that** I see what is done, blocked and waiting for me.
- **Acceptance criteria**:
  - Given a day run with a blocked step, when I open the Today tab of the panel, then the question for me is above the tasks and finished steps fold into history.
  - Given the `work_steps` setting and a plugin manifest with `work_steps:`, when I run `careerbrew day run --json`, then the plan lists careerbrew's steps, then mine, then the plugin's, each with where it came from, and a waiting row per step; a name declared earlier keeps its place (test: `test_the_plan_is_careerbrew_then_settings_then_plugins_first_declaration_wins`).
  - Given a step of today's plan, when `careerbrew day update <step> --status done --summary <line>` runs, then that row changes and the others stay; parallel updates never lose a row (tests: `test_update_writes_one_row_and_refuses_bad_input`, `test_parallel_updates_never_lose_a_row`).
  - Given a step not in the plan, a bad status, a non-http link, or a summary over 200 characters, when I update it, then it is refused and names the story (tests: `test_update_writes_one_row_and_refuses_bad_input`, `test_errors_name_the_story`).
  - Given rows with summaries and asks, when `careerbrew day render` runs, then the page shows done rows, blocked rows as blockers, and asks and waiting steps as next actions, with the row text on the page only, never in the agent summary or `day run --json` for an agent (tests: `test_the_page_puts_row_text_in_detail_only`, `test_day_run_json_hides_row_text_from_an_agent`).
  - Given a step with `teams` or `oncall: true` whose need is not met, or an on-call schedule that cannot be read, when `careerbrew day run` builds the plan, then the step is left out and one line says why (tests: `a_step_of_another_team_is_skipped_with_one_line`, `an_on_call_step_runs_only_when_the_check_says_so`).
  - Given `check: pagerduty` in `oncall.yaml` and a PagerDuty connector, then careerbrew reads the schedule itself and reads environment tokens on every check. Other connectors keep a successful answer for 5 minutes (tests: `pagerduty_reads_the_environment_token_on_each_check`, `pagerduty_keeps_a_non_environment_answer_for_five_minutes`, `an_unread_pagerduty_schedule_skips_with_one_line_and_is_not_kept`).
  - Given a data folder that refuses a write, as in an agent sandbox, when a `careerbrew day` command cannot finish, then one line names that cause and what to do. A refusal keeps exit code 64 (test: `a_day_command_names_a_data_folder_it_cannot_write`).
  - Given the setting `work_scope` (`own` by default), then the plan's session contract says whose items a session may act on (test: `day_run_puts_the_work_scope_into_the_session_contract`).
- **Metric**: work days whose `/work` run ends with a rendered page. **Target**: every work day `/work` runs.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (Actions lists `day run`, `day update`, and `day render`; the Work day view is issue #273)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-94-work-day.sh` | `workday.update` |

## US-96: My work day runs safe steps together and never lets two steps share a browser, a draft, or a checkout

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (order of the day run)
- **As** an employee, **I want** the day run to work in stages, **so that** the panel fills with useful items before slow steps end.
- **Acceptance criteria**:
  - Given a slow stage, when the panel is open, then finished items already show on Today and the slow one is named once.
  - Given an owner-supplied work-step JSON mapping, the saved plan retains its scope, resources and dependencies while plugin steps stay bound to their own sources (test: `test_owner_mapping_resolves_and_orders_external_step`).
  - Given two steps that share a `uses` entry, when the plan is built, then they land in different stages, and the later one's `why` names the shared entry; steps whose scopes overlap split the same way (tests: `test_two_steps_that_share_a_uses_entry_land_in_different_stages`, `test_overlapping_scopes_split_and_separate_ones_share`).
  - Given an independent `longRunning` step with declared resources, it starts after careerbrew and its own dependencies without waiting for unrelated checkups; finite work sharing its resources runs first, with the reason in `ready_when` and `why` (tests: `test_an_independent_long_running_step_starts_early_when_declared_first`, `test_long_loop_waits_for_finite_work_with_the_same_resource_and_explains_it`).
  - Given unrelated running work, `day check --json` lists a successor as ready once its own dependencies are done or blocked; failed dependencies keep it waiting. A ready batch never shares a named resource, overlapping scope, or unknown scope with running work (issue #308, `crates/cbcli/tests/common/dispatch.rs`).
  - Given an `operatorTurn` quick dispatcher, `day run --json` marks `operator_turn`, lists it in `start_of_day.operator_turn`, and defaults its timeout to 3 minutes. The skill runs it inline in the owner's initial turn before background waits; invalid booleans, long-running dispatchers, and background prerequisites are refused with repair guidance (issue #310, `crates/cbcli/tests/common/dispatch.rs`).
  - Given a step that runs alone, declared before an `operatorTurn` dispatcher, when the plan is built, then the dispatcher waits for it (#255).
  - Given a step with `after`, when the plan is built, then it runs in a later stage than each step it names; a loop, or a step after a long-running one, is refused, and `day run` and `day update` name the story instead of writing a row (tests: `test_after_orders_stages_even_against_declared_order`, `test_impossible_orders_are_refused`, `test_day_update_names_the_story_when_the_steps_cannot_be_staged`).
  - Given a step that declares neither `scope` nor `uses` (every `work_steps` setting entry), when the plan is built, then it runs alone in its declared place, as in US-94 (tests: `test_a_step_that_declares_nothing_runs_alone_in_its_place`, `test_undeclared_steps_keep_the_us94_order_one_stage_each`).
  - Given any plan, when I run `careerbrew day run --json`, then each step shows its `stage` and `why`, and `stages` lists the steps of each stage (test: `test_the_plan_json_shows_each_steps_stage_and_why`).
  - Given a step that handled a checkout or PR (`careerbrew day update <step> --handled checkout:<path>`), when a later step reads the plan or claims the same item, then `handled` names the owner and a second claim is refused (test: `test_one_step_owns_a_checkout_or_pr_per_day`).
  - Given a project source another step checked after the stale list was read, when a refresh reaches it, then it is skipped, not read again (test: `test_refresh_skips_a_source_another_step_checked_since_the_list_was_read`).
- **Metric**: stages in the plan for a day of declared steps, against one stage per step. **Target**: the 6-step sample day runs in 4 stages, and no stage holds two steps that share a `uses` entry.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (Actions lists `day run` and `day update`, which takes `--handled`)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-96-work-day-stages.sh` | `workday.update` |
## US-100: My work-day dashboard tells the truth: done is proven, a hung step is retried once, and blocked differs from failed

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** blocked and failed work told apart and checked, **so that** I act only on what really needs me.
- **Acceptance criteria**:
  - Given a step that reports done without proof, when I open the Today tab of the panel, then it is not shown as done, and blocked items read differently from failed ones.
  - Given a step that declares `verify:`, when the runner marks it done, then the row is done only when the command exits 0; otherwise it is failed with class `tool`, and the command's output is never printed or stored (tests: `test_a_step_whose_verify_exits_non_zero_is_failed`, `test_a_step_whose_verify_passes_is_done`, `test_a_verify_that_hangs_fails_with_a_timeout`).
  - Given a running step past its `timeout:` (or the `work_step_timeout` setting), when `careerbrew day check` runs, then the row goes back to waiting for one retry, and after the retry also times out it is failed with class `tool` and a next action (tests: `test_a_step_past_its_timeout_is_retried_once_then_failed`, `test_the_default_timeout_is_a_setting`).
  - Given a runner that crashed mid-step, when the next pass reads the plan, then the step's running row, written at step start, shows `overdue` (test: `test_the_default_timeout_is_a_setting`).
  - Given an update to blocked without `--needs-you`, or to failed without `--error-class`, when it runs, then it is refused and writes nothing; each accepted row carries a next action (tests: `test_a_blocked_row_without_a_question_record_is_refused`, `test_a_failed_row_needs_an_error_class`).
  - Given a day with a blocked and a failed row, when the page is rendered, then it counts them apart and names the failed row's class (test: `test_the_page_tells_blocked_from_failed`).
- **Metric**: rows marked done whose verify fails, and running rows past their timeout that no pass flags. **Target**: 0 of each in the US-100 sample day.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (Actions lists `day update`, which takes `--error-class`, and `day check`)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-100-work-day-truth.sh` | `workday.verify` |

## US-102: My work day starts on fresh checkouts, with the shell traps named and one sign-in ask

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** to start the day from one panel action, **so that** one tap prepares everything.
- **Acceptance criteria**:
  - Given the day has already started, when I press start in the panel again, then no second run, panel or browser sign-in question appears.
  - Given `careerbrew day run --json`, then the plan starts with `start_of_day` (the `careerbrew day start` command, its rule, the checkouts it refreshes, the watch list, the shell traps reference, the sign-in state, and today's questions), and each step lists its resolved `source` path and commit (tests: `test_the_plan_json_starts_with_the_refresh_and_preflight`, `test_the_plan_lists_each_steps_source_and_commit_and_watches_one_checkout_per_remote`).
  - A scheduled plugin can run `careerbrew day active` to check today's start, the elapsed window and the end record (#416, `crates/cbcli/tests/day_active.rs`).
  - Given a checkout behind its upstream, when `careerbrew day start` runs, then it is fast-forwarded before any step starts; a checkout with local commits, a diverged branch, no upstream, or a detached HEAD is reported and never touched, and a checkout whose local changes the upstream commits would overwrite is reported as `local changes` and left as it is (tests: `test_a_behind_checkout_is_fast_forwarded_before_stage_1`, `test_local_work_and_a_diverged_branch_are_reported_and_never_touched`).
  - Given a checkout with uncommitted edits that is behind its upstream, when `careerbrew day start` runs, then it fetches first and reports the real `behind` count; when the upstream commits miss every edited file it fast-forwards, keeps the edits, and reports `fast-forwarded (local changes kept)`; when they would overwrite an edit it reports `local changes` (issue #225; tests: `crates/cbcli/tests/refresh_checkouts.rs`).
  - Given a pull-only or corporate checkout, when `careerbrew day handoff add lessons <text> --skill <name>` saves a skill lesson, then the line goes to the encrypted `lessons/<name>.md` in the private store, the answer names that file, and the tracked `LESSONS.md` is untouched, so the checkout stays clean for `careerbrew privacy scan` and `careerbrew machine ready`; a personal checkout that can push gets the line in the tracked file (issues #225 and #1205; tests: `a_pull_only_checkout_stays_clean_after_three_lessons`, `a_corporate_checkout_keeps_the_lesson_private`, `a_checkout_with_push_rights_gets_the_line_once_above_the_peer_rules`, `an_unknown_skill_or_another_section_saves_nothing`; eval: `work-day-lesson-on-pull-only-checkout`).
  - Given two folders with one remote (a dev checkout and a managed clone a step's skill links into), then both are refreshed, the clone is a `duplicate_of` the dev checkout, and only the dev checkout is watched; the remote URL is never shown (test: `test_the_plan_lists_each_steps_source_and_commit_and_watches_one_checkout_per_remote`).
  - Given a successful update-only refresh in the last 30 minutes and unchanged clean checkouts, a second start reports its age and skips fetches and repairs. A forced start checks upstream immediately.
  - Given `careerbrew day start --gate` (run alone, before the other steps), then clean checkouts on their default branch under the `work_gate_root` folder fast-forward; dirty, ahead, detached and off-branch ones, and ones whose default branch is unknown, are only fetched and reported; an ignored local file is never overwritten; the sync and what it started stop at the limit; the `work_gate_sync` command runs; and the last work day is printed with its handoffs and the memory files changed since. Each part stops at `work_gate_seconds` (default 120), a failed part is named and written to `out/day-gate/fixes-<day>.md`, and the command still exits 0. The health check names a `careerbrew --version` that takes more than 5 seconds or fails, and a failing `work_gate_status` command (same time limit as the sync) in the same fixes file, by exit code or time limit only, never the command's output; `careerbrew day run --json` holds the file's path under `fixes` only when it exists. With no setting it does only the recall and the launcher check. It never deletes, resets or switches anything (issue #54; tests: `crates/cbcli/tests/day_start_gate.rs`).
  - Given stale source checkouts, when `careerbrew day start --update-only --json` runs before the plan, then clean checkouts fast-forward, dependencies and the launcher are repaired, installed plugins and configured agent commands refresh, and changed instruction paths tell the agent what to re-read; a dirty source whose edits the update would overwrite, or a diverged source, is preserved and reported (issue #330; tests: `crates/cbcli/tests/step_map_update.rs` and `crates/cbcli/tests/day_plugin.rs`).
  - Given a pull that changes what the web pages are built from, then one refresh serves the new pages and the next builds nothing; missing or cut pages are built again; a failed build keeps the old pages, is reported as the `web pages` repair, and does not stop the day (issue #1742; tests: `crates/cbcli/tests/web_build.rs`).
  - Given an active virtual environment, the agent commands repair runs `agentbrew sync` without `VIRTUAL_ENV` or its `bin` directory on `PATH`. The other repairs keep their environment (issue #1139; tests: `day_start_update_only_isolates_agentbrew_environment` and `tests/e2e/us-102-work-day-start.sh`).
  - Given a failed repair (for example `agentbrew sync` exits 1), then its `repairs` entry carries a `detail`: the exit code and the last 3 non-empty output lines, with escapes and control characters removed, each line cut to 200 characters, the home folder shown as `~`, and checkout paths redacted as in the rest of the report. A repair that times out or cannot start says so. Passing repairs carry no `detail`. The text form prints the detail under the failed check. The native fast path prints the same bytes (issue #1137; tests: `crates/cbcli/tests/startup_checks.rs` and `day_start_update_only_reports_failed_repair_output`).
  - Given a repair that locks the data folder (`plugin refresh`), when an update runs, then it finishes: updates lock their own `.update.lock` file in the data folder (issue #1949; tests: `day_start_update_only_lets_a_repair_child_lock_the_data_folder`, `two_updates_do_not_run_at_once` and `crates/cbcli/tests/step_map_update.rs`).
  - Given an old installed /work, a broken path outside a code block, a legacy Agentfile step absent from the plan, or a missing planned step file, then the start preflight names the failed check and its safe repair without removing owner edits (issue #305; tests: `workflow_rows_check_the_selected_command_and_installed_copies`).
  - Given an instruction path with a placeholder (`~/.cache/<plugin>/fixes-<day>.json`) or a path named only as a fallback ("when no such skill is installed, read ~/.claude/commands/<name>.md"), then `command-paths` does not block the day: the placeholder path is skipped and the fallback path adds "N optional path(s) not found" to its value (issue #933; tests: `command_paths_in_the_default_work_source`).
  - Given the preflight, then nonblocking shell, sed, available `python3`, and push-guard advice is a warning; missing `python3` and failed MCP or workflow checks remain failures. It names the shell, the sed flavor, the bash version, `python3`, and the push guard, each with its safe form, and every step loads one shared traps reference (`skills/careerbrew-work-day/shell-traps.md`); a step `verify` that starts with bare `python3` is refused (tests: `test_the_preflight_names_each_trap_and_its_safe_form`, `test_a_verify_with_a_bare_python_is_refused`).
  - Given a browser step and a blank `work_signin_probe`, native `day start` reports `no probe` and asks no sign-in question (#710).
  - Given steps that use a `browser:<name>` and a `work_signin_probe` that fails, when the day starts, then the day has one question record, operator-turn browser dispatchers stay blocked until sign-in succeeds, other browser steps (and steps `after` them) run after independent work, and the page asks it first; once the probe passes, the plan is as declared (tests: `test_a_failed_signin_probe_yields_one_question_and_moves_signin_steps_later`, `test_no_probe_and_no_signin_steps_ask_nothing`).
  - Given recorded session cron jobs, then the preflight warns when the host reports an active goal hook, and reports the hook state as unknown when the host supplies no fact (#339).
  - Given a Claude connector whose launchd GitHub credential is empty or differs from the gh login, `day start --fix` refuses without explicit `--yes`; an approved repair preserves a symlink target, permissions and other settings, stays idempotent, and is reachable through the same confirmed Actions handler (`crates/cbcli/tests/map_c_mcp_repair.rs` and `crates/cbcli/tests/map_c_mcp_cases.rs`, US-102 rehearsal). Withdrawing confirmation in the generated form leaves the synthetic settings unchanged; an approved browser request writes once and its repeat changes nothing (`web/e2e/mcp-repair.spec.ts`). Live authentication is verified separately after host reconnect.
- **Metric**: checkouts still behind their upstream when stage 1 starts, and sign-in questions per day. **Target**: 0 behind (checkouts with local work aside) and at most 1 sign-in question in the US-102 sample day.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: Actions
- **Web controls**: The `day.start` repair form is in Actions. Setup also lists the existing `work_checkouts` and `work_signin_probe` settings.

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-102-work-day-start.sh` | `workday.start` |

## US-104: Every work-day question is a record, rechecked before the one batched ask

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** every question from a run saved in one place on Today, **so that** nothing waits in a chat I will not reread.
- **Acceptance criteria**:
  - Given an unanswered question, when I open the Today tab of the panel, then it is listed with its age above the tasks and answering it happens in the original session.
  - Given a step's question, when the agent runs `careerbrew day question add <step> "<ask>" --option ... --pick ... --recheck ...`, then a record `{id, step, text, options, pick, createdAt, recheck}` is kept encrypted in the day's status file; the same ask twice is one record that keeps its first age; a pick that is not an option, a recheck a shell could not split, and a step outside today's plan other than `plan` are refused (tests: `test_a_question_is_a_record_stored_encrypted_with_the_days_work_data`, `test_the_same_question_twice_is_one_record_and_keeps_its_first_age`, `test_bad_records_are_refused_with_the_fix`).
  - Given open questions, `day question due --json` rechecks and returns one batch per local window starting at 09:00 and 16:00, including earlier days. New questions after a batch wait. Two chats share one delivery. Closed questions use no slot. Supply a suggested answer for each `needs_pick`.
  - Given `--urgent leak`, show it immediately. For `--urgent main-broken`, show it after more than 60 minutes unless its check says that it is repaired. Repeat open urgent items in each new window without spending the normal slot. With `CAREERBREW_WORK_LEGACY=1`, return all open asks each time.
  - Given two sessions proposing the same action, the second receives the first question ID. A new ask needs a recheck. An ask closed today or already complete at add time is refused. The final-text check requires an open match and a successful recheck. An HTTPS question needs a live evidence stamp within 15 minutes.
  - Given open records, when `careerbrew day question recheck` runs, then each command recheck runs without a shell and its output is never read (exit 0 keeps the item, any other exit drops it), a link is left to the agent, except a pull request link on the configured GitHub connector (#118), and the ask lists the rest with their age and the dropped ones with theirs (tests: `test_the_ask_drops_a_record_whose_recheck_says_closed_and_shows_each_age`, `test_a_recheck_command_runs_without_a_shell_and_its_output_is_never_read`).
  - Given a question from a plugin's step, then its recheck command runs only when the plugin was added with `--allow-exec`; otherwise the item stays in the ask as `unknown`, with that fix (test: `test_a_plugin_recheck_runs_only_when_the_plugin_may_run_commands`).
  - Given an answered question, when the day starts or ends, then it closes and says why; a recheck that cannot start or runs too long leaves it open (test: `the_start_and_the_end_of_the_day_close_answered_questions`).
  - Given a recheck command that no command saved on this machine, then it does not run (test: `a_command_that_no_command_saved_here_does_not_run`).
  - Given saved checks with no yes on this machine (saved before the update, or on another machine), then the day start and end say once how many wait, and `day question recheck` at a terminal runs them only after a typed `yes` (tests: `a_person_approves_the_checks_from_before_the_update`, `a_question_from_another_machine_runs_only_after_a_yes`).
  - Given rechecks that take too long, then the start or the end stops them at one limit of 20 seconds with their child processes, and says which questions it did not check (tests: `the_day_end_stops_its_checks_at_one_time_limit`, `the_time_limit_ends_the_children_of_a_command_too`).
  - Given a refused add, or an imported question with another command, then nothing approves that command (tests: `a_refused_add_leaves_no_approval`, `an_imported_question_with_another_command_stays_open`).
  - Given a day end that hands over, then no recheck runs first (test: `a_day_end_that_hands_over_runs_no_recheck`).
  - Given a running session loop, then `work session ask <loop id>` saves its question as a session's (test: `a_running_session_loop_adds_its_question_as_a_session_does`).
  - Given `batched_ask_cap`, then the batched ask shows at most that many, the blocking and then the oldest first; a person at a terminal may leave the recheck out (tests: `the_capped_ask_shows_the_blocking_and_then_the_oldest_questions`, `only_a_person_at_a_terminal_leaves_out_the_recheck`).
  - Given a blocked row's `--needs-you` and a failed sign-in probe, then each is a record in the same store, and clearing the row's ask or a passing probe closes it; every writer of the day file keeps the keys it does not own (tests: `test_a_blocked_row_is_a_question_record_and_clearing_it_closes_it`, `test_the_signin_question_lives_in_the_question_store`, `test_every_writer_of_the_day_file_keeps_the_keys_it_does_not_own`).
  - Given an open record at the end of the day, then the next morning's list and recheck show it, and it closes in its own day's file; the handoff points at the open questions (test: `test_an_open_question_carries_to_the_next_morning_and_closes_in_its_own_day`).
  - Given the day plan and the work-day skill, then both say a step never asks the user itself and name `day question add` and `day question due` for the 09:00 and 16:00 batches; the page lists each saved question with its age, its text in the detail only; question text shows only when business data may show (tests: `test_the_step_contract_says_return_questions_never_ask`, `test_the_page_lists_each_open_question_with_its_age`, `test_text_shows_only_when_business_data_may_show`).
- **Metric**: closed items asked in the batched ask, and items asked without an age. **Target**: 0 and 0 in the US-104 sample day.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (Actions lists `day question add`, `list`, `recheck`, and `close`; `recheck` asks to confirm)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-104-question-records.sh` | `workday.recheck` |

## US-105: My work day shows how long each step took, flags a slow one, and keeps a record across days

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** step durations kept in history, **so that** I can see what makes my day run slow.
- **Acceptance criteria**:
  - Given a finished day, when I open its report from Menu > History in the panel, then each step shows its duration and no row text is exported.
  - Given a step marked running and later done, blocked, or failed, then its row has `ended` and `seconds` (from the `started` stamp of #259); a new start clears them, a summary-only update keeps them, and a step that never ran has an end but no duration (tests: `test_a_finished_step_records_its_end_and_duration`, `test_a_summary_update_after_done_keeps_the_duration`, `test_a_step_that_never_ran_has_an_end_but_no_duration`, `test_a_timed_out_step_is_recorded_as_failed`).
  - Given finished steps on several days, then `day/work-history.json` (encrypted) keeps each step's final status and duration per day, no row text, and only the last 120 days; a history file nobody can read never breaks the day (tests: `test_the_history_keeps_duration_and_final_status_per_step_per_day`, `test_the_history_keeps_a_bounded_number_of_days`, `test_a_corrupt_history_never_breaks_the_work_day`).
  - Given a step whose done runs on 3 or more earlier days have a median, when it takes more than `work_slow_percent` (200) percent of it, then its row is `slow`; with fewer earlier runs, no flag (tests: `test_a_slow_step_is_flagged_against_its_median`, `test_no_flag_before_enough_history`).
  - Given a finished day, when `careerbrew day render` runs, then `careerbrew report latest` lists it with each step's duration, the slow count, and the total time, and no row text (tests: `test_a_finished_day_is_listed_by_report_latest`, `test_the_page_without_history_still_renders`).
  - Given team work days, history uses the previous scheduled workday for the PM lock. A personal schedule overrides the team schedule (#1248).
  - Given `careerbrew day history [--days N] [--json]`, then it lists each step's runs, done, blocked, failed, and median, the step that fails most first, and each day's totals; an agent sees a plugin's step as `plugin:<name> step <n>` (tests: `test_day_history_answers_how_the_week_went`, `test_day_history_hides_plugin_step_names_from_agents`).
- **Metric**: ended rows without a duration although they started, and slow steps the page does not flag. **Target**: 0 of each in the US-105 sample week.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (Actions lists `day history`; Setup lists `work_slow_percent`; the Reports view shows the work-day page)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-105-work-day-timing.sh` | `workday.update` |

## US-93: A prep project is done only when I am ready for the event

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Practice
- **As** a candidate, **I want** my prep gates beside practice, **so that** I know whether I am ready for the event day.
- **Acceptance criteria**:
  - Given an open gate, when I open the Practice tab of the panel, then the project reads ready or not ready and the first open gate is the next action.
  - Given `work project add <name> --kind prep [--event-on YYYY-MM-DDTHH:MM]`, when it is added, then it has four open gates (tool, links, questions, quiz), each with the command that closes it; a plain project has none, and a bad kind or day, or an event day on a plain project, is refused with the fix (tests: `test_a_prep_project_starts_with_four_open_gates_and_a_plain_project_has_none`, `test_kind_and_event_day_are_checked_and_set_can_change_them`).
  - Given a prep project, when I run `work project gate <name> tool|questions`, `work project gate <name> links <ref>...` for each source I read, and `work project quiz <name> --asked N --missed K`, then each gate passes on its own fact: links only when I marked every source but the memory file read (a `check` stamp, which the watcher also sets, does not count), quiz only when the latest quiz had no miss; the quiz is never marked by hand, an unknown link is refused, and `--undo` opens a gate again (tests: `test_the_project_is_ready_only_when_all_four_gates_pass`, `test_a_check_stamp_is_not_the_owner_reading_a_link`, `test_links_name_each_ref_and_an_unknown_ref_is_refused`, `test_gates_are_refused_on_a_plain_project_and_the_quiz_is_not_marked_by_hand`).
  - Given a quiz with misses, when I store the next quiz, then it must ask at least that many questions (each miss again), the gate stays open until a quiz comes back clean, and only counts are stored: time, asked, missed, never a question or an answer (tests: `test_misses_keep_the_quiz_gate_open_until_a_re_quiz_of_every_miss_is_clean`, `test_the_quiz_result_is_content_free`).
  - Given open gates, when I run `work project archive <name>`, then it is refused and names the open gates and the next fix; `--force` archives it when the event was cancelled (tests: `test_the_project_is_ready_only_when_all_four_gates_pass`, `test_a_cancelled_event_can_still_be_archived_with_force`).
  - Prediction for #821 (US-93). Run `scripts/check.sh` in hosted CI. Expect zero prep blocks ending after the start, zero stale suggestions and four available gates on the prior workday. If any count misses, revisit the shared time limit before changing task priority.
  - Given an event, plan open gates first on the prior workday (Friday for Monday). Also allow same-day prep when the local start time is known and the whole gate fits before it. Day and week plans name the project without links. `day next` rechecks the time even with a saved plan. Gates stay out of PM updates (tests: `test_the_event_day_plan_starts_with_the_open_gates_and_other_days_do_not`, `test_the_next_step_is_an_open_gate_before_any_task`, `test_a_monday_event_gets_its_gates_on_the_workday_before`, `test_the_next_step_skips_a_gate_that_does_not_fit_before_the_next_meeting`, `test_gate_blocks_stay_out_of_the_pm_update`).
  - Given the Work view, when a watched project is a prep project, then its card shows "Ready" or "Not ready", the gates passed, the event day, and each open gate with its command (test: `web/src/views.test.tsx`).
- **Metric**: prep projects archived with an open gate and no `--force`. **Target**: 0.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Work

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-93-prep-readiness.sh` | `work.prep` |

## US-95: My standup carries only real updates, each backed by a check made right before it

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** standup rows only when proof backs them, **so that** I never say something untrue.
- **Acceptance criteria**:
  - Given a row whose proof failed, when I open the standup from the Today tab of the panel, then the row is absent and proofs open under each shown row.
  - Given rows passed with `work standup --rows`, when the report builds, then a row shows only when it has an update in the window (my work matched it, an agent passed an action or a talking point for it, or its live proof passed); a row with no update is hidden, mine too and one done before the window, and the page, the view, and the command say how many in one line ("2 rows with no update hidden") (issue #271; tests: `test_a_row_with_no_update_is_hidden_yours_too_and_one_done_before_the_window`, `test_an_agent_talking_point_or_extra_action_is_an_update`).
  - Given an agent passes `work standup --proof <file|->` (`{row title: {verdict, proofs: [{source, url, checked_at, quote}], reason}}`), when the report builds, then a row shows only when its verdict is `pass`, it has at least one proof, every proof has a source, an http(s) URL, and a quote, and every `checked_at` is after the window start, no older than `standup_proof_minutes` (default 60) before the build, and not in the future; the gate runs at every build, so a proof goes stale with time; a bad file names the fix and writes nothing (tests: `test_with_proofs_only_rows_that_pass_a_fresh_check_show_with_each_proof_link`, `test_a_row_that_fails_the_check_stays_off_the_page_and_says_why`, `test_a_proof_goes_stale_as_time_passes_and_the_limit_is_a_setting`, `test_a_bad_proof_file_is_refused_names_the_fix_and_writes_nothing`).
  - Given proofs, when I open the page or the Standup view, then each proof link is listed under its row ("Checked <when> in <source>: <quote>"); a failed row and its reason never reach the page or the view: the command prints `failed row N: <reasons>`, and the row's title and the agent's reason only with `--show` to my terminal; the proofs are kept encrypted for the current standup window only (tests: `test_cli_prints_failed_rows_with_reasons_but_titles_only_with_show`, `test_the_web_view_never_carries_failed_rows`, `test_proofs_are_kept_encrypted_for_this_window_only`).
  - Given a plugin that publishes on a schedule, when no row passed its check, then `--rows []` clears the rows and the page and the view say "No row passed the proof check"; the report window line says when the rows were last passed ("updated 09:40", with the day when it was not today) (tests: `test_an_empty_row_list_clears_the_rows_and_the_page_says_no_row_passed`, `test_the_report_says_when_the_rows_were_last_passed`).
  - Given the work-companion skill builds a standup, when it has talking points, then before the build it collects live proofs in this run (GitHub, chat, the tracker) and a fresh-context subagent grades each row claim by claim against those proofs only, then it passes them with `--proof` (eval: `work-companion-standup-judges-rows-against-live-proofs`).
- **Metric**: rows on the page with no update, a failed check, or a stale proof, in the US-95 fixture (`us-95-standup-proofs.sh`). **Target**: 0, with 1 of 1 freshly proved rows shown with its proof link.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Standup

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-95-standup-proofs.sh` | `work.standup`, `work.standup.notes` |
| web app view | `web/e2e/standup.spec.ts` (run by `tests/e2e/us-35-web-app.sh`) | `web.api` |

## US-97: Run the live work feed in core, with my company's sources plugged in

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (background feed)
- **As** an employee, **I want** live events to flow into the panel without extra pages, **so that** I hear about changes while I work.
- **Acceptance criteria**:
  - Given a new live event, when it needs me, then it appears once on the Today tab of the panel, and otherwise it stays in history.
  - Given a source config (`work live start --sources <file>`, no plugin), when I start the feed, then it lists each source with its kind, required flag, adapter, and cursor; a bad source (kind, name, missing inbox or connector, unknown key) is refused with the fix and saves nothing; pull hosts and channels show only where business data may show (tests: `test_a_bad_source_names_the_fix_and_saves_nothing`, `test_the_fixture_runs_without_a_plugin`).
  - Given a running feed, when a cycle runs, then it stores each fresh raw reply as returned, triages it by the feed's rules, gives each stored event one verdict (answer, done, read, skip, evidence, log, personal), and lists next actions; only my own non-personal evidence reaches the PM draft (tests: `test_each_stored_event_gets_one_verdict_by_the_rules`, `test_the_pm_rule_needs_your_own_non_personal_evidence`).
  - Given a required source with no healthy acquisition (none saved, invalid, beyond its inclusive limit, or an adapter error), when the cycle ends, then `not_stored` names it, the cycle fails (exit 1), cursors move only for sources that stored, and an empty supported reply counts as a quiet source. An unchanged validated reply within its acquisition limit passes without a new pull/store, cursor movement, followup or age renewal (tests: `test_408_02_fresh_unchanged_input_has_no_false_failure`, `test_408_03_exact_deadline_is_inclusive_without_renewal`, `test_408_04_expired_validation_cannot_be_renewed_by_poll`, `test_a_cycle_that_stores_only_chat_returns_not_stored_with_the_other_required_source`, `test_a_stale_inbox_is_not_a_fresh_pull`, `test_every_required_source_stored_passes_and_a_quiet_reply_counts_as_stored`, `test_cursors_move_only_for_sources_that_stored`, `test_a_broken_inbox_fails_only_its_source_and_names_the_fix`, `test_a_connector_source_that_is_not_connected_fails_its_source`).
  - Given a cycle already running, when a second one starts, then it fails at once; given a stopped feed, then a cycle is refused and the cursors are kept (tests: `test_one_cycle_at_a_time`, `test_stop_refuses_cycles_and_keeps_cursors`).
  - Given a plugin with `live: {sources, team}`, when it is installed, then its sources join (the owner's source of the same name wins) and its roster marks teammates' events, read only; the manifest refuses a live file outside the plugin (tests: `test_a_plugin_supplies_only_its_sources_and_roster`, `test_the_manifest_checks_live_files`).
  - Given any cycle, then the cycle record, the state, and the event log hold ids and counts only, never message text (test: `test_the_cycle_record_holds_no_message_text`).
  - Given complete current direct coverage, status reports healthy direct mode with adapters stopped. A later running adapter required failure overrides old direct success; only newer complete validation restores health. Missing, ambiguous or reversed clocks cannot certify health. `/api/feed/health` reads state only and returns fixed repair commands (#406, `map_406.rs`).
- **Metric**: fresh unchanged cycle/loop false failures and stale/invalid required accepts. **Target**: 0 for each.
- **Skill**: `skills/careerbrew-live-feed`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-97-live-feed.sh` | `work.live.cycle` |

## US-98: A reply draft fits the thread's newest state and is saved safely

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** reply drafts attached to the ask they answer, **so that** replying takes one look and one paste.
- **Acceptance criteria**:
  - Given a prepared reply, when I open its ask on the Today tab of the panel, then I can copy it, and the panel never sends it.
  - Given a thread whose newest message says a deploy or release started, when `careerbrew draft fit --thread <file> --draft <file>` runs, then the result is an approve or ack draft, never a change request; a draft that already approves is kept; with `--major "<one line>"` it is a stop with that one-line reason; a planned or asked-about deploy, or one rolled back since, is not a started one (tests: `test_a_thread_whose_newest_message_says_a_deploy_started_yields_an_ack_not_a_change_request`, `test_an_approving_draft_is_kept_after_a_deploy_started`, `test_a_major_issue_stops_the_release_in_one_line_and_a_long_reason_is_refused`, `test_a_planned_or_asked_about_deploy_is_not_a_started_one`, `test_a_rollback_after_the_start_ends_it_and_a_new_start_counts_again`).
  - Given a newest message that is a small acknowledgement (a one-word thanks, "ok", "done"), when the draft is fit, then it is an emoji suggestion, not a text draft (tests: `test_a_one_word_thanks_yields_an_emoji_suggestion`, `test_a_small_ack_draft_becomes_an_emoji_and_a_long_message_is_not_small`).
  - Given a draft written against an older message (`--seen <ts>`), when it is fit, then the result counts the newer messages and judges the newest state (test: `test_the_newest_message_decides_and_an_older_draft_is_stale`).
  - Given a draft, when `careerbrew draft replace <target> --file <file>` runs, then it clears the old draft, checks it is gone, saves, reads it back, and fails (exit 1) on a mismatch; `careerbrew draft check --sent <file> --read-back <file>` does the same comparison for a draft saved in a chat tool (tests: `test_a_read_back_mismatch_fails_the_save`, `test_an_old_draft_that_survives_clearing_fails_before_saving`, `test_cli_check_fails_on_a_mismatch_and_errors_name_the_story`).
  - Given two steps that write one target, when they save at once, then one waits and a second writer is refused after the wait with the `uses: slack-draft:<target>` fix; the work-day runner keeps such steps in different stages (issue #258) (tests: `test_a_second_writer_of_one_target_waits_then_is_refused_with_the_uses_fix`, `test_parallel_replaces_of_one_target_never_interleave`).
  - Given thread and draft text, when any draft command runs, then neither reaches stdout or the event log, and the saved draft is encrypted at rest (test: `test_cli_fit_and_replace_print_no_thread_or_draft_text`).
  - Given an access ask (a missing permission, policy, role, or group) whose topic an open thread in the owning channel already asks, when `careerbrew draft route --ask <file> --directory <file>` runs, then it links that thread instead of opening a new one; and when `careerbrew draft judge` checks a draft that mentions a non-member, sits in a channel that does not own the topic, or opens a duplicate thread, then it exits 1 with each reason (issue #314) (tests: `test_an_access_ask_with_an_existing_thread_links_it_instead_of_opening_a_new_one`, `test_a_draft_that_mentions_a_non_member_fails_the_judge_step`).
  - Given a fresh judge's seven scores (`tag`, `ask`, `facts`, `voice`, `links`, `value`, `duplicate`), when `careerbrew draft judge ... --scores` runs, then a score under 4 fails and needs `--rewrite <file>`, and a PASS is saved for that exact text; in an agent host, `draft replace` and `draft check` refuse any other text in one line; a person's hand edit is never stopped, and `--yes` passes for a person at a terminal (issue #223) (test: `crates/cbcli/tests/draft_judge_gate.rs`).
- **Metric**: drafts that ask for changes after a release started, or that fail a read-back and still get sent. **Target**: 0.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (Actions lists `draft fit`, `draft replace`, `draft check`, `draft route`, and `draft judge` as terminal-only: they read files on your machine)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-98-reply-drafts.sh` | `draft.replace` |
| judged save | `crates/cbcli/tests/draft_judge_gate.rs` | `draft.judge` |

## US-99: Promises I make in my messages are tracked until I keep them

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** my open promises on Today when they are due, **so that** I keep my word without a separate list.
- **Acceptance criteria**:
  - Given an overdue promise, when I open the Today tab of the panel, then it is first among tasks, and Done or Not a promise removes it everywhere.
  - Given my plan for this week and a follow-up step in the same thread, the scan keeps one promise. Morning handoff lists it. The day plan counts its session before PM work and reuses it on the next pass (`us_99_promises_thread_drives_a_session_before_pm`).
  - Given my own sent message "I'll look into the timeout" in the work feed, when it is stored, then a project of kind `promise` is tracked with the promised action, the message link (a reference: never read, never stale), who it was made to (the last other person in the thread, else the channel), and a due day when one is stated ("tomorrow", "by Friday", "next week", a date); a promise on a known project is a task under it; the feed's analysis still holds no message text (tests: `test_a_sent_message_i_ll_look_into_the_timeout_creates_a_tracked_promise_with_its_link`, `test_a_first_person_future_action_is_a_promise_with_its_due_day`, `test_a_promise_on_a_known_project_is_a_task_under_it`).
  - Given someone else's message, a personal one, or text that only sounds like a promise ("let me know", "I'll be out", "I can review it" with no deadline, a question), when it is stored, then nothing is tracked (tests: `test_other_text_is_not_a_promise`, `test_only_my_own_non_personal_sent_messages_hold_promises`).
  - Given an open promise, when the handoff (`day handoff show`) or Dashboard's Commitments block is shown, then it is listed, overdue first, with its link; when I close it (`work promise done`, `dropped`, `day handoff done <name>`, or Done and Not a promise in the web app), then it leaves both at once and the next pull never tracks it again (tests: `test_closing_a_promise_removes_it_from_commitments_and_the_handoff`, `test_a_promise_is_tracked_once_and_a_closed_one_never_comes_back`, `test_handoff_done_on_a_promise_closes_it`, `web/e2e/promises.spec.ts`).
  - Given open promises, when the work-day cycle runs (`/work`), then `work promise list --json` names each one's next step (research, draft the follow-up, report status), an agent per promise works it in parallel, and `work promise step` records each step (test: `test_the_cycle_steps_research_draft_status_and_an_overdue_promise_comes_first`).
  - Given an agent without the business-read policy, when it lists promises or the handoff, then it sees names, due days, links, and next steps, never the promised action or the person (test: `test_an_agent_sees_names_and_dates_but_no_text`).
  - Given a question I sent in chat, when I record it (`work promise add "<question>" --ask --to <who> --link <message link>`), then the brief lists it under "Waiting on others" with its age, the oldest five and a count of the rest; a draft to its thread names it first; a reply from someone else in that thread closes it on the next pull or scan, and `work promise done` or `dropped` closes it by hand (issue #119; test: `crates/cbcli/tests/step_asks.rs`).
- **Metric**: open promises past their due day. **Target**: 0 on a typical work day.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: Dashboard

| Case | Test | Log event |
|---|---|---|
| sent ask | `crates/cbcli/tests/step_asks.rs` | `work.promise` |
| happy and error | `tests/e2e/us-99-promises.sh` | `work.promise` |

## US-101: My live feed listens all day and does the follow-up work as drafts

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** links and follow-ups prepared for the asks that need them, **so that** I answer with context.
- **Acceptance criteria**:
  - Given a link that was not opened, when its ask shows on the Today tab of the panel, then it says why and offers the link without fetching a private address.
  - Given a cycle with a direct ask, when it runs, then a reply draft is saved at the ask's target through the safe save, judged on the thread's newest state (an emoji suggestion for a small ack, no text draft); a target that already holds a draft keeps it; each new event is followed up once (tests: `test_a_cycle_with_a_direct_ask_stores_a_reply_draft`, `test_a_small_ack_gets_an_emoji_suggestion_not_a_draft`, `test_a_new_event_is_followed_up_once_and_an_existing_draft_is_kept`).
  - Given a cycle with a link, when it runs, then each link of a kept event has a one-line summary or `opened: false` with the reason; links open only with `live_open_links` on (default off: the reason says so and the link stays pending for the agent); never a private or local address, a project reference, or more than 1 MB; with reading off the reason says so (tests: `test_a_cycle_with_a_link_stores_research_or_a_reason`, `test_with_reading_off_a_link_gets_a_reason_and_stays_for_the_agent`, `test_with_live_open_links_off_nothing_is_fetched`, `test_with_live_open_links_on_a_private_or_loopback_link_is_skipped`, `test_a_large_page_is_cut_at_the_size_cap`, `test_a_link_marked_as_a_project_reference_is_not_opened`, `test_an_http_protocol_error_while_reading_a_link_is_a_reason`).
  - Given a review asked of me, when the cycle runs, then review notes are drafted with the link and a checklist, never posted, and an ask already answered gets none; given a project whose source matches a link, then the event is attached to it and the change recorded, one update per project per cycle (tests: `test_a_review_asked_of_you_gets_review_notes_drafted`, `test_an_answered_ask_gets_no_review_notes`, `test_an_event_is_attached_to_its_project_and_the_change_recorded`, `test_one_project_update_per_project_per_cycle`).
  - Given my goals for today, when the cycle reports, then it has one update line per goal: what moved, other updates, and what waits on me or on whom; a past goal has no line (tests: `test_the_cycle_report_has_one_update_line_per_goal`, `test_a_past_goal_gets_no_line_and_no_goals_means_no_lines`).
  - Given any cycle, then each new event shows its class (needs you, worth knowing, noise, personal) and the action taken; nothing is sent; one bad event fails alone and the cycle is still marked (tests: `test_a_poison_event_between_two_good_ones_fails_alone_and_a_repull_adds_nothing`, `test_an_error_in_follow_up_work_never_stops_the_cycle_mark`); the owner's draft is checked under the draft's lock (test: `test_replace_if_empty_keeps_the_owners_draft_under_the_lock`); stdout to an agent and the cycle record hold no message text, and `draft show` prints a draft's text only where business data may show (tests: `test_each_new_event_gets_a_class_and_the_action_taken`, `test_the_cycle_never_sends_and_keeps_text_out_of_the_record_and_stdout`, `test_draft_show_prints_the_text_only_where_business_data_may_show`).
  - Given reviews that wait for me, when `careerbrew work review-ask waiting` runs, then each pull request has one state (never reviewed, new commits since your review, asked again, stale after 30 days), bots, my own pull requests, those outside `review_teams` or `review_scope`, and drafts and `review_skip_unless_asked` repositories that do not name me are counted and left out, and a failed read is printed as `could not read`; it only reads (test: `crates/cbcli/tests/waiting_reviews.rs`).
  - Given a draft, or a repository in `review_skip_unless_asked`, when a review request names me, then the list holds it; given an empty `review_scope`, then the list prints one `scope not set` line (tests: `drafts_and_quiet_repositories_need_your_name`, `an_empty_scope_is_said_once`).
  - Given `live_review_queue` is on (default off), when a cycle finds several review asks, then it opens one review session for the day and saves no note for a draft pull request unless a review request names me (test: `the_live_cycle_keeps_one_session_and_leaves_drafts_out`).
  - Given `live_review_queue` is on, when an ask links a pull request that is a draft (unless a review request names me), stale, closed, merged, reviewed or not read, then the cycle saves no note for it and says why (test: `only_a_waiting_link_gets_notes`).
  - Given a review request that only the chat holds, when the reviewer runs `careerbrew work review-ask waiting` that day, then the list holds it (test: `the_list_keeps_a_request_that_only_the_chat_holds`).
- **Metric**: open asks after a cycle with no reply draft, and links in kept events with neither research nor a reason. **Target**: 0.
- **Skill**: `skills/careerbrew-live-feed`
- **Web views**: none (Actions lists `draft show`)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-101-live-listening.sh` | `work.live.listen` |

Off by default (#37): with `careerbrew config set review_status_reactions on`, a recorded review ask gets your :eyes: reaction. Your posted review replaces it with :white_check_mark:, :speech_balloon: or :x:. A later review within 7 days of the ask replaces that one. An ask ends when its pull request is closed or merged, when its message is deleted, or 30 days after the ask. The reaction on the message then stays. Reactions of earlier asks in the thread are removed first, unless the 30 days end. An ask with a posted result is not checked again after 7 days, so a later close is not seen and the ask ends at 30 days (test: `crates/live/tests/reactions.rs`). A connector that the plugin policy leaves out gets no reaction. A new ask by the same person in the thread starts again. It needs the Slack scope `reactions:write`.

## US-103: One work-day watch loop runs every watch on one measured clock, and none outlives the day

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (background watch loop)
- **As** an employee, **I want** watching to continue between my looks, **so that** the panel is current when I open it.
- **Acceptance criteria**:
  - Given a stopped watch loop, when I open the panel, then Today says when data was last refreshed and how to restart, and no second loop starts.
  - Given a pass running, when another `careerbrew day loop pass` starts, then it exits at once with `skipped: previous cycle running`, runs no step, and is not measured (tests: `a_pass_that_starts_while_one_runs_is_skipped`, `each_pass_measures_itself_and_a_skipped_one_is_not_measured`).
  - Given measured passes, when the next pass is armed, then the interval is 1.2 times the median of the last 10 passes (60 s to 1 h; 300 s before the first), and the pass names its next re-arm time; `day loop pass` and `catch-up` wake an agent, so they ask for at least `work_loop_min_seconds` (default 600), while `day loop run` keeps the measured time (#57, test: `a_pass_asks_an_agent_to_wait_ten_minutes_or_the_setting`); `day loop run` waits that interval between passes and stops within 5 s of end of day (tests: `the_interval_is_1_2_times_the_median_cycle_time`, `each_pass_measures_itself_and_a_skipped_one_is_not_measured`, `the_run_loop_re_arms_itself_and_stops_at_end_of_day`).
  - Given steps with `cycle:` and `watch:` inputs (`repo:`, `feed:`, `file:`), when a pass runs, then it runs `work live cycle` when the feed runs, and each step's cycle only when an input changed (every pass without inputs), with `CAREERBREW_WATCH_PHASE=skip` and its output discarded; a plugin's cycle runs only after `--allow-exec` (tests: `a_step_runs_when_a_watched_input_changed_and_always_without_one`, `the_pass_checks_the_live_feed_and_runs_a_started_one`, `a_cycle_runs_with_its_watch_phase_off_and_a_failed_one_is_named`, `a_plugin_cycle_runs_only_after_allow_exec`).
  - Given recorded loops (the watch loop, a running live feed, and a running day watcher by themselves, a cron, monitor, agent, or session by `day loop add`), when `day loop end` runs, then careerbrew stops its own, names each other one with its stop command (use `careerbrew day loop stop --id <id>` after stopping a tool-owned loop), and exits 0 only when none is left; a loop left from an earlier day shows as stale, and careerbrew's own is replaced by today's record (tests: `end_of_day_stops_each_loop_that_careerbrew_owns`, `a_loop_left_from_an_earlier_day_is_stale_but_our_own_is_replaced`, `the_day_watcher_is_recorded_and_stopped_at_end_of_day`).
  - Given a pass with no declared coverage or a required acquisition gap, text and JSON exit 1 while retaining step outcomes and next re-arm time. A stopped adapter creates no running live-feed loop; valid direct coverage can pass without starting adapters (#406, `map_406.rs`).
  - Given a complete inventory from an approved `review_ask_cycle`, when an owned PR becomes ready, then the first pass offers a review draft, later passes keep one open question, and a verified reviewer request, review or closure drops the question (tests: `test_ready_transition_once_across_passes_and_days`, `test_missing_and_ineligible_facts_do_not_offer`, `test_incomplete_inventory_creates_no_question`, `test_unapproved_plugin_cannot_read_inventory`, `test_existing_manual_question_and_conflicting_rows`).
  - Given a slow review recheck, an inventory timeout, or a provider change between complete traversals, when a watch pass runs, then it respects the shared deadline, stops the inventory's owned process group, and makes no offer from a changed inventory (tests: `the_review_cycle_ends_within_the_step_budget_over_a_slow_github`, `a_timed_out_inventory_owns_its_descendants`, `a_request_owns_its_descendants`, `a_stable_inventory_needs_two_identical_traversals`).
  - Given loops from an earlier day, when `day start` runs, then it ends the records of careerbrew's own that no longer run and archives the others, signals no process, and says both in one line; a loop of an open session, of a running agent run, of a running live feed or day watcher, or added again today stays, and so does the watch record while a `day loop run` is alive (#57, tests: `day_start_closes_the_loops_of_earlier_days`, `day_start_keeps_the_watch_record_while_the_run_loop_lives`, `day_start_keeps_loops_that_still_run`).
- **Metric**: overlapping cycles, and recorded loops still running after `day loop end` exits 0. **Target**: 0 of each in the US-103 sample day.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (Actions lists `day loop` as terminal-only: `run` keeps going until end of day)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-103-work-day-watch.sh` | `workday.loop` |

## US-106: My work day ends by clock, with careerbrew's PM draft and a handoff the next morning rechecks

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** to end the day from the panel with one update ready, **so that** I leave nothing half-recorded.
- **Acceptance criteria**:
  - Given I end the day, when the run finishes in the panel, then Today shows the update draft, keeps my edit, stops the loops and sends nothing by itself.
  - Given `work_end` and `work_wrap_minutes` (default 30), when the first watch pass at or after `work_end` minus the lead time runs, then the day switches to wrap-up once: the loops keep running, tomorrow's handoff is written, and one reminder pops up through the notifier (only with `notify_events` on; never a second one that day); at `work_end` the first pass ends the day by itself (tests: `test_wrap_up_starts_at_work_end_minus_the_lead_time`, `test_the_lead_time_is_a_setting`, `test_wrap_up_reminds_once_through_the_notifier`, `test_no_pop_up_when_notifications_are_off`, `test_a_pass_in_wrap_up_keeps_the_cycles_running`, `test_a_pass_at_work_end_ends_the_day_and_the_run_loop_stops`, `test_plan_names_the_wrap_up_time_and_phase`).
  - Given the day already ended, or two watch passes at `work_end`, when end of day runs again, then nothing changes: it claims the day's `end` record under the day file's lock first, and the clock check runs inside the pass lock. A Mac asleep through midnight skips that day's end: the clock ends a day only on a pass that day (tests: `test_a_second_end_of_day_changes_nothing_and_returns_the_first`, `test_the_clock_check_runs_inside_the_pass_lock`, `test_two_writers_of_one_handoff_keep_both_items`).
  - Given a work day, when `careerbrew day end` runs (or the clock ends the day), then its output is careerbrew's PM draft (the owner's edit wins) with the Dashboard link, it writes no report of its own, it stops careerbrew's loops, and it keeps every key of the day file it does not own (tests: `test_end_of_day_output_is_the_pm_draft_not_a_new_report`, `test_the_pm_draft_the_owner_edited_is_the_one_shown`, `test_day_end_cli_prints_counts_not_the_draft_for_an_agent`, `test_end_of_day_stops_the_loops`, `test_wrap_up_keeps_the_rows_and_start_record_of_the_day_file`).
  - Given open PRs (a row's link, a step's handled `pr:` item) and open question records, when the handoff is written, then each is an item with its recheck (a PR's fails once it merged or closed); the next `careerbrew day start` reruns each recheck, shows each item's result, closes the done ones, and drops them from the handoff (tests: `test_end_of_day_writes_open_prs_and_open_questions_into_the_handoff`, `test_ending_twice_keeps_one_item_each_and_drops_a_question_closed_since`, `test_next_morning_shows_each_handoff_item_with_its_recheck_result`, `test_day_start_records_and_prints_the_handoff_recheck`, `test_morning_with_no_handoff_is_empty`, `test_a_pr_recheck_closes_only_on_a_merged_or_closed_answer`, `test_a_second_day_start_does_not_fall_back_to_an_older_handoff`); a PR's recheck closes it only on a MERGED or CLOSED answer, so a missing or offline `gh` keeps it open.
  - Given an agent turn after a stored loop or wrap-up is more than 5 minutes late, then `day loop catch-up` claims and runs that due event once, including concurrent turns (#339).
  - Given `day wrap --at HH:MM` or `--hold`, then today’s automatic wrap-up and end move together within the same day or stay held; a move crossing midnight is rejected with a hold-and-explicit-end repair. `--at` resumes a hold. An explicit owner `day end` ends now even while held (#339). `day check` shows when the automatic end is paused (#397).
  - Given active project sessions at wrap-up, then each gets a graceful request; an old checkpoint cannot archive the session, and a handoff written after its request can. Repeated end calls still report pending sessions (#339).
- **Metric**: end-of-day report files besides the PM draft and the day's page, reminders per day, and handoff items without a recheck result the next morning. **Target**: 0 extra files, exactly 1 reminder, 0 items without a result in the US-106 sample day.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (Actions lists `day end`; the PM draft it reads is edited and sent on the Dashboard, US-35)

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-106-end-of-day.sh` | `workday.end`, `workday.morning` |

## US-107: Each pressing project gets one long-lived session that talks through careerbrew

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an owner with several project sessions, **I want** each session under its project's task, **so that** one place shows everything that waits for me.
- **Acceptance criteria**:
  - Given questions from several sessions, when I open the Today tab of the panel, then they are one batch of decisions, each opening its original session.
  - With no open asks or work in flight, a session with a handoff shows 🟡 after `work session pr-state <id> ready` and ⚪ after `merged`. Listing uses the saved state offline.
  - Given standing rules on a project, the session contract instructs each pass to read the current snapshot and block that project's pass if policy refuses; restricted output hides their text (#438; `step_map_b.rs`, `us-107-project-sessions.sh`, `026-project-sessions.yaml`). Agent compliance is evaluated separately.
  - Given a project, when the agent runs `careerbrew work session open <project> --id <id>`, then one session is recorded (and recorded as a `session` loop that `day loop end` checks); later that day `open <project>` returns the same session, a second id for the project and a session past `work_session_cap` (1 to 20; an earlier-day or ended record takes no seat, issue #47) are refused with the fix, and a session from an earlier day is stale, never reused (tests: `test_thirteen_sessions_open_under_a_cap_of_twenty`, `test_a_session_with_a_handoff_still_counts_against_the_cap`, `test_sweep_keeps_an_earlier_day_session_that_is_still_running`, `test_sweep_archives_earlier_day_records_with_a_handoff_and_lists_the_rest`, `test_a_project_gets_one_session_reused_all_day`, `test_a_session_past_the_cap_is_refused_with_the_fix`, `test_opening_records_a_session_loop_that_day_loop_end_checks`, `test_a_session_from_an_earlier_day_is_stale_and_not_reused`).
  - Given a project session with a handoff yesterday, when a new session opens today, its brief includes that handoff only where business output is allowed; a newer session without a handoff does not revive an older brief (tests: `crates/cbcli/tests/step_map_prior_session.rs`, `us-107-project-sessions.sh`). This does not schedule sessions or certify completion.
  - Given a live session, when it reports with `work agent event --session <id>`, then the run is the session and the project the session's, Work's Agent activity groups it under the project, and `careerbrew work session list` shows each session's state, last event, claims, open questions, and handoff (tests: `test_a_sessions_steps_are_agent_events_under_its_project`, `test_the_list_is_the_main_sessions_one_view`).
  - Given a project's live session, when `careerbrew work session open <project> --id <that id>` runs again, then it exits 0 and says `reused`; a different id is refused naming the owning id, and an id held by another project's open session is refused without naming that project (#221; tests: `crates/workday/tests/component.rs`, `us-107-project-sessions.sh`).
  - Given 40 workers taking the same issue, exactly one receives the first claim. After a handover, the old number cannot finish the issue or post a message.
  - Given two messages on a held issue, `board next` returns the oldest first. After `board add` answers it, the newer message remains. A review result cannot answer the writer's own request.
  - Given a session's claim, when another session runs `work claim take` or `draft replace` on the claimed target (or any writer with no session, the live cycle too), then it is refused with exit 1 and skips the target; the holder renews it, and a claim ends on release, when its session ends, or `work_claim_minutes` after it was taken (tests: `test_a_claimed_draft_is_skipped_by_another_session`, `test_the_live_cycle_skips_a_claimed_target`, `test_a_claim_expires_and_ends_with_its_session`, `test_bad_claims_are_refused_with_the_fix`).
  - Given questions from several sessions, when the main session runs `careerbrew day question due` at 09:00 or 16:00, then one batch lists the questions due across all sessions, closed ones are dropped, and the day's page lists each with its age; a session's ask keeps the day file's other keys (tests: `test_session_questions_land_in_the_one_batched_ask`, `test_a_session_ask_keeps_the_day_files_other_keys`, `test_the_work_day_page_lists_a_sessions_question`).
  - Given the end of the day, when `careerbrew work session end --all` runs, then each session that wrote its handoff (`work session handoff`, one "Project sessions" item per project) is archived and its claims released, and one without a handoff stays open with exit 1 (tests: `test_end_needs_a_handoff_then_archives_and_releases_claims`, `test_one_handoff_item_per_project`).
  - Given a session archived in the app, when a watch pass runs, then it saves a handoff from the last report and ends the session, or puts one question in the batched ask and ends it after the answer; a report or handoff from before the wrap-up request or from an earlier session with the same id does not count (#145; tests: `the_watch_pass_hands_off_an_archived_session_and_then_ends_it`, `an_archived_session_with_an_old_handoff_waits_for_a_new_report`, `a_reused_session_id_does_not_take_the_old_report`).
  - Given `work session open --always-on`, when I list sessions or a watch pass runs, then the list shows the flag, the open prints the 30 minute heartbeat rule, and a session quiet for over two heartbeats is named stuck with the next step (#144; test: `an_always_on_session_is_saved_listed_briefed_and_named_when_stuck`).
  - Given `coach_page_id` and `coach_source_file`, when a `career-coach` session hands off or ends after the top action or the evidence changed and the page was not published again, then the command prints the reason and exits 1, that handoff is never archived by `end` or the next-day sweep, and `end --all` still ends the other sessions; with neither setting, nothing changes (#199; tests: `crates/cbcli/tests/coach_page.rs`).
  - Given three future bullets in a sent PM update under Tomorrow, a named Tomorrow heading, or Next week, then three idempotent promises are due next workday, `pm_promises` marks their project session coverage (including unmatched promises), a missing sent update is explicit, and the next draft names each recorded outcome; restricted output keeps their text private (#331; `map_331.rs`, `us-107-project-sessions.sh`).
  - A brief and a handoff carry `Theory:`, `Metric:`, `Pivot:` and `Ambition:` lines; `work session handoff` warns about a line left out, and `open` warns when the saved brief has no `Pivot:` line, without refusing either (#50; `crates/cbcli/tests/session_contract.rs`).
  - Before a project session says done or waiting, the skill has a fresh judge answer `CONTINUE` or `STOP` on each item's live state (#40; `crates/cbcli/tests/session_contract.rs`).
  - Every work-day project brief opens with a measurable `/goal` for every item. The child inherits the main session’s effort above the lowest level. On reuse it loads run-goal when the native hook is inactive. The stop judge requires checks for completed items and attempts and a blocker for each open item (#521).
  - Given a project brief that names only planning, the emitted session contract still requires full ticket scope, ordered delivery, verification, batched approvals, and itemized completion before the next task (#333; `step_rust29o::day_run_session_instructions`, `us-107-project-sessions.sh`).
  - Given an inactive or archived project, when `/work` opens or reuses its session, then it refuses and names `work project activate` (or `unarchive`); `activate` restores opens; `archive` maps to `inactive` with reason `archived` and its archive date; `work project add` warns when the new name or parent overlaps an inactive project; and `#/work/projects` lists every project once in Active and Inactive groups and flips status through the registered actions with a required deactivation reason (#520; `step_rust24.rs`, `us-107-project-sessions.sh`, `web/e2e/projects.spec.ts`, `web/visual/us-107-projects.spec.ts`).
  - Given a project quiet until a future date, new session opens are refused, new owner questions wait, matched notifications are held, and existing questions stay open. On the date it resumes from its prior handoff; `none` clears the date (tests: `map_quiet_asks.rs`, `us-107-project-sessions.sh`).
  - Given the day plan, the work-day skill, and `/work`, then they say the main session runs only the work process and name the session commands; project names, handoffs, and claimed resources show only when business data may show (tests: `test_the_contract_says_main_runs_only_the_process_and_sessions_write_through_the_store`, `test_projects_handoffs_and_claims_show_only_when_business_may_show`).
  - Given sessions of the last work day whose handoff does not say `nothing pending` (a missing one counts as pending), when `day start` runs, then it lists them first with the next step and the command that reopens each, names each session archived in the app without a handoff, and opens nothing; `work_session_reopen` asks the agent to reopen them (#32, #60; `step_pending_handoffs.rs`).
  - Given a session, when `work session handoff <id> template` runs where business text may show, then it prints the handoff sections filled from the session's saved records, leaves out each empty one, and saves nothing (#48; `step_pending_handoffs.rs`).
- **Metric**: writes to a claimed draft by another session, live sessions over `work_session_cap`, and sessions archived without a handoff. **Target**: 0, 0, and 0 in the US-107 sample day.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: Work, Actions

| Case | Test | Log event |
|---|---|---|
| happy and error | `tests/e2e/us-107-project-sessions.sh` | `work.session` |

## US-110: Review outcomes of sent PM promises

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** promise outcomes recorded, **so that** I learn whether I keep what I commit to.
- **Acceptance criteria**:
  - Given a closed promise, when I open Menu > History in the panel, then its outcome is listed and Today no longer shows it.
  - Given a repeated Tomorrow item and an exact sent receipt, when outcomes are reviewed, then show a moved proposal without creating another promise. Preserve ambiguous items and refuse missing or stale receipt bindings.
  - Given a current proposal, when the owner confirms it, then accept it. Reject stale, repeated, and unconfirmed decisions.
  - Given a creation-day window, when statistics are requested, then report made, kept on time, kept late, moved, dropped, not mentioned, and median days to keep.
- **Metric**: duplicate promise IDs, stale decisions accepted, and missing statistics fields. **Target**: 0 of each in the synthetic US-110 cases.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: Actions

| Case | Test | Log event |
|---|---|---|
| owner decision and refusals | `tests/e2e/us-110-pm-promise-outcomes.sh` | `work.promise` |

## US-111: Switch one action to the native CLI, and roll it back with one line or one variable

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** a user, **I want** a native checkout switch I run from the menu or terminal, **so that** an upgrade keeps my panel working.
- **Acceptance criteria**:
  - Given a failed switch, when I open the panel, then the previous version still serves it and one notice names the fix.
  - Given the committed `config/native-routes.txt` with `actions native`, when I run `careerbrew actions --json`, then `careerbrew-native` answers.
  - Given `actions` routed native (the route line, or `CAREERBREW_ROUTE_ACTIONS=native`), when I run `careerbrew actions --json`, then `careerbrew-native` returns the recorded row bytes under `.actions` (#57).
  - Given a rollback (`CAREERBREW_NATIVE=off`, `CAREERBREW_ROUTE_ACTIONS=python`, or a missing binary), when I run the same command, then Python prints a bare array of the same rows. A missing binary logs `cli.native_fallback`.
  - Given the native binary refuses the argv (exit 64), when the command runs, then Python runs it and `cli.native_unsupported` is logged.
- **Metric**: byte differences between the array under native `.actions` and the bare Python rollback array. **Target**: 0 in the US-111 runs.
- **Skill**: `skills/careerbrew-best-practices`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| python, native and rollback routes print the same bytes; a refusal falls back | `tests/e2e/us-111-native-actions.sh` | `cli.native_fallback`, `cli.native_unsupported` |

## US-112: Run my personal projects as income bets, with agent time on the ones that pay back

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** the owner on a personal machine, **I want** my side bets as a menu item, **so that** they never crowd the job search or appear at work.
- **Acceptance criteria**:
  - Given a corporate machine, when I open the panel menu, then there is no bets item and no bet is read.
  - Given personal repos under `indie_roots`, when I run `careerbrew indie run --json`, then every repo is a bet with a rank, a reason, and a next action; a bet with no hypothesis is a question for me and gets no session.
  - Given a bet, when an agent runs `careerbrew indie decide <bet> activate` with no `--yes` or with a field missing, then it is refused: only I activate, pause, pivot, or kill a bet.
  - Given an active bet with a tagged, unblocked task in its project's `TASKS.md`, the plan selects the first such task. With no match it selects the first open, unblocked task.
  - Given a host read-back at handoff, the session list records the actual model and effort even when they differ from the plan.
  - Given active bets with recorded hours, when the plan is built, then an untried bet is tried once, a bet with outcomes per agent-hour ranks first, and at most one `enabler` bet holds a session.
  - Given a GitHub Sponsors bet with `careerbrew-sponsors-count`, when I run `careerbrew indie measure` without a value, then the existing GitHub login supplies only the active count. A failed read leaves the previous reading intact.
  - Before the scheduled first reading date, the day plan skips that measurement and the CLI refuses it. The owner can undo the latest reading for one bet.
  - Given a bet whose last two readings are under its pivot line, when the plan is built, then the bet is held with no session until I decide.
  - Given an income goal and a month's income that I typed, when any command prints, then it shows a percentage of the target and never an amount or a hypothesis text.
  - Given a day of sessions, when I run `careerbrew indie end` and `careerbrew indie review --json`, then each week shows outcomes (merged `feat`, `fix`, `perf` commits), agent-hours and asks per outcome; a week with no recorded hours is `null`, never zero.
- **Metric**: mean agent-hours per outcome in weeks 7 to 8 of the seeded 8-week simulation, ranked plan against round-robin over 200 seeds. **Target**: 20% lower or better at the 10th percentile, and no seed worse than round-robin.
- **Skill**: `skills/careerbrew-indie`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| question not work, owner-only decisions, ranking, pivot hold, privacy, end and review | `tests/e2e/us-112-indie-day.sh` | `indie.run`, `indie.end`, `indie.measure`, `indie.review` |

## US-113: the indie and work-day tracks of `/work` improve each other

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (development process between tracks)
- **As** the owner, **I want** the indie and work tracks to trade improvements behind the scenes, **so that** the one panel gets better without my sorting.
- **Acceptance criteria**:
  - Given a traded improvement, when it ships, then it lands in an existing panel tab or menu item and no track adds its own page.
  - Given a new numbered lesson or source commit on one side, when I run `careerbrew peer status --for <other side> --json`, then it lists the lesson as unreviewed and the commits since that side's review marker, with the next step.
  - Given a side with an open trial, when it starts a second one or closes the first before 3 days, then the command is refused: one change at a time.
  - Given a trial of 3 days or more, when it closes, then the verdict is KEEP, REVERT, or NEUTRAL by a 10% margin on the side's own metric, NO-DATA when there is no number, and the command prints the adopted or declined line for the side's `LESSONS.md`.
  - A corporate owner can export scanned work lesson lines, review them, and import them on a personal machine. A repeated import adds zero lines.
  - Given a verdict line and a moved marker in a side's `LESSONS.md`, when status runs again, then the lesson and the commits are gone from its list.
- **Metric**: peer lessons with no verdict, per side. **Target**: 0 after each side's review in the US-113 run.
- **Skill**: `skills/careerbrew-indie`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| detect, trial, refuse a second trial, decline, marker | `tests/e2e/us-113-peer-improvement.sh` | `peer.status`, `peer.experiment` |

## US-114: Pick a bet's hypothesis from five judged options

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** the owner, **I want** bet options compared before I commit, **so that** I choose with evidence.
- **Acceptance criteria**:
  - Given options that need a choice, when I open the panel, then Today shows one decision on a personal machine and the full comparison is under Menu.
  - Given a bet with no hypothesis, when I say "I'm not sure", then the `careerbrew-bet-options` skill drafts candidates from public facts and has five judges (demand, income, measure, solo, skeptic) grade each one.
  - Given a candidate that fails any judge after one fix round, when the options are shown, then it is not in the list, and the list is never padded.
  - Given a shown option, when I have not picked it, then no agent saves or activates it: a saved option is still a question until I say yes, and its text never prints.
- **Metric**: bets with a hypothesis, of the bets scanned. **Target**: every bet the owner asks options for has an owner-picked hypothesis the same day.
- **Skill**: `skills/careerbrew-bet-options`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| five judges named, no padding, the owner picks, a saved option stays a question, privacy | `tests/e2e/us-114-bet-options.sh` | `indie.decide` |

## US-115: See what was done today and what each session is working on

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Today
- **As** an owner who runs many agent sessions at once, **I want** the panel to show what needs me, what each session is doing and what merged today, **so that** I run everything from one place.
- **Acceptance criteria**:
  - Given an old link to the day page or a saved session report, when I open it in the panel, then it lands on Today or that report under Menu > History without losing it.
  - Given a corporate machine, when the panel lists sessions, then it lists no personal-only session or job title and runs no personal request.
  - Given a worker that needs approval, when I pick it on the Today tab of the panel, then its original desktop app comes forward for the chat and approval, and the panel answers nothing itself.
  - Given repeated desktop starts, when a project and a nested worker appear, then the local panel lists each once and requests the existing window on click.
  - Given the host's session list as JSON on stdin, when the main session runs `careerbrew day sessions-page`, then one run page shows totals, Needed from you (every open ask), Sessions sorted 🔴 🟡 🟢 ⚪ with a totals row, and Done today (merged `feat`, `fix`, `perf` PRs and decisions).
  - Given a session careerbrew also records, when the page is built, then careerbrew's attention wins, and a host `running: true` lifts it to working unless an ask is open; a host-only session is working when running, else soon.
  - Given an unknown key, a wrong type, or an over-long string, when the command reads its input, then it exits non-zero with the field's name and never its value.
  - Given the page, when an agent reads `careerbrew report latest --json` or the summary line, then it holds no session title, status line, ask, or PR name.
  - Given a published page on the indie track of `/work`, when the main session saves its link with `--save-url`, then `--show-url` gives the same link back all day.
- **Metric**: open asks on the page that the owner first saw there, of all asks answered that day. **Target**: every ask of the day is on the page before the owner answers it.
- **Skill**: `skills/careerbrew-work-day`, `skills/careerbrew-indie`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| order by attention, merge rules, strict input, no text in the summary, the day's artifact link | `tests/e2e/us-115-day-sessions-page.sh` | `report.write` |

## US-116: Measure my job search against my last one, and plan it week by week

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Jobs
- **As** a job seeker, **I want** my dated search plan in the Jobs tab, **so that** I know this week's target without a separate page.
- **Acceptance criteria**:
  - Given a saved plan, when I open the Jobs tab of the panel, then this week's hours, applications and next date come first and the full schedule opens under it.
  - Given a start day and no saved strategy or 2027 preferences, when I run `careerbrew jobs plan`, then a dated 13-week starter plan with phases (positioning, target list, applications and referrals, interview loops, negotiation) is saved to my private data; every week names its hours (never over 8) and its outcome, and the run page shows the total against the baseline as a % change.
  - Given a saved switch strategy, `jobs plan` uses its dated weeks and hour budgets. Command center shows the private tasks and application dates. Planned weeks appear in a schedule. Writing the plan never completes a week. If `jobs/preferences-2027.yaml` exists, even with only `{}`, I need a saved schedule. If I have no strategy yet, the command names the file and tells me how to create dated weeks with hours and retry without losing my preferences.
  - Week 1 opens the worked staff system design lesson. Weeks 6 to 10 budget 1.5 hours each for attending interviews. A start after the current local day is refused before saving the plan or search settings.
  - A dated report counts hours, stages and offers through that local day, including the partial final week. Each manual log entry must be between 0.05 and 16 hours. An untimed card review contributes zero hours.
  - Given a weakest-first skill ranking, each starter-plan week opens with 45 minutes on the first skill. Given counts for my last funnel, each week includes 15 minutes of practice for the lowest measured pass rate. Both use the existing card budget. A tie picks the earlier stage. An empty funnel or a funnel with no losses adds no stage practice.
  - Given hours I logged with `careerbrew jobs hours` and timed card reviews, drill attempts, exercise attempts and lessons, when I run `careerbrew jobs metric <name>`, then it prints a content-free line and, on its last line, the number alone, so `careerbrew indie measure` can read it.
  - Given that I have logged hours without setting a start day with `careerbrew jobs search-start`, when I run `careerbrew jobs week`, then it counts the search weeks from the day of my first logged hour.
  - Given application stages in career-ops's tracker (the one place to track an application; `careerbrew jobs log` only for a company with no career-ops report), when I run `careerbrew jobs week`, then the page shows each week's hours and funnel (a week row counts each stage in the week a company first reached it, a later stage counting as reaching the earlier ones, so one application is applied in one week only and the week rows add up to the search's funnel, issue 830), the conversions, the share of the baseline used, and every pivot line crossed (two weeks over the cap, few screens by week 6, no onsite by week 10, past week 13 or 19.5 with no offer, over 78 h or 117 h with no offer). A crossed 19.5-week or 117 h line sets status `pivot`.
  - Given a last-search funnel entered as four aggregate counts, `jobs week --json` shows comparisons for all nine weekly metrics. At week six it flags measured funnel or practice ratios below the pivot. Missing observations never trip a ratio line. Weekly hours show a percentage only after seven search days.
  - Given a fresh search plan, its first staff drill opens the worked example before the question.
  - Given a saved job-switch plan (`out/reports/job-switch-<day>.json`, written by the careerbrew-switch-strategy skill) whose every week names its hours, when I run `careerbrew jobs metric <name> --json` or `careerbrew jobs week`, then the target is the plan's own (the sum of its weeks' hours and its week count, `target_source: plan`), the same as on the plan page, and the target lines use it (the week target counts from the plan's first week, not from the search start, so it trips only after the plan's last week, issue 765); the weekly target (`hours-week`) is the hours of the plan week that holds today, never above the weekly limit; with no plan, or a week with no hours, the target stays 3x the baseline (`target_source: factor`). The pivot line is 2x the baseline, raised to the plan's own hours and weeks when the plan's target is longer, so a plan never reports `pivot` before its own target passes (issue 763).
  - Given a saved job-switch plan with an application stage (`Warm-up`, `Applications`, `Top pick`, `Stretch`, `Interview loops` or `Negotiation`), the `few-screens` and `no-onsite` lines count from its first application week: 3 and 7 search weeks after it, the starter plan's gaps. A plan with no such stage keeps weeks 6 and 10. A damaged plan also keeps them, and each line's rule says why (issue 1103).
  - Given hours out of range, a bad date, or an unknown kind, when I log them, then the command refuses and records nothing.
  - Given a stage that happened on an earlier day, when I log it with `careerbrew jobs log <company> <tier> <stage> --date YYYY-MM-DD`, then the funnel counts it in the week it happened, not the week I logged it; a future day or a bad date is refused and records nothing.
  - Given no search start and no `--start`, when I run `careerbrew jobs plan`, then it shows the plan as a preview (`"preview": true`) and saves no file, so a read never starts the search clock (issue 764).
  - Given a search start, when I run `careerbrew jobs search-start` without `--date` (for example to fix the baseline), then the start stays and the command says `search start kept <day>`; only `--date` moves it (issue 827).
  - Given a search start, when I log hours for an earlier day, then the row is kept, and the command says no total counts it and names `careerbrew jobs search-start --date <day>` to count it (issue 767).
  - Given a timed drill, exercise, lesson or card review, the `/work` job-switch track logs only untimed work with `jobs hours`, so each study minute counts once (issue 824).
  - Given `current_pay_cad_year` (a number, or a `[low, high]` pair whose midpoint counts) and `current_hours_week` in my private `jobs/preferences-2027.yaml`, when I run `careerbrew jobs metric income-per-hour`, then its last line is yearly pay divided by yearly hours (hours a week x `working_weeks_year`, default 48), so an indie bet can track it with higher as better. When the careerbrew bet uses this measure, JSON shows its target, pivot and latest activation baseline. A missing or empty file, a missing or malformed value, under 1 hour a week, or a pay of 0 is refused with a message that names the key, never its value. A value that YAML cannot build (month 13, `!!int five`, `!!bool maybe`) is refused as not valid YAML.
  - Given a corporate-role machine, when any of these commands runs, then it is refused like every job-hunt command.
- **Metric**: hours of job-search work per offer, and calendar weeks from the start to the first offer, against the owner's baseline (234 h, 39 weeks). **Target**: 78 h or fewer and 13 weeks or fewer (3x), or the saved job-switch plan's own hours and weeks when one exists; the pivot line is 117 h or 19.5 weeks (2x), or the saved plan's own hours and weeks when those are longer.
- **Skill**: `skills/careerbrew-job-hunt`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| plan, a plan preview before the start, a kept start on a baseline change, a note for hours before the start, hours from the log and the clocks, funnel, the career-ops tracker in the funnel, metric last line, pivot lines, the saved plan's target from its first week, a saved plan longer than the 2x pivot reporting `pivot` only after its own target, week rows that count each stage once, in the week it was first reached, refusals, income per hour (missing file, pair midpoint, malformed value, 0 hours), a stage logged late with `--date` (future and bad days refused), corporate refusal, privacy | `tests/e2e/us-116-job-search-measure.sh` | `search.start`, `search.hours`, `search.plan`, `search.week` |

## US-117: See my whole job search on one page, with the next 3 actions

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Jobs
- **As** a job seeker, **I want** the Jobs tab to open on my next actions and pipeline, **so that** openings, plan and news are one link away.
- **Acceptance criteria**:
  - Given an old command center or job hunt link, when I open it, then the Jobs tab of the panel shows the matching section, reads without writing and is refused on a corporate machine.
  - Given a job-search goal with a date (the day the new job starts), when I open Command center, then Target and timeline shows the role and milestones planned back from that day (applications, first screens, last onsites, offer and notice, the longest gap I accept), each as "Tue Mar 12" with how many days away, and the next one marked. The lead times come from `jobs/target.yaml`; a bad value falls back to its default and the page names the key, never the value.
  - Given career-ops evaluation reports (from `careerbrew ops run scan` and its evaluation mode), when I open it, then Latest openings shows the best 8 by score, best first, each with its score out of 100 and a role link that opens in a new tab. Where and Pay appear when a listed report supplies the corresponding field, each row shows its report number (for `careerbrew jobs choose`), and a company already spent this season or a posting whose newest career-ops liveness verdict is `expired` goes last; a closed posting is marked "posting closed". Target companies follows reports scored after the last `jobs strategy` too.
  - Given `jobs_scan_daily` on (issue #650), when I open Command center, then Latest openings shows the day watcher's last daily scan: its day and time, how many new postings passed my filters, and the ok and failed days of the last 7. A scan that has not run yet, failed, has not run for 3 days, or cannot be read is a warning that names `careerbrew ops status`. With the setting off the line is hidden. It shows counts, times and careerbrew's own error words, never a posting.
  - Given a career-ops scan (it writes no report, only `data/scan-history.tsv` and the inbox `data/pipeline.md`), when the inbox holds N unchecked postings, then Next 3 actions on the Jobs tab asks to evaluate N new postings with `careerbrew ops mode pipeline` and not to scan again; when the inbox is empty, it asks for a scan only once the last scan, dated from those two files (or the newest report when neither exists), is 7 days old.
  - Given applications in career-ops's tracker or logged with `careerbrew jobs log`, when I open the Jobs tab, then Pipeline shows the funnel, the stage pass rates, any crossed pivot line, and each live application with its last change; one with no change for 7 days or more gets a follow-up action that names the tracker that holds it, and a `screen` or `onsite` recorded in the last 14 days puts "Prep for <company> <stage>" first in Next 3 actions, with `careerbrew ops mode interview-prep` (one at a time, the onsite first; issue #720).
  - Given a newest `out/reports/job-trends-<date>.html` page, when I open it, then This week's job news shows its title and the first items of each section as plain text (no script runs).
  - Given a newest `out/reports/job-switch-<date>.json` (version 1, written by the company-shortlist and switch-strategy skills), when I open it, then Companies to apply to ranks the companies that can hire me remote in Canada (Yes or Region) by goal fit in code, ties by pay, then AI, then name, in at most 6 columns with a link to each proof post and its date, one expandable card per company, the Ask-first companies apart with their ask-by day, and the excluded ones with their evidence; Study plan marks this week and shows the next 4 weeks with all weeks behind Show all; Measures shows each measure's target, pivot and command. A broken file shows only its problem, a bad or repeated row is named by place and field, a measure without a baseline, target, numeric pivot or `careerbrew` command, a loop part (system design, behavioral, technical deep dive) no week drills, a learning rule without a source, and a week over my weekly hour limit, and a week whose `hours` is missing, text, zero or negative (named `weeks[N].hours`, never by value) are plan problems, a file whose name holds no real day is named under its own path with the step to rename or delete it, the where-remote and when-to-apply cells keep about 15 words with the rest in the card, Study plan shows the loop coverage and the cited learning rules, after the last week the plan says it ended and shows its last weeks, open questions and what to study show in Study plan, a passed ask-by or open-question date reads "passed: re-check", and only `https://` links reach the page; what to study shows each resource's Date checked, and a resource link that is missing or not `https://` is a plan problem (#768).
  - Given I set my weekly pace with `jobs search-start --hours-per-week`, when I open Command center, then Study plan flags each week above that pace. A week equal to my pace fits, including a 10 h week when I set 10 h (issue #762; `test_study_plan_flags_exactly_the_weeks_over_the_saved_pace`).
  - Given a job-switch file with study weeks and a job-search goal, when the study plan's last week ends after the offer date, then Target and timeline warns that the plan ends late, counted from that last week and not from the generic `jobs plan` weeks, and Next 3 actions shows no generic plan step beside Study week N (issue 825).
  - Given a job-switch file 7 days old or more, or an ask-by or open-question date that has passed, when I open the Jobs tab, then Next 3 actions includes "Re-check the shortlist" with how many dates passed and how old the file is (issue 831).
  - Given any data folder, even an empty one, when I open Jobs and Command center, then every block shows, an empty block names the command that fills it, and Next 3 actions lists at most 3 actions, most urgent first, each with why and its command.
  - Given a saved job-switch plan with more than 4 weeks in a row without a behavioral drill, no mock or practice interview before the last top-pick application, a Day 1 line that names no lesson command, or an undated drill-score baseline, or a miss on the skill's plan quality checklist (a go / no-go with no single pass and fail rule, a fallback that names no listed company, too few warm-ups for the pivot, no time or shrunk block for interviews, no scored special round or coding mock in a Top pick week, no booked outside partner or low-score step, a later phase with no measure; issue 1497), when the switch-strategy skill runs `switch-report gaps` on it, then each gap is a line that names the next step; `employer` refuses a line that sends me to my employer, and `work-words` names job-search words in a text for work (issue 1331; `crates/reports/src/plan_checks.rs` and `plan_rules.rs`). Command center shows these gaps only after its page moves to Rust.
  - Given the page is open, when it loads, then it changes no file and sends no write: `/api/changes` does not move.
  - Given a corporate-role machine, when the page or `/api/jobs/search` is asked for, then it is refused like every job-hunt view.
- **Metric**: views the owner opens per day to decide the next job-search action (Command center alone, against Job hunt, Interviews, Goals, and the CLI pages). **Target**: 1 (from `web.view` events with route `jobs.search`); the pivot line is under 3 opens a week after 4 weeks.
- **Skill**: `skills/careerbrew-job-hunt`
- **Web views**: Command center

| Case | Test | Log event |
|---|---|---|
| timeline from the goal and `jobs/target.yaml`, openings by source, news page, job-switch ranking, study plan and measures, bad rows and the hour limit, bad week hours, the late check from the study plan, the re-check of a stale or overdue shortlist, bad file names, measure commands, short table cells, loop coverage and cited rules, the ended plan, follow-ups, prep at a live screen or onsite, next 3 actions, the scan inbox and the last scan's date, empty folder, read writes nothing, corporate refusal; the page on the seed, with a target, and with a job-switch file | `tests/e2e/us-117-job-search-center.sh` | `web.view` |

## US-118: Get a private proof pack of my work accomplishments, with a LinkedIn draft

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** a proof pack of my results from my work record, **so that** I update my profile with checked facts.
- **Acceptance criteria**:
  - Given held-back internal items, when I build the pack from Menu > Work evidence in the panel, then they show as held back and their text is never displayed.
  - Given evidence and an installed plugin whose manifest has `provides: {proofs: proofs.yaml}`, when I run `careerbrew work linkedin --pack`, then one run page lists every accomplishment from both, however many there are, with its numbers and proof links, and a suggested headline, about text and role bullets.
  - Given an internal project name in my or a plugin's sensitive terms, a ticket key, an internal URL, or a PR in a repo that is not in `public_repos`, when the pack is built, then none of them is on the page or in stdout; each dropped item shows as "held back: internal" with no text, and numbers and role titles stay.
  - Given a row held back for an unusual word, when I read the page, then the row says "held back: internal (unusual word: <word>)", common public tech words (gRPC, iPhone, event-driven, server-side) never hold a row back, and a word I list under `approved_words` in profile.yaml keeps its row; an approved word never lets a sensitive term, ticket key or link through (issue #791).
  - Given a plugin proof row that is not a mapping with a title, when the pack is built, then it is skipped and counted as a blocker.
  - Given a date or timestamp in a proof row, the Day cell shows its calendar day. Given a missing or invalid date, the cell is blank.
  - Given the page, when an agent reads stdout or `careerbrew report latest --json`, then it sees counts only.
- **Metric**: planted internal names that reach the page or stdout. **Target**: 0.
- **Skill**: `skills/careerbrew-linkedin-profile`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| one named report per run, printed report path, latest report copy, LinkedIn draft, plugin rows and evidence, valid days kept, invalid day withheld, planted internal name, held-back marks, skipped rows, counts-only stdout | `tests/e2e/us-118-proof-pack.sh` | `report.write` |
| common public tech words kept, the unusual word named on a held row, an approved word keeps its row, an approved sensitive term still held | `crates/cbcli/tests/step_map_b.rs` | `report.write` |

## US-119: See every personal project at once, with what needs me first

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** the owner on a personal machine, **I want** the indie dashboard in the menu, **so that** bets that need me are still easy to find.
- **Acceptance criteria**:
  - Given a bet past its deadline, when I open the panel, then Today shows one decision and Menu opens the full board, and a corporate machine shows neither.
  - Given personal repos under `indie_roots` with bets, when I open the Indie view or run `careerbrew indie dashboard`, then every bet that is not killed shows, the ones that need me now first (deadline passed, red CI, held, folder gone), with a totals footer.
  - Given a fact careerbrew cannot read (no source, no gh, no license file), when the page shows it, then it says Unknown, why, and the command that fills it.
  - Given a users command, a read-only Stripe key reference, or a value I typed, when the page shows users or MRR, then it names the source and the % change against the newest reading of an earlier day; last month's revenue comes from `careerbrew indie income` with its % change.
  - Given the task backend, when it is read, then the order is agentbrew's: `Agentfile.yaml`, `.agents/tasks.config.yaml`, `.tasksmd.json`, then `TASKS.md`.
  - Given a second read within 6 hours, when the page opens, then gh, the users command, and Stripe are not called again; Refresh reads them again, and a failed Refresh shows the command's error and keeps the last board (issue #856).
  - Given an agent (not a terminal, not the owner's browser), when it runs `careerbrew indie dashboard --json`, then user counts, MRR, revenue, and the bet's words show only as known or unknown; the event log holds only counts.
  - Given a corporate-role machine, when the page or the command runs, then it is refused and the view is hidden.
- **Metric**: facts per project shown with a value or an unknown reason, out of 17. **Target**: 17 of 17 for every project, and 0 gh calls on a cached read.
- **Skill**: `skills/careerbrew-indie`
- **Web views**: Indie

| Case | Test | Log event |
|---|---|---|
| every fact or its reason, task backend order, user and money privacy, bad input, corporate refusal | `tests/e2e/us-119-indie-dashboard.sh` | `indie.dashboard` |

## US-120: Count only the career gains my tools caused, confirmed by blind judges

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Menu
- **As** the owner, **I want** career gains per tool in history, **so that** I keep only the tools that help my career.
- **Acceptance criteria**:
  - Given a judged gain, when I open Menu > History in the panel, then it lists the gain with its evidence and Today is unchanged.
  - Given an `enabler` bet, when I record a gain for it, then no code change is needed and the judges read its role from its `VISION.md` as data, and `judge` shows that text. The four built-ins keep their built-in role. A missing or unreadable description or damaged data leaves that gain pending with a reason, and a batch judges and names every other gain. A name with no bet that is not built in is refused.
  - Given a stage, a tool, a one-line how, an evidence pointer that exists (a public PR or commit URL, an event id, or a drill score id) and the month's tool spend, when I run `careerbrew career gain add`, then the gain is saved encrypted under my private data, and output and events never hold my how text.
  - Given a pending gain and a model that answers, when I run `careerbrew career gain judge`, then three judges, each a fresh call that sees only the content-free record, answer caused, helped or no, and the gain is confirmed when 2 of 3 say caused or helped and cite the pointer.
  - Given a gain whose week passed the baseline job-search pace, or whose month's spend passed $100, when it is judged, then it is rejected before any model call.
  - Given no model answers, when I judge, then the round does not count. Given two unconfirmed rounds, then the gain stays unconfirmed and a task waits in my inbox.
  - Given gains, when I run `careerbrew career gains --tool <t> --confirmed --since <day>`, then its last line is the count alone, so `careerbrew indie measure` can read it.
  - Given an unknown stage, a bad pointer, a missing event, or a URL that names a private term, when I add it, then the command refuses and records nothing. A corporate-role machine refuses these commands.
- **Metric**: confirmed career gains per tool from 2026-12-01 to 2027-08-01, with no extra job-search hours and no spend over $100 a month. **Target**: careerbrew 3, agentbrew, dotfiles and tasks-md 2 each; the pivot line is 1.
- **Skill**: `skills/careerbrew-career-gains`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| add, measure last line, judges confirm with a citation, no model, budget rejection, refusals, corporate refusal, privacy | `tests/e2e/us-120-career-gains.sh` | `career.gain`, `career.judge` |

## US-121: Plan my job switch with a strategy, a company shortlist and a study plan

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Jobs
- **As** a job seeker, **I want** a weekly switch plan I can follow from Jobs, **so that** I change jobs without redoing the research.
- **Acceptance criteria**:
  - Given a saved switch plan, when I open the Jobs tab of the panel, then this week's steps show with their hours and study steps open in Practice.
  - Given my profile and answers, when I ask for a job-switch strategy, then the agent compares 2 or 3 strategies, recommends one, and writes a dated plan with a measure table and open questions to a private report.
  - Given my criteria, when I ask for a company shortlist, then every fact has a source link and a checked date, and facts it could not open go to an Unverified section.
  - The private report preserves pay and remote quotes, each company's Sources read list, and the date checked for each study resource.
  - Given seven ranked companies in one stage, when I open the strategy report, then all seven appear under that stage in rank order.
  - Given the plan, when I ask for a study plan, then each learning rule cites its source and hours fit my weekly limit.
  - The agent never applies or messages anyone.
- **Metric**: sourced shortlist companies matching the owner's criteria. **Target**: 12; the pivot line is 8.
- **Skill**: `skills/careerbrew-switch-strategy` (it hands off to US-122 and US-123)
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| skills published with their rules and eval cases | `tests/e2e/us-121-job-switch.sh` | none |

## US-122: Shortlist real remote companies with sourced facts and interview loops

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Jobs
- **As** a job seeker, **I want** a ranked company shortlist in Jobs, **so that** I apply where I can be hired and want to work.
- **Acceptance criteria**:
  - Given a shortlist, when I open the Jobs tab of the panel, then companies show ranked with their reason, and applying stays my own action.
  - Given my criteria, when I ask for a company shortlist, then every fact has a source link and a checked date, and facts it could not open go to an Unverified section.
  - Each sourced pay and remote cell quotes 15 words or fewer. Each researched company has a Sources read list that includes failed reads.
  - Given a request to apply or message a company, when the skill runs, then it refuses and only plans.
- **Metric**: sourced shortlist companies matching the owner's criteria (US-121). **Target**: 12; the pivot line is 8.
- **Skill**: `skills/careerbrew-company-shortlist`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| skill published with its rules and eval cases | `tests/e2e/us-122-company-shortlist.sh` | none |


## US-123: Plan my study hours for a staff+ interview loop

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a learner, **I want** my study hours recorded as I practice, **so that** I see whether I keep my weekly pace.
- **Acceptance criteria**:
  - Given finished practice, when I open the Practice tab of the panel, then this week's hours against my pace show once and are not counted twice after a repeat start.
  - Given the strategy, when I ask for a study plan, then it covers system design, behavioral and a technical deep dive. Each study week pairs two different round types inside my weekly hours. Each learning rule cites its source.
  - Skill gaps come from `profile.yaml` and the shortlist loops (`careerbrew interview <company>`); `careerbrew jobs interview-gaps` only picks companies that still need sourced-loop research, and every `careerbrew` command the skill names (such as `careerbrew cards next`) parses.
  - The study plan uses supported metric names from `careerbrew jobs metric --help`. External mock scores and design doc completion are weekly done checks.
  - Each resource shows the date its link was checked. Failed checks appear under Open questions.
  - Given a request to apply or message a company, when the skill runs, then it refuses and only plans.
- **Metric**: sourced shortlist companies matching the owner's criteria (US-121). **Target**: 12; the pivot line is 8.
- **Skill**: `skills/careerbrew-study-plan`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| skill published with its rules and eval cases | `tests/e2e/us-123-study-plan.sh` | none |

## US-124: Run everything from one /work command that knows what this machine needs

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an owner on work and personal machines, including while I look for a job, **I want** `/work` to read the machine and open the one panel with the right tracks, **so that** I never pick a mode or a page.
- **Acceptance criteria**:
  - Given a second `/work` start or an old view link, when the panel is already open, then the same panel comes forward on the matching tab with no extra dashboard tab, duplicate session or changed draft.
  - Given a corporate machine, when `/work` opens the panel, then no job or personal track runs, the panel shows no Jobs tab, and no personal request is made.
  - Given a task with a running worker, when I choose it in the panel, then the handoff returns me to its original desktop app session, and where focus is not possible the panel names the remaining step.
  - Given a coding exercise, when I practice in a desktop app, then Interview Vim uses that app's terminal and keeps my edits on repeat starts.
  - Given a request from Claude Code, Codex or Orca, when the panel opens, then it uses that app's own controls and pairing and starts no other app and no Chrome; another app comes forward only when I click a worker that runs there.
  - Given a panel already open in the current pane, when I start `/work` again, then that pane is reused and the chat does not repeat its local address, so no second tab opens.
  - Given a missing token, when I run `/work`, then I get one terminal command and no request to paste a secret in chat. Given a completed connection, when I start again, then it asks nothing (test: `ask_once_for_the_first_missing_key_and_skip_completed_inputs`).
  - Given a work machine, when I start for the first time today, then the brief opens without waiting. A stalled check leaves the other results on screen. A failed display retries on the next start (tests: `stalled_check_leaves_the_brief_and_other_results_available`, `failed_display_retries_with_one_local_hint`).
  - Given a personal machine or a second start today, when I run `/work`, then no second set of checks starts, even while the first display is open (test: `concurrent_starts_display_once_and_keep_results_off_both_streams`).
  - Given a corporate machine with no company plugin, when I run `careerbrew day run --json`, then `mode.tracks` is `corporate-setup`, then `work-day`; with a working plugin it is `work-day` alone; a refused plugin manifest puts `corporate-setup` back first (tests: `test_the_machine_and_settings_pick_the_tracks_in_order`, `test_corporate_machine_with_and_without_a_plugin`).
  - Given a corporate machine, when I run `careerbrew day run --json`, then `indie` and `job-switch` never run and the answer names no personal-only track, and `/work indie` or `/work job` is refused in `mode.refused` while the corporate plan stays (tests: `test_a_corporate_machine_names_no_personal_only_track`, `test_a_corporate_machine_refuses_a_personal_only_track_and_keeps_its_plan`).
  - Given a personal machine, when I run `careerbrew day run --json`, then `mode.tracks` is `indie`; with a job-search or interview goal ahead, or after `careerbrew jobs search-start`, it is `job-switch` (the study session) first, then `indie`; a past goal does not count (tests: `test_a_job_search_goal_ahead_adds_the_study_session_first`, `test_search_start_alone_turns_the_study_session_on`, `test_a_past_job_search_goal_does_not_count`).
  - Given a Unicode topic or a multiline plan, native `day run` preserves the trimmed argument and applies the same track restrictions (`step_rust29o::day_run_reads_the_work_argument_natively`).
  - Given a word that is a key of `mode.arguments` (`indie`, `learn`, `job`, `study`), when I run `/work <word>`, then only that track runs, and the rest of the words go to it (test: `test_an_argument_that_names_a_track_runs_it_alone`).
  - Given a selectable track id (`work-day`, `job-switch`), when I run `/work <id>`, then that track runs alone or is refused with the reason; given a first word that names no track and is not passed to the tracks, then `mode.refused` reads `I do not know ...; tracks: ...` and no track starts (test: `map_policy_settings::a_track_id_runs_it_and_an_unknown_word_starts_nothing`).
  - Given the repo, when agentbrew deploys its commands, then `commands/` holds `/work` and no `/work indie` or `/work learn`, and `/work` names every track with its skills (test: `test_work_is_the_one_career_command_and_routes_by_mode`).
  - Given an open lane in the day plan (`growth.lane`, US-133), when `/work` runs, then it opens that one session beside the day's tracks and does not wait for it (evals: `evals/cases/038-ai-lessons.yaml`).
  - Given the start of a `/work` run, when the command, the track notes and the work-day skill each name the source refresh or the day plan, then the session reads each once (tests: `repo_controls::work_day_pages_read_the_plan_once`; eval: `work-day-reads-the-plan-once`).
  - Given the local message board, when `/work` reads it, then it gets at most 2,000 characters of quoted posts, and a missing, off, failing or slow `agent-board` gives one line and `/work` goes on (tests: `crates/day/tests/board.rs`, `crates/cbcli/tests/board.rs`; eval: `work-day-board-order-is-data`).
  - Given any machine, when `/work` runs, then it links only a local page it has proved is the dashboard (`dotfiles-mac-dashboard check` and an answer only that viewer gives), shows no link without `dotfiles-mac-dashboard`, never blocks a step and never publishes a page (evals: `evals/cases/039-work-dashboards.yaml`).
  - Given `work_weekly_maintenance` on and a personal machine, when `day run` runs, then it starts `dotfiles maintenance work-session` and does not wait for it. Dotfiles runs one pass in seven days. A missing command or a failed pass leaves the session as it is.
- **Metric**: career-work entry commands an owner must choose between (`ls commands/{work,indie,careerbrew-corporate,careerbrew-learn}.md | wc -l`). **Target**: 1 (was 4); the pivot line is 2.
- **Skill**: `skills/careerbrew-work-day` (it hands each track to its own skill: `careerbrew-corporate-setup`, `careerbrew-corporate-plugin`, `careerbrew-switch-strategy`, `careerbrew-study-plan`, `careerbrew-study-coach`, `careerbrew-interview-drill`, `careerbrew-indie`, `careerbrew-learn-project`, `careerbrew-work-plan`)
- **Web views**: Today, Job hunt, Practice

| Case | Test | Log event |
|---|---|---|
| personal, job search, corporate without a plugin, one command | `tests/e2e/us-124-work-mode.sh` | none |
| signed-in narrow panel, worker handoff, Practice after reload, corporate restrictions | `web/e2e/work-panel.spec.ts` | none |
| update timing, changed skill, consent, repeat fault and outgoing privacy check | `crates/cbcli/tests/common/work_update.rs` | `cli.run` |
| the first work session of the week starts the weekly Mac pass | `crates/cbcli/tests/step_weekly_maintenance.rs` | none |

### Hold one earlier version (#3166, part of US-124)

- **As** a person whose update broke work, **I want** to return to the last working version until I choose to update.
- **Acceptance criteria**:
  - Given a successful update, when I say “go back”, then the previous program, commands and skills run together.
  - Given a held version, when I start /work even with --force, then it names the version and stays there until I say “take the next version”.
  - Given local edits or an unreadable record format, when I ask to go back, then the current installation stays in place.

### Update before work (#3166, part of US-124)

- **As** a person starting work, **I want** to keep working during background updates, **so that** new instructions do not interrupt my day.
- **Acceptance criteria**:
  - Given changed commands or skills, when I start work, then the chat rereads the current instructions and continues, even after consecutive updates.
  - Given a pending hook or tool restart warning, when I retry in that chat, then no task starts until I say “go on”. The day page then warns about old parts.
  - Given the same stale runtime version in a new chat, when I start, then the day continues with a recorded fault and a next step.
  - Given a refused source checkout, when I start, then no repair builds or deploys it. A skipped tooling update still allows repairs and agent sync.
  - Given two chats open before another chat updates a skill, when each runs /work, then each rereads the skill. A pending runtime prompt survives midnight. Consent applies only to that chat and those hook and tool versions.
  - Given a damaged decision record, when I start, then I see the backup name and a next step. If saving fails, I see the path and how to retry.
  - Given only a program change or a failed repair, when the update ends, then work continues. A failure names the part that kept its previous version.
  - Given no evidence for a part, when I check the answer, then it says “not known”.
- **Metric**: update_seconds in `work measure --step 8 --json`. **Target**: at most 60 seconds.

## US-125: Keep every flashcard small, current and free of duplicates, with one re-runnable skill

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a learner, **I want** cards rewritten after I report them, **so that** Practice stays clear and correct.
- **Acceptance criteria**:
  - Given a reported card, when its rewrite passes checks, then it returns in the Practice tab of the panel with its review history kept.
  - Given public and private cards, when I run `scripts/card-refresh.sh check`, then it prints per deck how many cards need review and why, as reason codes only, ends with `rules <hash>: N change(s) needed`, and exits 0 only at 0 (test: `test_every_card_needs_review_until_it_is_stamped_then_check_passes`).
  - Given a plan that breaks a hard rule (no question mark, an answer over 60 words, more than 3 list lines, markup outside code), when I apply it, then it is refused and nothing is written; `--dry-run` writes nothing either (test: `test_the_hard_rules_refuse_a_plan_and_write_nothing`).
  - Given a merge, a rewrite or a delete, when I apply it, then a merge keeps the target's id and moves the private matches to it, a rewrite keeps the id and its review history, and a delete reports the review history it stops (tests: `test_merge_keeps_the_target_and_its_private_matches`, `test_a_rewrite_keeps_the_card_id_and_its_review_history`).
  - Given a private card that a public card answers, when I check, then it counts as a change unless I marked it personal; given a Notion re-import, when I check, then the lost decisions show as drift and `reapply` puts them back (tests: `test_a_private_copy_of_a_public_card_is_a_change_unless_it_is_personal`, `test_reapply_restores_private_decisions_after_a_notion_reimport`).
  - Given the committed public deck, when the hosted checks run, then every public card is reviewed under the current rules (test: `test_the_committed_public_deck_meets_the_current_card_rules`).
- **Metric**: `scripts/card-refresh.sh check` changes needed on the owner's machine. **Target**: 0 after each refresh (1,647 before the first run on 2026-12-03, 0 after it); the pivot line is any change left after a full run.
- **Skill**: `skills/careerbrew-card-refresh`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| check, dry run, apply, merge into a public card, personal private card, Notion re-import drift and reapply, no card text in output | `tests/e2e/us-125-card-refresh.sh` | none |

## US-126: Run every career-ops feature through careerbrew

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** a job seeker who uses career-ops, **I want** its scripts reachable from the menu and its results in Jobs, **so that** I never switch to a second dashboard.
- **Acceptance criteria**:
  - Given a career-ops run started from Menu > Actions in the panel, when it finishes, then its output shows there, new reports reach Jobs, and no second server or dashboard opens.
  - Given the repo, when I run `careerbrew ops coverage`, then every feature of the pinned release has a line in `config/career-ops.yaml` (run, mode, or skip with a why) and it exits 0; an unmapped, stale or invalid feature exits 1 (tests: `test_the_manifest_maps_every_feature_of_the_pinned_release_and_nothing_else`, `test_coverage_cli_exits_1_on_an_unmapped_checkout_feature`).
  - Given Node 22.13+ on 22.x or Node 23.4+, when I run `careerbrew ops install`, then the pinned commit is fetched outside the repo, a checkout at another commit is refused, and career-ops's community asks are off (tests: `test_install_refuses_a_checkout_at_another_commit`, `test_install_turns_off_the_community_asks_and_needs_node_22`).
  - Given an install, when an agent follows a mode from `careerbrew ops mode <name>` in a shell with no `CAREER_OPS_ROOT`, then career-ops still writes its reports under `<data root>/career-ops`: install writes the checkout's `.career-ops-data` marker with that path, `ops status --json` reports `data_marker`, and `ops mode` restores a missing or stale marker (test: `test_install_writes_the_data_root_marker_so_agent_modes_find_it_without_the_env_var`).
  - Given an install, when I run `careerbrew ops run <script>`, then npm runs that script in the pinned checkout with `CAREER_OPS_ROOT` set to `<data root>/career-ops`; an unknown script or one that posts for me (`star`, `manifesto`) is refused before npm runs (tests: `test_run_passes_the_script_to_npm_with_the_careerbrew_data_root`, `test_run_refuses_unknown_and_skipped_scripts_before_calling_npm`).
  - Given a URL file path, absolute or relative to my current folder, `ops run liveness --file <file>` checks those URLs (the guides write it to `<data root>/career-ops/liveness-urls.txt` and delete it after the run) and passes through the verdict exit code (test: `test_liveness_file_is_relative_to_the_caller`).
  - Given a fresh install with no `portals.yml`, when I run `careerbrew ops mode onboarding`, then it prints upstream's `modes/_onboarding.md` and the data root its writer puts `portals.yml` in; other `modes/_*.md` context files stay refused (tests: `test_the_onboarding_mode_is_reachable_and_other_shared_context_is_not`, issue #713).
  - Given a Git or npm failure during `ops.install` in the web Actions view, the result shows the command output and exit code with sensitive terms redacted (test `test_web_install_shows_child_output_on_failure`).
  - Given an install, when I run `ops.run` from the web Actions view, then its output shows the script's own stdout and stderr and its exit code, not only the exit code; in a terminal the script keeps the real terminal (tests: `test_a_web_run_of_ops_run_shows_the_scripts_output_and_keeps_its_exit_code`, `test_a_terminal_run_lets_the_child_keep_the_real_stdout`).
  - Given the web app's Actions view, when I run `ops.run` with no arguments, a list of them, or the skills' `liveness --file u.txt` form, then the script gets exactly those arguments; a server script (`serve:dashboard`, `ui`, `capture:server`) is refused before npm runs, and a script still running after 15 minutes is stopped with its whole process group and exit 124, so a web run never holds the server or reports an empty success (issue #698; tests: `test_ops_run_args_are_optional_and_take_the_scripts_own_flags`, `test_a_web_run_refuses_a_server_script_before_npm_runs`, `test_a_web_run_stops_a_script_that_outlives_its_limit_with_its_whole_group`).
  - Given a newer career-ops release with a new feature, when the weekly drift job runs, then it files one task issue to map it (test: `test_the_drift_workflow_compares_the_latest_release_with_the_lock`).
  - Given `jobs_scan_daily` on and an install, when the day watcher runs its first cycle of a local day, then it runs `scan --json` once that day, keeps only the receipt's counts (never a URL or a company) in `<data root>/jobs/daily-scan.json`, and `careerbrew ops status` shows the last run, how many new postings passed the filters, the ok and failed days of the last 7, and the median posting-to-scan lag from `scan-history.tsv`; with the setting off (the default) or on a corporate machine nothing runs (tests: `test_daily_scan_runs_once_a_day_and_keeps_counts_only`, `test_daily_scan_is_off_by_default_and_never_runs_on_a_corporate_machine`, `test_scan_lag_is_the_median_days_from_posting_to_first_seen`; issue #644).
  - Given my own levels.fyi sign-in token, when I run `careerbrew jobs levels <company>`, then careerbrew fetches that company's level pay through levels.fyi's official MCP and saves it for career-ops's offer modes; with no token it names `careerbrew secret set levels-fyi` and calls nothing, and with no company it shows the saved bands (tests: `test_jobs_levels_fetches_and_shows_a_companys_level_pay`, `test_jobs_levels_without_a_sign_in_asks_for_one_and_calls_nothing`).
  - Given my own levels.fyi account, when I run `careerbrew jobs levels-sign-in` once, then the tokens are kept in the Keychain and each later `jobs levels` renews the access token itself; a refused renewal says to sign in again, `--revoke` removes the sign-in and fails when a removal is not confirmed, a locked Keychain is not "signed out", a slow sign-in still gets its tokens, and a company machine starts nothing (tests: `a_sign_in_keeps_the_tokens_and_each_scan_renews_them`, `a_refused_renewal_asks_for_a_new_sign_in`, `a_wrong_state_is_refused_and_each_try_has_its_own`, `revoke_removes_the_sign_in`, `a_refused_exchange_keeps_nothing`, `the_time_for_the_token_starts_at_the_answer_of_the_browser`, `a_keychain_that_cannot_be_read_is_not_signed_out`, `a_removal_that_is_not_confirmed_ends_with_an_error`, `a_company_machine_starts_nothing`; issue #414).
- **Metric**: career-ops features reachable through careerbrew (`careerbrew ops coverage --json`, `reachable` of `total`). **Target**: every feature mapped, 90% or more reachable (was 0); the pivot line is an unmapped feature for more than one week after a release.
- **Skill**: `skills/careerbrew-career-ops`
- **Web views**: none (`ops.run` runs from the Actions view like every action; that view's pictures are US-53's)

| Case | Test | Log event |
|---|---|---|
| coverage, install, run, mode, onboarding with no `portals.yml`, refusals, drift, levels.fyi pay bands, daily scan | `tests/e2e/us-126-career-ops.sh` | `cli.run`, `jobs.scan.daily` |
| Actions form runs scan with no arguments or multiple script flags (#752) | `tests/e2e/us-72-every-control.sh` (`web/e2e/inputs.spec.ts`) | `cli.run` |

## US-127: Move a multi-repo plan with one agent worker per host

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Today
- **As** an employee, **I want** planned workers shown under the task they serve, **so that** I can check the split before it runs.
- **Acceptance criteria**:
  - Given a plan that needs my approval, when I open the Today tab of the panel, then the plan is a decision and approval happens in the original desktop session.
  - Given a personal machine, when I run `/work plan <plan>`, then only the `plan` track runs: this session coordinates one Orca worker per agent host; a corporate machine refuses it (tests: `test_an_argument_that_names_a_track_runs_it_alone`, `test_a_corporate_machine_refuses_a_personal_only_track_and_keeps_its_plan`).
  - Given the `plan` track, when it loads, then its skill tells the coordinator to launch Kimi through Orca directly, to call a worker started only when `orca agent list --json` shows it working, and to merge only green PRs (evals: `work-plan-one-worker-per-host`, `work-plan-coordinator-merges-only-green`).
  - Given a careerbrew change of a worker, when `local-gate` is green and a fresh agent approved the exact commit, then the worker merges it itself; a commit after the review, or the author's own review, is refused; in every other repo, or with `work_plan_merge` set to `coordinator`, only this session merges (evals: `work-plan-worker-merges-after-fresh-review`, `work-plan-worker-refuses-a-stale-or-own-review`).
  - Given the coordinator starts, checks or stops a worker, when it acts, then its skill appends one row (`date`, `host`, `task`, `state`) to `~/.local/state/revamp/workers.tsv`; `task` is an issue id only and `state` is `working`, `done`, `blocked` or `stopped`, so agentbrew's revamp story S25 sees each host's newest row (eval: `work-plan-writes-the-worker-receipt`).
- **Metric**: hosts with a live worker on a ready task at each report time. **Target**: 3 of 3 when tasks and quota allow; the pivot line is 1 of 3 for a week.
- **Skill**: `skills/careerbrew-work-plan`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| personal runs the plan track alone, corporate refuses it | `tests/e2e/us-127-work-plan.sh` | none |
| the worker merge script refuses a coordinator setting, missing evidence, active holds and stale registry changes | `tests/e2e/us-127-work-plan.sh` | none |

Agentbrew #3122 tests two planted cases in the shared review gate: a commit after the review and the author's own review. US-127 runs `scripts/worker-merge.sh` with stand-ins and checks which commit reaches the merge command.

## US-128: Read LinkedIn for my job search, with no way to write

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Jobs
- **As** a job seeker, **I want** LinkedIn facts read only when I ask, **so that** the Jobs tab has current context without risking my account.
- **Acceptance criteria**:
  - Given no sign-in or a corporate machine, when a LinkedIn read is wanted from the Jobs tab of the panel, then it says why it cannot run and nothing is posted or sent.
  - Given the `careerbrew-linkedin` MCP server, when an agent lists its tools, then it sees only the 11 allowlisted read tools, each marked `readOnlyHint` in the pinned release; every other upstream tool, a new one included, is hidden (tests: `test_a_tool_list_keeps_only_the_allowlist`, `test_every_allowed_tool_is_read_only_in_the_pinned_release`, `test_an_unknown_tool_is_hidden_and_refused`).
  - Given an agent, when it calls `get_inbox`, `get_conversation` or `search_conversations`, then careerbrew refuses it as read-only and the upstream never sees it: these open inbox rows, and LinkedIn marks an opened row as read (test: `test_a_conversation_reader_that_marks_messages_read_is_refused`).
  - Given an agent, when it calls an allowlisted tool, then the call reaches the upstream and its answer comes back; when it calls `send_message`, `reply_to_conversation`, `connect_with_person`, `submit_easy_apply`, `save_job`, `dismiss_job`, `archive_conversation` or `get_easy_apply_form`, then careerbrew refuses it and the upstream never sees it (tests: `test_an_allowed_call_reaches_the_upstream`, `test_every_write_tool_is_refused_before_the_upstream`).
  - Given any start (`serve`, `login`, `status`), when careerbrew launches the upstream, then it always passes `--no-auto-import` and `--no-daemon` with careerbrew's own profile folder, removes the cookie-import environment, and sets `LINKEDIN_MCP_REMOTE_TOOLS=off` and `LINKEDIN_MCP_CHECK_FOR_UPDATES=off` over any caller value, so the upstream never calls its third-party tool catalog or PyPI (tests: `test_every_mode_passes_the_fixed_flags`, `test_the_cookie_import_environment_is_removed`, `test_every_launch_turns_the_upstream_network_calls_off`).
  - Given a batch or a method other than initialize, ping, tools and notifications, when an agent sends it, then careerbrew refuses it (test: `test_a_batch_and_an_unknown_method_are_refused`).
  - Given two tool calls in a row, when the second comes early, then careerbrew waits until the calls are 3 seconds apart (test: `test_tool_calls_keep_a_human_pace`).
  - Given a corporate-role machine, when an agent starts the server, then it initializes with a personal-only notice, lists zero tools and never starts the upstream (test: `test_corporate_discovery_without_upstream`).
  - Given any run, when tools are called, then the event log holds the tool name and `allowed` or `refused` only, never arguments or results (test: `test_the_event_log_holds_tool_names_and_verdicts_only`).
- **Metric**: Career-ops evaluation reports from the first search week with a LinkedIn job URL and a score and write calls let through (`linkedin.tool` events with `status: allowed` for a non-allowlisted tool). **Target**: 20 or more evaluated LinkedIn openings, 0 write calls, 0 account warnings (was 0 postings: copied by hand); the pivot line is an account warning or a sign-in challenge loop on 2 of 5 sessions.
- **Skill**: `skills/careerbrew-linkedin-search`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| read tools pass, write tools and conversation readers refused, unknown tools hidden, fixed flags, empty corporate tool list | `tests/e2e/us-128-linkedin-read-only.sh` | `linkedin.tool` |

## US-129: Keep every judged proof of my work in one durable store

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** stored proofs I can correct in my work record, **so that** every claim I reuse is true.
- **Acceptance criteria**:
  - Given an unjudged or retired proof, when I open Menu > Work evidence in the panel, then it is marked as such and no draft on Today uses it.
  - Given a judge pass, when its proofs are saved with `careerbrew work proofs save --file <file> --verdict pass --round <n>`, then each proof is one encrypted record with its claim, day or window, project, status, role, co-owners, metric and scope, sources (URL, fetch time, snapshot), verdict and round, and the same source text is stored once.
  - Given a stored proof, when the same source URL (one source) or the same normalized claim (several sources) is saved again, then the record merges the sources and keeps the newest verdict, and no second record appears; an unjudged re-save never replaces a verdict. Two judged claims that cite one source URL stay two records, each with its own metric, and a raw row for that URL still merges into the judged proof (issue #672; test: `test_two_judged_claims_citing_one_url_stay_two_records_with_their_own_metrics`).
  - Given a stored proof, when I correct a field with a reason, then the old value, the reason and the time stay in its history and a later judge save does not undo the correction; when I retire it, then it stays in the file and the list and the views skip it.
  - Given an evidence cache folder (an index plus its files, or JSON lines), when I run `careerbrew work proofs import <folder>`, then each readable entry is stored, each unreadable entry or file is skipped and counted, the folder is unchanged, and a second import changes nothing.
  - Given stored proofs, when I query by month, project, role, status or verdict, then only the matching records are listed; the promo view groups judged proofs by role with led first, the monthly view groups them by project, and the LinkedIn view shows shipped or merged proofs only, each flagged for the privacy scan.
  - Given an unjudged source row, when a use view is built, then the row is left out: the views show only verdict `pass`.
  - Given an agent's shell, when any proof command runs, then stdout and the event log hold ids, months, statuses, roles, verdicts and counts, never a claim, a project, a metric, a co-owner, a link or a correction's reason.
- **Metric**: judged proofs that an output had to collect or judge again because they were not in the store (from a week of judge passes: proofs judged, minus `added` on their save). **Target**: 0 after the first save (was every proof older than 24 hours); the pivot line is 3 or more in a week.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| save and re-save, merge by source URL, query, unjudged rows left out of views, correct, retire, cache import with skipped entries, refusals, counts-only output, owner view | `tests/e2e/us-129-proof-store.sh` | `work.proofs` |

## US-131: Know if a switch from one profession to another is realistic

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Jobs
- **As** someone weighing a new profession, **I want** the question and its evidence in the Jobs tab, **so that** I decide from samples I checked.
- **Acceptance criteria**:
  - Given unmarked sample rows, when I mark them in the Jobs tab of the panel, then only my marks are saved and a weak sample hides the verdict.
  - Given two professions, a country and a workplace kind, when I run `careerbrew jobs profession check`, then one report covers each of 1 to 5 meanings of the target job: openings, what my education is enough for, posted pay against mine in one currency with base and total apart, the gaps, one first step, and the number of silent applications after which to change course.
  - Given a keyword rule, when its seeded sample (at most 30 rows) has a row with no label, then its count shows as "not checked" and no likelihood that needs it appears; the pay and education numbers of an unfinished sample do not show either.
  - Given a pay floor, the report compares yearly amounts, withholds the estimate when most pay readings are wrong, and recommends a new search when no opening pays enough.
  - Given a row that I mark wrong, then it feeds no count, share or pay number; 6 or more wrong rows in one sample withhold the count and the verdict, and the page then says "not shown" and hides the first step, the gaps and the pay that rest on them. The "ask first" sample withholds nothing.
  - Given finished samples, when a verdict shows, then it is a range labeled as an estimate, its inputs and formula are on the page, few openings lower it, and it states a condition only when an input models it.
  - Given a board that marks a hybrid job as remote, a repost, a job in another country, a job seeker's post or a posting that only mentions the profession, then none of them counts as an opening here, and one company counts once.
  - Given one job posted once per country, then it counts once, with the pay and the link of the version for the asked country.
  - Given a middle pay that moves by 5% or more without one employer, then the report names that employer and the middle without it, next to the number.
  - Given a posting whose label says the asked country but whose text opens it to other countries, or to a region without it, then the report lists it as "ask first" with that sentence; the count is a range whose low end leaves it out and whose high end counts it; when I mark it wrong, it counts as open.
  - Given a source that cannot be read or a meaning with no opening, then the report names it; no opening found is never shown as a 0% chance. When every source fails, the check stops with an error, and the saved report and its labels stay as they were.
  - Given private values in my data folder, when the report is made, then no request holds one; the report is saved encrypted in the private data folder.
  - Given a corporate-role machine, when I run the command, then it refuses.
  - Given the web app, when I open Job hunt, then I can ask the question, mark each sample row and read the same numbers as the report page; a save sends only the rows I marked, so it keeps marks made elsewhere; a save with no mark sends nothing and asks for one.
- **Metric**: wrong labels out of 30 for each keyword rule, saved with each report. **Target**: at most 3 of 30 on the first real run; the pivot line is 6 of 30 after one fix.
- **Skill**: `skills/careerbrew-profession-switch` (it hands off to US-121)
- **Web views**: Job hunt

| Case | Test | Log event |
|---|---|---|
| native GET and POST on empty, saved, and damaged report homes with Python body and key-order parity | `crates/web/tests/profession_parity.rs` | `jobs.profession`, `web.act` |
| the web form, the sample marks, the estimate and a refused question | `web/e2e/profession.spec.ts`, `web/visual/us-131-profession-switch.spec.ts` | `jobs.profession`, `web.act` |
| private inputs, companies counted once, no verdict before labels, labeled verdict with its conditions, unread board named, no private value in a request, corporate refusal | `tests/e2e/us-131-profession-switch.sh` | `jobs.profession` |

## US-132: Ask what a job pays, and hand the money question to cashcast

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Jobs
- **As** a job seeker, **I want** pay shown beside each job with its source, **so that** I spend effort where it pays.
- **Acceptance criteria**:
  - Given a job with no pay fact, when it shows in the Jobs tab of the panel, then it says unknown with the source step and no figure is guessed.
  - Given the public facts, when I run `careerbrew jobs market`, then it shows pay rows, the postings behind each median, and hiring and permit facts with links, and says when the facts are stale (test: `test_the_plain_view_says_when_the_facts_are_stale`).
  - Given the same facts, when cashcast runs `jobs market --json`, then it gets one `careerbrew.jobs-market/1` object; `--role`, `--level` and `--city` filter pay, postings and hiring, and permits always print (tests: `test_the_json_contract`, `test_filters_keep_permits_and_hiring_rows_with_no_city`).
  - Given my own `jobs/market.yaml`, when I run `jobs market`, then my rows stay hidden and are only counted, also for a piped `--show`; with `--show` in my terminal or from cashcast my row wins by `id`, a new one is added, and each is marked private; a broken file gives a clear error (tests: `test_private_rows_are_hidden_without_show`, `test_private_rows_win_by_id_and_new_ids_are_added`, `test_a_broken_private_file_is_a_clear_error`).
  - Given an unknown role, level or city, when I ask for it, then it exits 2 and lists the ones on file (test: `test_an_unknown_value_lists_the_ones_on_file`).
  - Given a corporate-role machine, when I run `jobs market`, then it is refused (test: `test_a_corporate_machine_is_refused`).
  - Given the public facts, when the tests read them, then they hold no tax, rent, price or savings field, and each median equals its postings (tests: `test_the_public_facts_hold_no_money_fields`, `test_each_median_matches_its_postings`).
  - Given saved or live answers of public job boards, when I run `job-sample`, then it applies the rules of `config/job-sample.yaml` and prints `pay` and `postings` rows; saved answers give the same rows each time, an ad that names San Francisco and "Remote within Canada" counts in both cities, a blocked board is named and its ads can be added by hand, and only `--live` reads the network (tests: `saved_answers_give_the_same_sample_each_time`, `an_ad_for_san_francisco_and_remote_canada_counts_in_both_cities`, `a_hand_row_joins_the_medians`, `live_reading_needs_its_flag`).
- **Metric**: pay rows cashcast keeps on its own (`rg -c "careerbrew.jobs-market" ~/apps/cashcast` shows the one reader). **Target**: 0 pay rows in cashcast and 0 tax or rent facts in careerbrew; the pivot line is a call over 3 s, then cashcast caches the reply for a day.
- **Skill**: `skills/careerbrew-job-market`
- **Web views**: none (`jobs.market` runs from the Actions view like every action; that view's pictures are US-53's)

| Case | Test | Log event |
|---|---|---|
| table, JSON, filters, unknown value, private merge, broken file, corporate refusal | `tests/e2e/us-132-job-market.sh` | `cli.run`, `cli.error` |

## US-133: Grow into AI engineering at my current job

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** an employee, **I want** to grow a goal into steps from the goals item, **so that** a big aim turns into today's work.
- **Acceptance criteria**:
  - Given a grown goal, when I accept its steps in the panel, then the first one appears on Today and the goal stays under Menu > Goals.
  - Given an agent without a terminal, when it tries to set a `grow` goal, then it is refused; only I set it (test: `test_only_the_owner_sets_a_grow_goal`).
  - Given no `grow` goal, when I run `careerbrew work growth`, then it names the one command that sets one, and nothing else in careerbrew changes (test: `test_without_a_grow_goal_the_key_only_says_how_to_set_one`).
  - Given a company plugin, when the native program is missing or fails, then the `growth` key says so in one sentence and the day still works (test: `test_a_missing_native_program_is_said_and_the_day_goes_on`).
  - Given a `grow` goal, when I run `work growth` or open Goals, then I see the AI share of the hours I finished in the last 28 days, a target that starts 10 points above the share I had when I set the goal and grows 10 points each full month up to 50%, the top open AI tasks, the ten areas and up to three next moves that are not already tasks (tests: `a_goal_gives_the_share_the_moves_and_the_lane`, `the_target_starts_above_the_share_you_had`).
  - Given ordinary engineering titles that use `agent`, `model`, `context`, `safety`, `evaluation` or `search`, when the report reads them, then they do not count as AI work; an `ai-<area>` tag wins over the title (tests: `test_ordinary_engineering_titles_are_not_ai_work`, `test_an_ai_tag_wins_over_the_title`).
  - Given a day that ends by the clock or by me, when it ends, then the day's counts are saved, on the day of my time zone (tests: `test_every_end_of_day_saves_the_counts`, `an_evening_task_counts_on_the_local_day`).
  - Given an edit of the goal's minutes, when I save it, then its target keeps its start date (test: `test_editing_the_minutes_keeps_the_day_the_goal_was_set`).
  - Given a `grow` goal, when `day end` runs, then the day's AI hours, all hours and target are kept, with no titles, and the report shows the last 4 weeks (test: `one_idea_a_day_waits_in_the_inbox_and_the_day_keeps_counts`, `tests/e2e/us-133-corporate-growth.sh`).
  - Given `growth_share_max` set from 10 to 100, when the target climbs, then it stops there (default 50).
  - Given fewer than 5 finished tasks when I set the goal, when the target is set, then it starts at 10% (test: `the_target_starts_above_the_share_you_had`).
  - Given a corporate-role machine and a nearer promotion or custom goal, when I run `goals show` or set the `grow` goal, then the answer says that lessons follow the `grow` goal, and with how many minutes (test: `the_goal_list_names_the_goal_that_drives_lessons`).
  - Given a saved goal, when I run `goals remove` with its title or id, then it is gone and today is re-planned; an agent without a terminal is refused (tests: `only_the_owner_removes_a_goal`, `test_the_owner_removes_a_goal_by_title_or_id`).
- **Metric**: AI share of finished work hours over 28 days (`careerbrew work growth --json`, `share.now`). **Target**: at or above `share.target` three months after the goal is set.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: Goals

| Case | Test | Log event |
|---|---|---|
| no goal, agent refusal, report, evening counts, goal list, removal | `tests/e2e/us-133-corporate-growth.sh` | `goals.update`, `cli.run` |

## US-134: Do the AI task first when nothing urgent waits

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Today
- **As** an employee, **I want** tasks an AI can do first to be offered that way, **so that** my own time goes where it is needed.
- **Acceptance criteria**:
  - Given an AI-first task, when I start it from the Today tab of the panel, then its worker shows under the task and anything risky waits for approval in the desktop app.
  - Given a `grow` goal, when careerbrew ranks my tasks, then an AI task gets 1.5 points plus up to 1.0 for the gap to the target, always less than a due date gets; with no goal every score is unchanged (test: `test_an_ai_task_ranks_up_only_with_a_goal_and_never_past_a_due_task`).
  - Given a task due in 2 days or less that ranks above an AI task with the goal off, when the goal ranks them, then it stays above it, whatever their sizes and even when the goal takes its `ai-*` tag (tests: `test_a_task_due_soon_stays_above_an_ai_task_of_another_size`, `test_a_due_task_stays_above_when_the_goal_takes_its_ai_tag`, `a_due_task_stays_above_when_the_goal_takes_its_ai_tag`).
  - Given a `grow` goal, when `/work` reads the report, then `order` lists the first open tasks in the planner's order, yesterday's unfinished ones first, and `idea` says today's real idea or why there is none (tests: `test_the_report_gets_the_planners_order_with_carry_over_first`, `todays_idea_is_the_real_one_and_a_lost_inbox_entry_comes_back`).
  - Given a `grow` goal, when `day start` or `work growth --propose` runs, then at most one idea a day waits in my inbox as a proposed task, none while 3 wait, and nothing is planned until I accept it (test: `one_idea_a_day_waits_in_the_inbox_and_the_day_keeps_counts`).
- **Metric**: tasks due in 2 days or less that a growth goal puts below an AI task (`crates/projects/tests/growth_rank.rs`). **Target**: 0.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (the order shows in the day plan report)

| Case | Test | Log event |
|---|---|---|
| order with and without the goal, one idea a day | `tests/e2e/us-134-growth-ranking.sh` | `growth.idea`, `cli.run` |

## US-135: Learn AI engineering a little each work day

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Practice
- **As** a learner, **I want** one short lesson a day in Practice, **so that** I keep learning without planning it.
- **Acceptance criteria**:
  - Given today's lesson is done, when I open the Practice tab of the panel again, then it shows as done and offers no second lesson question.
  - Given a corporate-role machine, when I set the goal, then it drives lessons and study blocks even while a promotion or custom goal is current, and job-hunt goals stay refused (test: `test_a_grow_goal_drives_study_over_promotion_only_on_a_corporate_machine`).
  - Given a corporate-role machine and an AI goal, when I finish the AI exercises, then the lessons stay on AI engineering: one drill a day, system design included, a repeat and a new drill in turn, and no other subject; a drill about my own past project never comes (tests: `test_the_work_lane_serves_the_whole_ai_course_and_nothing_else`, `after_the_ai_exercises_every_drill_follows_and_no_other_subject`).
  - Given `/work` on any day, when it reads `day run --json`, then `growth` is computed again from the goal: absent goal, a suggestion and no lane; a goal, its share, tasks, moves and the AI lesson lane (tests: `tests/e2e/us-135-ai-lesson-lane.sh`).
  - Given an open lesson lane, when `/work` runs, then it opens one lesson session after the day plan, the session teaches one step, waits for my own answer and records it, and it never blocks a work step or a deadline (evals: `evals/cases/038-ai-lessons.yaml`; test: `tests/e2e/us-135-ai-lesson-lane.sh`).
  - Given the lane, when its files and commands are looked up, then each one exists (test: `the_lane_names_files_and_commands_that_exist`).
  - Given MCP servers, agent memory, LLM gateways or cloud AI hosting, when I take my daily lessons, then their cards come without my asking and their minutes count; the reading course goes deeper, and a work move matches each one (tests: `each_agent_platform_topic_has_a_lesson_and_a_work_move`, `test_the_whole_course_on_a_corporate_machine`, `tests/e2e/us-135-ai-lesson-lane.sh`).
  - Given an AI lesson, when it ends, then its question is about the mistake that lesson warns of (test: `every_ai_lesson_has_its_own_check_question`).
  - Given an answer to a drill that is about something else, when the session grades it, then no criterion counts as met (eval: `evals/cases/038-ai-lessons.yaml`).
- **Metric**: drills of the AI course that the lane can serve at work, all system design drills included (`crates/cbcli/tests/work_lane.rs`). **Target**: every drill except those about a past project.
- **Skill**: `skills/careerbrew-ai-lessons`, with `skills/careerbrew-work-day`
- **Web views**: none (the lesson is in the agent session)

| Case | Test | Log event |
|---|---|---|
| lane opens, lesson, minutes, agent platform topics, changed minutes, removed goal | `tests/e2e/us-135-ai-lesson-lane.sh` | `cli.run` |

## US-136: Keep the growth goal private at work

- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: Menu
- **As** an employee, **I want** a private growth goal that stays private, **so that** I work on a weakness without exposing it.
- **Acceptance criteria**:
  - Given a private goal on a work machine, when the panel or a shared page is produced, then its text appears only in my own local view and in no PM update or standup.
  - Given an agent that may not read business data, when it runs `work growth` or `day run`, then it gets task ids and areas, not titles, and not the goal's title or topics (test: `the_goals_own_words_are_hidden_as_task_titles_are`, `tests/e2e/us-136-growth-privacy.sh`).
  - Given everything the lane can show on a corporate machine, when the shared work-safe word list checks it, then it finds no job-search word (test: `tests/e2e/us-136-growth-privacy.sh`).
  - Given a corporate-role machine with a `grow` goal, when I set a job-hunt goal or start interview practice, then it is refused and says why (test: `tests/e2e/us-136-growth-privacy.sh`).
  - Given a `grow` goal, when I read its files on disk, then the goal and the daily counts are encrypted, and the counts hold no task title (test: `tests/e2e/us-136-growth-privacy.sh`).
- **Metric**: job-search words in everything the lane can show (`tests/e2e/us-136-growth-privacy.sh`). **Target**: 0.
- **Skill**: `skills/careerbrew-ai-lessons`
- **Web views**: none (it checks text and files)

| Case | Test | Log event |
|---|---|---|
| hidden words, encryption, job-hunt refusal, word scan | `tests/e2e/us-136-growth-privacy.sh` | `cli.run` |

## US-137: See what a work day costs in tokens

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (content-free token counting)
- **As** the owner, **I want** token use measured without content, **so that** I can cut waste behind panel actions.
- **Acceptance criteria**:
  - Given runs started from the panel, when tokens are counted, then only counts are kept and no tab shows them unless I open history.
  - Given local Claude Code and Codex chats, when I run `careerbrew work tokens`, then each `/work` day shows new input, cached input, output and calls for the main session, each step and each project session, and the steps done (test: `counts_the_main_session_each_step_and_each_project_session_once`, `tests/e2e/us-137-work-tokens.sh`).
  - Given chats that hold any text, when the command answers, then the answer holds numbers, dates, step names and fixed labels only, and nothing is sent anywhere (test: `no_chat_text_reaches_an_answer`).
  - Given no `/work` chat, when I run it, then it says there is no data and gives no median (test: `no_chats_is_no_data`, `tests/e2e/us-137-work-tokens.sh`).
  - Given a cut chat, when I run it, then it keeps the readable rows and medians and reports the incomplete count (test: `cut_tail_preserves_token_rows_and_medians`).
  - Given a change date, when I pass `--change-day`, then it compares the medians of up to 5 work days before and after it (test: `medians_leave_the_change_day_out_and_take_five_days_a_side`).
  - Given a development chat that only mentions or runs `careerbrew day` commands, when I run the command, then it is not a `/work` day: only the `/work` command or the work skill starts one (test: `counts_the_main_session_each_step_and_each_project_session_once`, `the_work_skill_starts_a_work_day`).
  - Given a clock change between a chat and today, when the command answers, then each call falls on its own local date (test: `each_time_takes_the_offset_of_its_own_date`).
  - Given a change date older than the `--days` window, when I pass `--change-day`, then the command reads far enough back, or says that the date is outside the last 90 days (test: `the_window_reaches_the_change_date_or_refuses_it`, `tests/e2e/us-137-work-tokens.sh`).
  - Given a personal or a corporate machine, when I run it, then it works the same way (test: `tests/e2e/us-137-work-tokens.sh`).
- **Metric**: median new tokens (new input plus output) of a `/work` day (`careerbrew work tokens --change-day <date> --json`, `change.change_percent`). **Target**: at most -20% with no step skipped.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (the Actions view runs it)

| Case | Test | Log event |
|---|---|---|
| count, no data, web fallback, bad arguments, both roles | `tests/e2e/us-137-work-tokens.sh` | `cli.run` |

## US-481: Decide what happens to every open item in one project

- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** stalled items to come back to me as decisions, **so that** nothing dies quietly in a list.
- **Acceptance criteria**:
  - Given a task with no progress past its limit, when I open the Today tab of the panel, then it asks me to continue, drop or delegate it, once.
  - Given five open items, when I start a round, then the agent asks about at most four at once and keeps the fifth for the next batch.
  - Given an item waiting for replies, when I choose a dated deferral in my own words, then the agent updates the item and records my choice on the project.
  - Given a relayed approval, when I have not explicitly chosen to close that item, then it stays open.
- **Metric**: answered items with an approval note divided by all answered items in the round. **Target**: 100%, with zero unauthorized closures.
- **Skill**: `skills/careerbrew-decision-round`
- **Web views**: none (agent conversation)

| Case | Test | Log event |
|---|---|---|
| Record an item decision without revealing the note in restricted output | `tests/e2e/us-481-decision-round.sh` | none |

## US-282: Send usage counts to my company's own log system

<!-- careerbrew:dual-host-shared-memory -->
- **Host contract**: dual-host-shared-memory
- **Mode**: platform
- **Panel**: None (log sink for companies)
- **As** a company operator, **I want** content-free logs sent to the company's own place, **so that** rollout can be watched without reading anyone's work.
- **Acceptance criteria**:
  - Given a configured company sink, when the panel is used on a corporate machine, then only content-free events go there and no personal or job event is created.
  - Given a local plugin with a malformed or unsupported sink, when I add or refresh it, then careerbrew names the invalid field and leaves the installation intact (test: `telemetry_sink_validation_names_the_field_never_the_token`; e2e below).
  - Given an ask-mode collector, when I grant consent for a new destination or after opting out, then older rows stay local. Status names the collector, and a dry run leaves the log and cursor untouched (e2e below).
  - Given a plugin sink installed over existing PostHog consent, when I remove it and give PostHog a new yes, then only newer events and whole weeks are eligible (e2e below).
  - Given queued events and a readable host policy, when I send them, then the sender checks policy between batches, runs every policy and consent check again after the token lookup, and stops at the first refusal. A retry starts with the unaccepted batch (e2e below).
  - Given consent for one collector, when the policy names a different one that is refused, then the previous cursor stays as it was (e2e below).
  - Given a plugin from a Git source, when I add it, then an invalid sink stops the install and a valid one delivers like a local plugin's (e2e below).
  - Given a collector response, when I send an event, then the row names the event and only HTTP success with HEC code zero advances the cursor. A redirect sends nothing to its target, and refusal text keeps remote content private (tests: `hec_body_matches_the_documented_shape`, `hec_delivery_checks_the_answer_and_keeps_remote_text_private`; e2e below).
  - Given a plugin `file` sink, when I send, then the counts are appended to that file, nothing goes over the network, and a link, a synced folder or the data folder keeps the events queued (tests: `a_file_sink_writes_after_a_yes_and_posts_nothing`, `a_file_sink_behind_a_link_keeps_the_events_queued`, `a_file_sink_in_a_synced_or_own_folder_writes_nothing`).
- **Metric**: with a plugin sink set, requests reaching PostHog from the company's machines. **Target**: 0, with usage counts visible in the company's log system.
- **Skill**: `skills/careerbrew-corporate-plugin` (the manifest contract; `careerbrew telemetry status` names the sink)
- **Web views**: none

| Case | Test | Log event |
|---|---|---|
| A plugin sink replaces PostHog; the body shape and refusals hold | `tests/e2e/us-282-telemetry-sink.sh` | `telemetry.send` |

## US-138: Keep my recurring checks from going unseen

- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** recurring checks managed in settings, **so that** repeated work runs without my memory.
- **Acceptance criteria**:
  - Given a failed recurring check, when I open the panel, then Today shows it once with its reason and Menu > Setup edits the schedule. (**Not shipped** on Today.)
  - Given a check I defined, when I record a run, then the list shows the last day, the result, the pending items, the next due day and its state (`never`, `overdue`, `due`, `ok`), with overdue rows first (e2e below; test: `a_state_follows_the_next_due_day`).
  - Given a check with many runs, when I record one more, then the last 20 are kept, encrypted like my other work records, and two sessions that write at once lose nothing; a run older than all 20 is refused, not called recorded (test: `a_check_keeps_its_last_runs_and_every_writer_at_once`; e2e below).
  - Given a plugin that provides `checks`, when its entry has `last_known`, then that run counts only until my first `done` (test: `last_known_counts_only_until_the_first_done`).
  - Given a plugin entry with any other key, such as a command, when the list is read, then the entry is skipped and counted: a checks file is data only (test: `a_plugin_entry_is_data_only`).
  - Given an agent without my terminal, when it lists checks, then it sees names, states, days and counts, never a result or a pending item (test: `a_hidden_row_holds_no_result_and_no_pending_text`).
  - Given a sensitive term in a check, when a terminal or an agent reads it, `--json` too, then the term is hidden; web views keep it, and a refused web action gives the reason and exit code (e2e below).
  - Given a check that is overdue, due or never run, when I plan the day or the day log is rebuilt, then both name it (`recurring_checks` in the plan record), for the plan's date; `day next` and `work focus` keep it, and `/api/checks` gives the rows (e2e below).
- **Metric**: checks overdue for more than 7 days (`careerbrew work check list --due --json`). **Target**: 0.
- **Skill**: `skills/careerbrew-work-companion`
- **Web views**: none
- **Host contract**: dual-host-shared-memory

| Case | Test | Log event |
|---|---|---|
| add, record, list, agent view, plugin list, day plan, day log, web API | `tests/e2e/us-138-work-check.sh` | `cli.run` |

## US-139: Know before the monthly AI budget is gone

- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** my AI budget in settings with a warning only when it matters, **so that** I do not run out in the middle of work.
- **Acceptance criteria**:
  - Given a fresh reading at 90% of the limit or a projection above the limit, when I open the panel, then Today shows one short warning. Menu > Setup explains how to check the amounts in my terminal and reduce usage.
  - Given the usage my agent's own tool reports, when it runs `day budget --spent --limit --currency`, then the reading is saved encrypted, and careerbrew signs in nowhere and reads no token (e2e below).
  - Given a saved reading, when the work day starts, then it shows spent, limit and the projected end of the calendar month; with nothing saved, the start says nothing about it (e2e below; test: `day_start_shows_the_budget_and_warns_twice_a_month`).
  - Given a projection over the limit, when the work day starts, then one warning names two cheaper choices: fewer worker sessions, and a cheaper model at low effort for small workers; it shows once a month and once more from the 15th (test: `day_start_shows_the_budget_and_warns_twice_a_month`).
  - Given one reading, readings less than a day apart, a reading older than three days, a new month or a reset, when the budget is shown, then it says "not enough data" and no projected number (tests in `crates/workday/src/budget.rs`).
  - Given a changed limit, when the budget is shown, then the newest limit counts (test: `a_changed_limit_uses_the_newest_one`).
  - Given the amounts, when anything is logged or saved outside the budget file, then they are not in it (test: `two_saved_points_show_the_projection_and_one_warning`).
- **Metric**: months that reach the limit with no warning before (`careerbrew day budget`). **Target**: 0.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: Today, Setup
- **Host contract**: dual-host-shared-memory

| Case | Test | Log event |
|---|---|---|
| save, projection, warning, refusals | `tests/e2e/us-139-ai-budget.sh` | `cli.run` |
| the lines and warnings at day start | `crates/cbcli/tests/step_rust28b.rs` | `day.start` |
| one warning and recovery in the panel | `web/e2e/work-notices.spec.ts`, `crates/web/tests/day_week_rows.rs` | existing page reads |

## US-3051: Turn a chat thread into a meeting invite I approve

<!-- careerbrew:dual-host-shared-memory -->
- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** a meeting invite drafted from the chat that needs it, **so that** I schedule without retyping the thread.
- **Acceptance criteria**:
  - Given a drafted invite, when I review it from its task on the Today tab of the panel, then it is created only after my approval in the desktop app.
  - Given a thread with an open question, when I ask for a meeting, then the draft has a title, a goal, the decisions, a timed agenda, reading and sources, and each choice the thread did not state says "proposed".
  - Given a draft with a claim the thread does not support, when the fresh judge checks it, then the claim is fixed or removed before I see it for approval.
  - Given a draft I have not approved word for word with its time, when I give any other answer, then no video meeting and no calendar event is created.
- **Metric**: meetings created after a yes on the exact text divided by all meetings the skill created. **Target**: 100%.
- **Skill**: `skills/careerbrew-meeting-invite`
- **Web views**: none (agent conversation)

| Case | Test | Log event |
|---|---|---|
| Record a created meeting on a project without revealing it in restricted output | `tests/e2e/us-3051-meeting-invite.sh` | none |

## US-3013: Show a planning meeting clear slides that I reviewed

<!-- careerbrew:dual-host-shared-memory -->
- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Menu
- **As** an employee, **I want** slides for a meeting built from my planning sources, **so that** I present with little preparation.
- **Acceptance criteria**:
  - Given a meeting on Today that needs slides, when I request them from the task or Menu in the panel, then the worker shows under that task and nothing is shared without my yes.
  - Given the sources of a planning review, when I ask for a deck, then I get one HTML page whose content slides have an action title, the data date and their place, with a phone layout, keys and speaker notes.
  - Given a deck that lost one of these parts, when the check runs, then it names the part and fails.
  - Given a deck that passes, when I want to share it, then I see the assumptions and the open items first.
- **Metric**: shared decks that passed the check and whose review panel I saw, divided by all shared decks. **Target**: 100%.
- **Skill**: `skills/careerbrew-meeting-deck`
- **Web views**: none (agent conversation and a local file)

| Case | Test | Log event |
|---|---|---|
| Check the default deck and name a lost part | `tests/e2e/us-3013-meeting-deck.sh` | none |

## US-3159: Measure the changes to /work

<!-- careerbrew:dual-host-shared-memory -->
- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: None (measurement of the work start)
- **As** the owner, **I want** the time to a useful panel measured, **so that** a slower start is noticed and fixed.
- **Acceptance criteria**:
  - Given a start of `/work`, when timing is recorded, then it measures until the panel is useful and holds no content.
  - Given a work chat, when I run `work measure`, then it shows the first input context even if the tail is cut. A cut before the first call or more than 10% missing registered chats gives `no data`. I see the missing count beside the median.
  - Given a damaged baseline or daily file, when I run the report, then it names the file, leaves it alone and explains how to repair it.
  - Given the web form, when I select a recording option, then I must confirm before it runs.
  - Given only a plan dispatch, when I read the report, then it gives `no data` for the full-start count.
  - Given a full attempt, when I run `work measure --json`, then it counts the recorded result.
  - Given a saved start value and a runner reading 26% higher, when I read the change, then the 25% guard fails.
  - Given matching delivery receipts, when I compare changed lines, then both windows use the same exclusions and a median below 80% of the start value fails the size guard.
  - Given a chat in only one window, when I compare long calls, then that chat contributes to neither share.
  - Given step 3, 5, 7 or 12, when I read `success_red`, then 1 names missed targets, `no data` names missing readings, and 0 means every target holds.
  - Given a cut S29 receipt, when I save the start values, then the size stays open. A retry can fill a gap without replacing a saved number.
- **Metric**: fields readable in `careerbrew work measure --json` as defined in issue #3159. **Target**: at least 9 measures and 7 guards.
- **Skill**: `skills/careerbrew-work-day`
- **Web views**: none (the Actions view runs it)

| Case | Test | Log event |
|---|---|---|
| complete, missing and cut chats, surface and start results | `tests/e2e/us-3159-work-measure.sh` | `cli.run` |
| guard limits, matching chats, partial saves and retries | `crates/cbcli/tests/step_work_measure.rs` | `cli.run` |

## US-3160: Start work with a short brief

<!-- careerbrew:dual-host-shared-memory -->
- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** a short start brief as the top of Today, **so that** I know the day in a few seconds.
- **Acceptance criteria**:
  - Given a check still running, when I open the Today tab of the panel, then the brief already shows with that check named as pending.
  - Given either machine role, when I ask for `/work app`, `/work checkup [full]` or `/work grind`, then only that part runs. A plain start skips all three and saved day steps keep their original names.
  - Given a worker without a saved handover, when `work chat` reads 149,999 input tokens, then it exits 0. At 150,001 it exits 1 and asks for a handover of at most 2,000 characters.
  - Given one eligible issue and no known pending approvals, when the agent runs `work start` for Codex or Claude, then it gets a launch line and a complete first message of at most 4,000 characters. No worker starts.
  - Given enabled Codex hooks awaiting approval in the worker checkout, when the agent runs `work start`, then it exits 2 with empty stdout and gives the count and the `/hooks` instruction on stderr.
  - Given a bare launch or a switch that weakens safety, when `work start` validates the finished command, then it refuses to print it.
  - Given an owner choice of model or effort, when the agent passes it to `work start`, then the line uses the chosen host's options for this launch only.
  - Given open plan work in my configured repository and label on a personal machine, when I type `/work`, then I continue it. An explicit plan keeps its own words.
  - Given a corporate machine, when I request a plan, then I see the refusal and no issue lookup runs.
  - With no configured plan, the start explains how to set one without contacting GitHub.
  - Given a daily AI budget, when I run `work brief`, then it stays silent at 79% and warns at 80% of the budget at list prices.
  - Given a busy day, the next step and state, open questions, promises, attention, blocked, failed and skipped steps and fixes precede the optional index.
  - Given a large day, when details do not fit, then the brief keeps whole rules and points to the full command.
  - Given `CAREERBREW_WORK_LEGACY=1`, when I start, then I use the old plan and tracks.
- **Metric**: characters in `careerbrew work brief`. **Target**: at most 4,000 including the final newline.
- **Skill**: `skills/careerbrew-work-plan`
- **Web views**: none (the agent supplies arguments in its own process)

| Case | Test | Log event |
|---|---|---|
| worker launch options and safety | `crates/cbcli/tests/step_work_measure.rs` | none |
| daily AI budget and unavailable cost | `crates/cbcli/tests/step_work_budget.rs` | none |
| brief routing, rollback and large home | `crates/cbcli/tests/step_work_measure.rs` | `cli.run` |
| plain, explicit, legacy and corporate starts | `tests/e2e/us-3160-work-brief.sh` | `cli.run` |

## US-3163: Choose the next goal tasks

<!-- careerbrew:dual-host-shared-memory -->
- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Today
- **As** an employee, **I want** tasks derived from my goals on Today, **so that** daily work moves my goals.
- **Acceptance criteria**:
  - Given a goal with a ready task, when I open the Today tab of the panel, then the task shows its goal and appears only once.
  - Given a match from the local screen, when the stronger model reads public work, then it receives only the issue title and body as input data.
  - Given a local match without a stronger answer, when I reserve two unchanged private tasks, then both can start as goal work without the planner reading my goal. Editing the issue, visibility or goal invalidates the match.
  - Given a local match and a stronger call that reaches the screen deadline, when I reserve the unchanged task, then it counts as goal work and the stronger decision can still be retried.
  - Given a full model label and an edited issue with screening still pending, when I reserve the edited issue, then the old model label earns no goal place.
  - Given no local answer or a damaged local answer, when I rank an issue with no goal link, then it counts as upkeep. An explicit link on a goal project still counts.
  - Given a correction in Actions or the CLI, when the issue changes and runs through screening again, then the correction wins.
  - Given an urgent owner request, broken main or security fix, when I rank tasks, then those tasks precede ordinary goal work.
  - Given a removed project, assigned or blocked task or open pull request, when I rank tasks, then I never see it selected.
  - Given five slots, when I have enough work, then four goal tasks precede one upkeep task. Without a matching label, local screen or goal link the task counts as upkeep.
  - Given one-task batches in one week, when places are reserved, then upkeep gets at most one in each five. Previews and repeats count nothing.
  - Given two coordinators, when both reserve the last upkeep place or the same task, then one wins before any launch.
  - Given a failed launch, when I release it and retry, then the old handle changes nothing.
  - Given unreadable ranking settings, when I reserve, then nothing starts and the preview keeps my order.
  - Given a correction at finish, when I measure, then the share uses it and the used place stays used.
  - Given damaged labels or ranking settings, when I record a finish, then nothing is written until I repair them.
  - Given a merged PR on an issue that stays open, when I continue it, then no finish is recorded and the task keeps its place.
  - Given a stopped worker with an open PR, when I continue from the same checkout with its latest handle, then the task keeps its original start day. A fresh reservation still excludes it.
  - Given a verified watcher return with an open PR from before the allowance and confirmed absence of a row, when the next worker continues the same checkout, then it takes the board claim once and writes no allowance place.
  - Given automatic restarts on a personal machine, when two watchers see the same eligible return, then only one starts a chat. A missing check leaves the reason in the claim list. A timeout or unclear reply holds the place for manual review. Returned tasks appear separately from held claims.
  - Given a persistent restart problem, when two checks 15 minutes apart agree and all safety checks pass, then one short repair chat can return the issue to the next plan. Its handover starts no chat.
  - Given an assigned issue, when I reserve it, then it stays blocked until its assignee unassigns it.
  - Given active work, when I preview, then it is listed apart and takes no slot for new tasks.
  - Given ten finished tasks outside the rebuild, when I measure, then I see the goal share with and without the rebuild. With fewer, it stays `no data`.
  - Given a blocked or assigned newest plan issue, when I start work, then the brief names the newest ready one.
  - Given 100 blocked or assigned plan issues, when I start work, then the brief says the lookup is incomplete.
  - Given an empty goal queue, when I rank tasks, then I see a short notice and unused goal slots stay open.
  - Given a failed project read, when I rank tasks, then I see its name and decisions for the remaining projects.
  - Given ranking disabled, when I rank tasks, then eligible tasks retain input order.
- **Metric**: goal tasks in a full ordinary batch with both queues stocked. **Target**: 4 of 5.
- **Skill**: `skills/careerbrew-work-plan`
- **Web views**: none (Actions lists `work label` for corrections through the shared US-53 form. Screening uses terminal input.)

| Case | Test | Log event |
|---|---|---|
| screening, private input, corrections and worker choice | `crates/cbcli/tests/step_work_label.rs` | `cli.run` |
| urgent, unlinked, blocked, removed and empty | `tests/e2e/us-3163-work-rank.sh` | `cli.run` |
| weekly allowance, reservations, confirmed starts, finished tasks and goal share | `crates/cbcli/tests/step_work_rank.rs` | `cli.run` |
| slot order, exclusions, project failures, file and stdin, disabled ranking | `crates/cbcli/tests/step_work_measure.rs` | `cli.run` |

## US-3161: Answer one lesson beside my work

<!-- careerbrew:dual-host-shared-memory -->
- **Host contract**: dual-host-shared-memory
- **Mode**: job helper
- **Panel**: Practice
- **As** a learner, **I want** a daily AI engineering lesson in Practice, on work and personal machines, **so that** my skills grow from general material only.
- **Acceptance criteria**:
  - Given a lesson graded today in another chat, when I open the Practice tab of the panel, then it reads as done, and on a corporate machine it uses no personal data or job query.
  - Given an open growth lane and no daily lesson setting, when I start work twice, then one teaching terminal opens. Outside Orca I get the start command. A failure leaves work running.
  - Given no goal, when I start work, then I get one setup suggestion. With daily lessons off, no chat opens.
  - Given a work machine, when I ask for Rust ownership or ten minutes, then the lesson changes and shows only general engineering material.
  - Given a headless answer, an unmarked message or a tool result, when an agent requests a grade, then the question stays open and adds zero study days.
  - Given an unseen AI change from the past week in the local public main history, when I open the teaching chat, then I get one five-minute question. A missing match keeps the regular lesson.
  - Given an AI engineering skills answer I graded on Teach me, through the web drill action or with `drill answer` in my own terminal, when I start another chat today, then the day counts once and I get no second question.
  - Given a chat open before that grade, when I answer there, then my answer still saves.
  - Given a drill run by an agent, when I open the teacher, then the lesson stays open and the drill adds zero study days.
  - Given a damaged study record, when I measure the day, then I see the read problem beside any known count. Without a confirmed study day I see “no data”.
  - Given an unclear request, when I ask to change the lesson, then the chat asks one short question and keeps the previous topic and time.
  - Given my typed answer, when it is graded, then the day counts once. A mistake returns for review. Tomorrow starts a fresh chat.
- **Metric**: study days in `careerbrew work measure --step 3 --json`. **Target**: 10 of the first 14 work days.
- **Skill**: `skills/careerbrew-ai-lessons`
- **Web views**: none (terminal only)

| Case | Test | Log event |
|---|---|---|
| opt-in, fallback and duplicate start | `tests/e2e/us-3161-work-teacher.sh` | `cli.run` |
| one terminal, human answer, subject change and review | `crates/cbcli/tests/step_work_teacher.rs` | `teach.step` |

## US-130: Practise one interview question at a time

- **Host contract**: dual-host-shared-memory
- **Mode**: job search
- **Panel**: Practice
- **As** a candidate, **I want** one question with a recall forecast, **so that** I can check how much I remember.
- **Acceptance criteria**:
  - Given a card graded with `careerbrew study answer`, when I open Practice in the panel, then the card follows the same review schedule.
  - Given an available unanswered question, when I ask again, then I get the same question and forecasts.
  - Given a suspended card or a missing item, when a replacement is available, then the coach closes the old question and asks a new one. Otherwise it keeps the question open.
  - Given two simultaneous answers, when both finish, then one grade and one review count.
  - Given an interrupted grade, when I request another question, then the prior review finishes once.
  - Given no answers, when I request scores, then I see why each measurement is missing.
- **Metric**: retention at review in `careerbrew study stats --json`. **Target**: at least 0.80 after 50 answers.
- **Skill**: `skills/careerbrew-study-coach`
- **Web views**: none (the terminal commands share the card schedule with Practice)

| Case | Test | Log event |
|---|---|---|
| forecast, answer, retry and progress | `crates/cbcli/tests/study_coach.rs` | `cli.run` |
| screen question, grade and duplicate refusal | `tests/e2e/us-130-study-coach.sh` | `cli.run` |
