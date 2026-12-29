#!/usr/bin/env bash
# US-111: native actions wrap the recorded Python rows. Rollback keeps the bare list.
source "$(dirname "$0")/lib.sh"
export COLUMNS=80 LINES=24  # the native help and registry are pinned at 80 columns
unset CAREERBREW_NATIVE CAREERBREW_NATIVE_BIN CAREERBREW_ROUTE_ACTIONS

command -v cargo >/dev/null || fail "cargo is needed to build careerbrew-native (scripts/setup.sh installs the Rust toolchain)"
native_build || fail "careerbrew-native did not build"
native="$ROOT/target/release/careerbrew-native"
[ -x "$native" ] || fail "no $native after the build"
# A wrapper that marks each native run, then runs the real binary with the same argv.
wrapper="$SCRATCH/bin/careerbrew-native"
printf '#!/bin/sh\necho ran >> "%s"\nexec "%s" "$@"\n' "$SCRATCH/native-ran" "$native" > "$wrapper"
chmod +x "$wrapper"

# 1. Python: the env override rolls actions back to Python.
grep -qx "actions native" "$ROOT/config/native-routes.txt" || fail "the committed route for actions is not native"
CAREERBREW_ROUTE_ACTIONS=python CAREERBREW_NATIVE_BIN="$wrapper" cb actions --json > "$SCRATCH/python.json"
[ ! -e "$SCRATCH/native-ran" ] || fail "the python override ran the native binary"
[ "$(wc -c < "$SCRATCH/python.json")" -gt 1000 ] || fail "python actions --json printed too little"
jq -e 'type == "array"' "$SCRATCH/python.json" >/dev/null || fail "Python rollback needs the recorded list"

# 2. Native: the committed route table sends actions to careerbrew-native.
CAREERBREW_NATIVE_BIN="$wrapper" cb actions --json > "$SCRATCH/native.json"
[ "$(wc -l < "$SCRATCH/native-ran")" -eq 1 ] || fail "the default route did not run careerbrew-native once"
# Intentional difference (#3202). Add the review field and hint only to the two group actions.
jq -n --indent 1 '{name:"review",flag:"--review",kind:"text",choices:null,required:false,many:false,help:"eight-character code from the group preview",default:null}' | sed 's/^/   /' > "$SCRATCH/review.json"
sed -e 's/the count you showed> only/the count you showed> --review <preview code> only/' -e '/the group now holds another number/{
  n
  n
  s/}$/},/
  r '"$SCRATCH/review.json"'
}' "$SCRATCH/python.json" > "$SCRATCH/reviewed.json"
printf '{"actions": %s}\n' "$(cat "$SCRATCH/reviewed.json")" > "$SCRATCH/expected.json"
cmp -s "$SCRATCH/expected.json" "$SCRATCH/native.json" || fail "native .actions must preserve the recorded rows"

# 3. Rollback: the kill switch and a missing binary each print the same bytes from Python.
CAREERBREW_NATIVE=off CAREERBREW_NATIVE_BIN="$wrapper" cb actions --json > "$SCRATCH/off.json"
[ "$(wc -l < "$SCRATCH/native-ran")" -eq 1 ] || fail "a rollback still ran careerbrew-native"
CAREERBREW_NATIVE_BIN="$SCRATCH/no-such-binary" cb actions --json > "$SCRATCH/missing.json"
for mode in off missing; do
  cmp -s "$SCRATCH/python.json" "$SCRATCH/$mode.json" || fail "rollback mode $mode differs from the python route"
done
event_seen cli.native_fallback
refute "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "no-such-binary" "the fallback event names no path"

# Error case: native refuses argv outside its pilot (exit 64); Python runs it and logs the refusal.
printf '#!/bin/sh\necho "native: unsupported argv" >&2\nexit 64\n' > "$SCRATCH/bin/refuse"
chmod +x "$SCRATCH/bin/refuse"
CAREERBREW_ROUTE_ACTIONS=native CAREERBREW_NATIVE_BIN="$SCRATCH/bin/refuse" cb actions --json > "$SCRATCH/refused.json"
cmp -s "$SCRATCH/python.json" "$SCRATCH/refused.json" || fail "a native refusal did not fall back to the python output"
event_seen cli.native_unsupported
echo "ok US-111"
