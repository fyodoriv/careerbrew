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
measure_dir="$CAREERBREW_HOME/work/measure"
mkdir -p "$CAREERBREW_HOME/teach"
printf '%s\n' '[{"step":3,"day":"2026-12-01","inside":true,"commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","merged_at":1796126400}]' >"$measure_dir/merges.json"
jq -nc 'range(739951;739965) | {day:.,result:1}' >"$measure_dir/starts.jsonl"
lessons="$CAREERBREW_HOME/teach/steps.jsonl"
jq -nc 'range(1;11) as $d | {at:("2026-12-"+(("0"+($d|tostring))[-2:])+"T16:00:00Z"),
  kind:"lesson",ref:($d%5|tostring),outcome:(if $d==10 then "not-yet" else "confirmed" end)}' >"$lessons"
step_three() {
  cb work measure --step 3 --json | jq -e "$1" >/dev/null || fail "step 3 expected $1"
}
step_three '.success_red == 0 and .repeat_answers == 5 and .repeat_right_percent == 80'
jq -c 'if .ref=="4" and (.at | startswith("2026-12-09")) then .outcome="not-yet" else . end' "$lessons" >"$SCRATCH/changed"
mv "$SCRATCH/changed" "$lessons"
step_three '.success_red == 1 and .repeat_right_percent == 60'
echo "PASS us-3159"
