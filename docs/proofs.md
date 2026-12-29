# Proof store

careerbrew keeps every judged proof of your work in one durable, encrypted store (US-129). A proof is one claim with
its sources. LinkedIn updates, monthly updates, status updates and promotion cases read from the store, so the same
evidence is collected and judged once.

The store has no time limit. An evidence cache with a 24-hour limit can expire; what it held stays here.

## What one proof holds

| Field | Values |
|---|---|
| `claim` | one sentence, up to 2,000 characters |
| `date` or `window` | a day (`2026-11-03`), a month (`2026-11`), or `start..end` |
| `project` | free text |
| `status` | `shipped`, `merged`, `in-review`, `draft`, `poc` (proof of concept), `research`, `closed`, `open` |
| `role` | `led`, `co-led`, `executed` |
| `co_owners` | a list of names |
| `metric` | `{value, scope}`: a metric always states what it measures and for whom |
| `sources` | a list of `{url, fetched_at, snapshot}`: the link, when it was read, and the raw text that was read |
| `verdict`, `round` | the judge verdict (`pass`, `fail`, `unjudged`) and the judge round |

A proof with verdict `pass` needs a status, a role, and a date or window. A raw source row (for example a list of
pull requests) is stored with verdict `unjudged`.

## Save the proofs of a judge pass

Write the proofs to a JSON or YAML file: a list, or `{proofs: [...]}`. Then save them:

```bash
careerbrew work proofs save --file proofs.json --verdict pass --round 2
```

`--file -` reads stdin. `--verdict` and `--round` apply to each proof that names none. One bad proof refuses the whole
save; the error names the proof's place and field, never its text.

A save never makes a duplicate:

- A proof with one source is keyed by that source's URL. A proof with several sources, or none, is keyed by its
  normalized claim (no case, no punctuation, single spaces).
- Two judged claims about one source are two proofs: a judged save whose normalized claim differs from a judged
  record on the same URL gets its own record, keyed by the URL plus its claim, with its own metric. A claim the owner
  corrected away from still counts as the record's claim, so the judge's old wording lands on the same record.
- Native proof saves and cache imports apply the same merge rules for supported records without new snapshots.
- A re-save of the same key merges: new sources are added, a newer fetch replaces the older snapshot of the same URL,
  and the newest verdict is kept. An `unjudged` re-save, or an older judgment, adds sources only: it never replaces a
  verdict or a field that a judge passed.
  The save summary counts older judgments it ignored. JSON includes `older_judgments_ignored` when this count is positive.
  Dates such as `20261110` and `2026-11-10` count as midnight UTC. Times without an offset use UTC too.
- The same claim saved with one more or one fewer source lands on the same record, when it shares a source URL with
  it. The same words about other sources only are another proof, also when each proof has several sources.
  A record's current claim wins over a claim that was corrected away. When two records still match and neither has
  exactly the same sources, the save changes neither and becomes its own record.
- A proof with one source may put `url`, `fetched_at` and `snapshot` on the proof itself, with no `sources` list.
- A save that replaces a record's claim (a judged claim on an `unjudged` raw row) also clears each field it left
  empty, such as a metric: the old value described the old claim. Fields the owner corrected stay.
- Each replaced value goes to the record's `history`. Nothing is deleted.

## Import an evidence cache

```bash
careerbrew work proofs import <folder> [--verdict pass]
```

The folder holds one of these, or both:

- An index (`index.json`, `index.yaml` or `index.jsonl`) that maps each claim to its source files. It is a list of
  entries, a `{claims: ...}` mapping, or a mapping from claim text to a list of file names. An entry holds the proof
  fields plus `files`. A source file is JSON with `url`, `fetched_at` and `content` (or `raw`, `text`, `body`), or any
  text file when the index entry gives its `url`. A file with no fetch time takes the file's own time.
- Any other `*.jsonl` file with one proof per line, in the save format.

The import changes nothing in the folder. It reads encrypted and plain files. It skips and counts each entry or file
it cannot read: no claim, no URL, a bad field, a missing file, or a file outside the folder. `--verdict` is the default
for an entry that names none; an entry that cannot hold it (a raw row with no role or date) is stored as `unjudged`.
A second import of the same folder changes nothing.

## Query

```bash
careerbrew work proofs list [--month YYYY-MM] [--project <name>] [--role led] [--status merged] [--verdict pass] [--retired] [--json]
```

A month matches a proof whose day is in it or whose window touches it. The last line is the count.

Three views show judged proofs only (verdict `pass`, not retired):

