#!/usr/bin/env bash
# US-133: on a corporate machine the owner sets a growth goal, reads its report, changes it and removes it. All made up.
source "$(dirname "$0")/lib.sh"
growth_home

# no goal: the report only names the command that sets one
out="$(cb work growth)"
expect "$out" "No growth goal yet" "no goal, no report"
expect "$out" "careerbrew goals set" "it names the command"
expect "$(cb work growth --json)" '"goal": null' "the JSON says there is no goal"
expect "$(growth)" '"goal": null' "the day plan says there is no goal"
out="$(CAREERBREW_TEST_OWNER= cb goals set "Grow into AI engineering" --kind grow </dev/null 2>&1 || true)"
expect "$out" "only you set goals" "an agent (no terminal) cannot set the goal"

# the owner's goal: the report and the plan follow it
growth_tasks
cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30 >/dev/null
expect "$(cb goals show)" "growing at your current job" "the goal drives study"
out="$(cb work growth)"
expect "$out" "25%; target 10%" "the share of finished work against the target"
expect "$out" "t003 [retrieval]" "the open AI task, with its area"
expect "$out" "Next moves:" "moves"
cb day plan >/dev/null
expect "$(cb report latest)" "goal:exercise" "the day plan has the goal's study block"
out="$(growth)"
jq -e '.share.now == 25 and .share.target == 10 and .moves[0].area == "python" and .lane.minutes == 30' \
  <<<"$out" >/dev/null || fail "day run reads the report on a plugin home"

# the evening keeps the day's counts
cb day end >/dev/null
expect "$(data_cat growth/days.jsonl)" '"day"' "the evening counts are saved"

# a missing native program is said in the key and the day still works
out="$(CAREERBREW_NATIVE_BIN="$SCRATCH/no-such-program" growth)"
expect "$out" '"error": "The growth report needs careerbrew-native' "the failure is shown"

# a nearer goal of another kind: the list still names the goal that drives lessons
cb goals set "Ship the export" --kind promotion --date 2026-12-01 >/dev/null
cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 45 > "$SCRATCH/set"
expect "$(cat "$SCRATCH/set")" "Your lessons already follow the new goal" "goals set says that lessons follow the goal"
out="$(cb goals show)"
expect "$out" "upcoming: Ship the export" "the nearer goal is the upcoming one"
expect "$out" "lessons follow: Grow into AI engineering [grow] · 45 min/day" "the list names the goal that drives lessons, with its minutes"

# only the owner removes a goal; then the report is gone
out="$(CAREERBREW_TEST_OWNER= cb goals remove "Grow into AI engineering" </dev/null 2>&1 || true)"
expect "$out" "only you set goals" "an agent (no terminal) cannot remove the goal"
expect "$(cb goals show)" "Grow into AI engineering" "the goal is still there"
expect "$(cb goals remove "grow into ai engineering")" "goal removed: Grow into AI engineering. Upcoming goal: Ship the export." "the owner removes it by its title"
expect "$(growth)" '"goal": null' "the removed goal is gone on the next run"
echo "ok US-133 growth goal and report"
