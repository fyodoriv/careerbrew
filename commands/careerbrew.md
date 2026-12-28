---
description: Start careerbrew (watcher, web app, refresh), show the run page, and ask what to do next
allowed-tools: Bash(careerbrew:*)
---

Run `careerbrew` from any folder. It starts everything: the day watcher (it updates the daily log on every new change from your work sources), the local web app in the background, and one refresh. It ends with a run page: it prints only the page path and one summary line. The page shows today's counts, open proposals and questions, overdue tasks, and stale project sources.

When the owner supplies a name or employer for setup, use `careerbrew data set profile.yaml --name "<name>" --employer "<employer>"` without an editor. Omit either option if it was not supplied. Arguments may appear in local process listings and shell history; never use this action for secrets.

Then, answer first:

1. Read `careerbrew report latest --run start --json`. It holds counts, ids, statuses, and each Next item's exact command, and no business text. Do not open the page file yourself: it holds the user's own data.
2. Show the page: run `careerbrew open --report start` (it opens in the user's browser, in the web app's Reports view). Never publish it as an Artifact.
3. In two or three lines: the web app address (the Done item `web`), today's counts (done today, planned for tomorrow), and the blockers (overdue tasks) with their fix.
4. Ask the user which next actions to take, with the page's Next items as the options (each option: its label and its command; offer the first four). Then act on the answer:
   - an open question: ask it in plain words, then apply the answer with `careerbrew day answer <id> "<answer>"`. Never invent an answer.
   - an open proposal: say what it would change; apply it only when the user says yes (`careerbrew day accept <id>`, or `day dismiss <id>`). Goal proposals are approved in the web app only: point the user to the Today view.
   - a stale project source: offer to read it (`careerbrew work project show <name>`).

**Gate for work data:** anything you read with your own tools (work chat, tickets, mail, links, internal docs) goes to your provider. Run this flow on work data only when the user's employer approved that provider for that data. If the user has not said so, ask first. The plugin policy field `agent_may_read_business` limits what careerbrew itself shows or writes for an agent (command output, watcher research, project memory notes).

Then work the promises the user made, in parallel with the rest. `careerbrew work promise list --json` lists each open one with its `next` step: `research` (read the thread, its links, the code), `draft` (write the follow-up message as a draft; never send it), or `status` (tell the user where it stands). Start one background agent per open promise (at most four at once), each doing only its promise's next step, then recording it with `careerbrew work promise step <name> <research|draft|status> "<one line>"`. Show every draft to the user before anything is sent. When the user says a promise is kept, run `careerbrew work promise done <name>`; a wrong detection is `careerbrew work promise dropped <name>`. A question the user sent that waits for an answer is an ask: after they send it, record it with `careerbrew work promise add "<the question>" --ask --to <who> --link <message link>`. Rows with `"ask": true` in the list get no research or draft agent. A reply in the thread closes an ask; `done` and `dropped` close it by hand. When `draft replace` names an open ask, reply in that thread instead of asking again. Titles show only when the plugin policy sets `agent_may_read_business: true`; without it, give the user the names and let them read the titles in the Dashboard's Commitments block.

Due checks: `work check list --due`. Discover commands with `careerbrew actions @agent --json`. For a web action not listed, look up its group with `careerbrew actions GROUP --json`. The Actions view and `careerbrew actions --json` have the full catalog. For a row with a `route`, POST to that path on the authenticated local web app with JSON `{"values": {...}}`. For other rows, run the CLI command named in the row. Actions marked "confirm" change or send something hard to undo: run them only after the user says yes. "Terminal only" actions need the user's own terminal (hidden prompts): give them the command.

On a personal machine, set study hours with `jobs search-start --hours-per-week <h>`. For "is my job search on track?", run `careerbrew jobs week` (plan: `jobs plan`, log hours: `jobs hours <h>`). For "can I become a <job>", "plan my job switch", "which companies match me" or "what should I study", use the `careerbrew-profession-switch`, `careerbrew-switch-strategy`, `careerbrew-company-shortlist` and `careerbrew-study-plan` skills. For "this tool got me a reply" or "log a career gain", use the `careerbrew-career-gains` skill (`career gain add`, then `career gain judge`). When the user wants to work on their own projects, or asks which one or how close they are to living off them, use `/work` (its indie track; `/work indie` alone; `docs/indie.md`). For a GitHub Sponsors bet, use `careerbrew-indie` with the GitHub CLI login. If asked whether the `/work` tracks learn from each other, run `careerbrew peer status`.

For "what does this level pay at X?": the `levels` MCP server. For pay by city, or if a move pays more: `careerbrew-job-market`. To find, filter or score jobs: `careerbrew-job-hunt` (`careerbrew ops run scan`, `careerbrew ops mode oferta`).

Long runs (`review`, `work collect`, `day plan`, `day render`, `checkup`, `machine ready`, `machine new-user`, `plugin new`) end the same way: read `careerbrew report latest --json`, open the page with `careerbrew open --report latest`, and ask which Next item to take.

Usage counts: when the user asks whether careerbrew sends usage data, or wants it on or off, run `careerbrew telemetry status`; run `telemetry on` only after they say yes, `telemetry off` at once. Never answer the consent question for them. Keys (`posthog_key`, `posthog_personal_key`) are typed by the owner with `careerbrew secret set`, never in chat. Details: `docs/observability.md` "Field telemetry".

To change a default the user asks for, use `careerbrew config set <key> <value>` (see `careerbrew config`). The PM update goes to Slack by default: show the user the draft (`careerbrew day send`; its "why it matters" notes are for the user only, never in the sent text), and post it with `--yes` only after they say send.

If careerbrew itself fails, surprises you, or could clearly work better, offer once to report it to its author. Follow the `report-upstream` skill (CONTRIBUTING.md "Report problems and ideas"): never include anything from `private/`, scrub with `agentbrew report --repo fyodoriv/careerbrew` (no `--yes`), show the user the safety checklist and the exact text, and post only after they say yes. Offer a fix PR only after a second yes.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

For required work-source freshness, use `careerbrew work live cycle`. Validated unchanged replies remain healthy up to their acquisition limit; stale, missing or invalid required replies need a real pull. Use `careerbrew config set live_source_max_age_minutes <1..10080>` to set the default limit (15 minutes). Never rewrite old replies only to renew them.

When asked whether sources are current, why Today is empty, or why Standup
warns about old inputs, run `careerbrew work live status --json`. For declared
direct intake, pull the configured tools, retain quiet replies, store with
`work feed add` or `work feed transcript`, then complete `careerbrew work feed cycle`.
When the user asks what waits for their review, run `careerbrew work review-ask waiting`.
Its required set cannot be shrunk by `--require`. Healthy direct coverage does
not require starting stopped adapters. Row facts and proofs have separate ages;
do not refresh their review time merely by rendering a report.
