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
server="${CAREERBREW_E2E_WEB_SERVER:-python}"
web="${CAREERBREW_WEB_BIN:-}"
# The native front runs careerbrew-native beside it. Build both here, before HOME changes.
# A story builds both programs beside its seed; it can have a made-up HOME, where cargo must not run.
if [[ "$server" == native && -z "$web" && -x "$(dirname "${CAREERBREW_WEB_SEED_BIN:-/none/seed}")/web-component" ]]; then
  web="$(dirname "$CAREERBREW_WEB_SEED_BIN")/web-component"
fi
if [[ "$server" == native && -z "$web" ]]; then
  (cd "$ROOT" && cargo build --quiet --locked -p careerbrew-web --bin web-component -p careerbrew-cli --bin careerbrew-native) >&2
  web="${CARGO_TARGET_DIR:-target}/debug/web-component"
  [[ $web == /* ]] || web="$ROOT/$web"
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
case "$server" in
  standalone)
    unset CAREERBREW_WEB_BIN
    export CAREERBREW_NATIVE_PYTHON=off
    exec "$ROOT/target/release/careerbrew-native" serve --port "${1:-8799}"
    ;;
  python) exec "$ROOT/.venv/bin/careerbrew" serve --port "${1:-8799}" ;;
  native)
    if [[ -z "${CAREERBREW_SERVE_TOKEN:-}" ]]; then
      echo "the native browser server requires CAREERBREW_SERVE_TOKEN" >&2
      exit 2
    fi
    export CAREERBREW_TEST_OWNER=1
    "$ROOT/.venv/bin/careerbrew" config set web_server native >/dev/null
    # `--python` stays until no route forwards (#2476). Early requests wait in the front for that handler.
    export CAREERBREW_NATIVE=off CAREERBREW_NATIVE_PYTHON="$ROOT/.venv/bin/python" CAREERBREW_NATIVE_REPO="$ROOT"
    exec "$web" serve --port "${1:-8799}" --python "$ROOT/.venv/bin/python" --dist "$ROOT/web/dist"
    ;;
  *) printf '%s\n' "CAREERBREW_E2E_WEB_SERVER must be python, native or standalone" >&2; exit 2 ;;
esac
