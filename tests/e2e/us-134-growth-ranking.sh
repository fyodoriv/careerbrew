#!/usr/bin/env bash
# US-134: a growth goal moves an AI task up, never above a task that is due, and proposes one idea a day. All made up.
source "$(dirname "$0")/lib.sh"
growth_home
growth_tasks
order() { cb day plan >/dev/null; grep -oE 't00[345]:' <<<"$(cb report latest)" | tr '\n' ' '; }
plain="$(order)"
cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30 >/dev/null
with_goal="$(order)"
[ "$with_goal" != "$plain" ] || fail "the goal changes the order (both: $plain)"
expect "$with_goal" "t004: t003: t005:" "due tomorrow first, then the AI task, then the rest"

# one idea a day, waiting until the owner accepts it
out="$(cb work growth --propose)"
expect "$out" "proposed t006:" "one idea"
expect "$out" "waits in your inbox" "not planned until accepted"
expect "$(cb work growth --propose)" "no new growth idea today" "one a day"
cb day plan >/dev/null
refute "$(cb report latest)" "t006:" "a proposed task is not planned"

# a goal of another kind replaces it: the first order is back
cb goals set "Ship the export" --kind custom >/dev/null
[ "$(order)" = "$plain" ] || fail "without the growth goal the order is the first one again"
echo "ok US-134 growth ranking and ideas"
