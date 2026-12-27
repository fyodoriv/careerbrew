#!/usr/bin/env bash
# US-102 starts one server in the browser fixture's fresh process group.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
native="$root/target/release/careerbrew-native"
if [[ "${CAREERBREW_HOME:-}" != "${HOME%/*}/data" ]]; then
  echo "The repair fixture needs a fresh test home." >&2
  exit 2
fi
[[ ! -e "$CAREERBREW_HOME" && ! -L "$CAREERBREW_HOME" ]] || exit 2
export CAREERBREW_NATIVE_PYTHON=off
"$native" init >/dev/null
exec "$native" serve --port "${1:?}"
