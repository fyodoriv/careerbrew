#!/usr/bin/env bash
# US-111: exercise the installed launcher with retired switches and failed starts.
source "$(dirname "$0")/lib.sh"
export COLUMNS=80 LINES=24
unset CAREERBREW_NATIVE CAREERBREW_NATIVE_BIN CAREERBREW_ROUTE_ACTIONS
native_build || fail "careerbrew-native did not build"
export HOME="$CAREERBREW_CLIENT_HOME" CAREERBREW_BIN_DIR="$SCRATCH/bin"
checkout="$SCRATCH/checkout"
program="$checkout/target/release/careerbrew-native"
launcher="$CAREERBREW_BIN_DIR/careerbrew"
mkdir -p "$(dirname "$program")"
ln -s "$NATIVE" "$program"
bash "$ROOT/scripts/install-launcher.sh" --native "$checkout"
grep -qx "actions native" "$ROOT/config/native-routes.txt" || fail "actions route changed"

# The frozen answer is an expectation only. Every response comes from the launcher.
capture="$ROOT/xtask/tests/fixtures/capture"
revision="$(awk -F'"' '/^ *\("/{print $2; exit}' "$capture/catalog-chain.in")"
printf '{"actions": %s}\n' "$(cat "$capture/actions-reference-$revision.json")" > "$SCRATCH/expected.json"
"$launcher" actions --json > "$SCRATCH/native.json"
cmp -s "$SCRATCH/expected.json" "$SCRATCH/native.json" || fail "catalog bytes changed"
event_seen cli.start

status=0
bash "$ROOT/scripts/install-launcher.sh" --python "$checkout" > "$SCRATCH/rejected" 2>&1 || status=$?
[ "$status" = 64 ] || fail "retired rollback switch returned $status"
expect "$(cat "$SCRATCH/rejected")" "Nothing was changed" "rollback leaves the launcher installed"
CAREERBREW_NATIVE=off CAREERBREW_ROUTE_ACTIONS=python "$launcher" actions --json > "$SCRATCH/legacy.json"
cmp -s "$SCRATCH/native.json" "$SCRATCH/legacy.json" || fail "retired overrides changed the catalog"

mv "$program" "$SCRATCH/saved-link"
status=0
"$launcher" actions --json > "$SCRATCH/missing" 2>&1 || status=$?
[ "$status" = 1 ] || fail "missing program returned $status"
expect "$(cat "$SCRATCH/missing")" "scripts/native-program.sh" "missing program names the repair"
printf '#!/bin/sh\nexit 64\n' > "$program"
chmod +x "$program"
status=0
"$launcher" actions --json > "$SCRATCH/refused" || status=$?
[ "$status" = 64 ] && [ ! -s "$SCRATCH/refused" ] || fail "native refusal was replaced"
refute "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "cli.native_fallback" "no fallback event"
echo "ok US-111"
