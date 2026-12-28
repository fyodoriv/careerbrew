---
name: careerbrew-study-plan
description: Builds the owner's education plan for a job switch. It maps the target track's interview loops to skill gaps (from profile.yaml and the shortlist loops in `careerbrew interview <company>`), then picks specific resources (books, courses, the Tech Interview Handbook, careerbrew cards and drills) and orders them into weekly blocks that fit the owner's hours. Use when the owner asks "what should I study", "propose education", "how do I prepare for staff system design", or when careerbrew-switch-strategy needs study blocks. Don't use for one drill question (use careerbrew-interview-drill) or for daily teaching (use careerbrew-teacher).
---

# Study plan

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

## Steps

1. **Find the gaps.** Read `careerbrew data show profile.yaml` (skills rated 1–5) and read the loop steps of each shortlisted company with `careerbrew interview <company>` (for example staff system design, a written design doc, a frontend system design round, behavioral with leadership stories). Run `careerbrew jobs interview-gaps` only to find pipeline companies that still lack a sourced interview loop, and research those companies first (careerbrew-company-research) so their loop steps are sourced.
2. **Rank gaps** by (loop weight × gap size). A round every target company has comes first.
3. **Pick resources**, one or two per gap, each with a link and a time cost. Prefer free and owner-owned material: careerbrew cards (`careerbrew cards next` for the queue, `careerbrew cards stats` for weak topics, or `careerbrew cards review` in your own terminal / the Practice view), drills (`careerbrew-interview-drill`), the Tech Interview Handbook, `knowledge/`. Name a paid book or course only with its price.
   - Open each resource in this session and add its **Date checked** (YYYY-MM-DD) next to the link. If you cannot open it, put the link, attempt date and reason under Open questions and leave it out of the scheduled resources.
4. **Add proof projects**: one shipped artifact per main gap (for example a public design doc of one of the owner's own systems), so staff evidence comes from real work, not only study.
5. **Learning rules, with sources.** Spread each topic over weeks (spacing: Cepeda et al. 2006); test with graded drills, not rereading (practice testing: Dunlosky et al. 2013); mix round types in one week (interleaving: Kornell and Bjork 2008); drill the weakest round with feedback (deliberate practice: Ericsson et al. 1993); start each new round type from a worked example, then fade it (faded worked examples: Renkl and Atkinson 2003). Cover every staff loop part: system design, behavioral scope and influence, and a technical deep dive of one of the owner's own systems. Hand both to careerbrew-switch-strategy: the weeks that drill each part (its `loop_coverage`), and each rule with its citation and an `https://` source (its `learning_rules`); Command center names a part with no week, and a rule with no source, as a plan problem.
6. **Schedule** into weekly blocks inside the owner's hours, gaps first, then mock loops before each application wave. For every study week, put the priority round in the main block and a different interview round type in the side block. Use the same name for a round throughout the plan. Write each block as `Round type: task`. For example, pair “System design: design a work queue” with “Behavioral: rehearse a conflict story”. Two exercises for the same round count as one type. Split the existing hours between the blocks. Give each a done check and pass both labeled blocks to the strategy writer.
7. **Measure.** Log time not timed by careerbrew with `careerbrew jobs hours <h> --kind prep`. Report the week with `careerbrew jobs week`. Run `careerbrew jobs metric --help` to get the supported metric names. Each measure names its baseline, target, numeric pivot line and a supported command. Use `careerbrew jobs metric hours-week` for recorded hours, `careerbrew jobs metric drill-score` for graded careerbrew drills, and `careerbrew jobs metric card-retention` for card recall. If a metric says `no data yet` (JSON `null`), write exactly `no data yet` as the baseline. After the first sample, replace it with the number and date before checking the pivot. Keep results careerbrew does not measure, such as an external mock score or a finished design doc, in the week's done checks. Say whether the resource hours fit inside the weekly hours. When the plan starts later than today, give one action before week 1 (for example, block the hours in the calendar).

Rules:
- Never claim a skill is ready without a graded drill or mock.
- Keep the plan inside the owner's stated hours; cut, do not stretch. When the owner gives a weekly budget, save it with `careerbrew jobs search-start --hours-per-week <h>` so Command center can check it. If the search clock has not started, wait for the owner to confirm week 1 before running that command.

<!-- careerbrew:dual-host-shared-memory -->
## AI engineering track

When the target role builds on language models, plan from `docs/ai-engineering.md`: its area order, drills, cards and cited reading course.

## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-study-plan/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
