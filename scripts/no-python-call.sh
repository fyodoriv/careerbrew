# rust-tooling: matches process names and test binary paths in the caller list.
# Appended to the Bash stand-in with a fixed report path. Even env -i callers
# have /proc, including the nextest test binary and its --exact argument.
export LC_ALL=C
story() {
  [[ $1 =~ ^us-[a-z0-9-]+$ ]] && /usr/bin/grep -Fxq "tests/e2e/$1.sh" "$report/stories"
}
owner=
if story "${E2E_STORY:-}"; then owner=$E2E_STORY; fi
chain=
child=$$
pid=$PPID
for ((depth=0; depth<18 && pid>1; depth++)); do
  args=()
  mapfile -d '' -t args < "/proc/$pid/cmdline" || break
  # argv[0] and script arguments are caller-controlled. Check the kernel's
  # executable path and keep only known tools and Cargo test binaries.
  exe=$(/usr/bin/readlink "/proc/$pid/exe") || break
  program=${exe##*/}
  binary=false
  case $program in
    bash|sh|dash)
      script=${args[1]##*/}
      if [[ $script == *.sh ]] && story "${script%.sh}"; then
        program=$script
      else
        case $script in
          check.sh|checkup.sh|doctor.sh|install.sh|setup.sh|e2e.sh|no-python.sh) program=$script ;;
        esac
      fi
      ;;
    cargo|cargo-nextest|careerbrew-native|careerbrew-xtask|node|python|python3|uv|uvx) ;;
    *)
      if [[ $exe == "$report/probe-0123456789abcdef" ||
            ( ${exe%/*} == "$workspace/target/debug/deps" && $program =~ ^[a-zA-Z0-9_]+-[0-9a-f]{16}$ ) ]]; then
        binary=true
      else
        program=other
      fi
      ;;
  esac
  chain+=${chain:+/}$program
  if [[ $program == us-*.sh ]]; then owner=${program%.sh}; break; fi
  if $binary; then
    for ((i=1; i<${#args[@]}; i++)); do
      [[ ${args[i]} == --exact ]] || continue
      test=${args[i+1]}
      [[ -z $test || $test == -* ]] && test=${args[i-1]}
      [[ $test =~ ^[a-zA-Z0-9_][a-zA-Z0-9_:]*$ ]] && owner="${program%-*}::$test"
      break
    done
    [[ -n $owner ]] && break
    # libtest runs a thread per test. Linux truncates thread names to 15 bytes.
    for children in /proc/"$pid"/task/*/children; do
      [[ -r $children && " $(<"$children") " == *" $child "* ]] || continue
      read -r thread < "${children%/*}/comm"
      [[ $thread =~ ^[a-zA-Z0-9_:.-]+$ ]] && owner="${program%-*}::$thread..."
    done
    break
  fi
  child=$pid
  pid=$(while read -r key value; do
    if [[ $key == PPid: ]]; then echo "$value"; break; fi
  done < "/proc/$pid/status")
done
# Only a known command prefix and known options can appear in the report.
tool=${0##*/}
case $tool in
  python|python3|python3.1[0-5]|uv|uvx|careerbrew) ;;
  *) tool=other ;;
esac
shape=
value=false
end=false
for arg in "$@"; do
  word='_'
  if $value; then
    value=false
  elif ! $end; then
    case "$tool:$shape:$arg" in
      uv::run|uv::sync|careerbrew::day|careerbrew::work|careerbrew::serve|careerbrew::actions) word=$arg ;;
      *:*:--) end=true ;;
      *)
        case ${arg%%=*} in
          -c|-m|-n|-p|--token|--port|--file|--project|--directory)
            word=${arg%%=*}
            if [[ $arg == *=* ]]; then word+='=_'; else value=true; fi
            ;;
          --version|--offline|--no-sync|--quiet|--json|--check|-q|-I|-B)
            [[ $arg != *=* ]] && word=$arg ;;
        esac
        ;;
    esac
  fi
  shape+=" $word"
  (( ${#shape} < 180 )) || break
done
printf '%s\t%s\t%s\t%s%s\n' "$(<"$report/step")" "${owner:-unknown}" "${chain:-unknown}" "$tool" "$shape" >> "$report/calls"
exit 127
