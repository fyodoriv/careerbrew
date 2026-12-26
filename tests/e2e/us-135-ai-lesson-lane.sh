#!/usr/bin/env bash
# US-135: a growth goal opens one AI lesson lane a day on a corporate machine. All made up.
source "$(dirname "$0")/lib.sh"
growth_home
expect "$(growth)" '"lane": null' "no goal, no lesson lane"
cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30 >/dev/null
out="$(growth)"
expect "$out" '"id": "ai-lessons"' "the goal opens the lesson lane"
expect "$out" '"minutes": 30' "the lane holds the goal's minutes"
expect "$out" '"state": "open"' "nothing studied yet"
expect "$out" '"finish": "careerbrew teach complete <step-id>"' "the lane names how a lesson ends"

# one lesson through the CLI, then the next step, with the minutes logged
left() { growth | "$ROOT/.venv/bin/python" -c 'import json,sys; print(json.load(sys.stdin)["lane"]["minutes_left"])'; }
step_id() { sed -n 's/.*"id": "\([^"]*\)".*/\1/p' <<<"$1" | tail -1; }
before="$(left)"
out="$(cb teach next --json)"
expect "$out" '"kind": "lesson"' "the first step is a lesson"
refute "$out" "when would you use" "the lesson asks about its own trap, not the general question"
first="$(step_id "$out")"
out="$(cb teach complete "$first" --confirm yes --seconds 300)"
out="$(cb teach next --json)"
[ "$(step_id "$out")" != "$first" ] || fail "the next step is a different step"
[ "$(left)" -eq "$((before - 5))" ] || fail "the lane counts the logged minutes"

# the four agent platform topics: the course takes them and records an answer
out="$(growth_course)"
for concept in ag-mcp cx-memory pr-gateway pr-host; do
  expect "$out" "$concept: correct" "the course records the answer on $concept"
done

# changed minutes, then a goal of another kind: the lane follows on the next run
cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 45 >/dev/null
expect "$(growth)" '"minutes": 45' "the lane follows the changed minutes"
cb goals set "Ship the export" --kind custom >/dev/null
out="$(growth)"
expect "$out" '"goal": null' "a goal of another kind replaces it"
expect "$out" '"lane": null' "without the goal the lane closes"
echo "ok US-135 AI lesson lane"
