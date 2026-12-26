#!/usr/bin/env bash
# US-110: the owner can review and accept a move without duplicating a promise.
source "$(dirname "$0")/lib.sh"
browser_story

cb init >/dev/null
export CAREERBREW_NOW="2026-11-03T09:00:00-04:00"
outcomes="$FIX/pm-promise-outcomes/skipped-workday.json"
# A sent update with its receipt, as the web app's send keeps it.
pm_sent="$(xtask_tool story-pm-sent)" || fail "story-pm-sent did not build"
field() { jq -er "$1" "$outcomes"; }
send() { # send <clock> <day> <text> <receipt>
  field "$3" | CAREERBREW_NOW="$(field "$1")" "$pm_sent" "$(field "$2")" "$(field "$4.channel")" "$(field "$4.ts")"
}
send .first_clock .first_day .first_sent .first_receipt
send .next_clock .next_day .repeated_sent .next_receipt

out="$(cb work promise outcomes --json)"
proposal="$(jq -er '.outcomes | select(length == 1) | .[0]
  | select(.state == "moved" and .due == "2026-11-04" and (.id | length > 0) and (.promise | startswith("promise-"))) | .id' <<<"$out")" ||
  fail "one moved promise is proposed: $out"
expect "$(CAREERBREW_TEST_OWNER= cb work promise accept "$proposal" --yes </dev/null || true)" "needs owner confirmation" "an agent cannot accept a move"
expect "$(CAREERBREW_TEST_OWNER=1 cb work promise accept "$proposal" || true)" "needs owner confirmation" "an owner must confirm the move"
if [ "$(uname -s)" = Darwin ]; then
  accepted="$(HOME="$CAREERBREW_CLIENT_HOME" script -q /dev/null "$NATIVE" work promise accept "$proposal" --yes </dev/null)"
else
  accepted="$(HOME="$CAREERBREW_CLIENT_HOME" script -qec "'$NATIVE' work promise accept '$proposal' --yes" /dev/null </dev/null)"
fi
expect "$accepted" "outcome accepted" "the owner accepts the move from a terminal"
cb work promise stats --days 7 --json |
  jq -e '.made == 1 and .moved == 1 and .kept_on_time == 0 and .kept_late == 0' >/dev/null || fail "the moved promise is counted once"
# Correct the accepted source, then exercise the real owner form against this
# story's synthetic data root. The browser config starts its own server.
field .repeated_sent | sed 's/Read the synthetic follow-up/Read the amended synthetic follow-up/' |
  "$pm_sent" "$(field .next_day)" "$(field .next_receipt.channel)" "$(field .next_receipt.ts)"
cd "$ROOT/web"
export CAREERBREW_PROMISE_E2E_HOME="$CAREERBREW_HOME"
total="$(pw_total promise-e2e -c playwright.promise.config.ts)"
out="$(env -u CAREERBREW_HOME npx playwright test -c playwright.promise.config.ts --reporter=line 2>&1)" || { echo "$out"; fail "promise decision browser test"; }
expect "$out" "$total passed" "the owner can review and resolve the changed decision"
echo "ok US-110 PM promise outcomes"
