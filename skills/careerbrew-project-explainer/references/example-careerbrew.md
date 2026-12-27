# careerbrew: explained

## One-minute version

- What: a private, local-first career assistant for programmers, run from the command line and a coding agent [S1].
- Why: it keeps a measured, private model of the owner that drives both the job hunt and promotion work [S2].
- Status: in use on `main`; success is at least 75% of outcome metrics in KEEP (met its target) state after 8 weeks [S2].

## Context map (C4 level 1)

| Actor or system | Talks to careerbrew how | Source |
|---|---|---|
| The owner | runs `careerbrew` in a terminal and reads the web app [S1] | [S1] |
| A coding agent | runs `/careerbrew` and discovers actions with `careerbrew actions --json` [S1] | [S1] |
| Work tools | read through native connectors [S6] | [S6] |
| Model providers | named only in `config/models.yaml`, local route first [S1] | [S1] |

## Containers (C4 level 2)

| Container | Job | Deploys as | Source |
|---|---|---|---|
| Command-line app | the action registry and CLI (command-line interface) dispatch [S3] | native program run by `careerbrew` [S1] | [S1] [S3] |
| Local JSON (JavaScript Object Notation) server | the data behind the web app, bound to localhost [S4] | process started by `careerbrew serve` [S4] | [S4] |
| Web app | views over the same actions [S1] | TypeScript build served from `web/dist` [S4] | [S1] [S4] |
| Data folder | personal data, encrypted at rest [S1] | files under `private/` [S1] | [S1] |

## Codemap

- Where actions are listed: the CLI reads its action registry [S3].
- Where work tools are read: the sources crate holds each connector [S6].
- Where project records live: the projects crate (sources, read dates, stale flags) [S5].
- Where this explanation is checked: the learning crate checks its structure [S7].
- Where encrypted reads and writes happen: the vault store provides `read_text` and `write_text` [S8].

## Invariants and boundaries

- Personal and business data stay in `private/`; tests use synthetic canaries only [S1].
- Every action runs three ways: command line, agent, and web app; a parity test enforces it [S1].
- New code uses the pinned clock, so tests freeze time [S1].

## Why it is this way

| Choice | State | Who | When | Source |
|---|---|---|---|---|
| Local-first, models named in one file | decided | the owner | 2026-10-18 | [S1] |
| A rule a machine can check becomes a gate step | decided | the owner | 2026-10-18 | [S1] |

## Current state

- Open: which outcome metrics reach KEEP after 8 weeks of use? Who: the owner, from `careerbrew review` [S2].

## Gotchas

- Read data files with `store.read_text`, never a plain file read: they are encrypted [S1].
- Use `careerbrew where` to find the active checkout [S1].

## Read next

- `AGENTS.md`: the routing table for every change [S1].
- `docs/VISION.md`: the non-goals and kill criteria [S2].

## Check yourself

- Where do you add a model name? [S1]
  <details>In `config/models.yaml` only.</details>
- How does a new command reach the web app? [S1]
  <details>The CLI and web actions use the same registry.</details>
- What does a bug fix start with? [S1]
  <details>A failing test that reproduces it.</details>

## Glossary

- KEEP: an outcome metric that met its target in `careerbrew review` [S2].
- Pinned clock: a clock tests can freeze through an environment variable [S1].

## Sources

| Id | Kind | Locator | Read |
|---|---|---|---|
| S1 | primary | AGENTS.md@c334531 | c334531 |
| S2 | primary | docs/VISION.md@c334531 | c334531 |
| S3 | primary | crates/cbcli/registry/registry.json | 2026-12-26 |
| S4 | primary | crates/web/src/server.rs | 2026-12-26 |
| S5 | primary | crates/projects/src/projects.rs | 2026-12-26 |
| S6 | primary | crates/sources/src/connectors.rs | 2026-12-26 |
| S7 | primary | crates/learn/src/explain.rs | 2026-12-26 |
| S8 | primary | crates/vault/src/store.rs | 2026-12-26 |
