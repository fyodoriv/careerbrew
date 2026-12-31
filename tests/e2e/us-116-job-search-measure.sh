#!/usr/bin/env bash
# US-116: plan a job search week by week and measure it against the last one (234 h, 39 weeks).
# Synthetic data only; the company name is a canary that must never print.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-12-21T10:00+00:00"
cb init >/dev/null

# An ambiguous search request points to both commands without starting the clock.
rc=0
hint="$(cb jobs search 2>&1)" || rc=$?
[[ "$rc" == 2 ]] || fail "jobs search must exit 2 (got $rc)"
expect "$hint" "Find openings: careerbrew ops run scan" "search points to the scan"
expect "$hint" "Start tracking: careerbrew jobs search-start" "search explains the tracking command"
expect "$(cb jobs week --json)" '"set": false' "search guidance leaves the clock unset"

# 1. Before the start: a metric still prints a number on its last line.
out="$(cb jobs metric hours-per-offer)"
expect "$(tail -n1 <<<"$out")" "0" "no data: the last line is 0"

# 1b. Reading the plan before the start is a preview: it saves nothing and never starts the clock (issue 764).
expect "$(cb jobs plan --json)" '"preview": true' "a plan read before the start is a preview"
expect "$(cb jobs week --json)" '"set": false' "a plan read leaves the search start unset"

# 2. The plan: 13 dated weeks, at most 8 h each, saved to private data, with a % change against the baseline.
cb jobs search-start --date 2026-11-30 --baseline-hours 234 --baseline-weeks 39 --baseline-funnel 40,10,4,1 >/dev/null
if cb jobs search-start --date 2026-12-22 >/dev/null 2>&1; then
    fail "a future start must exit nonzero"
fi
plan="$(cb jobs plan --json)"
expect "$plan" 'careerbrew jobs hours <hours> --kind interview' "the plan budgets interview attendance"
expect "$(cb drill speak sd-staff-feed-1-worked)" "Lesson: Worked example" "week one opens the design lesson"
expect "$plan" '"week": 13' "the plan has 13 weeks"
expect "$plan" '"from": "2026-11-30"' "week 1 starts on the start day"
refute "$plan" '"week": 14' "the plan stops at 13 weeks (3x the baseline)"
jq -e '(.max_week_hours | numbers) <= 8 and (.change_pct.weeks | numbers) < -60' <<<"$plan" >/dev/null || fail "a plan week is over 8 h, or the plan is not 3x faster"
expect "$(data_cat jobs/search-plan.json)" '"phase": "negotiation"' "the plan is saved in the private data folder"
page="$(cb jobs plan)"
expect "$page" "job-search-plan: ok" "the plan ends with a run page"
expect "$page" "against the baseline" "the run page shows the change against the baseline"

summary="$(cb report latest --json)"
jq -e '[.done[].id | select(startswith("week-"))] | length == 0' <<<"$summary" >/dev/null || fail "an unlogged plan week appears in Done"

# The saved search takes priority over a conflicting legacy funnel.
cb config set jobs_weakest_first coding,behavioral,system-design >/dev/null
cb config set jobs_last_funnel 40,20,2,1 >/dev/null
plan="$(cb jobs plan --json)"
jq -e 'all(.weeks[]; .steps[0].do | startswith("coding drill"))' <<<"$plan" >/dev/null || fail "coding must get the first drill every week"
expect "$plan" "rehearse a targeted application pitch" "the first lowest rate is applied-to-screen"
cb jobs plan >/dev/null
expect "$(cb report latest)" "coding drill" "the run page shows the first drill"
jq -e '.baseline_source == "search-start" and .baseline_rates["screen-to-onsite"] == 0.4
  and .focus_stage == "applied-to-screen"' <<<"$(cb jobs metric funnel --json)" >/dev/null || fail "the metric and starter plan must use the search-start funnel"

