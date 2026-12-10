#!/usr/bin/env bash
# US-481: the decision round uses an approval note for each owner's choice.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
cb work project add sample-project >/dev/null
note="T1 postpone until 2030-04-08"
expect "$(cb work project update sample-project approval "$note")" "approval update noted" "the tracker decision is recorded"
projects="$(cb work project list --json)"
expect "$projects" '"kind": "approval"' "the project carries the decision note"
refute "$projects" "$note" "restricted output hides the owner's decision text"
echo "ok US-481 decision round"
