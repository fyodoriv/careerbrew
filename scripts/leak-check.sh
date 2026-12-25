#!/usr/bin/env bash
# Block commits and pushes that carry private data: any path under private/, or any
# sensitive term (profile, private/sensitive-terms.txt, installed plugins). Prints
# term ids, never the terms. Usage: scripts/leak-check.sh [--staged]
# The native scan runs it (scripts/native.sh): no uv or Python. A scan it cannot
# finish (exit 64, for example terms it cannot read) fails, so nothing passes unscanned.
set -euo pipefail
cd "$(dirname "$0")/.."
exec scripts/native.sh privacy scan "$@"
