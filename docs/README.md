# Docs map

One row per doc: the question it answers and who reads it.

| Doc | Answers | Audience |
|---|---|---|
| [work-desktop.md](work-desktop.md) | How do I find a worker and open Interview Vim in the right app? | both |
| [agent-commands.md](agent-commands.md) | Which command runs each development or release task? | agent |
| [agent-change-map.md](agent-change-map.md) | Which source files, tests, and docs change together? | agent |
| [agent-gotchas.md](agent-gotchas.md) | Which past failure or host constraint applies to this change? | agent |
| [test-switches.md](test-switches.md) | Which environment switches work only in a marked test home? | agent |
| [VISION.md](VISION.md) | Why does this exist, what is out of scope, when do we stop? | both |
| [features.md](features.md) | Which workflows help me most for the attention they take? | both |
| [feature-inventory.md](feature-inventory.md) | Which action, web view, story, skill or command belongs to each workflow? | both |
| [career-ops.md](career-ops.md) | How does careerbrew run and update the pinned engine? See the [integration status and retro](career-ops.md#integration-status-and-retro) for install proof and review results. | both |
| [cashcast.md](cashcast.md) | Who owns job-market facts and money facts, and what JSON does cashcast read from `jobs market`? | both |
| [job-search-parity.md](job-search-parity.md) | Which job-search features passed at the tested career-ops revision, and which careerbrew extras do we still need? | both |
| [user-stories.md](user-stories.md) | What can a user do, end to end? | both |
| [feedback-signals.md](feedback-signals.md) | Which of my decisions change what careerbrew does next, and how? | both |
| [decisions/](decisions/) | Why was a hard-to-undo choice made? | both |
| `plans/` (work journals; the public release leaves them out) | How will a multi-step change land? | agent |
| [observability.md](observability.md) | What do the logs, errors, metrics and health check show? | both |
| [learnings.md](learnings.md) | What did past changes teach us, and how do I add a learning (one file per change in `learnings/`; the public release leaves that folder out)? | both |
| [ci.md](ci.md) | Which hosted checks run on a pull request, which safety rules do they keep, why are local test runs blocked, and how do I read a failed run? | both |
| [privacy.md](privacy.md) | Where does personal data live, and what may leave the machine? | both |
| [plugins.md](plugins.md) | How do I write a corporate plugin, and what does it guarantee? | both |
| [metrics.md](metrics.md) | Which outcome metrics exist, and how is capability coverage measured? | both |
| [answer-quality.md](answer-quality.md) | How will answer quality be measured, by which dates, and what stops meanwhile? | both |
| [telemetry-tiles.md](telemetry-tiles.md) | Which PostHog tiles show field use (active installs, setup success, retention, errors, weekly outcomes), and what is each tile's exact query? | both |
| [integrations.md](integrations.md) | How do Slack, Google Docs, Jira, GitHub, Zoom, Outlook, and PagerDuty connect, how does the work feed triage them, and how do corporate and personal machines work together? | both |
| [company-plugin-update.md](company-plugin-update.md) | What must a company plugin change for the 2026-11 core (public repo, hosted CI, telemetry, Rust, CI cache), and which manifest and policy fields exist? | both |
| [corporate-machine.md](corporate-machine.md) | How do I set up a corporate laptop and build the company plugin? | both |
| [migrate-to-public-history.md](migrate-to-public-history.md) | My old checkout says `diverged`: how do I move it to the new history without losing work? | both |
| [learn.md](learn.md) | How do I learn a project so it sticks, and how does careerbrew measure that it stuck? | both |
| [ai-engineering.md](ai-engineering.md) | What does the AI engineering track teach, in what order, how do I start, and which guides and licences does it use? | both |
| [ai-growth-at-work.md](ai-growth-at-work.md) | How do I set a goal to grow into AI engineering on my work machine, and what does `/work` then do? | both |
| [indie.md](indie.md) | How do I run my own projects as income bets with `/work indie`, and how do the indie and work-day tracks of `/work` improve each other? | personal |
| [proofs.md](proofs.md) | How do I keep judged proofs of my work in one durable store, and how do I save, import, query and correct them? | both |
| [practice.md](practice.md) | How do flashcards work, and which learning research backs each step? | both |
| [study-coach.md](study-coach.md) | How does the coach choose a question and measure recall? | both |
| [web.md](web.md) | How do I open the web app, what does each view show, and how is it built? | both |
| [rust-migration.md](rust-migration.md) | How does careerbrew move from Python to Rust, step by step, how is each step measured, and where does it stand now? New intentional differences: one file for each issue in docs/rust-migration.d/. | both |
| [design/](design/) | What did the Hallmark design audit find before and after the restyle, and why does each kept finding stay? | both |

Agent runtime and deployment: [Agent hosts](agent-hosts.md), [Agent host development](agent-hosts-development.md), [Grind controls](grind-host-controls.md), [Gate batching](grind-gate-batching.md).
