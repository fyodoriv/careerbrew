#!/usr/bin/env bash
# US-130: a repeated question accepts only one answer.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
id="$(cb study next --json | jq -er '.id')"
expect "$(cb study next --json | jq -er '.id')" "$id" "repeat the open question"
cb study answer "$id" --correct yes --confidence 3 --seconds 60 --json |
  jq -e '.rating == "good"' >/dev/null
if again="$(cb study answer "$id" --correct no --confidence 2 --json 2>&1)"; then
  fail "accepted a second answer"
fi
expect "$again" "This question already has an answer." "refuse a second grade"
cb study stats --json | jq -e '.answered == 1 and .model.n == 1' >/dev/null
echo "ok US-130"
