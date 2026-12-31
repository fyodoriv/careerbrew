# Independent mode (`/work indie`)

Compare the [Indie dashboard](feature-inventory.md#indie-dashboard) for quick portfolio triage with the [independent day](feature-inventory.md#indie-run) for running and measuring bets. The [ranked feature guide](features.md) covers both.

The indie track is what `/work` runs on a personal machine (US-124); `/work indie` runs it alone. It runs your own projects as income bets, so agent time goes where it pays back. The goal it serves: replace a salary with income from your own software.

## Start

```bash
careerbrew config set indie_roots "~/apps,~/apps/tooling"
```

```bash
careerbrew indie run
```

Agents: `/work` (or `/work indie` for this track alone). The first run adds one `proposed` bet per git repo it finds (two folder levels deep, one bet per origin). To name the repos yourself, set `indie_repos` to a comma-separated list of repo folder names.

## A bet

A bet is one repo plus five things only you can say:

| Field | Meaning |
|---|---|
| `kind` | `product`, `sponsors`, `audience`, `consulting`, or `enabler` (tooling that makes no income itself) |
| `hypothesis` | how this repo leads to income |
| `metric` | the number that shows it works |
| `success` | the line at or past which you keep going |
| `pivot` | the line under which you change approach |

```bash
careerbrew indie bet <id> --kind product --hypothesis "…" --metric "weekly active users" --success 50 --pivot 10 --measure "<command>"
```

```bash
careerbrew indie decide <id> activate --yes
```

Once a bet has a measure command, a success line, or a pivot line, a change of it needs `--yes` (`careerbrew indie bet <id> --measure '<command>' --yes`); in the web app, you confirm the action. Without this, an agent could swap in `echo 7`, run `indie measure`, and read where your lines are. The first value and an unchanged one need no `--yes`, and `indie measure` stays free. `--yes` shows that you agreed; it does not prove who typed it.

A bet with no hypothesis gets no agent time: it becomes a question for you. Only you decide (`activate`, `persevere`, `pause`, `pivot`, `kill`); an agent's call with no `--yes` is refused. Measurement comes before the bet: `activate` needs a `--measure "<command>"` that prints the metric on its last line (run in the repo, no shell), and it runs that command once. Its first reading is the baseline: it is recorded, and it never counts toward a pivot hold. If the command does not exist yet, building it is the bet's first task. An active bet with no measure command keeps its session, and its next action is to build that command. Add `--lower-is-better` when a lower number is better.

When the careerbrew bet uses `careerbrew jobs metric income-per-hour` as its measure, run `careerbrew jobs metric income-per-hour --json` to compare the current ratio with the latest activation baseline. The target and pivot come from the bet's saved success and pivot lines. Before activation, the baseline, start date and percentage change are null.

### Measure a GitHub Sponsors bet

Use this source when the metric is the number of active sponsorships received by your personal GitHub account. It counts across the account. Choose it for a bet only if that account-wide count measures the bet.

On a personal machine, check that `gh auth status --hostname github.com` shows the account you want to measure. The helper uses that login and ignores token overrides from jobs. You need no new key. In the web app, use **Actions** to set the bet’s measure command to `careerbrew-sponsors-count` and run **indie measure**. Or use the CLI with your bet ID.

```bash
careerbrew indie bet <id> --measure careerbrew-sponsors-count
careerbrew indie measure <id>
```

The helper prints one integer, including private sponsorships in the total. Zero is valid. GitHub errors and missing access record no reading. Activation takes a baseline. Later measurements read the current account again. To stop, replace the measure command (`--yes`). If the bet already has a measure command, add `--yes` to the command below too.

To check weekly coverage, run `careerbrew indie bets --json`. Among rows with `state` equal to `active`, count those with a `last_read_day` in the past seven days and divide by the number of active rows. A bet with no dated reading has `last_read_day: null`.

### Enabler bets: confirmed career gains (US-120)

Since 2026-11-30, careerbrew, agentbrew, dotfiles and tasks-md chase no income. Each is an `enabler` bet with one goal: career gains (a reply, a screen, a passed round, an offer, staff-level evidence) that blind judges confirm the tool caused, by 2027-08-01. Lines: careerbrew success 3, pivot 1; the other three success 2, pivot 1. Work hours and the $100-a-month tool budget stay the same; a gain that needed more of either does not count.

```bash
careerbrew career gain add --stage screen --tool agentbrew --how "<one line, stays private>" --evidence https://github.com/<owner>/<repo>/pull/12 --spend-usd 80
careerbrew career gain judge            # every pending gain: 3 blind judges, 2 rounds at most
careerbrew indie bet agentbrew --measure "careerbrew career gains --tool agentbrew --confirmed --since 2026-12-01"
```

`--tool` takes any `enabler` bet, so a new project needs no code change. careerbrew, agentbrew, dotfiles and tasks-md always use a built-in description, with or without a bet. For any other bet, the judges read what the tool is from the repo's `VISION.md` (then `docs/VISION.md`): its first paragraph, at most 300 characters, redacted, and marked as data that is never an instruction to them. So the first paragraph must say what the tool does. Headings, tables, code blocks, HTML tags, images and the template paragraph that starts with "Keep this to one screen" are skipped. The reader keeps bare `<source>` and `<target>`. Put other placeholders in inline code if their names match HTML tags such as `<summary>`, `<section>` or `<header>`. Before the paragraph starts, the reader skips a line of two or more links with no other words. A single link can describe the tool. Use plain prose for the first paragraph. The reader handles a single level of parentheses in image paths and single-line inline code. It refuses a leading `FILL:` marker even with quotes, emphasis, backticks, spaces or a change of case. “Fill forms with tool X.” is fine. `career gain judge` shows the description it used. A correction helps only gains that are still pending: a judged result stays. The bet's `path` must be the full folder path, and `VISION.md` must not link out of the repo. When a description cannot be read, the gain stays pending with a message. Without an id, a gain that cannot be judged gets its own "not judged" line and the other gains are still judged. That includes a damaged evidence file or a bad field in one saved gain. A missing, non-text or repeated `id` is reported by row number. Run `careerbrew data edit career/gains.jsonl` to give each row a unique text ID. A batch with bad rows exits with code 2 unless damaged data stopped every gain, in which case it exits with code 1.

Before each model round the command checks that it can create a file in `career/`. If this write check fails, the command reports earlier results, names the file and stops with exit code 1. Only the final round can create a follow-up task, so only that round checks `work/tasks.yaml`. A damaged task list skips that gain without calling the models. The batch continues with later gains and exits with code 2 for a partial result. An unknown name is refused, and the message lists the allowed names; `--help` lists only the four built-in ones.

The evidence pointer is a public PR or commit URL, an event id (`event:<name>@<ts>` from `logs/events.jsonl`), or a drill score id (`drill:<item>@<at>`). Each judge is one fresh model call (local route first, `config/models.yaml`) that sees only the stage, tool, day, pointer and its content-free facts, never your `--how`. It answers "would this gain have happened in the same time without this tool?" with caused, helped or no, and cites the pointer. A gain is confirmed when 2 of 3 say caused or helped and cite it. Before any call, a gain is rejected when the job-search hours in the 7 days to it passed your baseline pace (`careerbrew jobs metric hours-week`) or the month's spend passed $100. After 2 unconfirmed rounds the gain stays unconfirmed and a task waits in your inbox. A round where no model answered does not count.

`career gain add` never gives an id that the file already holds, also after you delete a row. When two rows share an id, `career gain add` and `career gains` stop, name the id and change nothing. Give each gain a unique id with `careerbrew data edit career/gains.jsonl`.

## The day

1. `careerbrew indie run --json` ranks the active bets and names who gets a session (at most `work_session_cap`, and at most one `enabler`). In the repo's `TASKS.md`, add an indented `- **Bet**: <bet id>` line under a task to link it to the bet. The plan picks the first open, unblocked task with that exact bet ID, even when a higher-priority project task comes first. If none matches, it picks the first open, unblocked project task. For a GitHub issue queue, add the same field to the issue body. The planner reads open issues labeled `tasks.md`, skips blocked issues, and orders ties by priority then issue number. To fix failing checks first, configure a personal GitHub connector with `careerbrew connect github` and run `careerbrew config set indie_red_first true`. The planner checks the current github.com origin for open PRs authored by the token owner. It checks up to ten failing search results, oldest first, and returns the first PR number whose latest commit still has red checks. If the read fails or finds none, the task queue supplies the next action.
2. Open each bet brief with a filled-in `/goal` line naming each item, its end state and check. On reuse, the child loads run-goal if the native hook is inactive. The main session checks each open item’s `Tried:` list and `Blocked because:` reason before accepting a stop. Each ranked bet gets one project session (`careerbrew work session open <bet>`), which delivers that task in full. Each session starts on the model and effort in the plan's `session_start` (default: `opus`, which is `claude-opus-5-5`, at `low` effort). Change them with `careerbrew config set indie_session_model sonnet` (an alias from `session_models` in `config/models.yaml`) and `careerbrew config set indie_session_effort medium` (low, medium, high, xhigh, or max). If a saved value is no longer valid (an alias removed from `config/models.yaml`, or a hand-edited `settings.yaml`), the plan uses the default and says why in `session_start.warning`. The agent passes `model_id` and `effort` to the session start. A host may ignore a model or effort above the one `/work indie` itself runs on, so start `/work indie` on that model or higher. In Claude Code desktop, `start_session` applies `model` and `effort` only to a fresh start, never to a fork. Each id in `session_models` says on its line when a host last confirmed it. An alias that is blank, null or not text is left out, and a padded alias such as `" sonnet "` reads as `sonnet`.
   At handoff, record the host read-back with `careerbrew work session handoff <id> "<status>" --actual-model <reported-id> --actual-effort <reported-effort>`. If either value is unavailable, omit both flags. Read the pair in `.sessions[].session_start_actual` from `careerbrew work session list --all --json`. Restricted output hides model IDs outside the configured session catalog.
   Each session's title is an emoji, its name and its goal, for example `🟢 alpha: ship the synthetic parser`. The emoji says how much the session needs you: 🔴 an open ask (or blocked on your answer, approval, purchase or sign-in), 🟡 idle with open work or a PR ready for your review, 🟢 working or waiting only on watched CI, ⚪ handed off with nothing newer in flight (a merged PR alone is not done). careerbrew works it out from what it records (asks, handoff, claims, agent events) in `sessions.attention`, shown as `attention` in `careerbrew work session list --json`; `/work` uses the same function. Each session re-titles itself when its state changes.
3. `careerbrew indie measure <bet>` reads the metric: `KEEP`, `WATCH`, or `PIVOT`. A typed reading (`--value N`) requires `--yes` after owner confirmation. Two `PIVOT` readings in a row hold the bet until you decide. Use `careerbrew indie bet <bet> --first-reading YYYY-MM-DD` to delay regular readings until that local date. Activation still records its baseline. Pass an empty date to clear the schedule. To undo a mistake, use `careerbrew indie measure <bet> --remove-last --yes`. This removes only that bet’s latest reading and updates its hold. `careerbrew indie bets --json` reports the count of early non-baseline readings in `early_readings`.
4. `careerbrew indie end` records the day's agent-hours and asks per bet.
5. `careerbrew indie review` shows each week: outcomes, agent-hours per outcome, and asks per outcome.

What an agent sees: ids, states, counts, and `KEEP` / `WATCH` / `PIVOT`. A bet's hypothesis, its success and pivot lines, and each reading's value show only in your own terminal. The plan's `coverage` counts the repos, those with any next action (`with_next_action`), and those whose next action is a task (`with_task`).

Limits to know:

- The asks trend divides total asks by total outcomes for weeks with at least one day record. A recorded week with zero asks counts. The hours trend divides total hours by total outcomes for weeks with measured hours, including weeks with only adapter hours. A failed agent-time read leaves the week’s hours unknown.
- An outcome counts for the week its commit landed, even when no hours were recorded for that bet. Record hours every day (`careerbrew indie end`) or the cost per outcome reads too low.
- Give `--measure` one executable and its arguments, such as `--measure './bin/tool --metric'`. The command starts in the bet’s repo. Saving rejects a leading `cd`, unquoted home paths such as `~/bin/tool`, `$HOME` paths such as `$HOME/bin/tool` (also in double quotes, or as a `name=` value; not in the script of a shell's `-c`), and unquoted `&&`, `|`, or `;`. For a multi-step measurement, save the path to an executable script.
- A measure command that exits with an error records no reading.
- Undo works even if the bet has no measure command. The CLI erases the reading's value and keeps its position so past decisions still use the same reading count. Add `--json` for the bet ID and a `removed` flag.
- careerbrew's own bet reads its metric with `careerbrew telemetry users --days 28`: distinct public installs active in the last 28 days, from PostHog (issue #365). Save it with `careerbrew indie bet careerbrew --measure 'careerbrew telemetry users --days 28'` after you set the read key once: `careerbrew secret set posthog_personal_key` (a PostHog personal API key with scope `query:read`). Corporate use never reaches PostHog, so this number never includes it.

## How bets are ranked

- An **outcome** is a merged `feat`, `fix`, or `perf` commit in the bet's repo. Upkeep does not count.
- A bet's score is its outcomes per agent-hour plus a bonus for bets tried less (UCB1, Auer et al. 2002). An untried bet goes first, so each bet gets one turn before the numbers decide.
- A held or paused bet gets no session.
- Agent-hours come from the session clock. To read them from another tool, set `indie_agent_time_command` to a command with `{project}` and `{days}` that prints JSON with `toolMs` (milliseconds).

In a seeded 8-week simulation over 200 seeds, this ranking needs 38.5% fewer agent-hours per outcome than round-robin by weeks 7 to 8 (10th percentile 29.2%, worst seed 13.7%). `crates/cbcli/tests/indie_rows.rs` pins it.

## Your income goal

```bash
careerbrew indie goal --yes --monthly <amount> --by 2027-12-31
```

```bash
careerbrew indie income --yes --month 2026-11 --amount <amount>
```

You type both. Every command prints only a percentage of the target, so an agent never sees an amount.

## the indie and work-day tracks of `/work` improve each other

The indie track is the founder: bold, it counts outcomes per agent-hour. The work-day track is the operator: careful, it counts failed and blocked steps. Each keeps numbered lessons in its skill's `LESSONS.md`.

- `careerbrew peer status --for indie` lists the work-day lessons that the indie track has no verdict on, and the work-day source commits since its last review. `--for work` does the reverse.
Each file has one owner: `commands/work.md` and `skills/careerbrew-work-day/` are the work side's; the indie track's steps live in `skills/careerbrew-indie/track.md`.
- `careerbrew peer experiment --side indie --start "<change>" --metric hours_per_outcome --lesson L-work-4` starts a trial. One trial per side at a time.
- After 3 days or more, `careerbrew peer experiment --side indie --close` compares the metric with its 14-day baseline: `KEEP` or `REVERT` needs a 10% move, less is `NEUTRAL`, no number is `NO-DATA`. It prints the line to add to `LESSONS.md`.

On the corporate machine, run `careerbrew peer export > lessons.txt`. The command scans the pending work lesson lines before printing any of them. Open trials and trials without a lesson produce no lines. Review the file for business details and carry only approved process rules to the personal machine.

On the personal machine, run `careerbrew peer import --file lessons.txt`. It scans the file again and adds missing lines to `skills/careerbrew-work-day/LESSONS.md`. New work lessons get the next local number. Repeating the import skips existing lines. Review the diff and submit it by pull request.

## See every project at once

The Indie view in the web app (`careerbrew open --view indie`) and `careerbrew indie dashboard` show every bet that is not killed, the ones that need you first: a deadline passed, CI red, a held bet, or a folder that is gone. A table with a totals footer comes first, then one card per project. Each fact names its source, or says Unknown, why, and the command that fills it.

| Fact | Source | When it is missing |
|---|---|---|
| Users | `careerbrew indie bet <id> --users-command '<cmd>'` (PostHog, D1, any command whose last line is a number; run in the repo with no shell), else a value you type with `--users N` | Unknown, with the two commands |
| MRR | `--mrr-stripe keychain:<item>` (a restricted read-only Stripe key, by reference only), `--mrr-command '<cmd>'`, else `--mrr N` | Unknown, with the three commands |
| Revenue | last month's `careerbrew indie income` for the bet | Unknown, with the `indie income` command |
| Open source, license, CI, Rust, stars, open PRs, outside issue authors, last release | one `gh api graphql` call per repo; without gh: the LICENSE file, `.github/workflows`, `Cargo.toml` | Unknown: gh is missing or signed out, or origin is not a GitHub repo |
| Task backend and open tasks | agentbrew's order: `Agentfile.yaml`, `.agents/tasks.config.yaml`, `.tasksmd.json`, then `TASKS.md`; open tasks from `TASKS.md` or the `tasks.md` issue label | Unknown for Jira, or for issues in another repo |
| Bet and deadline | `bets.yaml` (`--deadline YYYY-MM-DD`) | the bet waits for its fields; no deadline |
| Next goal | the bet's `--goal`, else `VISION.md` or `ROADMAP.md` | Unknown, with the `--goal` command |
| Last commit, outcomes, agent hours | git, and `careerbrew indie end` | no commits; no session in 28 days |

Users and MRR show their % change against the newest reading of an earlier day; revenue against the month before. Repo facts are cached for 6 hours, keyed by the repo's head, origin, and sources; **Refresh** (or `--refresh`) reads them again. If a refresh fails, the Indie view shows the command's error and keeps the last board (issue #856).

## Privacy

Bets, goal, income, readings, and day rows live encrypted in `private/indie/`; trials live in `private/peer/`. `careerbrew indie` refuses a corporate-role machine. A bet's measure command and the agent-time command run on your machine with no shell; careerbrew reads one number from their output. The Indie dashboard shows user counts, MRR, and revenue only in your own terminal and browser; an agent's `--json` sees only whether each is known, and its event logs counts. Details: [privacy.md](privacy.md).
