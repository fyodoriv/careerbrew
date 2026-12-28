# Career coach session

A coach session ranks the single best next career action and keeps it on one page.
Open it as `careerbrew work session open career-coach --id <id>`.
Add the project once with `careerbrew work project add career-coach`.

## Where the career status record lives

The record is private data in the person's data folder.
Never write any part of it into a repo, a test, or this file.
Read it from these stores, and write each change back to its store, not to a memory file.

| Part | Read | Write |
|---|---|---|
| Level and target | the settings `ladder` and `target_level`; `careerbrew work project show career-coach` | `careerbrew work project update career-coach other "level: <level>"` |
| Latest feedback from the manager | `careerbrew work project show career-coach` | `careerbrew work project update career-coach other "feedback <date>: <one line>"` |
| Gap for each rubric item | `careerbrew work gaps`, `careerbrew work promo` | follows from the evidence |
| Evidence for each rubric item, with links | `careerbrew work proofs list` | `careerbrew work note "<title> <url>" --tags <competency-id>`, `careerbrew work proofs save --file <file>` |
| Open promises | `careerbrew work promise list --json` | `careerbrew work promise add` |
| Top action | the file in the setting `coach_source_file` | the same file |

Do not store feedback with `work note`: it would count as promotion evidence.

Thanks from a partner in a chat thread is evidence.
Check the message in its thread, then record it with `work note "<fact> <url>" --tags collaboration`, so the reports use it.

## Keep the page current

Publish the page from live data in the first turn.
Publish it again after every pass that changes evidence or the top action.
After each publish, run `careerbrew config set coach_published_at "$(date -u +%Y-%m-%dT%H:%M:%SZ) <coach_page_id>"`.
The time belongs to that page: a new `coach_page_id` makes it invalid.
The person sets `coach_page_id` and `coach_source_file` once; with neither set, nothing is checked.
With only one of them set, every coach handoff and end fails: set the other one, or clear both.
`work session handoff` and `work session end` exit 1 and print the reason while the page is older than the last change.
A change in the same second as the publish counts as later.
A handoff saved over a stale page keeps its text, but the session is not done.
Publish, record the time, and write the handoff again.
Then end the session.
`work session end --all` ends every other session and names the coach session that stays open.

## Judge pack

Before the coach proposes an action or shows a draft, give it to five judges.
Each judge is a fresh-context subagent.
Give each one the draft and the raw sources.
Never give a judge the coach's reasoning, or another judge's verdict.
Each returns `pass` or `fail` with a reason.

| Judge | Fails when |
|---|---|
| Fact-checker | a claim has no source |
| Manager lens | the action would not move the rating, given the latest feedback |
| Promo skeptic | the draft says led where the sources show executed, or overstates the role or the scope |
| Timing realist | it ignores a deadline, a wait on another person, or the person's attention budget |
| Fresh reader | it cannot be understood in 10 seconds |

At most two rounds; keep each finding that is left as a task.

## Misses

A miss is a problem that the person found and no judge did.
Record each one with `careerbrew work project update career-coach other "judge miss: <judge>: <what to check>"`, and give those lines to that judge next time.
A miss that helps every user becomes a row or a rule in this file, with no names and no career data.

| Date | Change to the pack |
|---|---|
| 2026-12-28 | first five judges (#174) |
