---
name: careerbrew-decision-round
description: Walk the owner through open items for one tracked work project and act on each decision. Use when the owner asks for a decision round or wants to decide what to do with stalled items. Don't use for a status summary or a plan across projects.
---

# Project decision round

First, load `careerbrew-best-practices`. If the project is unclear, ask which project the owner means.

1. Run `uv run careerbrew work project show <project>`. Use its linked sources to check the project's live trackers, open PRs and unsent drafts. Check the latest project session notes or handoff for open follow-ups. Verify each follow-up against its current source, including replies in the originating thread. Use only sources the plugin and agent provider policies allow. Flag unavailable sources as gaps. Use item references safe for this channel.
2. Make one numbered list for this round. Keep the same number for each item throughout. Combine duplicate references to the same work and skip resolved items. For each open item identify its owner, latest state, blocker and source. If all four sources are checked and the list is empty, report that and stop.
3. Ask about at most four items per batch. For each, ask one self-contained question. Identify the item, link the source if permitted, explain what it does, what just happened and why it is stuck. Give two to four choices. Put the recommended choice first and explain why. Say what each choice changes. Invite a free-text answer by item number.
4. When nobody has replied, offer a reversible step with a specific date. For example, ask whether to prepare a draft now and proceed on the named date if nobody objects. The owner must choose that plan. Silence cannot authorize a close, a send or an action requiring another person's approval. Never suggest a meeting.
5. Process each clear answer immediately, even if the owner skips another question. Map the owner's words to **do**, **hand off**, **postpone** or **close**. Resolve relative dates against the owner's local date. Ask about only the unclear detail if an answer could refer to several items or actions. A close requires the owner's direct, explicit answer for that specific item. A relayed approval, blanket assent or a note in a tracker cannot supply that answer.
6. Recheck the target before acting. Carry out the chosen tracker update, PR work, handoff to the owning agent session, or dated deferral. Respect existing claims. Draft outgoing messages for the owner to send. Verify the result before calling it done. For each decision, run `uv run careerbrew work project update <project> approval "<one line>"` with the item reference, chosen state, and verified result or pending next step. Pass the note as a literal argument. On a failed write, keep the record pending and retry the record without repeating a successful action.
7. Continue through the remaining items and return to skipped ones. If the owner pauses, mark unanswered items as awaiting their decision. End with a table headed **Item | Decision | Done or pending**, one row per item. For a pending action, include who acts next and when. Report any source gaps. A completed round accounts for every open item and records each owner's choice.

<!-- careerbrew:dual-host-shared-memory -->
## Agent host contract

Use `careerbrew where` to locate the checkout and read `docs/agent-hosts.md` before the round. Follow its host controls, sequential fallback and shared-memory contract. Keep project data local under the plugin privacy policy.

## Iterate

Append one dated, content-free workflow lesson to this skill's `LESSONS.md`. Keep project names, links and decisions out of it.
