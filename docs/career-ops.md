# career-ops: the job-search engine careerbrew wraps

careerbrew does not build its own job search. It wraps
[career-ops](https://github.com/career-ops-hq/career-ops) (MIT), the open-source
job-search engine for AI coding agents, and adds only what career-ops lacks
(docs/VISION.md, "Wrap the best tool that fits").

## What careerbrew does

- **Installs one pinned release** outside the repo: `careerbrew ops install`.
  - Code: `${XDG_DATA_HOME:-~/.local/share}/careerbrew/career-ops/<tag>-<commit12>`, where `commit12` is the first 12 characters of the pinned commit. Set `CAREERBREW_CAREER_OPS_DIR` to override this path.
  - Data: `<data root>/career-ops`. Install writes career-ops's own marker file,
    `<code>/.career-ops-data`, with that path. career-ops reads it whenever no
    `CAREER_OPS_ROOT` is set, so every mode and script an agent runs writes
    there, even in a fresh shell. `careerbrew ops mode` rewrites a missing or
    stale marker, and `careerbrew ops run` also sets `CAREER_OPS_ROOT`.
  - It refuses a checkout at any other commit, needs Node 22.13+ on 22.x or Node 23.4+, and
    turns off career-ops's community asks (`data/.community-asks/off`).
- `careerbrew ops status` and `careerbrew ops status --json` exit 0 when the
  pinned checkout is installed and Node is at least 22.13. They exit 1 when
  any of these readiness checks fail.
- **Runs every feature** of that release:
  - an npm script: `careerbrew ops run <script> [-- args]` (scan, tracker, liveness, pdf, doctor, …);
    from the web Actions view (`ops.run`), the script's output shows in the run's output once it ends;
    leave `args` blank to run `scan` with no arguments. For a dry run, enter
    `--dry-run` in `args`. Use **Add args** to enter more arguments.
    A web run stops the script after 15 minutes, and refuses
    `serve:dashboard`, `ui` and `capture:server`, which serve a page until you
    stop them: run those in a terminal.
  - an agent mode: `careerbrew ops mode <name>` prints the prompt file an agent follows (oferta, deep, apply, interview-prep, patterns, calibrate, …).
- **Adds extras on top**, named `extra:` in the manifest: rank results in the
  job-switch plan, put the pipeline next to the plan's measures, turn upskill
  gaps into study cards, and check pay against the owner's floor.

## One application tracker

career-ops's tracker (`<data root>/career-ops/data/applications.md`) is the
one place to track an application (issue 715). Update it through career-ops:
the `apply` mode's post-apply step, or the `tracker` mode. careerbrew never
writes it. It reads it, with the status ledger next to it (`status-log.tsv`),
for three things:

- the funnel of `jobs week` and `jobs metric` (and its pivot lines);
- the Command center pipeline and its follow-ups;
- the companies whose loop is spent this season (the strategy and the openings).

`careerbrew jobs log` rows still count. Use them only for a company with no
career-ops report, such as a referral or a recruiter call.

| career-ops status | careerbrew stage |
|---|---|
| Applied | applied |
| Responded, Assessment | screen (a reply counts as a screen) |
| Interview | onsite |
| Offer, Hired | offer |
| Rejected | rejected |
| Discarded | withdrawn; left out when the ledger shows it was never applied |
| Evaluated, Speculative, SKIP | not an application |

Each stage a row reached is dated from the ledger; with no ledger line, the
row's own date. The linked filename identifies the employer first.
Without a matching file, a number in the report cell identifies the employer
if exactly one report matches, even when the tracker uses an alias.
Otherwise the tracker’s company name applies. If the company is unknown,
the native view lists all matching filenames for a tie or shows the row
label (such as `? #7`) for a missing or unmatched number.
Other rows join by company name, with
case, spaces and a trailing legal form ignored ("Acme" is "Acme Inc.").
Code: `career_ops.applications`, `strategy.application_rows`,
`strategy.company_key`. Tests: `crates/cbcli/tests/step_map_d_jobs.rs`, `crates/cbcli/tests/port_jobs_center.rs`, `crates/career/src/career_ops.rs`. While a
tracker exists, the native `jobs week --json` and `jobs metric` hand off to
Python (rust-28f).

Practice advice counts each employer once and lists every chosen role.
A pending screen starts the cooldown. Review and strategy wait for an onsite,
offer, rejection or withdrawal before counting the interview in the pass rate.
With no completed interviews the rate is null and review gives no stop advice.

A company uses its interview loop for the season only when it reached a
screen or a later stage (issue 835). The rule is the same for the tracker and
for `jobs log`:

- **Rejected or Discarded before any interview** (a resume rejection, an
  automatic rejection, a stale application): the application is closed. The
  company stays in your tiers and in the suggestions, and the pass rates count
  no loop for it.
- **Rejected or Discarded after Responded, Assessment, Interview or Offer**:
  the loop is spent. The company is hidden for 365 days from that last row,
  and the pass rates count one loop.

careerbrew reads the earlier stage from the status ledger, so set each stage
through career-ops when it happens. A hand-edited row that goes straight to
Rejected shows no interview, so it counts as closed, not as a loop. For pass rates, an application for
another role at the same employer leaves a pending screen open. A later
rejection or withdrawal still counts as an interview result. The Notion
import already sends a resume rejection to `applied`,
so its `rejected` rows always count as a loop. Code: `strategy.used_companies`,
`strategy.pass_rates`, `strategy.INTERVIEW_STAGES`. Tests:
`crates/cbcli/tests/step_map_d_jobs.rs`, `crates/cbcli/tests/port_jobs_center.rs`.

The pass rates read each company's rows in date order, not file order, and
take its tier from the newest row that sets one. A Notion import row (tier
`history`) never replaces a tier you chose, so a re-import that writes older
rows after yours keeps your practice loops (issue 838). The native
`metrics weekly` follows the same rule. Code: `strategy._sets_tier`,
`strategy.pass_rates`, `practice_pass_rate` in
`crates/cbcli/src/steps/rust28e3.rs`. Tests: `crates/cbcli/tests/strategy_contracts.rs`,
`crates/cbcli/tests/step_rust28e3.rs`.

The native `metrics weekly` also joins rows by `company_key`, so `Acme` and
`acme` are one loop on both sides (issue 875). It refuses a non-ASCII company
name, and Python serves that run. Code: `practice_pass_rate` in
`crates/cbcli/src/steps/rust28e3.rs` with `company_key` from
`crates/cbcli/src/steps/rust28f.rs`. Test: `crates/cbcli/tests/step_rust28e3.rs`.

## Evaluation reports

careerbrew reads the company and the role from each report's first heading,
such as `# Evaluation: {Company} — {Role}`. Some language templates write
` -- ` (fr, nl, it, id, ja, ko, pl, da, nb, hi). An em dash, an en dash,
` -- ` and a plain ` - ` all split the heading, tried in that order, so a
hyphen inside a role stays in the role. A report with no company is left
out of `jobs strategy` and `jobs choose`. Code: `career_ops.parse_report`.
Tests: `crates/cbcli/tests/strategy_contracts.rs` (every heading in the pin).

A score is read as career-ops wrote it, in any of its languages: `4.2/5` and
`4,2/5` (the nl, de and fr spelling) are both 4.2. A report or tracker score
with no `N/5` reads as no score. The strategy's Want is the score times 20
(issue 832). The score must start the value and lie from 0 to 5: `6/5`,
`-1/5`, `4.2/50` and `pending, compare with 3/5` read as no score, so the job
is not ranked (issue 834). Full-width digits read as ASCII, as in career-ops.
The native report and tracker readers in `crates/career/src/career_ops.rs` share the score parser.
The strategy scales the result only when it ranks reports.
`crates/cbcli/tests/career_ops_contracts.rs` checks both readers, the pinned re-filter command and encrypted backups.
The CLI keeps the flags after the script name in order. Python still launches the installed script.

## First install and language prompts

Install Git and Node (which includes npm) before running `careerbrew ops install`.
Allow a few minutes to download career-ops, its npm packages and Chromium.
In the web Actions view, open the `ops.install` result to see Git and npm
output. If a step fails, look just above its exit code for the cause.

To find a prompt in a supported language, run `careerbrew ops mode <code>`.
For example, `careerbrew ops mode de` lists German prompt paths, including
interview prompts, one per line.

## The contract (like a lockfile)

| File | What it holds |
|---|---|
| `config/career-ops.yaml` | The pinned release (`tag`, `commit`) and, for every upstream feature, `via: run`, `via: mode`, or `via: skip` with a `why`; `extra:` where careerbrew adds a step |
| `config/career-ops-features.txt` | The feature list of the pinned release, one per line |

A feature is an npm script (`script:scan`), a routable mode (`mode:oferta`,
`mode:interview/practice`, `mode:eu-swe`) or a language mode set (`lang:de`).
Upstream's `modes/_*.md` files are shared context, not modes, with one
exception: `_onboarding.md` is the first-run mode and is routed as
`mode:onboarding` (`PRIVATE_MODES` in `src/careerbrew/jobs/career_ops.py`).

`careerbrew ops coverage` compares the two files. It exits 1 on an unmapped,
stale or invalid feature. `crates/cbcli/tests/ops_rows.rs` runs it in the gate.

Skipped on purpose (each with its `why`): `star`, `manifesto` (they post for
you), `update`, `rollback`, `mode:update` (careerbrew moves the pin in a PR),
and upstream's own lint and test scripts.

## Start a search (runbook)

Run `scripts/doctor.sh` before the first scan. It checks the Node version.
On a personal machine it also reports whether PDF intake has `pdftotext`
and whether the installed career-ops checkout matches the pin. These two
checks are advisory. Follow the fix on each line, then run doctor again.

Run these steps on the personal machine:

1. Install the pinned engine and check it:
   `careerbrew ops install`, then `careerbrew ops run doctor`.
2. Install `pdftotext` so intake can read PDFs: `brew install poppler`.
3. Export your LinkedIn profile with **More → Save to PDF**. Put the file in
   `<data root>/career-ops/documents/linkedin/`. A master CV, if you have one,
   goes in `documents/cv/`.
4. Ask your agent to follow the `intake` mode:
   `careerbrew ops mode intake` prints its prompt. It reads the
   documents locally and proposes edits to `config/profile.yml`, `cv.md` and
   `modes/_profile.md`. It writes nothing until you approve each item.
5. Ask your agent to follow the `onboarding` mode:
   `careerbrew ops mode onboarding` prints its prompt (upstream
   `modes/_onboarding.md`). It runs `node doctor.mjs --json --init-templates`,
   asks for your target titles and countries, and runs `node onboard-write.mjs`,
   which writes `portals.yml` (the job-board list the scan reads) and
   `config/profile.yml`. The checkout's `.career-ops-data` marker sends both
   files to `<data root>/career-ops`. Do not run doctor's
   `cp templates/portals.example.yml portals.yml` fix: from the code folder it
   copies the file outside the data root. Done means
   `careerbrew ops run doctor -- --json` reports `"onboardingNeeded": false`
   (issue #713).
6. Set the search target in `config/profile.yml`. For fully remote roles at
   companies that hire from anywhere:
   - `location.country`: the country you live in;
   - `location.authorized_in`: the countries where you may work without a visa;
   - `location.needs_sponsorship`: `true` only if you need a visa outside them;
   - `compensation.location_flexibility`: `"Remote only, any time zone overlap"`;
   - `compensation.minimum`: your walk-away number. The agent compares each
     offer with it during the `oferta` mode; careerbrew runs no code check on it.
7. Run a first scan with `careerbrew ops run scan`, then score the
   whole inbox with the `pipeline` mode (`careerbrew ops mode pipeline`);
   use the `oferta` mode for one posting at a time. A scan writes no report:
   it adds each new posting to the inbox `data/pipeline.md` and every posting
   it saw to `data/scan-history.tsv`. careerbrew ranks the reports in the
   job-switch plan. The Command center dates the last scan from those two
   files, and while the inbox holds postings its next action is "Evaluate N new
   postings", not another scan (the scan skips postings it has already seen).
   A scan that says `portals.yml not found` means step 5 did not finish.
   If you type `careerbrew jobs search`, the CLI shows the scan command and
   the tracking command from step 8. It exits with code 2 without running either.
8. Start the search clock on the first day of prep or later. For a search
   that began on 2027-01-04, set week 1 and the baseline:
   `careerbrew jobs search-start --date 2027-01-04 --baseline-hours <h> --baseline-weeks <w>`.
   The baseline is your last search: the hours and calendar weeks it took to
   an offer. Without the two flags, careerbrew uses 234 h and 39 weeks. These
   defaults are an estimate of the owner's last search until the owner
   confirms them. Add `--baseline-funnel 40,10,4,1` to the same command to
   enter aggregate counts from the last search (applied, screened, onsite,
   offer). Replace the example with your counts. Each stage can equal or
   fall below the previous one. You can add these counts later by running
   `jobs search-start --baseline-funnel 40,10,4,1` without a date. It keeps
   your start day. Without this entry, careerbrew uses
   application stages recorded before week 1.

   Set your available study and search time with `jobs search-start
   --hours-per-week 5`, or choose **Search start** in Actions. A pace
   change keeps your start day. The default is 6 hours a week. Command
   center flags study weeks above your pace. The cap for search tracking
   and `jobs plan` is 8 hours or your pace, whichever is higher.
9. Run `careerbrew jobs plan`. A saved switch strategy supplies the
   dates and hours. Without a strategy or a `jobs/preferences-2027.yaml`
   file, the 13-week starter plan uses the start from step 8.

   Even `{}` or income settings alone in that file disable the starter plan.
   Keep the file. If you have no strategy page yet, ask your agent to
   use `careerbrew-switch-strategy` to create a strategy and save dated
   weeks with hours. Then rerun `careerbrew jobs plan`.

Run `careerbrew jobs week` to compare all nine weekly measures. The JSON
field `comparisons` gives the baseline, target, pivot and line id for each.
The first three cost measures use the saved plan or the hours and weeks
factors. Weekly hours use the prior search's hours per week, your planned
pace and the weekly cap. The percentage comparison starts on day seven.
Two consecutive completed weeks over the cap trigger the pace warning.

Before the first offer, `jobs metric hours-per-offer --json` and `jobs week`
show hours so far and the whole-search limits used by the warnings.
For a 300-hour baseline, the usual pivot is 150 hours even if the previous
search produced two offers. The hours so far are a lower bound and
`change_pct` is null.

After the first offer, divide current hours by current offers.
When the saved baseline funnel has offers, divide the prior search hours,
target and pivot by that saved count. For example, 300 hours for two
offers and 150 hours for one offer both cost 150 hours per offer (0% change).
Without a saved offer count above zero, the three limits stay unchanged.
Read `comparison` in the metric or `comparisons.hours-per-offer` in the week.
The saved plan, the JSON `baseline` block, `hours-total` and the no-offer
warnings still use whole-search hours.

Starting in week six, the report checks the following ratios. These are
review thresholds for this plan. Funnel baselines come from the previous
search. Practice baselines use the 14 days (drills) or 30 days (cards)
before the start. A missing baseline displays as unknown. A ratio needs
at least one current observation to cross its line.

| Measure | Target | Pivot below |
|---|---:|---:|
| Applied to screen (at least 10 applications) | 25% | 20% |
| Screen to onsite | 50% | 25% |
| Onsite to offer | 50% | 25% |
| Mean drill score | 70% | 30% |
| Card retention | 80% | 60% |

career-ops never submits an application. You send each one yourself: the
next section shows how.

The owner's "about 30 min a day" answer is time for overseeing the agent
fleet. It is not job-search time. Job-search hours per week are still an open
question.

### Open questions for you

Answer these once. Each one changes the plan or the scan.

- **Baseline**: the real hours and calendar weeks of your last search, to an
  offer (`--baseline-hours`, `--baseline-weeks`).
- **Target**: the roles and the level you aim for.
- **Pace**: the most job-search hours you can give a week (`jobs search-start --hours-per-week`). With a saved switch plan, each week's target is that week's planned hours, never above this limit.
- **Salary floor**: your walk-away number (`compensation.minimum`).
- **Week 1**: the first day of week 1 (`--date`; the plan above assumes 2027-01-04).

## Daily scan (opt-in)

career-ops leaves scheduling to the operating system (its
`docs/AUTOMATION.md`). careerbrew's day watcher already runs through the
work day, so it can run the scan for you. This is careerbrew's `extra:` on
`script:scan`.

- Turn it on: `careerbrew config set jobs_scan_daily true`
  (or Settings on the web app's Setup view). It is off by default.
- What it does: on the watcher's first cycle of each local day, it runs
  `scan --json` once on your data root. The scan is zero-token and
  idempotent: career-ops skips postings it has seen.
- What it keeps: the receipt's counts only (boards scanned, found,
  filtered, duplicates, added, errors, failed boards), the exit code and
  the time, in `<data root>/jobs/daily-scan.json` (encrypted, last 14
  runs). Never a URL, a title or a company.
- When new postings passed your filters, a pop-up says how many (macOS).
- Check it: the web app's Command center shows the last run in Latest openings
  (a warning when it failed or has not run for 3 days), and
  `careerbrew ops status` prints the last run, how many
  new postings passed the filters, the ok and failed days of the last 7,
  and the median days from a posting's `posted_at` to its `first_seen`
  in career-ops's `data/scan-history.tsv`.
- A run is `ok` when the scan returned its receipt and read at least one
  board. career-ops's `--json` exits 2 when any one board fails, so the
  exit code alone is not the verdict.
- It waits for the scan up to 20 minutes, and never runs on a corporate
  machine.

Measure (issue #644): 7 days in a row with an `ok` run, and a median lag
of 1 day or less. Pivot: if 2 of 7 runs fail, run the scan at `/work`
start instead.

### Re-filter the inbox after a filter change

A posting saved to the inbox `data/pipeline.md` stays pending when you
later change `title_filter` or `location_filter` in `portals.yml`, or add a
company to `data/blacklist.md`. career-ops's `reconcile --refilter` (since
the pin `1c5d53d7`, upstream PR 9104, issue 649) replays the current
filters over every pending posting:

1. `careerbrew ops run reconcile --refilter --dry-run` lists the
   postings it would drop and writes nothing.
2. `careerbrew ops run reconcile --refilter` drops them and logs each
   one to `data/discard.log`. A second run with the same rules changes
   nothing.

careerbrew never writes career-ops files itself; this runs career-ops's own
script.

## Apply and track (runbook)

Use these steps for each scored report you want to apply to. Each step names
the command or mode to run. An agent follows each mode's prompt with the
career-ops checkout as its working folder (`careerbrew-career-ops` skill).

1. **Choose.** `careerbrew jobs choose <report number> <tier>` (tier:
   `practice`, `target` or `dream`), then `careerbrew jobs strategy`.
   careerbrew never chooses for you. `jobs choose` refuses a report with no
   score, a company that used its loop this season, and a number two reports
   share (it names both files), since none of them would show in a tier
   (issues 836, 837).
2. **Tailor.** `careerbrew ops mode pdf` tailors the CV to the report
   and writes the PDF. `careerbrew ops mode cover` drafts a cover letter
   when the form asks for one.
3. **Fill the form.** `careerbrew ops mode apply` opens the posting in a
   browser that career-ops starts, checks the posting is still open, and drafts
   each answer from the tailored CV and the report. It stops before Submit.
   **You press Submit yourself.**
4. **Record the send.** Tell the agent you submitted. The apply mode then sets
   the report to Applied in career-ops's tracker (`node set-status.mjs`) and
   seeds its follow-up dates. That is the only record: careerbrew's funnel,
   pivot lines and Command center read career-ops's tracker ("One application
   tracker" above), so add no `jobs log` row for it.
5. **Follow up.** `careerbrew ops mode followup` lists overdue
   follow-ups and drafts each message. You send it. Command center also shows
   "Follow up with <company>" after 7 days with no change.
6. **Prep at each interview stage.** When a company books a screen or an
   onsite, set it in career-ops's tracker (`careerbrew ops mode tracker`:
   Responded for a screen, Interview for an onsite). Command center then puts
   "Prep for <company> <stage>" first in
   Next 3 actions, for 14 days. Run `careerbrew ops mode interview-prep`
   for the company research and story bank. careerbrew adds its company
   interview loops (`knowledge/research`) and its drills:
   `careerbrew-interview-drill` and the study cards.
7. **Close the loop.** Set each later stage, or the end (Offer, Rejected,
   Discarded), in career-ops's tracker the same way. After a few results, run
   `careerbrew ops mode patterns` to find what the rejections share.

## Re-check whether a posting is still open

The company shortlist and the job-switch plan re-check each posting with
career-ops's liveness check, not with a careerbrew board reader:

```sh
careerbrew ops run liveness --no-fallback --no-record --file <data root>/career-ops/liveness-urls.txt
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

## Raw postings for the profession-switch report

The report converts stated pay to a year using 2,080 hours, 260 days, 52 weeks or 12 months.
The original hourly and monthly suffixes take priority, even after punctuation.
Otherwise the report checks for a period after the range, then for a label just before it on the same line.
“Paid monthly” describes when you receive the money. “Monthly salary” gives the amount for one month.
These additional rules convert only when the high end is below 500 per hour, 3,000 per day, 10,000 per week or 30,000 per month.
Below 30,000 the report skips a bonus range or an unrecognized “per” unit such as “per quarter”.
Without a period, the report treats the range as yearly. It keeps yearly amounts from 10,000 through 3,000,000.

When you set a pay floor, a majority of wrong pay labels or six wrong labels blocks the estimate.
This includes a sample with no usable pay left.
If all checked ranges fall below the floor, the first step gives the minimum to search for.

The Job hunt page and `careerbrew jobs profession label` take turns saving sample marks.
If the report folder stays busy for two seconds, wait a moment and try the save again.

`careerbrew jobs profession check` (US-131) needs the postings themselves, not career-ops's scores.
career-ops's own providers read every board. `crates/web/src/profession/career_ops_postings.mjs` calls them and adds only what career-ops v1.41.0 leaves out:

| Gap in career-ops v1.41.0 | What careerbrew adds |
|---|---|
| The Ashby reader keeps one pay range per posting | The per-region pay ranges, from the same reply |
| The Hacker News reader keeps the first line of a post | The full posts of the newest "Who is hiring?" thread, through career-ops's comment parser |
| The HTML-to-text step joins a whole posting into one line | The line breaks, so a rule sees which heading a line stands under |
| Job Bank Canada resets career-ops's custom TLS connection, and the reader drops the salary | One plain `fetch` for that fixed host. career-ops still builds the URL, waits 5 seconds and parses the feed |

- If the posting reader takes more than 10 minutes, the native check stops and suggests asking about fewer meanings. It saves no partial report.
- The command and web page read enabled entries from both `tracked_companies` and `job_boards` in the scan’s `career-ops/portals.yml` and in `templates/portals.example.yml`.
  Each check counts followed boards first and then the additional example boards. A shared address or provider slug counts once.
  If you disable a board in `portals.yml`, the check skips it even when the example list enables it.
  With no followed boards, Sources names the example list and explains that counts are a lower bound. An unreadable file stops the check and the error names the file.
  Use title phrases from real postings. A short occupation code such as `15-1252` selects `15-1252.00` when listed.
- A tool can cover a skill. For example, a TypeScript user already has JavaScript. A range wider than 50 percentage points stays in the inputs table. The verdict explains which input varies most relative to its lower bound.
- When a career-ops release closes a gap, delete that part of the bridge.
- Sources and terms: O*NET 31.1 (CC BY 4.0, credit and "modified" note), Bank of Canada rates (named as the source), Job Bank Canada (non-commercial use, 5-second crawl delay), Hacker News (no republishing, so posts stay in the private report). Each report saves this list.

On the native web server, a new profession search starts one Python source reader for public reads and posting rules. It returns normalized facts and sample rows over a pipe. The native route keeps the timeout guidance and exit code from the posting reader. Other source failures use fixed messages. Error replies omit the search words.

The native profession check uses Python’s row boundaries and whitespace rules for evaluation report headings, the tracker, the status ledger, and the job log. Tabs separate ledger columns. The native form prepares the response and stages the encrypted report and settings before replacing either file. On a volume without hard links, it copies the previous report before replacing it. If a write fails while staging, both saved files keep their previous contents. The Python `jobs profession set` command and the native check use the same settings lock, so edits to different fields survive when they run together. A form with an invalid field saves no fields. The Python web form can save earlier fields before it reaches an invalid one. On a posting reader timeout, the Python web form has already saved the new settings, and the native form keeps the previous settings.

A posting title uses one key when only the case of its location phrase differs. Reading or marking an existing report starts no source reader. A mark with no saved report leaves no report lock file.

## What the web views read

The native profession-switch view reads career-ops evaluation reports for the application funnel only when the tracker has application stages.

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
  latest release tag. If it matches the manifest tag, the job checks the exact
  commit that `careerbrew ops install` fetches. Otherwise it checks the new tag.
  It runs `scripts/native.sh ops coverage --checkout <clone>` (no Python) and
  files one `tasks.md` issue when the selected revision adds or drops a feature.
  `--write-lock` still runs on Python.
- Moving the pin is a normal PR:
  1. `git clone --depth 1 --branch <tag> https://github.com/career-ops-hq/career-ops.git <dir>`
  2. `careerbrew ops coverage --checkout <dir> --write-lock`
  3. Map each new feature in `config/career-ops.yaml` (run, mode, or skip with a why).
  4. Set `tag` and `commit` to the new release.
- The pin may be a commit ahead of its tag, when an upstream fix lands before
  the next release (2026-12-09: `cd3a80d7`, PR #6557, the US-only location fix
  on top of `career-ops-v1.41.0`; 2026-12-14: `1c5d53d7`, PR 9104,
  `reconcile --refilter`). The tag alone has 159 features. The pinned commit
  has 161, including `attach-pdf` and `plan-ics`. Checking the tag alone
  reports both scripts as stale (#925). To reproduce the installed version,
  run `git fetch --depth 1 origin <commit>` and `git checkout --detach FETCH_HEAD`
  in the clone before you refresh the lock.
- Never write a careerbrew copy of a career-ops feature. Report a gap upstream
  (`report-upstream` skill) or mark it `skip` with a why.

## Privacy

career-ops writes plaintext files (CV, profile, reports, tracker) under
`<data root>/career-ops`.
Both `careerbrew data encrypt` and `data status` skip this folder so career-ops
can read its files (#712). Sync bundles omit it.

Every encrypted backup includes these files, including the CV and
applications tracker. If you enable iCloud backup, iCloud Drive receives the same
encrypted bundle. To exclude these files from a future backup, move the
career-ops folder outside the data root before the backup and put it back
before using career-ops again.

These files are gitignored like the rest of `private/`
(docs/privacy.md, "Where data lives"). The posting re-check list
(`liveness-urls.txt`) lives there too, only for the length of one check.
career-ops itself calls job boards and
company sites when you run scan or liveness; it never submits an application.

## Proof

Before retiring a job-search path, compare agentbrew’s S16 inventory
(`revamp/data/job-search-features.txt`)
with `careerbrew jobs --help` and `careerbrew ops --help`. Try each feature
with synthetic data at the proposed pin. Keep the existing path for any gap.
Record each result in the [job-search parity record](job-search-parity.md).

- Story: US-126 in `docs/user-stories.md`; e2e `tests/e2e/us-126-career-ops.sh`.
- Skill: `skills/careerbrew-career-ops`; eval `evals/cases/034-career-ops.yaml`.

## Integration status and retro

**2026-12-10.** The wrapper shipped and passed all three independent reviews.

The pinned engine installed from `main`. Its doctor exited 0 in an empty
data folder and reported four missing onboarding files. A template scan found
2,789 new offers in dry-run mode and saved none. The overlap removal shipped
in #553, which replaced #542.

Three independent reviewers assessed the shipped integration at `35cd6129`.
All three passed it in the first round.

| Review | Score | Evidence and limit |
|---|---:|---|
| Job-search effectiveness | 8/10 | The scan ran, and the Command center reads upstream evaluation reports. Candidate fit and offer conversion remain unmeasured. |
| Agent instructions | 9/10 | The reuse rule covers mapped features, add-ons and gaps. One instruction still suggests reinstalling a checkout at the wrong commit. The installer refuses that checkout. |
| Test rigor | 9/10 | All 11 hosted checks passed on each of #538, #553 and #555. US-126 uses synthetic tools for repeatability. The install transcript covers the real engine. |

The first skill evaluation scored 7/9. It missed where to record an add-on
and which feature keys to cite for an unmapped request. Making both steps
explicit brought the second evaluation to 9/9.

**Three-month check.** After each job-search PR, run
`careerbrew ops coverage` to check the map. Each month, compare new
modules under `src/careerbrew/jobs/` with the mapped features. Coverage checks
the manifest and cannot detect a second implementation. The target is zero
duplicates over three months. If one lands, require a mapping note for each
new job-search module in CI.