# 3. Hours: the owner's log plus careerbrew's own clocks (a timed drill attempt).
cb jobs hours 2 --kind apply --date 2026-11-30 >/dev/null
cb jobs hours 1.5 --kind referral --date 2026-12-08 >/dev/null
cb drill answer hashmap-counting-1 --met complexity --seconds 1800 >/dev/null
expect "$(tail -n1 <<<"$(cb jobs metric hours-total)")" "4" "hours: 2 + 1.5 logged + 0.5 drill"
expect "$(cb jobs hours 99 2>&1 || true)" "between 0.05 and 16" "error case: hours out of range"
expect "$(cb jobs hours 1 --date 2026-13-01 2>&1 || true)" "not a date" "error case: a bad date"
expect "$(tail -n1 <<<"$(cb jobs metric hours-total)")" "4" "a refused entry records nothing"
# An hour before the start says no total counts it and how to move the start (issue 767).
expect "$(cb jobs hours 1 --kind prep --date 2026-11-20)" "careerbrew jobs search-start --date 2026-11-20" "an hour before the start names the fix"
expect "$(tail -n1 <<<"$(cb jobs metric hours-total)")" "4" "an hour before the start does not count"
# A baseline fix alone keeps week 1 and every hour (issue 827).
expect "$(cb jobs search-start --baseline-hours 234)" "search start kept 2026-11-30" "a baseline change keeps the start"
expect "$(tail -n1 <<<"$(cb jobs metric hours-total)")" "4" "a baseline change keeps the hours"

# 4. The funnel: a later stage counts the earlier ones; the metric's last line is a ratio.
cb jobs log CANARY-EMPLOYER-3X practice applied >/dev/null
cb jobs log CANARY-EMPLOYER-3X practice screen >/dev/null
cb jobs log other-co practice applied >/dev/null
expect "$(tail -n1 <<<"$(cb jobs metric applied-to-screen)")" "0.5" "1 screen of 2 applied"
json="$(cb jobs metric weeks-to-offer --json)"
expect "$json" '"change_pct": null' "no offer yet: no flattering % change"
expect "$json" '"target_weeks": 13.0' "the target is 3x the baseline"

# 5. The weekly page: hours, funnel, the share of the baseline used, and pivot lines.
week="$(cb jobs week)"
expect "$week" "job-search-week: ok" "the weekly page is a run page"
expect "$week" "of the baseline's weeks used" "the page shows the share of the baseline used"
report="$(cb report latest)"
expect "$(cb jobs week --json)" '"comparisons":' "the weekly JSON includes each metric comparison"
expect "$(cb jobs metric applied-to-screen --json)" '"baseline": 0.25' "the prior search screened 10 of 40 applications"
expect "$report" "Funnel: 2 applied, 1 screen, 0 onsite, 0 offer" "the funnel counts companies"
refute "$week$report$plan$json" "CANARY-EMPLOYER-3X" "privacy: a company name never prints"
refute "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "CANARY-EMPLOYER-3X" "privacy: a company name never reaches the event log"

# 6. A pivot line: two whole weeks over the 8 h cap.
cb jobs hours 9 --kind apply --date 2026-12-01 >/dev/null
cb jobs hours 9 --kind apply --date 2026-12-09 >/dev/null
cb jobs week >/dev/null
expect "$(cb report latest)" "Pivot line crossed: over-cap" "two weeks over the cap is a pivot line"

# 7. An offer: the primary numbers become a real % change.
cb jobs log CANARY-EMPLOYER-3X practice offer >/dev/null
json="$(cb jobs metric weeks-to-offer --json)"
refute "$json" '"change_pct": null' "with an offer, weeks to offer has a % change"
expect "$(tail -n1 <<<"$(cb jobs metric hours-per-offer)")" "22" "hours per offer: 22 h for 1 offer"

# 7b. Even empty preferences require a strategy. Keep the existing plan until one is saved.
expect "$(cb jobs metric income-per-hour 2>&1 || true)" "no jobs/preferences-2027.yaml" "error case: no preferences file"
cb jobs metric income-per-hour >/dev/null 2>&1 && fail "a missing preferences file must exit nonzero"
before="$(data_cat jobs/search-plan.json)"
printf '{}\n' | data_write jobs/preferences-2027.yaml
status=0
message="$(cb jobs plan 2>&1)" || status=$?
[[ "$status" == 2 ]] || fail "preferences without a strategy must exit 2"
expect "$message" "jobs/preferences-2027.yaml" "name the file that disables the starter plan"
expect "$message" "careerbrew-switch-strategy" "explain how to create a strategy"
[[ "$(data_cat jobs/search-plan.json)" == "$before" ]] || fail "a refused plan must keep the previous plan"

