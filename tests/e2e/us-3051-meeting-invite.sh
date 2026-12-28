#!/usr/bin/env bash
# US-3051: a meeting made from a thread is noted on the project, and restricted output hides the note.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
cb work project add sample-project >/dev/null
note="meeting created: 2030-04-02 https://calendar.example.com/event/3051"
expect "$(cb work project update sample-project approval "$note")" "approval update noted" "the created meeting is recorded"
projects="$(cb work project list --json)"
expect "$projects" '"kind": "approval"' "the project carries the note"
refute "$projects" "$note" "restricted output hides the note's text"
skill="$(<"$ROOT/skills/careerbrew-meeting-invite/SKILL.md")"
expect "$skill" 'careerbrew work project update <project> approval' "the skill records with the tested command"
echo "ok US-3051 meeting invite"
