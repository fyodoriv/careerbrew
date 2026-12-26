#!/usr/bin/env bash
# Playwright owns this whole command group, including the real app build.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
"${ISSUE373_METADATA:?owned metadata tool required}" startup "$1" "$2" "$$"
scenario="$1"; run="$2"
first=ascii
case "$ISSUE373_MODE" in comfort|geometry|paint|proof-before|proof-after) first=crowded;; esac
if [ "$scenario" = "$first" ]; then
  cd "$ROOT/web"
  "$ISSUE373_NODE" node_modules/vite/bin/vite.js build --config vite.issue373.config.ts --configLoader runner > "$run/build.stdout" 2> "$run/build.stderr"
  printf 'actual Vite exit0\n' > "$run/build.ok"
else
  # Readiness is the completed owned build, never a timeout or a sleep. The
  # maintained Playwright webServer startup bound is 180s for this whole group.
  until [ -f "$run/build.ok" ]; do sleep 0.05; done
fi
cd "$ROOT"
exec "$ROOT/.venv/bin/python" -I -B "$ROOT/tests/safety/issue373_server.py" "$scenario" "$run"
