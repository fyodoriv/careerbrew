# career-ops: the job-search engine careerbrew wraps

careerbrew does not build its own job search. It wraps
[career-ops](https://github.com/career-ops-hq/career-ops) (MIT), the open-source
job-search engine for AI coding agents, and adds only what career-ops lacks
(docs/VISION.md, "Wrap the best tool that fits").

## What careerbrew does

- **Installs one pinned release** outside the repo: `careerbrew ops install`.
  - Code: `~/.local/share/careerbrew/career-ops/<tag>-<commit 12>` (or `CAREERBREW_CAREER_OPS_DIR`).
  - Data: `<data root>/career-ops`, through career-ops's own `CAREER_OPS_ROOT`.
  - It refuses a checkout at any other commit, needs Node 22.13 or newer, and
    turns off career-ops's community asks (`data/.community-asks/off`).
- **Runs every feature** of that release:
  - an npm script: `careerbrew ops run <script> [-- args]` (scan, tracker, liveness, pdf, doctor, …);
  - an agent mode: `careerbrew ops mode <name>` prints the prompt file an agent follows (oferta, deep, apply, interview-prep, patterns, calibrate, …).
- **Adds extras on top**, named `extra:` in the manifest: rank results in the
  job-switch plan, put the pipeline next to the plan's measures, turn upskill
  gaps into study cards, and check pay against the owner's floor.

## The contract (like a lockfile)

| File | What it holds |
|---|---|
| `config/career-ops.yaml` | The pinned release (`tag`, `commit`) and, for every upstream feature, `via: run`, `via: mode`, or `via: skip` with a `why`; `extra:` where careerbrew adds a step |
| `config/career-ops-features.txt` | The feature list of the pinned release, one per line |

A feature is an npm script (`script:scan`), a routable mode (`mode:oferta`,
`mode:interview/practice`, `mode:eu-swe`) or a language mode set (`lang:de`).

`careerbrew ops coverage` compares the two files. It exits 1 on an unmapped,
stale or invalid feature. `tests/unit/test_career_ops.py` runs it in the gate.

Skipped on purpose (each with its `why`): `star`, `manifesto` (they post for
you), `update`, `rollback`, `mode:update` (careerbrew moves the pin in a PR),
and upstream's own lint and test scripts.

## Start a search (runbook)

Run these once, on the personal machine, before the first scan.

1. Install the pinned engine and check it:
   `uv run careerbrew ops install`, then `uv run careerbrew ops run doctor`.
2. Install `pdftotext` so intake can read PDFs: `brew install poppler`.
3. Export your LinkedIn profile with **More → Save to PDF**. Put the file in
   `<data root>/career-ops/documents/linkedin/`. A master CV, if you have one,
   goes in `documents/cv/`.
4. Ask your agent to follow the `intake` mode:
   `uv run careerbrew ops mode intake` prints its prompt. It reads the
   documents locally and proposes edits to `config/profile.yml`, `cv.md` and
   `modes/_profile.md`. It writes nothing until you approve each item.
5. Set the search target in `config/profile.yml`. For fully remote roles at
   companies that hire from anywhere:
   - `location.country`: the country you live in;
   - `location.authorized_in`: the countries where you may work without a visa;
   - `location.needs_sponsorship`: `true` only if you need a visa outside them;
   - `compensation.location_flexibility`: `"Remote only, any time zone overlap"`;
   - `compensation.minimum`: your walk-away number (careerbrew's pay check reads it too).
6. Run a first scan with `uv run careerbrew ops run scan`, then score the
   results with the `oferta` mode. careerbrew ranks them in the job-switch plan.
7. Start the search clock. Job-search prep starts in January 2027 (owner
   answer). Set week 1 and the baseline:
   `uv run careerbrew jobs search-start --date 2027-01-04 --baseline-hours <h> --baseline-weeks <w>`.
   The baseline is your last search: the hours and calendar weeks it took to
   an offer. Without the two flags, careerbrew uses 234 h and 39 weeks. These
   defaults are an estimate of the owner's last search until the owner
   confirms them.
8. Write the dated week plan: `uv run careerbrew jobs plan --start 2027-01-04`.

career-ops never submits an application. You send each one yourself.

The owner's "about 30 min a day" answer is time for overseeing the agent
fleet. It is not job-search time. Job-search hours per week are still an open
question.

### Open questions for you

Answer these once. Each one changes the plan or the scan.

- **Baseline**: the real hours and calendar weeks of your last search, to an
  offer (`--baseline-hours`, `--baseline-weeks`).
- **Target**: the roles and the level you aim for.
- **Pace**: job-search hours per week (`jobs search-start --hours-per-week`).
- **Salary floor**: your walk-away number (`compensation.minimum`).
- **Week 1**: the first day of week 1 (`--date`; the plan above assumes 2027-01-04).

## Re-check whether a posting is still open

The company shortlist and the job-switch plan re-check each posting with
career-ops's liveness check, not with a careerbrew board reader:

```sh
uv run careerbrew ops run liveness --no-fallback --no-record --file <data root>/career-ops/liveness-urls.txt
```

- Put one URL per line in `liveness-urls.txt` in the career-ops data folder
  (`<data root>/career-ops/`; `careerbrew ops status` prints it as `data:`).
  Never put it in the repo or your current folder: the list shows where you
  apply, and the file is plaintext. Delete it when the check finishes.
- A relative `--file` path is read from your current folder.
- When the check finishes, exit 1 means at least one posting is expired or uncertain.
  Use the per-URL verdicts. If the command prints an error before producing verdicts,
  fix the reported error and run it again.
- It reads the public API of each board kind, with no browser: Greenhouse,
  Ashby, Lever, Workday (`wday/cxs`), SmartRecruiters, Workable and more
  (`liveness-api.mjs` upstream). Each URL gets `active`, `expired` or `uncertain`.
- `--no-record` writes nothing to career-ops's scan history. Without
  `--no-fallback`, an `uncertain` URL is opened in a browser.
- A board it cannot read stays "posting open: unknown", never open or closed.
  The skills name it as a gap with its board kind, the reason, a re-check date
  and the step that closes it (`careerbrew-company-shortlist`, step 3).
- A Lever posting that the API no longer lists stays `uncertain` on purpose:
  Lever hides confidential postings from its public API, so the browser check
  decides it.

## What the web views read

- Job hunt (its suggestions and Choose buttons) and the Command center
  (Target companies) read the season strategy as the reports stand now.
  When a report or the liveness record is newer than the saved
  `jobs/strategy.json`, the view computes the strategy again in memory and
  writes nothing. So a report scored today is choosable today, with no
  `careerbrew jobs strategy` run. That run, or a choice, still saves the plan.
- Latest openings shows each report's number, the one `careerbrew jobs choose`
  takes.
- careerbrew reads career-ops's own liveness record,
  `data/liveness-checks.tsv` (`url`, `checked_at`, `result`). A posting whose
  newest verdict is `expired` is marked "posting closed", goes last in Latest
  openings, and is never suggested. A posting you chose stays in its tier,
  marked. Only a liveness run without `--no-record` writes that record.
- URLs match after the generic part of career-ops's URL key (https, lowercase
  host, no fragment, no tracking parameters, sorted query, no trailing slash).
  A URL only a per-board rewrite would match stays unmarked, so a posting never
  loses its rank by mistake.

## Keep it integrated

- `.github/workflows/career-ops-drift.yml` runs every Monday. It reads the
  newest career-ops release, runs `careerbrew ops coverage --checkout <clone>`,
  and files one `tasks.md` issue when the release adds or drops a feature.
- Moving the pin is a normal PR:
  1. `git clone --depth 1 --branch <tag> https://github.com/career-ops-hq/career-ops.git <dir>`
  2. `uv run careerbrew ops coverage --checkout <dir> --write-lock`
  3. Map each new feature in `config/career-ops.yaml` (run, mode, or skip with a why).
  4. Set `tag` and `commit` to the new release.
- The pin may be a commit ahead of its tag, when an upstream fix lands before
  the next release (2026-12-09: `cd3a80d7`, PR #6557, the US-only location fix
  on top of `career-ops-v1.41.0`). `careerbrew ops install` fetches the exact
  commit, so clone with `git fetch --depth 1 origin <commit>` in that case.
- Never write a careerbrew copy of a career-ops feature. Report a gap upstream
  (`report-upstream` skill) or mark it `skip` with a why.

## Privacy

career-ops writes plaintext files (CV, profile, reports, tracker) under
`<data root>/career-ops`. careerbrew does not encrypt them and never syncs or
backs them up to another place. They are gitignored like the rest of `private/`
(docs/privacy.md, "Where data lives"). The posting re-check list
(`liveness-urls.txt`) lives there too, only for the length of one check.
career-ops itself calls job boards and
company sites when you run scan or liveness; it never submits an application.

## Proof

- Story: US-126 in `docs/user-stories.md`; e2e `tests/e2e/us-126-career-ops.sh`.
- Skill: `skills/careerbrew-career-ops`; eval `evals/cases/034-career-ops.yaml`.
