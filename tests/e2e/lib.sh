#!/usr/bin/env bash
# Migration proof (#2246, #2767): run the hosted e2e part with no_python=true and
# suites="us-37-web-api us-64-fast-views us-67-run-pages us-71-web-sign-in".
# Each file must pass both runs. A dropped exit status still counts as an interpreter attempt.
# Shared e2e helpers (not a story file). Each story runs the real CLI against a
# fresh synthetic data root in a temp dir, so the user's private/ is never touched.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
FIX="$ROOT/tests/fixtures"
SCRATCH="${TMPDIR:-/tmp}"  # a Mac ends TMPDIR with a slash; a double slash breaks path comparisons
SCRATCH="$(mktemp -d "${SCRATCH%/}/careerbrew-e2e.XXXXXX")"
trap 'rm -rf "$SCRATCH"' EXIT
# Never the Keychain key, never the real endpoint: no test sends telemetry (US-89).
export CAREERBREW_POSTHOG_KEY="" CAREERBREW_POSTHOG_PERSONAL_KEY="" CAREERBREW_TELEMETRY_URL="http://127.0.0.1:9"
export CAREERBREW_HOME="$SCRATCH/data" CAREERBREW_LLM=off CAREERBREW_EVENTS=on
export CAREERBREW_PUBLIC_CARDS="$SCRATCH/public-cards"  # a story can publish cards: never into an inherited folder
export CAREERBREW_KEY_FILE="$SCRATCH/key/backup.key" CAREERBREW_BACKUP_DIRS="$SCRATCH/backups" CAREERBREW_PAIR_KEY_FILE="$SCRATCH/key/pair.key"
export CAREERBREW_COMMANDS_DIR="$SCRATCH/commands"
# Plugin command deployment is an external integration: never touch owner config in a story.
mkdir -p "$SCRATCH/bin" "$SCRATCH/client-home"
export CAREERBREW_CLIENT_HOME="$SCRATCH/client-home"
cat > "$SCRATCH/bin/agentbrew" <<'AGENTBREW'
#!/bin/sh
[ "$*" = "sync --only commands" ] || exit 2
[ -f Agentfile.yaml ] || exit 3
AGENTBREW
chmod +x "$SCRATCH/bin/agentbrew"
export PATH="$SCRATCH/bin:$PATH"
export CAREERBREW_CODEX_CONFIG="$CAREERBREW_CLIENT_HOME/.codex/config.toml"
export CAREERBREW_CLAUDE_CONFIG="$CAREERBREW_CLIENT_HOME/.claude.json"

export CAREERBREW_EXTRA_KNOWLEDGE=0  # only the base knowledge set (5 sample companies): the same result with or without the optional batch files
export TZ="Etc/GMT+4"  # the zone an empty `timezone` setting falls back to: fixed UTC-4, no place name
export XDG_STATE_HOME="$SCRATCH/state"  # checkup runs (issue #232): never the owner's ~/.local/state
: > "$SCRATCH/.data.careerbrew-test-owner"
export CAREERBREW_TEST_OWNER=1  # e2e scripts act as the owner (adds tasks, sets goals); agent paths unset it
CANARY_PERSON="CANARY-PERSON-7Q"
CANARY_EMPLOYER="CANARY-EMPLOYER-3X"

# The normal run blocks interpreter commands in each story's private bin.
# scripts/e2e.sh also replaces absolute paths in its hosted report. Only the
# exact exit-64 rows in handovers.tsv can use the checkout's console script.
NATIVE="$ROOT/target/release/careerbrew-native"
unset E2E_PYTHON_STARTS E2E_HANDOVERS E2E_PRACTICE_BLOCKER
if [ -n "${E2E_LOGS:-}" ] && [ -f "$E2E_LOGS/.e2e-runner" ] && [ ! -L "$E2E_LOGS/.e2e-runner" ]; then
  export E2E_PYTHON_STARTS="$E2E_LOGS/python-starts"
  E2E_HANDOVERS="$E2E_LOGS/$(basename "$0" .sh).handovers"
  export E2E_HANDOVERS
