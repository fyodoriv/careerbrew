---
name: careerbrew-linkedin-search
description: Reads LinkedIn for the job search through careerbrew's read-only LinkedIn MCP server - search jobs, read a posting and its apply link, read saved jobs, look up companies and people, read the owner's own profile. It drafts outreach and replies for the owner to send; it never sends, connects, applies, saves, dismisses or opens a conversation. Use when the owner says "search LinkedIn for X roles", "what does this LinkedIn job say", "who is the hiring manager at X", "read my LinkedIn saved jobs", or "draft a LinkedIn message to X". Don't use on a corporate-role machine, to post or message for the owner, or for the public profile text (use careerbrew-linkedin-profile).
---

# LinkedIn search (read only)

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

careerbrew reads LinkedIn through the `careerbrew-linkedin` MCP server: a careerbrew proxy over the pinned [linkedin-mcp-server](https://github.com/stickerdaniel/linkedin-mcp-server) in a browser profile of its own ([decision 0011](../../docs/decisions/0011-linkedin-read-only-browser.md), US-128). Only read tools pass. careerbrew drafts; the owner sends.

## Steps

1. **Check the machine.** On a corporate-role machine (`careerbrew machine show`), stop: LinkedIn search is personal-only, and the server lists zero tools there.
2. **Check the server.** If no `careerbrew-linkedin` tools are listed, the agent config has not been synced: ask the owner to run `agentbrew sync` in the careerbrew checkout, then restart the session.
3. **Check the sign-in.** Call `get_session_status`. If it is not signed in, ask the owner to sign in once in careerbrew's own browser profile. Give them this line to run: `"$(careerbrew where)/target/release/careerbrew-native" linkedin-mcp login`. With no built program, give them `"$(careerbrew where)/scripts/build-native.sh"` to run first; the build needs Rust (careerbrew's `INSTALL.md` step 4). A browser window opens; they sign in there themselves. Never ask for a password, a cookie, a session token or a browser export, and never offer to import one from their normal browser.
4. **Read.** Use only the allowed tools: `search_jobs`, `get_job_details`, `get_saved_jobs`, `get_job_apply_url`, `get_company_profile`, `search_companies`, `get_person_profile`, `get_my_profile`, `search_people`. Keep the pace human: one search, then read the few postings that fit, not every result. Call `close_session` when you are done.
5. **Hand results to careerbrew.** Rank postings with the job-switch plan and career-ops (`careerbrew-job-hunt`, `careerbrew-career-ops`). Say for each posting that it came from LinkedIn (source `linkedin`) and keep its LinkedIn link as the proof.
6. **Draft, never send.** For an outreach note, a reply or an application answer, write the draft in the chat and tell the owner to send it from LinkedIn themselves.
7. **Report.** Counts only in shared places: searches run, postings read, drafts written. No names, message text or posting text in logs or lessons.

## Rules

- **Never write.** `send_message`, `reply_to_conversation`, `connect_with_person`, `submit_easy_apply`, `save_job`, `dismiss_job`, `archive_conversation` and `get_easy_apply_form` are refused by the proxy.
- **No conversations.** `get_inbox`, `get_conversation` and `search_conversations` are refused too: they open inbox rows, and LinkedIn marks an opened row as read, so the owner would lose unread markers and senders could see read receipts. When the owner wants a reply drafted, ask them to paste the message text. Do not look for another way to do them (a browser tool, a script, the owner's normal browser). Say that careerbrew is read-only on LinkedIn, and offer a draft and the link instead.
- **No cookies.** Never ask for, read or copy a cookie or session from the owner's normal browser. The only sign-in is the owner's own, in careerbrew's profile.
- **Stop on a challenge.** If LinkedIn shows a security check, a captcha or an account warning, stop at once, tell the owner, and do not retry. Two such sessions out of five is the pivot line: careerbrew goes back to career-ops's LinkedIn import (the "Save to PDF" export and saved jobs) and job-alert emails.
- **Private by default.** Profiles and any message text the owner pastes are personal data. Keep them in the chat; do not write them into the repo, a lesson or a shared doc.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

After each run, add one line to `skills/careerbrew-linkedin-search/LESSONS.md`: the searches run, postings read, drafts written, and any refusal or challenge (counts and tool names only, never names or text). If the behavior should change, update this skill and add a case in `evals/cases/035-linkedin-search.yaml`.
