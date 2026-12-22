# Vision

Keep this to one screen. A PR is accepted or rejected by reading only this page.

## Problem

A programmer gets about one interview loop per company per season. Most people spend it unprepared, on the wrong companies, in the wrong order. At the job they already have, most of their work goes unrecorded. So the promotion case is written from memory, against criteria they never read. Existing tools cover one slice each (job scoring, brag docs, flashcards). None of them keep a measured, private model of you that drives both decisions.

## User

One programmer (the owner) who runs careerbrew through a coding agent and the CLI. It is used both while job hunting and while employed.

## Scope

- **Job hunt mode**: find, rank, and prepare for the next job.
- **Work mode**: the work record (day log, PM update, standup, evidence, promotion docs, work feed) and the work-day runner (`/work`: the day's ordered steps, a status row per step, one page for the day, end of day). All work-day features live in careerbrew because they are career work; agentbrew only deploys careerbrew's commands.
- **Independent mode** (`/work indie`, personal machines): the owner's own projects as income bets, ranked by outcomes per agent-hour, toward replacing a salary with income from their own software. the indie and work-day tracks of `/work` improve each other through `careerbrew peer`.

## Order of work

People can only trust AI output that is measured. Work in this order.

**1. The floor, always first.** Run each check from the repo root.

| Must hold | Check | Gate | When this order was set |
|---|---|---|---|
| Data stays safe: nothing private is committed, an update goes once to the approved target (#1592), owner-only actions ignore test variables (#1462) | `scripts/leak-check.sh` reports 0 findings; `gh issue view` shows 1592 and 1462 closed | blocks | 0 findings; both open |
| `main` is green | `gh run list --branch main --workflow CI --limit 1` shows success | blocks | success |
| A fresh install and the daily refresh build the native program (#1449) | `gh issue view 1449 --json state -q .state` prints `CLOSED` | blocks | open |
| Daily use is complete: the day plan follows your saved plan (#1595), daily lessons (#1550) | `gh issue view 1595` shows closed and `gh pr view 1550` shows merged | watched | both open |
| Runs without Python by 8 February 2027 (#1236) | `git ls-files '*.py' \| wc -l` prints 0 | watched | 421 files |

Only a row marked `blocks` holds back the track; tasks for a `watched` row come first in the queue but do not block it.

**2. The answer quality track, next in line.** It must show that the AI answers are tested, and that the test is checked against a person.
When every blocking row holds, this track comes before every other improvement.

- **Number**: how often the judge agrees with a person on 30 held-out answers (`evals/run.sh report`, #1596 and #341).
- **Baseline**: not measured (0 labels). **Target**: at least 85%, with at least 70% of failed answers caught, by 31 January 2027.
- **Stop**: under 70% after one change to the judge prompt: check each criterion with code instead. Fewer than 10 failed answers in 60: add harder cases before any claim.
- **After that**: answers that name their source in the public AI course guides of this repo ([milestones](answer-quality.md)).

## Success

- **Metric**: the share of outcome metrics in KEEP state for the active mode in `careerbrew review` (job hunt: score_separation, readiness, retention, practice_pass_rate; work: promo_coverage, gap_closure, estimate_ratio, evidence_freshness_days).
- **Target**: at least 75% KEEP after 8 weeks of use in a mode.
- **Measured by**: `uv run careerbrew review` (snapshots in `private/review.jsonl`).
- **Build metric**: capability coverage (14 goal capabilities with a passing e2e test): `scripts/metrics.sh capability-coverage`.

## Non-goals

- You apply, post, and send replies yourself. Careerbrew prepares drafts. A configured PM update can post to Slack after you explicitly approve the send.
- Never scrapes logged-in sites (internal wikis and the rest). Use public ATS APIs or a plugin you control. One exception: owner-run, read-only LinkedIn browsing in a separate browser profile, with no writes ([decision 0011](decisions/0011-linkedin-read-only-browser.md)).
- Never stores company content in this repo. That goes in a corporate plugin.
- No hosted service; a local web app only. CLI, agent skills, local HTML reports, and the local web app.

## Kill criteria

- Fewer than 3 sessions a week for 4 weeks in a row, after 2026-12-31 (from `private/logs/events.jsonl`).
- The success metric stays under 50% KEEP after 12 weeks in a mode.
- An upstream tool covers 80% of both modes. Then contribute to it instead.

## Prior art

**Wrap the best tool that fits.** careerbrew is a wrapper over the best open
tool for each job, never a rebuild of it. It adds only what that tool lacks.
Re-check each choice on a schedule (a drift job or the monthly checkup), and
switch when a better tool fits. A gap in the wrapped tool is reported upstream
or skipped with a reason, never copied.

| Tool | Overlap | Verdict |
|---|---|---|
| [career-ops-hq/career-ops](https://github.com/career-ops-hq/career-ops) (was `santifer/career-ops`) | Job scoring (1 to 5 against your CV), scans of about 150 job boards, tailored CVs and cover letters, interview prep, a tracker, follow-ups, rejection patterns | **Wrap** (2026-12-03): careerbrew installs a pinned release and runs every feature through `careerbrew ops` ([career-ops.md](career-ops.md)). careerbrew keeps only its extras: strategy tiers with one-shot gates, the job-switch plan and measures, the tutor, work mode, plugins, and privacy |
| brag-doc skills (pm-claude-skills `brag-doc`, awesome-copilot `brag-sheet`), [brag-ai](https://pypi.org/project/brag-ai/) | Evidence capture for reviews | Build: careerbrew maps evidence to a ladder and ranks the gaps |
| [FSRS / py-fsrs](https://github.com/open-spaced-repetition/py-fsrs) | Spaced-repetition scheduling | Use (dependency) |
| agentbrew team overlays | The overlay shape for company content | Use the shape. Extend with several plugins at once, hash verification, policies, and a data purge |

**Re-checked 2026-11-16** against live public sources (GitHub API, PyPI JSON):

- career-ops: re-checked. The repo moved to `career-ops-hq/career-ops` (the old link redirects). It is active (pushed 2026-11-16) and now also covers interview prep and AI CLIs beyond Claude Code. The verdict stands: it has no work mode, plugins, or tutor.
- brag-doc skills: re-checked. `brag-doc` is in `mohitagw15856/pm-claude-skills`, and `skills/brag-sheet` is in `github/awesome-copilot`.
- brag-ai: re-checked. PyPI latest is 0.1.4, last upload 2025-10-15.
- py-fsrs: re-checked. Active (pushed 2026-11-13); PyPI `fsrs` latest is 6.3.3.
- agentbrew team overlays: not re-checked; kept its old date. It is the owner's own tool, not a competitor.
