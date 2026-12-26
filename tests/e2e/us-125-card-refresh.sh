#!/usr/bin/env bash
# US-125 runs in a temporary vault owned by the Rust test.
set -euo pipefail
cd "$(dirname "$0")/../.."
# A filter matching zero tests also exits successfully. Require the final assertion.
cargo test --locked -p careerbrew-tutor --test card_refresh us_125 -- --exact --nocapture |
  grep -F 'US-125 ok'
