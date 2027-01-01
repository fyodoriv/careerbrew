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

# 5. A desktop start shows one panel: one launch instruction, and no page opens on its own.
startup_problems() {  # $1 = a checkout
  local dir="$1" n
  local files=("$dir"/commands/*.md "$dir"/skills/*/SKILL.md "$dir"/skills/*/track*.md "$dir"/skills/*/parts/*.md)
  n="$(awk '/desktop\/work\.ts" start/ { count++ } END { print count+0 }' "${files[@]}")" || {
    echo "cannot read the startup instructions"
    return
  }
  [ "$n" = 1 ] || echo "panel launch instructions: $n, want 1"
  grep -hE 'open -a "?Google Chrome|run, show these local pages|also open each one as a tab|Otherwise open it locally' "${files[@]}" || true
}
[ -z "$(startup_problems "$ROOT")" ] || fail "startup text opens more than the panel: $(startup_problems "$ROOT")"
copy="$SCRATCH/startup-copy"
mkdir -p "$copy/commands" "$copy/skills/careerbrew-work-day/parts" "$copy/skills/careerbrew-indie"
cp "$ROOT/commands/work.md" "$copy/commands/"
cp "$ROOT/skills/careerbrew-work-day/parts/app.md" "$copy/skills/careerbrew-work-day/parts/"
cp "$ROOT/skills/careerbrew-work-day/tracks.md" "$copy/skills/careerbrew-work-day/"
cp "$ROOT/skills/careerbrew-indie/SKILL.md" "$copy/skills/careerbrew-indie/"
printf '%s\n' 'node "$(careerbrew where)/web/src/desktop/work.ts" start' >>"$copy/skills/careerbrew-work-day/parts/app.md"
expect "$(startup_problems "$copy")" "panel launch instructions: 2" "a second launch instruction is found"
printf '%s\n' 'Otherwise open it locally (`open -a "Google Chrome" <page>`).' >>"$copy/skills/careerbrew-indie/SKILL.md"
expect "$(startup_problems "$copy")" "Google Chrome" "an automatic outside browser is found"

echo "ok US-124"
