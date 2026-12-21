#!/usr/bin/env bash
# Runs only after the parent installed its exact owned environment.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
printf 'issue373 UI invocation: mode=%s pid=%s output=%s\n' "$ISSUE373_MODE" "$$" "$ISSUE373_RUN"
status=2
finish() { printf '%s\n' "$status" > "$ISSUE373_RUN/runner.exit"; }
trap finish EXIT
metadata="${ISSUE373_METADATA:?owned metadata tool required}"
"$metadata" entry
cd "$ROOT/web"
set +e
"$ISSUE373_NODE" node_modules/playwright/cli.js test --config playwright.issue373.config.ts > "$ISSUE373_RUN/playwright.stdout" 2> "$ISSUE373_RUN/playwright.stderr"
status=$?
set -e
printf '%s\n' "$status" > "$ISSUE373_RUN/playwright.exit"
cd "$ROOT"
set +e
"$metadata" terminal
status=$?
set -e
if [ "$status" -ne 0 ]; then cat "$ISSUE373_RUN/terminal.json"; fi
exit "$status"
