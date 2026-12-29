#!/usr/bin/env bash
# rust-tooling: builds the command and a fake judge only to record answers (xtask/tests/rust_layout.rs).
# Run from the repository root. Re-record only from the frozen Python tree.
set -euo pipefail
pin=$(<config/step-oracle-pin.txt)
tests=crates/cbcli/tests
fixtures="$tests/common/oracle"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
source scripts/oracle-suite.sh

# Derive the default list from the tests, even when recording a missing file.
step_suites() {
    scripts/native-suites.sh recorded "$1"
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

batch_size() {
    (( $1 >= 1 && $1 <= 5 )) || { echo 'Name one to five step suites' >&2; return 2; }
}

portable_suite() {
    local name=$1 file platform
    shift
    for file in "$@"; do
        if [[ $file == *.rs ]]; then
            # A cfg expression can span lines. Ignore comments about host parity.
            platform=$(jq -Rs '
                gsub("(^|\n)[ \t]*//[^\n]*|/\\*[\\s\\S]*?\\*/"; " ")
                | test("\\bcfg(_attr)?\\s*!?\\s*\\([^;\\]{}]*\\btarget_os\\b")
            ' "$file") || return 1
        else
            platform=$(jq 'tojson | test("darwin|macos|target_os"; "i")' "$file") || return 1
        fi
        if [[ $platform == true ]]; then
            echo "$name: platform-specific suite. Linux recording could discard Mac answers." >&2
            return 2
        fi
        [[ $platform == false ]] || return 1
    done
}

# Decode JSON escapes. Count affected strings, including object keys,
# without copying their contents into a public log.
check_answer() {
    local file=$1 count
    count=$(jq -e --arg tmp "${RUNNER_TEMP:?}" '
        [.. | (strings, (objects | keys[]))
         | select(contains("/home/") or contains($tmp) or
                  contains("/Users/") or contains("/var/folders"))] | length
    ' "$file") || return 1
    if [[ $count != 0 ]]; then
        echo "${file##*/}: $count machine path(s)" >&2
        return 1
    fi
}

hosted_controls() {
    local dir="$scratch/controls" path status
    local fixtures="$scratch/controls" RUNNER_TEMP GITHUB_OUTPUT
    local suites=(step_demo)
    mkdir "$dir"
    status=0
    batch_size 6 2>/dev/null || status=$?
    [[ $status == 2 ]] || return 1
    echo step_demo > "$dir/names"
    echo 'mod oracle; // Same rows on macOS and Linux.' > "$dir/step_demo.rs"
    echo '{"label":"Darwin"}' > "$dir/step_demo.json"
    status=0
    validate_suites "$dir" "$dir" "$dir/names" 2>"$dir/error" || status=$?
    [[ $status == 2 && $(<"$dir/error") == 'step_demo: platform-specific suite.'* ]] || return 1
    echo '{}' > "$dir/step_demo.json"
    validate_suites "$dir" "$dir" "$dir/names" || return 1
    echo '#[cfg(target_os = "macos")]' >> "$dir/step_demo.rs"
    status=0
    validate_suites "$dir" "$dir" "$dir/names" 2>"$dir/error" || status=$?
    [[ $status == 2 && $(<"$dir/error") == 'step_demo: platform-specific suite.'* ]] || return 1

    GITHUB_OUTPUT="$dir/result"
    for path in /home/ temp /Users/ /var/folders; do
        RUNNER_TEMP=$(mktemp -d "$dir/stage.XXXXXX")
        if [[ $path == temp ]]; then path=$RUNNER_TEMP; fi
        printf '{"cases":{"entry":"hidden%s"}}\n' "$path" > "$dir/step_demo.json"
        if stage_answers > /dev/null 2>"$dir/error"; then return 1; fi
        [[ ! -e $GITHUB_OUTPUT && $(<"$dir/error") == 'step_demo.json: 1 machine path(s)' ]] || return 1
    done
    RUNNER_TEMP=$(mktemp -d "$dir/stage.XXXXXX")
    echo '{"cases":{"entry":"<home>"}}' > "$dir/step_demo.json"
    stage_answers > /dev/null || return 1
    [[ $(<"$GITHUB_OUTPUT") == changed=true ]] || return 1
    echo 'Recorder controls passed: batch limit, platform source and recording, four machine paths'
}

stage_answers() {
    local out="${RUNNER_TEMP:?}/step-answers" suite file changed=false
    mkdir "$out" || return 1
    for suite in "${suites[@]}"; do
        file="$fixtures/$suite.json"
        if git ls-files --error-unmatch -- "$file" >/dev/null 2>&1 && git diff --quiet HEAD -- "$file"; then
            echo "$suite: unchanged"
        else
            echo "$suite: changed"
            cp "$file" "$out/" || return 1
            check_answer "$out/$suite.json" || return 1
            changed=true
        fi
    done
    echo "changed=$changed" >> "${GITHUB_OUTPUT:?}"
}

# US-66 owns a voice fixture, outside the CLI suite list.
# Keep the story environment and server trap in a subshell.
record_us66() (
    local fixtures=crates/voice/tests/common/oracle
    local suites=(us66)
    mkdir -p "$fixtures"
    source tests/e2e/lib.sh
    local runner=ad7f8335ca7c061cea7a408f8be35ebe130c2520
    mkdir "$SCRATCH/reference"
    git archive "$pin" -- . ':!private/**' ':!data/**' ':!skills/**' ':!evals/cases/**' | tar -x -C "$SCRATCH/reference"
    git archive HEAD -- skills evals/cases config/models.yaml | tar -x -C "$SCRATCH/reference"
    git show "$runner:evals/run.py" > "$SCRATCH/reference/evals/run.py"
    uv sync --directory "$SCRATCH/reference" --locked --no-dev --quiet
    cargo build --locked -p careerbrew-voice --bin fake-judge
    # The pinned work growth case delegates to the native command.
    cargo build --locked -p careerbrew-cli --bin careerbrew-native
    export CAREERBREW_NATIVE_BIN="$PWD/target/debug/careerbrew-native"
    target/debug/fake-judge "$SCRATCH/port" "$SCRATCH/requests" &
    pid=$!
    trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; rm -rf "$SCRATCH"' EXIT
    for _ in $(seq 100); do [ -s "$SCRATCH/port" ] && break; sleep 0.1; done
    test -s "$SCRATCH/port"
    export EVALS_LLM_URL="http://127.0.0.1:$(cat "$SCRATCH/port")/v1"
    export EVALS_LLM=1 EVALS_FROZEN=off CAREERBREW_NOW=2026-10-22T10:00
    for pass in 1 2; do
      EVALS_CACHE="$SCRATCH/cache-$pass" EVALS_LABELS="$SCRATCH/labels-$pass.jsonl" \
        "$SCRATCH/reference/.venv/bin/python" -I "$SCRATCH/reference/evals/run.py" > "$SCRATCH/report-$pass" || {
          awk '/^FAIL  / {print "Pinned eval failed:", $2}' "$SCRATCH/report-$pass" >&2
          exit 1
        }
    done
    cmp "$SCRATCH/report-1" "$SCRATCH/report-2"
    grep -q '^llm: ' "$SCRATCH/report-1"
    jq -Rs --arg revision "$pin" --arg runner "$runner" \
      '{revision:$revision,runner:$runner,report:.}' "$SCRATCH/report-1" > "$fixtures/us66.json"
    stage_answers
)

mode=${1:-}
trace_replay=false
record_drivers=false
case "$mode" in
    hosted)
        if [[ ${STEP_SUITES:-} == oracle-drivers ]]; then
            record_drivers=true
            STEP_SUITES=step_rust06
        fi
        if [[ ${STEP_SUITES:-} == us66 ]]; then
            record_us66
            exit 0
        fi
        trace_replay=true
        # A blank dispatch must never select the default (every suite).
        [[ ${STEP_SUITES:-} != *$'\n'* ]] || { echo 'Use one line of suite names' >&2; exit 2; }
        read -r -a requested <<< "${STEP_SUITES:-}"
        batch_size "${#requested[@]}"
        set -- "${requested[@]}"
        ;;
    record) shift ;;
    replay)
        shift
        if [[ ${1:-} == --trace ]]; then
            trace_replay=true
            shift
        elif [[ -n ${CI:-} ]]; then
            echo 'CI replay requires --trace' >&2
            exit 2
        fi
        ;;
    *) echo "usage: $0 hosted | record [suite ...] | replay [--trace] [suite ...]" >&2; exit 2 ;;
