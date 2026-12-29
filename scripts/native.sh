#!/usr/bin/env bash
# Run this checkout's native careerbrew program, without uv or Python:
#   scripts/native.sh <careerbrew arguments>
# A built program that is current runs at once (scripts/build-native.sh --check); else cargo builds and runs it.
# rust-tooling: builds Rust when no current program exists (xtask/tests/rust_layout.rs).
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
# The program reads this checkout (its private/ folder too), never the one a launcher named.
export CAREERBREW_NATIVE_REPO="$root"
check=(--check)
if [ "${1:-} ${2:-}" = "privacy scan" ]; then check+=(--scan); fi
if bash "$root/scripts/build-native.sh" "${check[@]}" >/dev/null 2>&1; then
  program="${CAREERBREW_NATIVE_BIN:-$root/target/release/careerbrew-native}"
  # A downloaded binary may pass --check without supporting the report entry.
  if [ "${1:-}" = __report-html ] && [ "$program" -ef "${CAREERBREW_REJECTED_RENDERER:-}" ]; then
    echo "No compatible report renderer. Run scripts/native-program.sh or set CAREERBREW_NATIVE_BIN to a newer build." >&2
    exit 64
  fi
  exec "$program" "$@"
fi
# A usable local program needs neither a compiler nor a writable cache.
# Only prepare the shared scanner on a miss. Never retry a failed scan.
if [ "$PWD" = "$root" ] && [ "${check[1]:-}" = --scan ] &&
   [ -z "${CI:-}${GITHUB_ACTIONS:-}${CAREERBREW_NATIVE_BIN:-}" ] &&
   [ -n "${HOME:-}" ] && [ -f "$root/crates/setup/src/bin/scan_cache.rs" ] &&
   helper="$(bash scripts/build-native.sh --scan-selector)"; then
  exec "$helper" "${helper%/*}" "$@"
fi
case "${1:-}" in
  __report-html|__telemetry-brief)
    echo "No current native program. Run scripts/native-program.sh." >&2
    exit 127 ;;
esac
echo "native.sh: building careerbrew-native; the first build can take minutes" >&2
# Cargo reads the nearest .cargo/config first, then its parents and CARGO_HOME.
# An explicit --target puts even host builds in a separate artifact directory.
configured_target() {
  local dir="$PWD" config value
  if [ -n "${CARGO_BUILD_TARGET:-}" ]; then echo "$CARGO_BUILD_TARGET"; return; fi
  while :; do
    if [ -n "$dir" ]; then config="$dir/.cargo/config"
    elif [ -n "${CARGO_HOME:-${HOME:-}}" ]; then config="${CARGO_HOME:-$HOME/.cargo}/config"
    else break; fi
    [ -f "$config" ] || config="$config.toml"
    if [ -f "$config" ]; then
      value="$(awk '
        { sub(/#.*/, ""); gsub(/[[:space:]"\047]/, "") }
        /^\[/ { build = ($0 == "[build]"); next }
        (build && /^target=/) || /^build\.target=/ {
          sub(/^[^=]*=/, ""); print; exit
        }' "$config")"
      if [ -n "$value" ]; then echo "$value"; return; fi
    fi
    [ -n "$dir" ] || break
    case "$dir" in /) dir= ;; /*/*) dir="${dir%/*}" ;; *) dir=/ ;; esac
  done
}
args=(run --quiet --locked)
target="$(configured_target)"
if [ -n "$target" ]; then
  host="$(rustc -vV | sed -n 's/^host: //p')"
  [ -n "$host" ] || { echo "native.sh: cannot determine the compiler host" >&2; exit 1; }
  if [ "$target" != "$host" ]; then args+=(--target "$host"); fi
fi
exec cargo "${args[@]}" --manifest-path "$root/Cargo.toml" -p careerbrew-cli --bin careerbrew-native -- "$@"
