#!/usr/bin/env bash
# US-115: the main session's day page. The host pipes its session list as JSON; careerbrew merges it with its own
# session records and writes one run page: totals, what needs the owner, each session by attention, and what merged.
# Synthetic sessions only.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-11-29T10:00+00:00"
cb init >/dev/null

# careerbrew's own session with an open ask: it must come first (needs you now), whatever the host says.
sid=sess-alpha
cb work project add zq-alpha >/dev/null
cb work session open zq-alpha --id "$sid" >/dev/null
cb work session ask "$sid" "CANARYASK pick a name: the synthetic project still needs one before release?" --option yes --option no --pick no --recheck https://example.com/decision >/dev/null
doc=$(cat <<JSON
{"sessions":[
 {"id":"$sid","title":"zq-alpha","cwd":"/w/zq-alpha","branch":"feat/a","pr":"https://github.com/example/zq-alpha/pull/3","ci":"pending","running":true,"last":"CANARYDOING building","waits":"CI","deadline":"14:00"},
 {"id":"host-beta","title":"zq-beta","running":true},
 {"id":"host-gamma","title":"zq-gamma"}],
 "merged":[{"repo":"zq-alpha","number":2,"url":"https://github.com/example/zq-alpha/pull/2","kind":"feat"}],
 "messages":[{"from":"$sid","to":"host-beta","sent":"10:00","read":"10:05"}],
 "decisions":["CANARYDECISION keep the plan"]}
JSON
)
out="$(printf '%s' "$doc" | cb day sessions-page)"
expect "$out" "day-sessions: ok" "one run page"
expect "$out" "1 now, 1 soon, 1 working, 0 done" "an open ask wins over running; a running host session works; an idle one is soon"
expect "$out" "1 PR(s) merged" "merged PRs are counted"
refute "$out" "CANARY" "privacy: no session text in the summary line"
html="$(cat "$CAREERBREW_HOME/out/reports/latest.html")"
expect "$html" "Session messages" "the page includes host message receipts"
expect "$html" "10:05" "the page shows when the recipient read the handoff"
expect "$html" "Needed from you" "the page lists the asks"
expect "$html" "CANARYASK pick a name" "the ask text is on the page"
expect "$html" "Done today" "the page lists merged PRs"
at() { local before="${html%%"$1"*}"; echo "${#before}"; }
[ "$(at "🔴 zq-alpha")" -lt "$(at "🟡 zq-gamma")" ] && [ "$(at "🟡 zq-gamma")" -lt "$(at "🟢 zq-beta")" ] || { echo "FAIL sessions are not sorted now, soon, working"; exit 1; }
refute "$(cb report latest --json)" "CANARY" "privacy: the summary JSON holds no business text"

# Error case: an unknown key is refused, and nothing is written.
bad="$(printf '{"sessions":[],"extra":1}' | cb day sessions-page 2>&1 || true)"
expect "$bad" "unknown key" "error case: strict input"

# The day's artifact link is saved and read back.
cb day sessions-page --save-url "https://claude.ai/artifact/example-115" >/dev/null
expect "$(cb day sessions-page --show-url)" "https://claude.ai/artifact/example-115" "the day's artifact link reads back"
event_seen report.write
echo "ok US-115"
