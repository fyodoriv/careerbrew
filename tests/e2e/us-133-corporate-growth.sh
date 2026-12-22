#!/usr/bin/env bash
# US-133: on a corporate machine the owner sets a growth goal; the report, the study focus and today's plan follow it.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW=2026-11-02T09:00
cb machine set corporate >/dev/null
cb init >/dev/null
# every output of this story, checked for job-search words at the end
seen=""
say() { seen="$seen
$1"; }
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
out="$(CAREERBREW_TEST_OWNER= cb goals set "Grow into AI engineering" --kind grow </dev/null 2>&1 || true)"; say "$out"
expect "$out" "only you set goals" "an agent (no terminal) cannot set the goal"

# 2. made-up tasks, then the owner's goal
cb work task "Add LLM timeouts and retries" --hours 1 >/dev/null
cb work task "Fix the login redirect" --hours 3 >/dev/null
cb work task "Add vector search to the docs" --hours 2 >/dev/null
cb work done t001 1 >/dev/null
cb work done t002 3 >/dev/null
out="$(cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30)"; say "$out"
out="$(cb goals show)"; say "$out"
expect "$out" "growing at your current job" "the goal drives study"
out="$(cb work growth)"; say "$out"
expect "$out" "25%; target 10%" "the share of finished work against the target"
expect "$out" "t003 [retrieval]" "the open AI task, with its area"
expect "$out" "Next moves:" "moves"
cb day plan >/dev/null
out="$(cb report latest)"; say "$out"
expect "$out" "goal:exercise" "the day plan has the goal's study block"

# 3. the same plan command follows the goal: the lane, then the changed minutes
out="$(growth)"; say "$out"
expect "$out" '"id": "ai-lessons"' "the goal opens the lesson lane"
expect "$out" '"minutes": 30' "the lane holds the goal's minutes"
expect "$out" '"state": "open"' "nothing studied yet"
expect "$out" '"finish": "careerbrew teach complete <step-id>"' "the lane names how a lesson ends"

# a task due tomorrow stays first; the AI task moves above the other open one
cb work task "Call back about the outage" --hours 1 --due 2026-11-03 >/dev/null
cb work task "Tidy the build notes" --hours 1 >/dev/null
cb day plan >/dev/null
out="$(cb report latest)"; say "$out"
order="$(grep -oE 't00[345]:' <<<"$out" | tr '\n' ' ')"
expect "$order" "t004: t003: t005:" "due tomorrow first, then the AI task, then the rest"

# one idea a day, waiting until the owner accepts it
out="$(cb work growth --propose)"; say "$out"
expect "$out" "proposed t006:" "one idea"
expect "$out" "waits in your inbox" "not planned until accepted"
expect "$(cb work growth --propose)" "no new growth idea today" "one a day"
cb day plan >/dev/null
refute "$(cb report latest)" "t006:" "a proposed task is not planned"

# the evening keeps counts, never titles
cb day end >/dev/null
out="$(data_cat growth/days.jsonl)"; say "$out"
expect "$out" '"day"' "the evening counts are saved"
refute "$out" "vector search" "no task title in the counts"

cb goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 45 >/dev/null
expect "$(growth)" '"minutes": 45' "the lane follows the changed goal"
"$ROOT/.venv/bin/python" -c 'from careerbrew import goals; goals.remove(goals.load()["queue"][0]["id"])'
out="$(growth)"; say "$out"
expect "$out" '"goal": null' "the removed goal is gone on the next run"
expect "$out" '"lane": null' "and so is the lane"

# 4. job-hunt data stays blocked on this machine
out="$(cb goals set "Onsite" --kind interview 2>&1 || true)"
expect "$out" "corporate" "a job-hunt goal is still refused"

for word in interview recruiter hiring résumé "job search" "job hunt" "job offer" LinkedIn applicant; do
  if grep -qiF -- "$word" <<<"$seen"; then printf '%s\n' "$seen" >&2; fail "no job-search word in any output (found: $word)"; fi
done
echo "ok US-133 corporate growth"
