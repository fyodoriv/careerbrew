#!/usr/bin/env bash
# US-31: careerbrew pivots when the promotion ladder, a plugin, or a company's process changes.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
export CAREERBREW_NOTIFY=off
cp -R "$FIX/plugin-acme" "$SCRATCH/acme"
cb plugin add "$SCRATCH/acme" >/dev/null
expect "$(cb changes)" "first run only records a baseline" "baseline"
expect "$(cb changes)" "no changes" "nothing changed"
ladder="$SCRATCH/acme/ladders/acme-eng.yaml"
sed 's/expect: {e4: 1, e5: 3}/expect: {e4: 2, e5: 5}/g' "$ladder" >"$ladder.new"
mv "$ladder.new" "$ladder"
cb plugin add "$SCRATCH/acme" >/dev/null   # company updated its promotion criteria
out="$(cb changes)"
expect "$out" "changed: ladder acme-eng" "ladder change detected"
expect "$out" "promotion case re-assessed" "pivot: promo re-assessed and plan rebuilt"
[ -s "$CAREERBREW_HOME/changes/events.jsonl" ] || fail "pivot event recorded"

# A user ladder can trigger the offline path without an installed plugin.
(
  export CAREERBREW_HOME="$SCRATCH/offline" CAREERBREW_NOW="2026-11-20T10:00:00"
  mkdir -p "$CAREERBREW_HOME/ladders"
  : > "$SCRATCH/.offline.careerbrew-test-owner"  # #1577: test-only switches need the mark
  : > "$CAREERBREW_HOME/.plaintext"
  cb changes >/dev/null
  cp "$FIX/plugin-acme/ladders/acme-eng.yaml" "$CAREERBREW_HOME/ladders/acme-eng.yaml"
  expect "$(cb changes)" "added: ladder acme-eng -> promotion case re-assessed" "user ladder triggers an offline replan"
  [ -s "$CAREERBREW_HOME/out/promo-generic-swe-senior.md" ] || fail "promotion document rebuilt"
  [ -s "$CAREERBREW_HOME/day/plan-2026-11-20.json" ] || fail "day plan rebuilt"
  event_seen work.promo
  event_seen day.plan
  expect "$(cb changes)" "no changes" "the same ladder snapshot is quiet"
  [ "$(grep -c promo_coverage "$CAREERBREW_HOME/metrics.jsonl")" -eq 1 ] || fail "one coverage row after replay"
)
echo "ok US-31 changes"
