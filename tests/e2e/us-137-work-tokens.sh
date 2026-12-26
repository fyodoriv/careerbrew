#!/usr/bin/env bash
# US-137: the tokens a /work day used, counted from local agent chats. All made up.
source "$(dirname "$0")/lib.sh"
source "$(dirname "$0")/web-api.sh"
trap 'web_api_stop; rm -rf "$SCRATCH"' EXIT
export CAREERBREW_NOW=2026-11-02T18:00
unset CLAUDE_CONFIG_DIR CODEX_HOME
native_build || fail "careerbrew-native did not build"
export CAREERBREW_NATIVE_BIN="$ROOT/target/release/careerbrew-native"

chats="$CAREERBREW_CLIENT_HOME/.claude/projects/-zebrafinch"
line() { # line <file> <json>
  mkdir -p "$(dirname "$1")"
  printf '%s\n' "$2" >>"$1"
}
at='"timestamp":"2026-11-02T14:00:00Z"'
asked() { line "$1" "{\"type\":\"user\",$at,\"message\":{\"role\":\"user\",\"content\":\"$2\"}}"; }
answered() { # answered <file> <message id> <new input> <output>
  line "$1" "{\"type\":\"assistant\",$at,\"message\":{\"id\":\"$2\",\"content\":[{\"type\":\"text\",\"text\":\"zebrafinch\"}],\"usage\":{\"input_tokens\":$3,\"cache_read_input_tokens\":500,\"output_tokens\":$4}}}"
}

for role in personal corporate; do
  export CAREERBREW_HOME="$SCRATCH/$role" CAREERBREW_KEY_FILE="$SCRATCH/$role-key/backup.key"
  : >"$SCRATCH/.$role.careerbrew-test-owner"
  cb machine set "$role" >/dev/null
  cb init >/dev/null
  rm -rf "$chats"

  # no chats yet: an honest answer, not a zero
  expect "$(cb work tokens)" "no data: no /work chat" "$role: no chats is no data"
  expect "$(cb work tokens --json)" '"median_new_tokens":null' "$role: and no median"

  cb config set work_steps "/standup, /zzprivate-step" >/dev/null
  cb day update /standup --status done --summary "zebrafinch posted"
  asked "$chats/main.jsonl" "<command-name>/work</command-name>"
  answered "$chats/main.jsonl" m1 100 10
  asked "$chats/main/subagents/agent-1.jsonl" "Run /standup for zebrafinch"
  answered "$chats/main/subagents/agent-1.jsonl" a1 200 20

  out="$(cb work tokens --change-day 2026-11-02)"
  expect "$out" "2026-11-02: 330 new tokens, 1 step(s) done" "$role: the day's new tokens"
  expect "$out" "main session: new input 100, cached input 500, output 10, calls 1" "$role: the main session"
  expect "$out" "step /standup: new input 200" "$role: each step"
  expect "$out" "around 2026-11-02: no data" "$role: no days around the change yet"
  json="$(cb work tokens --json)"
  expect "$json" '"median_new_tokens":330' "$role: the median"
  # Start a fresh server per role so it reads this home and the same dated chats.
  CAREERBREW_NATIVE_PYTHON=off web_api_start --story-clock
  web="$(web_api POST /api/actions/work.tokens '{"values":{"json":true}}' |
    jq -er 'select(.exit == 0) | .output')" || fail "$role: work.tokens web action failed"
  web_api_stop
  expect "$web" '"median_new_tokens":330' "$role: the web app gets the same count"
  for answer in "$out" "$json" "$web"; do refute "$answer" "zebrafinch" "$role: no chat text in an answer"; done

  # --change-day reads past the default 14 days, back to the change date
  old="$chats/old.jsonl" now_at="$at"
  at='"timestamp":"2026-10-12T14:00:00Z"'
  asked "$old" "<command-name>/work</command-name>"
  answered "$old" o1 400 40
  at="$now_at"
  expect "$(cb work tokens --change-day 2026-10-13)" "median 440 before (1 day(s))" "$role: the window reaches the change date"

  # a step name that holds a private term is redacted in both answers
  printf 'zzprivate\n' | data_write sensitive-terms.txt
  cb day update /zzprivate-step --status done
  asked "$chats/main/subagents/agent-2.jsonl" "Run /zzprivate-step"
  answered "$chats/main/subagents/agent-2.jsonl" z1 5 5
  json="$(cb work tokens --json)"
  expect "$json" "[REDACTED]" "$role: a private step name is redacted in --json"
  refute "$json" "zzprivate" "$role: and never printed"
  refute "$(cb work tokens)" "zzprivate" "$role: nor in the text answer"
done

expect "$(cb work tokens --days 0 2>&1 || true)" "breaks US-137" "error case: --days out of range"
expect "$(cb work tokens --change-day soon 2>&1 || true)" "breaks US-137" "error case: a date that is no date"
expect "$(cb work tokens --change-day 2026-01-01 2>&1 || true)" "outside the window" "error case: a date too old to reach"
event_seen "cli.run"
echo "PASS us-137"
