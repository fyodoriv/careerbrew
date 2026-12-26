#!/usr/bin/env bash
# Run the regression evals or the owner's label commands with the native runner.
# CHECK_EVALS=1 scripts/check.sh calls this file.
set -euo pipefail
cd "$(dirname "$0")/.."

run() {
  if [ -n "${EVALS_BIN:-}" ]; then
    exec "$EVALS_BIN" "$@"
  fi
  exec cargo run --quiet --locked -p careerbrew-voice --bin eval-cases -- "$@"
}

if [ "$#" -ne 0 ]; then
  run "$@"
fi

# The regression run leaves frozen cases out of model verdicts and agreement.
frozen="${EVALS_FROZEN:-evals/frozen.yaml}"
if [ "$frozen" != off ] && [ -f "$frozen" ]; then
  EVALS_SKIP="$(tr -c 'A-Za-z0-9_-' ' ' <"$frozen")"
  export EVALS_SKIP
fi
# The cases run the native program of this checkout. Python answers only a case that hands over (evals/cli.sh).
# A caller can supply a different executable to exercise the same cases.
cli="${EVALS_CLI_BIN:-}"
if [ -z "$cli" ]; then
  # A failed build leaves no program; the check below then says so. SETUP_SKIP_RELEASE=1
  # skips the build, and the evals then run the program that is there, even an old one.
  bash scripts/build-native.sh >&2 || true
  if [ -x target/release/careerbrew-native ]; then cli="$PWD/evals/cli.sh"; fi
fi
if [ ! -x "$cli" ]; then
  echo 'FAIL  eval CLI executable is missing' >&2
  exit 1
fi
run --cli "$cli"
