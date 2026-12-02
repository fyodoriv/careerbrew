---
name: careerbrew-job-hunt
description: Runs the job-hunt pipeline. It scans job boards, filter by criteria, propose Want scores, collect ratings, refit weights, and build the season strategy (learn, practice companies, target, dream). Use when the user wants a new job, asks "find me jobs", "which companies should I apply to", "rate these jobs", or "what is my job search plan". Don't use on a corporate-role machine, for interview practice itself (use careerbrew-interview-drill), or for questions about the current job.
---

# Job hunt

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

The constraint that shapes everything: each company gives about one interview loop per season. The order of applications matters more than their count.

1. **Criteria first.** If `private/jobs/criteria.yaml` or `sources.yaml` is empty, interview the user for: titles, minimum level, remote or locations, minimum salary, companies to exclude, and 10–30 companies to watch. Find each company's public ATS slug (Greenhouse, Lever, Ashby) from its careers page. Write them to `sources.yaml`.
2. `uv run careerbrew jobs scan`, then `uv run careerbrew jobs list --top 15`. Present the list with the top Want reasons.
3. **Ask for ratings** (1–5) on at least 8 postings, mixing high and low scores. Record each with `jobs rate`. Then run `uv run careerbrew jobs learn` and report the agreement before and after.
4. `uv run careerbrew jobs strategy`. Explain the phase, the gates, and the practice companies chosen for skill transfer. Gaps became drill items.
5. Keep the funnel honest: after each real interview stage, `uv run careerbrew jobs log <company> <tier> <stage>`.
6. **Measure the search against the last one (US-116).** Once: `uv run careerbrew jobs search-start --date <week 1> --baseline-hours <h> --baseline-weeks <w>` (the owner's own numbers; default 234 h and 39 weeks; until it runs, the search starts at the first logged hour), then `uv run careerbrew jobs plan` for the dated 13-week plan (at most 8 h a week). Each week: the owner logs hours careerbrew did not time with `uv run careerbrew jobs hours <h> --kind <kind>` (cards and drills time themselves), and you show `uv run careerbrew jobs week`. Say each primary number as a % change against the baseline, and name every pivot line crossed with its rule. One number for `indie measure`: `uv run careerbrew jobs metric <name>` (the last line is the number).
7. **The command center (US-117).** Point the owner to Command center in the web app (`uv run careerbrew open`, then Job search → Command center): one page with the target and its timeline, ranked companies, the latest openings by source, this week's job news, the pipeline, hours, and the next 3 actions. It reads the data the steps above write, so keep them current: the target is the nearest `job-search` goal (`uv run careerbrew goals set "<role>" --kind job-search --date <first day at the new job>`); lead times live in `jobs/target.yaml` (`notice_weeks`, `max_gap_weeks`, `negotiate_weeks`, `loop_weeks`, `response_weeks`; edit with `uv run careerbrew data edit jobs/target.yaml`). Each week, write the job news page to `<data folder>/out/reports/job-trends-<YYYY-MM-DD>.html` (the Monday of the week): a `<title>`, then one `<h2>` per section (Changes this week, Challenge to the plan, Shortcuts, Companies to watch, Sources) with `<li>` or `<p>` items; the page shows the first 3 items of each section. Plain HTML, no script.

**levels.fyi (official free MCP).** For open jobs with posted pay, add `- kind: levels` (with `query: staff software engineer`) to `jobs/sources.yaml`; `jobs scan` then pulls them. Company level pay for postings with none needs the user's own free levels.fyi sign-in: a `token:` secret reference on that source (never a shared token; levels.fyi allows personal, non-commercial use only). When the user asks "what does staff pay at X", "is this offer fair", or "which companies pay most for this level", and the `levels` MCP server is connected, use its read tools: resolve names first (`search-companies`, `search-locations`, `search-job-families`), then `get-salaries-by-company-level`, `get-company-levels`, or `get-salary-percentiles`. All pay is yearly USD. If the server is missing: `claude mcp add --transport http levels https://mcp.levels.fyi/`. Never call `add-salary-submission` or `upload-resume`, never scrape www.levels.fyi, and stay under 20 calls a minute.

Rules:
- Never apply or message anyone for the user. Draft only.
- To plan the whole switch (strategy, a company list with loops, a study plan), use `careerbrew-switch-strategy`, `careerbrew-company-shortlist` and `careerbrew-study-plan`.
- Never suggest a dream company before the dream gate passes. Explain the cost: the loop is gone for the season.
- Each claim about fit cites the posting's skills or the Want features.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-job-hunt/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
