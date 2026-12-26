#!/usr/bin/env bash
# The test programs of careerbrew-cli that a short `native-cli` run names (docs/ci.md, "Run only some suites").
#   check SUITE...   fail with near names when a name is no suite
#   replay SUITE...  print the named suites that replay recorded answers
#   recorded [DIR]   print every suite with recorded answers: the replay job runs them
#   replay-only [DIR]  the recorded suites with no live comparison: the CLI shares skip these
#   pr-line          print the suites the `Suites:` line of PR_BODY names, or nothing
#   changed [BASE]   print the suites this branch changes since BASE (origin/main), `all` or `none`
# Run from the repository root; `changed` also works from a subfolder.
set -euo pipefail
export LC_ALL=C
tests=crates/cbcli/tests
steps=crates/cbcli/src/steps

usage() { echo "usage: $0 check SUITE... | replay SUITE... | recorded [DIR] | replay-only [DIR] | pr-line | changed [BASE]" >&2; exit 2; }

all_suites() {
    local file
    for file in "$tests"/*.rs; do
        file=${file##*/}
        echo "${file%.rs}"
    done
}

has_answers() { grep -Eq '^[[:space:]]*mod[[:space:]]+oracle[[:space:]]*;' "$1"; }

recorded() {
    local dir=${1:-$tests} file
    for file in "$dir"/*.rs; do
        has_answers "$file" || continue
        file=${file##*/}
        echo "${file%.rs}"
    done
}

# A live comparison runs only where the Python environment is, so not in the replay.
# Spaces and line breaks do not count: rustfmt may split the chain.
has_live_comparison() {
    grep -qF 'join(".venv/bin/python").is_file()' <<< "$(tr -d '[:space:]' < "$1")"
}

replay_only() {
    local dir=${1:-$tests} name
    for name in $(recorded "$dir"); do
        has_live_comparison "$dir/$name.rs" || echo "$name"
    done
}

# The five suites with the smallest edit distance, or holding the typed name.
near() {
    all_suites | awk -v want="$1" '
        {
            n = length(want); m = length($0)
            for (j = 0; j <= m; j++) d[j] = j
            for (i = 1; i <= n; i++) {
                diag = d[0]; d[0] = i
                for (j = 1; j <= m; j++) {
                    cost = diag + (substr(want, i, 1) != substr($0, j, 1))
                    diag = d[j]
                    if (d[j] + 1 < cost) cost = d[j] + 1
                    if (d[j - 1] + 1 < cost) cost = d[j - 1] + 1
                    d[j] = cost
                }
            }
            print (index($0, want) ? 0 : d[m]), $0
        }' | sort -k1,1n -k2 | awk 'NR <= 5 { printf " %s", $2 }'
}