esac

step_suites "$tests" > "$scratch/names" || { echo "cannot list recorded step tests" >&2; exit 1; }
[[ -s "$scratch/names" ]] || { echo "no recorded step tests" >&2; exit 1; }
suites=("$@")
if (( $# == 0 )); then
    while read -r suite; do suites+=("$suite"); done < "$scratch/names"
fi
validate_suites() {
    local tests=$1 fixtures=$2 names=$3 suite inputs
    # Two runs of one suite would share their files, so one pass could hide one failure.
    if [[ -n $(printf '%s\n' "${suites[@]}" | sort | uniq -d) ]]; then
        echo 'Name each suite once' >&2
        return 2
    fi
    for suite in "${suites[@]}"; do
        if [[ ! "$suite" =~ ^[a-zA-Z0-9_]+$ ]]; then
            echo 'Invalid suite name. Expected ^[a-zA-Z0-9_]+$' >&2
            return 2
        fi
        if ! grep -Fxq "$suite" "$names"; then
            echo "missing oracle test for $suite" >&2
            return 1
        fi
        if [[ $mode == hosted ]]; then
            inputs=("$tests/$suite.rs")
            if [[ -f "$fixtures/$suite.json" ]]; then
                inputs+=("$fixtures/$suite.json")
            fi
            portable_suite "$suite" "${inputs[@]}" || return $?
        fi
    done
}
validate_suites "$tests" "$fixtures" "$scratch/names"
scripts/native-suites.sh routes > "$scratch/routes"

suite_target() {
    awk -v suite="$1" '$1 == suite {print $2; found=1} END {exit !found}' "$scratch/routes"
}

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
            diff <(jq -S . "$scratch/first/$suite.json") <(jq -S . "$fixtures/$suite.json") | head -c 3000 >&2
            exit 1
        }
        echo "$suite: two identical recordings"
    done
}

