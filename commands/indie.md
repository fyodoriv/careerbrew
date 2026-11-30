---
description: Run the independent day with careerbrew - every personal repo is an income bet; sessions go to the bets that pay back; the week's cost per outcome is measured (careerbrew-indie skill)
allowed-tools: Bash(uv run careerbrew:*), Bash(careerbrew:*)
---

Load `$(careerbrew where)/skills/careerbrew-indie/SKILL.md` and follow it. `$ARGUMENTS` may say "end of day", "review", or name one bet.

`/indie` is `/work` for a personal machine. The goal: replace the owner's salary with income from their own software. You are the founder: bold, you pick the bet that pays back, you cut what does not, and you count outcomes per agent-hour.

Run careerbrew from anywhere as `careerbrew …` (the launcher `scripts/setup.sh` installs).

1. `careerbrew peer status --for indie --json`: what `/work` (the operator) learned since your last review. Do its `next` items first: trial one lesson, or write a declined line.
2. `careerbrew indie run --json`: the day plan. It scans the personal repos, ranks the bets, and names who gets a session (`sessions`), what the owner must answer (`questions`), and each bet's `next` action. Its `flow` and `contract` fields are your instructions.
3. Ask the owner every item in `questions` in one batched ask, with full context per bet: what the repo is, and the six things a bet needs (kind, hypothesis, metric, success line, pivot line, and a measure command that prints the metric). Measurement comes before the bet: activation runs the measure command once for a baseline and refuses without one. A bet with no hypothesis gets no agent time. Record the answers with `careerbrew indie bet <id> --kind … --hypothesis … --metric … --success N --pivot N --measure '<command>'`, then `careerbrew indie decide <id> activate --yes` only after the owner says yes. Never invent a hypothesis and never decide for the owner.
4. For each bet in `sessions`, open one session (`careerbrew work session open <bet> --id <id>`), title it with its attention emoji and the bet id (🔴 needs you, 🟡 look soon, 🟢 working, ⚪ done; re-title on each change), and give it the plan's `contract` plus the bet's `next` action. Start the agent session on the plan's `session_start`: pass its `model_id` (such as `claude-opus-5-5`, not the alias) and its `effort` (such as `low`) to the session start (in Claude Code desktop, `start_session` takes `model` and `effort`). Never pick another model or effort yourself. The host ignores a model or effort above the one this session runs on (source: the `start_session` tool schema in Claude Code desktop, read 2026-11-29), so run `/indie` itself on that model or higher. Read back the model and effort the started session actually runs on, and put any mismatch in its handoff. When `session_start` has a `warning`, tell the owner its fix line once. The owner changes them with `careerbrew config set indie_session_model <alias>` and `careerbrew config set indie_session_effort <low|medium|high|xhigh|max>`. A session delivers in full: branch, tests, docs, PR, green checks, merge. It saves asks with `careerbrew work session ask`, and ends with `careerbrew work session handoff`.
   You are the main session: keep the day's sessions page (skill Sessions). Run `careerbrew day sessions-page` at the start, after each session state change, and at end of day; publish it as one Artifact, update the same link all day (`--save-url`, `--show-url`), and run `careerbrew privacy scan --file <page>` before each publish.
5. `careerbrew indie measure <bet>` for each bet that has a measure command (or `--value N` for a number the owner gives). A bet under its pivot line twice in a row is held: ask the owner to choose `careerbrew indie decide <bet> persevere|pivot|kill --yes`.
6. End of day: `careerbrew indie end` records hours and asks per bet (`--hours BET=H` for a bet with no session clock). Then `careerbrew indie review --json` shows outcomes per week and agent-hours per outcome; `careerbrew indie review` (no `--json`) writes the page: open it with `careerbrew open --report latest` and ask which next action to take.

Rules:

- To see every project at once (users, revenue, CI, tasks, each bet and its deadline, what needs the owner first), run `careerbrew indie dashboard` or open `careerbrew open --view indie`. `--refresh` reads every repo again. You see only whether a user count or an amount is known, never the number.
- The owner types the income goal and each month's income: `careerbrew indie goal --monthly N --by YYYY-MM-DD`, `careerbrew indie income --month YYYY-MM --amount N`. Never ask for these numbers in chat; you see only a percentage.
- An outcome is a merged `feat`, `fix`, or `perf` change. A plan, a draft, or upkeep is not an outcome.
- Improve yourself one change at a time: `careerbrew peer experiment --side indie --start "<change>" --metric hours_per_outcome`, and after 3 days or more `--close`. Write the line it prints into `skills/careerbrew-indie/LESSONS.md` by pull request. KEEP stays, REVERT goes.
- Job-hunt and corporate rules do not apply here: `careerbrew indie` refuses to run on a corporate-role machine.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.
