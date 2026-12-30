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
# Exercise the printed argv with synthetic programs only.
cat > "$SCRATCH/bin/codex" <<'STUB'
#!/bin/sh
if [ "$*" = "--disable apps mcp list --json" ]; then
  echo '[{"enabled":true,"name":"sample","transport":{"type":"stdio"}},{"enabled":true,"name":"other","transport":{"type":"streamable_http"}}]'
else
  printf '%s\n' "$@"
fi
STUB
chmod +x "$SCRATCH/bin/codex"
cp "$SCRATCH/bin/codex" "$SCRATCH/bin/claude"
for host in codex claude; do
  out="$(cb work start --host "$host" --issue 42)"
  expect "$out" "Work only on issue #42" "one worker for one issue"
  expect "$out" "fresh review" "keep the merge rule"
  argv="$(PATH="$SCRATCH/bin:$PATH" bash -c "${out%%$'\n'*}")"
  [ "${argv##*$'\n'}" = "${out#*$'\n'}" ] || fail "pass the complete message once"
  if [ "$host" = codex ]; then
    expect "$argv" "mcp_servers.sample.enabled=false" "skip the stdio server"
    expect "$argv" "mcp_servers.other.enabled=false" "skip the HTTP server"
  fi
done
cb machine set corporate --label synthetic >/dev/null
out="$(CAREERBREW_WORK_ARGS=plan cb work brief)"
expect "$out" "personal-only" "a corporate machine refuses plan"
refute "$out" "Continue open issue" "corporate work skips personal plans"
echo "PASS us-3160"