# 7c. A saved job-switch plan sets the target (issue 534): 24 weeks at 5 h is 120 h over 24 weeks, as on its plan page.
rows="$(jq -cn '("2026-11-30T00:00:00Z" | fromdate) as $start | [range(24) |
  {week: (. + 1), date: ($start + . * 604800 | strftime("%Y-%m-%d")), hours: 5}]')"
printf '{"version": 1, "companies": [], "weeks": %s}' "$rows" | data_write out/reports/job-switch-2026-11-30.json
json="$(cb jobs metric hours-per-offer --json)"
expect "$json" '"target_hours": 120.0' "the hours target is the plan's sum of week hours"
expect "$json" '"target_weeks": 24.0' "the weeks target is the plan's week count"
expect "$json" '"target_source": "plan"' "the target names its source"
cb jobs week >/dev/null
expect "$(cb report latest)" "target 120 from the saved plan" "the weekly page shows the same target"

# 7d. A saved plan longer than the 2x pivot never reports pivot before its own target (issue 763).
plan_home="$SCRATCH/plan-pivot"
mkdir -p "$plan_home"
: > "$SCRATCH/.plan-pivot.careerbrew-test-owner"  # #1577: test-only switches need the mark
CAREERBREW_HOME="$plan_home" cb init >/dev/null
CAREERBREW_HOME="$plan_home" cb jobs search-start --date 2026-11-30 >/dev/null
printf '{"version": 1, "companies": [], "weeks": %s}' "$rows" | CAREERBREW_HOME="$plan_home" data_write out/reports/job-switch-2026-11-30.json
CAREERBREW_HOME="$plan_home" CAREERBREW_NOW="2027-04-26T10:00+00:00" cb jobs week --json >"$SCRATCH/week22.json"
jq -e '.baseline.target_weeks == 24 and .baseline.pivot_weeks == 24
  and (.lines[] | select(.id == "past-pivot") | .tripped == false) and (.status | strings) != "pivot"' "$SCRATCH/week22.json" >/dev/null || fail "week 22 of a 24-week plan must not report pivot"
CAREERBREW_HOME="$plan_home" CAREERBREW_NOW="2027-05-17T10:00+00:00" cb jobs week --json >"$SCRATCH/week25.json"
jq -e '(.lines[] | select(.id == "past-pivot") | .tripped == true) and .status == "pivot"' "$SCRATCH/week25.json" >/dev/null || fail "past the 24-week plan with no offer must report pivot"

# The switch strategy sets each date and budget. Its task text stays in Command center.
jq -cn '("2027-01-04T00:00:00Z" | fromdate) as $start | {version: 1, companies: [], weeks: [range(34) |
  {week: (. + 1), date: ($start + . * 604800 | strftime("%Y-%m-%d")), hours: (if . < 8 then 4 else 3 end), main: "strategy-text-canary"}]}' | data_write out/reports/job-switch-2026-12-01.json
plan="$(cb jobs plan --json)"
expect "$plan" '"from": "2027-01-04"' "the first week comes from the strategy"
expect "$plan" '"week": 34' "all strategy weeks reach the CLI"
expect "$plan" '"total_hours": 110' "the CLI sums the strategy budget"
refute "$plan" 'strategy-text-canary' "strategy text stays off stdout"
refute "$plan" 'practice tier first' "no starter-plan application steps appear"

[[ "$(data_cat jobs/preferences-2027.yaml)" == '{}' ]] || fail "the strategy must preserve preferences"

# 8. Income per hour: yearly pay / (hours a week x 48 weeks), from the owner's private preferences file.
printf 'current_pay_cad_year: [90000, 110000]\ncurrent_hours_week: 40\n' | data_write jobs/preferences-2027.yaml
expect "$(tail -n1 <<<"$(cb jobs metric income-per-hour)")" "52.08" "a pay pair counts its midpoint: 100000 / 1920 h"
printf 'current_pay_cad_year: lots\ncurrent_hours_week: 40\n' | data_write jobs/preferences-2027.yaml
expect "$(cb jobs metric income-per-hour 2>&1 || true)" "current_pay_cad_year must be a number" "error case: a malformed pay"
printf 'current_pay_cad_year: 95000\ncurrent_hours_week: 0\n' | data_write jobs/preferences-2027.yaml
bad="$(cb jobs metric income-per-hour 2>&1 || true)"
expect "$bad" "current_hours_week is below 1" "error case: zero hours"
refute "$bad" "95000" "privacy: an error never echoes the pay"
printf 'current_pay_cad_year: 0\ncurrent_hours_week: 40\n' | data_write jobs/preferences-2027.yaml
expect "$(cb jobs metric income-per-hour 2>&1 || true)" "current_pay_cad_year is 0" "error case: zero pay"

