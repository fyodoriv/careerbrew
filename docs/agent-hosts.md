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

Desktop `/work` and `/work app` share one [local panel](work-desktop.md) and use Interview Vim. Ask before opening another page. Run `careerbrew board next` before reading stopped workers' chats.

`/work grind` selects exposed capabilities. Codex owned-child collaboration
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

## Update before work

Use `careerbrew day start --update-only --json --loaded-stamp STAMP:KEY` with the loaded stamp and one fresh random key per chat.
Reuse the key for retries and consent. For a known chat start time, append `:UNIX_SECONDS` or set `CAREERBREW_CHAT_STARTED` in Unix seconds. Never use a later shell time.
If an old program rejects the option, force one unstamped update and retry the stamped call. If it still rejects it, report that and continue with `careerbrew day run`.

Otherwise require `start_tasks: true`. For invalid checkout settings, show the warning and next step.
Report `hold`, `kept` parts, reasons and next steps from `kept_details` and `repairs`, the top-level `next_step`, warnings and faults.
The update does not signal other workers. Never interrupt them.
During a rebuild the native launcher still runs the last installed program.
The build checks the replacement before it switches programs. If the build
fails, report the failed repair and its next step. The previous program
remains available. The next update retries the build.
A program change alone lets work continue. A matching stamp proves nothing about other parts. Missing evidence reads `not known`.

For `reload_instructions: true`, read the current `commands/work.md` and the selected skills from `careerbrew where` before work. Continue at the brief without another update or chat. If a required file cannot be read, stop and name it.
A changed hook or tool setting can still give `start_tasks: false`. For a restart prompt, start no task. Say only “close this chat, open a new one, type /work”.
The question stays with that chat across midnight. Retry with `--go-on` only after “go on” and only for the prompted hook and tool versions. A later instruction change still allows consent and requires a reread.
A fresh chat whose start time still predates the same prompted hook or tool version records a fault and continues. A previous hook approval does not block a later instruction reload.
Consent and repeat faults mark the day report.

See [update internals](agent-hosts-development.md#update-before-work).