fi
python_start() { # python_start <by> <command words>
  [ -z "${E2E_PYTHON_STARTS:-}" ] || printf '%s\t%s\t%s\n' "$(basename "$0" .sh)" "$*" "${E2E_WHY:-}" >> "$E2E_PYTHON_STARTS"
}
# The invocation without its values: the command words and flag names.
shape_of() {
  local word out=""
  for word in "$@"; do
    case "$word" in
      --*) word="${word%%=*}"; [[ $word =~ ^--[a-z][a-z-]*$ ]] || continue ;;
      *) [[ $word =~ ^[a-z][a-z-]*$ ]] || continue ;;
    esac
    out+="${out:+ }$word"
  done
  printf '%s\n' "${out:-start}"
}
# Why the program handed over: the one sentence of config/handover-ledger.csv that it named.
why_of() {
  if grep -q '^refused: possible causes' "$1"; then echo "possible causes"; return; fi
  local sentence
  sentence="$(sed -n 's/^refused: - //p' "$1" | head -1)"
  echo "${sentence:-no sentence}"
}
handed_over() { # handed_over <why> <command words>
  local why="$1"; shift
  [ -z "${E2E_HANDOVERS:-}" ] || printf '%s\t%s\n' "$(shape_of "$@")" "$why" >> "$E2E_HANDOVERS"
}
# The runner checks the hand-over log even when a story ignores the exit code.
# Use a separate entry for direct attempts. No such entry is a ledger row.
if [ -n "${E2E_HANDOVERS:-}" ]; then
  for tool in python python3 uv uvx; do
    cat > "$SCRATCH/bin/$tool" <<'BLOCK'
#!/bin/sh
printf '%s\tdirect start\n' "${0##*/}" >> "$E2E_HANDOVERS"
exit 127
BLOCK
    chmod +x "$SCRATCH/bin/$tool"
  done
  # Only the practice adapter skips this file. Direct calls still hit it.
  case "${0##*/}" in
    us-45-teacher.sh|us-46-exercises.sh|us-49-mistakes.sh|us-72-every-control.sh)
      export E2E_PRACTICE_BLOCKER="$SCRATCH/bin/python3" ;;
  esac
