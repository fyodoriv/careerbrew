#!/usr/bin/env bash
# US-3013: the default deck has every part, and a deck that lost one is named.
source "$(dirname "$0")/lib.sh"
check="$(built_tool careerbrew-reports deck-check)"
skill="$ROOT/skills/careerbrew-meeting-deck"
expect "$("$check" "$skill/references/deck.html")" "every part is there" "the template passes"
broken="$SCRATCH/broken-deck.html"
sed 's/Open items for you/Later/' "$skill/references/deck.html" >"$broken"
if out="$("$check" "$broken")"; then fail "a deck without open items passed"; fi
expect "$out" 'needs "Open items for you"' "the lost part is named"
expect "$(<"$skill/SKILL.md")" '--bin deck-check' "the skill runs the tested check"
echo "ok US-3013 meeting deck"
