---
name: careerbrew-linkedin-profile
description: Produces the public-safe LinkedIn Experience block from the user's work results and helps polish its tone without adding confidential detail. Use when the user says "update my LinkedIn", "write my LinkedIn experience", "summarize my results for LinkedIn", or at quarter end. Don't use to apply for jobs, to post anything (careerbrew never posts), or for the internal promotion doc (use careerbrew-work-companion).
---

# LinkedIn profile

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

Make this block from work results only if the employer's confidentiality policy allows it; if the user has not said so, ask first. Agent-provider gate: before you read work data with your own tools, follow rule 1 of `careerbrew-best-practices`.

1. `uv run careerbrew work linkedin --role "<title>, <team>" --show` (add `--since <YYYY-MM-DD>` with the quarter's first day when the user asks about this quarter). The block already passed the public leak check, and equal-score results keep the newest first. In the owner's terminal or the web app it prints the block and the suspect list; on an agent's pipe without `agent_may_read_business: true` it prints counts only, so ask the owner to run it in their terminal or the Actions view (or paste the block) before you polish tone.
2. Read the "review before posting" list aloud (when the gate lets you see it; otherwise the owner reads it). For each suspect word, ask: is it internal? If yes, add it to sensitive terms and re-run.
3. Offer tone edits only on the bullets: stronger verbs, one number per bullet if the user has it. Keep the `--role` words as given. Never add codenames, customers, internal tools, or numbers the policy forbids.
4. Remind the user to paste it themselves; careerbrew never posts.
5. For a private proof pack (each accomplishment with its proof links, plus a suggested headline, about text and bullets): `uv run careerbrew work linkedin --pack --role "<title>"`, then `uv run careerbrew open --report latest`. It keeps public facts only; "held back: internal" items stay out, each with its reason; if the reason names a public word, add it to `approved_words` in profile.yaml (`careerbrew data edit profile.yaml`) or rephrase the note. Plugins add rows with `provides.proofs` (docs/plugins.md, "Proof rows").

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-linkedin-profile/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill and add a case in `evals/cases/`.
