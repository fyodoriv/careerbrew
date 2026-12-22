#!/usr/bin/env bash
# US-45: teacher mode gives one step at a time, approvals wait for the owner, and feedback becomes proposals.
source "$(dirname "$0")/lib.sh"
browser_story  # own port and output folder: browser stories run in parallel
"$ROOT/.venv/bin/careerbrew" init >/dev/null
expect "$(cb teach next)" "next: Set a goal first" "with no goal, the teacher asks for one instead of a lesson (#54)"
cb goals set "Practice" >/dev/null
expect "$(cb teach next)" "next: Lesson: arrays and hashing" "first step teaches the first pattern"
# #1310: an agent finishes the step it was given; the same id a second time is refused
id="$(cb teach next --json | "$ROOT/.venv/bin/python" -c 'import json,sys; print(json.load(sys.stdin)["id"])')"
expect "$(cb teach complete "$id" --confirm yes --seconds 60)" "next: " "a lesson is finished from the command line"
expect "$(cb teach complete "$id" --confirm yes --seconds 60 2>&1 || true)" "is not the current step" "a repeated id records nothing"
out="$(cb approvals request "Rebase the feature branch" --detail "three commits behind main" --by claude)"
expect "$out" "waiting for the owner" "an agent can only request"
id="$(cb approvals list | awk '/Rebase/{print $1}')"
expect "$(cb teach next)" "Approve or reject: Rebase the feature branch" "a waiting approval comes first"
expect "$(CAREERBREW_TEST_OWNER= cb approvals decide "$id" approved </dev/null || true)" "only you set goals" "an agent (no terminal) cannot decide"
if cb approvals show "$id" >/dev/null; then fail "an undecided request reads as approved"; fi
CAREERBREW_TEST_OWNER=1 cb approvals decide "$id" approved --note ok >/dev/null
cb approvals show "$id" >/dev/null || fail "the owner's approval is readable by the agent"
cb teach feedback "hints should come sooner" --step exercise >/dev/null
expect "$(cb teach improvements)" "[written] You wrote: hints should come sooner" "written feedback becomes a proposal"
event_seen teach.feedback
# #846: Save my fix on a Notion card updates it in place and survives a re-import
mkdir -p "$CAREERBREW_HOME/imports"
cp -R "$FIX/notion-bundle" "$CAREERBREW_HOME/imports/notion"
printf 'cards_new_per_day: 0\n' | data_write settings.yaml
cb import notion >/dev/null
"$ROOT/.venv/bin/python" - <<'PY'
from careerbrew import goals, notion_import, teacher
from careerbrew.tutor import cards
goals.set_upcoming({"kind": "promotion", "title": "Promo case", "minutes_per_day": 90})
step = teacher.next_step()
assert step["kind"] == "validate" and step["card"]["id"] == "notion-f1", step["kind"]
teacher.complete(step, {"decision": "fix", "answer": "Append, then sift up."})
notion_import.run()
deck = [c for c in cards.all_cards().values() if c["deck"] == "notion"]
assert len(deck) == 4 and deck[0]["answer"] == "Append, then sift up.", "the fix updates in place and survives a re-import"
PY
cd "$ROOT/web"
# a fresh seeded data root: this script's goal must not leak into the web server (it starts with no goal)
out="$(env -u CAREERBREW_HOME npx playwright test --reporter=line -g "Teach me: confirm a lesson|Teach me: runs a whole flashcard session" 2>&1)" || { echo "$out"; fail "web teacher flow"; }
expect "$out" "2 passed" "web teacher flow and a whole flashcard session pass"
echo "ok US-45 teacher"