```bash
careerbrew work proofs view promo                    # grouped by role: led, then co-led, then executed
careerbrew work proofs view monthly --month 2026-11  # grouped by project
careerbrew work proofs view linkedin                 # shipped or merged only
```

Each LinkedIn row is flagged `privacy scan: required` with the count of your sensitive terms found in it. Run
`careerbrew privacy scan --file <draft>` on the text before any of it leaves this machine.

## What a draft says about a proof

A promotion or manager draft shows each item's state and your part.
`shipped` and `merged` are **done**, `open` is **planned**, `closed` stays **closed**, and every other status is
**in progress**.
The role `led` is **led**; `co-led` and `executed` are **helped**.

- `careerbrew work promo` ends each evidence line with `[done, led]` and the like. A line gets the label of the judged
  proof that has its link. A line with no judged proof says `[self-reported]`. When the store cannot be read, the
  document says so.
- `careerbrew day send` adds two content checks. `claim-role`: the line says "led" and the store says helped.
  `claim-not-done`: the line says work went out, or a planned item is in the past tense. A line names a proof by its
  link or its full claim. In your own terminal each check shows the line. An agent sees the rule names and the count.

## Predict a one-to-one

Off by default: `careerbrew config set one_to_one_predict true`.
The records stay in `work/one-to-one/log.jsonl` in your data folder.
Never copy a prediction into a shared document.

Save each record with `careerbrew work proofs save --file <file>`.
A prediction, before the meeting and after the prep judge passes:

```yaml
prediction:
  meeting: "2026-12-07"
  rating: meets          # below, meets or exceeds
  confidence: 60         # 0 to 100
  misses_read: 2         # required once a miss is logged: their count
  points:                # exactly three
    - {point: "...", proof: "https://example.com/pull/1", action: "..."}
    - {point: "...", proof: "https://example.com/pull/2", action: "..."}
    - {point: "...", proof: "https://example.com/pull/3", action: "..."}
```

The outcome, after the meeting:

```yaml
outcome:
  meeting: "2026-12-07"
  rating: below                 # leave out when none was given
  rating_reason: "..."          # required when it differs from the prediction
  feedback:
    - {point: "...", predicted: 2}   # the number of the predicted point
    - {point: "...", reason: "..."}  # a miss needs its reason
```

`careerbrew work proofs list --one-to-one` shows the misses first, then each meeting.
A pipe shows counts only, unless a plugin sets `agent_may_read_business: true`.
The command refuses a new prediction until `misses_read` names the count of logged misses.
A file can hold a `proofs` list beside one record. The list is saved first; with the step off, only the list is saved.

## Week page of the one-to-one

Off by default: `careerbrew config set one_to_one_week_page true`.
Run `careerbrew work proofs list --week-page` once a day, before you send the daily update.

- It reads the last sent update, up to 7 days back. Lines under Tomorrow, Next, Plan and Blockers are left out.
- Each item goes into `work/one-to-one/week-<monday>.md` in your data folder. Led items go under "How I led", the rest under "Done".
- The status is the label of the judged proof of the link. Without a proof, "In draft" or "almost done" means in progress.
- An item with the same link is changed, never repeated. Only lines with a status that this step writes change. Your own lines, `- [ ]` and `- [x]` included, stay.
- Words you add after an item stay when a newer update changes its words. If you change the generated words themselves, your words stay and only the status and place can change.
- Only lines under headings that this step writes change. A copy of a line under your own heading stays as it is, and its status does not judge the draft.
- The words this step wrote are compared by kind: a done line with the done lines of the sent updates, a planned line with their planned lines. Blockers never count.
- The page, the draft and the index are saved under the lock of `careerbrew data edit`, so a save from the editor is not lost.
- When today's unsent draft says "shipped" (or a similar word) for an item that is not done, the line is rewritten to "In draft: … worked on …". Check the named lines before you send.
- A line that may name more than one piece of work (two links, a comma, "and", "after" and the like) is left as it is. Its number is reported for you to check.
- Ratings and predictions are never changed. Nothing is written to a shared document.

### Directions of the period

The page can follow your directions, sorted by career priority.
Write them with `careerbrew data edit work/one-to-one/directions.yaml`:

```yaml
- name: Synthetic reliability      # the heading on the page
  projects: [synthetic-importer]   # a line that names one of these belongs here
  words: [retry]                   # without projects and words, the name is used
```

The first edit opens a commented example. Closing it unchanged creates no file.
The week page reads your directions in the order you saved them. Change the order only after a 1:1 agrees on a new one.
Without the file the page is as above. With it:

