#!/usr/bin/env bash
# The file suites of careerbrew-cli (docs/ci.md, "Run only some suites").
#   routes           print suite, Cargo target and hosted part, one row per suite
#   share 1|2        print the Cargo targets for a full Linux share
#   check SUITE...   fail with near names when a name is no suite
#   replay SUITE...  print the named suites that replay recorded answers
#   recorded [DIR]   print every suite with recorded answers: the replay job runs them
#   replay-only [DIR]  the recorded suites with no live comparison: the CLI shares skip these
#   run SUITE[::CASE]...  test the named suites; CASE is part of a test name in that suite
#   pr-line          print the suites the `Suites:` line of PR_BODY names, or nothing
#   changed [BASE]   print the suites this branch changes since BASE (origin/main), `quick` or `none`
#   quick [BASE]     print every suite but the slow ones whose owner files did not change since BASE;
#                    standard error names the skipped ones (config/slow-suites.tsv)
# Run from the repository root; `changed` also works from a subfolder.
set -euo pipefail
export LC_ALL=C
tests=crates/cbcli/tests
steps=crates/cbcli/src/steps

usage() { echo "usage: $0 check SUITE... | run SUITE[::CASE]... | replay SUITE... | recorded [DIR] | replay-only [DIR] | pr-line | changed [BASE] | quick [BASE]" >&2; exit 2; }

all_suites() {
    local file
    for file in "$tests"/*.rs; do
        file=${file##*/}
        echo "${file%.rs}"
    done
}

