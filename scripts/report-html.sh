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
# Require a built renderer. An old release can decline before its first write.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
native="$root/target/release/careerbrew-native"
if [ ! -x "$native" ] && [ ! -x "${CAREERBREW_NATIVE_BIN:-}" ]; then
  echo "Report unavailable. Run scripts/native-program.sh in the checkout." >&2
  exit 127
fi
if [ -x "$native" ]; then
  code=0
  "$native" __report-html html "$@" || code=$?
  # 64: a binary older than this script, or one that cannot tell the data folder or HOME.
  [ "$code" = 64 ] || exit "$code"
  export CAREERBREW_REJECTED_RENDERER="$native"
fi
code=0
bash "$root/scripts/native.sh" __report-html html "$@" || code=$?
case "$code" in
  64) reason="No compatible renderer could produce the full report. The installed program may be too old or the home folder may be unknown." ;;
  127) reason="The native renderer could not start. A compatible program or Cargo is missing." ;;
  *) exit "$code" ;;
esac
[ "$#" -eq 3 ] || [ "$#" -eq 4 ] || exit 2

# Only the fixed reason goes into this page. Never copy the title or log.
mkdir -p -- "$(dirname -- "$3")"
cat >"$3" <<HTML
<!doctype html>
<html lang="en"><meta charset="utf-8"><title>Checkup report unavailable</title>
<h1>Checkup report unavailable</h1>
<p>$reason</p>
<p>Check HOME and CAREERBREW_HOME, run <code>scripts/native-program.sh</code> to update the program, then repeat the checkup.</p>
</html>
HTML
printf 'page: %s\nFull report unavailable. See the page for recovery steps.\n' "$3"
