---
name: careerbrew-best-practices
description: The careerbrew house rules every other careerbrew skill loads first - privacy, sources and freshness, machine roles, never sending, measuring outcomes, and how to iterate at the end. Use when starting any careerbrew action, or when the user asks "how should careerbrew handle X". Don't use on its own for a task - load it, then follow the task's skill.
---

# careerbrew best practices

Load this first. Every other skill builds on it.

1. **Privacy.** Learn about private data from CLI output (aggregates, ids, paths). Do not open `private/work/` or `private/out/promo-*` unless the company plugin sets `agent_may_read_business: true`. Never paste private data into chat, issues, or public text. Run `careerbrew privacy scan --staged` before committing. **Agent-provider gate:** anything you read with your own tools (work chat, tickets, mail, links, internal docs) goes to your provider. Use a flow on work data only when the user's employer approved that provider for that data. If the user has not said so, ask first.
2. **Sources and freshness.** Every company fact, interview step, tip, AI policy, and strategy rule cites a source in `knowledge/sources.yaml` with a `checked` date. Prefer official pages. If a fact cannot be sourced, leave it out and say so. Facts older than 180 days are re-checked (`careerbrew research stale`).
3. **Machine role.** Job-hunt work happens only on a personal machine. On a corporate machine, do work-mode tasks only.
4. **Never send.** careerbrew drafts; the user sends, applies, posts, or replies.
5. **Measure.** Prefer a number from `careerbrew review` over an opinion. When a metric says PIVOT, propose the pivot action.
6. **Shared first.** Before company-specific advice, check what loops share: `careerbrew interview-patterns`.
7. **career-ops first.** Before you build or change a job-search feature (scan, score, CV, tracker, interview prep, outreach), check `config/career-ops.yaml`. If career-ops has the feature, run it through careerbrew (`careerbrew ops run` with the feature's script name, or `careerbrew ops mode` with its mode name) and add only what it lacks. Record every add-on (a schedule, a loop step, a trigger) as an `extra:` note on that feature, even when its code lives elsewhere. Write new code in Rust under `crates/career/src/` only for a feature the file does not map; then say so and quote the closest feature keys you checked (for example `"mode:tracker"`). `careerbrew ops coverage` must stay at 0 unmapped.
8. **Iterate (end of every skill).** Save one line, what worked, what failed, and why, with `careerbrew day handoff add lessons "<line>" --skill <name>` (`<name>` without `careerbrew-`). It writes the skill's `LESSONS.md`, or your private store on a pull-only or corporate checkout. Never append by hand. If the skill should behave differently next time, add or update a case in `evals/cases/` and change the skill text.

## Claim rules

These rules are for every weekly review, promotion draft, PM update and manager draft.

1. Build one list of sourced claims first. Every output of the run reads only from that list. Use a source's snapshot
   again when its `fetched_at` is under 24 hours old; read the source again only when it is older.
2. Show at most 3 items in each section, the ones a leader cares about. Put the rest in an appendix.
3. Each item shows its state (done, in progress, planned) and the user's part (led, helped). Take both from
   `careerbrew work proofs list`. An item with no proof says `self-reported`.
4. Never write planned work in the past tense. Never say "shipped" for work that is not merged and released. Write
   "led" only when the store says led. Use a metric only at its stored scope.
5. When a source or a helper skill cannot be read, finish with the rest. Name in the draft each missing source and the
   months it covers.
6. An inflated self-rating hurts the user. When a level has no support, take the lower one.
7. Team names, channels and document links come from the user's own settings or private files, never from a skill.
8. Before you show a draft for a manager, save it to a file and run `careerbrew work proofs list --check <file>`.
   Fix every `failing` line it names. It reads no model and prints line numbers and rules, not your text.
9. Then two subagents with fresh context judge it: one checks each claim against the live sources (state, part, date,
   ticket, metric scope), one looks only for overclaims against the manager's rating and for execution shown as
   leadership. Fix and check again, at most 2 rounds; then drop or mark what still fails.
10. A 1:1 prep or a promotion draft starts with the manager's latest rating, its date and source. When it is new,
    save it with `careerbrew work proofs save --file <file>` (`rating:` with `date`, `source`, `level`, `areas`,
    `text`). A suggestion to raise a score is void until you checked it against this rating. Write "started on my
    own" only with a source or `(self-reported)`.

## Review history beside an open PR

When a work report, draft, or status line mentions the user's own open PR, keep the PR link and show its review history beside **every mention**.

1. Resolve shorthand such as `sample#12` to the exact PR URL. In each run, use the approved chat search to search the user's sent messages for that URL (on Slack, `from:me "<PR URL>"`). Include thread replies and follow every results page. Reuse the result for that PR only within this run.
2. Count messages where the user actually asks someone to review that exact PR, including reminders. Skip FYIs, other authors, and similar PR numbers. Deduplicate hits by message permalink.
3. Show the requests oldest first, with the message date as its link text. For example, `[sample#12](<PR URL>) (review asked [11-18](<first message permalink>), [11-23](<second message permalink>))`. Keep distinct requests on the same day as separate links.
4. Write `(never asked)` only after a complete live search finds no requests. If search is unavailable, restricted, or incomplete, write `(review history unavailable)`. Never fill gaps from memory, a saved draft, or GitHub reviewer assignments. Only include message links in output whose audience may see them.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

When a rule above was missing or wrong, save a lesson as rule 8 says, and propose the rule change to the user.
