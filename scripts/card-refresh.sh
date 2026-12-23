#!/usr/bin/env bash
# rust-tooling: cargo builds the card reviewer on each run, so setup need not rebuild it.
# Keep caller-relative plan paths while selecting this checkout's tutor.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
exec cargo run --quiet --locked --manifest-path "$root/Cargo.toml" -p careerbrew-tutor --bin card-refresh -- "$@"
