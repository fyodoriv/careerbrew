---
name: careerbrew-company-shortlist
description: Rank employers by remote rules and pay. Use when asked "which companies match me" or "propose companies". Compare interview rounds and when to apply. Don't use to scan openings.
---

# Company shortlist

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

Recheck every company live, even those an earlier list ruled out. Use `careerbrew-job-hunt` for a search for open positions.

## Steps

1. **Criteria.** Read the career-ops profile (`<data root>/career-ops/`, `careerbrew-career-ops` skill) and `careerbrew data show profile.yaml`. If a file is missing (`no such data file`), treat every field as unknown and ask for it in the questions. If the owner's legal work places or pay currency are unclear, ask before research: a company that cannot hire in the owner's country is not a match.
2. **Start from known files.** Reuse `knowledge/companies/*.yaml` (sourced loops). For each other candidate, open the official careers page or handbook first, then a public guide (interviewing.io, Hello Interview, Tech Interview Handbook). Use the `careerbrew-browser-research` skill for pages that need JavaScript.
3. **Keep only companies with proof** that they hire remote engineers in the owner's country (a posting still open, or a policy page current, on the date you check it; an expired posting is not proof). Drop the rest and list them under "Dropped" with the reason and a quote. Check every company again, including ones an older list (Notion, last season) marked as failing, with the same fields and ranking as every other row (an old list is a lead, never a separate list): a 2025 "can't hire in Canada" was wrong for GitHub in 2026. Read the public jobs-board JSON where it exists (`boards-api.greenhouse.io/v1/boards/<board>/jobs`, `api.ashbyhq.com/posting-api/job-board/<board>`) and quote the location field.
   - **Re-check each posting through career-ops.** Put the posting URLs, one per line, in `liveness-urls.txt` in the career-ops data folder (`<data root>/career-ops/`; `careerbrew ops status` prints it as `data:`), never in the repo or your current folder: the list shows where the owner applies. Run `careerbrew ops run liveness --no-fallback --no-record --file <data root>/career-ops/liveness-urls.txt`, then delete the file. A completed check exits 1 if any posting is expired or uncertain. Keep the per-URL verdicts. It reads the public API of Greenhouse, Ashby, Lever, Workday (`wday/cxs`), SmartRecruiters, Workable and more, with no browser. It answers `active`, `expired` or `uncertain` for each URL. Never add a board reader in careerbrew: career-ops owns them (`docs/career-ops.md`).
   - **An unread board is a gap, not an answer.** The check says `uncertain`, or no reader knows the board (a big-company careers site, a site that blocks plain fetches): write "posting open: unknown" in the row, never open or closed. Name the gap: the board kind, why it could not be read, a re-check date (7 days after the check, and before the company's wave starts), and the step that closes it. That step is the `careerbrew-browser-research` skill, or the same `liveness` run without `--no-fallback` (it opens the page in a browser). Count unknown rows apart in every total ("75 of 95 read; 20 unknown, re-check by <date>").
   - Mark each kept company with one word. **Yes**: the quote names the owner's country. **Region**: it names a region that holds it (North America, the Americas, anywhere); say which region. **Ask**: it names neither; the owner asks the recruiter by a set date, and the plan holds the application until the answer is yes. A "companies that hire in <country>" total counts Yes and Region and says how many of each; Ask rows are counted apart.
   - The link is a page a person can read (a job post or careers page), never an API URL or a spreadsheet export. Show the post's own date (the board's `first_published` or `publishedAt`) next to the quote. For a company with no matching post, count its open posts and the ones that name the owner's country ("0 of 188 open posts name Canada").
4. **Pay.** Use the levels.fyi MCP (see `careerbrew-job-hunt`) or a posted range; write "unknown" rather than guess. Mark pay below the owner's floor. To compare pay between cities or roles, use `careerbrew-job-market`.
5. **One row per company:** name, kind, fit reason (cite the owner's skills or shipped work), remote evidence URL, pay with source, loop steps in order (screen, coding style, take-home or live, system design, behavioral, staff extras such as a written doc or a project deep dive), AI-use rule, goal fit, when to apply. Link a source opened in this session for each fact (one link per cell, not one per row), mark it official or third-party, and add the date you checked the row. Remote-hiring proof and loop steps need two independent sources, at least one official; a fact with one source is marked "single source".
   - In each pay and remote cell, put a verbatim quote of 15 words or fewer next to its source link. Choose the words that show the pay or eligible location. If no opened source supports the cell, keep its unknown or Ask status and leave the quote blank.
   - Add a **Sources read** list for every company researched, including dropped companies. For each source you tried, record its link, the date checked, and what you found. Mark failed opens, redirects and stale sources as Unverified and say why. Keep failed reads in the list even when another source confirms the fact.
6. **Rank by goal fit.** Score 0–2 points for each kind of company the owner wants (for example big pay, AI, developer tools, helps the world or creativity, remote-first), out of 10, and show the points per part in the table row. Pay scores 2 when the whole posted band is at or above the floor, 1 when only its top reaches the floor, and 0 when pay is not posted (show it as `Pay 0?`) or below the floor. Unposted pay does not make a company a Backup. Rank only Yes and Region rows; list Ask rows apart, unranked and out of the plan, until a recruiter says yes. Keep every company the owner finds interesting, even one that misses a must-have: mark what it misses (`misses`: `post` when no matching post is open today, `pay` when posted pay is under the floor) and rank it below the rest. Compute the rank in code: no misses first, then `post`, then `pay`; within each, goal fit, then pay points, then AI points, then name; say that rule on the page.
7. **Say when to apply, in plain words, with the Monday it starts.** Warm-up (real jobs the owner would take, applied to first so their interviews build skill), Top pick, Stretch (only after a top-pick onsite goes well), Backup (pay below the floor). Never show the bare words practice, target or dream: owners do not know what they mean.
8. **Keep the knowledge.** For a company the owner picks as a top pick or stretch, run `careerbrew-company-research` so its loop lands in `knowledge/companies/` and the interview coach can use it.
9. **On a page or dashboard**, keep the company table to 6 columns or fewer at 16 px or larger, with the long text (points, rounds, prep) in one expandable card per company. Build every count and date on the page from the data, never typed by hand. careerbrew's own web app is that page: put the rows in the `companies` list of `out/reports/job-switch-<YYYY-MM-DD>.json` (shape in `careerbrew-switch-strategy`, step 7), and Command center ranks and shows them. When a job-switch file already exists, copy the newest one to today's name and replace only its `companies` list, so its study plan, measures and target stay (issue 823); a file without them makes Command center borrow the older plan and name that file as a problem. Its table cuts `where_remote` and `when` after 15 words, so start each with the fact that decides the row (Yes, Region or Ask with the country; the wave and its Monday) and put the rest after it.

Rules:
- At least 12 sourced companies before you call the list done; if fewer exist, say how many and why.
- Put any source that redirects, is older than 12 months, or could not be opened in an "Unverified" section, never as a pass.
- Loops change often: show the date you checked each one, and tell the owner to confirm with the recruiter.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-company-shortlist/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
