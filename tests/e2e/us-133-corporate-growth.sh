#!/usr/bin/env bash
# US-133: on a corporate machine with a company plugin the owner sets a growth goal; the report, the study focus
# and today's plan follow it. The plugin and every task are made up.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW=2026-11-02T09:00
cb machine set corporate >/dev/null
cb init >/dev/null
# the report, the ideas and the counts live in the native program: Python runs it
(cd "$ROOT" && cargo build --release --quiet --locked -p careerbrew-cli) || fail "careerbrew-native did not build"
export CAREERBREW_NATIVE_BIN="$ROOT/target/release/careerbrew-native"
mkdir -p "$SCRATCH/plugin-acme"
printf 'name: acme\nversion: 0.1.0\n' > "$SCRATCH/plugin-acme/careerbrew-plugin.yaml"
cb plugin add "$SCRATCH/plugin-acme" >/dev/null
# every output of this story, checked for job-search words at the end
seen=""
say() { seen="$seen
$1"; }
# the whole answer /work reads, plain and with a refused word: `mode.refused` alone may name it
whole() {
  say "$(cb day run --json)"
  say "$(CAREERBREW_WORK_ARGS=interview cb day run --json | "$ROOT/.venv/bin/python" -c 'import json,sys; got=json.load(sys.stdin); assert got["mode"].pop("refused"), "not refused"; print(json.dumps(got))')"
}
# the plan /work reads each time: only its `growth` key
growth() { cb day run --json | "$ROOT/.venv/bin/python" -c 'import json,sys; print(json.dumps(json.load(sys.stdin)["growth"]))'; }

# 1. no goal: the report only names the command that sets one
out="$(cb work growth)"; say "$out"
expect "$out" "No growth goal yet" "no goal, no report"
expect "$out" "careerbrew goals set" "it names the command"
expect "$(cb work growth --json)" '"goal": null' "the JSON says there is no goal"
out="$(growth)"; say "$out"
expect "$out" '"goal": null' "the day plan says there is no goal"
expect "$out" '"lane": null' "no goal, no lesson lane"
whole
out="$(CAREERBREW_TEST_OWNER= cb goals set "Grow into AI engineering" --kind grow </dev/null 2>&1 || true)"; say "$out"
expect "$out" "only you set goals" "an agent (no terminal) cannot set the goal"

# 2. made-up tasks, then the owner's goal
cb work task "Add LLM timeouts and retries" --hours 1 >/dev/null
cb work task "Fix the login redirect" --hours 3 >/dev/null
cb work task "Add vector search to the docs" --hours 2 >/dev/null
cb work done t001 1 >/dev/null
cb work done t002 3 >/dev/null
cb work task "Call back about the outage" --hours 1 --due 2026-11-03 >/dev/null
cb work task "Tidy the build notes" --hours 1 >/dev/null
# the plan, run 1 (no goal): the order of the open tasks and the growth key
order() { cb day plan >/dev/null; grep -oE 't00[345]:' <<<"$(cb report latest)" | tr '\n' ' '; }
plain="$(order)"
expect "$(growth)" '"lane": null' "no goal, no lane"
out="$(cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30)"; say "$out"
out="$(cb goals show)"; say "$out"
expect "$out" "growing at your current job" "the goal drives study"
out="$(cb work growth)"; say "$out"
expect "$out" "25%; target 10%" "the share of finished work against the target"
expect "$out" "t003 [retrieval]" "the open AI task, with its area"
expect "$out" "Next moves:" "moves"
cb day plan >/dev/null
out="$(cb report latest)"
expect "$out" "goal:exercise" "the day plan has the goal's study block"

# 3. the same plan command follows the goal: the lane, then the changed minutes
out="$(growth)"; say "$out"
expect "$out" '"id": "ai-lessons"' "the goal opens the lesson lane"
expect "$out" '"minutes": 30' "the lane holds the goal's minutes"
expect "$out" '"state": "open"' "nothing studied yet"
expect "$out" '"finish": "careerbrew teach complete <step-id>"' "the lane names how a lesson ends"

# the plan, run 2 (goal set): a task due tomorrow stays first; the AI task moves above the other open one
with_goal="$(order)"
[ "$with_goal" != "$plain" ] || fail "the goal changes the order (both: $plain)"
expect "$with_goal" "t004: t003: t005:" "due tomorrow first, then the AI task, then the rest"
out="$(growth)"; say "$out"
for part in '"share": {"now": 25' '"target": 10' '"moves": [{"area": "python"' '"minutes": 30'; do
  expect "$out" "$part" "day run reads the report on a plugin home"
done
whole

# one idea a day, waiting until the owner accepts it
out="$(cb work growth --propose)"; say "$out"
expect "$out" "proposed t006:" "one idea"
expect "$out" "waits in your inbox" "not planned until accepted"
expect "$(cb work growth --propose)" "no new growth idea today" "one a day"
cb day plan >/dev/null
refute "$(cb report latest)" "t006:" "a proposed task is not planned"

# the evening keeps counts, never titles; the goal and the counts are encrypted on disk
cb day end >/dev/null
out="$(data_cat growth/days.jsonl)"; say "$out"
expect "$out" '"day"' "the evening counts are saved"
refute "$out" "vector search" "no task title in the counts"
refute "$(cat "$CAREERBREW_HOME/growth/days.jsonl")" '"day"' "the counts are encrypted on disk"
refute "$(cat "$CAREERBREW_HOME/goals.yaml")" "Grow into AI" "the goal is encrypted on disk"
for file in goals.yaml work/tasks.yaml day/inbox.json; do say "$(data_cat "$file")"; done

# the plan, run 3 (goal changed): the lane holds the new minutes
cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 45 >/dev/null
expect "$(growth)" '"minutes": 45' "the lane follows the changed minutes"
# the goal replaced by another kind: the order returns and the lane closes
cb goals set "Ship the export" --kind custom >/dev/null
[ "$(order)" = "$plain" ] || fail "without the grow goal the order is the first one again"
out="$(growth)"
expect "$out" '"goal": null' "the replaced goal is gone on the next run"
expect "$out" '"lane": null' "and so is the lane"

# a missing native program is said in the key and the day still works
cb goals set "Grow into AI engineering" --kind grow >/dev/null
out="$(CAREERBREW_NATIVE_BIN="$SCRATCH/no-such-program" growth)"; say "$out"
expect "$out" '"error": "The growth report needs careerbrew-native' "the failure is shown"

# the goal's own words follow the rule of task titles: an agent does not see them
cb goals set "Zebrafinch pipeline" --kind grow --topics "ai engineering,zebrafinch topic" >/dev/null
out="$(cb day run --json)"
expect "$out" '"set_at"' "the goal is in the answer"
refute "$(tr '[:upper:]' '[:lower:]' <<<"$out")" "zebrafinch" "the goal's words are hidden"
refute "$(cb work growth --json | tr '[:upper:]' '[:lower:]')" "zebrafinch" "and from the report"

# 4. job-hunt data stays blocked on this machine
out="$(cb goals set "Onsite" --kind interview 2>&1 || true)"
expect "$out" "corporate" "a job-hunt goal is still refused"


for word in interview recruiter hiring résumé portfolio "job search" "job hunt" "job offer" LinkedIn applicant; do
  if grep -qiF -- "$word" <<<"$seen"; then printf '%s\n' "$seen" >&2; fail "no job-search word in any output (found: $word)"; fi
done

# 5. the lane: one lesson through the CLI, then the next step, with the minutes logged
left() { growth | "$ROOT/.venv/bin/python" -c 'import json,sys; print(json.load(sys.stdin)["lane"]["minutes_left"])'; }
step_id() { sed -n 's/.*"id": "\([^"]*\)".*/\1/p' <<<"$1" | tail -1; }
cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30 >/dev/null
before="$(left)"
out="$(cb teach next --json)"; say "$out"
expect "$out" '"kind": "lesson"' "the first step is a lesson"
first="$(step_id "$out")"
out="$(cb teach complete "$first" --confirm yes --seconds 300)"; say "$out"
out="$(cb teach next --json)"; say "$out"
[ "$(step_id "$out")" != "$first" ] || fail "the next step is a different step"
[ "$(left)" -eq "$((before - 5))" ] || fail "the lane counts the logged minutes"

# the four agent platform topics: the course takes them and records an answer (made-up guides, no network)
guides="$SCRATCH/guides"
"$ROOT/.venv/bin/python" -c '
import pathlib, re, sys
for cited in set(re.findall(r"repo:([^:\s]+):\d+", pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))):
    path = pathlib.Path(sys.argv[2]) / cited
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("A made-up line.\n" * 2000, encoding="utf-8")
' "$ROOT/knowledge/curricula/ai-engineering/concepts.yaml" "$guides"
repos=()
for dir in "$guides"/*; do repos+=(--repo "$dir"); done
cb learn start ai-engineering "${repos[@]}" >/dev/null
cb learn concepts ai-engineering "$ROOT/knowledge/curricula/ai-engineering/concepts.yaml" >/dev/null
for concept in ag-mcp cx-memory pr-gateway pr-host; do
  out="$(cb learn answer ai-engineering "$concept" --result correct --confidence high --level apply)"; say "$out"
  expect "$out" "$concept: correct" "the course records the answer on $concept"
done
out="$(cb learn next ai-engineering)"; say "$out"

# job-hunt practice stays blocked on this machine
for blocked in "drill next" "cards next" "interview prep"; do
  # shellcheck disable=SC2086
  if out="$(cb $blocked 2>&1)"; then fail "$blocked runs on a corporate machine: $out"; fi
  expect "$out" "corporate" "$blocked says why"
done

# 6. no job-search word in anything the lane can show: its messages, lessons, exercises, cards, drills and moves
"$ROOT/.venv/bin/python" - "$ROOT/knowledge" > "$SCRATCH/lane-text" <<'PY'
import pathlib, re, sys
import yaml
from careerbrew.tutor import exercises

knowledge = pathlib.Path(sys.argv[1])
course = knowledge / "curricula" / "ai-engineering"
# Sources are addresses, not words the lane shows. A corporate machine renames the card heading.
# Ids are names, not sentences.
skip = {"id", "prereqs", "url", "cites", "repo", "source", "guides"}


def show(value):
    if isinstance(value, dict):
        for key, child in value.items():
            if key not in skip:
                show(child)
    elif isinstance(value, list):
        for child in value:
            show(child)
    elif isinstance(value, str):
        print(value.replace("## In the interview", "## When you explain it to your team"))


def load(path):
    return yaml.safe_load(path.read_text(encoding="utf-8"))


drills = [i for i in load(knowledge / "topics.yaml")["items"] if i["id"].startswith(("ai-sd-", "ai-debug-", "ai-deep-"))]
rubrics = {i.get("rubric") for i in drills}
show([load(knowledge / "cards" / "ai-engineering.yaml"), load(course / "concepts.yaml"), load(course / "work.yaml")])
show([area["title"] for area in load(course / "areas.yaml")["areas"]])
show(drills)
show([load(p) for p in sorted((knowledge / "rubrics").glob("*.yaml")) if p.stem in rubrics])
show([e for e in exercises.load() if 201 <= e["order"] <= 251])
PY
printf '%s\n' "$seen" >> "$SCRATCH/lane-text"
[ "$(wc -l < "$SCRATCH/lane-text")" -gt 1000 ] || fail "the word scan read too little"
# the shared list is config/work-safe-words.yaml; its checker prints each word it finds
[ -f "$ROOT/config/work-safe-words.yaml" ] || fail "the shared word list is missing"
if ! words="$(cd "$ROOT" && cargo run --quiet --locked -p careerbrew-reports --bin switch-report -- work-words < "$SCRATCH/lane-text")"; then
  fail "job-search words in the lane: $words"
fi
echo "ok US-133 corporate growth"
