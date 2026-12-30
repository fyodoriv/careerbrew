#!/usr/bin/env bash
# US-3160: exercise the native entry point with an isolated issue list.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW=2026-12-09T10:00+00:00
unset CAREERBREW_WORK_ARGS CAREERBREW_WORK_LEGACY CAREERBREW_WORK_PLAN
cb init >/dev/null
cat > "$SCRATCH/bin/gh" <<'GH'
#!/bin/sh
echo '[{"number":42}]'
GH
chmod +x "$SCRATCH/bin/gh"
expect "$(cb work brief)" "CAREERBREW_WORK_PLAN=" "plans require configuration"
export CAREERBREW_WORK_PLAN=sample/project:roadmap
out="$(cb work brief)"
expect "$out" "Continue open issue #42" "plain work finds the plan"
[ "${#out}" -lt 4000 ] || fail "brief must leave room for its final newline"
out="$(CAREERBREW_WORK_ARGS='plan another roadmap' cb work brief)"
expect "$out" "careerbrew-work-plan" "explicit plan selects its skill"
refute "$out" "Continue open issue" "explicit plan wins"
out="$(CAREERBREW_WORK_LEGACY=1 cb work brief)"
expect "$out" "Legacy: read tracks.md" "the old start is available"
cb machine set corporate --label synthetic >/dev/null
out="$(CAREERBREW_WORK_ARGS=plan cb work brief)"
expect "$out" "personal-only" "a corporate machine refuses plan"
refute "$out" "Continue open issue" "corporate work skips personal plans"
echo "PASS us-3160"
