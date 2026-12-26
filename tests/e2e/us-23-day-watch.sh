#!/usr/bin/env bash
# US-23: a light background watcher fills my results-of-the-day list; I can pause and resume it any time.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
export CAREERBREW_NOTIFY=off
cb work note "feat: shipped search" --tags delivery >/dev/null
expect "$(cb day watch on --interval 1)" "day watcher on" "toggle on"
# The cycle saves the note first and its CPU and memory last: wait for both.
for _ in $(seq 1 50); do st="$(cb day watch status)"; grep -q note= <<<"$st" && grep -qE 'cpu [0-9]+ ms' <<<"$st" && break; sleep 0.2; done
st="$(cb day watch status)"
expect "$st" "running: True" "running"
expect "$st" "today: note=1" "result appended"
cpu="$(sed -n 's/.*cpu \([0-9][0-9]*\) ms.*/\1/p' <<<"$st" | head -1)"
mem="$(sed -n 's/.*memory \([0-9.][0-9.]*\) MB.*/\1/p' <<<"$st" | head -1)"
[ -n "$cpu" ] && [ -n "$mem" ] && awk -v c="$cpu" -v m="$mem" 'BEGIN { exit !(c < 500 && m < 120) }' ||
  fail "cycle stays under 500 ms CPU and 120 MB"
expect "$(cb day watch pause)" "paused" "pause"
cb work note "feat: while paused" --tags delivery >/dev/null; sleep 2
expect "$(cb day watch status)" "today: note=1" "nothing appended while paused"
expect "$(cb day watch resume)" "resumed" "resume"
for _ in $(seq 1 50); do grep -q note=2 <<<"$(cb day watch status)" && break; sleep 0.2; done
expect "$(cb day watch status)" "today: note=2" "resumed from checkpoint"
expect "$(cb day watch off)" "still running: False" "toggle off"
expect "$(cb day results)" "2 item(s)" "results list"
# The same results command shows remote and local timestamps on one local clock (#334).
cp -R "$FIX/plugin-acme" "$SCRATCH/plugin-results"
manifest="$SCRATCH/plugin-results/careerbrew-plugin.yaml"
sed 's/agent_may_read_business: false/agent_may_read_business: true/' "$manifest" >"$manifest.new"
mv "$manifest.new" "$manifest"
printf '%s\n' \
  '{"at": "2026-10-30T10:12:00", "id": "tz-note", "kind": "note", "title": "Later local note"}' \
  '{"at": "2026-10-30T14:11:00Z", "id": "tz-pr", "kind": "pr", "title": "Earlier remote change"}' |
  data_write day/2026-10-30.jsonl
cb plugin add "$SCRATCH/plugin-results" >/dev/null
cb config set timezone Etc/GMT+4 >/dev/null
out="$(cb day results --date 2026-10-30 --show)"
expect "$out" "10:11 [pr] Earlier remote change" "remote timestamp uses local time"
first="${out%%Earlier remote change*}"
second="${out%%Later local note*}"
[ "$second" != "$out" ] && [ "${#first}" -lt "${#second}" ] || fail "the remote change is listed before the later note: $out"
echo "ok US-23 day watch"