# Set `names` from the arguments, each of which may hold several names.
names=()
read_names() {
    local text="$*" name bad=0
    [[ $text != *$'\n'* ]] || { echo 'Use one line of suite names' >&2; exit 2; }
    read -r -a names <<< "$text"
    (( ${#names[@]} > 0 )) || { echo 'Name at least one suite' >&2; exit 2; }
    for name in "${names[@]}"; do
        if [[ ! $name =~ ^[a-zA-Z0-9_]+$ || ! -f $tests/$name.rs ]]; then
            echo "No test program '$name' in $tests. Near names:$(near "$name")" >&2
            bad=1
        fi
    done
    (( bad == 0 )) || exit 2
}

# Whether another file of the CLI crate names this step module, so that its
# suites do not cover every user of it.
shared() {
    local path=$1 name=$2 code
    code="$(find crates/cbcli/src -name '*.rs' ! -path "$path" -exec sed 's|//.*||' {} + | tr '\n' ' ')"
    grep -Eq "(^|[^A-Za-z0-9_])$name::|(super|steps)::\{[^;]*[^A-Za-z0-9_]$name([^A-Za-z0-9_]|\$)|[\"/]$name\.rs\"" <<< "$code"
}

# The suites one changed file belongs to, or `all` when it can reach more.
suites_of() {
    local path=$1 name file found=false
    # These two suites read the whole source tree.
    case "$path" in
        crates/*/src/*.rs | xtask/src/*.rs)
            for name in repository_contracts step_one_reader; do
                [[ ! -f $tests/$name.rs ]] || echo "$name"
            done
            ;;
    esac
    case "$path" in
        "$tests"/*/*)
            name=${path#"$tests"/common/oracle/}
            if [[ $name != "$path" && $name != */* && $name == *.json ]]; then
                name=${name%.json}
                [[ ! -f $tests/$name.rs ]] || echo "$name"
            else
                echo all
            fi
            ;;
        "$tests"/*.rs)
            [[ ! -f $path ]] || { name=${path##*/}; echo "${name%.rs}"; }
            ;;
        "$steps"/*.rs)
            # A step module belongs to the suites named after it. Its own unit
            # tests are in the library, which no suite runs.
            name=${path##*/}
            name=${name%.rs}
            if [[ $name != mod && -f $path ]] && ! grep -q '#\[cfg(test)\]' "$path" &&
                ! shared "$path" "$name"; then
                for file in "$tests/step_$name.rs" "$tests/step_${name}"_*.rs; do
                    [[ -f $file ]] || continue
                    file=${file##*/}
                    echo "${file%.rs}"
                    found=true
                done
            fi
            [[ $found == true ]] || echo all
            ;;
        # No suite reads these. A new test file needs a .gitignore line.
        .gitignore | tests/unit/*) ;;
        # A CLI test reads these only when it names them.
        *.md | docs/* | xtask/* | .github/*)
            ! grep -rqF -- "$path" "$tests" || echo all
            ;;
        *) echo all ;;
    esac
}

changed() {
    local base=${1:-origin/main} paths path found top
    # git lists paths from the top folder, also when this starts in a subfolder.
    top="$(git rev-parse --show-toplevel)" || exit 2
    cd "$top"
    paths="$(git -c core.quotePath=false diff --name-only --no-renames "$base...HEAD" &&
        git -c core.quotePath=false diff --name-only --no-renames HEAD &&
        git -c core.quotePath=false ls-files --others --exclude-standard)" || exit 2
    found="$(while IFS= read -r path; do
        [[ -z $path ]] || suites_of "$path"
    done <<< "$paths" | sort -u)"
    if [[ -z $found ]]; then
        echo none
    elif grep -qx all <<< "$found"; then
        echo all
    else
        paste -sd ' ' - <<< "$found"
    fi
}

mode=${1:-}
[[ $# == 0 ]] || shift
case "$mode" in
    check) read_names "$@" ;;
    replay)
        read_names "$@"
        replayed=()
        for name in "${names[@]}"; do
            if has_answers "$tests/$name.rs"; then
                replayed+=("$name")
            fi
        done
        echo "${replayed[*]-}"
        ;;
    recorded)
        (( $# <= 1 )) || usage
        recorded "$@"
        ;;
    replay-only)
        (( $# <= 1 )) || usage
        replay_only "$@"
        ;;
    pr-line)
        # The text of a pull request is untrusted input: it comes in a variable and is never run.
        line="$(grep -a '^Suites:' <<< "${PR_BODY:-}" | tr -d '\r' || true)"
        [[ -n $line ]] || exit 0
        [[ $line != *$'\n'* ]] || { echo 'Keep one "Suites:" line in the pull request text' >&2; exit 2; }
        read -r -a requested <<< "${line#Suites:}"
        (( ${#requested[@]} <= 5 )) || { echo 'Name at most five suites in the "Suites:" line' >&2; exit 2; }
        read_names "${line#Suites:}"
        echo "${names[*]}"
        ;;
    changed)
        (( $# <= 1 )) || usage
        changed "$@"
        ;;
    *) usage ;;
esac
