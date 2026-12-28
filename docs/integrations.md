# Integrations and machines

The [feature inventory](feature-inventory.md#connect) lists what connector setup unlocks. The [ranked feature guide](features.md) compares the effort of evidence capture, feed review and notifications.

## Connectors

### Drafts waiting for you

Run `careerbrew config set operator_sends_drafts true` to stop questions such as “Send this draft?”.
The default is off. Questions about edits and other decisions still go through.
Use the HTTPS thread link as the target of `careerbrew draft replace <target> --file <file>`.
The feed supplies the sender and topic. Without a matching event, the list shows the target and “Saved reply”.
Reply text stays out of the report. Slack links keep their original destination, even when a later reply has a different link.
The main session reads `careerbrew work session list --json` and shows one footer. The work-day page refreshes with `careerbrew day render`.
The list never sends. A missing or cleared local draft, or a later message from you in the same target, removes its row.
Without confirmation the row says “not checked”. A remote deletion that the local store cannot see stays unverified.
If the list reports unreadable receipts in `drafts/waiting`, save each affected draft again with `careerbrew draft replace`.
Delete only a file that is still damaged. A new save may have already replaced it.

Configured review asks use the connector's host policy and bounded native reads. Agent output shows approval counts. An owner terminal can show the native review draft.

Mail scans support configured Graph and JMAP accounts, including bounded mailbox pages and the existing interview inbox. Graph paging stops when the next page points to a different origin. Mail and review reads use Python when a proxy is configured. When policy allows Outlook and an installed plugin supplies evidence sources, the scan uses the Python mailbox path.

Native connector verification accepts an explicit environment, Keychain, or 1Password reference. A failed identity check leaves the saved connector unchanged. Collection can refresh an existing Outlook device sign-in through the connector transport. The feed pull can use the configured Outlook reader. Verification and collection with a configured proxy use the Python transport. Collection applies plugin connector policy before reading a token.

careerbrew reads your own activity from work tools and turns it into evidence (metadata only: title, date, link, tags). Evidence never holds message bodies or document text. The work feed is different: it keeps each event's original, a message's text included, encrypted for `feed_keep_days` days (default 30, see [Work feed](#work-feed)).

`careerbrew connect <tool>` is guided: it prints where to create the token, what it looks like, and its scope; asks for missing fields (Jira needs your email); for Jira, GitHub, Outlook and PagerDuty it checks the token on a who-am-I endpoint (for example Jira `/rest/api/3/myself`, GitHub `/user`) and saves nothing when it fails (`--no-verify` skips the check). The other connectors (for example Slack, Google Docs and Zoom) have no check endpoint: the token is saved unchecked, and the first `careerbrew work collect` tests it. A scoped Atlassian token is moved to `https://api.atlassian.com/ex/jira/<cloudId>` automatically. With `--api https://<host>/api/v3`, the GitHub token page shown is that Enterprise host's; a company plugin's `connector_defaults` fill the site URL, API, and token page. The Setup view in the web app lists the steps for every connector that is not ready.

| Tool | Command | What it reads | Token scope (read-only) |
|---|---|---|---|
| GitHub / GitHub Enterprise | `careerbrew connect github --user <login> [--api https://github.example.com/api/v3]` | your PRs (merged → delivery), count of PRs you reviewed | `repo:read` / fine-grained "Pull requests: read" |
| Jira (Cloud or Data Center) | `careerbrew connect jira --base-url https://jira.example.com [--email you@example.com]` | issues you resolved, every page; type → tag (bug → quality, epic → impact, incident → ownership); the token is checked on `/rest/api/3/myself` first, so a bad token is a source error, not 0 issues | API token / PAT, read |
| Slack | `careerbrew connect slack` (add the `chat:write` scope to send the PM update) | recognition signals: messages that thank or mention you (channel + date + permalink, no text) | user token, `search:read` |
| Google Docs (Drive) | `careerbrew connect gdocs` | docs you own; RFC/design → design, postmortem → ownership | `drive.metadata.readonly`; use a token from the OAuth client your admin approved |
| Zoom | `careerbrew connect zoom` | meetings you hosted; 1:1/mentoring → leadership, design review → design | `meeting:read` on a Server-to-Server OAuth app; a Zoom account admin must create or approve it |
| Outlook / Microsoft 365 | `careerbrew connect outlook`: sign in once with a device code (open the link, type the code); token check: Graph `/me`. See [Outlook sign-in](#outlook-sign-in) | meetings you organized (subject + date; same tags as Zoom; private entries skipped). The same connector also feeds the day calendar (Today's meetings, focus time, planner), `mail scan` metadata, and the work feed, with no `calendars.yaml` or `mail.yaml` entry | delegated `User.Read`, `Calendars.ReadBasic`, `Mail.ReadBasic` |
| PagerDuty | `careerbrew connect pagerduty` (token check: `/users/me`) | pages you acknowledged or resolved (incident title + date → ownership); the work feed also reads incidents assigned to you | a user API token (an account-wide token has no `/users/me`) |

Then run `careerbrew work collect`. Connector evidence feeds the promotion case like git evidence.

`work collect` also prints one line for each source, such as `source gh: 2 new, 5 total`, or `source git: failed`.
With `run_pages` on, these lines come before the last `work-collect:` status line.
The id is the source kind, with `#2`, `#3` for a repeated kind, in configured order.
`total` counts the distinct items the source returned in this collect.
`new` counts those that are not stored yet and that no earlier source returned.
When a total is lower than at the last collect, one `warning:` line says so. It never changes the exit code.
A rolling window, such as a `limit`, can lower a total for a normal reason.
`careerbrew report latest --json` holds the same counts in `sources`, when `run_pages` is on.

### Review asks (GitHub)

`careerbrew work review-ask <PR link>` drafts a review ask that names enough people for the PR to merge (issue #270, US-90). Through the GitHub connector it reads:

- the required approvals for the PR's base branch: branch protection (`/branches/<base>/protection`) and the branch's rulesets (`/rules/branches/<base>`); the higher one wins. A read the token may not make (403) or a branch with no rule (404) counts as 0;
- the changed files, `CODEOWNERS` (`.github/`, the root, then `docs/`, on the base branch), and the reviews of the last 20 closed PRs on the same base.

It names at least the required count, and never fewer than two people. Code owners of the changed paths come first (the last matching rule wins, as on GitHub), then recent reviewers of files in the same folders, then people the PR already asks. Group handles such as `@org/team` and the PR's author never count; groups are listed as FYI. Each person gets the paths to review. When too few people are found, the command fails and says how many to add with `--reviewer <login>`. `--check <file|->` checks a draft someone else wrote and refuses one that names too few people. Token scope: fine-grained "Pull requests: read" and "Contents: read" (for `CODEOWNERS`); branch protection also needs "Administration: read", and without it the rulesets alone decide.

When a Careerbrew agent mentions your own open PR in a work report, draft, or status line, it searches your sent chat messages for the PR URL during that run. Each review request appears as a date linked to the message that asked. A completed search with no requests shows `never asked`. A failed or incomplete search shows `review history unavailable`.

### Outlook sign-in

`careerbrew connect outlook` uses the OAuth 2.0 device code flow (issue #199):

1. careerbrew needs an app registration's client ID: your company's approved app. Set it with `careerbrew config set outlook_client_id <client-id>` (and `outlook_tenant <tenant-id or domain>` if needed; default `organizations`), or let a company plugin set `connector_defaults.outlook.client_id` and `tenant`. `--client-id` and `--tenant` override both for one run. careerbrew ships no client ID; with none set, `connect` names the setting and stops. The app registration must allow public client flows and the delegated scopes below.
2. careerbrew prints a link and a code. Open the link, type the code, and sign in. careerbrew waits in the terminal (the web app refuses this action: it needs you at the keyboard).
3. careerbrew keeps only the refresh token, in the Keychain (`keychain:careerbrew.outlook.refresh`). The connector entry holds that reference with `auth: device`, `client_id`, and `tenant`.
4. Before each read (evidence, calendar, mail, work feed), careerbrew trades the refresh token for a one-hour access token, kept in the running process only, and stores the new refresh token Microsoft returns. The sign-in keeps working for weeks without you.
5. When Microsoft ends the sign-in (expired, revoked, password changed), the read fails with one step, `Reconnect Outlook: run careerbrew connect outlook in your terminal`, in Today's calendar note, the day plan's run page, the work feed's errors, and Setup. A new sign-in clears it.
6. Only `invalid_grant` and `interaction_required` mean the sign-in ended. Any other refusal (`unauthorized_client`, `invalid_client`, `invalid_scope`) names its code and says to check `outlook_client_id`, `outlook_tenant`, and the app registration, because a new sign-in cannot fix it. A page instead of JSON (a proxy) is a plain error, a network blip while you type the code keeps waiting, and a locked Keychain keeps the read going.

A manual token still works, only if your tenant's policy allows it: `careerbrew connect outlook --paste` takes a token your admin issued or allows (it expires after about an hour), and `--ref` takes an existing secret reference. Neither refreshes.

Fixtures: `tests/fixtures/http/login.microsoftonline.com/` answers by tenant, one tenant per scenario (`organizations` signs in, `synthetic-expired-tenant` refuses a refresh, `synthetic-declined-tenant` declines).

## Work feed

### Direct coverage and source health

`careerbrew work live status --json` includes the same health result as
`GET /api/feed/health`. It reports declared coverage, acquisition ages and limits,
adapter running state, fixed repair commands and the next expiry. Missing,
stopped, stale, error and unknown are distinct. A missing declaration never
passes merely because its required count is zero.
Live status shows the saved default age on direct and adapter rows, including zero.
An explicit source age takes priority. A default outside the supported expiry range falls back to 15 minutes (#2084).
The pinned Python release uses the saved integer directly and can overflow when it computes expiry.

For direct intake, the producer runs the configured tools, retains supported
quiet replies, stores them through `work feed add` or `work feed transcript`,
then explicitly calls `work feed cycle`. Required identities are the union of
`feed_tool_sources` and required live-source names. `--require` adds checks; it
cannot remove configured coverage. A subset or arbitrary source cannot certify
setup. A local accepted batch proves local validated coverage, not that old
historical input was freshly fetched upstream.

The completion receipt has data-root lifecycle in encrypted
`work/feed/direct-cycle.json`. It binds current declarations, per-source intake
times and a check highwater. Health reads never renew it or start adapters.
The transient `feed-cycle.json` still records pending intake and is excluded
from view-change versions; the completed receipt is a tracked view input.
`stored` remains the physical stored-source set. Legacy `not_stored` names
required completion-coverage gaps, including unknown acquisition clocks.
With no persistent declaration, explicit `--require` retains its storage check
but does not make core health configured or healthy.

Completion reuses eligible evidence-to-results conversion and Standup's
existing due/publish and proof rules. It does not collect connectors again.
Personal items, noise and ordinary conversation stay out of work done. Stable
ids and versions keep local-day corrections idempotent. Today matches explicit
canonical source provenance; an id prefix or action date proves no acquisition.

Row facts have a separate 60-minute review policy based on when the saved row
bundle was supplied. Rendering and new activity never renew it. Stable titles,
aliases and definitions do not expire at the acquisition limit. Proof-age gates
remain unchanged. A later running-adapter required failure overrides an older
direct success; a strictly newer complete validated direct batch can recover.
Ambiguous clock ordering cannot establish a newer success.

The health GET reads existing encrypted config/state only. It performs no
intake, publish, network call or data write. Each mounted visible browser view
refreshes at its next expiry, with a one-minute bound, and on visibility return.
Timers stop while hidden and are removed on unmount. No clock enters the shared
data-version hash.

### Review pending events

Run `careerbrew work feed pending` to list events without an agent review, oldest first. Equal timestamps sort by event ID. In a terminal, the web app, or an agent session allowed to read business data, the result is a JSON array with each event's ID, time, source, and title. Other callers see the count.

Store a review with `careerbrew work feed analyze <id> --json <row>`. Pass `--json -` to read the row from standard input and keep the text out of shell history. The row must have exactly these three fields:

```json
{"summary":"Check the sample change","project":"sample","needs_user":true}
```

Use a nonblank summary of up to 500 characters, a project label of up to 120 characters (empty if unknown), and a JSON boolean. Repeat the command to replace the review. Ingesting the event again or running `work feed retriage` keeps the review.

Today uses the summary for an open ask when `needs_user` is true. The next inbox refresh proposes adding its follow-up to Week. A false value removes the event from open asks and future suggestions. Owner marks, answered threads, and personal-event filters still apply.

### Work feed inputs

`careerbrew work feed` is one local store for the rest of the day: Slack asks, PagerDuty pages, and Outlook mail and meetings ([ADR 0008](decisions/0008-work-feed-keeps-originals.md)). The watcher pulls it every 15 minutes; `careerbrew work feed pull` pulls now. Slack, PagerDuty and Outlook read concurrently. The pull stores results in configuration order. Each read has 60 seconds. A timeout lists the connector kind in `not_stored` and the pull continues with the other results. A late result is discarded. Reads of the same kind run one at a time because configurations can share an account. Waiting for an earlier read of the same kind counts toward the 60 seconds.

| Tool | What the feed reads (last `feed_days` days, default 2) | Scope |
|---|---|---|
| Slack | `search.messages` for `to:me` and `from:me` (change with `feed_queries` on the connector): DMs, mentions of you, and your own messages; for teammates with a chat id (`work team add --chat`; this reads coworkers' messages and needs company policy approval), `from:<@id>` and `<@id>`, 5 teammates per pull in turn (search allows about 20 calls a minute), best effort: a rate limit stops them and keeps the rest; then every reply of each thread found (`conversations.replies`, newest 30 threads, up to 300 replies each), each its own event whose `thread` is the parent and whose link is built from its ids; when search also returns a reply without its parent, use the known parent from the thread response and keep the search link | `search:read` (same token); `channels:history` and `groups:history` for thread replies (without `channels:history` the replies are skipped; a private channel without `groups:history` skips that thread; a `work.feed.replies` event names the error and the skips) |
| PagerDuty | incidents assigned to you, and your acknowledge and resolve log entries | the same user token |
| Outlook | meetings (organized by you or invites) and mail metadata: sender, recipients, subject, received time, importance, flag, conversation id, and the message link; never bodies | the same Graph token |
| A plugin | JSON lines: `careerbrew work feed add <file.jsonl> --plugin <name>` | the plugin's own |
| An agent's MCP tools | the tool replies in the agent's session transcript: `careerbrew work feed transcript <session.jsonl> [--since 30m]` (issue #234) | the agent's own; careerbrew calls no tool |

- **Live feed from an agent** (issue #234): an agent that pulls events with MCP tools (chat, ticket, or mail search) does not copy the replies by hand. Map each tool to a feed source once: `careerbrew config set feed_tool_sources 'mcp__chat__*=chat, mcp__tickets__*=tickets'` (globs). At the end of each cycle, run `careerbrew work feed transcript <session.jsonl> --since 30m`. It reads each mapped reply as returned: JSON, a JSON list, or JSON lines; each object in it (or in a list under one of its keys) with an id, a time, and a title is one event, its id prefixed with the source (`chat:C1-1001`). Common field names also work: `key`/`ts` for the id, `timestamp`/`created_at`/`ts` (an epoch time too) for the time, `subject`/`summary`/`text` for the title. A large reply that Claude Code saved to a file ("Full output saved to: <file>") is read from that file, but only when the file is inside the transcript's own folder. An event already stored is not stored twice, so a rerun is safe. It prints counts only. A mapped source with no event stored in the cycle (a failed call, a refused file, a reply with no event, or no call at all) prints `gap  <source>: nothing stored this cycle` and the command exits 1, so a silent gap fails the cycle.
- **Access blockers** (issue #314, `work/access.py`): a message blocked on a missing permission, policy, role, or group is work to resolve. `careerbrew draft route --ask <file> --directory <channels.json> [--teammate <id>] [--json]` finds the channel that owns the topic (`owns` words) and an open thread there that asks the same: `link` it instead of opening a second one, or `open` a draft in that channel; `tag` says whether to tag the teammate in the thread or link it from the original thread. `careerbrew draft judge --draft <file> --channel <id> --directory <channels.json> [--new-thread]` runs before a draft is saved and exits 1 for a channel that does not own the topic, a duplicate thread, or a mention of a non-member. Both read local files only and print ids and links, never message text; nothing is sent. A malformed directory is refused before any routing: a channel that is not an object or has no string `id`, `owns` or `members` that is not a list of strings, `threads` that is not a list (`null` too), a thread that is not an object, or a duplicate channel id. The error names only the shape and its index, never directory text, and the command exits nonzero.
- **Proactive listening** (issue #266, US-101, `work/listen.py`): the feed listens from the start of the work day until wrap-up (`work live stop`). Every cycle does the follow-up work for each event it has not seen before, as **drafts only**: nothing is ever sent, posted, or reacted. It prints one line per new event with its class (`needs you`, `worth knowing`, `noise`, or `personal`), its verdict, and the actions taken. (1) Each open ask gets a reply draft in the local draft store (`draft replace`'s safe save), judged on the thread's newest state (`draft fit`): an emoji suggestion for a small ack, careerbrew's ack after a release started, else a holding reply to rewrite; a target that already holds a draft keeps it. (2) Each link in a kept event gets a one-line summary (read through the project research readers, under the host policy) or `opened: false` with the reason; a reason the cycle stored (`by: cycle`) stays in `work feed links --pending`, so the agent can still open the link with its own tools, only under the agent-provider gate ([privacy.md](privacy.md)). The cycle opens links only when you turn it on: `careerbrew config set live_open_links true` (default off; while it is off each link gets the reason "not opened: the live cycle opens links only with live_open_links on" and waits for your agent). When it is on, links are read only where business data may show; a link to a loopback, private, link-local, or reserved address (the host is resolved first; `localhost` too) is skipped with a reason, and a page is read with a 5 s timeout and at most 1 MB: both hold for a plain web page only. A link a configured connector knows (a GitHub item, a ticket, a document in a connected work tool) is read through that connector instead, under the host and connector policy, with its 30 s timeout and without the private-address check or the size cap; a link you marked as a project reference is never opened. One bad link or event fails alone (`failed: <error class>`), and the cycle is still marked. Each project gets at most one update per cycle. (3) A review asked of you gets review notes drafted to `review:<digest>`. It also opens one review session record per request (issue #313), keyed by the PR link (else the event id): a re-review ping on the same PR opens none. The cycle prints `review session opened: <key>` and a next-action line, and the agent starts a fresh-context reviewer per new session (skill live-feed, Review sessions); the reviewer writes the review to a file and saves a reply draft, and never posts. (4) The event is attached to the one project a link of it matches (else the project its label names), and the change is recorded as a project update. (5) One line per goal for today (queue goals not past, long-term goals not past their `by` day): your actions on it today, other updates, and what waits on you or on whom (names only where business data may show). Read a draft with `careerbrew draft show <target>` (the text shows only in your terminal or the web app), rewrite it with `draft replace`, and send it yourself.
- **Live feed** (issue #267, `careerbrew work live`): the generic cycle over source adapters, so a company plugin keeps only its source config and roster ([plugins.md](plugins.md#live-feed-sources-and-roster)). `work live start [--sources <file.yaml>]` saves a source config (or uses the plugin's) and lists what each source pulls and its cursor (`since`); `work live cycle` runs one cycle; `work live status [--json]`; `work live stop` (cursors are kept). The cycle: one at a time (a lock); pull each source (a `file` adapter reads the raw tool reply the agent saved to its `inbox`, only as new intake when its validated content and file identity changed since the last cycle; a `connector` adapter reads a configured connector with its own config, so `pull` and the cursor guide only an agent's `file` pulls); store through the feed (originals encrypted); triage by the feed's rules; one verdict per stored event (`answer` an open ask, `done`, `read`, `skip`, `evidence`, `log`, `personal`); next actions; then mark the cycle. `not_stored` retains its compatibility name but lists required sources without healthy validated acquisition (missing, unusable, stale or an error): the cycle prints `not_stored  <source>` and exits 1, and the agent pulls those sources again. An empty reply (`{"messages": []}`) is a quiet source, not a gap. A currently validated unchanged file remains healthy through its inclusive `max_age_minutes` limit (fallback setting `live_source_max_age_minutes`, default 15, integer 1..10080). Its `pulled` and `stored` stay false and it does not replay followups, advance the cursor or renew acquisition. File modification time measures acquisition; event time and cycle polling do not. Current missing, unreadable, malformed or unusable input overrides a prior good receipt. Future or backwards-before-recorded-check clocks are unknown. Old backlog may ingest while its required health fails. Per-source cycle JSON adds `unchanged`, `health`, `acquired_at`, `validated_at`, `checked_at`, `age_seconds` and `max_age_minutes`; optional problems are listed in `degraded`. Connector health requires actual successful invocation. `validated_at` is the current successful payload parse/adapter-return instant; `checked_at` is the final aggregate health instant after all adapters and followup/research/standup processing. Cycle `at` shares that final instant. File acquisition never moves during either evaluation. Completion rechecks every source for expiry without creating a receipt; a genuinely future validation cannot become accepted merely because time passes. The precise persisted check highwater includes cycle entry, every adapter completion and final evaluation; an observed reversal makes the invocation clock-unknown. PM draft rule: only your own action that a rule marks evidence, and not personal, reaches the PM draft, as its title and link. Standup republish (issue #315): after storing, the cycle republishes the standup rows with the manual run's pipeline and proof gate (`standup.run`, no page opened) when a new event matches a row (project, ticket key, or alias word), the last publish is over 60 minutes old, or the standup starts within 20 minutes; it prints `standup: <n> rows published (<reason>)`, `standup: skipped, fresh`, or `standup: failed (<error>); the cycle goes on`, and a failed publish never fails the cycle. Cycle records (`work/live/cycles.jsonl`) hold ids, counts, and verdicts, never text. The interval rule (issue #264): a real cycle takes about 18 minutes, so there is no fixed 5-minute timer; the work-day watch loop (`careerbrew day loop pass`) runs the cycle every 1.2 x the median of its last 10 measured passes (60 s to 1 h; 300 s before the first; a pass an agent re-arms waits at least `work_loop_min_seconds`, default 600), and a pass that starts while one runs is skipped.
The native cycle shares Python's file receipt format and runs the promise tracker when it stores new events. A saved standup keeps the cycle on the Python path so it can publish due rows.

  The native cycle uses the configured source adapters, including connector requests through the host policy. It keeps the same cycle lock and source health record.
- **End each live-feed cycle** (issue #254): `careerbrew work feed cycle [--require chat,jira,mail] [--json]`. Every store into the feed (`work feed add`, `transcript`, `pull`) records its source for this cycle, also when every event was stored before. The command names each required source (default: the sources of `feed_tool_sources`) with nothing stored since the last cycle, `not stored  <source>: ...`, exits 1, and starts a new cycle. A non-empty `not_stored` is a failed cycle: pull those sources again. Source names only, never content. The record is `work/feed/feed-cycle.json`.
  For overlapping runs, set `CAREERBREW_FEED_CYCLE_ID` to a different opaque ID per run. Keep it the same for each store and the final `work feed cycle` in that run. Completion removes only that ID. The next store or completion removes named batches idle for 24 hours. An unset or empty ID uses the original shared batch.
  Use the native CLI throughout overlapping runs. A Python completion ignores the cycle ID and clears the entire file, including other runs.
- **Raw tool replies** (issue #254): save a search reply exactly as the tool returned it and store it with `careerbrew work feed add <file> --source <name>`. An object with a `tickets` list (a ticket search; default source `jira`) stores one event per ticket, its id from key + updated + status (a status change is a new event; the ticket key is the thread); `summary`, `status`, and `updated` are read from the item or its `fields` object. An object with a `messages` list (a mail search; default source `mail`) stores one event per message, its id from the message id, its title from the subject, and `receivedDateTime`, `from`, `importance`, and a flag read too. An object with an `events` list (a calendar search; default source `calendar`, issue #316) stores one `meeting` event per entry, its id from the event id + its start (`start.dateTime` or `start.date`); an entry with no event id or no start has no stable id and is skipped. An item with no id, time, or title is skipped and counted. A reply with an empty list is a quiet source: stored, no gap. `work feed transcript` reads such replies the same way.
- **Agent activity: write as you go** (issue #272): a background agent (a review, a fix, a standup refresh) reports each step the moment it happens, never in a batch at the end of a cycle: `careerbrew work agent event <agent> "<what it did>" [--status running|done|failed] [--project <name>] [--url <link>] [--run <id>]`. One call stores one row in `work/agents/events.jsonl` (encrypted), so `/api/changes` moves and Work's Agent activity shows it within one poll (5 s), grouped by project, each run with its last event and link. `--status done` or `failed` ends the run; a run whose last `running` event is older than `agent_quiet_minutes` (default 60) shows as quiet. The same call over HTTP is `POST /api/actions/work.agent.event` with `{"values": {"agent", "title", "status", "project", "url", "run"}}`. `careerbrew work agent show [--json]` lists the runs; an agent sees counts, states, agents, and projects, never titles or links. Rows are kept `agent_keep_days` (default 7).
- **Review feedback signals** (issue #1830): `careerbrew signals` follows the plugin business-reading policy when it displays sources and PM lessons. Use `careerbrew signals reset` with the kind and source to forget decisions for that source.
- **Confirm a Slack update** (#1766). Run `careerbrew day send` in a terminal to check the destination and text. Repeat the same command with `--yes` to post. If the channel, subject or body changes, nothing is sent. Run `careerbrew day send` again in the owner's terminal with the intended options and check the new preview. A successful post clears the preview. A preview from another day does not block a direct send.
- **Restore a workday record** (issue #1830): If native `work note` reports incomplete evidence, inspect or restore `work/evidence.jsonl` before appending another note. If `day log` reports an unreadable saved log, restore it before rebuilding. If `day send` reports an unreadable draft, day log or sent-state record, restore that record before retrying the send.
- **Refresh plugin suggestions** (issue #1830): The native inbox keeps the most recent saved suggestion for each installed plugin reference. `careerbrew day suggestions` shows the weight after saved decisions.
- **Sent PM promises** (#331): recording `day pm-sent` turns each Tomorrow bullet into a promise due the next configured workday, with source `pm-update` and high session priority. Wrapped continuation text stays with its bullet. Declared URL sources match their full target, including query, fragment and terminal punctuation; only scheme and host case are normalized. Uppercase URL schemes are accepted. Typed sources use their complete reference. Repository sources and ranked repository keys use one configured GitHub API origin (scheme, host and port), read from existing connector metadata without resolving secrets or making requests. The public API maps to github.com; with no GitHub connector, public GitHub remains the default. Multiple distinct configured origins leave a bare owner/repository ambiguous; exact URL sources still match independently. A name inside a URL is not an explicit project mention. Source matches and configured patterns attach a parent only when one eligible project matches; ambiguous bullets stay unmatched promises. Repeated saves and prose-case duplicates share one promise and one coverage row; URL scheme and host case normalize, while path, query and fragment case keep distinct promises. URL and prose identities use separate namespaces outside the legacy date slot, so prose that spells a serialized URL key cannot hide a commitment or inherit its closure. Proven older ids stay stable; an occupied prose id uses a separate stable fallback. New encrypted promise records keep an opaque full typed-identity digest, so the 200-character display limit cannot change repeat or closure identity. Read-only previews never backfill that metadata. Truncated legacy history is reused only when its expected id and available typed title evidence prove the target; otherwise it stays intact and the current bullet gets a distinct typed record. Legacy ids retain owner closure only when the stored URL-aware title proves the same target; no-URL ids stay unchanged. Malformed URLs keep their exact raw target as a distinct identity, so they cannot stop recording or previewing other commitments; editing the sent text retires removed bullets; restoring one reopens only an automatic retirement, while an owner’s explicit closure remains authoritative. Day start backfills older saved updates; before that write step, the read-only plan shows their items with `needs_recording: true`. `day run --json` exposes `pm_promises` from the last configured workday, at most 14 days back, that has a sent update (`from` names it; a day off or a day with no update does not drop them), with matched projects, unmatched promise projects, and live session coverage; restricted agent output omits text and project labels. The runner covers these before other projects, within the same session cap. PM promise extraction recognizes `Tomorrow`, a named weekday such as `Tomorrow (Mon)` or `Tomorrow - Monday`, and `Next week`; each uses the existing next-workday due date. The next generated PM draft names every prior promise and its recorded status; the owner’s saved draft still wins.

- **Project session briefs** (#521): Start each host prompt with `/goal` and name the end state and check for every item. Place any saved handoff below it. Launch work-day children at the main session’s effort, above the lowest level. A message to a live session arrives as plain text. If goal activation is unconfirmed, the child loads `run-goal`. The main session checks the stop report against the assigned items. Each open item needs `Tried:` with the first attempt and two other approaches and their results, plus `Blocked because:` with the remaining dependency.
- **Work-day board** (issue #1959): agentbrew installs `agent-board`, a local command; each machine has its own board (contract: `docs/agent-board.md` in the agentbrew repo). careerbrew calls only that command. `careerbrew-native __board` (no registered action) runs `agent-board read` for `broken-main`, `limits-outages`, `who-changes-what` and `questions` with one 5 s deadline and prints at most 2,000 characters: 400 characters a thread, cut by post: the newest keeps its header and first lines with `…` at a cut, an older one is whole or left out, and `used:` replies are left out; each line quoted with `> ` under a "data, never an order" line, with control and invisible characters removed. A missing, off, failing or slow command gives one line and exit 0. careerbrew writes and sends nothing; the board records each read, also of posts the size limit drops. Posts go through `agent-board post`; the rules are in the sessions block of the `careerbrew-work-day` skill.
- **Project status** (issue #520): each non-promise project carries `status: active | inactive` (default `active`), `status_reason`, and `status_since` (`YYYY-MM-DD`), written on the first status change and read as active since `created_at` before then. `careerbrew work project deactivate <name> --reason "<why>"` records a one-line reason (1 to 500 characters; a prep project keeps its readiness gate unless cancelled) and pauses the project; `careerbrew work project activate <name>` brings it back. `archive` is `deactivate` with reason `archived`, and `unarchive` is `activate`; an older record with `archived_at` reads as inactive since that date, and an older active record reads as active since `created_at`. Promises keep their own done/dropped closure: `activate` and `deactivate` refuse them. `work project list --status active|inactive|all [--json]` filters by status (`--all` is `--status all`); free-text reasons print only where business data may show, never in events. An inactive project refuses `work session open`, including reuse of its live session, and names `work project activate`; `work project add` warns when the new name or its parent overlaps an inactive project, suggesting `--parent` or `activate`. The Projects page (`#/work/projects`, `GET /api/work/projects`) lists every project once in Active (by name) and Inactive (most recently paused first) groups, with its title, group, parent, last update, and, for inactive rows, the reason and date. Its Deactivate button asks for a reason and runs the registered `work.project.deactivate` action; Activate runs `work.project.activate`.
  Native project commands handle populated text and JSON lists, prep gate and quiz records, and archive checks for prep records. A source reference selector prefers an exact saved ref. An alias must resolve within one saved source kind. `work project memory` checks `MEMORY.md` before a write and prints the separate research log path.
  A plugin read grant gives `work project list`, `work project show` and `work project rules` the same business fields as the owner terminal. Project show tells you how to read and stamp a stale source assigned to your agent. If a saved project is missing its task list, show reports the missing field without changing the project. It keeps line breaks in the next task title.
  The native project editor handles parent links, quiet dates, prep dates with a start time such as `2026-12-03T14:25` or `20261203T14:25`, and archiving or reopening a promise. To stamp a source using a link alias, `work project check` prefers the exact saved reference and refuses aliases that match more than one source kind. With `--since`, a local document or memory file uses its modification time without stamping the source. An existing memory folder can be reached through a symlink.
- **Merging your own approved pull requests** (issue #106): off by default. `careerbrew config set sessions_merge_own_approved yes` adds a merge rule to the `sessions` text of `careerbrew day run --json`. A project session then merges its own pull request when it is approved, green, without open review threads and without conflicts, and reports the link. Careerbrew writes the rule into the brief; it does not merge anything itself.
- **Project sessions** (issue #274, US-107, `work/sessions.py`): sessions read each task’s full ticket or issue scope and deliver tasks one at a time, in order, with every scope item shipped and verified before the next task. A plan or a list of questions alone is not delivery. They batch foreseeable approvals, record blockers with `work session ask`, continue independent work, and report each scope item as done or not done with verification or its blocker (#333). The main /work session runs only the work process, and each pressing project gets one long-lived session, reused all day. `careerbrew work session open <project> --id <session id>` records it (as a `session` loop too) or returns the live one; it refuses the bare prefix `local_` (an old saved row with that id blocks nothing, and the open prints how to close it, and `end --all` leaves it unless it has a handoff, #49), it notes on stderr an id that is not the calling agent's own, naming the right one, without refusing it (#99), and "no open session" from `handoff` or `end` lists the live session ids; it refuses a second session for one project and a session past `work_session_cap` (default 3, at most 20; `config` notes a value stored outside that range). Every live session of today counts against the cap, handed off or not (a session writes handoffs mid-day and is reused); an earlier-day record and an ended one take no seat (issue #47). `careerbrew day start` archives each earlier-day record that has a handoff and lists the others as stale (the `sessions` key of its `--json` answer, text line `sessions:`). It keeps an earlier-day session open, as stale, while its agent run (the run id equals the session id, which `work agent event --session <id>` sets) is running or quiet, or while it holds a claim; only a done or failed run, or none, lets it be archived. The data root is read by this Mac only: on a root shared by two Macs, a session running on the other Mac is kept open only if it writes agent events or claims into the shared store, and the store's lock is per Mac. Opening again with the live session's own id is a reuse (exit 0, `reused`), so a session that registers itself after the main session did does not stop (#221). A second id for the project is refused naming the owning session id; an id held by another project's open session is refused without naming that project (restricted output holds no names). The main session registers each new session with the id the start tool returns, and the brief says it is registered. On ordinary next-day reopening, the latest prior-day session's handoff is returned as a brief where business output is allowed. A newer session without a handoff does not revive an older one. Quiet resumption keeps its existing session-ID guard. This does not schedule a session or certify that its work is complete. If the old host session cannot respond, the conflict message gives the handoff and end commands needed before opening a replacement; provide the known status and next step. A next-day open returns the latest prior-day handoff only for the same identified project, and only where business output is allowed. Older name-only history is unverified and remains subject to `agent_keep_days`; inspect the session archive rather than assuming it belongs to a recreated project. A quiet return records its selected brief for retry. Session admission saves a legacy project's new identity only after its checks pass. Session loop records use minute precision. On end, a legacy session with no ownership token warns that its old loop is unverified: check the host loop, then use the printed `day loop stop` command if it has stopped. Day end accounts for live session records even if loop registration was interrupted. A session writes through careerbrew: steps with `work agent event --session <id>` (run and project set from the session), project changes with `work project update`, and questions with `work session ask <id>` into the one question store (#261), so the main session's `day question recheck` holds every session's asks. Before it writes a shared thread or draft it takes a claim, `careerbrew work claim take slack-draft:<target> --session <id>` (named like a step's `uses:` entry, #258): another session's take, and any `draft replace` (with another `--session` or none, the live cycle too) on the claimed target, is refused, so they skip it. Project sessions can claim a GitHub PR with `careerbrew work claim take pr:<owner>/<repo>#<number> --session <id>`. Owner and repository names ignore case. Work-step scheduling does not check session claims. A claim ends on `work claim release`, when its session ends, or `work_claim_minutes` (default 30) after it was last taken. Record the current PR with `careerbrew work session pr-state <id> ready|merged|none`. Use `none` to clear a previous PR when starting another. Listing reads the saved state offline. A review-ready PR displays 🟡 after handoff, unless an ask or ongoing work takes priority. Each session's title is an emoji and its name: 🔴 needs the owner now (an open ask), 🟡 needs a look soon (idle with open work), 🟢 working (running or holding a claim), ⚪ done (handed off, with no claim, running event or newer activity after the handoff; a merged PR alone is never done). `sessions.attention` works it out from the recorded asks, handoff, claims and agent events; `work session list --json` shows it as `attention` (restricted output too: it holds no names), the day plan's `attention` holds the legend, and the indie track uses the same function. A session re-titles itself on each state change. `careerbrew work session list [--json]` is the main session's one view: each session's state (live, stale from an earlier day, ended), its last agent event, claims, open questions, and handoff. Wrap-up records one graceful request per project session: finish its current step, save work, update drafts, write a handoff and report. A session is not archived until its handoff timestamp is newer than the request. The text output of `work session list` flags a saved handoff that does not meet this check as stale or unverified. If `work session end --all` leaves that session open, write a fresh handoff with the command it prints. The main session's day page (US-115): `careerbrew day sessions-page` reads the host's session list as JSON on stdin (`sessions`: `id`, `title`, `cwd`, `branch`, `pr`, `ci`, `running`, `last`, `waits`, `deadline`; `merged`: `repo`, `number`, `url`, `kind`; `decisions`: strings), checks it strictly (an unknown key, a wrong type or an over-long string exits 2 and names only the field), merges it with these session records by id (careerbrew's attention wins; host `running: true` lifts a session to working unless an ask is open; a host-only session is working when running, else soon), and writes one run page: totals, Needed from you, Sessions sorted 🔴 🟡 🟢 ⚪ with a totals row, and Done today. The main session runs it at the start of the day, after each session note that changes a state, and at end of day. The indie track publishes the page as one Artifact and keeps its link with `--save-url <link>` (`--show-url` reads it back); `/work` opens it locally. End of day: `work session handoff <id> "<text>"` writes one "Project sessions" item per project in the day's handoff, and `work session end --all` archives each session that wrote one and releases its claims (exit 1 while one has no current handoff). Each watch pass also closes the open sessions that were archived in the app (#145): it reads the app's own records and each `day loop pass --archived <id>`. The order is handoff, then end. A session with no current handoff gets one from its last agent event. Only an event of this session and this project counts, from after its open and after any wrap-up request; an older saved handoff text is not written again. With no such event, the pass puts one question in the batched ask and leaves the session open; the next pass after `work session handoff` ends it and closes the question. `work session open <project> --always-on` (#144) saves a flag that `work session list` shows. The open prints the rule for its brief: one background watch with a heartbeat of 30 minutes, until the operator's wrap-up. A watch pass names an always-on session with no agent event, handoff or open for over 60 minutes as stuck, with the next step. careerbrew does not restart it. No Stop hook checks the watch yet; the main session checks it as stop judge.

The native session commands read saved agent activity, carried questions and PR state from the same local records. Restricted JSON hides project names, handoffs, activity titles and claim targets. A session can record the host's observed model and effort with `work session handoff --actual-model <model> --actual-effort <effort>`. Ending a reused session ID archives the open record and releases its claims. An older loop without a verified ownership record stays available for the owner to check. A PR-state update preserves active legacy claims, including expiration times saved in the local time zone.

`day update` and `day question add` can use a linked `day` folder when its target is readable and the record locks are usable. If a work-day record or its lock path is damaged, restore the record or repair the lock path before retrying `day update` or `day question add`. If an encrypted day or PM record cannot be opened, restore its original key. These checks run before replacing any saved data. If `day results` reports an unreadable log, restore that day's results log from a readable backup.

Native work-day plans use the selected team’s schedule over the plugin defaults, including when the installed plugin has a local checkout. Saved personal settings take precedence over both. The previous scheduled day determines which sent PM update the plan reads. An unapproved plugin verify command leaves the step status intact and reports how to grant permission before retrying.

Native `day run` uses the saved work-day schedule when it picks the prior day for PM promises. `day start` opens the plan locks before it reconciles promises against the recorded sent update. If a later step fails, it reports the error in the native command. A repeated `day end` or `day end --json` reads the saved end record and checks which loops still run. The text view explains how to stop each remaining loop or finish its session. `day question recheck --json` keeps each question’s saved field order when the owner or an authorized agent reads it. `day results --show` uses the same policy for result titles. The active-day and visible results views accept timestamps saved to the minute and compact time offsets. Results use the first occurrence of a repeated local hour, keep a skipped local time as written, and preserve LF and CRLF line breaks in titles. A step with a permitted verify command records the proof before marking the step done. On the first end, an empty loop store is valid. Repair a damaged loop store before ending the day. Native link and local command rechecks keep the existing plugin execution permission. Question stamps accept Unicode HTTPS links with a valid host. A GitHub review recheck uses the HTTPS proxy unless the request matches a no-proxy entry. An entry with a port matches only a request that names that port. The recheck leaves the question open if the review API redirects the request. Source refresh uses the configured checkouts. Local plugins are refreshed natively, including older installs without a saved tree digest. If the success stamp cannot be saved, the update reports the failure and leaves the refreshed plugins in place. If a replacement conflicts with another plugin, careerbrew removes the rejected staged copy. When launchd has no GitHub token, `day start --fix --yes` can repair an unmanaged Claude connector with a native header helper. The helper asks GitHub CLI for a token at connection time. The repair accepts Claude JSON and leaves TOML agent configurations intact.

Native question checks can use the saved sign-in probe and recheck a GitHub review through its configured connector. The review request uses the connector’s own HTTPS host, secret policy and pull request identity. The shared transport uses a configured HTTPS proxy and refuses redirects for review checks.

Native `day run` uses the same business-read policy on a pipe as on other outputs. It keeps recognized status fields and leaves any extra saved fields on disk. With a grow goal, the work-day view includes the growth report and day start can propose an inbox task.

The first native day end accepts local ICS calendars, Outlook calendars using the standard Graph endpoint with a saved bearer token or device sign-in, evidence sources and a team PM title, grading target, and plugin ladder. If Outlook refreshes the sign-in and Graph is unavailable, day end records the calendar error and finishes with the other sources. The delivery route and destination come from personal settings, and team declarations of those keys are ignored. Feed ask overdue hours apply to feed views. If an interruption leaves only the end claim, a text retry reports the running loops and the incomplete PM record.

  Native `work agent show` and `work claim list` use the installed plugin’s business-read grant for titles, links, and claim resources.

  If `work agent event`, `work claim take` or `work claim release` reports a damaged record or unusable lock, check the named file, restore a known good copy if needed, then retry. The refusal keeps existing event rows and claims intact. Concurrent writers load the latest records under the same lock before saving.

  A native absorb of a named project’s local text document can count key lines and stamp the source when the project has no memory file or parent.

  Set `work project set <name> --quiet-until YYYY-MM-DD` to pause a project until that local date, or use `none` to clear it; `set` and `work project show` print the saved date, and `work project list --json` holds it as `quiet_until` (#125). An invalid date leaves the saved quiet date unchanged. Quiet projects refuse session opens and new session questions. Existing questions stay open and are deferred from the batched ask. A returning session receives the last handoff as its brief when business data may show; that brief is not a new handoff. Save one line of standing rules with `work project rules-set <name> --yes --text <rules>`; read it with `work project rules <name>`. The session contract instructs each pass to read a snapshot and block that project's pass if business-data policy refuses the read. Replacing or clearing rules needs confirmation; an update during a pass appears on the next read. A rules line `post_blockers: true` lets a project session draft an outside blocker post for the owner to send; the session never posts it. Project matching for notifications uses an explicit project, an exact item source, an unambiguous repository source on its configured GitHub host, or configured project-priority patterns. It cannot identify an unassociated event, or stop independent activity outside careerbrew.
- Each event is stored once by id, in two files: the original (encrypted, kept `feed_keep_days`, default 30) and the analysis (who acted, triage, personal flag, the deciding rule).
- Triage by rule: **act** (a DM or mention, a review requested from you (a plugin event of kind `review-request`), a page assigned to you, important or flagged mail), **fyi**, **noise** (bots, no-reply senders), **mine** (your own action). An ask stays open until your later reply or acknowledge in the same thread. An event with no chat thread (a review request on a PR, a mention on a ticket) takes its PR, merge request, issue, or ticket link as the thread, so your later review or comment on that PR or ticket closes the ask (issue #228). Any other link (a doc, a page) is no thread. `careerbrew work feed show [--show] [--open]` counts open asks and how many wait over `feed_ask_overdue_hours` work hours (default 8; only time from `work_start` to `work_end` on `work_days` counts). The web app's Today view lists them, newest first (the 50 newest, then Show all), each linked to its tool, with a Mark personal button ([web.md](web.md)).
- Teammates (issue #180): the teammate feed reads your coworkers' messages, so get company policy approval before you add a teammate. `careerbrew work team add "Sam Lee" --chat U0SAM --login samlee --email sam@example.com` keeps a roster (`work/team.yaml`, encrypted). An event by a teammate (the actor's chat id, login, email, or name) or one whose text names one (a whole-word name, `<@U0SAM>`, `@samlee`) carries `team` in its analysis and is never noise: a rule that would make it noise makes it **fyi** (rule `teammate`), unless that rule names `team` in its `when`. Rules can match `team: true` or `team: false`. Adding or removing a teammate triages the kept events again.
- `careerbrew work team feed [--days 7]` (it reads coworkers' messages and needs company policy approval) lists your teammates' kept events, newest first, with the project each one matches (its notes go to that project's memory file, as `<date> slack: Sam Lee: <title> <link>`) or none, and what each link says; titles and links print only to your terminal or the web app.
- Links: every link in a kept event's text (Slack's `<url|label>` and bare URLs) is in the analysis. `careerbrew work feed links --pending` lists the ones not researched yet (the links only to your terminal or the web app); `careerbrew work feed research <id> <file.json>` stores a one-line summary per link, or `opened: false` with the reason (a sign-in page), and is refused when it misses a link.
- Native feed rules keep the order of your rules and their conditions. Output masks sensitive phrases that span a line break inside a rule. The owner roster takes precedence over matching plugin names. Roster edits write only the owner roster and retriage retained originals. A coverage cycle includes required plugin sources.
- Feed import and transcript import use the native feed store for supported tool replies. The ticket importer accepts Jira offsets such as `+0000`. An analyzer response with invalid fields is rejected before the event is changed. Feed import, transcript import and research accept paths under `~/`. A first coverage cycle can name its required sources with `--require`.
- If the plugin lock exists and the installed plugin folder is missing, `work feed add`, `work feed pull`, `work review-ask`, and `work promo` hand over to Python before Rust writes any records.
- Your rules run first. Edit them with `careerbrew data edit work/feed-rules.yaml`, then run `careerbrew work feed retriage`. `careerbrew work feed rules` lists the order and an example:

  ```yaml
  rules:
    - {name: alerts, when: {source: slack, channel: 'alerts-*'}, triage: noise}
    - {name: family, when: {text: [dentist, school]}, personal: true}
    - {name: helped, when: {source: slack, actor: me, channel: 'help-*'}, evidence: true}
  ```

  `when` keys: `source`, `kind`, `actor` (me, other, bot), `to_me`, `channel`, `from`, `status`, `importance`, `title`, `origin` (globs), and `text` (words in the original). A rule sets `triage`, `personal`, or `evidence`.
- **Not an ask, done** (issue #185): `careerbrew work feed mark <id> not-ask` (it never asked you) or `done` (handled elsewhere) closes an open ask; `ask` opens it again. Today's open asks have Not an ask and Done buttons with Undo. Three not-ask marks (or dismissed ask notifications) from one channel or sender propose an inbox suggestion to add a `triage: fyi` rule there; three personal marks from one place propose a `personal: true` rule. Accept writes the rule to `work/feed-rules.yaml` and triages the feed again.
- **Personal**: a private Outlook or ICS entry, a rule, or `careerbrew work feed mark <id> personal` (your mark wins; `work` undoes it). A personal event never becomes evidence, never enters the day log or a project's memory file, and never reaches the PM update. Your rules and marks also cover the same meeting in the day calendar and the same Slack message as recognition. Private calendar entries still block time in the planner.
- **Launches and check-ins** (issue #239): the analysis of your own channel post keeps one word, `signal`: `launch` when the post announces something ("launched", "announcing", "now live", "rolled out", "released") or is pinned, `check-in` when it is your reply in a channel thread that did not ask you. Never the text. The PM update puts a launch first on its project's line, with its link ("launched ([announced in #billing-news](...))"), and names your check-ins ("checked in on [#billing-initiative](...)"). A plugin's events get the same word. Run `careerbrew work feed retriage` to add it to kept events.
- **Your actions as evidence**: pages you acknowledged or resolved, and anything your rule marks `evidence`, go to work evidence on the next `work collect` or watcher cycle.

### Secure access on corporate machines

- **No token in any file.** `careerbrew connect` asks for the token with a hidden prompt and saves it to the macOS Keychain. Config stores only `keychain:careerbrew.<tool>`. Alternatives: `--ref op://Vault/Item/field` (1Password CLI) or `--ref env:NAME` (a secret manager that exports env).
- **A literal token is refused** in config, and a token piped over stdin is refused (it would land in shell history or an agent transcript).
- **Company policy** in the corporate plugin narrows what is allowed:

  ```yaml
  policy:
    allowed_connectors: [github, jira]          # others refuse to run, and `connect` refuses them first
    allowed_hosts: [github.example.com, jira.example.com]   # every work-tool request is host-checked; a project `url` source on another host is a reference you read
    secret_backends: [op]                       # e.g. the company mandates 1Password
    allowed_routes: [local]                     # careerbrew itself sends work data to no hosted LLM
    export_to_personal: none                    # ignored since ADR 0007: careerbrew never copies corporate data to your personal machine
    agent_may_read_business: false
  ```

  With several plugins, the strictest value wins.
- `careerbrew connectors list` shows each connector, its secret backend, and whether policy allows it.

## Corporate and personal machines

Set the role once per data folder: `careerbrew machine set corporate` or `careerbrew machine set personal`. The role lives in the data folder (`machine.yaml`), so a second data folder on the same machine needs its own setting. A corporate plugin's `detect` signals (env vars, or paths such as an MDM profile folder) make `careerbrew machine show` suggest the role.

| | Personal machine | Corporate machine |
|---|---|---|
| Job hunt (`jobs`, `drill`) | yes | **blocked**: job-hunt data never sits on employer hardware |
| Work mode, connectors | yes (from synced data) | yes |
| Example job files from `init` | created | skipped; `machine set corporate` removes untouched ones and refuses if real job-hunt data exists |
| Profile on this machine | full | keep it to `name`, `employer`, `sensitive` (fields that feed redaction) |

### Working together

1. On one machine: `careerbrew pair init`. It prints the key once (to a real terminal only; piped output gets a file path instead). Store the key in your password manager.
2. On the other machine: `careerbrew pair join` (hidden prompt).
3. Corporate → personal: nothing moves. `sync export` refuses on a corporate machine, and a personal machine refuses a corporate bundle ([ADR 0007](decisions/0007-corporate-data-stays-local.md)).
4. Personal → corporate: only settings (ladder choice, target level). A corporate machine refuses any bundle carrying other data.

Bundles are encrypted with the pairing key (Fernet). A changed file or a wrong key fails to import. There is no server and no network sync, so nothing leaves the two machines except the file you move.

## Job platforms (career-ops)

careerbrew no longer reads job boards itself (owner decision 2026-12-03). career-ops scans the boards, filters by your profile and scores each job; careerbrew reads its evaluation reports from `<data root>/career-ops/reports/` and builds the season strategy and the Command center from them ([`career-ops.md`](career-ops.md)). Run `careerbrew ops run scan` to scan, and `careerbrew ops mode oferta` for the evaluation mode.

### levels.fyi

careerbrew reads levels.fyi only through its official free MCP ([levels.fyi/mcp](https://www.levels.fyi/mcp/)), never the website (it refuses scripts, and scraping is not allowed). Pay bands are a careerbrew extra on career-ops's offer modes (`oferta`, `offer-prep`); career-ops has no levels.fyi data.

- **Pay bands**: `careerbrew jobs levels <company>...` fetches each company's level pay (`get-salaries-by-company-level`, five companies a call, cached 7 days; `--no-cache` asks again) into `jobs/pay-bands.json`, and prints each level's median yearly total pay in USD. With no company it shows the saved bands and calls nothing. `--location` and `--family` take levels.fyi slugs (default `united-states`, `software-engineer`).
- **Sign-in**: levels.fyi answers level pay only for a signed-in user. Sign in with your own free account, store your access token with `careerbrew secret set levels-fyi` (the macOS Keychain); `--token` takes another secret reference. The token lasts one hour; a refusal says to sign in again. careerbrew ships no shared token and has no sign-in command yet (issue #414).
- **Limits**: one process waits at least 60/18 s between calls (levels.fyi allows 20 a minute); a call times out after 30 s. Code calls only read tools (`levels.ALLOWED_TOOLS`).

- **Agents**: the `levels` MCP server is declared in `Agentfile.yaml` (`agentbrew sync` registers it). Without agentbrew: `claude mcp add --transport http levels https://mcp.levels.fyi/`. The job-hunt and interview-coach skills say when to use it.
- **Terms**: its consent screen grants free access for *your own personal, non-commercial use*. Each user signs in with their own account; never share a token.

## LinkedIn

- Saved jobs and job alerts: career-ops reads them; careerbrew no longer imports the LinkedIn export.
- `careerbrew mail scan` counts LinkedIn job-alert and application emails, and saves nothing from them.
- Read-only LinkedIn browsing (US-128, [decision 0011](decisions/0011-linkedin-read-only-browser.md)): the `careerbrew-linkedin` MCP server (`careerbrew-native linkedin-mcp serve`, registered in `Agentfile.yaml`) runs the pinned [linkedin-mcp-server](https://github.com/stickerdaniel/linkedin-mcp-server) `4.31.0` in a browser profile of its own, `~/.local/share/careerbrew/linkedin-browser/profile`. Sign in there once: `"$(careerbrew where)/target/release/careerbrew-native" linkedin-mcp login` (with no built program, build it first, which needs Rust ([INSTALL.md](../INSTALL.md) step 4): `"$(careerbrew where)/scripts/build-native.sh"`). If the program is missing or too old, the server entry exits 127 with a build command on standard error. Skill: `careerbrew-linkedin-search`.
  - Allowed (read only): `search_jobs`, `get_job_details`, `get_saved_jobs`, `get_job_apply_url`, `get_company_profile`, `search_companies`, `get_person_profile`, `get_my_profile`, `search_people`, `get_session_status`, `close_session`. Each carries `readOnlyHint` in the pinned release (`tests/fixtures/linkedin/tools-list-4.31.0.json`).
  - Refused: `send_message`, `reply_to_conversation`, `connect_with_person`, `submit_easy_apply`, `save_job`, `dismiss_job`, `archive_conversation`, `get_easy_apply_form`, the conversation readers `get_inbox`, `get_conversation` and `search_conversations` (they open inbox rows, and LinkedIn marks an opened row as read; issue #679), and every tool not on the allowlist (hidden from the list too). careerbrew drafts; you send.
  - It never imports cookies from your normal browser (`--no-auto-import` is always passed). It turns off the upstream's remote tool catalog and update check (`LINKEDIN_MCP_REMOTE_TOOLS=off`, `LINKEDIN_MCP_CHECK_FOR_UPDATES=off`), so the upstream sends no machine details to a third-party host or to PyPI. Tool calls are at least 3 s apart, the browser closes after 5 idle minutes, and it runs only while an agent session runs it. On a corporate-role machine the proxy answers discovery locally with an empty tool list.
  - If the LinkedIn server stops mid-session, every call it still owed gets an error reply and the proxy exits; start a new agent session to reconnect. At session end, a server that ignores SIGTERM for 10 s is killed with its whole process group (the browser too), and the message names no command line or profile path. `CAREERBREW_LINKEDIN_STOP_WAIT` (seconds) can only shorten these waits. A launcher that ends while its child keeps the output open sends no end of output: the built program waits 10 s, ends the process group and answers what is owed. The proxy reads the machine's role from the data folder (`CAREERBREW_HOME`, else `private/`); when that folder is not there, `serve`, `login` and `status` start nothing and exit 2.
  - `careerbrew-native linkedin-mcp tools` prints the pin and both lists; `status` checks the sign-in.

## Mail (read-only metadata)

| Provider | Setup | Secret |
|---|---|---|
| Outlook / Microsoft 365 | Run [`careerbrew connect outlook`](#outlook-sign-in). The connector adds the inbox automatically. | Device sign-in with automatic refresh |
| Fastmail | JMAP with a read-only API token (Fastmail API tokens are for your own personal use; an app for other people must use OAuth) | `keychain:careerbrew.fastmail` |
| Proton Mail | Proton Mail Bridge IMAP on `127.0.0.1:1143` (paid plan) | `keychain:careerbrew.proton-bridge` |

Add Fastmail and Proton to `private/mail.yaml` using `profile/examples/mail.yaml`. If you already use the legacy Outlook entry with `keychain:careerbrew.graph`, connect the same mailbox with `careerbrew connect outlook`. When the Graph endpoint matches, the scan uses the device sign-in for that entry and keeps your `me` filter. Use separate secret references for any other Graph mailboxes. A static access token can expire in about an hour. If Graph rejects one with HTTP 401, the scan tells you to run `careerbrew connect outlook`.

The scan and watcher read the Outlook inbox and the Fastmail mailbox with the inbox role. A missing inbox is an account error. IMAP defaults to INBOX. To ignore your own incoming copies, list your addresses in each account's `me` field, for example `me: [me@example.com]`. The scan recognizes “interviews”, “interviewing”, recruiter calls and job offers. “Offer”, “availability”, “recruiter” and “next steps” alone do not trigger an alert.

Outlook and Fastmail scans read up to five pages of 100 messages per account. A service can return fewer messages per page. IMAP reads up to the newest 200 matching messages. If more mail remains in the window, the summary marks the scan as partial and prints `(cut at N)` beside each affected account. The cutoff counts messages before the scan removes your own copies.

`mail scan` can read IMAP and Graph accounts in the same scan. The IMAP
session opens the mailbox read-only. `mail scan` reads only the message id,
sender, subject, and date. The work feed's Outlook reader also reads recipients, importance, flag, conversation id, and the message link. Bodies are never fetched (`BODY.PEEK[HEADER.FIELDS ...]` on IMAP). Mail is never sent. A message with no subject, sender, or date (JMAP and Graph send `null`) reads as empty text and counts as `other`; it never stops the scan or hides another account (issue #801). Accounts carry `machine: personal | corporate | any`; a corporate-role machine reads only corporate/any accounts and never processes job-hunt mail.

## Calendar and the day

`private/day/calendars.yaml` (shape: `profile/examples/day/calendars.yaml`): Outlook via Graph `calendarView` (`Calendars.ReadBasic`), and any private ICS link (Google, Fastmail, Proton, iCloud). ICS links are secrets: a literal link is refused. An `outlook` connector (`careerbrew connect outlook`) adds its calendar automatically; the same token listed here is not read twice.

PM content (issue #336): GitHub/gh draft and state fields survive collection through the watcher and day's results; a metadata-only state change replaces the same result id. A closed PR without explicit merge evidence is not tagged as a delivery. Generated drafts drop explicit no-action status checks and mark source-proven draft work `In draft`. Source-proven open PRs stay `Open PR`; a closed PR without merge evidence says `merge not confirmed`. `day send` reports `no-action` and `draft-state` checks without changing the owner's text, including `--text` overrides. A line whose only action is shared, posted or sent gets the `shared-only` hint (issue #53). From the standup board saved that day, `standup-left-out` names your own item that the text leaves out, and `vague-tomorrow` names a next item made of filler words only. With `pm_standup_draft` on (off by default), the draft has one line per own project or item, by `project_priority` and then board order; an item with no recorded work gets a first-person status line (issue #44). An item is yours by the same owner comparison as in the standup report, and a made line drops ticket keys and PR numbers, so `day send` accepts it. Restricted agent output carries check counts and names only. Discussion, hiring outcomes, lasting unblocks, and short Tomorrow deliverables follow the [work-companion rules](../skills/careerbrew-work-companion/SKILL.md#pm-content-rules-issue-336); missing source facts are never invented.

Meetings you led (issue #239): a meeting you organized (Graph `isOrganizer`; for ICS, an `ORGANIZER` that is one of the calendar's `me` addresses: `{kind: ics, path: ..., me: [you@example.com]}`) that is not one occurrence of a series and is not a standup is named on its project's PM update line ("led billing planning"); every other meeting is counted. The meeting's goal and outcome are not read yet: no meeting-notes source exists (task `pm-meeting-outcome`).

| Command | What it does |
|---|---|
| `careerbrew day plan` | time-blocks today from free slots, ranked tasks, calibration, and carry-over |
| `careerbrew day next` | the best next step right now, and why |
| `careerbrew day watch on/off/pause/resume/status` | the background watcher (ADR 0005); `on` starts its loop in `careerbrew-native` when the binary is built, and `logs/watcher.log` names the steps a turn still runs in Python. Before you go back to an older build, run `careerbrew day watch off`; after it, `careerbrew day watch on`. A control signals only the pid in `day/watch.loop.lock`, while the live loop holds it (#1498). A watcher from an older build has no such file and gets no signal: it reads the new state at its next check, up to 30 minutes later, so `off` can report it still running. `off`, `pause`, `resume` and `reload` run in `careerbrew-native` too (#2345). If that path is a folder, `on` and each of these controls stop before they write. The check and the signal are two steps and macOS has no pidfd, so a loop that dies between them could in theory leave its pid to another process |
| `careerbrew day watch once` | runs one cycle now, with no plan or next-step notice. Quiet homes, including those with terms-only plugins, use the native cycle |
| `careerbrew day results [--show]` | the results-of-the-day list; `--show` displays times in your configured time zone, oldest first, with a blank time for an undated result |

When a native loop pass starts during wrap-up and reminders are off, quiet, or unavailable, it requests the session wraps and saves the next-day handoff once. After a saved wrap, the pass can also end the day and stop its own loop. Configured desktop reminders and other running services use the legacy path.

The watcher reads evidence sources (git, gh, plugin connectors), calendars, and mail. Calendars and mail run at most every 15 minutes. On a personal machine, interview emails go into today's results; on a corporate machine no job-hunt mail is kept. It runs only inside work hours (`work_start`/`work_end` in settings.yaml), backs off from 5 to 30 minutes when nothing changes, runs at nice 10, and logs CPU and memory per cycle. A `work_start` or `work_end` that is no time (such as `9am`) stops every loop turn that checks the work hours: `logs/watcher.log` names it. A watcher started with `--interval`, and `day watch once`, check no hours. `day watch on` writes nothing beside a `day/watch.json` it cannot use. For a file that opens but holds no readable state, it says to delete the file. For a file with no read permission, or sealed under another or a missing key, it reports that error and never says to delete the file.

Manual scans and the watcher share one inbox row per message id. The follow-up rate counts each id once, even in older files. A message already recorded by a scan or a previous day does not create a new result or alert.

The first watcher check reads one day. Later checks round the time since the last successful check up to whole days, up to 14. If one account fails or reaches a cutoff, the watcher saves the interview mail it read and retries the incomplete interval after the usual 15-minute delay. For longer breaks use `careerbrew mail scan --days N`. That command shows the cutoff for each affected account.

Notifications (redacted; `CAREERBREW_NOTIFY=off` silences them):
- once each morning: "Today's plan is ready: N task(s) around M meeting(s)";
- a new interview email (count only, no subject);
- a changed next-task suggestion, including an open prep gate that fits before the next meeting. The gate alert omits the project title. Gate suggestions stay out of the task completion rate.
- opt-in (`careerbrew config set notify_events true`): important new events from the work feed and the inbox, with what happened, why it matters, and the next step. See [Notifications](#notifications-about-important-new-events).

### Notifications about important new events

Off until you turn them on: `careerbrew config set notify_events true` (or Turn on in the web app's Notifications view). After each watcher cycle, `careerbrew notify check` runs; you can run it yourself too.

The native notification check uses the saved queue and open feed asks. Notification status, listing, and checks read the installed team's priority settings when the user has no override. If the queue cannot be read safely, `notify act` stops before it writes. Restore a readable copy of `day/notifications.json` from your backup before retrying. Dismissing a goal notification records the decision in the inbox too.

If a detached notifier stops before confirming launch, Notifications says “delivery not confirmed.” The item stays open and is not automatically sent again, because it may already have appeared. Review the item there; snooze it to request a later retry, or mark it read or dismiss it.

If you click **Open** on an alerter pop-up, or click a terminal-notifier pop-up, and the web app cannot open, a second pop-up says so and gives the retry command, `careerbrew notify open <id>`. The notification stays in the list and is marked read. One exception: a terminal-notifier click that finds a damaged `day/web.json` leaves it unread. The pop-up for a failed reminder click names no saved notification, because a reminder is not in the list. A second click on the same notification replaces that pop-up; another notification gets its own. The same command typed in a terminal prints the error and shows no pop-up. A terminal-notifier pop-up that was shown before this change still fails without a message.

| Priority | What |
|---|---|
| 5 | a page assigned to you that nobody has acknowledged |
| 4 | a direct message, a review requested from you |
| 3 | a mention, important or flagged mail, a page you acknowledged that is still open, an inbox suggestion (an agent's task, a plugin's suggestion, a new goal) |
| 2 | another ask your own rule marks `act`; a task that looks done; a new project source |

An item that belongs to your rank-1 project in `project_priority` gets +1. Only open asks (unanswered, not personal) and open suggestions count, and only for a day after they arrive.

| Setting | Default | What it does |
|---|---|---|
| `notify_events` | false | turns notifications on |
| `notify_min_priority` | 4 | the lowest priority that notifies |
| `notify_quiet_hours` | 19:00-08:00 | no pop-ups then; held ones arrive in one "While you were away" pop-up after (`none`: no quiet hours) |
| `notify_daily_cap` | 6 | the most pop-ups a day; past it, new ones wait in the web app (0: web app only) |
| `notify_batch_minutes` | 10 | events within this many minutes of the last pop-up arrive together in the next one |
| `notify_snooze_minutes` | 60 | Snooze hides a notification this long |
| `notify_backend` | auto | `auto` picks alerter, then terminal-notifier, then osascript; or name one |

Each pop-up says what happened, why it matters, and the next step, for example "Slack: a direct message asks you. Why: it was sent to you directly and you have not replied. Next: reply in Slack." It names kinds and sources only, never a title, a person, a project or plugin name, or message text: it says "it is on your rank-1 project" and "a plugin suggests something", and the web app names them. One thread is one notification, and so is one PR, merge request, issue, or ticket when the asks on it have no chat thread (`feed.thread_key`, issue #228): a repeat while it is unread is merged; a new ask after you handled it opens it again. Several new ones at once are one pop-up ("3 new for you: 1 page, 1 direct message, 1 review request").

| Notifier | Install | A click |
|---|---|---|
| alerter | `brew install vjeantet/tap/alerter` | buttons: Open, Accept and Dismiss (a suggestion), Snooze; a click on the text opens it |
| terminal-notifier | `brew install terminal-notifier` | opens that notification in the web app |
| osascript (built in) | none | a plain pop-up that does not open careerbrew |

The detached native notifier runs the same click actions as a waiting check. Accept or Dismiss on a suggestion you already decided elsewhere (Today, the CLI) changes nothing and says so. A click runs `careerbrew notify open <id>`: it marks the notification read and opens `#/notifications/<id>` the way `careerbrew open` does, so the token is never in a pop-up or a command line. `scripts/doctor.sh` and `careerbrew notify status` say which notifier this Mac uses. Every notification is also in the web app's Notifications view with the same actions, so nothing needs macOS support. CLI: `careerbrew notify list [--show] [--all]`, `careerbrew notify act <id> read|accept|dismiss|snooze`.

`careerbrew jobs interview-gaps` lists the companies in your pipeline that still lack a sourced interview loop, best first, so the company-research skill covers every job you actually pursue.

## Project memory sync (both ways)

A project's memory file (`work project memory <name> <path>`, or `--memory` on add) and the project stay in sync. The watcher does it each cycle; `careerbrew work project sync` does it now. `careerbrew config set project_memory_sync false` turns both directions off.

Project source refs are normalized when added: Jira browse links become ticket keys, repository tree links become `owner/repo`, and Slack channel ids with a leading `#` lose that prefix (channel names keep it). Refresh and `work project sync` repair old raw refs and merge duplicates. Checking, comparing and changing a source's reference or unreadable status use the same kind-aware identity, so an original local path alias remains usable after its path is resolved. A saved absolute document path also matches its original directory-symlink alias when only the target file is missing; this lookup adds no source and does not read the missing document. An explicit reference-only choice is kept. Reference-only conversation pointers keep their exact thread URL; tracker keys still normalize. A link whose detected kind differs from the requested kind is refused with the correct kind; an explicit `url` remains a URL.

A GitHub PR or issue link tracks that one item as a `url` source. Absorb and live-link research read only that item's title and state through the matching GitHub connector; it does not add the whole repository. Repository links still track repository activity. Existing sources that already lost their item URL cannot be reconstructed: remove the unintended repo source and absorb each original item link again.

**Memory file → project.** The watcher hashes each memory file's text every cycle. Only a new hash (the content changed, whatever the mtime says) makes it read the file:

| In the memory file | Becomes |
|---|---|
| a link: Jira `/browse/KEY-1`, GitHub, Google Docs, Slack archive, any other page | a `tracker`, `repo`, `doc`, `chat`, or `url` source (the same reader as `work project absorb`); a link that opens a sign-in page is a reference |
| `trackers: PROJ-7, PROJ-8` | tracker sources |
| a ticket key whose prefix the project already tracks (`PROJ-44 is blocked`) | a tracker source; other ticket-shaped words (`UTF-8`) are skipped |
| `channels: #eng-billing` | a chat source |
| `links: search, ledger` | links to those projects (an unknown name is skipped) |
| `status: one line` (the last one wins) | the status of the project's memory source, which is stamped checked |

More than 20 new refs in one change: the rest are proposed (`work project show`). Lines careerbrew wrote itself (these notes, absorb, checkup research) are never read back: every write records them, also while the sync is off, and checkup research never copies a memory file into itself. In a file from before this sync, only careerbrew's section headers and the bullets in the exact shape it writes count as its own (a tracker's `status: ...; updated ...`, a dated work-tools note); a bullet you or your agent add under one of its sections is read. A write made while the sync is off does not hide an edit you made meanwhile: it is read once the sync is on.

**Work tools → memory file.** After careerbrew collects (the watcher, `work collect`, `work feed pull`, `work feed add`), every work-feed event (Slack, PagerDuty, Outlook mail and meetings, plugin events) and evidence item (Jira, GitHub, gh, git, Zoom, notes) from the last 7 days that matches a project goes into its memory file as one dated line with its link:

```markdown
## 2026-10-21 work tools: 2 new item(s)

- 2026-10-20 jira: PROJ-7: Freeze the billing schema <https://jira.example.com/browse/PROJ-7>
- 2026-10-21 slack: Mention from sam in #eng-billing <https://example.slack.com/archives/C0BILL/p1792594800000300>
```

- A match, strongest first: the exact tracker key; a link source (the repo, the Slack channel, the doc, the page) or a pattern of the project's `project_priority` entry; a tracker key prefix. An item goes to the best-matching project.
- A project with no memory file of its own (a child in an imported tree) uses its nearest parent's, as `work project absorb` does. Its notes go there under their own header, `## 2026-10-21 work tools: 2 new item(s) (project ledger)`. An item that the parent matches too is the parent's note, with no tag.
- Once per file: re-collecting adds nothing; a line already in the file is not added again.
- Never written: personal events (a private entry, a rule, your mark), noise (bots, no-reply senders), and anything into a `MEMORY.md` index. Mark an event personal later and its note is removed: the file keeps its mode, text your agent appends meanwhile is kept, and a file changed any other way is left alone until the next sync.
- Notes are business content in a file your agent reads, so they are written only when business reading is allowed: your terminal or the web app for a command, a plugin policy `agent_may_read_business` for the watcher (the same rule as checkup research). `work project sync` says when it wrote nothing for that reason.

## Project lists from a sheet (import, read-only)

`careerbrew work project import <source> [--dry-run]` adds or updates work projects from a team's goal list or a quarter's cutline.

| Source | How | Sign-in |
|---|---|---|
| CSV file | header row with `name` (required), `title`, `group`, `parent`, `links`, `trackers`; other columns are ignored and named | none |
| JSON file | a list of objects with the same keys, or `{"projects": [...]}`; `links` and `trackers` can be lists | none |
| Google Sheets link | any `https://docs.google.com/spreadsheets/d/<id>/...` link (edit, share, or published); careerbrew reads its CSV export for the same tab (`gid`) | none. Recommended: use File > Download > CSV and import the file. A link works only for a sheet with link sharing on; use one only when the sheet's owner and your company policy allow it |

`links` and `trackers` cells hold several values split by commas, semicolons, `|`, or spaces. Names are lowered with spaces turned into dashes, so `Checkout Analytics` becomes `checkout-analytics`. A parent or link must name a project in the sheet or already tracked. One bad row writes nothing. Re-importing is safe: an empty cell keeps the stored value, trackers are added as `tracker` sources, and no source (or its `checked_at`) is removed.

## LeetCode (opt-in, read-only)

`careerbrew exercises sync --leetcode <username>` reads the recent accepted submissions of a public LeetCode profile through LeetCode's public GraphQL endpoint (no login, no cookies; an unofficial endpoint that LeetCode may change; personal use). Only the ~20 most recent solves are public, so run it now and then; matches accumulate. `careerbrew exercises sync <slug> ...` marks problems solved without any network call. For a full sync of every solved problem (LeetCode shows per-problem history only to the logged-in user), copy the `LEETCODE_SESSION` and `csrftoken` cookies from your browser on leetcode.com into `.env` as `LEETCODE_SESSION` and `LEETCODE_CSRF`; they never leave your machine except to leetcode.com. The cookie expires after a few weeks; refresh it then. The full sync uses an unofficial endpoint with your own session cookie, it may be against the site's terms, it is off by default, and manual marking (`careerbrew exercises sync <slug> ...`) is the safe way.

## Tech Interview Handbook (research source, read-only)

careerbrew tracks how much of the [Tech Interview Handbook](https://github.com/yangshun/tech-interview-handbook) it teaches. Nothing runs at app time; this is a repo research source.

- **License and access terms**: the repository is public under the MIT license (its `LICENSE` at the pinned commit). Reading the tree and the page front matter with a script is allowed. careerbrew stores only ids, paths, URLs and git blob ids, never page text.
- **Pinned source**: `knowledge/research/tech-interview-handbook-manifest.json` lists every Markdown file at one commit. Rebuild it with `cargo xtask handbook generate` to fetch the tree, sidebar and published pages. The optional `GITHUB_TOKEN` goes only to the tree API. `--check` exits 1 when the committed manifest differs from the source. `--ref <sha>` moves the pin.
- **Decisions**: `knowledge/research/tech-interview-handbook-coverage.yaml` gives each file its URL, section, access (`public`, `unlisted`, `repo-only`), an include or exclude decision with a reason, and for included items the consumer skills, the card boundary (`public` deck, `private` owner answers, or `none`) and the coverage level with evidence.
- **Lessons**: Choose [technical rounds](../knowledge/interview/handbook-technical-rounds.md), [algorithms and debugging](../knowledge/interview/handbook-algorithms.md) or [career conversations](../knowledge/interview/handbook-career-conversations.md). Each lesson has a practice prompt and a source link. Personal answers stay in the owner’s private notes. The graded tree exercise is `sum-root-to-leaf-numbers` in the exercise list.
- **Queue practice**: In Library → Interview knowledge, open “How would you test whether a queue preserves arrival order?” in the computer science deck. Trace a removal, an insertion and a refill before revealing the answer.
- **Check**: `cargo xtask handbook` (gate step `handbook`). It compares the two local revision pins without fetching upstream. For covered and partial items, cite a regex that identifies the supporting content, such as a specific rubric criterion. `--gaps` lists the included items careerbrew does not cover yet. When updating the pin, compare IDs and blob IDs against the previous manifest. Review each added or changed page and update its decision and evidence before running the offline gate.

### Native handbook checks (#303)

From the repository root, run `cargo run -p careerbrew-xtask --bin handbook -- --gaps` to audit the pinned coverage and list gaps. Omit `--gaps` for the summary. Evidence must come from visible files inside the repository. The checker rejects symlink paths and private folders. It uses Rust regex syntax.

Use `cargo run -p careerbrew-xtask --bin handbook -- manifest < snapshot.json` for an offline preview. Supply the GitHub tree fields `tree` and `truncated`, the full commit id in `revision`, the sidebar text in `sidebar`, and a `pages` object mapping each guide and blog path to its front matter. The preview prints the existing manifest format. Use the explicit `generate` command above to fetch and write the pin.

- **Hypothesis**: A native checker can preserve handbook coverage failures, gap lists and manifest bytes without reading private files or fetching upstream. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test handbook` on the pinned coverage, synthetic malformed rows, a synthetic tree with guide and blog routes, duplicate IDs and truncated trees.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/check-handbook-coverage.py`, `scripts/gen-handbook-manifest.py` and `tests/unit/test_handbook_coverage.py`. The generator below replaces the last Python entry point.
Resource measurements wait for the hosted migration batch.

### Native handbook generator (#303)

- **Hypothesis**: Rust can regenerate a pinned handbook manifest and detect drift without changing the item metadata or writing during comparison.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --lib handbook` and `heavy-run cargo test --locked -p careerbrew-xtask --test handbook`. Compare saved results, request targets, error paths and file bytes. Count `git ls-files '*.py' | wc -l`.
- **Success**: 100% agreement apart from the generator name and repair instructions, 0 missed rejections, 0 writes in check mode and 491 to 490 Python files from `00a3c0297`.
- **Pivot**: Keep the script for 1 unexpected difference, missed rejection or write during comparison.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998).

The generator uses one HTTP client per invocation. It rejects redirects, truncated trees and responses over 16 MiB. Each request has a 30-second timeout. A failed fetch leaves the committed file intact. The generator writes only manifest metadata after all checks pass. The default coverage audit and the snapshot preview stay offline.

## Notion

careerbrew does not sync with Notion. The `notion-import` skill reads your Notion career pages through the agent's Notion connector, writes a bundle to `<data root>/imports/notion/`, and runs `careerbrew import notion`. Nothing is ever written to Notion. Re-run the skill after you edit Notion; the import replaces what the last import wrote and keeps your practice history. Answer fixes you save in Teach me are reapplied on each import until you edit that card's answer in Notion ([practice.md](practice.md#checking-your-own-cards-in-teach-me)).

| Notion | careerbrew |
|---|---|
| Career pages, How-to guides, job search plan, saved articles | Library view |
| Jobs database | Jobs board in Job hunt; applied, rejected, and hired rows go to the application log (a company leaves the plan for 12 months after a real loop); a job's page notes go to Library (job notes) |
| Flashcards | the `notion` practice deck ([practice.md](practice.md)) |
| My skills | `profile.yaml` skills (added, never overwritten) |
| STAR stories | the interview story bank, readable in Library (interview stories) |
| Past-job 1:1 notes | Library (past job) plus a leadership evidence note; names become leak terms |

## A new job in one command

```bash
careerbrew plugin new "Acme Corp" --connect jira,github,slack --jira-url https://jira.acme.example.com --github-user you
```

It creates a private plugin repo in `~/careerbrew-plugins/careerbrew-acme-corp/` with a ladder to edit, sensitive terms, connectors, and safe policy, installs it, and asks for each token with a hidden prompt. Without a terminal, it prints one `careerbrew secret set careerbrew.p-<hash>.<tool>` command per token.


### Repair an empty GitHub header in Claude

The preflight can offer `careerbrew day start --fix --yes` for an HTTPS GitHub connector whose Authorization header uses an empty or stale launchd `GITHUB_TOKEN`. A different credential may deliberately have narrower access. Use `--yes` only after the owner approves replacing it with the gh login. The Actions view uses its existing confirmation for the same handler. This repair does not start the day. A connector registered in agentbrew must be changed in its source and synced; the repair refuses to edit that generated output. An unreadable ownership registry also blocks the repair. Only a successful launchd probe establishes an empty variable; a failed probe is unknown and cannot authorize a configuration change, even if it prints nothing.

It preserves the real target of a configuration symlink, file permissions and unrelated settings. A second run keeps the file unchanged. The repair rechecks source bytes and metadata before renaming, and stops if they changed. Its lock serializes repairs through this CLI; other client writers do not share that lock. The saved helper uses the resolved native executable and keeps the absolute installed gh entry point, including its stable symlink. For a nonempty value, the repair compares in-memory digests against a successful GitHub CLI lookup with both token environment overrides removed. A matching value or failed lookup leaves the settings alone. The helper fetches the current credential at connection time. Existing helpers and other endpoints keep their current settings.

Reconnect using an exposed host tool, then run `careerbrew day start` to recheck wiring. Verify one read-only GitHub MCP request through that client before calling the connection fixed. The configuration check alone cannot prove live authentication. When the host has no reconnect tool, or the client does not execute the helper, retain the read-only preflight and manual recovery step. Never put a token in chat or a task.

Claude documents [dynamic authentication headers](https://code.claude.com/docs/en/mcp#use-dynamic-headers-for-custom-authentication). This repair targets Claude JSON settings; the native Codex preflight remains read-only.

Native project imports accept paths under `~/` and read shared Sheets through the host and redirect checks. Project explain and PRD outlines list saved sources in the same order as `work project show`. A PRD outline formats a numeric plan slot in dev weeks, as Python does, including slots smaller than 0.0001. Project explain can check a local document reached through a symlink. From the owner terminal, a repository check with `--since` can count new pull requests through the standard GitHub connector.