# Reject the Python interpreter and installed console during replay,
# including absolute paths and ignored failures.
without_live_cli() {
    local label=$1 trace="$scratch/exec.$1" status=0
    shift
    if [[ $trace_replay == true ]]; then
        strace -f -qq -e trace=execve,execveat -s 0 -o "$trace" "$@" || status=$?
        [[ -s $trace ]] || { echo "$label: missing execution trace" >&2; return 1; }
        if grep -Eq 'execve(at)?\([^"]*"([^"]*/)?(python([0-9]+(\.[0-9]+)*)?|\.venv/bin/careerbrew)"' "$trace"; then
            echo "$label: live Python or console during replay." >&2
            return 64
        else
            [[ $? == 1 ]] || { echo "$label: cannot check execution trace" >&2; return 1; }
        fi
        return "$status"
    fi
    "$@"
}

# Only a tracer failure that cut off libtest before its summary (#2919).
tracer_interrupted() {
    local pattern='^strace: ptrace\(PTRACE_LISTEN,pid:[0-9]+,sig:0\): Input/output error$'
    [[ $(tail -n 1 "$1") =~ $pattern ]] || return 1
    if grep -Eq '^test result:| \.\.\. FAILED|panicked at' "$1"; then
        return 1
    else
        [[ $? == 1 ]]
    fi
}