# Read only registered targets. A group left out of Cargo.toml cannot count
# towards coverage. Reject a stale path, a duplicate or an unassigned suite.
routes() {
    local rows
    # Standalone replay fixtures have no Cargo manifest.
    if [[ ! -f crates/cbcli/Cargo.toml ]]; then
        all_suites | awk '{ print $1, $1, "standalone" }'
        return
    fi
    rows=$(awk -F'"' '
        /^# native-cli-(1|2|replay)$/ { part = substr($0, 3) }
        /^\[\[test\]\]$/ { target = 1; next }
        target && /^name = / { name = $2 }
        target && /^path = / {
            target = 0
            if (!part || !name) exit 1
            if ($2 == "tests/" name ".rs") print name, name, part
            else {
                if ($2 != "tests/groups/" name ".rs") exit 1
                file = "crates/cbcli/" $2
                while ((getline line < file) > 0) {
                    if (!line || line == "#![allow(clippy::duplicate_mod)]") continue
                    if (line !~ /^#\[path = "/) exit 1
                    split(line, path, /"/)
                    if ((getline line < file) <= 0) exit 1
                    sub(/^pub /, "", line)
                    if (line !~ /^mod [[:alnum:]_]+;$/) exit 1
                    suite = substr(line, 5, length(line)-5)
                    if (path[2] != "../" suite ".rs") exit 1
                    # libtest matches a substring. No other module in this
                    # program may end with the same suite name.
                    for (other in group) {
                        if (group[other] == name && (other ~ suite "$" || suite ~ other "$")) {
                            print "Ambiguous suite filter: " other ", " suite > "/dev/stderr"
                            exit 1
                        }
                    }
                    group[suite] = name
                    print suite, name, part
                }
                close(file)
            }
            name = ""
        }
    ' crates/cbcli/Cargo.toml) || { echo 'Invalid CLI suite target or module path' >&2; return 1; }
    diff -u <(all_suites | sort) <(awk '{print $1}' <<< "$rows" | sort) >&2 ||
        { echo 'Register every CLI suite exactly once in a test target' >&2; return 1; }
    echo "$rows"
}

share() {
    local rows only
    rows=$(routes) || return 1
    only=$(replay_only) || return 1
    diff -u <(sort <<< "$only") <(awk '$3 == "native-cli-replay" {print $1}' <<< "$rows" | sort) >&2 ||
        { echo 'Move the changed suite to its current replay or live group' >&2; return 1; }
    awk -v part="native-cli-$1" '$3 == part && !seen[$2]++ { print $2 }' <<< "$rows"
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

# One `cargo test` per suite: libtest gives a grouped suite its own process, as
# docs/ci.md asks. A name that selects no test fails.
run_suites() {
    local rows item suite target filter out
    rows=$(routes) || return 1
    for item in "$@"; do
        suite=${item%%::*}
        read_names "$suite"
        filter=${item#"$suite"}
        filter=${filter#::}
        target=$(awk -v s="$suite" '$1 == s { print $2 }' <<< "$rows")
        [[ $target == "$suite" ]] || filter="$suite::$filter"
        out=$(cargo test --locked -p careerbrew-cli --test "$target" -- ${filter:+"$filter"} 2>&1) ||
            { echo "$out"; echo "Suite '$item' failed" >&2; return 1; }
        echo "$out"
        grep -Eq '^test result: ok\. [1-9]' <<< "$out" ||
            { echo "No test matches '$item'" >&2; return 1; }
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
        .gitignore) ;;
        # A CLI test reads these only when it names them.
        *.md | docs/* | xtask/* | .github/*)
            ! grep -rqF -- "$path" "$tests" || echo all
            ;;
        *) echo all ;;
    esac
}

# Every path the branch changes since $1, the working tree included. Run from the top folder.
changed_paths() {
    git -c core.quotePath=false diff --name-only --no-renames "$1...HEAD" &&
        git -c core.quotePath=false diff --name-only --no-renames HEAD &&
        git -c core.quotePath=false ls-files --others --exclude-standard
}

changed() {
    local base=${1:-origin/main} paths path found top
    # git lists paths from the top folder, also when this starts in a subfolder.
    top="$(git rev-parse --show-toplevel)" || exit 2
    cd "$top"
    paths="$(changed_paths "$base")" || exit 2
    found="$(while IFS= read -r path; do
        [[ -z $path ]] || suites_of "$path"
    done <<< "$paths" | sort -u)"
    if [[ -z $found ]]; then
        echo none
    elif grep -qx all <<< "$found"; then
        echo quick
    else
        paste -sd ' ' - <<< "$found"
    fi
}

# The rows of the slow list as `suite patterns`. A damaged list fails: no row of it is trusted.
slow_rows() {
    local rows suite rest
    rows=$(awk -F'\t' '
        /^#/ || !NF { next }
        NF != 3 || $1 !~ /^[[:alnum:]_]+$/ || $2 !~ /^[0-9]+$/ || $3 !~ /[^ ]/ || seen[$1]++ { bad = 1 }
        { print $1, $3; n++ }
        END { exit bad || !n || n > 15 }
    ' config/slow-suites.tsv) || return 1
    while read -r suite rest; do
        [[ -f $tests/$suite.rs ]] || return 1
    done <<< "$rows"
    echo "$rows"
}

# Whether the changed paths hold a file of this suite or of its owner patterns.
touches() {
    local suite=$1 paths=$2 path pattern patterns
    read -r -a patterns <<< "$3"
    while IFS= read -r path; do
        case "$path" in
            "$tests/$suite.rs" | "$tests/$suite/"* | "$tests/common/oracle/$suite.json") return 0 ;;
        esac
        for pattern in "${patterns[@]}"; do
            # shellcheck disable=SC2053 # The right side is a pattern on purpose.
            [[ $path != $pattern ]] || return 0
        done
    done <<< "$paths"
    return 1
}

# When in doubt, every suite runs: an unknown base or a damaged list skips nothing.
quick() {
    local base=${1:-origin/main} paths rows suite patterns every skipped=' ' top
    top="$(git rev-parse --show-toplevel)" || exit 2
    cd "$top"
    every=$(all_suites)
    if ! rows=$(slow_rows 2>/dev/null); then
        echo 'config/slow-suites.tsv is missing or damaged: running every suite' >&2
    elif ! paths=$(changed_paths "$base" 2>/dev/null); then
        echo 'The base of the change is unknown: running every suite' >&2
    else
        while read -r suite patterns; do
            touches "$suite" "$paths" "$patterns" || skipped+="$suite "
        done <<< "$rows"
    fi
    [[ $skipped == ' ' ]] || echo "Skipped slow suites:${skipped% }" >&2
    awk -v skipped="$skipped" '!index(skipped, " " $0 " ")' <<< "$every" | paste -sd ' ' -
}

mode=${1:-}
[[ $# == 0 ]] || shift
case "$mode" in
    routes) routes ;;
    share) [[ ${1:-} =~ ^[12]$ ]] || usage; share "$1" ;;
    check) read_names "$@" ;;
    run) (( $# > 0 )) || usage; run_suites "$@" ;;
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
    quick)
        (( $# <= 1 )) || usage
        quick "$@"
        ;;
    *) usage ;;
esac
