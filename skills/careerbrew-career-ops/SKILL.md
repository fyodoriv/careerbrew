---
name: careerbrew-career-ops
description: Runs career-ops, the open-source job-search engine careerbrew wraps, for every job-search step it covers - scanning job boards, evaluating and scoring a posting (oferta, triage, ofertas), the applications tracker, liveness checks, tailored CVs and PDFs, cover letters, application drafts, outreach drafts, company deep research, interview prep, follow-ups, reply classification, outcomes, rejection patterns, score calibration, upskill and offer reading. Use when the owner pastes a job URL or description, says "scan for jobs", "evaluate this offer", "is it still open", "tailor my CV", "write a cover letter", "track this application", "prep me for the interview at X", or asks about follow-ups or rejection patterns. Don't use for the job-switch plan, hours, weekly measures or Command center (use careerbrew-switch-strategy and careerbrew-job-hunt), or for drills and flashcards (use careerbrew-interview-drill, careerbrew-teacher).
---

# career-ops through careerbrew

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

careerbrew never rebuilds a job-search feature that career-ops has (docs/VISION.md, docs/career-ops.md). It runs one pinned career-ops release on the careerbrew data root and adds only its extras on top.

## Steps

1. **Check the install.** Run `careerbrew ops status`. If it says `not installed` or `NOT at the pinned commit`, run `careerbrew ops install` (Node 22.13+ on 22.x or Node 23.4+). Code lives outside the repo; data lives in `<data root>/career-ops`.
2. **First run.** If `careerbrew ops run doctor -- --json` reports `onboardingNeeded`, follow career-ops's onboarding mode: `careerbrew ops mode onboarding` (upstream `modes/_onboarding.md`). It runs `node doctor.mjs --json --init-templates` and `node onboard-write.mjs`, which writes `portals.yml` (the scan's job-board list) and `config/profile.yml`. Run both from the career-ops checkout; its `.career-ops-data` marker sends the files to `<data root>/career-ops`; never use doctor's `cp templates/portals.example.yml portals.yml` fix. Use `intake` first for documents the owner already has. Done when doctor reports `"onboardingNeeded": false`. Offer the facts careerbrew already holds (its `profile.yaml`; `careerbrew data show profile.yaml --keys` lists them) as the starting point, and write `cv.md` and `config/profile.yml` only after the owner confirms.
3. **Pick the feature.** Find the owner's request in the routing table of the installed `AGENTS.md` (Skill Modes) or in `config/career-ops.yaml`.
   - A **script** (`via: run`): `careerbrew ops run <name> [-- args]`, for example `careerbrew ops run scan`, `careerbrew ops run liveness -- <url>`, `careerbrew ops run tracker`.
   - A **mode** (`via: mode`): `careerbrew ops mode <name>` prints the prompt file. With a language code such as `de`, it lists prompt paths. Choose the prompt for the task. Read it and follow it with the career-ops checkout as the working folder. The checkout's `.career-ops-data` marker sends every write to the careerbrew data root, so no env var is needed; never write reports or tracker rows anywhere else. Modes are agent workflows: oferta, deep, interview-prep, apply, pdf, cover, contacto, followup, patterns, calibrate, and the rest.
   - `via: skip`: careerbrew never runs it. Say why (the manifest's `why`).
4. **Add careerbrew's extras.** Where a feature has `extra:` in `config/career-ops.yaml`, add that careerbrew step after it: rank scan results in the job-switch plan, put the pipeline next to the plan's measures, turn upskill gaps into cards. During `oferta`, compare the offer's pay with the owner's floor (`compensation.minimum` in career-ops's `config/profile.yml`) yourself, in US$ at a dated FX rate: careerbrew runs no code check on it, so say the result in your report. To compare the offer across cities use `careerbrew-job-market`; for take-home pay or savings it hands over to cashcast. The career-ops tracker is the one place to track an application: careerbrew reads it for its funnel and pipeline, so never add a `careerbrew jobs log` row for an application the tracker holds.
   - **Re-filter the inbox.** After the owner changes a filter in `portals.yml` or `data/blacklist.md`, run `careerbrew ops run reconcile --refilter --dry-run`, show the postings it would drop, and run it without `--dry-run` only after the owner agrees.
   - **Scan every day.** When the owner asks for a recurring scan, run `careerbrew config set jobs_scan_daily true` (the day watcher runs the scan once a day). Do not add a cron line or a LaunchAgent. `careerbrew ops status` shows the last run and its counts.
5. **Apply and track.** When the owner has chosen a report and asks "what now?", walk the order in `docs/career-ops.md` ("Apply and track"): `jobs choose`, then `ops mode pdf` (and `cover`), then `ops mode apply`, stopping before Submit so the owner sends it, then record the send (the apply mode's Applied status in career-ops's tracker, which careerbrew reads; no `jobs log` row), then `ops mode followup`. At a `screen` or `onsite` in the tracker, run `ops mode interview-prep` and hand over to `careerbrew-interview-drill` for drills.
6. **Report.** Name the career-ops script or mode you ran and the files it wrote under the data root (paths only).

## Rules

- **Never submit, send or post.** career-ops stops before Submit; so do you. `star`, `manifesto` and `update` are skipped on purpose.
- **Never move the pin by hand.** A newer release is a careerbrew PR: `careerbrew ops coverage --checkout <clone> --write-lock`, map each new feature, bump `tag` and `commit` in `config/career-ops.yaml`.
- **No careerbrew copy.** If a career-ops feature is missing or broken, report it upstream (`report-upstream` skill) or mark it `skip` with a why. Never write a careerbrew version of it.
- **Plaintext data.** career-ops writes plaintext files under `<data root>/career-ops` (gitignored, never synced). Do not copy them anywhere else.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

After each run, add one line to `skills/careerbrew-career-ops/LESSONS.md`: the script or mode, whether it worked on the pinned release, and any careerbrew extra that was missing (never posting text or company names). If the behavior should change, update this skill and add a case in `evals/cases/034-career-ops.yaml`.
