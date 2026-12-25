#!/usr/bin/env bash
# Turn a checkup log into one self-contained HTML page: the verdict, the
# blockers, what to do next, and every section in full.
# Usage: scripts/report-html.sh "<title>" <log-file> <out.html>
#        scripts/report-html.sh "<title>" <section-dir> <out.html> <exit code>
# Log shape: "== <section>" or "## <section>" starts a section; a line
# starting with "->" or "Next:" is a next step; a line with FAIL, ✗, "not ok", or "failed" marks its section as a
# blocker; the last "checkup: ..." line is the verdict.
# A section folder (scripts/checkup.sh writes one: NN-<id>.title, .cmd, .log, .rc) gives a richer page,
# kept as a run page under private/out/reports/ (`careerbrew report latest --json`) and copied to <out.html>.
# The page stays local (write it under an ignored folder such as .metrics/).
# The native binary renders it (crates/cbcli/src/steps/report_html.rs), so no uv or Python is needed;
# a checkout with no built binary uses the Python renderer (src/careerbrew/report.py).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
native="$root/target/release/careerbrew-native"
if [ -x "$native" ]; then
  code=0
  "$native" __report-html html "$@" || code=$?
  # 64: a binary older than this script, or one that cannot tell the data folder or HOME.
  [ "$code" = 64 ] || exit "$code"
fi
if [ -x "$root/.venv/bin/python" ]; then
  exec "$root/.venv/bin/python" -m careerbrew.report html "$@"
fi
exec uv run --quiet --project "$root" python -m careerbrew.report html "$@"
