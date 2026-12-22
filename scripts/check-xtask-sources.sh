#!/usr/bin/env bash
# rust-tooling: runs the development-only xtask checker for ignored sources.
# Keep clean commits cheap. Git quotes unusual names, so any match is
# nonempty. The native checker reads the raw paths and prints exact fixes.
set -euo pipefail
ignored="$(git ls-files --others --ignored --exclude-standard -- 'xtask/src/*.rs' 'xtask/tests/*.rs')"
if [[ -n "$ignored" ]]; then
    exec cargo run --quiet --locked --offline -p careerbrew-xtask --bin careerbrew-xtask -- check-xtask-sources
fi
