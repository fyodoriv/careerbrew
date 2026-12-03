---
name: careerbrew-card-refresh
description: Audits every flashcard the owner has (the public deck in knowledge/cards/ and the private decks) against the sourced card rules in prompts/card-rules.md, then keeps, rewrites, merges, deletes, or adds cards so the deck is as small and as current as possible. It shows a dry-run diff first and reports counts only. Re-run it whenever the rules change, after a Notion import, or every few weeks. Use when the user says "refresh my flashcards", "update my cards to best practices", "clean up my deck", or "merge duplicate cards". Don't use to write explanations for new cards (use careerbrew-card-explainer) or to review cards (use careerbrew-interview-drill).
---

# Card refresh

First, load `careerbrew-best-practices` (privacy, sources, machine role, never send, measure, iterate).

The rules live in [`prompts/card-rules.md`](../../prompts/card-rules.md): five hard rules the
script checks (H1 to H5) and eleven judgment rules, each with its source. Every reviewed card
carries the hash of that file, so a rule change brings every card back.

## Steps

1. **Dry run first.** `uv run python scripts/card-refresh.py check` prints, per deck, how many
   cards need review and why (reason codes only, never card text), and ends with
   `rules <hash>: N change(s) needed`. `--list` adds card ids. 0 changes means you are done.
2. **Repair a Notion re-import.** A `drift-*` reason means an import rewrote the notion deck.
   Run `uv run python scripts/card-refresh.py reapply --dry-run`, then `reapply`. It puts the
   saved private decisions back.
3. **Update the rules when sources move.** Check the judgment rules against current sources
   (use `careerbrew-browser-research` for a new source). Change a rule only with a source or a
   measured reason (a leech rate, a retention drop). A changed rule sends every card back.
4. **Public deck: one reviewer per topic group.** Large queues go to parallel subagents, one
   group and one plan file each (computer science; frontend and web; behavioural and leadership;
   system design, tech lead and business; backend, network, security and the rest; leetcode).
   Each reviewer reads `prompts/card-rules.md`, exports its cards with
   `uv run python scripts/card-refresh.py export --deck public --topic "<topic>"`, and writes one
   plan item per card: `keep`, `rewrite` (changed fields only; a new `explanation` when the old
   one no longer fits, at the `prompts/card-explainer.md` bar), `merge` with `into`, `delete`, or
   `add` (a real gap in the staff+ loop, with a full explanation). Behavioural public cards say
   what a strong answer shows, never a real person's story.
5. **Private decks: the owner's own answers.** Read them with `export --deck private` (local only;
   never paste them into chat, issues, or public text). A private card a public card already
   answers is deleted, so practice shows the refreshed public card. A personal card (the owner's
   own story, opinion, or goal) stays with `personal: true`: shorten it to a cue of 60 words or
   fewer (story name, the owner's action, the result with a number), clean the question, and merge
   question variants that point to the same story. Never invent a story; an empty answer stays a
   prompt for the owner. Write the private plan under `private/tutor/refresh/`; apply deletes it.
6. **Validate each plan.** `uv run python scripts/card-refresh.py apply <plan> --dry-run --keep`
   checks every item (hard rules, the explanation bar, personal data, company names) and writes
   nothing. It prints counts per action and how many removed cards had review history. Show the
   owner this diff before applying.
7. **Apply, one plan at a time.** `uv run python scripts/card-refresh.py apply <plan>`. Apply the
   public plans before the private plan, so a private delete sees the final public deck. Merges
   keep the target's id, so its review history stays; the merged card's private matches move to
   the target.
8. **Check again.** `check` must end with `0 change(s) needed`. Then `uv run careerbrew cards
   public-check` (0 problems), `uv run python scripts/check-card-code.py` (every code example
   parses; run `cd web && npm ci` first, or it skips JS and TS), `uv run careerbrew privacy scan
   --staged`, and commit
   `knowledge/cards/` through the repo's delivery rules. `tests/unit/test_card_refresh.py` fails
   the hosted checks while a public card is not reviewed under the current rules.
9. **Report counts only.** Before and after per deck; kept, rewritten, merged, deleted, added;
   removed cards with review history; private cards still waiting for the owner's own answer.
   Name any personal answer that conflicts with the owner's current goal by its card id only.

## What each action does to scheduling

- `keep` and `rewrite` keep the id: review history and the next review stay.
- `merge` and `delete` stop the removed card's reviews; its old review rows stay in the log.
- `add` enters as a new card under the daily new-card limit (`cards_new_per_day`).

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate this source checkout, then read
`docs/agent-hosts.md` before this workflow. Both Claude Code and ChatGPT Work/Codex
use its native-control/sequential fallback and shared-memory bootstrap, search
and session-record rules. Keep career records local under the plugin privacy policy.

## Iterate

Append one dated line to `skills/careerbrew-card-refresh/LESSONS.md`: what worked, what failed, and why. If the behavior should change, update this skill or `prompts/card-rules.md` and add a case in `evals/cases/`.
