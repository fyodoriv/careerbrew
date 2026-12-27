#!/usr/bin/env bash
# US-136: at work the growth goal stays private and shows no job-search word. All made up.
source "$(dirname "$0")/lib.sh"
growth_home
# every output of this story, checked for job-search words at the end
seen=""
say() { seen="$seen
$1"; }
# the whole answer /work reads, plain and with a refused word: `mode.refused` alone may name it
whole() {
  say "$(cb day run --json)"
  local answer
  answer="$(CAREERBREW_WORK_ARGS=interview cb day run --json |
    jq -ec 'select(.mode.refused | strings | length > 0) | del(.mode.refused)')" || fail "not refused"
  say "$answer"
}

# no goal yet
say "$(cb work growth)"
whole
growth_tasks
say "$(cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30)"
say "$(cb goals show)"
say "$(cb work growth)"
whole
say "$(cb work growth --propose)"

# the evening keeps counts, never titles; the goal and the counts are encrypted on disk
cb day end >/dev/null
out="$(data_cat growth/days.jsonl)"; say "$out"
refute "$out" "vector search" "no task title in the counts"
refute "$(cat "$CAREERBREW_HOME/growth/days.jsonl")" '"day"' "the counts are encrypted on disk"
refute "$(cat "$CAREERBREW_HOME/goals.yaml")" "Grow into AI" "the goal is encrypted on disk"
for file in goals.yaml work/tasks.yaml day/inbox.json; do say "$(data_cat "$file")"; done
say "$(CAREERBREW_NATIVE_BIN="$SCRATCH/no-such-program" growth)"

# a lesson: its question, its answer and the next step
out="$(cb teach next --json)"; say "$out"
say "$(cb teach complete "$(sed -n 's/.*"id": "\([^"]*\)".*/\1/p' <<<"$out" | tail -1)" --confirm yes --seconds 300)"
say "$(cb teach next --json)"

say "$(growth_course)"

# the goal's own words follow the rule of task titles: an agent does not see them
cb goals set "Zebrafinch pipeline" --kind grow --topics "ai engineering,zebrafinch topic" >/dev/null
out="$(cb day run --json)"
expect "$out" '"set_at"' "the goal is in the answer"
refute "$(tr '[:upper:]' '[:lower:]' <<<"$out")" "zebrafinch" "the goal's words are hidden"
refute "$(cb work growth --json | tr '[:upper:]' '[:lower:]')" "zebrafinch" "and from the report"

# job-hunt data stays blocked on this machine
out="$(cb goals set "Onsite" --kind interview 2>&1 || true)"
expect "$out" "This is a work machine, so job-hunt goals are not saved here; set this goal on your personal machine." "a job-hunt goal is still refused"

# job-hunt practice stays blocked on this machine
for blocked in "drill next" "cards next" "interview prep"; do
  # shellcheck disable=SC2086
  if out="$(cb $blocked 2>&1)"; then fail "$blocked runs on a corporate machine: $out"; fi
  expect "$out" "corporate" "$blocked says why"
done

for word in interview recruiter hiring résumé portfolio "job search" "job hunt" "job offer" LinkedIn applicant; do
  if grep -qiF -- "$word" <<<"$seen"; then printf '%s\n' "$seen" >&2; fail "no job-search word in any output (found: $word)"; fi
done

# no job-search word in anything the lane can show: its messages, lessons, exercises, cards, drills and moves
for tool in yq jq; do command -v "$tool" >/dev/null || fail "$tool is needed to read the lane texts"; done
# `lane_text ... || fail` switches `set -e` off inside, so each read stops the story itself.
lane_text() {
  local knowledge="$ROOT/knowledge" course="$ROOT/knowledge/curricula/ai-engineering" file rubrics patterns
  # Every text value. Sources are addresses and ids are names, so neither is shown. A corporate
  # machine renames the card heading.
  local show='def show: if type == "object" then to_entries[] | select(.key as $k
      | ["id", "prereqs", "url", "cites", "repo", "source", "guides"] | index($k) | not) | .value | show
    elif type == "array" then .[] | show
    elif type == "string" then gsub("## In the interview"; "## When you explain it to your team")
    else empty end;'
  words_of() { yq -o=json '.' "$1" | jq -r "$show ${2:-.} | show" || fail "cannot read the lane text of ${1#"$ROOT"/}"; }
  # The lane never serves the other drills at work.
  local drills='.items |= map(select(.id | startswith("ai-sd-") or startswith("ai-debug-")))'
  words_of "$knowledge/cards/ai-engineering.yaml"
  words_of "$course/concepts.yaml"
  words_of "$course/work.yaml"
  words_of "$course/areas.yaml" '[.areas[] | [.title, .check]]'
  words_of "$knowledge/topics.yaml" "($drills | .items)"
  rubrics="$(yq -o=json '.' "$knowledge/topics.yaml" | jq -r "$drills | .items[].rubric // empty" | sort -u)" || fail "cannot read the drill rubrics"
  for file in $rubrics; do
    [ ! -f "$knowledge/rubrics/$file.yaml" ] || words_of "$knowledge/rubrics/$file.yaml"
  done
  patterns="$(sed -n '/pub const AI_PATTERNS/,/^];/p' "$ROOT/crates/exercises/src/decide.rs" | sed -n 's/^ *"\(.*\)",$/\1/p' | jq -R . | jq -cs .)" || fail "cannot read the AI exercise patterns"
  [ "$patterns" != "[]" ] || fail "no AI exercise patterns found"
  for file in "$knowledge"/exercises/*.yaml; do
    yq -o=json '.' "$file" | jq -r --argjson patterns "$patterns" "$show select(.pattern as \$p | \$patterns | index(\$p)) | show" ||
      fail "cannot read the lane text of ${file#"$ROOT"/}"
  done
}
lane_text >"$SCRATCH/lane-text" || fail "the lane texts cannot be read"
printf '%s\n' "$seen" >> "$SCRATCH/lane-text"
[ "$(wc -l < "$SCRATCH/lane-text")" -gt 1000 ] || fail "the word scan read too little"
# the shared list is config/work-safe-words.yaml; its checker prints each word it finds
[ -f "$ROOT/config/work-safe-words.yaml" ] || fail "the shared word list is missing"
if ! words="$(cd "$ROOT" && cargo run --quiet --locked -p careerbrew-reports --bin switch-report -- work-words < "$SCRATCH/lane-text")"; then
  fail "job-search words in the lane: $words"
fi
echo "ok US-136 private growth"
