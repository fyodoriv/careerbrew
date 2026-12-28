#!/usr/bin/env bash
# US-124: /work is careerbrew's one main command. `day run --json` names its tracks from the machine and the settings:
# corporate setup and the work day on a corporate machine; indie, plus a job-switch study session while a search is active,
# on a personal machine. Synthetic data only: each machine is its own scratch data folder.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-12-02T10:00+00:00"
# `mode.tracks` lists the tracks in run order; the JSON keeps that order (`"tracks": [{"id": "<first>"`).

# 1. A new personal machine: the indie track only, and each other track says why it is skipped.
cb init >/dev/null
out="$(cb day run --json)"
expect "$out" '"tracks": [{"id": "indie"' "a personal machine runs the indie track first"
refute "$out" '"id": "job-switch"' "no job search: no study session"
refute "$out" '"id": "work-day"' "a personal machine has no company work day"
expect "$out" "no active job search" "the skipped job-switch track says why"

# 2. A job search starts: the study session comes first, then indie.
cb jobs search-start >/dev/null
out="$(cb day run --json)"
expect "$out" '"tracks": [{"id": "job-switch"' "an active job search puts the study session first"
expect "$out" '"id": "indie"' "indie still runs after the study session"

# 3. A corporate machine with no company plugin: setup first, then the work day; never indie or job-switch.
corp="$SCRATCH/corporate"
mkdir -p "$corp"
: > "$SCRATCH/.corporate.careerbrew-test-owner"  # #1577: test-only switches need the mark
CAREERBREW_HOME="$corp" cb init >/dev/null
CAREERBREW_HOME="$corp" cb machine set corporate --label synthetic >/dev/null
out="$(CAREERBREW_HOME="$corp" cb day run --json)"
expect "$out" '"tracks": [{"id": "corporate-setup"' "a corporate machine without a plugin sets up first"
expect "$out" '"id": "work-day"' "then the work day runs"
refute "$out" '"id": "indie"' "a corporate machine never runs indie"
refute "$out" '"id": "job-switch"' "a corporate machine never runs the job-switch track"
refute "$out" 'job-switch' "a corporate answer names no personal-only track"
out="$(CAREERBREW_HOME="$corp" CAREERBREW_WORK_ARGS="indie" cb day run --json)"
expect "$out" "personal-only" "/work indie on a corporate machine is refused by careerbrew"
expect "$out" '"tracks": [{"id": "corporate-setup"' "the refused argument keeps the corporate plan"

# 4. One command: the old entry commands are gone, and /work routes by the mode.
expect "$(ls "$ROOT/commands")" "work.md" "/work ships"
refute "$(ls "$ROOT/commands")" "indie.md" "/indie is a track of /work now"
refute "$(ls "$ROOT/commands")" "careerbrew-corporate.md" "/careerbrew-corporate is a track of /work now"
refute "$(ls "$ROOT/commands")" "careerbrew-learn.md" "/careerbrew-learn is a track of /work now"
expect "$(cat "$ROOT/commands/work.md")" "read its \`mode\` field" "/work reads the mode before any track"

echo "ok US-124"
