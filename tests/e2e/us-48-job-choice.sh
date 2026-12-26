#!/usr/bin/env bash
# US-48: careerbrew suggests jobs from career-ops reports; only the owner chooses them and their tier.
source "$(dirname "$0")/lib.sh"
seed_jobs
out="$(cb jobs strategy --json)"
jq -e 'def some: [.[] | . != null and . != false and . != 0 and . != "" and . != [] and . != {}] | any;
  (.tiers | some | not) and (.suggested | some)' <<<"$out" >/dev/null || fail "nothing is chosen until the owner chooses"
expect "$(cb jobs choose 2 target)" "chosen: 2 as target" "the owner chooses"
expect "$(cat "$CAREERBREW_HOME/out/strategy.md" 2>/dev/null; cb jobs strategy >/dev/null; cat "$CAREERBREW_HOME/out/strategy.md")" "| Synthetic Labs |" "the chosen job is in the plan"
expect "$(cb jobs unchoose 002)" "0 job(s) chosen" "the owner can take it back, by any spelling of the report number"
reports="$CAREERBREW_HOME/career-ops/reports"
printf '# Evaluation: Northwind Example — Staff Engineer\n\n**Score:** N/A\n' > "$reports/004-northwind-example-2026-11-23.md"
expect "$(cb jobs choose 4 dream || true)" "has no score yet" "a report with no score is refused (issue 837)"
printf '# Evaluation: Contoso Example — Staff Engineer\n\n**Score:** 4.0/5\n' > "$reports/005-contoso-example-2026-11-24.md"
printf '# Evaluation: Fabrikam Example — Staff Engineer\n\n**Score:** 4.1/5\n' > "$reports/005-fabrikam-example-2026-11-24.md"
expect "$(cb jobs choose 5 target || true)" "005-fabrikam-example-2026-11-24.md share number 5" "a number two reports share is refused with both files (issue 836)"
cb jobs log "Tailspin Example" practice screen >/dev/null
printf '# Evaluation: Tailspin Example — Staff Engineer\n\n**Score:** 3.9/5\n' > "$reports/006-tailspin-example-2026-11-25.md"
expect "$(cb jobs choose 6 practice || true)" "used its interview loop" "a company spent this season is refused (issue 837)"
event_seen jobs.choose
echo "ok US-48 job choice"
