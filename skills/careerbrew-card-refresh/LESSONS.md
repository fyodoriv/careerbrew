# Lessons

One dated line per run: what worked, what failed, why.

- 2026-12-03: first run. 1,647 changes needed to 0. Public 838 to 593 cards (keep 423, rewrite 135, merge 171, delete 109, add 35); private 809 to 75 (delete 714, merge 20, rewrite 75); no removed card had review history. Six parallel reviewers, one per topic group, worked well. Two cross-group merges pointed at each other (a cycle) and two groups added the same card: always run a combine step that finds ids in two plans, merges into removed targets, and duplicate adds before the dry run. A private copy whose public twin was deleted takes the same delete.
- 2026-12-03: the hosted `card-code` step failed on a rewritten card whose JSX example declared one name twice (before and after code in one block). `apply` does not parse code examples, so step 8 now runs `scripts/check-card-code.py` with `web/node_modules` installed.
