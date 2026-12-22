#!/usr/bin/env bash
# Run from the repository root. Re-record only from the frozen Python tree.
set -euo pipefail
pin=7a3aa98ffb12d28af038aab77113b62b2bfed486
tests=crates/cbcli/tests
fixtures="$tests/common/oracle"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
mode=${1:-}
case "$mode" in
    record) shift ;;
    replay) shift; [[ $# == 0 ]] || { echo "replay runs all suites" >&2; exit 2; } ;;
    *) echo "usage: $0 record [suite ...] | replay" >&2; exit 2 ;;
esac

suites=("$@")
if (( $# == 0 )); then
    for file in "$fixtures"/*.json; do
        [[ -f "$file" ]] || { echo "no recorded step suites" >&2; exit 1; }
        name=${file##*/}
        suites+=("${name%.json}")
    done
fi
for suite in "${suites[@]}"; do
    if [[ ! "$suite" =~ ^step_[a-zA-Z0-9_]+$ || ! -f "$tests/$suite.rs" ]]; then
        echo "missing step test file for $suite" >&2
        exit 1
    fi
done

case "$mode" in
record)
    # Later pins also contain old answers. Start each recording with an empty suite.
    git archive "$pin" -- . ":!$fixtures/**" ':!private/**' ':!data/**' ':!**/private/**' ':!**/data/**' | tar -x -C "$scratch"
    mkdir -p "$scratch/$fixtures"
    uv sync --directory "$scratch" --locked --no-dev --quiet
    for suite in "${suites[@]}"; do
        CAREERBREW_STEP_RECORD="$pin" CAREERBREW_STEP_RECORD_ROOT="$scratch" \
            cargo test --locked -p careerbrew-cli --test "$suite"
    done
    mkdir -p "$fixtures"
    for suite in "${suites[@]}"; do
        cp "$scratch/$fixtures/$suite.json" "$fixtures/"
    done
    ;;
replay)
    [[ ! -e .venv ]] || { echo 'Run replay before environment setup in a clean checkout.' >&2; exit 1; }
    mkdir "$scratch/bin"
    failed=()
    # Speech fixtures use cat and dirname. Plugin and readiness cases use Git.
    for tool in cat dirname git; do ln -s "$(command -v "$tool")" "$scratch/bin/$tool"; done
    for suite in "${suites[@]}"; do
        binary="$(cargo test --locked --no-run -p careerbrew-cli --test "$suite" --message-format=json |
            jq -er --arg name "$suite" 'select(.reason == "compiler-artifact" and .target.name == $name and .profile.test) | .executable')"
        # Run every suite and check that each successful suite used every answer.
        used="$scratch/used"
        : > "$used"
        if ! env -i CB_REPLAY_USED="$used" PATH="$scratch/bin" CAREERBREW_TEST_TOOL_PATH="$scratch/bin" "$binary"; then
            failed+=("$suite")
        elif ! jq -e --slurpfile used "$used" '.cases | keys == ($used | unique)' "$fixtures/$suite.json" >/dev/null; then
            echo "$suite has unused records, record again" >&2
            failed+=("$suite")
        fi
    done
    (( ${#failed[@]} == 0 )) || { echo "failed suites: ${failed[*]}" >&2; exit 1; }
    ;;
esac
