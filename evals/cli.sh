#!/usr/bin/env bash
# The command that the CLI eval cases run: this checkout's native program.
# Seven cases still hand over (exit 64), so Python answers those. Issue #2440 ports them and deletes this file.
set -uo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
CAREERBREW_NATIVE_REPO="$root" "$root/target/release/careerbrew-native" "$@"
code=$?
if [ "$code" != 64 ] || [ ! -x "$root/.venv/bin/careerbrew" ]; then exit "$code"; fi
exec "$root/.venv/bin/careerbrew" "$@"
