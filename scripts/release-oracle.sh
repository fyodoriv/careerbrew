#!/usr/bin/env bash
# rust-tooling: builds the selected xtask test binaries for recording and replay.
# Record the synthetic release, privacy and receipt suites, or replay with no Python.
set -euo pipefail
pin=f089346d4c2b3e044e4d1a4137a6fef2e1fa46d0
suites=(release_guards release_pattern release_reviews release_tree leak_check browser_test_receipts native_dispatch)
fixtures=xtask/tests/fixtures/oracle
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
source scripts/oracle-suite.sh
case ${1:-} in
    record)
        git archive "$pin" -- . ':!private/**' ':!data/**' ':!**/private/**' ':!**/data/**' | tar -x -C "$scratch"
        printf '%s\n' "$pin" > "$scratch/revision"
        uv sync --locked --directory "$scratch" --no-dev --quiet
        for suite in "${suites[@]}"; do
            CB_RELEASE_REFERENCE="$scratch" cargo test --locked -p careerbrew-xtask --test "$suite"
        done
        for suite in "${suites[@]}"; do
            cp "$scratch/answers/$suite.json" "$fixtures/"
        done
        ;;
    replay)
        [[ ! -e .venv ]] || { echo 'Run in a checkout without .venv.' >&2; exit 1; }
        check_controls release "$scratch" || { echo "release replay controls failed" >&2; exit 1; }
        mkdir "$scratch/bin"
        for tool in git grep env sh dirname; do
            ln -s "$(command -v "$tool")" "$scratch/bin/$tool"
        done
        # The dispatch controls also run the shell versions of input-key and check-docs.
        mkdir "$scratch/wrappers"
        for tool in bash basename find head mktemp rm cp shasum cut sort sed; do
            ln -s "$(command -v "$tool")" "$scratch/wrappers/$tool"
        done
        for suite in "${suites[@]}"; do
            tools="$scratch/bin"
            if [[ $suite == native_dispatch ]]; then tools="$tools:$scratch/wrappers"; fi
            binary=$(cargo test --locked --no-run -p careerbrew-xtask --test "$suite" --message-format=json-render-diagnostics |
                jq -er --arg suite "$suite" 'select(.reason == "compiler-artifact" and .target.name == $suite and .profile.test) | .executable')
            used="$scratch/used"
            : > "$used"
            env -i CB_REPLAY_USED="$used" TZ="${TZ:-UTC}" PATH="$tools" HOME="$scratch" "$binary" | tee "$scratch/output"
            complete_suite "$scratch/output" "$used" "$fixtures/$suite.json" release >/dev/null || {
                echo "$suite has no tests, no cases or unused records, record again" >&2
                exit 1
            }
        done
        ;;
    *) echo "usage: $0 record|replay" >&2; exit 2 ;;
esac
