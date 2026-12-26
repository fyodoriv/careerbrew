#!/usr/bin/env bash
# US-121: job-switch skills (strategy, company shortlist, study plan) ship with their safety rules and evals.
source "$(dirname "$0")/lib.sh"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
for s in switch-strategy company-shortlist study-plan; do
  f="$ROOT/skills/careerbrew-$s/SKILL.md"
  expect "$(cat "$f")" "name: careerbrew-$s" "$s skill is published"
  expect "$(cat "$ROOT/evals/cases/032-job-switch.yaml")" "careerbrew-$s" "$s has eval cases"
done
expect "$(cat "$ROOT/skills/careerbrew-company-shortlist/SKILL.md")" "Unverified" "unsourced facts go to Unverified"
expect "$(cat "$ROOT/skills/careerbrew-switch-strategy/SKILL.md")" "Never apply or message anyone" "strategy never applies or messages"
expect "$(cat "$ROOT/skills/careerbrew-study-plan/SKILL.md")" "Never claim a skill is ready" "study plan needs graded proof"
expect "$(cat "$ROOT/skills/careerbrew-study-plan/SKILL.md")" "careerbrew jobs metric --help" "study plan looks up supported metrics"
echo "ok US-121"