fi
export CAREERBREW_NATIVE_PYTHON=off
handover_cb() {
  local row
  row="$(printf "%s\t%s\t%s" "$(basename "$0" .sh)" "$(shape_of "$@")" "$E2E_WHY")"
  handed_over "$E2E_WHY" "$@"
  if ! grep -qxF -- "$row" "$ROOT/tests/e2e/handovers.tsv"; then
    printf "unlisted native hand-over: %s\n" "$row" >&2
    return 64
  fi
  python_start "${1:-start}" "${2:-}"
  HOME="$CAREERBREW_CLIENT_HOME" "$ROOT/.venv/bin/careerbrew" "$@"
}
# Replay stdin only for a listed hand-over.
reads_stdin() {
  case "${1:-} ${2:-}" in "drill session"|"cards review"|"day sessions-page"|"pair join"|"work live") return 0 ;; esac
  local word
  for word in "$@"; do [ "$word" != - ] || return 0; done
  return 1
}
# All Python routes replay the frozen bare list, including fallback (#57).
recorded_actions_json() {
  local capture="$ROOT/xtask/tests/fixtures/capture" revision
  revision="$(awk -F'"' '/^ *\("/{print $2; exit}' "$capture/catalog-chain.in")"
  [ -n "$revision" ] || fail "no frozen actions revision"
  cat "$capture/actions-reference-$revision.json"
}
actions_json() {
  local selected="${CAREERBREW_NATIVE_BIN:-$NATIVE}" status=0 event reason route
  route="${CAREERBREW_ROUTE_ACTIONS:-}"
  case "$route" in
    python|native) ;;
    *) route="$(awk '$1 == "actions" {print $2}' "$ROOT/config/native-routes.txt")" ;;
  esac
  if [ "${CAREERBREW_NATIVE:-}" = off ] || [ "$route" = python ]; then
    recorded_actions_json
    return
  fi
  if [ -x "$selected" ]; then
    HOME="$CAREERBREW_CLIENT_HOME" "$selected" actions --json || status=$?
    [ "$status" = 64 ] && [ "$selected" != "$NATIVE" ] || return "$status"
    event=cli.native_unsupported reason=legacy
  else
    event=cli.native_fallback reason=binary
  fi
  # The story dispatcher owns these routing events. Never include the
  # executable path, arguments or the child's diagnostic in the event.
  if [ "${CAREERBREW_EVENTS:-}" = on ]; then
    mkdir -p "$CAREERBREW_HOME/logs"
    printf '{"event": "%s", "command": "actions", "reason": "%s", "via": "cli", "ts": "%s"}\n' \
      "$event" "$reason" "$(date -u +%FT%TZ)" >> "$CAREERBREW_HOME/logs/events.jsonl"
  fi
  recorded_actions_json
}
cb() {
  if [ "$#" = 2 ] && [ "$1" = actions ] && [ "$2" = --json ]; then actions_json; return; fi
  local status=0
  local program="${CAREERBREW_NATIVE_BIN:-$NATIVE}"
  [ -x "$program" ] || program="$NATIVE"
  [ -x "$program" ] || fail "no native program at $program (scripts/build-native.sh)"
  case "${1:-start} ${2:-}" in
    start\ *|checkup\ *|serve\ *|"ops run"|"ops install")
      HOME="$CAREERBREW_CLIENT_HOME" "$program" "$@" || status=$?
      if [ "$status" = 64 ]; then E2E_WHY=streamed handover_cb "$@"; return; fi
      return "$status" ;;
  esac
  local errors piped=""
  errors="$(mktemp "$SCRATCH/cb-errors.XXXXXX")"
  if [ ! -t 0 ] && reads_stdin "$@"; then
    piped="$(mktemp "$SCRATCH/cb-stdin.XXXXXX")"
    cat > "$piped"
    HOME="$CAREERBREW_CLIENT_HOME" "$program" "$@" < "$piped" 2>"$errors" || status=$?
  else
    HOME="$CAREERBREW_CLIENT_HOME" "$program" "$@" 2>"$errors" || status=$?
  fi
  if [ "$status" = 64 ]; then
    local E2E_WHY
    E2E_WHY="$(why_of "$errors")"
    rm -f "$errors"
    status=0
    if [ -n "$piped" ]; then handover_cb "$@" < "$piped" || status=$?; else handover_cb "$@" || status=$?; fi
  else
    cat "$errors" >&2
  fi
  rm -f "$errors" ${piped:+"$piped"}
  return "$status"
}
# Build the release program. scripts/build-native.sh does nothing when it is current, and otherwise
# puts the new one in place with one rename, so a story beside this one never finds it half written.
native_build() { bash "$ROOT/scripts/build-native.sh" >&2; }
fail() { echo "FAIL: $*" >&2; exit 1; }

# Only the two background watcher stories opt in. Keep the log until after
# the failure message, including when expect calls fail directly.
watcher_diagnostics() {
  trap 'fail "watcher story line $LINENO: $BASH_COMMAND"' ERR
  trap 'if [ "$?" -ne 0 ]; then
    echo "watcher.log (last 20 lines):" >&2
    if [ -s "$CAREERBREW_HOME/logs/watcher.log" ]; then
      tail -n 20 "$CAREERBREW_HOME/logs/watcher.log" >&2 || :
    else
      echo "no watcher output yet" >&2
    fi
  fi
  rm -rf "$SCRATCH"' EXIT
}

