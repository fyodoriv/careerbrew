#!/usr/bin/env bash
# e2e: weight: 268  (usual seconds on a hosted runner; scripts/e2e.sh E2E_SHARD)
# US-72: second share of the functional Playwright spec files.
source "$(dirname "$0")/lib.sh"
browser_story  # own port and output folder: browser stories run in parallel
cd "$ROOT/web"
env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS PLAYWRIGHT_JSON_OUTPUT_FILE="$SCRATCH/discovery.json" npx playwright test --shard=2/2 --list --reporter=json >/dev/null || fail "machine-readable test discovery"
# the public study deck stays on, as in US-35: Practice, Library, and the card steps read real explanations.
out="$(env -u CAREERBREW_HOME -u CAREERBREW_PUBLIC_CARDS PLAYWRIGHT_JSON_OUTPUT_FILE="$SCRATCH/execution.json" npx playwright test --shard=2/2 --reporter=line,json 2>&1)" || { echo "$out"; fail "browser suite shard 2/2"; }
browser_shard_receipts "$out"
node slowest-cases.cjs "$SCRATCH/execution.json" || fail "the slowest cases"
echo "ok US-72 browser suite shard 2/2"
