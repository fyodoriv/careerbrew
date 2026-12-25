# 0011: Read-only LinkedIn through a separate browser profile

Date: 2026-12-09. Status: accepted. Issue #554, story US-128.

## Context

The January job search needs LinkedIn: most remote roles and most hiring managers are there. Until now careerbrew read LinkedIn only through career-ops (saved jobs and job alerts) and job-alert email counts. The vision said careerbrew "never scrapes logged-in sites". The owner decided on 2026-12-09: "Read-only, your browser" and "Never write".

[stickerdaniel/linkedin-mcp-server](https://github.com/stickerdaniel/linkedin-mcp-server) (Apache-2.0) already drives a real browser profile for LinkedIn over MCP. It also has write tools (send a message, connect, apply, dismiss a job) and, by default, imports a session from the owner's normal browser.

## Decision

- careerbrew wraps the upstream server (GET then WRAP); it does not write its own LinkedIn reader. The pin is `mcp-server-linkedin==4.31.0`, run with `uvx`.
- `careerbrew-native linkedin-mcp serve` (`crates/cbcli/src/linkedin_mcp.rs`; `src/careerbrew/linkedin_mcp.py` until Python goes) is a small stdio MCP proxy. It starts the upstream and passes only allowlisted read tools. Deny by default: a tool not on the allowlist is hidden from `tools/list` and refused on `tools/call`; a JSON-RPC method other than `initialize`, `ping`, `tools/list`, `tools/call` and notifications is refused; a batch is refused whole.
- Allowed: `search_jobs`, `get_job_details`, `get_saved_jobs`, `get_job_apply_url`, `get_company_profile`, `search_companies`, `get_person_profile`, `get_my_profile`, `search_people`, `get_session_status`, `close_session`. Each one but the two session tools carries `readOnlyHint: True` in the pinned release; `tests/fixtures/linkedin/tools-list-4.31.0.json` records those annotations and a unit test re-checks the allowlist against them.
- Blocked by name (and by default): `send_message`, `reply_to_conversation`, `connect_with_person`, `submit_easy_apply`, `save_job`, `dismiss_job`, `archive_conversation`, `get_easy_apply_form` (it clicks through the apply dialog), and the conversation readers `get_inbox`, `get_conversation`, `search_conversations` (issue #679: they click-visit inbox rows, and LinkedIn marks a visited row as read, which clears the owner's unread markers and can send read receipts; upstream marks `get_inbox` read-only, but it clicks rows too). Every other upstream tool (feed, posts, employees, sidebar) is hidden too.
- The upstream always gets `--no-auto-import` and `--no-daemon`, and careerbrew removes the environment variables that could turn a cookie import back on. No cookie is ever copied out of the owner's normal browser.
- The browser profile is careerbrew's own: `~/.local/share/careerbrew/linkedin-browser/profile` (or under `XDG_DATA_HOME`). The owner signs in there once with `"$(careerbrew where)/target/release/careerbrew-native" linkedin-mcp login`. It lives outside the data root on purpose: a backup, a sync bundle or `data encrypt` must never copy or seal a live LinkedIn session.
- Human pace: tool calls are at least 3 seconds apart; the browser closes after 5 idle minutes; it runs only while an agent session runs the server.
- A corporate-role machine answers MCP discovery locally with zero tools. It never starts the upstream.
- The event log gets the tool name and the verdict (`allowed`, `refused`), never arguments or results.

## Consequences

- The vision non-goal now allows owner-run, read-only LinkedIn browsing. Internal wikis and every other logged-in site stay a non-goal.
- LinkedIn's terms do not allow automated access. The owner accepts that risk for their own account. The pivot line: an account warning or a sign-in challenge loop on 2 of 5 sessions means careerbrew goes back to career-ops's LinkedIn import and job-alert emails.
- A new upstream release can add tools. They stay hidden until a careerbrew PR adds them to the allowlist after reading their source. Moving the pin needs a new recorded tool list (`tools-list-<version>.json`), or the allowlist test fails.
- 2026-12-12 (issue #679): agents cannot read LinkedIn conversations. If the owner needs them, the pivot is `get_conversation` with a `thread_id` only, after checking that opening a thread page does not mark it read.
- Tests: `crates/cbcli/tests/step_linkedin_mcp.rs`, `tests/unit/test_linkedin_mcp.py` and `tests/e2e/us-128-linkedin-read-only.sh` run a made-up upstream, never real LinkedIn: a `/bin/sh` script in the Rust tests, and the `fake-upstream` link to `xtask/src/bin/synthetic-fixture.rs` in the others.