case "$mode" in
record)
    # Later pins also contain old answers. Start each recording with an empty suite.
    git archive "$pin" -- . ":!$fixtures/**" ':!private/**' ':!data/**' ':!**/private/**' ':!**/data/**' | tar -x -C "$scratch"
    # A missing sitecustomize silently disables Python's model guard.
    # tests/__init__.py makes the checkout own the archive import.
    for helper in tests/__init__.py tests/oracles/{model_guard/sitecustomize,legacy_archive}.py; do
        [[ -f "$scratch/$helper" ]] || { echo "Missing pinned $helper" >&2; exit 1; }
    done
    mkdir -p "$scratch/$fixtures"
    # #2244 moved the peer source paths, which `peer status` prints (#2480).
    peers="$scratch/src/careerbrew/peers.py"
    sed -e 's|"src/careerbrew/indie.py"|"crates/cbcli/src/steps/rust28b2_indie.rs"|' \
        -e 's|"src/careerbrew/workday"|"crates/workday"|' "$peers" > "$peers.new"
    mv "$peers.new" "$peers"
    [[ $(grep -cE '"crates/(cbcli/src/steps/rust28b2_indie.rs|workday)"' "$peers") == 2 ]] ||
        { echo 'The pinned peer source paths changed' >&2; exit 1; }
    uv sync --directory "$scratch" --locked --no-dev --quiet
    for suite in "${suites[@]}"; do
        target=$(suite_target "$suite")
        filter=()
        [[ $suite == "$target" ]] || filter=("$suite::")
        CAREERBREW_STEP_RECORD="$pin" CAREERBREW_STEP_RECORD_ROOT="$scratch" \
            cargo test --locked -p careerbrew-cli --test "$target" ${filter[@]+"${filter[@]}"}
    done
    mkdir -p "$fixtures"
    for suite in "${suites[@]}"; do
        jq -e '.cases | type == "object" and length > 0' "$scratch/$fixtures/$suite.json" >/dev/null
        cp "$scratch/$fixtures/$suite.json" "$fixtures/"
    done
    ;;
