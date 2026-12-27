# rust-tooling: identifies test binaries built by the hosted CI gate.
# Appended to the Bash stand-in with fixed report and test binary directories.
export LC_ALL=C

binary_suite() {
  local exe=${1% (deleted)} name dir relative hash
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
test_name=-
if story_name "${E2E_STORY:-}.sh"; then
  suite="$E2E_STORY.sh"
else
  child=$$
  pid=$PPID
  for ((depth=0; depth<6 && pid>1; depth++)); do
    exe=$(/usr/bin/readlink "/proc/$pid/exe" 2>/dev/null) || exe=
    exe=${exe% (deleted)}
    program=${exe##*/}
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
printf '%s\t%s\t%s\n' "$step" "$suite" "$test_name" >> "$report/calls"
exit 127
