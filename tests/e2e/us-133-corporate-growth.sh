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

# 1. no goal: the report only names the command that sets one
out="$(cb work growth)"; say "$out"
expect "$out" "No growth goal yet" "no goal, no report"
expect "$out" "careerbrew goals set" "it names the command"
expect "$(cb work growth --json)" '"goal": null' "the JSON says there is no goal"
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

# 3. job-hunt data stays blocked on this machine
out="$(cb goals set "Onsite" --kind interview 2>&1 || true)"
expect "$out" "corporate" "a job-hunt goal is still refused"

for word in interview recruiter hiring résumé "job search" "job hunt" "job offer" LinkedIn applicant; do
  if grep -qiF -- "$word" <<<"$seen"; then printf '%s\n' "$seen" >&2; fail "no job-search word in any output (found: $word)"; fi
done
echo "ok US-133 corporate growth"
