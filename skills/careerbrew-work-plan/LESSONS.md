# Lessons

One dated line per plan-track run: what worked, what failed, and why. No business text.

- 2026-12-09: Kimi launched straight through Orca (`--agent kimi`) needs no other tool in between; check `orca agent list --json` for `working` before calling a worker started.
- 2026-12-28: In an agent sandbox that cannot write to the data folder, `day start --update-only` exits 64 and `day run` exits 2, and no message names the sandbox. Outside it `day run` exits 0. Check that before you call `/work` broken. A coordinator that merges alone is a queue, so careerbrew workers now merge their own reviewed PR (#3165).
