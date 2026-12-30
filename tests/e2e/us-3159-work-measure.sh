#!/usr/bin/env bash
# US-3159: the measurement command rejects partial usage from a cut chat.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW=2026-12-29T18:00
export CLAUDE_CONFIG_DIR="$SCRATCH/claude" CODEX_HOME="$SCRATCH/codex"
native_build || fail "careerbrew-native did not build"
export CAREERBREW_NATIVE_BIN="$ROOT/target/release/careerbrew-native"
cb init >/dev/null

chat="$CLAUDE_CONFIG_DIR/projects/sample/main.jsonl"
mkdir -p "$(dirname "$chat")"
cat >"$chat" <<'CHAT'
{"type":"user","timestamp":"2026-12-29T14:00:00Z","message":{"role":"user","content":"<command-name>/work</command-name>"}}
{"type":"assistant","timestamp":"2026-12-29T14:00:00Z","message":{"id":"a1","content":[{"type":"text","text":"zebrafinch"}],"usage":{"input_tokens":12,"cache_read_input_tokens":7,"output_tokens":1}}}
CHAT
check() {
  local answer
  answer="$(cb work measure --json)" || fail "work measure failed"
  jq -e "$1" <<<"$answer" >/dev/null || fail "$2"
  refute "$answer" zebrafinch "the report has no chat text"
}
check '.start_tokens == 19 and (.surface.groups | numbers) > 0' "the complete chat has a start count"
printf '%s' '{"type":"assistant","message":{"usage":' >>"$chat"
check '.start_tokens == 19' "a cut tail leaves the first call intact"
head -n 1 "$chat" >"$SCRATCH/start"
printf '%s' '{"type":"assistant","message":{"usage":' >>"$SCRATCH/start"
mv "$SCRATCH/start" "$chat"
check '.start_tokens == "no data"' "a cut first call has no start count"
rm "$chat"
check '.start_tokens == "no data"' "the missing chat has no start count"
cb work measure --record-start other >/dev/null
check '.work_starts_ok == "no data"' "plan dispatch is not a full start"
cb work measure --record-start opened >/dev/null
cb work measure --record-start failed >/dev/null
check '.work_starts_ok == 1 and .start_ok_percent == 50' "one full start succeeded in two tries"
echo "PASS us-3159"
