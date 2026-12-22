#!/usr/bin/env bash
# Run from the repository root. Re-record only from the frozen Python tree.
set -euo pipefail
pin=7a3aa98ffb12d28af038aab77113b62b2bfed486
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
    hosted)
        # A blank dispatch must never select the default (every suite).
        [[ ${STEP_SUITES:-} != *$'\n'* ]] || { echo 'Use one line of suite names' >&2; exit 2; }
        read -r -a requested <<< "${STEP_SUITES:-}"
        (( ${#requested[@]} )) || { echo 'Name at least one step suite' >&2; exit 2; }
        set -- "${requested[@]}"
        ;;
    record) shift ;;
    replay) shift; [[ $# == 0 ]] || { echo "replay runs all suites" >&2; exit 2; } ;;
    *) echo "usage: $0 hosted | record [suite ...] | replay" >&2; exit 2 ;;
esac

step_suites "$tests" > "$scratch/names" || { echo "cannot list recorded step tests" >&2; exit 1; }
[[ -s "$scratch/names" ]] || { echo "no recorded step tests" >&2; exit 1; }
suites=("$@")
if (( $# == 0 )); then
    while read -r suite; do suites+=("$suite"); done < "$scratch/names"
fi
for suite in "${suites[@]}"; do
    if [[ ! "$suite" =~ ^step_[a-zA-Z0-9_]+$ ]]; then
        echo 'Invalid suite name. Expected ^step_[a-zA-Z0-9_]+$' >&2
        exit 2
    fi
    if ! grep -Fxq "$suite" "$scratch/names"; then
        echo "missing oracle test for $suite" >&2
        exit 1
    fi
done

record_twice() {
    local suite
    mkdir "$scratch/first"
    "$0" record "${suites[@]}"
    for suite in "${suites[@]}"; do
        cp "$fixtures/$suite.json" "$scratch/first/"
    done
    "$0" record "${suites[@]}"
    for suite in "${suites[@]}"; do
        cmp -s "$scratch/first/$suite.json" "$fixtures/$suite.json" || {
            echo "$suite: the two recordings differ" >&2
            exit 1
        }
        echo "$suite: two identical recordings"
    done
}

stage_answers() {
    local out="${RUNNER_TEMP:?}/step-answers" suite file changed=false
    mkdir "$out"
    for suite in "${suites[@]}"; do
        file="$fixtures/$suite.json"
        if git ls-files --error-unmatch -- "$file" >/dev/null 2>&1 && git diff --quiet HEAD -- "$file"; then
            echo "$suite: unchanged"
        else
            echo "$suite: changed"
            cp "$file" "$out/"
            changed=true
        fi
    done
    echo "changed=$changed" >> "${GITHUB_OUTPUT:?}"
}

# A test may construct a Python command inside an oracle callback. Reject
# execution during replay, including absolute paths and ignored failures.
without_python() {
    local trace="$scratch/exec" status=0
    if [[ $mode == hosted ]]; then
        strace -f -qq -e trace=execve,execveat -s 0 -o "$trace" "$@" || status=$?
        [[ -s $trace ]] || return 1
        if grep -Eq 'execve(at)?\([^"]*"([^"]*/)?python([0-9]+(\.[0-9]+)*)?"' "$trace"; then
            echo "$suite: live Python during replay. Move that test to a separate file." >&2
            return 64
        else
            [[ $? == 1 ]] || return 1
        fi
        return "$status"
    fi
    "$@"
}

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
replay|hosted)
    [[ ! -e .venv ]] || { echo 'Run replay before environment setup in a clean checkout.' >&2; exit 1; }
    if [[ $mode == hosted ]]; then
        # Prove the tracer sees an absolute path even if the parent ignores the result.
        ln -s /bin/true "$scratch/python3.12"
        control=0
        without_python bash -c '"$1" || :; exit 0' _ "$scratch/python3.12" 2>"$scratch/control.err" || control=$?
        [[ $control == 64 ]] || { echo 'Live Python replay control failed' >&2; exit 1; }
        record_twice
    else
        check_pairs "$fixtures" "$scratch/names" || { echo "step tests and recordings differ" >&2; exit 1; }
    fi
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
        if ! without_python env -i CB_REPLAY_USED="$used" PATH="$scratch/bin" CAREERBREW_TEST_TOOL_PATH="$scratch/bin" "$binary" | tee "$scratch/output"; then
            failed+=("$suite")
        elif ! complete_suite "$scratch/output" "$used" "$fixtures/$suite.json" step; then
            echo "$suite has no tests, no cases or unused records, record again" >&2
            failed+=("$suite")
        fi
    done
    (( ${#failed[@]} == 0 )) || { echo "failed suites: ${failed[*]}" >&2; exit 1; }
    if [[ $mode == hosted ]]; then
        stage_answers
    fi
    ;;
esac
