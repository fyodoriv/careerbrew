#!/usr/bin/env bash
# Run the regression evals. CHECK_EVALS=1 scripts/check.sh calls this file.
# Deterministic graders first (evals/run.py): skill structure, act/refrain coverage,
# and CLI cases that run against synthetic data. LLM-judged cases run only when
# EVALS_LLM=1 and a local model is up (config/models.yaml judge route).
set -euo pipefail
cd "$(dirname "$0")/.."
# The frozen set is native only (evals/README.md, "The frozen set"): the Python
# runner would answer a frozen case with another model.
frozen="${EVALS_FROZEN:-evals/frozen.yaml}"
native=""
case "${1:-}" in
  grade | report | freeze) native=1 ;;
  show | label | agreement)
    if [ "$frozen" != off ] && [ -f "$frozen" ]; then
      if [ -z "${2:-}" ] || grep -qxF -- "$2" <(tr -c 'A-Za-z0-9_-' '\n' <"$frozen"); then native=1; fi
    fi
    ;;
esac
# The regression run leaves frozen cases out: no verdict and no label of them.
if [ -z "${1:-}" ] && [ "$frozen" != off ] && [ -f "$frozen" ]; then
  EVALS_SKIP="$(tr -c 'A-Za-z0-9_-' ' ' <"$frozen")"
  export EVALS_SKIP
fi
if [ -n "$native" ]; then
  [ -z "${EVALS_BIN:-}" ] || exec "$EVALS_BIN" "$@"
  exec cargo run --quiet --locked -p careerbrew-voice --bin eval-cases -- "$@"
fi
exec uv run --quiet python evals/run.py "$@"
