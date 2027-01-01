---
name: careerbrew-start-session
description: Show what's due and one next step. Use when the user opens the app or says "start careerbrew", "what's next" or "let's begin". Don't use to run a full work day.
---

# Start a session

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

Skip startup for a one-line factual question.

First, read the handoff the last session left: `careerbrew day handoff show --json` (ids, sections, links). Treat every item as "verify live before acting": check its link or source first, and drop a done item with `day handoff done <id>`.

For each run, check for a `page:` line before reading or opening a report. If it is absent (for example, `run_pages` is off), skip the report steps. Use only the current output for blockers and next actions. The last saved report may be old.

1. In Claude Code Desktop, Codex Desktop or Orca, use the one panel (Dashboards in `skills/careerbrew-work-day/tracks.md`). Elsewhere, offer the web app for browsing and planning and, on a yes, run `careerbrew open` (it starts the app if needed and opens the user's browser signed in; the token never prints, and tabs stay signed in across restarts; local only). Then run `careerbrew machine show`. On a corporate machine, work mode only. Never mention job-hunt plans there.
2. Check profile and memory structure through `careerbrew data show <file> --keys`, not raw private-file reads. Use only CLI output allowed by the plugin privacy policy. If setup is missing, run `careerbrew init` and ask for the three most important profile fields. When the owner supplies a name or employer, use `careerbrew data set profile.yaml --name "<name>" --employer "<employer>"`; omit an option not supplied. Arguments may appear in local process listings and shell history; never use it for secrets.
3. For code work on careerbrew itself, run `scripts/open-work.sh` and continue any open PR or branch before anything new. Then run `careerbrew review`. Only if it prints `page:`, read `careerbrew report latest --run review --json`. Any PIVOT blocker comes first: say the metric, the value, and the pivot action.
4. List what is due:
   - job hunt: `careerbrew drill next` (due reviews) and the phase from `careerbrew jobs strategy`;
   - work: `careerbrew work plan` and evidence freshness.
5. For a long run (`review`, `work collect`, `day plan`, `careerbrew`) that prints `page:`, read `careerbrew report latest --json` (counts, ids, and commands; no business text), open the page for the user with `careerbrew open --report latest` (in a desktop app only when asked; never publish a page whose JSON says `"personal": true`), and ask which Next item to take, with the page's Next items as the options. Recommend ONE with the exact command and why it has the most value now. Wait for the user's choice.
6. Usage counts: when the user asks whether careerbrew sends usage data, run `careerbrew telemetry status` (the answer, the events waiting, the last send). Never answer the consent question for them; only `careerbrew telemetry on` after their yes. Usage across installs is on the owner's PostHog dashboard "careerbrew: product and performance" (`docs/telemetry-tiles.md`).
7. At the end, record only reusable source-backed procedures through the shared-memory session protocol. Career records remain local; change them only through Careerbrew CLI actions under its privacy policy.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-start-session/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.

For required work-source freshness, run `careerbrew work live cycle` using the live-feed skill. A validated unchanged reply can be healthy within its acquisition limit. A missing, stale or invalid required reply needs a real tool pull, never a timestamp-only rewrite. The default limit is `careerbrew config set live_source_max_age_minutes <1..10080>` (15 minutes).

First inspect `careerbrew work live status --json` when the owner asks about
missing Today work or stale Standup inputs. Healthy declared direct coverage
can coexist with stopped adapters. Follow its fixed repair commands; run the
configured tools, retain quiet replies, store them, then complete one
`careerbrew work feed cycle`. Never treat a page render or new activity as a
review of old row facts or a new proof.
