#!/usr/bin/env bash
# US-18: an interactive preparation check for a company's loop, with a score, a trend, and gaps that name their fix.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
out="$(cb prep check Amazon)"
expect "$out" "prep for Amazon:" "check runs"
expect "$out" "→ " "gaps name their action"
ids="$(cb prep check Amazon --json | jq -r '[.gaps[] | select(.auto | not) | .id] | join(",")')"
[ -n "$ids" ] || fail "ask items listed in --json"
out="$(cb prep check Amazon --yes "$ids")"
expect "$out" "trend" "trend shown"
for i in 1 2 3 4 5; do
  cb prep story "Story $i" --competencies "leadership, Leadership,LEADERSHIP , conflict" --situation "situation $i" --action "action $i" --result "result $i" >/dev/null
done
cb prep story "Draft" --competencies "impact,ownership" >/dev/null
out="$(cb prep check Amazon --json)"
expect "$out" "now 5 stories, 2 competencies" "the draft does not count toward behavioral readiness"
echo "Behavioral gap with a draft: 5 stories, 2 competencies"
cb prep story "Story 6" --competencies " Impact, Ownership " --situation "situation 6" --action "action 6" --result "result 6" >/dev/null
for item in beh-conflict-1 beh-impact-1; do cb drill answer "$item" --met star,ownership,result,tradeoff,learning >/dev/null; done
json="$(cb prep check Amazon --json)"
jq -e '([.gaps[].id] | index("behavioral:stories") == null and index("behavioral:readiness") == null) and .score > 0.5' \
  <<<"$json" >/dev/null || fail "story bank and behavioral readiness are measured automatically"
echo "Behavioral gap cleared after the sixth complete story"
echo "ok US-18 prep"
