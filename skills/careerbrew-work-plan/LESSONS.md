# Lessons

One dated line per plan-track run: what worked, what failed, and why. No business text.

- 2026-12-09: Kimi launched straight through Orca (`--agent kimi`) needs no other tool in between; check `orca agent list --json` for `working` before calling a worker started.
- 2026-12-28: A refused `day run` with exit code 64 came from the agent sandbox, not from the data; the same command outside it exits 0. Check that before you call `/work` broken. A coordinator that merges alone is a queue, so careerbrew workers now merge their own reviewed PR (#3165).
