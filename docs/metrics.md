# Metrics

The [ranked feature guide](features.md) uses editorial estimates based on workflow evidence. The measures below help you test those estimates in your own use.

Two kinds: **outcome metrics** about you (computed by `careerbrew review` from `private/`), and the **build metric** about this repo (capability coverage).

## Outcome metrics

Defined, with success and pivot thresholds and literature anchors, in [`config/goals.yaml`](../config/goals.yaml). Override per user in `private/goals.yaml`. A missing value is `no-data`, never 0.
`retention` counts only answers to a question that was asked before, so first answers give `no-data`.

## Answer quality

The order of work is in [the vision](VISION.md#order-of-work). No number is claimed before it is measured.

| Number | How to read it | Value |
|---|---|---|
| Judge agreement with a person, 30 held-out answers | `evals/run.sh report` (to be built, #1596) | not measured yet |
| Answers that name the right source in the AI course guides | not built yet | not measured yet |

## Field telemetry (real use, after a yes)

Installs that answered yes send content-free counts (US-89, [`observability.md`](observability.md) "Field telemetry"). The tiles and their exact queries are in [`telemetry-tiles.md`](telemetry-tiles.md). The setup success rate and setup time come from `careerbrew.install`; they cover only setup attempts that got as far as a working `careerbrew` command (the setup trap cannot record a run that stopped before the command existed). The weekly outcome numbers come from `careerbrew.week`.

## README proof

`docs/proof/metrics.json` holds the README's claims (value, unit, date, data kind, command, and a history per metric), and the README Proof section is written from it. Every committed number comes from hosted CI and names its run id and runner OS. Refresh them (weekly, [`RECURRING.md`](../RECURRING.md)):

1. `gh workflow run ci.yml --ref <branch> -f part=proof`: one Linux job runs every story, then `scripts/metrics.sh proof print` puts the report in its log. A red story, a failed command or a missing input fails the job.
2. `scripts/metrics.sh proof <run-id>`: takes a report only from a run that succeeded, renders and checks copies, then replaces `docs/proof/metrics.json` and the README section together, or neither.
3. Commit both files.

`cargo xtask proof check` fails if the README differs from the report or a required field is missing. The multi-day gate pass rate is gone (issue #310): one hosted run holds no record of earlier days. It counts no unit tests either. The README keeps the last local value of both, with its date, until the next refresh drops them. Counts and rates only: never anything from `private/`. `scripts/metrics.sh proof` with no argument still collects on your own computer, and `PROOF_FIELD=1` adds your real-use totals there: that copy is yours, do not commit it.
With `PROOF_FIELD=1`, collection runs `scripts/native.sh metrics field --json` from the checkout. If the command fails or omits a count, saved minutes, weekly breakdown or success rate, or returns unreadable totals, collection stops and keeps the previous report.

Field telemetry: the owner's manual check on 2026-11-17 00:36Z found 29 events sent and 29 counted. To reproduce: run `careerbrew telemetry send`, then a PostHog HogQL `count()` grouped by `distinct_id` with `created_at` in the send window, through `/api/projects/<id>/query/` ([`telemetry-tiles.md`](telemetry-tiles.md)).

## Capability coverage (build metric)

The share of goal capabilities with a passing e2e test. Measured by `scripts/metrics.sh capability-coverage`. Each report runs every distinct story once; duplicate capability rows share that invocation’s result. Saved passes are not reused across reports because external runtime inputs are not bound ([observability](observability.md#checkup-and-caching)). Baseline 0/16 on 2026-10-18 (14 at goal start; 2 added when the owner asked for work-tool integrations and corporate/personal machines). Success is 17/17 (the owner later added the LinkedIn block). The v2 goal (2026-10-18) added rows 18–30: baseline 17/30, success 30/30. The v3 + web goal added rows 31–41: baseline 30/41 (Notion was dropped by the owner), success 41/41. The Notion + flashcards goal (2026-10-19) added rows 42–45: baseline 41/45, success 45/45.

| # | Capability | E2E test |
|---|---|---|
| 5 | Season strategy: learn → practice → target → dream | `tests/e2e/us-04-strategy.sh` |
| 6 | Drills with FSRS and binary rubrics | `tests/e2e/us-05-drill.sh` |
| 7 | Progress charts from real attempts | `tests/e2e/us-06-progress-chart.sh` |
| 8 | Evidence collection with dedup and cache | `tests/e2e/us-07-evidence.sh` |
| 9 | Encrypted, verified backups | `tests/e2e/us-08-backup.sh` |
| 10 | Promotion doc + gaps by priority | `tests/e2e/us-09-promo.sh` |
| 11 | Task priorities and daily plan | `tests/e2e/us-10-plan.sh` |
| 12 | Outcome review with pivots | `tests/e2e/us-11-review.sh` |
| 13 | Corporate plugin lifecycle | `tests/e2e/us-12-plugin.sh` |
| 14 | Leak prevention on every exit | `tests/e2e/us-13-privacy.sh` |
| 15 | Slack, Google Docs, Jira, GitHub, Zoom, Outlook connectors with secret references and policy | `tests/e2e/us-14-connectors.sh` |
| 16 | Corporate and personal machines with policy-filtered encrypted sync | `tests/e2e/us-15-machines-sync.sh` |
| 17 | Public-safe LinkedIn Experience block from work results | `tests/e2e/us-16-linkedin.sh` |
| 18 | Detailed user stories for both modes, linted | `tests/e2e/us-27-stories-skills.sh` |
| 19 | Every strategy rule and company fact cites a source | `tests/e2e/us-26-sources.sh` |
| 20 | Every interview step described, for every seeded company loop | `tests/e2e/us-17-interview.sh` |
| 21 | Tips and traps for every interview step | `tests/e2e/us-17-interview.sh` |
| 22 | Interactive preparation check | `tests/e2e/us-18-prep.sh` |
| 25 | Outlook, Fastmail, and Proton mail integration | `tests/e2e/us-21-mail.sh` |
| 26 | A skill with evals for every user story | `tests/e2e/us-27-stories-skills.sh` |
| 27 | One-command plugin for a new job | `tests/e2e/us-22-plugin-new.sh` |
| 28 | Toggle-able, pausable, light day watcher | `tests/e2e/us-23-day-watch.sh` |
| 29 | Proactive next-task suggestion | `tests/e2e/us-24-day-next.sh` |
| 30 | Daily plan from calendar facts | `tests/e2e/us-25-day-plan.sh` |
| 31 | Code updates while the watcher runs (hot reload, stable pause/resume) | `tests/e2e/us-30-hot-reload.sh` |
| 32 | Pivot on ladder, plugin, and company changes | `tests/e2e/us-31-changes.sh` |
| 33 | Browser research skill and static page fetch with timestamps | `tests/e2e/us-32-research.sh` |
| 34 | Freshness dates and AI-in-interview policies | `tests/e2e/us-32-research.sh` |
| 35 | Shared interview patterns and a derived default loop | `tests/e2e/us-33-patterns.sh` |
| 36 | Second person on personal and corporate machines, team plugins extend the company plugin | `tests/e2e/us-29-second-person.sh` |
| 37 | Every skill loads best-practices first and iterates at the end | `tests/e2e/us-34-skill-practice.sh` |
| 38 | Web app with seven views and navigation (TypeScript, React + Vite) | `tests/e2e/us-35-web-app.sh` |
| 39 | Plan ahead: Week view with tasks added from the app | `tests/e2e/us-36-plan-ahead.sh` |
| 40 | Local-only, token-guarded web API | `tests/e2e/us-37-web-api.sh` |
| 41 | Web quality gate: tsc, lint, vitest, Playwright, build | `tests/e2e/us-35-web-app.sh` |
| 42 | Notion career workspace imported into its features, idempotent, with a count check | `tests/e2e/us-38-notion-import.sh` |
| 43 | Library view of imported pages and the Notion jobs board | `tests/e2e/us-38-notion-import.sh` |
| 44 | Flashcards: FSRS, recall before reveal, interleaving, daily new cap, leeches, stats | `tests/e2e/us-39-flashcards.sh` |
| 45 | Web Practice view with keyboard grading | `tests/e2e/us-39-flashcards.sh` |

### Native story batches and capability coverage (#303)

- **Hypothesis**: The Rust scheduler can preserve weighted shards, serial isolation, failure reporting and fresh capability results with 0 stale passes The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test story_batches` on temporary Git repos with shared, failing, weighted, serial, browser and input-changing stories (compare exit, diagnostics, saved JSON and story runs, ignoring elapsed seconds and parallel completion order).
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 1c3718c4439ca235220f204453b908fc38e5e3c6 is `scripts/e2e.sh` and `scripts/metrics.sh capability-coverage`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

From the checkout root, `heavy-run cargo xtask e2e` schedules story
files with `E2E_JOBS` and `E2E_SHARD`. Browser stories run first and
serial stories run alone at the end. Only a complete, unsharded run
with a stable input key writes the results file.
`heavy-run cargo xtask capability-coverage` runs each distinct story
again and reports one result per capability. Both commands still run
the existing story files through Bash while the stories migrate.
