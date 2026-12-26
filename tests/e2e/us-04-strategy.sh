#!/usr/bin/env bash
# e2e: weight: 90  (usual seconds on a hosted runner; scripts/e2e.sh E2E_SHARD)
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
expect "$out" "  target: 2 (Want 76.0)" "each suggestion shows the report number to choose (issue 839)"
refute "$out" "added as drill items" "no skill-gap claim (issue 706)"
plan="$CAREERBREW_HOME/out/strategy.md"
[ -f "$plan" ] || fail "strategy.md written"
expect "$(cat "$plan")" "## Dream companies" "plan has tiers"
expect "$(cat "$plan")" "| Example Shop |" "the chosen company is in the plan"
dups="$(cb jobs strategy --json | python3 -c 'import json,sys; t=json.load(sys.stdin)["tiers"]; c=[r["company"] for v in t.values() for r in v]; print(len(c)-len(set(c)))')"
[ "$dups" = 0 ] || fail "a company appears in two tiers"
# Issue 835: a rejection before any interview spends no loop; a rejection after a screen does.
cb jobs log "Example Shop" dream applied >/dev/null
cb jobs log "Example Shop" dream rejected >/dev/null
expect "$(cb jobs strategy)" "tiers: dream=1" "a resume rejection keeps the chosen company in its tier"
expect "$(cat "$plan")" "| Example Shop |" "a resume rejection keeps the company in the plan"
cb jobs log "Example Shop" dream screen >/dev/null
cb jobs log "Example Shop" dream rejected >/dev/null
expect "$(cb jobs strategy)" "tiers: dream=0" "a rejection after a screen spends the company's loop"
refute "$(cat "$plan")" "| Example Shop |" "a company whose loop is spent leaves the plan"
# Issue #721: Job hunt reads the reports as they stand now, so a report scored after the last `jobs strategy` is
# choosable from the web, and a posting career-ops's liveness check found closed is never suggested.
out="$(cd "$ROOT" && cargo test --locked -p careerbrew-cli --test port_jobs_center --test step_map_d_jobs 2>&1)" || { echo "$out"; fail "fresh strategy and closed postings"; }
# A new report is suggested with no CLI call; a closed posting is never suggested.
expect_tests "$out" the_command_center_cases closed_postings_and_link_keys
echo "ok US-04 strategy"
