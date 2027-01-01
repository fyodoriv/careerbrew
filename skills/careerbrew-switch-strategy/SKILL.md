---
name: careerbrew-switch-strategy
description: Compare paths to a new role. Use when asked "plan my job switch", "which role should I aim for", "should I go for staff", "what is my job search strategy" or "help me switch jobs". Don't use to rate postings.
---

# Job-switch strategy

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

Stop on a corporate-role machine. Route scans and ratings to `careerbrew-job-hunt` and single-company interview research to `careerbrew-company-research`.

The owner is not sure that a new profession is realistic? Use `careerbrew-profession-switch` first, then come back with the meaning they picked.

The rule that shapes the plan: each company gives about one loop per season. So the plan orders companies in waves the owner can read: **Warm-up** (real jobs, applied to first so their interviews build skill), **Top pick**, then **Stretch**, which starts only after a top-pick loop passes the onsite. Show each wave with the Monday it starts; never the bare words practice, target or dream.

## Steps

1. **Read what careerbrew knows.** Run `careerbrew data show profile.yaml`, read the career-ops profile (`<data root>/career-ops/`, `careerbrew-career-ops` skill), and `careerbrew jobs plan`. Note the gaps (an empty field, a skill rated 2 or less). If a file is missing (`no such data file`), treat every field as unknown and ask for it in the questions. Read `careerbrew jobs strategy` too, so the plan builds on its phases (shown to the owner as Warm-up, Top pick and Stretch) instead of drifting from them.
2. **Ask questions in rounds** (the structured question tool when it exists, up to four questions per round, recommended option first) until every intake field is answered. Each question says what it decides. Cover: track (for example frontend/product staff, AI/LLM product, full-stack, platform), pay floor and currency, where the owner may legally work (citizenship, visa, time zones), start date and hours a week, and company kinds (remote-first, big-pay, AI, dev tools, helps the world, creativity). Treat a free-text answer as the answer. For a pay floor or where to live, read the pay facts with `careerbrew-job-market`; cashcast does the savings maths.
3. **Be real about the track.** Check the owner's last-year work, not only self-ratings: commit counts and languages per repo in their apps folder (`git log --since=<1 year ago> --oneline | wc -l`, file extensions), and whether the code calls a model. Say which track the evidence supports and which needs more proof, with the numbers. Never claim ML research skill from app-level LLM use.
4. **Compare 2–3 strategies** in one table: track, company pool size, main gap, weeks to ready, risk. Recommend one and say why in two sentences.
5. **Write the dated plan**, week by week, inside the owner's hours: study blocks (from `careerbrew-study-plan`), proof projects, application waves (Warm-up, then Top pick, then Stretch, each with its Monday; only companies the shortlist marks Yes or Region; companies from `careerbrew-company-shortlist`), and checkpoints with pivot lines (for example "fewer than 2 recruiter replies from 10 warm-up applications by week N: rewrite the resume, do not apply wider").
   - Use the study skill's labeled `main` and `side` blocks in both the page and its week data (including an attached `weeks.json`). Before saving, pipe the study rows as a JSON array to `cargo run --locked --quiet -p careerbrew-reports --bin switch-report -- weeks` from the careerbrew checkout. Exit zero with no output means the rows passed. If it names a row, revise the tasks inside that week's hours. Compare the week numbers with the schedule so a missing week cannot pass. Check the two tasks actually practice their named rounds.
   - Drill behavioral at least once in every 5 weeks, and put a mock or practice interview in a week before the last top-pick application goes out. Start each top-pick company's `when` with `Top pick` and its Monday.
   - Coding practice does not stop: each week before the last application names a coding topic, and at least one mock is a timed live-coding mock.
   - Write the conflict, influence and failure stories in a named week, and drill the recruiter screen and pay talk (30 minutes) before the first application.
   - A behavioral mock comes before the first top-pick application. Each mock names who scores it and the rubric.
   - A company with no known interview rounds gets an open question with a date. A company with `ai: 2` needs one week that practises an AI design or practical round.
   - The warm-up wave has at least eight companies and ends with a go / no-go check before the first top-pick application. The resume check uses the warm-up answers, so it fires before the top picks are sent.
   - Each application week checks that the posting is still open and names the fallback.
   - A company that is not decided (`ask_by`) gets a yes / no rule: which wave it joins, or that it drops out.
   - Weekly hours include the resume, applications and screens, not only study. `main` and `side` each show their hours.
   - Never tell the owner to ask or tell their employer, manager or HR about a résumé line, a date, a title or anything else that shows a job search. Use their own records, or leave the claim out. Before saving, read every week, phase, measure and the Day 1 line yourself and remove anything that would show a job search at work. Step 7 also checks the draft with the `employer` filter. It is a safety net for the clearest wording, not the judge.
   - Text meant for use at work (a calendar block title, a work-machine note, a lesson or message read there) holds no job-search word. The list is `config/work-safe-words.yaml` (`blocked`, and `allowed` work talk). Pipe each such text to `cargo run --locked --quiet -p careerbrew-reports --bin switch-report -- work-words`, and rewrite until it prints nothing.
   - Pass the plan quality checklist below.
