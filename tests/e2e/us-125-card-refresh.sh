#!/usr/bin/env bash
# US-125: one re-runnable refresh keeps every flashcard small, current and free of duplicates.
# Synthetic cards only; the personal answer is a canary that must never print outside `export`.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
PY="$ROOT/.venv/bin/python"
cr() { (cd "$ROOT" && "$PY" scripts/card-refresh.py "$@"); }
fx() { (cd "$ROOT" && "$PY" tests/e2e/card_refresh_fixture.py "$@"); }
STORY="CANARY-STORY-125"

# A synthetic public deck with two cards that ask the same thing, and two private cards.
fx deck "$CAREERBREW_PUBLIC_CARDS"
cb cards add "What is a heap?" "My raw copy of the heap answer." --tags "computer science" >/dev/null
cb cards add "Tell me about a time you led a launch?" "$STORY launch cue." --tags behavioural >/dev/null
expect "$(fx private-id launch)" "mine-" "the personal card is a private card"

# 1. Check: every card needs review; reason codes only, never card text.
out="$(cr check || true)"
expect "$out" "public: 2 card(s), 2 need review" "every public card needs review"
expect "$out" "H1-question 1" "a question without a question mark is a hard-rule failure"
expect "$out" "H4-repeats-public 1" "a private copy of a public card is a change"
expect "$out" "change(s) needed" "the dry run ends with the count"
refute "$out" "$STORY" "check never prints a personal answer"
refute "$out" "binary heap" "check never prints card text"
if cr check >/dev/null; then fail "check must exit non-zero while changes are needed"; fi

# 2. A plan: merge the duplicate, keep the heap card, delete the private copy, keep the personal card.
heap="$(fx public-id "What is a heap?")"
dup="$(fx public-id "What is a binary heap")"
copy="$(fx private-id heap)"
mine="$(fx private-id launch)"
PLAN="$SCRATCH/plan.yaml"
cat >"$PLAN" <<EOF
- {deck: public, action: merge, id: $dup, into: $heap}
- {deck: public, action: keep, id: $heap}
- {deck: private, action: delete, id: $copy}
- {deck: private, action: keep, id: $mine, personal: true}
EOF

# 3. Dry run: a content-free diff, nothing written.
dry="$(cr apply "$PLAN" --dry-run --keep)"
expect "$dry" "dry run: private delete 1, private keep 1, public keep 1, public merge 1" "the dry run shows counts per action"
expect "$dry" "nothing written" "the dry run says it wrote nothing"
expect "$(cr check || true)" "public: 2 card(s), 2 need review" "the dry run changed nothing"

# 4. Apply, then check passes.
applied="$(cr apply "$PLAN")"
expect "$applied" "public deck 1 card(s), private decks 1 card(s)" "the merge and delete shrink both decks"
[ ! -e "$PLAN" ] || fail "apply removes the plan file"
expect "$(cr check)" "0 change(s) needed" "every card meets the current rules"
expect "$(cb cards stats)" "cards 2 " "practice shows the refreshed public card and the personal card"
refute "$(cat "$CAREERBREW_HOME/tutor/card-refresh.json")" "$STORY" "the saved decisions are encrypted at rest"

# 5. A Notion-style rewrite of the deck brings the deleted copy back: check shows drift, reapply repairs it.
fx drift
expect "$(cr check || true)" "drift-removed-card-is-back 1" "a re-import shows as drift"
expect "$(cr reapply)" "private cards removed again 1" "reapply puts the decision back"
expect "$(cr check)" "0 change(s) needed" "after reapply nothing is left"
echo "US-125 ok"
