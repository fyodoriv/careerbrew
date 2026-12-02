---
name: careerbrew-switch-strategy
description: Builds the owner's job-switch strategy and dated plan. It interviews the owner (track, pay floor, where they can work, start date, weekly hours, company kinds), checks the track against the code they actually shipped in the last year, compares two or three strategies, recommends one, and writes a private HTML strategy page with a week-by-week plan. Use when the owner says "plan my job switch", "what is my job search strategy", "which role should I aim for", "help me switch jobs", or "should I go for staff". Don't use to scan or rate postings (use careerbrew-job-hunt), to research one company's loop (use careerbrew-company-research), or on a corporate-role machine.
---

# Job-switch strategy

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

The rule that shapes the plan: each company gives about one loop per season. So the plan orders companies in waves the owner can read: **Warm-up** (real jobs, applied to first so their interviews build skill), **Top pick**, then **Stretch**, which starts only after a top-pick loop passes the onsite. Show each wave with the Monday it starts; never the bare words practice, target or dream.

## Steps

1. **Read what careerbrew knows.** Run `careerbrew data show jobs/criteria.yaml`, `careerbrew data show profile.yaml`, and `careerbrew jobs plan`. Note the gaps (an empty field, a skill rated 2 or less). If a file is missing (`no such data file`), treat every field as unknown and ask for it in the questions. Read `careerbrew jobs strategy` too, so the plan builds on its phases (shown to the owner as Warm-up, Top pick and Stretch) instead of drifting from them.
2. **Ask questions in rounds** (the structured question tool when it exists, up to four questions per round, recommended option first) until every intake field is answered. Each question says what it decides. Cover: track (for example frontend/product staff, AI/LLM product, full-stack, platform), pay floor and currency, where the owner may legally work (citizenship, visa, time zones), start date and hours a week, and company kinds (remote-first, big-pay, AI, dev tools, helps the world, creativity). Treat a free-text answer as the answer.
3. **Be real about the track.** Check the owner's last-year work, not only self-ratings: commit counts and languages per repo in their apps folder (`git log --since=<1 year ago> --oneline | wc -l`, file extensions), and whether the code calls a model. Say which track the evidence supports and which needs more proof, with the numbers. Never claim ML research skill from app-level LLM use.
4. **Compare 2–3 strategies** in one table: track, company pool size, main gap, weeks to ready, risk. Recommend one and say why in two sentences.
5. **Write the dated plan**, week by week, inside the owner's hours: study blocks (from `careerbrew-study-plan`), proof projects, application waves (Warm-up, then Top pick, then Stretch, each with its Monday; only companies the shortlist marks Yes or Region; companies from `careerbrew-company-shortlist`), and checkpoints with pivot lines (for example "fewer than 2 recruiter replies from 10 warm-up applications by week N: rewrite the resume, do not apply wider").
6. **Measure table and open questions.** The page has a Measure table (metric, baseline, target, numeric pivot line, the command that prints it: `careerbrew jobs metric <name> --json` for applied-to-screen, screen-to-onsite, onsite-to-offer, drill-score and hours-per-offer; `careerbrew jobs week`) and one "Open questions" section listing every unknown (pay, remote status, prices) with the step that closes it. Each measure has a baseline (the owner's last search when one exists, with the % change) and a target date inside the plan week that checks it. The page opens with a "Day 1" line: the single first action and its time cost, and when the plan starts later, the first application date and the top pick by name.
7. **Save.** Set the target: `careerbrew goals set "<role>" --kind job-search --date <first day at new job>`. Write the page to `<data folder>/out/reports/job-switch-strategy-<YYYY-MM-DD>.html` (plain HTML, no script). It holds private data: show it locally. Only when the owner says their career data may leave the machine (a personal machine, never a corporate one), also publish it as a private Claude Dashboard (Artifact "Data" type) with the company, plan, measure and education tables as attached files, with an animated explainer (Claude Motion, https://claude.com/resources/articles/dashboards-and-motion) where it helps; keep careerbrew's own web app as the main UI. Record the owner's answers with `careerbrew data edit jobs/criteria.yaml` only after the owner says yes to each change.
   - **Command center file.** Also write `<data folder>/out/reports/job-switch-<YYYY-MM-DD>.json` (mode 600). careerbrew's web app reads the newest one and shows it in Command center as Companies to apply to, Study plan (this week marked) and Measures; Next 3 actions then shows this week's study task. Shape, version 1: `{"version": 1, "companies": [...], "weeks": [...], "phases": [...], "measures": [...], "open_questions": [...], "resources": [...], "before_start": "<Day 1 line>"}`. Each company: `company`, `fit` (`pay`, `ai`, `dev`, `world`, `remote`: whole numbers 0 to 2), `canada` (`yes`, `region`, `ask` or `no`), `pay_known`, `role`, `fit_note`, `where_remote`, `canada_url` (an `https://` page a person can read), `canada_label`, `canada_note`, `evidence` (the quote), `post_date`, `ask_by` and `checked` (`YYYY-MM-DD`), `when`, `pay`, `rounds`, `judge`, `ai`, `prep`, `story`, `next`, `stage`, `loop_source`, `loop_source_kind`. Each week: `week`, `date` (its Monday, `YYYY-MM-DD`), `stage`, `main`, `side`, `check`, `hours`. Each phase: `weeks` ("4–9"), `dates`, `stage`, `do`, `check`. Each measure: `metric`, `baseline`, `target`, `pivot` (with its number), `command`, all filled. Each open question: `question`, `next` (the step that answers it), `by` (`YYYY-MM-DD`). Each resource (from careerbrew-study-plan): `gap`, `resource`, `cost`, `hours`, `link` (`https://`). Keep each week's `hours` within the owner's weekly limit. careerbrew ranks the companies itself, so never write a rank. Then open Command center (`careerbrew open`, Job search → Command center) and check that it shows no file problem.
8. **Measure.** The plan's number is `careerbrew jobs week` against the baseline; say each number as a % change.

Rules:
- Never apply or message anyone for the owner. Draft only.
- Every company or pay claim on the page links a source opened in this session.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-switch-strategy/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
