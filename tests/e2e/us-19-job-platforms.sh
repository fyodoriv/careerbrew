#!/usr/bin/env bash
# US-19: find remote and nearby software jobs across the best open job platforms.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
export CAREERBREW_HTTP_FIXTURES="$FIX/http" CB_ADZ="e2e-not-a-key"
expect "$(cb jobs preset)" "Remote preset written" "preset"
# The preset picks no country: Adzuna is skipped with the fix until the user sets one.
out="$(cb jobs scan)"
expect "$out" "skipped adzuna: adzuna source needs \`country\`" "error case: an Adzuna source with no country is skipped with the reason"
expect "$out" "careerbrew data edit jobs/sources.yaml" "the skip line names the fix"
data_cat jobs/sources.yaml | sed -e 's/keychain:careerbrew.adzuna.id/env:CB_ADZ/' -e 's/keychain:careerbrew.adzuna.key/env:CB_ADZ/' | awk '{print} /kind: adzuna/{print "  country: gb"}' | data_write jobs/sources.yaml
expect "$(data_cat jobs/sources.yaml)" "country: gb" "the Adzuna source has a country"
out="$(cb jobs scan)"
expect "$out" "region=2" "remote roles limited to regions not allowed are filtered"
out="$(cb jobs list --top 20)"
for c in AcmeCo NorthCo ZzPlatformCo LakeCo PineCo CedarCo; do expect "$out" "$c" "platform posting from $c"; done
refute "$out" "UsOnlyCo" "US-only role hidden"
expect "$out" "jobs via" "sources are credited"
unset CB_ADZ
out="$(cb jobs scan --no-cache)"
expect "$out" "skipped adzuna" "missing optional credential is explained"
expect "$out" "5 source(s); 1 skipped" "available source count excludes missing credentials"
expect "$out" "scanned 7 posting(s)" "free source postings are saved"
out="$(cb jobs list --top 20)"
expect "$out" "AcmeCo" "free source remains available"
refute "$out" "CedarCo" "old Adzuna posting is not reported as freshly fetched"
expect "$(cb jobs preset 2>&1 || true)" "--force" "error case: preset never overwrites silently"
# levels.fyi through its official free MCP server (issue #317), on recorded synthetic replies: open jobs with
# their pay, the apply link, and a company's staff-level median for a posting that names no pay.
# Pay by level needs the user's own levels.fyi sign-in: `token` is a reference to it (a synthetic value here).
printf 'sources:\n  - kind: levels\n    query: staff software engineer\n    token: env:LEVELS_FYI_TOKEN\n' | data_write jobs/sources.yaml
printf 'remote: required\nregions_ok: [global, us]\nmin_salary: 250000\n' | data_write jobs/criteria.yaml
out="$(LEVELS_FYI_TOKEN=synthetic-levels-token cb jobs scan --no-cache)"
expect "$out" "scanned 3 posting(s) from 1 source(s); 2 pass your criteria; by source: levels.fyi 3" "levels.fyi postings are counted in the summary"
expect "$out" "not-remote=1" "an office job is filtered when remote is required"
out="$(cb jobs list --top 5 --json)"
expect "$out" "levels:lvx0002" "a levels.fyi posting with no posted pay is listed"
expect "$out" '"comp": 1.0' "its comp feature uses the company's staff-level median"
out="$(CAREERBREW_HTTP_FIXTURES="$CAREERBREW_HOME/no-replies" cb jobs scan --no-cache 2>&1 || true)"
expect "$out" "skipped levels: no fixture for levels.fyi search-jobs" "error case: levels.fyi not answering skips the source with the reason"
expect "$out" "previous postings were kept" "error case: the last postings stay"
expect "$(cb jobs list --top 5)" "ExampleCo" "the kept postings are still listed"
echo "ok US-19 job platforms"
