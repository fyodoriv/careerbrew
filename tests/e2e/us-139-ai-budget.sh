#!/usr/bin/env bash
# US-139: the monthly AI budget. Save a usage tool's numbers, see the projection, warn when it is over.
# Synthetic amounts.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-11-20T09:00"
if [ -z "${CAREERBREW_NATIVE_BIN:-}" ]; then
  native_build || fail "careerbrew-native did not build"
  export CAREERBREW_NATIVE_BIN="$ROOT/target/release/careerbrew-native"
fi
cb init >/dev/null

expect "$(cb day budget)" "no usage saved yet" "nothing saved names the command that saves"
expect "$(cb day budget --spent 0 --limit 2000.25 --currency usd --at 2026-11-01)" "not enough data" "one reading projects nothing"
out="$(cb day budget --spent 1800 --limit 2000.25 --currency usd --at 2026-11-19)"
expect "$out" "projected 2950.00 USD by the end of November" "the projection"
expect "$out" "cheaper model at low effort" "the warning names the cheaper choices"
expect "$(cb day budget --json)" '"over":true' "json"
refute "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "2000.25" "events hold no amount"
grep -q "2000.25" "$CAREERBREW_HOME/work/ai-budget.json" && fail "work/ai-budget.json is not encrypted"

rc=0; out="$(cb day budget --spent 77.77 2>&1)" || rc=$?
[ "$rc" -eq 2 ] || fail "a part of a reading exits 2 (got $rc)"
refute "$out" "77.77" "a refusal never repeats an amount"
