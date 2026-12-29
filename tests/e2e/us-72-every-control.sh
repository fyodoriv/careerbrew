#!/usr/bin/env bash
# e2e: weight: 522  (usual seconds on a hosted runner; scripts/e2e.sh E2E_SHARD)
# US-72: first share of the functional Playwright spec files.
source "$(dirname "$0")/lib.sh"
browser_story  # own port and output folder: browser stories run in parallel
cd "$ROOT/web"
total="$(unset CAREERBREW_HOME CAREERBREW_PUBLIC_CARDS; pw_total e2e)"
[ "${total:-0}" -gt 60 ] || fail "Playwright lists every test (got: ${total:-none})"
# US-76 runs the four comfort budget cases, on its fuller data, so they run once in the gate (#3056).
out_of_us72="$(node suite-cover.cjs us72-leaves-out)" || fail "the cases that US-76 runs"
node suite-cover.cjs check || fail "each browser case runs in US-72 or US-76"
env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS PLAYWRIGHT_JSON_OUTPUT_FILE="$SCRATCH/discovery.json" npx playwright test --shard=1/2 --grep-invert "$out_of_us72" --list --reporter=json >/dev/null || fail "machine-readable test discovery"
# the public study deck stays on, as in US-35: Practice, Library, and the card steps read real explanations.
out="$(env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS PLAYWRIGHT_JSON_OUTPUT_FILE="$SCRATCH/execution.json" npx playwright test --shard=1/2 --grep-invert "$out_of_us72" --reporter=line,json 2>&1)" || { echo "$out"; fail "browser suite shard 1/2"; }
browser_shard_receipts "$out"
node slowest-cases.cjs "$SCRATCH/execution.json" || fail "the slowest cases"
# A separate expected-failure probe proves Playwright still reports route-handler errors.
npx playwright test --config route-owner-probe/playwright.config.ts > "$SCRATCH/route-owner-report.json" || fail "route-owner probe runner"
node route-owner-probe/assert-report.cjs "$SCRATCH/route-owner-report.json" || fail "route-owner error propagation"
echo "ok US-72 browser suite shard 1/2"
