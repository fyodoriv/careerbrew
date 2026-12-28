# AGENTS.md — careerbrew guide for agents

## Start here

careerbrew is a personal AI assistant. A private, local-first career assistant for programmers: it finds and wins the best next job, and supports you at your current job with evidence, promotion docs, priorities, and coaching.
The canonical branch is `main`.

Use the [feature guide](docs/features.md) for user benefits and attention estimates. Update the [feature inventory](docs/feature-inventory.md) when an action, view, story, skill or command changes.

careerbrew bug or idea? Offer the user a [safe report](CONTRIBUTING.md#report-problems-and-ideas); never include `private/` data.

Read this file first (`CLAUDE.md` is a symlink to it). Then open only the doc that the routing table names. The docs map is [`docs/README.md`](docs/README.md).
Before you propose a feature, read [`docs/VISION.md`](docs/VISION.md): its
non-goals and kill criteria decide every trade-off.

## What careerbrew owns

- careerbrew owns the user's work record and everything built from it: the day log, the PM update, a standup report, evidence, promotion docs, the work feed with its web views, and the work-day runner (`/work`, `src/careerbrew/workday/`).
- agentbrew only deploys careerbrew's commands; it never owns them. The source is `commands/` here, declared in `Agentfile.yaml`.
- Litmus test: if it reads or writes the user's career data, it is careerbrew.
- So a new career workflow is a careerbrew CLI action, skill, or command in this repo (or in a company plugin, [`docs/plugins.md`](docs/plugins.md)). Never write it into agentbrew config or by hand into an agent config folder such as `~/.claude/commands/`.

## No new Python features

Until 8 February 2027, do not add Python features: careerbrew must run without Python by then, and each new line is written twice (#1236, owner decision of 22 December 2026).
Write new work in Rust or TypeScript.
The hosted `python-growth` step allows net new lines in `*.py` outside `tests/` only in a `fix:` or `security:` pull request, at most 150 ([details](docs/ci.md#no-new-python)).

## Commands

Run commands from the repo root. Use `careerbrew` for the installed checkout and `scripts/native.sh` in a linked worktree.
Install with `scripts/setup.sh`; work the issue queue with `/careerbrew-grind`.
Tests and the full gate run on hosted CI; the [command reference](docs/agent-commands.md) lists every test, lint, type check, release and web command.

## Privacy (read before touching data)

- Personal and business data live in `private/` (allowlist `.gitignore`). Read first: [`docs/privacy.md`](docs/privacy.md), whose "Where data lives" table lists the few plaintext files outside it and the plaintext exceptions to encryption.
- Learn about the user's work data from CLI output (aggregates, ids, paths). Do not open `private/work/` or `private/out/promo-*` unless the plugin policy sets `agent_may_read_business: true`.
- Data records are encrypted at rest by default. Read and write them with `store.read_text` / `store.write_text` (never `Path.read_text`); people edit them with `careerbrew data edit <file>`. To check a file without changing it, run `careerbrew data show <file> --keys` (key names and types, never a value).
- Tests use synthetic canaries only. `scripts/leak-check.sh` runs in the gate and the git hooks.
- On a corporate-role machine, job-hunt commands are blocked by design ([`docs/integrations.md`](docs/integrations.md)).

## Where to change what

| Task | Where to look | Doc to update |
|---|---|---|
| Change a feature, CLI action, integration, or web view | [Feature change map](docs/agent-change-map.md) lists the implementation, tests, and owner for each area | The doc in the matching row |
| Change agent workflows or deployment | [Agent hosts](docs/agent-hosts.md), [development](docs/agent-hosts-development.md) and [portability notes](docs/agent-gotchas.md#agent-host-portability) | Agent hosts |
| Plan a job-search change | Check [career-ops coverage](docs/career-ops.md) before adding a feature | Career-ops |
| Change where data goes | [Privacy](docs/privacy.md) | Privacy exits table |

## Corporate machine

- Entry point: `/work` or `/work setup` ([what each runs](docs/corporate-machine.md)); skills `careerbrew-corporate-setup` (role, tokens, pairing) and `careerbrew-corporate-plugin` (build, fill, refresh the plugin).
- Done means `scripts/native.sh machine ready` says `corporate readiness: N/N` in its summary line. Report the before and after counts; the failed checks and their fixes are in `scripts/native.sh report latest`.
- The user types every token. Give them the `careerbrew secret set` lines; never ask for a token in chat.
- Never push from the corporate machine. Company content lives only in `careerbrew-<org>`, never here.
- A runbook change must keep `tests/e2e/us-40-corporate-rehearsal.sh` green, with synthetic names made at runtime ([why](docs/corporate-machine.md#a-runbook-change)).

## Rules

1. Require the hosted `local-gate` and all selected PR jobs to pass; show the `gh pr checks <pr>` output. Tests run on hosted CI only: the `hooks/block-local-tests.sh` hook blocks local test runs ([opt-out and details](docs/ci.md#tests-run-on-hosted-ci-only)).
2. A bug fix starts with a failing test that reproduces it.
3. Each change updates its docs in the same commit; the routing table names the doc.
4. Touch only what the task needs. Note other problems as task issues (`## Task Management`).
5. Never commit secrets. Real values go in `.env` (ignored); names go in `.env.example`.
6. Prefer a maintained library or tool to new code. Wrap it behind a small adapter.
7. Cover each story case and CLI action in a story e2e test. See [story and action requirements](docs/agent-change-map.md#story-and-action-requirements).
8. Log content-free JSONL events ([`docs/observability.md`](docs/observability.md)). Errors name the story they break; a broken story is fixed first.
9. A rule a machine can check becomes a step in `scripts/check.sh`, not a sentence here.
10. Key costly outputs by a hash of their inputs, so nothing is computed twice.
11. Personal data stays in `private/` (see Privacy). Tests and evals use synthetic data.
12. Models are named only in `config/models.yaml`. Use the local route first.
13. Each feature is a skill in `skills/<feature>/SKILL.md` with at least one case in `evals/cases/`.
14. A prompt, skill, or model change runs the regression evals (`evals/run.sh`; no local full gate is needed).
15. Ship features in the web app and the `/careerbrew` agent command. Add CLI actions when useful. Follow the [action registry rules](docs/agent-change-map.md#story-and-action-requirements).

## Gotchas

For a failure, search [troubleshooting and past fixes](docs/agent-gotchas.md) by symptom, test name, or issue number.

CI is Linux only: no PR or push job uses macOS (`xtask/tests/gate_parts.rs`); macOS coverage is the local gate and the never-required [nightly](docs/ci.md).
Keep one sentence per line in this section, so two PRs that edit different sentences do not conflict.

## Delivery

1. Branch `type/short-description` from `main`.
2. Write the task's Hypothesis, Measurement, Success, and Pivot before the code.
3. Make the change with its tests and docs. Format the files you changed; run no local clippy, build or leak check before a push of a draft (the pre-push hook still scans). Push as soon as it is reviewable, keep the PR a draft and mark it ready once ([which event runs which jobs](docs/ci.md#which-event-runs-which-jobs)).
4. Commit with a conventional header (`feat:`, `fix:`, `docs:`, `chore:`).
5. Open a PR with `## Summary`, `## Details`, `## Docs`, and Predicted / Observed / Lesson. Put the lesson there; add no file to the learnings folder under `docs/`. Merge when the hosted checks are green; read a red check with `gh run view <run-id> --log-failed` before any fix.
6. `feat:`, `fix:`, `perf:` and breaking merges are [released automatically](docs/ci.md#automatic-releases) once `main` is green. The same section says when to move the version by hand.

## Task Management

Tasks live in GitHub issues, one source only. `Agentfile.yaml` declares `task_backend: github-issues`. There is no `TASKS.md`; the `tasks` gate step fails if one comes back.

- List: `gh issue list --label tasks.md --state open`. Order by the `priority/P0` to `priority/P3` label.
- Add: `gh issue create --title "<title>" --body-file <body>.md --label tasks.md --label priority/P2`, with the [task field lines](docs/agent-commands.md#task-issue-fields) in the body. Run `scripts/native.sh privacy scan --file <body>.md` first; post only at `0 finding(s)`.
- Claim: `gh issue edit <N> --add-assignee @me`. Skip an issue that has an assignee or the `blocked` label.
- Done: put `Closes #<N>` in the PR body. The merge closes the issue.

For an assigned task, use `gh pr list` to check open PRs; skip the branch scan. Before picking an unassigned task, run `scripts/open-work.sh` (also part of `scripts/checkup.sh`). Continue any open PR or unmerged branch first: get it green and mergeable, or leave a draft PR that lists what is pending, with a task issue. Only then claim the highest-priority unblocked issue.

## Docs upkeep

- A gotcha that cost time goes into [troubleshooting and past fixes](docs/agent-gotchas.md), or becomes a test when a machine can check it.
- A new top-level `docs/*.md` file gets a row in [`docs/README.md`](docs/README.md).
