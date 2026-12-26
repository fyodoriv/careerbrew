#!/usr/bin/env bash
# US-128: careerbrew reads LinkedIn through a filtering MCP proxy, never writes. A fake upstream
# (the synthetic-fixture binary) stands in for linkedin-mcp-server: never real LinkedIn.
# Read tools pass, every write tool and every conversation reader (they mark messages as read,
# issue #679) is refused before the upstream, unknown tools are hidden,
# --no-auto-import is always passed, and a corporate-role machine serves an empty tool list.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
native_build || fail "careerbrew-native did not build"
S="$(cd "$SCRATCH" && pwd)"
LOG="$S/fake.log"
export FAKE_LINKEDIN_LOG="$LOG" XDG_DATA_HOME="$S/xdg" CAREERBREW_LINKEDIN_MIN_GAP=0
fixture="$(xtask_tool synthetic-fixture)"
ln -s "$fixture" "$SCRATCH/bin/fake-upstream"
export CAREERBREW_LINKEDIN_UPSTREAM=fake-upstream
# The cookie import a stray environment could turn on: careerbrew must remove it.
export IMPORT_FROM_BROWSER=chrome AUTO_IMPORT_FROM_BROWSER=true
# The upstream's third-party tool catalog and PyPI update check: careerbrew must keep both off (issue #680).
export LINKEDIN_MCP_REMOTE_TOOLS=on LINKEDIN_MCP_CHECK_FOR_UPDATES=on
linkedin() { (cd "$ROOT" && "$NATIVE" linkedin-mcp "$@"); }

# 1. One agent session: list, one read call, every write tool, an unknown tool, a batch, an unknown method.
IN="$S/in.jsonl"; OUT="$S/out.jsonl"
{
  echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}'
  echo '{"jsonrpc":"2.0","method":"notifications/initialized"}'
  echo '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
  echo '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"search_jobs","arguments":{"keywords":"synthetic staff role"}}}'
  n=10
  for tool in send_message reply_to_conversation connect_with_person submit_easy_apply save_job dismiss_job archive_conversation get_easy_apply_form get_inbox get_conversation search_conversations brand_new_write_tool get_feed; do
    echo "{\"jsonrpc\":\"2.0\",\"id\":$n,\"method\":\"tools/call\",\"params\":{\"name\":\"$tool\",\"arguments\":{\"text\":\"CANARY-LINKEDIN-ARG\"}}}"
    n=$((n + 1))
  done
  echo '[{"jsonrpc":"2.0","id":40,"method":"tools/call","params":{"name":"send_message"}}]'
  echo '{"jsonrpc":"2.0","id":41,"method":"resources/list"}'
} >"$IN"
linkedin serve <"$IN" >"$OUT" || fail "serve must exit 0 when the agent closes its side"
out="$(cat "$OUT")"; log="$(cat "$LOG")"

expect "$log" "--no-auto-import" "serve passes --no-auto-import"
expect "$log" "--no-daemon" "serve passes --no-daemon"
expect "$log" "--user-data-dir $S/xdg/careerbrew/linkedin-browser/profile" "serve uses careerbrew's own profile outside the data root"
expect "$log" "env IMPORT_FROM_BROWSER=<unset> AUTO_IMPORT_FROM_BROWSER=<unset>" "the cookie-import environment is removed"
expect "$log" "LINKEDIN_MCP_REMOTE_TOOLS=off LINKEDIN_MCP_CHECK_FOR_UPDATES=off" "the upstream's remote catalog and update check are off"

expect "$out" '"called search_jobs"' "an allowed read tool reaches the upstream and answers"
expect "$log" "call search_jobs" "the upstream saw the allowed call"
for tool in send_message reply_to_conversation connect_with_person submit_easy_apply save_job dismiss_job archive_conversation get_easy_apply_form get_inbox get_conversation search_conversations brand_new_write_tool get_feed; do
  refute "$log" "call $tool" "the upstream never sees $tool"
done
expect "$out" "careerbrew is read-only on LinkedIn" "a write tool is refused with the read-only reason"
expect "$(grep '"id":19,' "$OUT")" "careerbrew is read-only on LinkedIn" "get_conversation is refused as read-only: it marks messages as read (issue #679)"
expect "$out" "only the read tools on its allowlist pass" "an unknown tool is refused"
expect "$out" "not a batch" "a batch is refused whole"
expect "$out" "does not pass this method to LinkedIn: resources/list" "an unknown method is refused"

list="$(grep '"id":2,' "$OUT")"
expect "$list" '"search_jobs"' "the tool list keeps search_jobs"
expect "$list" '"get_person_profile"' "the tool list keeps get_person_profile"
for tool in send_message reply_to_conversation connect_with_person dismiss_job archive_conversation get_easy_apply_form get_inbox get_conversation search_conversations brand_new_write_tool get_feed search_posts; do
  refute "$list" "\"$tool\"" "the tool list hides $tool"
done
[ "$(grep -o '"name":"' <<<"$list" | wc -l | tr -d ' ')" = 11 ] || fail "the tool list has exactly the 11 allowlisted tools"

events="$(cat "$CAREERBREW_HOME/logs/events.jsonl")"
expect "$events" '"event": "linkedin.tool", "status": "allowed", "tool": "search_jobs"' "an allowed call is logged by name"
expect "$events" '"event": "linkedin.tool", "status": "refused", "tool": "send_message"' "a refused call is logged by name"
refute "$events" "CANARY-LINKEDIN-ARG" "the event log never holds a tool argument"
refute "$events" "synthetic staff role" "the event log never holds a search"
event_seen linkedin.list

# 2. Sign in once, and the status check: the same fixed flags, in the terminal.
: >"$LOG"
expect "$(linkedin login)" "fake login" "login runs the upstream's sign-in"
expect "$(cat "$LOG")" "--no-auto-import" "login passes --no-auto-import"
expect "$(cat "$LOG")" "--login" "login asks the upstream to sign in"
: >"$LOG"
expect "$(linkedin status)" "fake status" "status runs the upstream's session check"
expect "$(cat "$LOG")" "--no-auto-import" "status passes --no-auto-import"

# 3. The lists, for the owner and the docs.
tools="$(linkedin tools)"
expect "$tools" "upstream: mcp-server-linkedin==4.31.0" "tools names the pinned release"
expect "$tools" "blocked: archive_conversation connect_with_person dismiss_job get_conversation get_easy_apply_form get_inbox reply_to_conversation save_job search_conversations send_message submit_easy_apply" "tools names every blocked tool"

# 4. A corporate-role machine refuses before the upstream starts.
cb machine set corporate >/dev/null
: >"$LOG"
linkedin serve <"$IN" >"$OUT" || fail "corporate discovery exits cleanly"
expect "$(cat "$OUT")" '"instructions":"LinkedIn search is personal-only' "initialize explains the corporate role"
jq -es 'any(.[]; type == "object" and .id == 2 and .result.tools == [])' "$OUT" >/dev/null || fail "corporate discovery lists zero tools"
[ ! -s "$LOG" ] || fail "the upstream never starts on a corporate machine"
code=0; linkedin login >/dev/null 2>&1 || code=$?
[ "$code" = 3 ] || fail "login on a corporate machine exits 3 (got $code)"

event_seen linkedin.tool
echo "PASS US-128"
