#!/usr/bin/env bash
# US-48: careerbrew suggests jobs from career-ops reports; only the owner chooses them and their tier.
source "$(dirname "$0")/lib.sh"
seed_jobs
out="$(cb jobs strategy --json)"
python3 -c 'import json,sys; d=json.loads(sys.argv[1]); assert not any(d["tiers"].values()) and any(d["suggested"].values())' "$out" || fail "nothing is chosen until the owner chooses"
expect "$(cb jobs choose 2 target)" "chosen: 2 as target" "the owner chooses"
expect "$(cat "$CAREERBREW_HOME/out/strategy.md" 2>/dev/null; cb jobs strategy >/dev/null; cat "$CAREERBREW_HOME/out/strategy.md")" "| Synthetic Labs |" "the chosen job is in the plan"
expect "$(cb jobs unchoose 002)" "0 job(s) chosen" "the owner can take it back, by any spelling of the report number"
event_seen jobs.choose
echo "ok US-48 job choice"
