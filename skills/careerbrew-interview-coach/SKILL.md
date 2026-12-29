---
name: careerbrew-interview-coach
description: Check company interview readiness. Use when asked "prepare me for an interview", "I have an interview at X", "how does X interview", "am I ready for X", "prepare me for X" or "add a STAR story". Don't use for a single drill.
---

# Interview coach

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

Stop on a corporate-role machine. Use `careerbrew-job-hunt` to pick companies. For the chosen company, explain each round’s tips and traps, build a STAR story bank and schedule practice for the weakest step with `careerbrew-interview-drill`.

1. `careerbrew interview "<company>" --show`. Summarize the loop in one line per step. If it says "shared default loop", offer to research the company with the careerbrew-company-research skill first.
2. `careerbrew prep check "<company>" --json`. Then walk the `ask` items with the user one by one. Record answers with `careerbrew prep check "<company>" --yes <ids>`.
3. Work the top 3 gaps in order. For readiness gaps, start `careerbrew drill session` on that topic. For story gaps, interview the user and save each story with `careerbrew prep story "<title>" --competencies a,b --situation ... --action ... --result ...`.
4. The day before the interview, re-run the prep check. Aim for 80% or more.

5. **Level and pay (levels.fyi).** When the user asks which level to aim for at the company, or what it pays, use the `levels` MCP server (levels.fyi's official free one): `search-companies` for the slug, then `get-company-levels` for the level names and `get-salaries-by-company-level` for each level's median yearly pay (USD; levels.fyi answers that tool only after the user signs in with their own free account in the MCP client). Say which level the loop targets and its median before the negotiation. If the server is missing: `claude mcp add --transport http levels https://mcp.levels.fyi/`. Never call `add-salary-submission` or `upload-resume` for the user, and never scrape www.levels.fyi.

Rules: every tip you give comes from the guide (cite its source URL when asked). Never invent a company's interview format.

For a handbook topic, find its entry in `knowledge/research/tech-interview-handbook-coverage.yaml`. Use its evidence path to choose a lesson, card or exercise. For a private entry, give the prompt and let the owner answer in `private/`.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-interview-coach/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
