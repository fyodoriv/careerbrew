#!/usr/bin/env bash
# rust-tooling: runs the development-only xtask checker for ignored sources.
# Filter NUL-delimited names here so literal Git pathspecs, quotes and
# newlines cannot hide a source. Drain the pipe to preserve Git failures.
set -euo pipefail
ignored="$(
    git ls-files -z --others --ignored --exclude-standard -- xtask/src xtask/tests |
        while IFS= read -r -d '' path; do
            if [[ $path == *.rs ]]; then printf x; fi
        done
)"
if [[ -n "$ignored" ]]; then
    exec cargo run --quiet --locked --offline -p careerbrew-xtask --bin careerbrew-xtask -- check-xtask-sources
fi
