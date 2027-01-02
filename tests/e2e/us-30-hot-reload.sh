#!/usr/bin/env bash
# US-30: update careerbrew's code while the watcher runs; it switches over between cycles and keeps state, pause, and results.
source "$(dirname "$0")/lib.sh"
browser_story
watcher_diagnostics
cb init >/dev/null || fail "cb init"
export CAREERBREW_NOTIFY=off CAREERBREW_CODE_DIR="$SCRATCH/code"
mkdir -p "$CAREERBREW_CODE_DIR" || fail "mkdir code directory"
# Only the watcher runs from the replaceable copy. Controls stay available
# even when the next installation cannot run a watcher.
watcher="$SCRATCH/bin/careerbrew-native"
cp "$NATIVE" "$watcher" || fail "cp initial watcher"
touch -t 202001010000 "$watcher" || fail "touch initial watcher"
cb work note "feat: before update" --tags delivery >/dev/null || fail "work note before update"
CAREERBREW_NATIVE_REPO="$ROOT" CAREERBREW_NATIVE_BIN="$watcher" cb day watch on --interval 1 >/dev/null || fail "day watch on"
wait_for_watcher 50 "note=1"
pid1="$(sed -n 's/.*pid: \([0-9]*\).*/\1/p' <<<"$st")" || fail "sed watcher pid"
[[ "$pid1" =~ ^[1-9][0-9]*$ ]] || fail "the watcher has no pid"
cb day watch pause >/dev/null || fail "day watch pause"
cp "$NATIVE" "$watcher.next" || fail "cp replacement watcher"
mv "$watcher.next" "$watcher" || fail "mv replacement watcher"
wait_for_watcher 100 "code reloads: 1"
expect "$st" "code reloads: 1" "watcher reloaded the new code"
expect "$st" "state: paused" "pause survived the update"
expect "$st" "pid: $pid1" "same process (no restart gap)"
out="$(cb day watch reload)" || fail "day watch reload: $out"
expect "$out" "next safe point" "explicit reload accepted"
wait_for_watcher 100 "code reloads: 2"
expect "$st" "code reloads: 2" "explicit reload completed"
cb day watch resume >/dev/null || fail "day watch resume"
cb work note "feat: after update" --tags delivery >/dev/null || fail "work note after update"
wait_for_watcher 60 "note=2"
expect "$st" "today: note=2" "results continue after the update"
# A valid executable without the watcher protocol fails __day-watch --probe.
cp /usr/bin/false "$watcher.next" || fail "cp incompatible watcher" # macOS has no /bin/false
mv "$watcher.next" "$watcher" || fail "mv incompatible watcher"
wait_for_watcher 60 "last update:"
expect "$st" "last update: the updated binary cannot run the watcher" "the watcher reports an incompatible update"
expect "$st" "running: True  pid: $pid1  code reloads: 2" "the failed update kept the old watcher"
cb work note "feat: after rejected update" --tags delivery >/dev/null || fail "work note after rejected update"
wait_for_watcher 60 "note=3"
expect "$st" "today: note=3" "the old watcher still collects results"
# Exercise the same watcher through the authenticated panel with an unsaved answer.
# Keep this server and its files separate from the ordinary Playwright seed.
cb day watch pause >/dev/null || fail "pause before the panel check"
cp "$NATIVE" "$watcher.next" && mv "$watcher.next" "$watcher" || fail "restore the watcher"
wait_for_watcher 100 "code reloads: 3"
cp /usr/bin/false "$watcher.reject" || fail "stage a rejected update"
cp "$NATIVE" "$watcher.restore" || fail "stage a working update"
(
  port="$(story_data port)"
  cd "$ROOT/web"
  HOME="$CAREERBREW_CLIENT_HOME" CAREERBREW_WEB_DIST="$ROOT/web/dist" CAREERBREW_SERVE_TOKEN=e2e-token-not-secret "$NATIVE" serve --port "$port" >"$SCRATCH/serve.log" 2>&1 &
  served=$!
  trap 'kill "$served" 2>/dev/null || true; wait "$served" 2>/dev/null || true' EXIT
  curl -fsS --retry 10 --retry-connrefused --retry-delay 1 --max-time 10 -H "X-Careerbrew-Token: e2e-token-not-secret" \
    "http://127.0.0.1:$port/api/changes" | jq -e '.watch_reload_failed == false' >/dev/null
  out="$(env -u CAREERBREW_HOME -u CAREERBREW_CODE_DIR CAREERBREW_US30_PORT="$port" CAREERBREW_US30_BIN="$watcher" npx playwright test --reporter=line -g work_page_needs_you_first)" || { echo "$out"; exit 1; }
  expect "$out" "1 passed" "the signed-in watcher warning kept the open draft"
)
wait_for_watcher 100 "code reloads: 4"
expect "$st" "pid: $pid1" "panel recovery used the same watcher"
out="$(cb day watch off)" || fail "day watch off: $out"
expect "$out" "still running: False" "off"
echo "ok US-30 hot reload"
