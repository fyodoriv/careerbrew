#!/usr/bin/env bash
# US-131: is this profession switch realistic? A synthetic career-ops checkout and synthetic O*NET and rate
# files stand in for the network. The real reader, the rules, the samples, the verdict and the page run.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
CODE="$SCRATCH/career-ops-code"
cp -R "$FIX/profession/career-ops" "$CODE"
export CAREERBREW_CAREER_OPS_DIR="$CODE" CAREERBREW_HTTP_FIXTURES="$FIX/http" CAREERBREW_NOW=2026-12-21T10:00
data_write profile.yaml <<YAML
name: $CANARY_PERSON
employer: $CANARY_EMPLOYER
skills: {python: 4}
YAML

# 1. Private inputs are saved; a wrong one is refused.
expect "$(cb jobs profession set --set education=bachelor --set pay_floor=150000 --set current_base=160000)" "saved pay_floor" "private inputs are saved"
out="$(cb jobs profession set --set education=genius 2>&1 || true)"
expect "$out" "education must be one of" "error case: an unknown education level is refused"

# 2. Check: companies are counted, and nothing is estimated before the samples are read.
out="$(cb jobs profession check --from "software developer" --to "AI engineer" --country CA --place remote --meaning "AI engineer=ai engineer@15-2051.00" 2>&1)" || fail "check: $out"
expect "$out" "AI engineer: not checked" "no verdict before the samples are labeled"
refute "$out" "%" "no likelihood before the samples are labeled"
expect "$(cb jobs profession label)" "openings:ai-engineer: 0 of 4 rows labeled" "four companies: no repeat, hybrid job, other country, intern or job seeker"
rows="$(cb jobs profession label --rule openings:ai-engineer)"
expect "$rows" "Sample Seven" "a Hacker News opening is counted"
expect "$rows" "Sample Ten" "a national job bank opening is counted"
expect "$(cb jobs profession label --rule pay)" "base pay here: 176,800 to 197,600 CAD" "an hourly job bank wage is read as yearly pay"
expect "$(cat "$CODE/requests.log")" "jobbank.gc.ca/jobsearch/feed/jobSearchRSSfeed?searchstring=ai+engineer" "the job bank is asked for the job title"
for wrong in "Sample Two" "Sample Three" "Sample Five" "Sample Six" "Sample Eight" "Sample Nine"; do refute "$rows" "$wrong" "not an opening here"; done

# 3. Privacy: no private value reached the public side.
refute "$(cat "$CODE/requests.log")" "CANARY" "no private value in a request"
refute "$(cat "$CODE/requests.log")" "150000" "no pay in a request"

# 4. Label every sample: then the verdict, its range and its conditions appear.
expect "$(cb jobs profession label --rule education)" 'needs: master | "Requirements: Master'"'"'s or PhD' "the lowest accepted degree counts"
expect "$(cb jobs profession label --rule education)" 'needs: none | "Nice to have: PhD in Statistics"' "a posting in HTML keeps its headings"
cb jobs profession label --rule openings:ai-engineer --labels rrrr >/dev/null
cb jobs profession label --rule education --labels rrrrr >/dev/null
out="$(cb jobs profession label --rule pay --labels rrrr)"
expect "$out" "Estimate: " "the range is labeled as an estimate"
expect "$out" "counting only jobs that accept the education you have now" "the education condition is stated"
expect "$out" "at or above your floor" "the pay condition is stated"
cb jobs profession label --rule tools --labels rrr >/dev/null
show="$(cb jobs profession show --json)"
expect "$show" "Broken Board" "an unread board is named"
expect "$show" "CC BY 4.0" "the source terms are saved"
expect "$show" '"kind": "tool"' "a missing tool is a gap"
page="$(ls "$CAREERBREW_HOME"/out/reports/profession-switch-*.html | tail -1)"
[ -n "$page" ] || fail "the report page exists"

# 5. A corporate machine refuses it.
corp="$SCRATCH/corp"
mkdir -p "$corp"
CAREERBREW_HOME="$corp" cb init >/dev/null
CAREERBREW_HOME="$corp" cb machine set corporate >/dev/null
expect "$(CAREERBREW_HOME="$corp" cb jobs profession show 2>&1 || true)" "corporate" "error case: refused on a corporate machine"

event_seen jobs.profession
event_seen cli.run
echo "PASS US-131"
