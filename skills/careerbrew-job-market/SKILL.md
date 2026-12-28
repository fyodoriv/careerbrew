---
name: careerbrew-job-market
description: Answers pay and demand questions from careerbrew's job-market facts, by role, level and city. Use when the user asks "what does a staff AI engineer earn in Toronto", "are there AI jobs in San Francisco", "how many front-end jobs are there", "compare this job in two cities", or "what would I save if I moved" (then it hands the money part to cashcast). Don't use to scan or score postings (use careerbrew-job-hunt or careerbrew-career-ops), to plan a job switch (use careerbrew-switch-strategy), or on a corporate-role machine.
---

# Job market

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

1. **Read the facts.** `careerbrew jobs market [--role R] [--level L] [--city C] [--json]`. It prints pay, the postings behind each median, hiring demand and work-permit facts. If it says the facts are stale, say so.
   Your own rows are hidden. Never pass `--show` yourself: say how many are hidden and let the user run it.
2. **Fix the exact role in one line before looking at pay.** AI engineer, ML engineer, web developer and "all software" are different roles.
3. **Fill gaps from public job boards, never from search summaries.**
   To refresh the posting sample, run one command from the source checkout:
   `cargo run --locked --quiet -p careerbrew-reports --bin job-sample -- --live`
   It applies the rules of `config/job-sample.yaml` and prints `pay` and `postings` rows for `knowledge/job-market.yaml`.
   `--saved <folder>` reads saved answers instead. A board that is not read is named in a comment: add its ads with `--rows <file>` (the same `postings:` format).
   Read the comments and check the rows before you copy them into the facts.
   The boards are:
   - `https://boards-api.greenhouse.io/v1/boards/<company>/jobs?content=true`
   - `https://api.ashbyhq.com/posting-api/job-board/<company>?includeCompensation=true`
   - `https://api.lever.co/v0/postings/<company>?mode=json`

   Write the selection rules (titles, levels, places, currency) before you see a median. Count one posting per company. An ad that names San Francisco and also "Remote within Canada" counts in both cities.
4. **Compare like with like.** Never compare salary alone with total pay. The best evidence is one company that posts both cities.
5. **Levels.fyi** figures come only through `careerbrew jobs levels` or the official MCP, and are stored only in the private file. A search summary of its pages is not a source: with no sign-in, say the figure is missing.
6. **Your own rows** go in `jobs/market.yaml` in the data root (`careerbrew data edit jobs/market.yaml`; format in `docs/cashcast.md`). An offer the user got goes only there, never in `knowledge/`.
7. **Money questions go to cashcast.** For "what would I save", "is this offer worth moving for", or anything about tax, rent or take-home pay, run cashcast: `cashcast` on the PATH, else `~/apps/cashcast/bin/cashcast`. `jobs compare` reads the job-market facts from careerbrew and the user's own job from cashcast's profile. For one offer: `jobs compare --pay <amount> --city <city>`, plus `--salary-only` when the amount has no bonus or stock. Then follow cashcast's `skills/job-compare/SKILL.md` for the answer: give a range, not a winner, give the break-even pay, and save it only in the user's private reports. When cashcast is not installed, say so, give the pay facts, and never estimate the tax.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-job-market/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
