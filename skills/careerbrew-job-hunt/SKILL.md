---
name: careerbrew-job-hunt
description: Runs the job-hunt pipeline. career-ops scans job boards and scores each job; careerbrew turns its reports into the season strategy (learn, practice companies, target, dream), the pipeline and the search measure. Use when the user wants a new job, asks "find me jobs", "which companies should I apply to", "score these jobs", or "what is my job search plan". Don't use on a corporate-role machine, for interview practice itself (use careerbrew-interview-drill), or for questions about the current job.
---

# Job hunt

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

The constraint that shapes everything: each company gives about one interview loop per season. The order of applications matters more than their count.

1. **career-ops does the search.** careerbrew no longer scans boards, filters or scores jobs (`docs/career-ops.md`). If `careerbrew ops status` says career-ops is missing, run `careerbrew ops install`. Its profile, CV and portals hold the owner's titles, level, places, pay floor and companies; load the `careerbrew-career-ops` skill to set them up.
2. `careerbrew ops run scan` finds openings and puts each new one in career-ops's inbox (`data/pipeline.md`); it writes no report. Then evaluate the whole inbox with career-ops's `pipeline` mode (`careerbrew ops mode pipeline` prints its prompt; follow it): it writes one report per job with a 1–5 score and checks each posting off. For one posting the owner pastes, use the `oferta` mode (`careerbrew ops mode oferta`). Never scan again while the inbox has postings: the scan skips every posting it has already seen. Never write a careerbrew copy of a career-ops feature.
3. `careerbrew jobs strategy`. It reads the reports (Want = score × 20) and prints each suggestion as its report number, suggested tier and Want (the companies are in `out/strategy.md` and Job hunt in the web app); the owner chooses each job and its tier with `careerbrew jobs choose <report number> <tier>` (careerbrew never chooses). `jobs choose` refuses a report with no score, a company spent this season, and a number two reports share; say its reason. Explain the phase, the gates, and how the suggested tiers follow the score.
4. **Apply and track (`docs/career-ops.md`, "Apply and track").** For each chosen report, in this order: tailor with `careerbrew ops mode pdf` (and `ops mode cover` when the form asks for a letter); fill the form with `careerbrew ops mode apply`, which stops before Submit, and the owner presses Submit; once the owner says it is sent, the apply mode sets the report to Applied in career-ops's tracker; follow up with `careerbrew ops mode followup` (drafts only). Keep the funnel honest with one tracking step: career-ops's tracker. After each real interview stage, update it through career-ops (`careerbrew ops mode tracker`). careerbrew reads that tracker for the funnel, the Command center pipeline and the companies spent this season, so never log the same application again. Use `careerbrew jobs log <company> <tier> <stage>` only for a company with no career-ops report (a referral or a recruiter call). A `screen` or `onsite` puts "Prep for <company> <stage>" first in Command center: run `careerbrew ops mode interview-prep`, then careerbrew's drills (`careerbrew-interview-drill`).
5. **Measure the search against the last one (US-116).** Once: `careerbrew jobs search-start --date <week 1> --baseline-hours <h> --baseline-weeks <w>` (the owner's own numbers; default 234 h and 39 weeks; until it runs, the search starts at the first logged hour), then `careerbrew jobs plan` for the dated 13-week starter plan or the saved switch plan. If the owner states their weekly hours, pass `--hours-per-week <h>` to `jobs search-start`. Command center uses that pace to check study weeks. Each week: the owner logs hours careerbrew did not time with `careerbrew jobs hours <h> --kind <kind>` (cards and drills time themselves), and you show `careerbrew jobs week`. Say each primary number as a % change against the baseline, and name every pivot line crossed with its rule. For `indie measure`, use `careerbrew jobs metric <name>`. The last line is the number or, for drill score and card retention without samples, `no data yet`. No reading is saved in that case. Retry after a drill or review.
6. **The command center (US-117).** Point the owner to Command center in the web app (`careerbrew open`, then Job search → Command center): one page with the target and its timeline, ranked companies, the latest career-ops reports by score, this week's job news, the pipeline, hours, and the next 3 actions. It reads the data the steps above write, so keep them current: the target is the nearest `job-search` goal (`careerbrew goals set "<role>" --kind job-search --date <first day at the new job>`); lead times live in `jobs/target.yaml` (`notice_weeks`, `max_gap_weeks`, `negotiate_weeks`, `loop_weeks`, `response_weeks`; edit with `careerbrew data edit jobs/target.yaml`). Each week, write the job news page to `<data folder>/out/reports/job-trends-<YYYY-MM-DD>.html` (the Monday of the week): a `<title>`, then one `<h2>` per section (Changes this week, Challenge to the plan, Shortcuts, Companies to watch, Sources) with `<li>` or `<p>` items; the page shows the first 3 items of each section. Plain HTML, no script.

**levels.fyi (official free MCP).** For saved company level pay that career-ops's offer modes can use, run `careerbrew jobs levels <company>` (the user runs `careerbrew jobs levels-sign-in` once; the token then renews itself); with no company it shows the saved bands. Company level pay needs the user's own free levels.fyi sign-in (never a shared token; levels.fyi allows personal, non-commercial use only). When the user asks "what does staff pay at X", "is this offer fair", or "which companies pay most for this level", and the `levels` MCP server is connected, use its read tools: resolve names first (`search-companies`, `search-locations`, `search-job-families`), then `get-salaries-by-company-level`, `get-company-levels`, or `get-salary-percentiles`. All pay is yearly USD. If the server is missing: `claude mcp add --transport http levels https://mcp.levels.fyi/`. Never call `add-salary-submission` or `upload-resume`, never scrape www.levels.fyi, and stay under 20 calls a minute.

**Pay across cities and savings.** For "what does an X earn in Y", use the `careerbrew-job-market` skill. For tax, rent, take-home pay or savings, use cashcast through that skill.

Rules:
- Never apply or message anyone for the user. Draft only.
- To plan the whole switch (strategy, a company list with loops, a study plan), use `careerbrew-switch-strategy`, `careerbrew-company-shortlist` and `careerbrew-study-plan`.
- Never suggest a dream company before the dream gate passes. Explain the cost: the loop is gone for the season.
- Each claim about fit cites the career-ops report (its score and reasons).

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-job-hunt/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
