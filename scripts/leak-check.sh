#!/usr/bin/env bash
# Block commits and pushes that carry private data: any path under private/, or any
# sensitive term (profile, private/sensitive-terms.txt, installed plugins). Prints
# term ids, never the terms. Usage: scripts/leak-check.sh [--staged]
# The native scan runs it (scripts/native.sh): no uv or Python. A scan it cannot
# finish (exit 64, for example terms it cannot read) fails, so nothing passes unscanned.
set -euo pipefail
cd "$(dirname "$0")/.."
rc=0
scripts/native.sh privacy scan "$@" || rc=$?
# 64: the built program cannot answer here. Never a pass; say what to check.
[ "$rc" != 64 ] || echo "leak-check: FAILED, nothing was scanned. Check that profile.yaml, sensitive-terms.txt and each plugin's terms file in the data folder can be read (careerbrew data show <file> --keys), and that HOME or CAREERBREW_HOME is set." >&2
exit "$rc"
