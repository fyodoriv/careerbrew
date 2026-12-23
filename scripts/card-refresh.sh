#!/usr/bin/env bash
# Keep caller-relative plan paths while selecting this checkout's tutor.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
exec cargo run --quiet --locked --manifest-path "$root/Cargo.toml" -p careerbrew-tutor --bin card-refresh -- "$@"
