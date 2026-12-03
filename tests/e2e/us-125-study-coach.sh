#!/usr/bin/env bash
# US-125: every /work run on a personal machine keeps one study session. Each turn records a predicted recall
# before the question, then the answer; FSRS schedules the next review; `study stats` proves it with numbers.
# Synthetic data only.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-12-10T10:00+00:00"
cb init >/dev/null

# 1. /work on a personal machine opens the study session, whatever the tracks.
run="$(cb day run --json)"
expect "$run" '"study": {' "day run names the study session"
expect "$run" '"start": "careerbrew study next --json"' "the study session starts with study next"
expect "$run" "careerbrew-study-coach/SKILL.md" "the study session loads the study coach skill"

# 2. The prediction is recorded before the question; screen practice comes first.
q1="$(cb study next --json)"
expect "$q1" '"id": "s1"' "the first ask is s1"
expect "$q1" '"item": "screen:screen-pitch-60s"' "screen-first: the 60-second pitch comes first"
expect "$q1" '"p": 0.5' "a new item starts at the group's base rate"
expect "$(data_cat tutor/study-log.jsonl)" '"kind": "ask"' "the ask row is saved before any answer"
refute "$(data_cat tutor/study-log.jsonl)" '"kind": "answer"' "no answer is saved yet"
refute "$(cat "$CAREERBREW_HOME/tutor/study-log.jsonl")" "screen-pitch-60s" "the study log is encrypted at rest"

# 3. Asking again before an answer repeats the open question and records no second prediction.
expect "$(cb study next)" "(still open)" "an open question is asked again"
expect "$(cb study next --json)" '"id": "s1"' "still s1"

# 4. The answer: graded, scheduled with FSRS, the model and the plan updated.
a1="$(cb study answer s1 --correct no --confidence 3 --seconds 90)"
expect "$a1" "s1: wrong (predicted 50%), graded again" "a wrong answer is graded again"
expect "$(data_cat tutor/study-plan.json)" '"phase": "screen-first"' "the teaching plan is rewritten"
expect "$(data_cat tutor/study-model.json)" '"n": 1' "the learner model learned from one answer"

# 5. A card answer goes through the card scheduler and counts in card-retention.
cb cards add "What does a load balancer do?" "Spreads requests across servers" --tags design >/dev/null
seen_card=""
for _ in 1 2 3 4 5 6; do
  q="$(cb study next --json)"
  id="$("$ROOT/.venv/bin/python" -c 'import json,sys; print(json.load(sys.stdin)["id"])' <<<"$q")"
  cb study answer "$id" --correct yes --confidence 3 --seconds 60 >/dev/null
  if grep -q '"source": "card"' <<<"$q"; then seen_card=1; break; fi
done
[ -n "$seen_card" ] || fail "a design card was asked within six turns"
expect "$(tail -n1 <<<"$(cb jobs metric card-retention)")" "1" "the card answer counts in card-retention"

# 6. The numbers.
st="$(cb study stats --json)"
for field in '"brier":' '"brier_fsrs":' '"skill":' '"log_loss":' '"calibration":' '"retention_at_review":' '"reviews_week":' '"minutes_per_workday":' '"theories":' '"phase": "screen-first"'; do
  expect "$st" "$field" "study stats has $field"
done
expect "$(cb study stats)" "Brier" "the text summary names the Brier score"

# 7. Refusals record nothing.
expect "$(cb study answer s99 --correct yes --confidence 3 2>&1 || true)" "unknown ask s99" "error case: an unknown ask"
expect "$(cb study answer s1 --correct yes --confidence 3 2>&1 || true)" "already answered" "error case: an ask answered twice"
expect "$(cb study answer s2 --correct yes --confidence 9 2>&1 || true)" "invalid choice" "error case: a confidence outside 1 to 4"

# 8. A corporate-role machine: no study session, and the commands refuse.
corp="$SCRATCH/corp"
mkdir -p "$corp"
CAREERBREW_HOME="$corp" cb init >/dev/null
CAREERBREW_HOME="$corp" cb machine set corporate >/dev/null
expect "$(CAREERBREW_HOME="$corp" cb day run --json)" '"runs": false' "a corporate machine opens no study session"
expect "$(CAREERBREW_HOME="$corp" cb study next 2>&1 || true)" "personal-only" "error case: refused on a corporate machine"

event_seen study.ask
event_seen study.answer
echo "ok US-125"
