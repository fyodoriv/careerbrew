#!/usr/bin/env bash
# US-04: a season strategy from career-ops reports: learn -> practice -> target -> dream, one loop per company.
source "$(dirname "$0")/lib.sh"
seed_jobs
out="$(cb jobs strategy)"
expect "$out" "choose the jobs you want" "careerbrew asks the owner to choose; it never chooses"
expect "$(cb jobs choose 001 dream)" "chosen: 001 as dream" "the owner chooses a job by its career-ops report number"
expect "$(cb jobs choose 99 dream || true)" "unknown career-ops report" "an unknown report is refused"
out="$(cb jobs strategy)"
expect "$out" "phase: learn" "starts in learn phase with no drills"
expect "$out" "NOW → Learn" "current step is marked"
expect "$out" "gaps: " "skill gaps listed"
plan="$CAREERBREW_HOME/out/strategy.md"
[ -f "$plan" ] || fail "strategy.md written"
expect "$(cat "$plan")" "## Dream companies" "plan has tiers"
expect "$(cat "$plan")" "| Example Shop |" "the chosen company is in the plan"
dups="$(cb jobs strategy --json | python3 -c 'import json,sys; t=json.load(sys.stdin)["tiers"]; c=[r["company"] for v in t.values() for r in v]; print(len(c)-len(set(c)))')"
[ "$dups" = 0 ] || fail "a company appears in two tiers"
echo "ok US-04 strategy"
