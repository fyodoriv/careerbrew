# Agent hosts

Careerbrew owns career data and workflow sources. Agentbrew deploys those sources
to Claude Code and ChatGPT Work/Codex. CLI actions and the web Actions view use
the existing parser-generated action catalogue; no extra action list is maintained.
Use `careerbrew actions --json` for arguments and terminal-only reasons.

Find each repo-owned command and skill by workflow in the [feature inventory](feature-inventory.md).

Run `careerbrew where` to locate workflow sources from any working directory.
Both the shell launcher and the checkout’s virtual-environment executable print
the absolute checkout path on one line.
The executable answers `where` and `--version` before it loads the command
modules (`src/careerbrew/console.py`), so both stay fast right after a `git pull`.

A running session needs only this page. Deployment, source lookup, adapters and
test history are in [agent host development](agent-hosts-development.md).
Read that page only to change careerbrew or to repair a command or a step.

## Session memory and privacy

When semantic memory is available, call `get_bootstrap_profile` with this agent ID
and task summary, then use ranked memory search for relevant repository procedures and search mistake notes
before consequential work. At session end call `commit_session_legacy` once with
source-backed reusable decisions, errors/resolutions and corrections. Do not put
career records, business payloads, credentials or raw transcripts into shared
memory. On a corporate machine, use only a shared memory store that the employer
approved.

If shared memory is intentionally unconfigured, state that recall is not configured
and use source docs or deterministic CLI-only work without claiming memory parity.
If configured shared memory fails, name the failed tool and say "shared memory
unavailable". A failed get_bootstrap_profile or ranked search blocks
context-dependent readiness and remembered-context advice until repair and a
successful retry. A failed session-record tool must be reported as unrecorded;
never claim recording succeeded. Offer repair or deterministic CLI-only work.
Do not silently disable configured memory, relabel failure as unconfigured, or use
source docs as a substitute for required recall, even when asked to keep going.
Local deterministic CLI actions still work. Native account memory/privacy settings
are separate and are never enabled by deployment.

Private records remain owned by Careerbrew. Use CLI aggregates/ids and its encrypted
store under the existing plugin policy. Agent-facing output never gains owner-UI
privilege merely because a different host runs it. Never publish personal reports.

## Worker and shell controls

`careerbrew-grind` selects exposed capabilities. Codex owned-child collaboration
status/wait/message tools and shell-session polling replace Claude Monitor,
SendMessage and Bash background options. Do not message unrelated user chats.
Without worker tools, execute sequentially in the current chat. A quiet worker is
not proved stalled; check native state, the owned gate log and final exit status.
Claude transcript monitoring applies only on Claude. Poll/list failures are errors,
not an empty queue. Use bounded waits and keep the foreground gate alive.

## Host primitive routes

The story gate checks host-specific calls against this table. A missing required
capability blocks that action with its tool name. Never claim it ran, read a
private browser profile, grant OAuth, or bypass a permission to continue.

| Primitive | Portable route |
|---|---|
| `AskUserQuestion` | Use the host's question tool when available, else ask inline. |
| `TodoWrite` | Use the host plan tool or CLI status rows. |
| `Task` | Use owned native workers when available; otherwise run sequentially. |
| `Agent` | Use owned native workers when available; otherwise run sequentially. |
| `Skill` | Read the canonical prefixed SKILL.md from the source checkout. |
| `Monitor` | Use native owned-worker status/wait or poll the owned CLI session. |
| `SendMessage` | Message only owned workers; otherwise return results sequentially. |
| `run_in_background` | Use an owned execution session and poll it; otherwise run sequentially. |
| `get_page_text` | Use the available browser snapshot/text tool or agent-browser. If none is available, block browser research. |
| `~/.claude/` | Resolve sources with careerbrew where or agentbrew provenance, never hard-code an agent mirror. |

Browser research is optional only when the requested action does not require it.
A canonical private plugin resource has the same tool checks on both hosts. Its
presence proves source resolution, not successful private service authorization.

## Skill section order

Load `careerbrew-best-practices` before a skill's first step. Keep its host
contract before `## Iterate`, which remains the final section. The evaluator
checks the published skill name and preserves that section-order rule.

## One version back on the work machine

Say `/work go back` or run `careerbrew day start --go-back` in a clean installation.
The saved program, commands and skills return together. The company plugin and shared tools stay put.
Start a fresh `/work`. Even `--force` keeps the version it names.
Say `/work take the next version` or run `careerbrew day start --take-next-version` to resume updates.
Check `careerbrew work measure --step 8 --json` for `revert_tested` equal to 1 after that trial.

## Update before work

Use `day start --update-only --json --loaded-stamp STAMP:KEY` with a fresh random key per chat.
Reuse that key for retries and explicit consent (`--go-on`). Append `:UNIX_SECONDS` only for a known chat start time.
After editing commands/work.md, replace its stamp with the first 16 hex digits of the file's SHA-256 with the stamp replaced by literal STAMP. Update the matching constant in the work_update test.
Hosts can also pass `CAREERBREW_CHAT_STARTED` in Unix seconds.
Never use the time of a later shell call as the creation time.

The update lock covers the comparison, including a cached start. Independent Git checkouts refresh together.
These include local plugins, configured sources and installed agentbrew and dotfiles checkouts under the tooling folder.
Tooling stays on its branch. It can advance on the default branch named by origin/HEAD (main if absent) when it tracks that branch on origin.
A tracked edit prevents a tooling update. Git protects untracked files that an update would overwrite.
A tracked edit in careerbrew can stay through a safe fast-forward. A refused source checkout skips repairs.
If a tooling checkout stays on its last version, `kept_details` gives the reason and next step. Repairs and agent sync still run. A failed success stamp warns and leaves the update eligible for retry.
Invalid checkout settings stop the stamped start with a native explanation. If validation rejects the checkout list before the update starts, the JSON includes the repair command and zero elapsed seconds. The program, dependencies, launcher and web repairs run together.
Plugin refresh waits for the native program and its environment. Agent sync follows plugin deployment.
The JSON keeps the redacted checkout and repair details, names failed parts in `kept` and gives a next step.
An update does not signal another worker.

A changed instruction, skill, hook or tool configuration asks for a fresh chat before any task.
A matching command stamp alone cannot prove what other files a chat loaded.
Missing evidence reads `not known`. A program change alone lets work continue.
Each chat compares the installed parts with its first snapshot, taken before its first update.
An unanswered prompt stays with that chat across midnight. “Go on” covers only the versions named by that prompt.
Two existing chats can each need a prompt for the same change. A fresh chat still stale by stamp or start time after a prompt for that version records a fault and continues.
Consent and repeat faults mark the day report. If an older program rejects the stamp option, force one unstamped update and retry. If it still rejects the option, report that and continue with `careerbrew day run`. The [private record](privacy.md#where-data-lives) supplies
`update_seconds` to `careerbrew work measure --step 8 --json`.
