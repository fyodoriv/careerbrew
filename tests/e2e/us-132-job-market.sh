#!/usr/bin/env bash
# US-132: job-market facts by role, level and city. The public rows come from knowledge/job-market.yaml,
# your own rows from jobs/market.yaml, and cashcast reads the JSON. Synthetic company and amounts.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null

out="$(cb jobs market --role ai-engineer --level staff --city toronto)"
expect "$out" "Postings behind each median:" "the table counts postings"
expect "$out" "Work permits:" "permits always print"
refute "$out" "san-francisco ai-engineer staff" "the city filter holds"

data_write jobs/market.yaml <<'YAML'
pay:
  - {id: "offer-exampleco", city: "toronto", role: "ai-engineer", level: "staff", company: "exampleco", currency: "CAD", low: 123000, mid: 123000, high: 123000, salary_only: true, basis: "offer"}
YAML
out="$(cb jobs market --city toronto)"
refute "$out" "exampleco" "a private row stays hidden without --show"
expect "$out" "1 private row(s) hidden" "it says how many are hidden"
out="$(cb jobs market --json --city toronto --show)"
refute "$out" "exampleco" "a piped --show is ignored"
expect "$out" '"private_hidden": 1' "it still counts the hidden row"
json="$(CAREERBREW_READER=cashcast cb jobs market --json --city toronto --show)"
expect "$json" '"schema": "careerbrew.jobs-market/1"' "the contract name"
expect "$json" '"id": "offer-exampleco"' "a private row is added"
expect "$json" '"private": true' "a private row is marked"

# Each median comes from its own postings. The Toronto sample counts jobs open to all of Canada,
# so a company with a Canadian range must be in it.
uv run --project "$ROOT" python -I - "$ROOT/knowledge/job-market.yaml" <<'PY' || fail "the check of medians against postings failed (reason above)"
import statistics
import sys

import yaml

facts = yaml.safe_load(open(sys.argv[1]))
key = lambda row: (row["city"], row["role"], row["level"])
company = lambda row: row["title"].split(",")[0].lower()
groups = {}
for post in facts["postings"]:
    groups.setdefault(key(post), []).append(post)
bad = []
for group, posts in groups.items():
    names = [company(post) for post in posts]
    if len(names) != len(set(names)):
        bad.append(f"{group}: a company has two postings")
    if not [pay for pay in facts["pay"] if pay.get("basis") == "postings" and not pay.get("company") and key(pay) == group]:
        bad.append(f"{group}: postings with no median row")
for pay in facts["pay"]:
    if pay.get("basis") != "postings":
        continue
    posts = groups.get(key(pay), [])
    if pay.get("company"):
        if pay["city"] == "toronto" and pay["company"] not in [company(post) for post in posts]:
            bad.append(f"{pay['id']}: not counted in its city's median")
        continue
    if pay["reports"] != len(posts):
        bad.append(f"{pay['id']}: {pay['reports']} reports, {len(posts)} postings")
    columns = {
        "low": [post["low"] for post in posts],
        "mid": [(post["low"] + post["high"]) / 2 for post in posts],
        "high": [post["high"] for post in posts],
    }
    for name, values in columns.items():
        if abs(pay[name] - statistics.median(values)) > 500:
            bad.append(f"{pay['id']}: {name} {pay[name]}, postings give {statistics.median(values):.0f}")
print("\n".join(bad))
sys.exit(bool(bad))
PY

# The skill keeps its two hand-offs: money goes to cashcast, and its answer rules come from there.
skill="$(cat "$ROOT/skills/careerbrew-job-market/SKILL.md")"
expect "$skill" "Money questions go to cashcast" "the skill hands money questions over"
expect "$skill" 'skills/job-compare/SKILL.md' "the skill names cashcast's answer rules"
# shellcheck disable=SC2016 # the backticks are text to find
expect "$skill" 'Never pass `--show` yourself' "the skill keeps private rows hidden"

rc=0; out="$(cb data show jobs/market.yaml 2>&1)" || rc=$?
[ "$rc" -eq 3 ] || fail "a piped data show of your offers is refused (got $rc)"
refute "$out" "exampleco" "and prints none of them"

rc=0; out="$(cb jobs market --role astronaut 2>&1)" || rc=$?
[ "$rc" -eq 2 ] || fail "an unknown role exits 2 (got $rc)"
expect "$out" "on file: ai-engineer" "it lists the roles on file"

printf 'pay: [unclosed\n' | data_write jobs/market.yaml
rc=0; out="$(cb jobs market 2>&1)" || rc=$?
[ "$rc" -eq 2 ] || fail "a broken private file exits 2 (got $rc)"
expect "$out" "jobs/market.yaml is not valid YAML" "the error names the file"
refute "$out" "Traceback" "no traceback"
corp="$SCRATCH/corp"
CAREERBREW_HOME="$corp" cb machine set corporate >/dev/null
rc=0; out="$(CAREERBREW_HOME="$corp" cb jobs market 2>&1)" || rc=$?
[ "$rc" -ne 0 ] || fail "a corporate machine is refused"
expect "$out" "personal-only" "the refusal says why"
echo "US-132 ok"