# Leave the matching status in the story's st so assertions see the same cycle.
wait_for_watcher() {
  local tries="$1" pattern="$2" required="${3:-}" i
  for ((i=0; i<=tries; i++)); do
    st="$(cb day watch status)" || fail "day watch status waiting for $pattern: $st"
    if [[ $st =~ $pattern && $st == *"$required"* ]]; then return 0; fi
    if ((i < tries)); then sleep 0.2 || fail "sleep waiting for $pattern"; fi
  done
  fail "day watch status timed out waiting for ${required:+$required and }$pattern: $st"
}
# A here-string, not `printf | grep -q`: with pipefail, grep -q exiting on an early
# match sent SIGPIPE to printf and failed the pipe (test: xtask/tests/story_controls.rs).
expect() { # expect <haystack> <needle> <message>
  grep -qF -- "$2" <<<"$1" || { printf '%s\n' "$1" >&2; fail "$3 (missing: $2)"; }
}
# expect_tests <cargo test output> <test name>...: each named test ran and passed.
# A filter that matches nothing also prints "test result: ok".
expect_tests() {
  # US-71 combines both streams. A server prefix can share a line with the result (#3522).
  local out="$1" name
  shift
  for name in "$@"; do
    grep -qE "^(careerbrew serve: )?test ([a-z0-9_]+::)*$name \.\.\. ok\$" <<<"$out" || { printf '%s\n' "$out" >&2; fail "test $name did not pass"; }
  done
}
refute() {
  if grep -qF -- "$2" <<<"$1"; then printf '%s\n' "$1" >&2; fail "$3 (found: $2)"; fi
}
# Data files are encrypted at rest: read them decrypted, the way careerbrew does (xtask/src/bin/story-data.rs).
story_data() {
  local bin
  bin="$(xtask_tool story-data)" || return 2
  "$bin" "$@"
}
data_cat() { story_data cat "$1"; }
data_write() { story_data write "$1"; }
# True when a data file holds the term once decrypted (a leak check must not pass because of
# ciphertext). A read that fails stops the story: it is not "not found".
data_has() {
  local status=0
  story_data has "$1" || status=$?
  [ "$status" -le 1 ] || fail "data_has could not read the data folder (status $status)"
  return "$status"
}
event_seen() { grep -q "\"event\": \"$1\"" "$CAREERBREW_HOME/logs/events.jsonl" || fail "event $1 not logged"; }
# xtask_tool <bin>: build one careerbrew-xtask repository check (check-sources, check-stories) and print its path.
# The checks read the folder they run in, so run the binary from the repo root or a scratch copy (rust-27b, #452).
built_tool() { # <package> <bin>: build a debug program and print its path
  command -v cargo >/dev/null || fail "cargo is needed to build $2 (scripts/setup.sh installs the Rust toolchain)"
  (cd "$ROOT" && cargo build --quiet --locked -p "$1" --bin "$2") >&2 || fail "$2 did not build"
  local target="${CARGO_TARGET_DIR:-target}"
  [[ $target == /* ]] || target="$ROOT/$target"  # cargo ran in $ROOT, the story may not
  local bin="$target/debug/$2"
  [ -x "$bin" ] || fail "no $bin after the build"
  printf '%s\n' "$bin"
}
xtask_tool() { built_tool careerbrew-xtask "$1"; }
# A story that runs Playwright calls this first: a free port and an output folder of its own
# (web/test-results/<story>/, screenshots included), so browser stories run in parallel (scripts/e2e.sh).
# It also gets a Playwright compile cache of its own, removed with SCRATCH. Playwright 1.59 writes a cache entry in
# place, so a run beside another on a cold cache could read it empty and list that spec with 0 tests and no error
# (task us75-list-count-cold-start). Fixed upstream in 1.62 (microsoft/playwright#41739); drop this line after an upgrade.
browser_story() {
  export CAREERBREW_E2E_OUT="$ROOT/web/test-results/$(basename "$0" .sh)"
  CAREERBREW_E2E_PORT="$(story_data port)"
  export CAREERBREW_E2E_PORT PWTEST_CACHE_DIR="$SCRATCH/playwright-cache"
  CAREERBREW_WEB_SEED_BIN="$(xtask_tool web-seed)"  # the seed, built outside a server's start limit
  CAREERBREW_STORY_DATA_BIN="$(dirname "$CAREERBREW_WEB_SEED_BIN")/story-data"
  export CAREERBREW_WEB_SEED_BIN CAREERBREW_STORY_DATA_BIN
  # The Next step server of web/playwright.config.ts runs these two, beside the seed.
  local debug
  debug="$(dirname "$CAREERBREW_WEB_SEED_BIN")"
  if [ -x "$NATIVE" ] && (cd "$ROOT" && CAREERBREW_NATIVE_BIN="$NATIVE" bash scripts/build-native.sh --check-source); then
    echo "browser story: using current release CLI" >&2
    (cd "$ROOT" && cargo build --quiet --locked -p careerbrew-web --bin web-component) >&2 || fail "the web front did not build"
    # Both programs look beside their own executable. Keep this story's links out of Cargo's output.
    local bin="$SCRATCH/web-bin" file
    mkdir -p "$bin"
    for file in "$debug/web-seed" "$debug/web-component" "$NATIVE" "$NATIVE.key"; do
      # The second browser run of one story finds its links here.
      [ "$file" -ef "$bin/${file##*/}" ] || ln -f "$file" "$bin/" 2>/dev/null || cp -f "$file" "$bin/"
    done
    CAREERBREW_WEB_SEED_BIN="$bin/web-seed"
  else
    (cd "$ROOT" && cargo build --quiet --locked -p careerbrew-web --bin web-component -p careerbrew-cli --bin careerbrew-native) >&2 || fail "the native web programs did not build"
  fi
  # Build the health helper here: Playwright gives a server 180 s, and another story's build can hold cargo longer (#2003).
  CAREERBREW_LIVE_HEALTH_BIN="$(xtask_tool live-health-fixture)"
  export CAREERBREW_LIVE_HEALTH_BIN
}
# pw_total <test dir> [playwright args...]: print how many tests `npx playwright test [args] --list` finds, run in web/.
# It fails, and shows the list with its stderr, when the list fails or has no test from a spec file in <test dir>.
pw_total() {
  local dir="$1" list spec missing=""; shift
  list="$(npx playwright test "$@" --list 2>&1)" || { printf '%s\n' "$list" >&2; fail "Playwright lists the tests in $dir/"; }
  for spec in "$dir"/*.spec.ts; do
    grep -qF " $(basename "$spec"):" <<<"$list" || missing="$missing $(basename "$spec")"
  done
  [ -z "$missing" ] || { printf '%s\n' "$list" >&2; fail "Playwright lists a test from every spec file in $dir/ (none from:$missing)"; }
  sed -n 's/^Total: \([0-9]*\) tests.*/\1/p' <<<"$list"
}

# Check this shard's execution and the control inventory when its spec ran.
browser_shard_receipts() {
  local mode receipts
  refute "$1" "skipped" "no browser test is skipped"
  refute "$1" "flaky" "no browser test passed only on a retry"
  receipts="$(xtask_tool careerbrew-xtask)" || fail "the receipts check did not build"
  "$receipts" browser-test-receipts "$SCRATCH/discovery.json" "$SCRATCH/execution.json" || fail "each discovered browser test passed once"
  if grep -qE '"file":[[:space:]]*"controls\.spec\.ts"' "$SCRATCH/discovery.json"; then
    for mode in personal corporate; do
      [ -s "$CAREERBREW_E2E_OUT/controls-$mode.json" ] || fail "the control inventory on a $mode machine"
    done
    grep -q '"Week: date Due date"' "$CAREERBREW_E2E_OUT/controls-personal.json" || fail "the inventory lists controls by accessible name"
  fi
}

# `careerbrew open` and `notify open` start the web app in the background and hand its link to the
# browser: a fake browser ($BROWSER, read by Python's webbrowser) logs the link, a free port keeps the
# real 8765 alone, and web_stop stops the server the story started (call it from the story's trap).
fake_browser() {
  export FAKE_BROWSER_LOG="$SCRATCH/browser.log"
  # exit 0 always: a failing browser makes Python's webbrowser try the next one, the real browser
  printf '#!/bin/sh\nprintf "%%s\\n" "$1" >> "%s"\nexit 0\n' "$FAKE_BROWSER_LOG" > "$SCRATCH/fake-browser"
  chmod +x "$SCRATCH/fake-browser"
  export BROWSER="$SCRATCH/fake-browser"
  cb config set serve_port "$(story_data port)" >/dev/null
}
web_stop() {
  local pid
  pid="$(data_cat day/web.json 2>/dev/null | story_data field pid 2>/dev/null || true)"
  [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
  [ -n "$pid" ] && printf '{}' | data_write day/web.json  # a second call (the trap) must not kill a reused pid
  return 0
}

seed_jobs() { # a profile and three synthetic career-ops evaluation reports (tests/fixtures/career-ops)
  cb init >/dev/null
  mkdir -p "$CAREERBREW_HOME/career-ops"
  cp -R "$FIX/career-ops/reports" "$FIX/career-ops/data" "$CAREERBREW_HOME/career-ops/"
  cat > "$CAREERBREW_HOME/profile.yaml" <<YAML
name: $CANARY_PERSON
employer: $CANARY_EMPLOYER
current_level: 3
target_salary: 180000
remote_preference: remote
skills: {python: 4, typescript: 3, sql: 3}
want_to_learn: [llm, rust]
YAML
}

seed_repo() { # seed_repo <dir>: a git repo with commits by me@example.com
  local repo="$1"; mkdir -p "$repo"; git init -q -b main "$repo"
  local i=0
  for msg in "feat: launch export" "feat: ship search" "fix: flaky checkout test" "docs: design doc for queue" "perf: cut p99 latency 40%"; do
    i=$((i + 1)); echo "$i" > "$repo/f$i.txt"; git -C "$repo" add .
    git -C "$repo" -c user.email=me@example.com -c user.name=Me -c commit.gpgsign=false commit -q --no-verify -m "$msg"
  done
}

growth_home() { # a corporate home with a made-up company plugin, on a pinned day; the report is native (US-133 to US-136)
  export CAREERBREW_NOW=2026-11-02T09:00
  cb machine set corporate >/dev/null
  cb init >/dev/null
  native_build || fail "careerbrew-native did not build"
  export CAREERBREW_NATIVE_BIN="$ROOT/target/release/careerbrew-native"
  mkdir -p "$SCRATCH/plugin-acme"
  printf 'name: acme\nversion: 0.1.0\n' > "$SCRATCH/plugin-acme/careerbrew-plugin.yaml"
  cb plugin add "$SCRATCH/plugin-acme" >/dev/null
}
growth_tasks() { # made-up tasks: 1 of 4 finished hours is AI work, one AI task is open, one task is due tomorrow
  cb work task "Add LLM timeouts and retries" --hours 1 >/dev/null
  cb work task "Fix the login redirect" --hours 3 >/dev/null
  cb work task "Add vector search to the docs" --hours 2 >/dev/null
  cb work done t001 1 >/dev/null
  cb work done t002 3 >/dev/null
  cb work task "Call back about the outage" --hours 1 --due 2026-11-03 >/dev/null
  cb work task "Tidy the build notes" --hours 1 >/dev/null
}
# the plan /work reads each time: only its `growth` key
growth() { cb day run --json | story_data field growth; }
growth_course() { # answers the four agent platform topics in the reading course and prints what it says (made-up guides, no network)
  local guides="$SCRATCH/guides" repos dir concept
  # Each guide that a concept cites, as a made-up file long enough for every cited line.
  grep -oE 'repo:[^:[:space:]]+:[0-9]+' "$ROOT/knowledge/curricula/ai-engineering/concepts.yaml" |
    sed -E 's/^repo:(.*):[0-9]+$/\1/' | sort -u | while IFS= read -r cited; do
    mkdir -p "$guides/$(dirname "$cited")"
    printf 'A made-up line.\n%.0s' {1..2000} > "$guides/$cited"
  done
  repos=()
  for dir in "$guides"/*; do repos+=(--repo "$dir"); done
  cb learn start ai-engineering "${repos[@]}" >/dev/null
  cb learn concepts ai-engineering "$ROOT/knowledge/curricula/ai-engineering/concepts.yaml" >/dev/null
  for concept in ag-mcp cx-memory pr-gateway pr-host; do
    cb learn answer ai-engineering "$concept" --result correct --confidence high --level apply
  done
  cb learn next ai-engineering
}