- Each direction gets "How I led", "Done" and "Next", in the order of the file. A week page that already exists keeps the order of its sections.
- A line belongs to the first direction whose word it names, as a whole word, in any letter case. The rest go under "Other".
- "Next" holds the lines under Tomorrow, Next and Plan of the last sent update, marked `[next]`. A newer update replaces them; a line with your words in it stays. Blockers are left out.
- A week with a record in the [one-to-one log](#predict-a-one-to-one) gets "Notes" and "Action items" headings. careerbrew never changes the text under them.
- `work/one-to-one/index.md` links each week page, newest first. careerbrew only adds missing links, so your lines and notes beside a link stay.
- Lines under "Notes" and "Action items" are never moved, changed or removed.

## Prep page of the one-to-one

Off by default: `careerbrew config set one_to_one_prep true`.
Run `careerbrew work proofs list --prep` before the meeting.
It saves one screen to `work/one-to-one/prep-<today>.md` in your data folder, with these parts in order:

1. The manager's rating, or a line that none is saved.
2. The next meeting whose title says 1:1, from your calendar (28 days ahead).
   The clock of your data folder's time zone decides: a meeting that runs now is still the next one.
3. The judged proofs that ended on or after the day of the last meeting that has ended (at most 35 days back; without one, the last 14 days), each with its status label.
4. The top 3 gaps to your target ladder level.
5. Up to 5 proposed priorities from your open tasks, and questions to ask.
6. Sourced claims of all claims for last month and this month. A month with no source says "uncovered".

A source that is missing is named on the page.
A task list that cannot be read is not shown as an empty one.
You can write on the page: a later run on the same day keeps every line the program did not write, in its part of the page.
To know those lines, the step saves its own text to `prep-<today>.written.md` next to the page.
The coverage uses the evidence log and the lists an earlier month row saved; the step asks no source but your calendar.
In your own terminal the page is printed. An agent's pipe gets counts only, unless the plugin policy lets the agent read business data.
Nothing is written to a shared document.

## Check a draft

```bash
careerbrew work proofs list --check draft.md [--json]
```

Each line of the draft is one claim, except headings, code blocks, table rules and lead-ins that end with a colon.
A claim is `sourced` (it has the link or the full claim of a judged proof), `self-reported` or `self-measured` (it
has that label), or `failing`. It is also marked `led` or `executed`: `led` needs every matching proof to have role
`led` and to name the people who moved (`co_owners`). No model reads the draft.

| Rule | The line fails when |
|---|---|
| `no-source` | it has no judged proof and no label |
| `period` | the date does not match a cited merge or close date. The proof window applies only when no such date is known |
| `message-date` | it has a Slack permalink, and a month or date it names is not the day of that message (or of a merge or close of another link in the line) |
| `ticket-title` | a ticket key beside a pull request link is not in the collected title of that pull request |
| `shipped-no-record` | it says shipped, fixed or released and no proof is `shipped` or a closed ticket |
| `count-scope` | a number is not in the `metric` of its proof, or the line does not name the metric's `scope` word for word |
| `led-no-people` | it says "led" and the evidence does not show it |
| `claim-not-done` | the proof store says the work is not done |
| `over-rating` | it says more than the manager's rating (words such as "strong" or "exceeded", or "led" on an area rated below) |

When a line cites only some sources of a proof, only those sources supply dates.
Monthly lists supply dates and titles in filename order. Later months win for duplicate links. The evidence log takes priority.
A message's time is read from its
permalink, with no network, as a day in the `timezone` setting (else the system zone). Words such as "yesterday" are
not checked.

The answer has line numbers and rule names only, so an agent can run it. The exit code is 1 when a claim fails.
The scope test reads words only: a line that names the scope and also widens it ("for other teams, company-wide")
passes, so the judges still read each count.
Two judges with fresh context are a step of the skill (`careerbrew-best-practices`, "Claim rules"), not of this
command.

## The row of one month

A grading document has one row for each month. careerbrew drafts it and you paste it:

```bash
careerbrew work proofs view monthly --month 2026-11 --fill
```

- **Accomplishments**: the judged proofs that were done in the month (`shipped`, `merged`, or a closed ticket),
  each with its link and label, then your notes of the month (`careerbrew work note`), each `(self-reported)`.
- **Plan**: unfinished judged work, only for the current and the next month. A later month gets no row.
- **Coverage**: how many claims have the link of a judged proof.
- **Sources first**: before a past or current month, careerbrew asks `gh` for the pull requests each `gh` source
  merged from the month before up to today, so a claim stands in the month of its newest merge. It reads the closed tickets and threads that `work collect` saved.
  Work counts in the month of its merge or close date, not of its proof date.
  Every link of a proof is looked at, and the newest merge or close date decides the month.
  A time is read in your time zone as it was at that time.
  Collected items with no judged proof are listed below the row and are not part of it.
- **Closed tickets** (off by default): `careerbrew config set proofs_fetch_tickets true` makes `--fill` also ask each
  `jira` source for your closed tickets of the same days. It keeps the `jql` of the source and adds the days.
  Chat threads are not fetched: the Slack connector cannot ask for the dates of one month, and `--fill` says so.
- **A month with no source**: the row says so, and what you add is `(self-reported)`.
- The `gh` list is kept in `private/work/proofs/months/<month>.json`, the tickets in `<month>-tickets.json` beside it.
  Each list is used again on the day it was fetched, and longer when the fetch fails (`--fill` then warns).
  A change of a source (`gh`: author, limit or host; `jira`: address, email or `jql`) drops its list.
- **Scores**: the row holds none and changes none.

careerbrew writes the row nowhere and sends nothing. An agent's pipe sees the two counts only, unless a plugin policy
sets `agent_may_read_business: true`.

## The manager's rating

Save the latest rating with the same command as the proofs. The file has one `rating` mapping:

```yaml
rating:
  date: 2026-11-15
  source: review form
  level: meets            # below, meets or exceeds
  areas:                  # optional: one level for each named area
    leadership: below
  text: the feedback, in the manager's words
```

It is stored in `private/work/rating.json`, encrypted like other records. A new save replaces it. One file may hold a `rating`
and a `proofs` list: both are saved, and a rating of the wrong shape refuses the whole file. A promotion draft
shows it first. An agent's pipe sees its date only, unless a plugin policy sets `agent_may_read_business: true`.

## Correct or retire

```bash
careerbrew work proofs correct <id> --field role --value co-led --reason "Sam led half"
careerbrew work proofs retire <id> --reason "superseded by the rewrite"
```

`correct` changes one field: `claim`, `when`, `project`, `status`, `role`, `co-owners`, `metric` or `metric-scope`.
The old value, the reason and the time stay in the record's history. A later judge save does not write over a field
you corrected. `retire` marks a stale proof: it stays in the store, and the list and the views skip it (`list
--retired` shows it).

## Where it lives, and who sees it

- Records: `private/work/proofs/records.jsonl`. Snapshots: `private/work/proofs/snapshots/<name>.txt`, one file per
  distinct source text. Both are encrypted at rest.
- A proof id and a snapshot name are keyed hashes (#673). They say nothing about the link or the text, so a list
  of likely links finds none of them. The random key is made once, in `private/work/proofs/id.key` (mode 0600,
  never printed). It is encrypted with the data key, also when data records are stored as plain text.
- Keep `id.key` in your backups. When it is lost, unreadable or wrong, a `save` or `import`, and the move of an
  old store, stop with an error that says to restore the file. No new key is made over keyed proofs.
- Stores from before this change move on the first `save`, `import`, `list`, `view`, `correct` or `retire`. Each
  record keeps its old id as `old_id`. `view`, `correct` and `retire` find a proof by it in your own terminal, the
  web app, or with a plugin grant. An agent's pipe does not: it could test a guess with an old id.
- A claim, a project, a metric, a co-owner and a link print only in your own terminal or the web app, or when a
  plugin policy sets `agent_may_read_business: true`. An agent otherwise sees ids, months, statuses, roles, verdicts
  and counts.
- The event log holds `work.proofs` rows with the action and counts only.
- Nothing is sent anywhere. Every action also runs from the web app's Actions view.

### Native claim audit controls (#303)

- **Hypothesis**: A Rust claim oracle can preserve all 89 observations and reject all 12 registered corruptions without reading work data The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-career --test claim_audit` on the frozen synthetic claims, complete and missing captures, linked and refused claims, and N01–N12 (exact JSON values, sorted keys, no timestamp normalization).
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 1c3718c4439ca235220f204453b908fc38e5e3c6 is `src/careerbrew/work/claim_audit.py`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

The Rust integration test reads only the three pinned files in
`tests/fixtures/claims/`. It compares all 84 derived attempts, four
preservation records and the unsupported surface against the Python oracle.
Since issue #452 the Python module and its unit test are deleted: the test
reads what `claim_audit.py` returned, recorded in
`crates/career/tests/fixtures/claim_audit_python.json`.
Planted observations test integrity only. They never establish a baseline.
