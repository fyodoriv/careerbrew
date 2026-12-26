---
name: careerbrew-notion-import
description: Copies the user's Notion career workspace (career pages, jobs board, flashcards, skills, STAR stories, job search plan, past-job 1:1 notes) into careerbrew's private data with the Notion connector, read-only, then runs `careerbrew import notion`. Use when the user says "import my Notion", "merge my Notion career pages", "sync my flashcards from Notion", or after they edit those pages in Notion. Don't use to write anything to Notion, on a corporate-role machine, or for live two-way sync.
---

# Notion import

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

1. Check the role: `careerbrew machine show`. On a corporate machine, stop: the import is personal-only.
   Run only on the owner's own machine. In a cloud or remote session (a container, not the owner's laptop), stop: fetched page text would sit on someone else's disk.
2. Find the roots with the Notion connector's search: the "Career" page and, if the user wants it, the past-job section (1:1 notes). Fetch each root and list its pages and databases. Count each database's rows.
3. Fetch read-only into `<data root>/imports/notion/`, one file per kind, in the row shapes of the table below (an example schema). Large databases go to parallel subagents, each with one output file. Save every 20–50 rows. Set `"truncated": true` when Notion skips blocks. Skip template rows (a page named like "Job template"): they are not jobs.
4. Write `manifest.json`: `{"source": "notion", "fetched_at": <now>, "root": "Career", "counts": {<kind>: <rows>}}`. The counts must equal the live Notion counts.
5. Run `careerbrew import notion`, then `careerbrew import notion --check`. It must print N/N. The import rewrites the notion deck, so run `scripts/card-refresh.sh reapply` next: it puts back the card refresh's saved decisions (the `careerbrew-card-refresh` skill).
6. Report the counts per kind and the truncated pages only. Never quote page content, names, or salaries in chat.
7. Never write to Notion. Never commit `private/`.

Row shapes (step 3):

| File | Each row | Lands in |
|---|---|---|
| pages.json | {id, title, path, section, updated, markdown, truncated?} | Library (`library/notion/`) |
| jobs.json | {id, title "Company: role", stage, want, salary, location, remote, url, reason_no, last_my_contact, last_their_contact, created, markdown} | Jobs board (`jobs/notion-board.json`); applied, rejected, and hired rows also go to the application log; rows with notes also go to Library, section `job` |
| flashcards.json | {id, question, answer, tags, confidence, priority} | the `notion` practice deck (`careerbrew cards`) |
| plan.json | {id, goal, status, markdown} | Library, section `plan` |
| skills.json | {id, name, years, highlight} | `profile.yaml` skills (added, never overwritten) |
| stories.json | {id, title, tags, markdown} | the interview story bank (`prep/stories.yaml`), plus Library, section `story` |
| past_job.json | {id, title, person, employer, updated, markdown} | Library, section `past-job`, plus a work-evidence note; person and employer become leak terms |

Stage names for `jobs.json` (an example board): `Not started` → no application, `Resume stage` → applied, `No: Resume` → applied, `HR stage` → screen, `Quiz stage` → screen, `No: HR` → rejected, `No: Quiz` → rejected, `Onsite stage` → onsite, `No: Onsite` → rejected, `Negotiation stage` → offer, `No: Negotiation` → rejected, `Hired` → offer.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-notion-import/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