# 8b. A stage logged late counts in the week it happened (issue 722); a future day records nothing.
cb jobs log late-co practice screen --date 2026-12-03 >/dev/null
expect "$(cb jobs log late-co practice offer --date 2026-12-22 2>&1 || true)" "in the future" "error case: a future stage day"
expect "$(cb jobs log late-co practice offer --date 2026-13-01 2>&1 || true)" "not a date" "error case: a bad stage day"
cb jobs week >/dev/null
report="$(cb report latest)"
jq -e '.weeks[0] | [.week, .from, .applied, .screen] == [1, "2026-11-30", 1, 1]' <<<"$(cb jobs week --json)" >/dev/null || fail "a backdated screen is not in week 1"
expect "$report" "Funnel: 3 applied, 2 screen" "a refused stage records nothing"

# 9. A corporate-role machine refuses these job-hunt commands.
corp="$SCRATCH/corp"
mkdir -p "$corp"
CAREERBREW_HOME="$corp" cb init >/dev/null
CAREERBREW_HOME="$corp" cb machine set corporate >/dev/null
expect "$(CAREERBREW_HOME="$corp" cb jobs week 2>&1 || true)" "corporate" "error case: refused on a corporate machine"

# 10. Issue 715: career-ops's tracker is the one application tracker. Its rows reach the funnel with no `jobs log`.
ops="$SCRATCH/ops"
: > "$SCRATCH/.ops.careerbrew-test-owner"  # #1577: test-only switches need the mark
mkdir -p "$ops"
CAREERBREW_HOME="$ops" cb init >/dev/null
CAREERBREW_HOME="$ops" cb jobs search-start --date 2026-11-30 >/dev/null
mkdir -p "$ops/career-ops/data"
printf '| # | Date | Company | Role | Score | Status | PDF | Report | Notes |\n|---|---|---|---|---|---|---|---|---|\n| 1 | 2026-12-01 | CANARY-EMPLOYER-3X | Staff | 4.6/5 | Applied | x | - | synthetic |\n| 2 | 2026-12-02 | Example Org | Staff | 4.0/5 | Interview | x | - | synthetic |\n| 3 | 2026-12-03 | Other Co | Staff | 3.0/5 | Evaluated | x | - | synthetic |\n' >"$ops/career-ops/data/applications.md"
json="$(CAREERBREW_HOME="$ops" cb jobs week --json)"
expect "$json" '"onsite": 1' "a tracker Interview row is an onsite"
expect "$(tail -n1 <<<"$(CAREERBREW_HOME="$ops" cb jobs metric applied-to-screen)")" "0.5" "2 tracker applications, 1 reached a screen; an Evaluated row is no application"
refute "$json" "CANARY-EMPLOYER-3X" "privacy: a tracker company name never prints"

# 11. The owner can change the study pace without moving week 1.
expect "$(cb jobs search-start --hours-per-week 10)" "plan 10 h a week (cap 10)" "a 10 h pace raises the cap"
expect "$(cb jobs search-start --baseline-hours 234)" "plan 10 h a week (cap 10)" "an unrelated edit keeps the pace and cap"
expect "$(cb jobs search-start --hours-per-week 169 2>&1 || true)" "hours per week must be between 0.5 and 168" "a week cannot hold more than 168 h"
expect "$(data_cat jobs/search.json)" '"hours_per_week": 10.0' "invalid hours leave the saved pace intact"
expect "$(cb jobs search-start --hours-per-week 5)" "plan 5 h a week (cap 8)" "a lower pace restores the default tracking cap"

event_seen search.start
event_seen search.hours
event_seen search.plan
event_seen search.week
echo "ok US-116"