replay|hosted)
    [[ ! -e .venv ]] || { echo 'Run replay before environment setup in a clean checkout.' >&2; exit 1; }
    if [[ $trace_replay == true ]]; then
        interruption='strace: ptrace(PTRACE_LISTEN,pid:123,sig:0): Input/output error'
        echo "$interruption" > "$scratch/interrupted"
        tracer_interrupted "$scratch/interrupted" || exit 1
        printf 'test example ... FAILED\n%s\n' "$interruption" > "$scratch/interrupted"
        if tracer_interrupted "$scratch/interrupted"; then exit 1; fi
        # Prove the tracer sees an absolute path even if the parent ignores the result.
        mkdir -p "$scratch/.venv/bin"
        for executable in python3.12 .venv/bin/careerbrew; do
            ln -s /bin/true "$scratch/$executable"
            control=0
            without_live_cli control bash -c '"$1" || :; exit 0' _ "$scratch/$executable" 2>"$scratch/control.err" || control=$?
            if [[ $control != 64 || $(<"$scratch/control.err") != 'control: live Python or console during replay.'* ]]; then
                echo "Replay control failed for $executable" >&2
                exit 1
            fi
            echo "Replay control detected $executable although its parent returned success"
        done
    fi
    if [[ $mode == hosted ]]; then
        hosted_controls
        if [[ $record_drivers == true ]]; then
            source scripts/record-driver-fixtures.sh
            record_driver_fixtures "$pin" "$scratch"
            replay_driver_fixtures "$scratch"
        fi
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
    # The sheet server makes its certificate with openssl.
    for tool in cat dirname git openssl; do ln -s "$(command -v "$tool")" "$scratch/bin/$tool"; done
    # A hanging test must not wait for the job limit. A plain Mac has neither tool: no limit holds there.
    seconds=${REPLAY_SUITE_SECONDS:-900}
    limit=()
    for tool in timeout gtimeout; do
        ! command -v "$tool" >/dev/null || { limit=("$tool" -k 30 "$seconds"); break; }
    done
    # One build for all suites, so cargo links them side by side.
    targets=()
    for suite in "${suites[@]}"; do suite_target "$suite"; done > "$scratch/targets"
    while read -r target; do targets+=(--test "$target"); done < <(sort -u "$scratch/targets")
    cargo test --locked --no-run -p careerbrew-cli "${targets[@]}" --message-format=json-render-diagnostics > "$scratch/built"
    # One suite: fail it unless it passes and uses every recorded answer.
    run_suite() {
        local suite=$1 binary used="$scratch/run/$1.used" output="$scratch/run/$1.out" status=0
        local runner=() target filter=()
        target=$(suite_target "$suite") || return 1
        [[ $suite == "$target" ]] || filter=("$suite::")
        if [[ -n ${REHEARSAL_TEST_RUNNER:-} ]]; then runner=("$REHEARSAL_TEST_RUNNER"); fi
        binary="$(jq -er --arg name "$target" 'select(.reason == "compiler-artifact" and .target.name == $name and .profile.test) | .executable' "$scratch/built")" || return 1
        : > "$used"
        without_live_cli "$suite" ${limit[@]+"${limit[@]}"} env -i \
            CB_REPLAY_USED="$used" PATH="$scratch/bin" CAREERBREW_TEST_TOOL_PATH="$scratch/bin" \
            ${runner[@]+"${runner[@]}"} "$binary" ${filter[@]+"${filter[@]}"} | tee "$output" || status=$?
        if (( status != 0 )); then
            (( status != 124 && status != 137 )) || echo "$suite: stopped at the time limit of $seconds s" >&2
            return 1
        fi
        complete_suite "$output" "$used" "$fixtures/$suite.json" step ||
            { echo "$suite has no tests, no cases or unused records, record again" >&2; return 1; }
    }
    # The suites run side by side, one for each processor. Each prints when it ends.
    side_by_side=${REPLAY_JOBS:-$(getconf _NPROCESSORS_ONLN)}
    [[ $side_by_side =~ ^[1-9][0-9]*$ ]] || { echo 'REPLAY_JOBS must be a whole number of 1 or more' >&2; exit 2; }
    mkdir "$scratch/run"
    # Start suites over 90 s in run 52442002627 first, longest first.
    # Only move selected names. Keep the remaining suites in caller order.
    slow=(cli_orders focus_saved_shapes checkup_odd_host_live step_sealed_day step_week_view step_rust20)
    queue=()
    for suite in "${slow[@]}"; do
        if [[ " ${suites[*]} " == *" $suite "* ]]; then queue+=("$suite"); fi
    done
    for suite in "${suites[@]}"; do
        if [[ " ${slow[*]} " != *" $suite "* ]]; then queue+=("$suite"); fi
    done
    for suite in "${queue[@]}"; do
        while (( $(jobs -rp | wc -l) >= side_by_side )); do sleep 0.2; done
        {
            log="$scratch/run/$suite.log"
            if run_suite "$suite" > "$log" 2>&1; then
                : > "$scratch/run/$suite.ok"
            elif [[ $trace_replay == true ]] && tracer_interrupted "$log"; then
                echo "$suite: retrying once after interrupted strace" >> "$log"
                # run_suite clears the used keys and replaces the trace and test output.
                run_suite "$suite" >> "$log" 2>&1 && : > "$scratch/run/$suite.ok"
            fi
            cat "$log"
        } &
    done
    wait
    # Every suite runs, whatever the others do.
    for suite in "${suites[@]}"; do
        [[ -e "$scratch/run/$suite.ok" ]] || failed+=("$suite")
    done
    (( ${#failed[@]} == 0 )) || { echo "failed suites: ${failed[*]}" >&2; exit 1; }
    if [[ $mode == hosted ]]; then
        if [[ -f "$scratch/driver-mismatch" ]]; then
            echo 'The standalone recordings differ from committed fixtures' >&2
            exit 1
        fi
        stage_answers
    fi
    ;;
esac
