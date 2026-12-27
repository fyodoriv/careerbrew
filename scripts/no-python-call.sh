# rust-tooling: identifies test binaries built by the hosted CI gate.
# Appended to the Bash stand-in and runner with fixed directories.

binary_suite() {
  local LC_ALL=C exe=${1% (deleted)} name dir relative hash
  name=${exe##*/}
  dir=${exe%/*}
  [[ $name =~ ^([a-zA-Z0-9_]+)-([a-f0-9]{16})$ ]] || return 1
  binary=${BASH_REMATCH[1]}
  hash=${BASH_REMATCH[2]}
  relative=${dir#"$target/debug/build/"}
  [[ $dir == "$target/debug/deps" || $relative =~ ^[a-zA-Z0-9_-]+/$hash/out$ ]]
}

if [[ $role == runner ]]; then
  exe=$(/usr/bin/realpath -e -- "$1") || exe=
  if binary_suite "$exe"; then
    # Keep the suite marker open across exec. Concurrent cases use the same
    # file, and an empty child environment does not affect the descriptor.
    exec 199>>"$report/suites/$binary"
  fi
  exec "$@"
fi

original_locale=${LC_ALL-}
export LC_ALL=C

story_name() {
  [[ $1 =~ ^us-[a-z0-9-]+\.sh$ ]] &&
    /usr/bin/grep -Fxq "tests/e2e/$1" "$report/stories"
}

test_thread() {
  local pid=$1 child=$2 program=$3 children thread
  for children in /proc/"$pid"/task/*/children; do
    [[ -r $children && " $(<"$children") " == *" $child "* ]] || continue
    read -r thread < "${children%/*}/comm" || continue
    [[ $thread =~ ^[a-zA-Z_][a-zA-Z0-9_:]{0,14}$ && $thread != "${program:0:15}" ]] || continue
    test_name=$thread
    return
  done
}

suite=unknown
parent=other
test_name=-
if story_name "${E2E_STORY:-}.sh"; then
  suite="$E2E_STORY.sh"
else
  child=$$
  pid=$PPID
  for ((depth=0; depth<16 && pid>1; depth++)); do
    exe=$(/usr/bin/readlink "/proc/$pid/exe" 2>/dev/null) || exe=
    exe=${exe% (deleted)}
    program=${exe##*/}
    case $program in
      rustc|cargo|cargo-clippy|clippy-driver|build-script-build|git|bash|sh|dash|node|careerbrew-native|nextest|rustdoc)
        if [[ $parent == other ]]; then parent=$program; fi ;;
    esac
    if binary_suite "$exe"; then
      marker=$(/usr/bin/readlink "/proc/$pid/fd/199" 2>/dev/null) || marker=
      if [[ $marker == "$report/suites/$binary" || ${exe%/*} == "$target/debug/deps" ]]; then
        suite=$binary
        test_thread "$pid" "$child" "$program"
        break
      fi
    fi
    case $program in
      bash|sh|dash)
        args=()
        if mapfile -d '' -t args < "/proc/$pid/cmdline" 2>/dev/null; then
          script=${args[1]##*/}
          if story_name "$script"; then suite=$script; break; fi
        fi
        ;;
    esac
    child=$pid
    pid=$(while read -r key value; do
      if [[ $key == PPid: ]]; then echo "$value"; break; fi
    done 2>/dev/null < "/proc/$pid/status")
  done
fi
step=$(<"$report/step")
[[ $step =~ ^[a-z0-9-]+$ ]] || step=unknown
# Match both the verified caller and the isolated practice command. A new
# Python invocation inside an exercise suite must still fail the gate.
learner() {
  case "$step:$suite" in
    rust-test:mutate_exercises|rust-test:references|rust-test:rows_exercise_diagnostics|\
    rust-test:exercise_growth_rows|rust-test:exercise_practice|rust-test:rows_2075_teach_drills|\
    rust-test:rows_2088_web_component|rust-test:rows_teacher|rust-test:step_rust22_runtime|rust-test:teach_flow|\
    e2e:us-45-teacher.sh|e2e:us-46-exercises.sh|e2e:us-49-mistakes.sh|e2e:us-72-every-control.sh) ;;
    *) return 1 ;;
  esac
  [[ ${0##*/} == python* && $1 == -I ]] || return 1
  if [[ $# == 3 && $2 == -c ]]; then
    printf '%s' "$3" | /usr/bin/cmp -s - "$report/harness"
  else
    [[ $# == 12 && $* == '-I -m ruff check --no-cache --select E,F,B,SIM,C4 --ignore E501 --output-format json -' ]]
  fi
}
if learner "$@" && [[ -x $report/venv/bin/learner-python ]]; then
  printf '%s\t%s\t%s\n' "$step" "$suite" "$test_name" >> "$report/allowed" || exit 1
  if [[ $original_locale ]]; then export LC_ALL=$original_locale; else unset LC_ALL; fi
  exec "$report/venv/bin/learner-python" "$@"
fi
if [[ $suite == unknown ]]; then
  case ${0##*/} in
    python*) tool=python ;;
    uv|uvx) tool=uv ;;
    *) tool=venv ;;
  esac
  test_name="$parent-$tool"
fi
printf '%s\t%s\t%s\n' "$step" "$suite" "$test_name" >> "$report/calls"
exit 127
