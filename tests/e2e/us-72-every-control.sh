#!/usr/bin/env bash
# e2e: weight: 590  (usual seconds on a hosted runner; scripts/e2e.sh E2E_SHARD)
# US-72: first share of the functional Playwright spec files.
source "$(dirname "$0")/lib.sh"
browser_story  # own port and output folder: browser stories run in parallel
cd "$ROOT/web"
echo "probe: ready ${SECONDS}s"
total="$(unset CAREERBREW_HOME CAREERBREW_PUBLIC_CARDS; pw_total e2e)"
[ "${total:-0}" -gt 60 ] || fail "Playwright lists every test (got: ${total:-none})"
env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS PLAYWRIGHT_JSON_OUTPUT_FILE="$SCRATCH/discovery.json" npx playwright test --shard=1/2 --list --reporter=json >/dev/null || fail "machine-readable test discovery"
# the public study deck stays on, as in US-35: Practice, Library, and the card steps read real explanations.
out="$(env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS PLAYWRIGHT_JSON_OUTPUT_FILE="$SCRATCH/execution.json" npx playwright test --shard=1/2 --reporter=line,json 2>&1)" || { echo "$out"; fail "browser suite shard 1/2"; }
echo "probe: browser run done ${SECONDS}s"
echo "$out" | grep "probe-visit" || true
jq -r '.. | objects | select(has("tests") and has("title")) | "probe-test \([.tests[].results[].duration] | add) \(.file) \(.title)"' "$SCRATCH/execution.json"
fail "timing probe, to be removed"
browser_shard_receipts "$out"
# A separate expected-failure probe proves Playwright still reports route-handler errors.
npx playwright test --config route-owner-probe/playwright.config.ts > "$SCRATCH/route-owner-report.json" || fail "route-owner probe runner"
node route-owner-probe/assert-report.cjs "$SCRATCH/route-owner-report.json" || fail "route-owner error propagation"
echo "ok US-72 browser suite shard 1/2"
