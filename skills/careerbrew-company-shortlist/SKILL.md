---
name: careerbrew-company-shortlist
description: Proposes real companies that match the owner's job criteria (remote rules, where they may work, pay floor, track, company kinds) and explains each one's interview loop with sources. Every company row shows why it fits, the remote-hiring evidence, a pay estimate with its source, the loop steps, the AI-in-interview rule, and its tier (practice, target, dream). Use when the owner asks "which companies match me", "propose companies", "how does X interview" for a list of companies, or when careerbrew-switch-strategy needs the company list. Don't use to scan live postings (use careerbrew-job-hunt) or to write one company's knowledge file (use careerbrew-company-research).
---

# Company shortlist

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

## Steps

1. **Criteria.** Read `careerbrew data show jobs/criteria.yaml`. If a file is missing (`no such data file`), treat every field as unknown and ask for it in the questions. If the owner's legal work places or pay currency are unclear, ask before research: a company that cannot hire in the owner's country is not a match.
2. **Start from known files.** Reuse `knowledge/companies/*.yaml` (sourced loops). For each other candidate, open the official careers page or handbook first, then a public guide (interviewing.io, Hello Interview, Tech Interview Handbook). Use the `careerbrew-browser-research` skill for pages that need JavaScript.
3. **Keep only companies with proof** that they hire remote engineers in the owner's country (a posting still open, or a policy page current, on the date you check it; an expired posting is not proof). Drop the rest and list them under "Dropped" with the reason.
4. **Pay.** Use the levels.fyi MCP (see `careerbrew-job-hunt`) or a posted range; write "unknown" rather than guess. Mark pay below the owner's floor.
5. **One row per company:** name, kind, fit reason (cite the owner's skills or shipped work), remote evidence URL, pay with source, loop steps in order (screen, coding style, take-home or live, system design, behavioral, staff extras such as a written doc or a project deep dive), AI-use rule, tier. Link a source opened in this session for each fact (one link per cell, not one per row), mark it official or third-party, and add the date you checked the row. Remote-hiring proof and loop steps need two independent sources, at least one official; a fact with one source is marked "single source".
6. **Tier them.** Practice: lower stakes, loop like a target. Target: strong fit, pay at the floor or above. Dream: highest bar; only after a target onsite passes.
7. **Keep the knowledge.** For a company the owner picks as target or dream, run `careerbrew-company-research` so its loop lands in `knowledge/companies/` and the interview coach can use it.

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
