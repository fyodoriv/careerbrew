# Corporate plugins

A plugin layers company content on top of careerbrew without putting it in this repo. Name the repo `careerbrew-<org>` and keep it private.

Plugin source files and their Git checkout are plaintext. `plugin new --dir` refuses protected data-root folders before writing. Choose a folder outside the data root, such as the default `~/careerbrew-plugins/`. The folders careerbrew never encrypts (such as `plugins/` and `out/`) are not protected.

`plugin new` adds a plugin beside the installed ones, for example after a job change. It stops when a plugin has the same name or ladder id, and names both plugins and the field. Policies combine as they do for `plugin add`: the stricter value wins.

A scaffold can add connectors to a used home. Connector kinds selected during setup replace the saved entries for those kinds. The scaffold rereads the private connector file after install and keeps entries for all other kinds. Existing evidence files stay in their plugin. The native scaffold checks installed ladder IDs before writing. A conflicting ladder ID stops it with a message; an unsupported ladder declaration hands over to Python.

## Install a signed Git release

Install a release with `careerbrew plugin add https://example.com/demo.git@v1 --signer ~/.config/git/allowed_signers`.
Supply an OpenSSH allowed-signers file or a quoted SSH public key. Obtain it from the plugin publisher through a trusted channel. Use `--allow-exec` only when you trust the plugin's commands.

Careerbrew checks the annotated tag's name and SSH signature before installing files. The private lock records the tag, its Git object ID, the trusted signer input and the signing key's SHA256 fingerprint. `careerbrew plugin list` shows the tag. `careerbrew plugin refresh` verifies it again and refuses a moved tag. Run `careerbrew plugin update demo v2` to select another signed release using the same trust settings.

## Shape

```yaml
# careerbrew-plugin.yaml at the plugin root
name: acme                      # ^[a-z][a-z0-9-]{1,39}$
version: 1.0.0
requires: ">=0.1.0"             # minimum careerbrew version
provides:                       # every path must exist and stay inside the plugin
  ladders: ladders/*.yaml       # promotion ladders (schema: knowledge/ladders/generic-swe.yaml)
  job_sources: job-sources.yaml # still validated, no longer read: career-ops owns job boards (docs/career-ops.md)
  knowledge: knowledge/*.yaml   # extra drill items: {items: [...]} (schema: knowledge/topics.yaml)
  rubrics: rubrics/*.yaml       # extra interview rubrics
  evidence_sources: evidence.yaml  # shared sources only; per-person values (email, user, authors, home paths) fail `machine ready` (move them with `machine split-plugin-evidence`)
  rules: rules.md               # house rules the agent reads
  prompts: prompts/
  skills: skills/
  commands: commands/           # command sources (*.md): agentbrew deploys the exact selection to both agent hosts
  proofs: proofs.yaml           # accomplishment rows for the proof pack (`work linkedin --pack`): see "Proof rows"
  checks: checks.yaml           # recurring checks (`work check list`): see "Recurring checks"
pm_format: pm-format.yaml        # the shape of your team's daily update: see "Daily update format"
sensitive_terms: sensitive-terms.txt   # codenames, customers, people: blocked from every exit
checkup:                        # extra `careerbrew checkup` steps; run only with `plugin add --allow-exec`
  - {name: vpn, run: [scripts/check-vpn.sh]}
connector_defaults:              # fill `careerbrew connect <kind>` flags the user leaves out (flags still win)
  jira: {base_url: https://jira.example.com}
  github: {api: https://github.example.com/api/v3, token_page: https://github.example.com/settings/personal-access-tokens/new}
live:                            # the live feed's company data only (issue #267): see "Live feed sources and roster"
  sources: live/sources.yaml
  team: live/team.yaml
work_steps: [/team-sync, {step: /review-prs, uses: [browser:sso]}]   # /work steps after careerbrew's and the owner's (`work_steps` setting); a name declared earlier keeps its place; fields: "Work steps" below
agent_reads: [slack, gdocs]      # kinds the agent reads with its own tools (what it reads goes to the agent's provider: get employer approval first, see privacy.md): checkup labels these sources "agent reads this"; add `url` for links careerbrew may not fetch (an app behind single sign-on)
detect:
  env: [ACME_SSO_TOKEN]         # `plugin list` shows which signals fire
policy:
  allowed_routes: [local]       # model routes this company allows
  require_encrypted_backup: true
  backup_targets: [~/Backups/careerbrew]
  agent_may_read_business: false   # true only if the company approved your AI provider
  public_metrics: true             # false: every digit and number word is removed from the LinkedIn block and the proof pack; `plugin new` writes false on a corporate machine
  metrics_share: false             # forbid the opt-in weekly metrics file on this machine
  telemetry_sink:                  # send the anonymous usage counts to the company's log system instead of PostHog: see "Company log sink"
    {kind: splunk-hec, url: 'https://splunk.example.com:8088/services/collector/event',
     token: 'keychain:hec-token', index: main, consent: managed}
```

## Company log sink

A plugin can send careerbrew's anonymous usage counts to a Splunk HEC
collector (US-282). Set `policy.telemetry_sink` in the plugin manifest.
The same rules apply to a plugin from a local folder and from a Git source:
an invalid sink stops the install.
The native CLI handles the company send. The Python telemetry path blocks
PostHog while the company sink is configured. Installing the sink ends
any saved PostHog yes. After removal, run `careerbrew telemetry on` to
give PostHog a new yes. Only events and whole weeks after that yes are
eligible.

```yaml
policy:
  allowed_hosts: [splunk.example.com]
  telemetry_sink:
    kind: splunk-hec
    url: https://splunk.example.com:8088/services/collector/event
    token: keychain:hec-token
    consent: ask
    error_logs: false
```

Use the full collector URL and a `keychain:`, `op://`, or `env:` token
reference. The URL must have no user information, query, or fragment.
Plain HTTP is allowed for `127.0.0.1` and `localhost`.
Set `index` and `sourcetype` if your collector needs them. The default
sourcetype is `careerbrew:event`. Only `splunk-hec` accepts collector
settings or `error_logs: true`. Only `splunk-hec` and `file` accept
`consent: managed`. Use `kind: file` for a local file (below),
`kind: posthog` for the default service and `kind: 'off'` to stop sends. Quote `off` so YAML
reads it as a string. A plugin with
`telemetry: false` also stops sends. If two plugins name different sinks,
careerbrew stops sends and names the conflict.

The sink is the only opt-in of a company: `policy.telemetry: true` alone sends
nothing from a corporate machine, and `telemetry`, `public_metrics` and
`metrics_share` stay off there until the company approves each one.
On a corporate machine `careerbrew machine ready` prints one failed row when a
plugin's `allowed_hosts` names a PostHog host; `careerbrew checkup` shows it only
in the readiness count.

`careerbrew telemetry status` names the active host and the plugin that
set it. With `consent: ask`, run `careerbrew telemetry on` to accept that
destination. With `consent: managed`, the first send sets the starting point
and names the plugin. Either mode starts at the current end of the event log
for a new destination or when you turn telemetry back on after opting out.
Repeating `telemetry on` while already on for the same destination keeps
the cursor. `careerbrew telemetry off` and `DO_NOT_TRACK=1` stop
sends. The native program must be built (`scripts/build-native.sh`).

