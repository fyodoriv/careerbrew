#!/usr/bin/env bash
# Helper (not a story file): seed a synthetic data root and run `careerbrew serve` for the Playwright suite.
# Usage: web-seed-and-serve.sh <port>   (env CAREERBREW_SERVE_TOKEN fixes the token)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
FIX="$ROOT/tests/fixtures"
# Never the Keychain key, never the real endpoint: no test sends telemetry (US-89).
export CAREERBREW_POSTHOG_KEY="" CAREERBREW_POSTHOG_PERSONAL_KEY="" CAREERBREW_TELEMETRY_URL="http://127.0.0.1:9"
# Only the launcher-created scratch folder can get a new marker here.
if [[ -z "${CAREERBREW_HOME:-}" ]]; then
  scratch="$(mktemp -d "${TMPDIR:-/tmp}/careerbrew-web.XXXXXX")"
  export CAREERBREW_HOME="$scratch/data"
  : > "$scratch/.data.careerbrew-test-owner"
fi
parent="$(dirname "$CAREERBREW_HOME")"
name="$(basename "$CAREERBREW_HOME")"
marker="$parent/.$name.careerbrew-test-owner"
if [[ "$name" == . || "$name" == .. || "$name" == / || -L "$parent/$name" || ! -f "$marker" || -L "$marker" || -s "$marker" ]]; then
  echo "web seed requires a test home" >&2
  exit 2
fi
# A story passes the built seed in CAREERBREW_WEB_SEED_BIN: its server can have a made-up HOME, where cargo
# must not run. Without it, build here, under the caller's HOME.
seed="${CAREERBREW_WEB_SEED_BIN:-}"
if [[ -z "$seed" ]]; then
  (cd "$ROOT" && cargo build --quiet --locked -p careerbrew-xtask --bin web-seed) >&2
  target="${CARGO_TARGET_DIR:-target}"
  [[ $target == /* ]] || target="$ROOT/$target"
  seed="$target/debug/web-seed"
fi
# Seeder/server process scope only: the parent browser keeps its HOME and cached browser binaries.
export HOME="${CAREERBREW_CLIENT_HOME:-$(dirname "$CAREERBREW_HOME")/client-home}"
mkdir -p "$HOME"
export CAREERBREW_CLAUDE_CONFIG="$HOME/.claude.json" CAREERBREW_CODEX_CONFIG="$HOME/.codex/config.toml"
export XDG_STATE_HOME="$HOME/.local/state"
# Only the base knowledge set (5 sample companies): pictures do not depend on optional batch files.
# `api-timing` turns this off: with the variable set, the Rust server hands the planner views to Python.
[[ -n "${CAREERBREW_E2E_ALL_KNOWLEDGE:-}" ]] || export CAREERBREW_EXTRA_KNOWLEDGE=0
export CAREERBREW_LLM=off CAREERBREW_NOTIFY=off CAREERBREW_NOW="${CAREERBREW_NOW:-2026-10-19T09:00}"
export CAREERBREW_KEY_FILE="${CAREERBREW_KEY_FILE:-$CAREERBREW_HOME/../key}" CAREERBREW_PAIR_KEY_FILE="${CAREERBREW_PAIR_KEY_FILE:-$CAREERBREW_HOME/../pair}" CAREERBREW_BACKUP_DIRS="${CAREERBREW_BACKUP_DIRS:-$CAREERBREW_HOME/../backups}"
# The data: one careerbrew command per step (xtask/src/bin/web-seed.rs).
"$seed" "$FIX"
# US-126: exercise the real Actions handler without starting a job-board scan.
export CAREERBREW_CAREER_OPS_DIR="$HOME/career-ops-code"
mkdir -p "$CAREERBREW_CAREER_OPS_DIR" "$HOME/bin"
printf '{}\n' > "$CAREERBREW_CAREER_OPS_DIR/package.json"
cat > "$HOME/bin/npm" <<'SH'
#!/bin/sh
printf 'npm <%s>' "$1"
shift
printf ' <%s>' "$@"
printf '\n'
SH
chmod +x "$HOME/bin/npm"
export PATH="$HOME/bin:$PATH"
# The seed connected Slack with this synthetic token, and the server reads recorded answers instead of the network.
export CB_SLACK="synthetic-not-a-token" CAREERBREW_HTTP_FIXTURES="${CAREERBREW_HTTP_FIXTURES:-$FIX/http}"
# The release program is the server (#2246). Python runs only for a view Rust does not build, or,
# off CI, when there is no release build.
program="$ROOT/target/release/careerbrew-native"
case "${CAREERBREW_E2E_WEB_SERVER:-release}" in
  release)
    if [[ -x "$program" ]]; then
      if [[ -x "$ROOT/.venv/bin/python" ]]; then
        export CAREERBREW_NATIVE_PYTHON="${CAREERBREW_NATIVE_PYTHON:-$ROOT/.venv/bin/python}" CAREERBREW_NATIVE_REPO="$ROOT"
      fi
      exec "$program" serve --port "${1:-8799}"
    fi
    [[ "${CI:-}" != true ]] || { echo "no release program at $program: on CI the web server does not run on Python instead (scripts/build-native.sh)" >&2; exit 1; }
    exec "$ROOT/.venv/bin/careerbrew" serve --port "${1:-8799}"
    ;;
  native)
    export CAREERBREW_WEB_BIN="${CAREERBREW_WEB_BIN:-$ROOT/target/debug/web-component}"
    exec "$ROOT/.venv/bin/python" -I "$ROOT/tests/e2e/web_seed.py" --serve-native "${1:-8799}"
    ;;
  *) printf '%s\n' "CAREERBREW_E2E_WEB_SERVER must be release or native" >&2; exit 2 ;;
esac