6. **Measure table and open questions.** The page has a Measure table (metric, baseline, target, numeric pivot line, the command that prints it: `careerbrew jobs metric <name> --json` for applied-to-screen, screen-to-onsite, onsite-to-offer, drill-score and hours-per-offer; `careerbrew jobs week`) and one "Open questions" section listing every unknown (pay, remote status, prices, a posting whose board could not be read) with the step that closes it. Re-check postings as `careerbrew-company-shortlist` step 3 says (`careerbrew ops run liveness`, with the URL list in `<data root>/career-ops/liveness-urls.txt`, deleted after the run). A completed check exits 1 if any posting is expired or uncertain. Use each posting’s verdict in the plan. Each unread board is its own open question: the company, the board kind and why it could not be read, the re-check step, and a re-check date. Never count it as open or closed. Each measure has a baseline (the owner's last search when one exists, with the % change) and a target date inside the plan week that checks it; that week's `check` names the measure. Write each baseline with its date and count (`2 of 10 on 2026-06-30`) and show the target's % change. A pivot must be reachable with the plan's own number of applications: use a count (`0 screens from 8 warm-ups by week 7`), not a rate on a tiny sample. Before the first drill or card review, write exactly `no data yet` as that measure's baseline. Wait for a sample before checking the pivot. Then replace the placeholder with the measured number and date, such as `0.4 on 2027-01-03`. The page opens with a "Day 1" line: the single first action and its time cost, and when the plan starts later, the first application date and the top pick by name. It names its date, the command that starts the lessons (`careerbrew teach next`) and how long that takes.
7. **Save.** Set the target: `careerbrew goals set "<role>" --kind job-search --date <first day at new job>`. A nearer goal (next week's onsite) stays current and the target joins the queue behind it; tell the owner which goal the command says stays current or was replaced. A target dated the same day as the current goal, or earlier, replaces it. Add `--minutes <n>` from the plan's weekly hours: without it the new goal gets the default minutes, not the old goal's. Write the page to `<data folder>/out/reports/job-switch-strategy-<YYYY-MM-DD>.html` (plain HTML, no script). It holds private data: show it locally. Only when the owner says their career data may leave the machine (a personal machine, never a corporate one), also publish it as a private Claude Dashboard (Artifact "Data" type) with the company, plan, measure and education tables as attached files, with an animated explainer (Claude Motion, https://claude.com/resources/articles/dashboards-and-motion) where it helps; keep careerbrew's own web app as the main UI. Record the owner's answers in the career-ops profile (`careerbrew-career-ops` skill) only after the owner says yes to each change.
   - **Check the draft first.** Write the Command center file below to `<data folder>/out/reports/draft-job-switch-<YYYY-MM-DD>.json` (mode 600) and set `draft_plan` to that path. From the careerbrew checkout, run `cargo run --locked --quiet -p careerbrew-reports --bin switch-report -- employer < "$draft_plan"`, then `cargo run --locked --quiet -p careerbrew-reports --bin switch-report -- gaps < "$draft_plan"`. Each exits zero with no output when the draft passes. On exit 1, `employer` names the place on stderr and `gaps` prints one gap per line on stdout: fix the draft and run both again. Only then rename the draft to the final name. `gaps` reads this one file: when it has no weeks, run it on the file that has them.
   - **Command center file.** Then save `<data folder>/out/reports/job-switch-<YYYY-MM-DD>.json` (mode 600). careerbrew's web app reads the newest one (a part it lacks, its companies or its weeks, comes from the newest older file that has it, and the page names that file) and shows it in Command center as Companies to apply to, Study plan (this week marked) and Measures; Next 3 actions then shows this week's study task. Shape, version 1: `{"version": 1, "companies": [...], "weeks": [...], "phases": [...], "measures": [...], "open_questions": [...], "resources": [...], "loop_coverage": {...}, "learning_rules": [...], "before_start": "<Day 1 line>"}`. Each company: `company`, `fit` (`pay`, `ai`, `dev`, `world`, `remote`: whole numbers 0 to 2), `canada` (`yes`, `region`, `ask` or `no`), `pay_known`, `role`, `fit_note`, `where_remote`, `canada_url` (an `https://` page a person can read; a `yes` or `region` row without one is a file problem), `canada_label`, `canada_note`, `evidence` (the quote), `post_date`, `ask_by` and `checked` (`YYYY-MM-DD`), `when`, `pay`, `rounds`, `judge`, `ai`, `prep`, `story`, `next`, `stage`, `loop_source`, `loop_source_kind`, and `misses` (a list: `post` when no matching post is open today, `pay` when posted pay is under the floor; keep such companies, careerbrew ranks them below the rest). Each week: `week`, `date` (its Monday, `YYYY-MM-DD`), `stage`, `main`, `side`, `check`, `hours`. Each phase: `weeks` ("4–9"), `dates`, `stage`, `do`, `check`. Each measure: `metric`, `baseline`, `target`, `pivot` (with its number), `command` (a `careerbrew ...` command that careerbrew's own parser accepts, such as `careerbrew jobs metric hours-week`), all filled. Each open question: `question`, `next` (the step that answers it), `by` (`YYYY-MM-DD`). Each resource (from careerbrew-study-plan): `gap`, `resource`, `cost`, `hours`, `link` (`https://`), `checked` (`YYYY-MM-DD`, the Date checked). `loop_coverage`: `system_design`, `behavioral` and `deep_dive`, each a list of the whole week numbers that drill it (`1`, never `"1"`); every part needs at least one week of the plan. Each learning rule (from careerbrew-study-plan, step 5): `rule`, `cite` (author and year), `source` (`https://`). Keep each week's `hours` within the owner's weekly limit. The table cells of `where_remote` and `when` show about 15 words; the company card shows the rest. careerbrew ranks the companies itself, so never write a rank. Then check Command center (Job search → Command center; from Jobs in a desktop panel, else `careerbrew open`): it must show no file problem.
   - Put every ranked company exactly once on the stage board. After saving the current Command center file, finish the local HTML. From the careerbrew checkout, pipe the full `switch.ranked` JSON array to `cargo run --locked --quiet -p careerbrew-reports --bin switch-report -- board`. Insert the HTML from stdout only on exit zero. Keep this output in the local report. On a dashboard built from attached data, group that same list by stage when rendering. Preserve rank order inside each column. Keep Ask and excluded rows in their own lists. Compare the names in each rendered column with its input, including the sixth name and later.
8. **Measure.** The plan's number is `careerbrew jobs week` against the baseline; say each number as a % change.

## Plan quality checklist

Answer yes or no to each item. A judge scores only these items, so the same plan gets the same score.
Items 1 to 13 are checked by a program (step 7). Read items 14 and 15 yourself.

1. Each go / no-go has one `Pass:` rule and one `Fail:` rule, and the phase that holds its week repeats the same `Pass:` rule.
2. Each `fallback:` names a company the plan marks Yes or Region.
3. A "0 screens from N warm-ups" pivot has N of 8 or more, and the plan lists those companies. At a 20% reply rate, no reply from 3 happens about half the time.
4. A week with real interviews keeps 1 to 2 hours for them (`screens (1 h)`) and says which study block shrinks.
5. A top pick's AI design or practical round has a scored practice in a Top pick week. A score names its round (`scores the AI design`), or the week has one mock only.
6. One scored coding mock is in a Top pick week.
7. Week 1 books a practice partner outside work, and each scored check says what happens `below` the score.
8. Each target after the first phase has a measure with its week.
9. No more than 4 weeks in a row go without a behavioral drill.
10. A mock is in a week before the last top-pick application.
11. The Day 1 line names the command that starts the lessons.
12. The drill score baseline has its date, or says `no data yet`.
13. No line sends the owner to their employer.
14. Each application week checks that the post is still open, and each `ask_by` company and unknown round has a dated rule.
15. Weekly hours, with resume, applications and screens, stay within the owner's limit.

Rules:
- After a track change (a new stack or a stretch role), test the job-board title filter on at least 10 real job titles of the new track, and widen it when it drops one that fits.
- When only the direction changes, update the newest job-switch plan file in place and keep its date.
- Read each posting's own text before you count it as a fit. A keyword in a title or label is only a reason to open the posting. Show how many you read and how many you could not.
- When the owner changes a rule (pay floor, work mode, track), test every company the old rule excluded again. Say how many came back.
- One title can have a post per country with its own pay. Take the pay from the exact post the page links. Write "pay not compared" when you could not read that post.
- Never apply or message anyone for the owner. Draft only.
- Every company or pay claim on the page links a source opened in this session.
- A board that could not be read is a stated gap with a re-check date, never a pass (ISA 500, sufficient audit evidence).
- Carry the shortlist's pay and remote quotes and each company's **Sources read** list into the private HTML report. Show each study resource's **Date checked** in the education table and carry failed checks into Open questions.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-switch-strategy/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