`careerbrew telemetry send --dry-run --json` previews the first batch
without resolving a token or updating telemetry state. A send posts
newline-separated HEC objects with `Authorization: Splunk <token>`.
Each object's `event` contains the event name, allowlisted properties and a
random install ID. The envelope includes the event time in epoch seconds,
`host` and `source` set to `careerbrew`, `sourcetype`, and `index` when set.
`error_logs: true` includes the exception class of a failed web control.

Use the native CLI for `plugin add` and `plugin refresh` with a company
sink. The legacy Python CLI refuses `splunk-hec`, `file` and `off` (#2202).

On a corporate machine, list the collector by its exact host in
`allowed_hosts`, including loopback. The sender checks policy and consent before
each batch, and runs every check again after it resolves the token. It refuses
redirects and PostHog collectors on corporate machines. It reads up to the
newest 2,000 eligible events from the last 30 days, in batches of up to 500.
An HTTP success with HEC code zero advances the cursor. On a refusal, the
sender stops and keeps the unaccepted events queued.
A send refused before it starts, for example to a new destination with no
consent yet, keeps the previous collector's cursor.
A yes that careerbrew saves after a `no` (`telemetry on`, `config set`, the
settings page) moves the cursor to the end of the log, so events from the time
of that `no` are not sent. A `no` typed into `settings.yaml` by hand, quoted or
not, stops this sink too, and each ordinary command that runs while it stands
moves the cursor past the new events. Events logged after
the last such command, or with no command between your two edits, can be sent.
Events logged while the refused collector is named stay queued. They go to the
previous collector when the policy names it again, within the limits of 30 days
and the newest 2,000 events.

### Local file sink

A plugin can have the counts written to one file on the machine instead.
Nothing is sent over the network, and PostHog stays off.
The sink is off until a plugin sets it.

```yaml
policy:
  telemetry_sink:
    kind: file
    path: '~/telemetry/careerbrew.jsonl'
    consent: ask
```

`path` is absolute or starts with `~/`. It ends in `.jsonl` and has no `..`.
Consent, the starting point, the batches, the limits and `telemetry off`
work as for a collector. `telemetry send --dry-run --json` prints the first
batch and writes nothing.

Each event is one JSON line. The line starts with `{"careerbrew":1,` and
holds the event name, the allowlisted properties, the random install ID and
`time` in epoch seconds. No free text is written.

- The file has mode 0600. Missing folders get mode 0700.
- careerbrew opens each parent folder without following links. It refuses a
  link, a file with a second hard link, another owner's file and a file that
  holds anything but does not start as a careerbrew telemetry file. An empty
  file is replaced.
- A new file is written under a hidden temporary name and then renamed. A
  killed process can leave that hidden file behind; delete it.
- It refuses a cloud-synced folder and the careerbrew data folder.
- One writer appends at a time, under a lock on the parent folder.
- At 4 MiB the file is renamed to `<name>.1`. An existing `<name>.1` is never
  replaced: the events stay queued until your collector moves it away.
- A failed write is cut back. A partial last line from an interrupted write
  is removed before the next append.
- The cursor moves only after the whole batch is on disk. A crash in between
  can write some events twice, so count them as delivered at least once.

A nonempty variable in `detect.env` or an existing path in
`detect.paths` suggests the corporate role. An empty path means the current directory.
The check drops repeated separators, trailing slashes and single dots.
It keeps `..` so links still resolve through the filesystem.
The setup check resolves `~` and `~/` against HOME. If HOME is unset,
it uses the account's home. An explicitly empty HOME means the root
directory. A named home such as `~user` uses the account database.
If the account cannot be resolved, the native command returns 64 before
printing a role so Python can handle the error.

## Team settings file

A plugin author can declare `team_settings: teams.yaml` in the manifest. The path must point to a regular file inside the plugin. Each team name maps to setting names and their proposed defaults.

```yaml
team-a:
  work_start: "08:30"
team-b:
  work_start: "10:00"
```

Run `careerbrew settings team team-a` to select a unique team from the installed plugins. For supported workflow settings, core defaults apply first, followed by plugin defaults, the selected team, and personal overrides. Use `careerbrew config unset work_start` to return to the inherited value. A rejected selection preserves the previous team. If several plugins supply defaults, a base plugin applies before its extensions. Unrelated plugins apply in name order.

Supported schedule keys are `work_start`, `work_end`, `work_days`, `work_wrap_minutes`, `standup_time`, `standup_days`, `standup_minutes`, `standup_tz`, and `standup_window`. Teams can also set `standup_me`, `standup_proof_minutes`, `ladder`, `target_level`, `project_priority`, `feed_ask_overdue_hours`, `notify_min_priority`, and `pm_report_title`. Other keys remain owner-controlled. For team-aware plugins these defaults are read at use time. An existing saved value keeps precedence. This includes ladder and level values written during initial setup or by an older plugin. Use `careerbrew config unset ladder` and `careerbrew config unset target_level` to inherit those values.

## Pro data free sample

`knowledge/research/pro-data-sample/` is a small free sample of the maintained "Pro data" (issue #306). It is a normal plugin, so it uses the same path as a company plugin: no code runs, `plugin verify` checks it, `plugin remove` takes it out.

| Part | What it holds |
|---|---|
| `ladders/gitlab-backend.yaml` | one public company ladder (GitLab's Dev framework for backend engineers) mapped to careerbrew's `intermediate`, `senior` and `staff` levels, with the three source pages in its header and a `changelog` line |
| `knowledge/companies/{stripe,gitlab,datadog}.yaml` | three sourced interview loops from `knowledge/research/interview-research.yaml`, each with a dated `changelog` line. A loop equals its base file apart from the changelog: `crates/cbcli/tests/pinned_outputs.rs` fails when they drift |

Install it from the folder with `careerbrew plugin add knowledge/research/pro-data-sample`, or from a signed release tag as in "Install a signed Git release" above. Then `careerbrew config set ladder gitlab-backend` and `careerbrew config set target_level senior` use the ladder. The descriptions paraphrase the public pages. The evidence counts (`expect`) are careerbrew's estimates, not GitLab's.

A changelog line is `{date: YYYY-MM-DD, text: ...}`. Add one each time a loop or ladder changes, so a reader can see what moved and when.

### The waitlist link

`careerbrew config set pro_data_url https://example.com/pro-data` adds one static link to the promotion chart (`careerbrew work promo`) and to the interview guide (`careerbrew interview <company>`). The setting is empty by default, so nothing shows until you set it. The link is plain text in the page: careerbrew makes no network call, sends no event and holds no buyer data. The setting accepts one `http(s)` link with no spaces or quotes (`javascript:` and similar are refused). The native `interview` handler hands the command to Python while the setting is set, because only Python writes the link line.

## Guarantees

| Property | How |
|---|---|
| No code runs on install | install copies files and validates the manifest. A `command` evidence source runs only after `plugin add --allow-exec` |
| Several plugins at once | resource ids are checked; a clash fails with the fix |
| Strictest policy wins | allowed routes and backup targets intersect; booleans that restrict OR together |
| Malformed shapes refused | install refuses a policy list that is not a list of strings, a policy flag that is not `true`/`false`, an unknown or `null` `export_to_personal`, a non-mapping `provides` or `detect`, a `requires` with no ASCII version digits (an unquoted number such as `0.1` is accepted), a `sensitive_terms` path outside the plugin, and a name with a trailing newline. Each message is fixed and never echoes the value |
| Tamper detection | the lock file stores a SHA-256 of the plugin tree; `plugin verify` re-hashes it |
| Commands never clobber | a plugin command never overwrites owner files; removal prunes only its fragment-owned command sources |
| Removal | each JSONL record a plugin source stores carries `origin: plugin:<name>`; `plugin remove --purge-data` deletes those records, the inbox items they made, and derived files (output files at every depth, cached JSON and strategy). It does not delete what you or the live cycle built from them: reply and review drafts, and project updates in `work/projects.yaml`. Delete those by hand, or delete the data folder. The records go first and the plugin lock is saved after them: when a removal stops before the lock is saved, run the same command again. The update of the deployed commands comes after the lock: when only that step fails, the plugin is already removed, so run `careerbrew plugin refresh` |
| No company content in the base repo | `careerbrew privacy scan` runs in the gate with every installed plugin's terms |

Removal keeps output and cache directories. It clears files at every depth in `out/` except inside folders marked by `.git` or `careerbrew-plugin.yaml`. Review any content it says it kept before sharing files. If a link blocks cleanup, inspect it and retry. After an interrupted local replacement, run `careerbrew plugin add <original-folder>` to restore the missing copy.

## Proof rows

Any plugin can add accomplishment rows to the proof pack (US-118). `provides.proofs` names one or more YAML files in the plugin. careerbrew only reads them: no plugin code runs.

```yaml
# proofs.yaml
proofs:
  - title: Cut checkout p99 latency 40%     # required
    impact: fewer abandoned carts          # optional
    metric: p99 latency -40%               # optional; else careerbrew reads the numbers in the title and impact
    at: 2026-10-01                         # optional, YYYY-MM-DD
    tags: [impact]                         # careerbrew's tag words only (impact, design, leadership, ...); other tags are dropped
    ticket: PROJ-123                       # optional; always held back
    links:                                 # proof links
      - https://github.com/example/open-tool/pull/12
      - {url: https://github.com/example/open-tool/pull/30, public: true}
```

`careerbrew work linkedin --pack` reads these rows and the evidence log, then applies the owner's public-facts filter to all of them:

- It keeps numbers, role titles and public product names by default. When any plugin sets `public_metrics: false`, each row's `metric` is empty and About omits "Recent results". The LinkedIn block and proof pack remove digits and standalone number words. A number after a preposition goes with the rest of its clause ("revenue to 1.2 million dollars" becomes "revenue"). A later clause that holds a number is dropped whole.
- Standalone number words include zero, one, two, three, four, five, six, seven, eight, nine, ten, eleven, twelve, thirteen, fourteen, fifteen, sixteen, seventeen, eighteen, nineteen, twenty, thirty, forty, fifty, sixty, seventy, eighty, ninety, hundred(s), thousand(s), million(s), billion(s), trillion(s), dozen(s), half.
- Headcount words include two, three, four, five, six, seven, eight, nine, ten, eleven, twelve, thirteen, fourteen, fifteen, sixteen, seventeen, eighteen, nineteen, twenty, thirty, forty, fifty, sixty, seventy, eighty, ninety, dozen, hundred.
- A hyphenated headcount starts with digits or a headcount word. A multiple of ten from twenty through ninety can take a hyphen and one through nine, as in "twenty-one-person team". A hyphen must then join it to person, people, member, engineer, developer, designer, manager, analyst, scientist, researcher, tester, writer or strong. Plurals count too. Counts such as "five-hundred" and ranges such as "five-to-ten-person" also qualify. The same range rule applies before "-strong" and "-team", including ranges joined by a hyphen, “to” or an en dash. The public filter removes the whole compound when it contains digits, so "10-engineer-team lead" becomes "lead". When a further hyphen joins "strong" or "team" to a spelled-out headcount, only the count and its hyphen go. "Ten-engineer-team" becomes "engineer-team". Other endings such as "two-person-review gate" stay whole. Surrounding words do not affect this rule. Both "five-designer team" and "five-designer engineering team" lose the count. "Zero-trust team", "two-way group messaging", "one-click", "two-week team offsite", "three-step group review" and "first-class" stay.
- It drops internal project names (your sensitive terms and every plugin's `sensitive_terms`), ticket keys, internal URLs and private repo names.
- A link stays only when it is an https link on `github.com` or `gitlab.com` and its `owner/repo` is in `public_repos` in your `profile.yaml`, or the plugin marks it `public: true`. A leak check runs on it either way. The page shows the link without its query and fragment, and a link with login details (`user:password@`) is held back.
- Each dropped item shows on the page as "held back: internal", with no text. A row that is not a mapping with a `title` is skipped and counted as a blocker. A file that is not valid YAML is skipped and counted the same way.
- Common YAML shapes are read as you meant them: an unquoted `at: 2026-10-01` (a date) and a quoted one sort together, `impact: 40` counts as text, an empty `tags:` means no tags, and a tag that is not text is dropped. A link that is not a valid URL is held back. A row whose `at` or `impact` is a list or a mapping is skipped and counted.
- The proof pack shows valid dates and timestamps as calendar days. A missing or invalid date leaves the Day cell blank. The final leak check includes the displayed days.
- `--since` takes a date as YYYY-MM-DD; any other text is refused.

## Recurring checks

A plugin can ship the checks its team runs every week (US-138). `provides.checks` names one or more YAML files. They are data only: careerbrew never starts a command from them.

```yaml
# checks.yaml
checks:
  - name: parity check                     # required
    every: 1w                              # required: a number and d, w, m or y
    about: compare the two totals          # optional
    link: https://example.com/parity       # optional
    project: checkout                      # optional
    last_known: {at: 2026-10-02, result: 2 gaps, evidence: doc 4}  # optional; real history, never an invented day
```

An entry with any other key is skipped and counted. `last_known` counts only until your first `careerbrew work check done`. Your own `work check add` with the same name wins over the plugin's fields.

## Live feed sources and roster

Required live-source names also apply to explicit direct batches. A producer
must cover those names and `feed_tool_sources`, then complete `work feed cycle`.
An optional adapter remains optional unless its canonical name is separately
declared by the tool map. See [coverage and source health](integrations.md#direct-coverage-and-source-health).
No plugin field starts a second health poller or renews acquisition on a GET.

The live feed (`careerbrew work live`, [integrations.md](integrations.md#work-feed)) is generic: the cycle, cursors, required sources, triage, verdicts, PM draft rules, and the cycle lock live in careerbrew. A plugin adds only its company data, in two files named under `live:` in its manifest (each must be a file inside the plugin):

```yaml
# live/sources.yaml: the plugin's sources; one the owner sets with the same name wins
sources:
  - name: chat                 # the feed source name: short, lowercase
    kind: chat                 # chat | tickets | code | mail | calendar | paging
    required: true             # missing, invalid or stale acquisition fails (not_stored)
    adapter: file              # the agent saves the tool's raw reply to inbox each cycle
    inbox: ~/live/chat.json
    max_age_minutes: 15        # optional integer 1..10080; fallback: live_source_max_age_minutes (15)
    pull: {hosts: [chat.example.com], channels: [team-x]}   # what the agent pulls; shown only where business data may show
  - name: pages
    kind: paging
    adapter: connector         # a configured connector: careerbrew connect pagerduty
    connector: pagerduty       # reads with the connector's own config; `pull` and the cursor guide only an agent's file pulls
```

```yaml
# live/team.yaml: the roster, same fields as work/team.yaml. A chat id here makes the feed read that coworker's messages; it needs company policy approval.
team:
  - {name: Sam Lee, chat: U0SAM, login: samlee, email: sam@example.com}
```

- The roster is a plaintext plugin file (in the plugin's source and in its installed copy), not an encrypted data record. Add it only when company policy allows a shared file with teammates' names, chat ids, logins, and emails.
- The plugin's roster joins the owner's for triage (`team.roster()`); a name on the owner's roster wins, and `work team add|remove` change only the owner's file.
- Events a plugin source stores carry `origin: plugin:<name>`, so `plugin remove --purge-data` deletes them.
- Test it with no plugin first: `careerbrew work live start --sources <file.yaml>` takes the same source shape (`tests/fixtures/live/sources.yaml`).

A file source validates its current reply on every cycle. An unchanged valid reply
remains healthy at acquisition age <= `max_age_minutes`. It is not a new pull
or store. Acquisition uses file modification time, never event time or poll
time. The settings-table fallback is `live_source_max_age_minutes` (15).
YAML booleans, floats, strings and values outside 1..10080 are refused.
Keep required sources required. Missing, unreadable, malformed, unusable, future
or clock-unknown input cannot use a previous good receipt. Payload validation
uses its actual parse/adapter-return time. All required acquisition is checked
again after cycle postprocessing, so a reply that expires during the cycle
fails. `validated_at` and final health `checked_at` name these distinct instants. A connector needs
a successful invocation each cycle. Optional problems appear in `degraded`
without failing required coverage. Owner source names still win over plugins.

## Reply drafts a plugin step writes

A plugin step that writes chat reply drafts uses careerbrew's draft rules instead of its own (issue #269, US-98). It runs `careerbrew draft fit` on the thread's newest state, then saves with `careerbrew draft replace`, or reads its chat tool's draft back and runs `careerbrew draft check`. Python plugin code that calls `careerbrew.work.drafts.replace(target, text, backend)` (a backend of three calls: `clear`, `save`, `read`) stops working when the package goes; use the two commands. The step declares `uses: slack-draft:<target>` so the runner keeps two writers of one target in different stages (issue #258).

## Run history of a plugin checkup

A plugin command reads and records its last checkup with the installed native launcher:

```sh
careerbrew checkup-runs last <name> [repo ...]
careerbrew checkup-runs record <name> <green|degraded|blocked> [repo ...]
```

When migrating a plugin, change both calls together. Keep the same name,
repository arguments and state folder so the first native lookup sees the last
result. Run the lookup before the checks. Record the final result once, even
when a check fails. This example runs from the plugin checkout.

```sh
careerbrew checkup-runs last demo .
# Run the checks and set result to green, degraded or blocked.
careerbrew checkup-runs record demo "$result" .
```

It works from any folder and needs neither Python nor cargo to run.
Both commands resolve repository arguments from the caller’s folder and collapse `..` before invoking Git. For example, `scratch/../nested` selects `nested` even if `scratch` does not exist.
A repo left out means the folder the command runs in.
The installed command includes history support. No separate build is needed.
If either call reports damaged history, stop and restore the named checkup’s JSON file from backup. Both calls leave damaged files unchanged.

## When Python goes

A plugin may run its own command with a named interpreter.
It may not import `careerbrew`: the Python form goes away with the Python package, planned for 25 January 2027 and no later than 8 February 2027 (#1986).
Call the `careerbrew` command instead.
Plugin code that uses `careerbrew.work.drafts` or `python -m careerbrew.checkup_runs` must move to `careerbrew draft` and `careerbrew checkup-runs`.

`careerbrew plugin list` names each installed plugin file that imports `careerbrew` or runs `python -m careerbrew`, one `python form:` line with the replacement.
`careerbrew checkup` records uses and incomplete reads as failed checks in `out/reports/latest.json`.
Detailed rows appear on stdout only when run pages are off. With run pages on, open the saved report for details.
An unrelated link in an installed tree does not disable a plugin's allowed checkup steps.
Installation still rejects links.
Read the `python inventory v2` line for the number of plugins, files read, files checked by lines and entries skipped.
A missing inventory line means **not checked**. Update the program and run the command again.
With plugins installed, the Python launcher warns if the native program is missing or too old to confirm the check.
`careerbrew plugin list --json` returns the inventory with `version`, `plugins`, `files`, `by_lines`, `binaries`, `caches`, `skipped`, `examples`, `uses`, `complete` and `ready`.
Only a complete scan with no uses reports ready.
Links, unreadable files, text files over 1 MiB and `node_modules` make the check incomplete.
Known binary assets and `__pycache__` directories count separately and do not block readiness.
If the program cannot read plugin metadata or safely hide private terms, the JSON command exits with an error and does not start Python.
Each excluded folder counts once. The first three skipped paths appear in name order. Git metadata is outside the scan.

Checkup also reads the current user's LaunchAgents plist files.
A clean check reports how many files it read when the folder exists. A missing folder adds no row. Linked folders and invalid or linked plist files get a warning.
Jobs, plugin servers, hooks, scripts and instructions share one text check.
It flags module options ending in `m` that name careerbrew, virtual environment launchers and uses through `uv`, `uvx` or `pipx`.
Review each match. A quoted example or a Markdown heading counts because someone may follow it.
A false report stops when you edit or remove the plugin or job that triggered it.
Replace the Python invocation with the installed launcher and reload the job.
Checkup never edits a job or prints its arguments. Plugin inventory readiness covers plugins only.
The check joins backslash continuations and scans each plugin file as a whole. It also checks decoded strings and argument lists in JSON, YAML and TOML.
It skips full-line script and YAML comments and checks shebangs.
An import in text counts too, even inside a quote. You can review the match in a minute.
The check includes aliased imports and calls such as `__import__("careerbrew")`.
After a script runs a path ending in `/activate`, a later `careerbrew` command counts even on another line.
Files checked as plain text alone, including files that fail to parse, count toward `by_lines`.

## Problems a plugin command finds

A plugin slash command that runs a checkup can mirror the last step of `/careerbrew-checkup`. It lists each problem it found, searches the plugin's own tracker for a duplicate first, files the rest there, and reports the ids. A careerbrew problem goes to careerbrew through `/careerbrew-checkup`'s step, whose drafts must pass `careerbrew privacy scan --file` (it blocks every plugin's terms), so company content never reaches this repo.

## Compared with agentbrew team overlays

agentbrew allows one team at a time and trusts its Agentfile. careerbrew allows several plugins and adds hash verification, exec opt-in, policy merging, and data purge. It keeps the same litmus test: a contributor outside the company can clone the base repo and use it fully.

## What careerbrew owns versus agentbrew

- careerbrew owns the user's work record and everything built from it: the day log, the PM update, a standup report, evidence, promotion docs, and the work feed with its web views.
- agentbrew only deploys careerbrew's commands; it never owns them.
- Litmus test: if it reads or writes the user's career data, it is careerbrew.
- So a company's career workflow (its standup format, its PM update rules) goes in the plugin's `commands/` or `skills/`, not in an agentbrew team overlay.

## Work steps

The owner can order a deployed command without giving a plugin access to a host command. For an empty setting, set `work_steps` to a JSON array, for example `careerbrew config set work_steps '[{"step":"/example-check","scope":["example-work"],"after":["/example-prep"]}]'`. `config set` replaces the whole list: read `careerbrew config` first and retain existing entries when adding or updating one. Comma-separated names still work. The web app's Setup → Settings shows a `work_steps` list that holds a mapping as JSON, and its Change field pre-fills that JSON, so you can edit and save it there (issue #860). Plugin steps must be shipped under that plugin's `provides`; they never fall back to host commands. Every long-running step needs a `scope` or `uses` entry when it shares the plan with another long-running step.

With a plugin installed, `careerbrew day check` checks the deployed work command and compares Agentfile steps with the plan. It checks home-relative paths in plugin instructions and step fields. A failed check holds new dispatch and still processes running-step timeouts. It exits nonzero on failure. The owner's terminal shows the missing names and paths. Restricted output shows counts and repair instructions. Move omitted Agentfile steps into the manifest's `work_steps` and refresh the plugin.

A plugin adds `/work` steps under `work_steps:` (issue #257). A step is a name, or a mapping with `step:` and the fields below (issue #258). `careerbrew day run --json` shows `stages` as an earliest-start view. The runner uses `careerbrew day check --json` after each completion to start its `ready` steps without waiting for unrelated stage peers (issue #308). Each step's `ready_when` lists effective `after` dependencies, `scope_free`, `resources_free`, `runs_alone`, and `signin_required`; `why` explains safety waits. A dependency releases on done or blocked, never failed. The ready list is one safe batch: mark its steps running before the next dispatch check.

| Field | What it says | Example |
|---|---|---|
| `step` | the slash command or skill to run | `step: /review-prs` |
| `after` | wait until these steps are done or blocked (a name not in today's plan is ignored) | `after: /step-one` (step two waits for step one) |
| `scope` | A path or service name, or a list of them. Steps with equal or nested paths run in separate stages. For example, `repo` overlaps `[repo/web]` but leaves `repository` free. | `scope: [~/code/<repo>, tickets]` |
| `uses` | named resources the step needs alone: `browser:<name>`, `slack-draft:<target>`, `file:<path>`, `checkout:<path>`; two steps that list the same entry never run at the same time | `uses: [browser:sso, slack-draft:team]` |
| `longRunning` (or `long_running`) | the step never ends (a live feed); it starts after its own dependencies and after finite work that must release its resources, then keeps running | `longRunning: true` |
| `operatorTurn` (or `operator_turn`) | a quick dispatcher run in the main session in the owner's initial turn, after `day start` and before waiting on background results; default timeout 3 minutes; cannot be long-running or depend on background work except `/careerbrew` | `operatorTurn: true` |
| `verify` | a one-line command (run without a shell, in the folder and PATH the runner calls careerbrew from; use `sh -c '...'` for a shell, and a full path for a tool not on PATH) whose exit code proves the step's result (issue #259); the row is `done` only when it exits 0, else `failed` (class `tool`); its output is never read | `verify: careerbrew report latest --run checkup --json` |
| `cycle` | a one-line command (run like `verify`) that the work-day watch loop runs on each pass (`careerbrew day loop pass`, issue #264), with `CAREERBREW_WATCH_PHASE=skip` set, so the step skips its own "watch until cancelled" phase; its output is never read | `cycle: careerbrew report latest --run checkup --json` |
| `review_ask_cycle` | approved command that supplies the midday PR inventory on each watch pass | see the inventory format below |
| `watch` | what re-runs the cycle: `repo:<path>` (a local or remote ref moved), `feed:<source>` (the live feed stored something new from it), `file:<path>` (its size or time changed); without it the cycle runs every pass | `watch: [feed:chat, repo:~/code/<repo>]` |
| `timeout` | whole minutes the step may run (1 to 1440; not for a `longRunning` step, which never times out; default: 3 for operator-turn dispatchers, otherwise the `work_step_timeout` setting, 30); `careerbrew day check` then sets it back for one retry, and marks it `failed` (class `tool`) after the second timeout | `timeout: 45` |
| `teams` | the step runs only when the `selected_team` setting is one of these names; without a team it is skipped | `teams: [<team>]` |
| `oncall` | `true`: the step runs only while you are on call (below) | `oncall: true` |
| `about` | one plain line, at most 15 words, that says what the step does (issue #311); without it, the first sentence of the step file's `description:` is used, including YAML folded descriptions. `careerbrew day run --json` hides non-built-in descriptions when business reading is off; the day page shows them locally. `careerbrew day run` warns about a step with neither | `about: Draft today's standup from yesterday's work` |

A skipped step is not in the plan. `careerbrew day run` shows one line with the reason (`skipped` in `--json`). `careerbrew day loop pass` shows the same line and runs no cycle of that step.

For `oncall`, put one command in `oncall.yaml` in your data folder: `check: <command>`. It runs like `verify`, without a shell. Exit 0 means on call and exit 1 means off call. A missing file, any other exit or a timeout means the schedule could not be read, and the step is skipped with that line. Only you write this file; a plugin cannot set the command. With `check: pagerduty`, careerbrew reads the schedule itself, with your first PagerDuty connector (`careerbrew connect pagerduty`). You are on call when `GET /oncalls` names a schedule for you now; a policy level without a schedule does not count. An environment token is read on every check. For other token sources the answer is kept for 5 minutes in `work/oncall-cache.json`. A failed read is never kept, and the step is skipped with the same line. The answer is used only while the same connector is in place and its files are unchanged; a new token under the same secret name is seen within 5 minutes. Any other value is your own command; if your own program is named `pagerduty`, give its path (`check: ./pagerduty` or an absolute path). The command starts only for a day command that can still run: when careerbrew meets an input it cannot read after the check, the command stops with an error. A step that the gate leaves out is not counted as missing from your Agentfile `workSteps`.

A scheduled `cycle` script can start with this shell guard:

```sh
careerbrew day active || {
  rc=$?
  [ "$rc" -eq 1 ] && exit 0
  exit "$rc"
}
```

The check prints nothing during normal operation. It exits 0 from today's latest
`day start` until 14 hours have elapsed, local midnight arrives, or `day end`
records the end. It exits 1 outside that window. Use
`careerbrew day active --window-hours 8` to select an eight-hour window.
A start without a time zone offset is inactive. A window of zero or fewer hours returns exit code 2.
The guard treats an inactive pass as a successful skip and passes on other errors.

```yaml
work_steps:
  - {step: /feed, longRunning: true}
  - {step: /step-one, scope: repo, uses: ["checkout:~/code/<repo>"]}
  - {step: /step-two, scope: report, after: /step-one}
  - {step: /review, uses: ["browser:sso"]}
  - {step: /drafts, uses: ["browser:sso", "slack-draft:team"]}
```

With careerbrew's `/careerbrew` first, that day runs in 4 stages: `/careerbrew`; `/step-one` and `/review`; `/step-two` and `/drafts`; then `/feed`.

- A step that declares neither `scope` nor `uses` runs alone, in its declared place. A name-only `work_steps` setting entry is such a step, and so is `/careerbrew`, which refreshes what later steps read. Declared before an operator-turn dispatcher, such a step is a start gate: the dispatcher waits for it.
- Operator-turn dispatchers appear in `start_of_day.operator_turn`. Run their quick startup work inline before background waits. This field does not create a host capability: if the available controls refuse dispatch, record the blocker. Add `scope` or `uses` to declare their resources. A failed sign-in puts browser dispatchers in `start_of_day.operator_turn_blocked`: record them blocked with the existing sign-in ask and continue independent work, rather than retrying them from a background-started turn.
- Refused: an unknown field (a typo such as `use:` would drop a lock), an `after` loop, a step `after` a long-running one, and two long-running steps that share a resource.
- One owner per checkout or PR per day: after a step works on one, it records it with `careerbrew day update <step> --handled checkout:<path> --handled pr:<repo>#<number>`. The plan's `handled` lists each item with its step; a later step skips them, and a second step's claim is refused.
- A step that reads project sources runs `after` the step that refreshes them; a refresh skips a source another step checked since the stale list was read.
- Blocked versus failed (issue #259): `blocked` waits on the owner, so `careerbrew day update <step> --status blocked` needs `--needs-you "<the ask>"`; `failed` means something broke, so it needs `--error-class env|auth|network|conflict|tool`. Each such row gets a generic `next` action in `careerbrew day run --json`.
- Timing (issue #263): a row's change to done, blocked, or failed stamps `ended` and `seconds` (from `started`); a new start clears them. The day's final status and duration per step go to `day/work-history.json`, and a finished step that took more than `work_slow_percent` (200) percent of its median (its done runs on up to 10 earlier days, from 3 of them) is `slow` on the page. `careerbrew day history` reads it.
- Crash safety: the runner marks a row `running` when its step starts, with `started` and `attempt`. A runner that crashes leaves that row; the next `careerbrew day run` shows it `overdue` once past its timeout, and `careerbrew day check` retries or fails it.
- Retry covers a timeout only: a runner or subagent that crashes leaves a `running` row, which times out and gets its one retry. A step that reports `failed` itself stays failed; its `next` says how to run it again.
- Without permission to read business data, an agent running `careerbrew day run --json` sees boolean flags for `verify` and `cycle` and only the kinds of `watch` inputs. A plugin step with a verification command shows `"verify": true` and keeps the command private.
- The watch loop (issue #264): one pass at a time (a second one says `skipped: previous cycle running`), every 1.2 x the median of the last 10 passes, and the pass prints its next re-arm time. A `cycle` runs only for a plugin added with `--allow-exec`, and only when a `watch` input changed since its last good run. Every loop is recorded (the watch loop, a running live feed, and a running day watcher by themselves; a cron, monitor, background agent, or session with `careerbrew day loop add`); `careerbrew day loop end` stops careerbrew's own and exits 0 only when none is left running.
- A `verify` command runs as the owner, and only for a plugin added with `careerbrew plugin add <src> --allow-exec`, like a command evidence source; without it, `day update <step> --status done` is refused and names that fix. Install only plugins you trust. The `work_steps` setting takes names only; a step's `verify` and `timeout` come from a plugin manifest.
- The Rust dispatcher serves supported passes and overdue catch-ups when the live feed is stopped. A self-rearming run checks its inputs and team work hours before each pass. If the next pass needs Python, the run resumes there with its count and shutdown state. The pass saves the cycle results and input digests before the clock check, including on days when clocks change. Running live feeds, approved review inventory, and named-user home paths still use Python.
- Use generic names in a public example; a company's real targets stay in its plugin.

### Start of the day

`careerbrew day start` runs once, before stage 1 (issue #260). `careerbrew day run --json` opens with `start_of_day`: what it refreshes and what it found today.

- Refresh: it fast-forwards careerbrew's own checkout (when the `work_checkouts` setting lists `careerbrew`, the default) and each other path in that setting, each plugin's source folder, each `checkout:<path>` a step `uses`, and the git checkout each step's file resolves to (a managed clone, say). Fast-forward only, after a fetch, so `behind` is real even for a dirty checkout. A checkout with local changes moves only when git accepts it (the upstream commits miss every edited file) and reads `fast-forwarded (local changes kept)`; when they would overwrite an edit it reads `local changes`. A checkout with local commits, a diverged branch, no upstream, or a detached HEAD is reported and never touched. After a plugin's folder moves, run `careerbrew plugin refresh` to install it.
- Sources: each step lists its `source` (the checkout and commit its file comes from; for a plugin step, the plugin's folder). Two folders with one remote are both refreshed, but only one is watched (`watch`): the dev checkout before a clone a step links into. The remote URL is never shown.
- Shell traps: the preflight names the shell, the sed flavor, the bash version, `python3`, and the push guard, each with its safe form. Every step reads `skills/careerbrew-work-day/shell-traps.md` first. A step that runs tests names its interpreter: a `verify` that starts with bare `python` or `python3` is refused.
- MCP connectors (macOS, issues #312 and #422): the preflight also reads each MCP server in the agent config (`~/.claude.json`; `CAREERBREW_CLAUDE_CONFIG` overrides) as the desktop app sees it through launchd. A `${VAR}` in a url or header whose launchd value is empty, a localhost url whose port does not answer, or a stdio command missing on the launchd `PATH` gets a row with its fix. For a supported Claude GitHub connector, it also reports when the launchd credential differs from the GitHub CLI credential. The CLI lookup removes `GH_TOKEN` and `GITHUB_TOKEN` from its environment, bounds its output and time, and shows no credential value. A failed lookup cannot establish a mismatch.
- Privacy: an agent (`day run --json`, `day start`) sees careerbrew's own checkout as a path and every other checkout, and each `checkout:` path a step declares, as its label (`plugin:<name>`, `uses:<step>`, `step:<step>`, `setting`), since a folder name may name the company. A plugin-owned step runs only its declared plugin's canonical resource (`path`), not a same-name global skill or legacy mirror. A missing resource returns `source_error`; mark that step failed and repair the source. Private `provides.skills` remain work-step resources on both hosts, not globally installed `$skill` entries. Published repository skills are separately namespaced `careerbrew-*` and deployed through `skillDirectories`. A plugin step's `uses: checkout:<path>` lets careerbrew run `git fetch` and `git merge --ff-only` there, never a plugin command.
- Sign-in: a step that `uses` a `browser:<name>` needs sign-in. The owner's `work_signin_probe` setting is a command whose exit 0 means the shared browser is signed in (run like `verify`: no shell, output never read). When it fails, the day gets one question record. Operator-turn browser dispatchers stay blocked until sign-in succeeds; other browser steps (and steps `after` them) run after independent work. A plugin cannot set the probe: only the owner's setting runs, and the preflight runs fixed commands only.
- Handoff: native `day start` checks recheck commands before it creates the plugins folder or changes the handoff. An unclosed quote hands control to Python before those writes.

### Questions

A step never asks the user itself (issue #261). It saves each question as a record and goes on: `careerbrew day question add <step> "<the ask>" --option <a> --pick <a> --recheck <check>`. Show only what `careerbrew day question due --json` lists at 09:00 and 16:00. It rechecks the questions and drops closed items. A leak is due now and a broken main is due after an hour if still broken.

- A record is `{id, step, text, options, pick, createdAt, recheck}`, kept in the day's status file (encrypted). Open records carry over to the next morning. A blocked row's `--needs-you` and the sign-in ask are records too.
- `recheck`: a command whose exit 0 means still open (no shell, output never read), or an `http(s)://` link. careerbrew reads only a pull request link on the configured GitHub connector (see below). For any other link, an agent checks it and runs `careerbrew day question close <id>`. Empty means it stays open until closed.
- A recheck command runs only on the machine whose command saved the question. A day file that came by sync or import keeps its questions, and their commands stay `unknown`. `day start` and `day end` run each open recheck and close the answered questions. All rechecks of one start or end get 20 seconds; the others stay open as not checked. An approved command stays approved for this data folder, also for a second question with the same command. A person at a terminal may leave the recheck out; an agent may not. `batched_ask_cap: <n>` in `settings.yaml` (off by default) keeps the batched ask at `n` questions: the blocking ones first, then the oldest.
- Native rechecks use Python's command quoting. Inside double quotes, a backslash stays unless it precedes a double quote or another backslash.
- A question raised by a plugin's step (or with `--plugin <name>`) has a plugin recheck: its command runs only when the plugin was added with `--allow-exec`. Otherwise the item stays in the ask as `unknown`, with the fix.
- A work step can set `review_ask_cycle` to an inventory command. It runs only with the step's execution permission. It runs every pass because PR readiness can change without a local file edit. The step's timeout is one shared budget for existing-question rechecks and the inventory. A late recheck answer is discarded and cannot close a question. The inventory command runs in an invocation-owned process group; on timeout or exit, careerbrew kills that group and reaps the direct child. The command must return one JSON object with `complete: true` and a `pull_requests` list. Each row supplies an exact HTTPS PR `url` and boolean facts `owned`, `open`, `draft`, `checks_green`, `mergeable`, `threads_resolved`, `reviewer_requested`, and `review_submitted`. Report complete pages and verified facts only. Careerbrew rejects an incomplete response and skips rows with missing or ineligible facts. It reads up to 256 KiB of JSON, keeps the output out of watch summaries, and stores review questions in the encrypted question records.
- For one GitHub.com repository, `scripts/setup.sh` builds the adapter (or run `cargo build --release --locked -p careerbrew-cli --bin review-github-inventory` in the careerbrew folder). Set the command to `/path/to/careerbrew/target/release/review-github-inventory OWNER/REPO`. A command that still names the retired `scripts/review-github-inventory.py` keeps working: careerbrew runs the native program instead, with the same repository, through `cargo run`. The first pass builds it, within the step's timeout. Use the same account for the GitHub CLI and the connector. The command makes two identical complete traversals, each up to 20 repository pages, within one shared 30-second budget. It skips PRs with incomplete review or thread pages and refuses malformed, repeated, oversized or incomplete pages. Any provider change between the two traversals fails the inventory. Each GitHub CLI request runs in a request-owned process group that is killed and reaped on timeout or exit. Two matching traversals detect changes between reads; they are not an atomic provider snapshot, so a later change can still make an offer stale.
- A plain pull request link on the configured GitHub connector is checked too. The question closes when the PR is merged or closed. It also closes when the ask says `review` or `approve` (not `merge`) and the connector's own user posted that review after the question was added. A failed read keeps the question as `unknown`.
- A review question can use `--recheck 'careerbrew:review-pr https://github.com/example/review-demo/pull/41'`. It uses the configured GitHub connector and the same plugin execution permission. Its HTTP requests use the remaining watch-pass budget and refuse redirects. It closes only after a verified close, merge, reviewer request or submitted review. Missing, partial, timed-out or failed reads leave the question open as `unknown`. A changed question is never closed by a previous result. Generic command rechecks keep their existing exit-code rules.

## Slash commands

A plugin's `commands/` folder is the source of truth for its slash commands, never a hand copy in an agent config folder.

- `plugin add` and `careerbrew plugin refresh` declare the exact installed canonical command files in a private Agentfile under the data root and run agentbrew from that ownership scope. Agentbrew emits both host formats; no second command copy is created.
- To change a command, edit it in the plugin's source, then run `careerbrew plugin refresh`. Agentbrew must support individual command-file sources; missing or failed sync is an error, not success.
- If Agentbrew fails while removing the last command plugin, run `careerbrew plugin refresh` after repairing Agentbrew. Refresh saves the empty command list before retrying sync. An empty list needs no client readiness check.
- Do not edit the installed copy: the next refresh replaces it.
- Every load re-checks the installed manifest with the same rules as `plugin add`. An invalid one stops the command with `installed plugin <name> has an invalid manifest`: run `careerbrew plugin add <its folder>` again, or `careerbrew plugin remove <name>`.
- Do not copy a command by hand into `.claude/commands/`, `~/.claude/commands/`, or another agent's folder. A hand copy drifts from the plugin. One in `.claude/commands/` with the same name also blocks `plugin add`, because careerbrew never overwrites a command it does not own.
- careerbrew's own commands follow the same rule: `commands/` in this repo is the source, and agentbrew deploys it from `Agentfile.yaml`.

## Inbox suggestions

A plugin feed (its skill, slash command, or `checkup` step) proposes something to the owner with `careerbrew day suggest`. It never adds a fake task to get into the inbox.

```bash
careerbrew day suggest --plugin acme --ref doc-7 \
  --what "Review the roadmap doc" --why "the doc changed and names you as a reviewer" \
  --accept "Plans time to review it before Friday" [--task "Review the roadmap doc"] [--link <url>]
careerbrew day suggestions --plugin acme   # id, status (open, accepted, dismissed), ref
```

- The suggestion shows in the inbox at once (Today's "careerbrew suggests" section and `careerbrew day inbox`), with the plugin's own What, Why, and Accept text.
- careerbrew adds what it really changes to the Accept text: with `--task`, Accept adds that task to Week; without it, Accept only records the decision, which the plugin reads back with `day suggestions`.
- `--ref` is a stable id from the feed (default: the `--what` text). The same ref never shows twice, and a decided one never comes back. Sending an open ref again updates its words.
- Only an installed plugin can suggest. Rows go to `day/suggestions.jsonl` with `origin: plugin:<name>`. The day planner writes its own `{at, task}` rows to the same file; each reader skips the other's rows (issue #186). After `plugin remove`, its open suggestions drop at the next watcher cycle; `--purge-data` deletes them all, open or decided.
- The reply prints only the id, never the text, so an agent sees no business content.
- Three or more suggestions from one plugin with the same `--accept` text show as one group (issue #147): "N suggestions from plugin acme", with Accept all, Review each, and Dismiss all; each one is still decided on its own, so `day suggestions` reads each decision back.
- Pass a `--link` (the PR, the ticket) or put the PR (`owner/repo#12`) or ticket key in `--what`: when the feed or evidence careerbrew already reads shows it done (a review the owner gave, the PR merged, CI green), the suggestion leaves the list (`day suggestions` reads its status as `expired`; the owner can bring it back) or says "maybe done". `--ref` matched to a feed event's id or thread counts too.

## Feed events

A plugin can send a `meeting-notes` event with its own event ID. Set
`thread` to the calendar result’s exact `ref` (or its result ID if it has
no ref). Put short PM-ready strings in `original.goal` and
`original.outcome`. The draft uses the available fields for a work
meeting the owner led. Personal notes, recurring meetings and standups
are excluded. The feed’s original retention period applies.

A plugin that reads a tool careerbrew has no connector for sends its events to the core work feed instead of keeping its own store:

```bash
careerbrew work feed add events.jsonl --plugin acme   # or - to read stdin
```

- One JSON object per line: `id`, `at` (ISO time), `title`, and optionally `source`, `kind`, `actor` (`me`, `other`, `bot`), `to_me`, `channel`, `from`, `status`, `importance`, `url`, `thread`, `tags`, `project` (a title, or `{title}`; null is no project; the standup report matches rows by it), `text`, `personal`. The whole line is kept as the original (encrypted); the analysis keeps the facts, not the text.
- careerbrew triages each event by the owner's rules and the built-in ones, keeps `personal` events out of evidence, the day log, and the PM update, and turns the owner's own actions into evidence when a rule says so.
- A review requested from the owner is `kind: review-request` with `to_me: true`: it is an ask, and an opted-in owner gets a priority 4 notification for it (`docs/integrations.md`, Notifications).
- Ids get the plugin's name as a prefix. One bad line writes nothing. `plugin remove --purge-data` deletes the plugin's events and originals.

## Daily update format

`pm_format` names a file in the plugin. `careerbrew day send` reads it and names each difference with its line, as a hint. You can always send your own text.

```yaml
sections: [Today, Tomorrow]   # each must be a line of its own, in this order
max_lines: 12                 # filled lines in the whole update
max_line_chars: 160
```

Every key is optional. A heading may be bare, `# Name`, `**Name**` or `*Name*`. A marked heading that is not in `sections` is named. A broken or missing file gives one `format-file` warning and the other checks still run. The first installed plugin with `pm_format` wins.

## Standup rows

With saved rows, `work standup --proof FILE` exits 2 for a list instead of a row mapping, an unknown row, a check that is not a mapping, an invalid verdict or a malformed proof list.
The message names the fix. The saved rows, notes and page stay unchanged.

A plugin that knows the team board (Jira, Linear, a sheet) passes the rows its owner reports on at standup. careerbrew owns the window, the matching, and the page; the plugin keeps no script for them:

```bash
my-board-export | careerbrew work standup --rows -   # or a JSON or YAML file
```

- A JSON or YAML list of rows, or `{rows: [...], groups: [...], ticket_projects: [PROJ]}`. A row has `title` and optionally `status`, `owner` (`me`, or a name in the owner's `standup_me` setting, is the owner), `mine`, `keys` (ticket keys such as `PROJ-12`), `project`, `repos` (repo aliases), `aliases` (whole words), and `url`.
- A group has `label` and at least one of `project`, `keys`, `repos`, `aliases`; `never_rows: true` makes it take its work before any row (tooling repos). Work that matches nothing is Other work.
- Ticket keys are read only for configured projects (the rows' key prefixes and `ticket_projects`), so `UTF-8` is never a key. A `project` may be null, or `{title: null}`: that is no project.
- A row shows only when it has an update in the window: work matched it, an `--extra` action names it, a `--talk` point is set, or (with `--proof`) its live check passed. A row with no update is hidden, the owner's too, and one count line says how many (issue #271).
- An empty list (`[]`) clears the rows: use it when no row passed your check. The page and the Standup view then say "No row passed the proof check", with the time the rows were last passed ("updated 09:40").
- One bad row writes nothing and names the row. The last good rows are kept encrypted (`work/standup.json`) for the next run and the web app's Standup view. The CLI prints counts and the page path (`out/standup.html`); titles print only with `--show` to the owner's terminal.

An agent or plugin can add what careerbrew does not see (issue #229). All inputs are optional, JSON or YAML, and only one of `--rows`, `--talk`, `--extra`, and `--proof` may read stdin:

```bash
careerbrew work standup --talk talk.json --extra extra.json --proof proof.json
```

- `--talk`: `{row title: string or [bullet, ...]}`. Each row takes 1 to 5 nonempty bullets, at most 200 characters each after whitespace is folded; a string is one bullet with the same limit. A list replaces that row's generated speaking bullets. The page and Standup view show a list for multiple bullets, or a paragraph for one, marked "written by an agent". Copy standup nests them under the row title. The generated fallback uses up to three latest evidence items. The API adds `talking_points`; its flat `talking_point` remains for older clients. A row that is not yours shows when it has one.
- `--extra`: `[{title, at, kind, url?, row?}]`: actions from sources careerbrew does not collect (`kind` such as `slack`, `meeting`, `mail`). Each `at` must be inside the standup window. An action with `row` joins that row's evidence ("via an agent"); one without it is matched like other work. They count as new work, so a row with no other work gets a talking point from them.
- `--proof` (issue #271): `{row title: {verdict: pass|fail, proofs: [{source, url, checked_at, quote}], reason}}`, the result of a live check (GitHub, chat, the tracker) made in this run, right before the build. With it, a row shows only when its verdict is `pass`, it has at least one proof, every proof has a source, an http(s) `url`, and a `quote`, and every `checked_at` is after the window start, no older than `standup_proof_minutes` (default 60) before the build, and not in the future. The gate runs at every build, so a proof goes stale with time. Each proof link is listed under its row. A failed row never reaches the page or the view: the CLI prints `failed row N: <reasons>`, and the row's title and your `reason` only with `--show` to the owner's terminal. This replaces passing proofs as `--extra` actions.
- Every row title must be a row passed with `--rows`. A bad input writes nothing and names the fix. Passing one input keeps the others.
- All three are kept encrypted in `work/standup-notes.json` for the current standup window only. A report in a new window ignores them, and `work standup` deletes them. The CLI prints only their counts.

Project priority is a core setting, not plugin content: a plugin skill ranks projects with `careerbrew work priority set <project> --rank <n> --match <glob>` (stored as `project_priority`), never with its own priority file. The PM update, the plan, and Next step read only that setting.

After you edit a local plugin folder, run `careerbrew plugin refresh` to reinstall it. `careerbrew day start` runs the same command when every plugin is a local folder, so it also ends the usage data choice for a new destination and deploys plugin commands. The folder path stays in the private lock.

`careerbrew plugin add <folder>` can also reinstall a local plugin with a name-and-version manifest in an encrypted home. It keeps the original install time and leaves the installed copy and lock intact if the key cannot open the lock.

The native refresh handles one local plugin when its installed copy matches the lock. It keeps the first install time and the previous execution permission. It reads the new plugin’s sensitive terms before printing the result. It also deploys agent commands. Git sources, dependencies, team settings and edited installations use the existing Python refresh.

To set up a corporate laptop from scratch, follow [corporate-machine.md](corporate-machine.md).

A worked synthetic example lives in `tests/fixtures/plugin-acme/`.

Host controls and shared memory: [Agent hosts](agent-hosts.md). Native feed adapters and verified legacy migration: [Agent host development](agent-hosts-development.md).
