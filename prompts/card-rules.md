# Card rules: how every careerbrew flashcard is written

The `careerbrew-card-refresh` skill audits every card against these rules.
`scripts/card-refresh.py` stamps each reviewed card with the hash of this file,
so a change here sends every card back for review. Change a rule only with a
source or a measured reason.

## Hard rules (the script checks them)

| Rule | Check | Source |
|---|---|---|
| H1. A question asks one thing and ends with `?` | the question ends with `?` | Wozniak rule 4, minimum information: [Twenty rules](https://www.supermemo.com/en/blog/twenty-rules-of-formulating-knowledge) |
| H2. The answer is short: what you would say in the first 15 seconds | at most 60 words | Wozniak rule 4; Matuschak, "focused" prompts: [How to write good prompts](https://andymatuschak.org/prompts/) |
| H3. No sets or long enumerations | at most 3 bullet or numbered lines in an answer | Wozniak rules 9 and 10 (avoid sets and enumerations) |
| H4. No duplicates | no two cards with the same normalized question in a deck; a private card never repeats a public card | Wozniak rule 11 (combat interference) |
| H5. Clean text | no HTML tags, Notion markers, or bare link-only answers | Wozniak rule 12 (optimize wording) |

## Judgment rules (the reviewer decides, then stamps the card)

1. **One fact per card.** If the answer has two independent facts, split it,
   or keep only the one an interviewer asks for. Source: Wozniak rule 4.
2. **Understand first.** A card is a cue to recall, not the lesson. The long
   "why" belongs in the explanation, never in the answer. Source: Wozniak
   rules 1 and 2.
3. **Precise question, one right answer.** Name the context ("In React 19, …",
   "In PostgreSQL, …") so two readers would give the same answer. Source:
   Matuschak, "precise" and "consistent" prompts.
4. **Merge interfering cards.** Two cards that ask the same thing in different
   words become one; two cards easy to confuse each name their difference.
   Source: Wozniak rule 11.
5. **Delete what an interview never asks.** Version trivia, dead APIs, and
   facts a search answers in seconds go, unless a staff+ loop asks them.
   Source: Nielsen, "Augmenting Long-term Memory" (only memorize what you
   will use): [augmentingcognition.com/ltm.html](https://augmentingcognition.com/ltm.html).
6. **Current facts, dated.** A fact that changes (a version, a default, a
   limit) is current as of the review and says its version or year. Source:
   Wozniak rule 20 (date stamping).
7. **Personal answers stay personal.** A behavioural card's answer is a cue
   for the owner's own story: story name, the owner's action, the result with
   a number. Never invent a story; an empty answer stays a prompt to write
   one. Source: Wozniak rule 15 (personalize);
   [Tech Interview Handbook, behavioral interview](https://www.techinterviewhandbook.org/behavioral-interview/).
8. **Staff+ scope.** Behavioural and leadership cards ask about scope,
   influence without authority, technical direction, and trade-offs across
   teams, not only team-level tasks. Sources: Larson, Staff Engineer:
   [staffeng.com/guides/staff-archetypes](https://staffeng.com/guides/staff-archetypes/);
   Reilly, *The Staff Engineer's Path* (O'Reilly, 2022).
9. **System design cards ask for a decision and its trade-off**, not a
   definition alone: "When would you choose X over Y, and what do you give
   up?" Sources: [Hello Interview, delivery framework](https://www.hellointerview.com/learn/system-design/in-a-hurry/delivery);
   Kleppmann and Riccomini, *Designing Data-Intensive Applications*, 2nd ed.
   (O'Reilly).
10. **Leeches get smaller.** A card forgotten again and again is rewritten
    shorter or split, not reviewed harder. Source:
    [Anki Manual, Leeches](https://docs.ankiweb.net/leeches.html).
11. **Fill the loop's gaps.** Add a card only for a fact or decision the
    staff+ loop asks (coding patterns, system design, technical deep dive,
    behavioural scope and influence) and no card covers yet.

## What each action does to scheduling

- **keep** and **rewrite** keep the card's id, so its review history and next
  review stay.
- **merge** removes one card and keeps the target; the removed card's history
  stays in the log but no longer schedules anything.
- **delete** removes the card and stops its reviews the same way.
- **add** makes a new card with no history: it enters as a new card, under the
  daily new-card limit.
