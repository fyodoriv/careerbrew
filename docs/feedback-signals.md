# Feedback signals: what each of your decisions changes

careerbrew stores what you decide, and reads it back so a later decision changes (issue #185). `careerbrew signals [--json]` lists each signal your decisions made and what it changes now; `careerbrew signals reset <kind> <source>` forgets one signal's decisions so far. The reader is `src/careerbrew/signals.py`.

The native reset accepts labels such as `Café` on UTF-8 output. It records the current UTC time, so a decision saved after the reset can count again that same day.

The native `day inbox` uses the saved whole-number question budget in `settings.yaml`. New questions fill the available slots in feedback-weight order.

Only decisions from the last 90 days count, so an old run of dismissals fades. One Accept all or Dismiss all counts as one decision, however many rows it decided.

| Your input | Where it is stored | What it changes |
|---|---|---|
| Dismiss a proposal (a plugin's suggestion, a proposed task, a source) | `day/inbox.json` (`status`, `decided_at`) | Proposals of that kind from that source (a plugin, or a project) rank lower in the inbox: weight `2 × (accepted + 1) / (accepted + dismissed + 2)`, between 0.1 and 1.0. No decisions: weight 1.0, order unchanged |
| Accept a proposal, or answer a question | `day/inbox.json` | Raises that kind and source's weight back toward 1.0, and ends a run of skips |
| Skip (dismiss) a question | `day/inbox.json` | New questions fill `questions_per_day` highest weight first; after 3 skips in a row of one kind about one source, no new question of that kind is asked about it for 14 days; then one comes through again (answer it to end the run). The source is the project (where notes go), the tool (an impact question about a `github` PR or a `jira` ticket; `pr` counts as `github`), the ref kind (which project a `tracker` key or a `repo` is part of), or who added the task (a competency question) |
| Decide a plugin's suggestions | `day/inbox.json` | `careerbrew day suggestions` gives the plugin the `weight` its next suggestions get, so it can send fewer of what you dismiss |
| Edit and save the PM update | `day/pm-edits.jsonl` (the raw draft beside your saved text, last 14 edited days) | A project line you cut from the shown draft on 2 or more days, more often than you keep it, is left out (typing it back counts double against the cut, and the PM view names what is left out); only what you change from the shown draft counts, so a lesson never confirms itself; a label you rename (same text after the colon) on 2 days is written your way; a part (`next:`, `overdue:`) you cut from a line on 2 days is dropped; lines no project rank orders follow the order you put them in. Ranked projects keep their rank. Reset to draft drops that day's edit from the lessons; `careerbrew signals reset cut <label>` (or `rename`, `part`) forgets one label's lessons up to that moment: an edit you save later the same day counts again |
| Send the PM update (issue #238) | `day/pm-sent-<day>.md`, optional `day/pm-sent-receipt-<day>.json`, and `day/pm-edits.jsonl` (`from: sent`) | A manual `day pm-sent` record stays authoritative. An explicitly approved app send follows only its receipt identity; otherwise careerbrew matches an own channel post or exact-recipient DM. The watcher revisits created days within feed retention, even without new results ([edit and recipient rules](#edits-to-sent-pm-messages)). Sent text wins over a web save and teaches the same lessons; a kind of line you add that the draft missed (`meeting`, `announcement`, `own post`, `other`) on 2 days shows in `careerbrew signals`. The learner only reads; Send still requires approval |
| Set an upcoming goal with topics | `goals.yaml` (`card_topics` from the goal's kind and topics) | New flashcards on the goal's topics come first in Teach me and the card queue; due reviews keep their order |
| Write a long-term goal | `goals.yaml` (`long_term`) | A ladder competency the goal names (a word of 4+ letters from its id or name) has its gap priority raised 1.5 times, so it ranks higher in What is missing and in goal suggestions |
| "Drop it" when checking a card you wrote | `teach/state.json` (`dropped_cards`) and the card's suspended flag | The card leaves review for good; `careerbrew cards unsuspend <id>` brings it back |
| See the reference solution after three failed tries | `teach/state.json` (`retry_later`) | The exercise comes back in Teach me 3 days after the last try, until you solve it |
| Rate a Teach me step 2 or lower (twice in 30 days, one step kind) | `teach/feedback.jsonl` | Low-rated card steps move after exercises: Teach me offers the next exercise before due cards |
| Add a task from the web app, CLI or inbox | `work/tasks.yaml` | Each writer waits for the previous update to finish. The next ID follows the highest numbered task, even when there are gaps. |
| `careerbrew work impact <id>` | `work/tasks.yaml` and work evidence | Native impact updates keep saved links and accept Unicode text in the recorded result. |
| `careerbrew work task-set <id> --impact --urgency --hours` | `work/tasks.yaml` | An accepted task starts at impact 3, urgency 3, 1 hour; your grade replaces it, and the ranks and the plan use it |
| Finish a task with actual hours (`work done <id> <hours>`) | `metrics.jsonl` (`estimate_ratio` with the task and its source) | The plan uses the project's median ratio once it has 3 measured tasks. It falls back to the task source's median with 3 measured tasks, then to everyone's median. |

If a task write reports damaged task records, an invalid inbox lock or damaged estimate metrics, check the named file or restore a known good copy before retrying. Native task proposals stage their inbox item before replacing the task list. Native task completion with hours stages its estimate metric before replacing the task list. When another key sealed `metrics.jsonl`, `work done` keeps the task open, prints the key path and logs `cli.error`: restore the key from your password manager.
| Accept a suggestion to mark a task done from the inbox or a notification | `work/tasks.yaml` (status and completion date) | Closes the task. Accepting records no actual hours and adds no calibration sample. |
| Snooze a notification | `day/notifications.json` (`snoozes`) | 3 snoozes of one kind (a DM, a mention, a suggestion kind) in 14 days lower that kind's priority by one |
| A note on an approval decision | `approvals.json` (`note`) | Standing guidance: `careerbrew approvals request` prints your last notes to the agent before it asks again; `careerbrew approvals guidance` lists them. A note is kept whole; one over 1,000 characters is refused before the decision is recorded. A malformed `approvals.json` (a record that is not an object, a missing `id`, `status`, `title` or `at`, an unknown status, a decision without `decided_at`, or a duplicate id) is refused: the command prints an error that names only the shape and record index, and exits 2. |
| Not an ask, Done (Today's open asks, or `work feed mark <id> not-ask\|done`) | `work/feed/events.jsonl` (`ask_mark`) | The ask leaves your open asks and stays closed after later pulls; `ask` opens it again. 3 not-ask marks, or dismissed ask notifications, from one channel or sender propose a `triage: fyi` rule for it in the inbox |
| Mark a feed event personal | `work/feed/events.jsonl` (`marked`) | 3 personal marks from one channel or sender propose a `personal: true` rule for it in the inbox |

## Per-line PM edit candidates

Each changed line between the shown PM draft and the owner's saved text yields a
candidate instruction (`pm_learn.rules()["edit_rules"]`, issue #336). Added,
removed and replaced lines are covered; unchanged shown lines teach nothing,
even when learning already changed the raw draft. The existing encrypted history
is the source of truth. New candidate instructions are kept with the saved edit in that same encrypted
history, under its existing limit of 14 edited days. The privacy-gated data CLI can show
them only where business reading is allowed; `--keys` shows types only. No new
raw-text CLI or API exit is added. The source context must match before reuse.
Automatic cut, rename and part lessons retain the two-edited-day threshold.

## Edits to sent PM messages

The watcher reconciles sent text even when a cycle adds no result rows. A Slack
message edit replaces its feed original. Learning uses the message's created
day in your local time zone, including older days whose own Slack originals
remain within feed retention. Several edits on one day still count as one
edited day. An unchanged repeat does not rewrite PM history.

For `pm_slack` set to a member id, a feed-discovered update requires an own,
non-personal, one-to-one DM whose original channel metadata names that exact
member id. Missing recipient metadata and group DMs are ignored. No new Slack
permission or history request is added.

A send names the destination the page showed, and a changed `pm_slack` refuses it; a page that names none must be reloaded.
When Slack accepted the message and a local write failed, the answer says "sent, but the receipt was not saved".
The same update twice in one day, or after a send that did not finish, needs a confirmation: the button says "again", or add `--again`.
An approved `day send --yes` records the channel and timestamp returned by
Slack as an encrypted receipt. Later edits can replace that saved source only
when the feed contains the same own message. Similar text in another message
cannot replace it. Learning keeps the latest text as the fallback after feed
retention expires. `day pm-sent <file>` remains authoritative and clears any
app receipt for that day. Older sends with no receipt retain that authority;
they are never matched by guesswork. These reads send no messages.
Malformed receipts are preserved and ignored. The event log records only an
`InvalidReceipt` reason. DM type flags must be actual booleans.

Run the aggregate audit from your terminal or with the business-read policy.
From the repository root, run
`cargo run --quiet --locked -p careerbrew-day --bin pm-sent-coverage -- --from YYYY-MM-DD --to YYYY-MM-DD --json`.
Choose an inclusive window of 1 to 366 days. Each run takes shared locks on
existing lock files and checks input metadata again before reporting. It creates
no missing key, lock or record. Exit 0 returns aggregate counts, exit 1
reports an incomplete audit and exit 2 signals a denied or invalid request.
It counts edited sent days with an identified source and a shown draft, and
checks for matching sent history on the same day. Unchanged drafts and
ambiguous sources are excluded. An empty denominator gives an insufficient
data result. A concurrent change gives an incomplete result.

The additive `defects` counts apply only to eligible days. `missing_history`
means no same-day sent row and no matching body elsewhere. `stale_history`
means the latest same-day sent body differs. `wrong_day_history` means no
same-day sent row but a matching body exists elsewhere, including outside
the requested window. Repeated bodies mean this flag cannot prove an intended
date. These three counts are exclusive. `duplicate_days` counts eligible days
with multiple sent rows; the last stored row still decides coverage. A covered
duplicate day keeps coverage credit but fails the later zero-duplicate criterion.

The two-week real-use coverage check is still pending (`pm-sent-edits-and-dms`,
a task issue). Use the content-free coverage audit for this observation;
current signal summaries and data key names do not measure that coverage.
An unchanged sent draft remains a no-op and creates no empty lesson.

### Read-only PM coverage audit migration (#303)

- **Hypothesis**: Rust can produce the same aggregate sent-edit coverage and detect the same defects without creating a key, opening business records before authorization or changing any audit inputs.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-day --bin pm-sent-coverage --test pm_sent_coverage`. Compare JSON, exit status and empty or content-free diagnostics with the Python command at `65e9a2def` on isolated synthetic inputs before retirement. Snapshot files, modes and modification times before and after each run. Count `git ls-files '*.py' | wc -l`.
- **Success**: Cover all 14 Python tests, both retained-message routes and every defect bucket. Require 100% agreement on the supported audit cases, zero unintended writes, zero unauthorized record reads and zero leaked fixture values. Target 459 to 457 tracked Python files.
- **Pivot**: Keep the affected Python path for one disagreement, missing refusal, unreported concurrent change, unintended write, unauthorized read or leaked value.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998). Compare with the original coverage audit at `65e9a2def` (2026).
