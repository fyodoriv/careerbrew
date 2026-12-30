#!/usr/bin/env bash
# US-30: update careerbrew's code while the watcher runs; it switches over between cycles and keeps state, pause, and results.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
export CAREERBREW_NOTIFY=off CAREERBREW_CODE_DIR="$SCRATCH/code"
mkdir -p "$CAREERBREW_CODE_DIR"
# Only the watcher runs from the replaceable copy. Controls stay available
# even when the next installation cannot run a watcher.
watcher="$SCRATCH/bin/careerbrew-native"
cp "$NATIVE" "$watcher"
touch -t 202001010000 "$watcher"
cb work note "feat: before update" --tags delivery >/dev/null
CAREERBREW_NATIVE_REPO="$ROOT" CAREERBREW_NATIVE_BIN="$watcher" cb day watch on --interval 1 >/dev/null
for _ in $(seq 1 50); do grep -q "note=1" <<<"$(cb day watch status)" && break; sleep 0.2; done
pid1="$(cb day watch status | sed -n 's/.*pid: \([0-9]*\).*/\1/p')"
[[ "$pid1" =~ ^[1-9][0-9]*$ ]] || fail "the watcher has no pid"
cb day watch pause >/dev/null
cp "$NATIVE" "$watcher.next"
mv "$watcher.next" "$watcher"
for _ in $(seq 1 100); do grep -q "code reloads: 1" <<<"$(cb day watch status)" && break; sleep 0.2; done
st="$(cb day watch status)"
expect "$st" "code reloads: 1" "watcher reloaded the new code"
expect "$st" "state: paused" "pause survived the update"
expect "$st" "pid: $pid1" "same process (no restart gap)"
expect "$(cb day watch reload)" "next safe point" "explicit reload accepted"
for _ in $(seq 1 100); do grep -q "code reloads: 2" <<<"$(cb day watch status)" && break; sleep 0.2; done
expect "$(cb day watch status)" "code reloads: 2" "explicit reload completed"
cb day watch resume >/dev/null
cb work note "feat: after update" --tags delivery >/dev/null
for _ in $(seq 1 60); do grep -q "note=2" <<<"$(cb day watch status)" && break; sleep 0.2; done
expect "$(cb day watch status)" "today: note=2" "results continue after the update"
# A valid executable without the watcher protocol fails __day-watch --probe.
cp /usr/bin/false "$watcher.next" # macOS has no /bin/false
mv "$watcher.next" "$watcher"
for _ in $(seq 1 60); do grep -q "last update:" <<<"$(cb day watch status)" && break; sleep 0.2; done
st="$(cb day watch status)"
expect "$st" "last update: the updated binary cannot run the watcher" "the watcher reports an incompatible update"
expect "$st" "running: True  pid: $pid1  code reloads: 2" "the failed update kept the old watcher"
cb work note "feat: after rejected update" --tags delivery >/dev/null
for _ in $(seq 1 60); do grep -q "note=3" <<<"$(cb day watch status)" && break; sleep 0.2; done
expect "$(cb day watch status)" "today: note=3" "the old watcher still collects results"
expect "$(cb day watch off)" "still running: False" "off"
echo "ok US-30 hot reload"
