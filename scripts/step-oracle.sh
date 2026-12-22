#!/usr/bin/env bash
# Run from the repository root. Re-record only from the frozen Python tree.
set -euo pipefail
pin=b24f2b1e9a51e8a79d044981afd84a0c8c5352e7
tests=crates/cbcli/tests
fixtures="$tests/common/oracle"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
source scripts/oracle-suite.sh

# Derive the default list from the tests, even when recording a missing file.
step_suites() {
    grep -El '^[[:space:]]*mod[[:space:]]+oracle[[:space:]]*;' "$1"/step_*.rs |
        sed -e 's|.*/||' -e 's/\.rs$//' | LC_ALL=C sort
}

check_pairs() {
    local file
    for file in "$1"/*.json; do
        [[ -f "$file" ]] || return 1
        file=${file##*/}
        echo "${file%.json}"
    done | LC_ALL=C sort > "$scratch/recorded" || return 1
    diff -u "$2" "$scratch/recorded"
}

check_pair_controls() {
    local dir="$scratch/pairs"
    mkdir "$dir"
    echo 'mod oracle;' > "$dir/step_first.rs"
    echo 'mod common;' > "$dir/step_other.rs"
    echo '{}' > "$dir/step_first.json"
    step_suites "$dir" > "$dir/names" || return 1
    check_pairs "$dir" "$dir/names" || return 1
    echo 'mod oracle;' > "$dir/step_second.rs"
    step_suites "$dir" > "$dir/names" || return 1
    if check_pairs "$dir" "$dir/names" >/dev/null; then return 1; fi
    echo '{}' > "$dir/step_second.json"
    echo '{}' > "$dir/step_other.json"
    if check_pairs "$dir" "$dir/names" >/dev/null; then return 1; fi
}

mode=${1:-}
case "$mode" in
    record) shift ;;
    replay) shift; [[ $# == 0 ]] || { echo "replay runs all suites" >&2; exit 2; } ;;
    *) echo "usage: $0 record [suite ...] | replay" >&2; exit 2 ;;
esac

step_suites "$tests" > "$scratch/names" || { echo "cannot list recorded step tests" >&2; exit 1; }
[[ -s "$scratch/names" ]] || { echo "no recorded step tests" >&2; exit 1; }
suites=("$@")
if (( $# == 0 )); then
    while read -r suite; do suites+=("$suite"); done < "$scratch/names"
fi
for suite in "${suites[@]}"; do
    if [[ ! "$suite" =~ ^step_[a-zA-Z0-9_]+$ ]] || ! grep -Fxq "$suite" "$scratch/names"; then
        echo "missing oracle test for $suite" >&2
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
        jq -e '.cases | type == "object" and length > 0' "$scratch/$fixtures/$suite.json" >/dev/null
        cp "$scratch/$fixtures/$suite.json" "$fixtures/"
    done
    ;;
replay)
    [[ ! -e .venv ]] || { echo 'Run replay before environment setup in a clean checkout.' >&2; exit 1; }
    check_pairs "$fixtures" "$scratch/names" || { echo "step tests and recordings differ" >&2; exit 1; }
    if ! check_pair_controls || ! check_controls step "$scratch"; then
        echo "step replay controls failed" >&2
        exit 1
    fi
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
        if ! env -i CB_REPLAY_USED="$used" PATH="$scratch/bin" CAREERBREW_TEST_TOOL_PATH="$scratch/bin" "$binary" | tee "$scratch/output"; then
            failed+=("$suite")
        elif ! complete_suite "$scratch/output" "$used" "$fixtures/$suite.json" step; then
            echo "$suite has no tests, no cases or unused records, record again" >&2
            failed+=("$suite")
        fi
    done
    (( ${#failed[@]} == 0 )) || { echo "failed suites: ${failed[*]}" >&2; exit 1; }
    ;;
esac
