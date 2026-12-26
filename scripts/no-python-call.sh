# Appended to the Bash stand-in with a fixed report path. Even env -i callers
# have /proc, including the nextest test binary and its --exact argument.
export LC_ALL=C
owner=${E2E_STORY:-}
[[ $owner =~ ^us-[a-z0-9-]+$ ]] || owner=
chain=
child=$$
pid=$PPID
for ((depth=0; depth<18 && pid>1; depth++)); do
  args=()
  mapfile -d '' -t args < "/proc/$pid/cmdline" || break
  program=${args[0]##*/}
  case $program in
    bash|sh|dash)
      if [[ ${args[1]} == *.sh ]]; then program=${args[1]##*/}; fi
      ;;
  esac
  [[ $program =~ ^[a-zA-Z0-9_.+-]+$ ]] || program=other
  chain+=${chain:+/}$program
  if [[ $program == us-*.sh ]]; then owner=${program%.sh}; break; fi
  # Nextest can pass just the hashed binary name as argv[0].
  if [[ ${args[0]} == */deps/* || $program =~ -[0-9a-f]{16}$ ]]; then
    if [[ " ${args[*]} " == *" --exact "* ]]; then
      for test in "${args[@]:1}"; do
        [[ $test =~ ^[a-zA-Z0-9_][a-zA-Z0-9_:.-]*$ ]] && owner="${program%-*}::$test"
      done
    fi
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
# Keep the command shape only. Never print inline code, payloads or flag values.
shape=
hide=false
for arg in "$@"; do
  word='_'
  if ! $hide; then
    case $arg in
      -c) word=-c; hide=true ;;
      *.py) word=${arg##*/} ;;
      *) word=${arg%%=*} ;;
    esac
    [[ $word =~ ^(-{1,2})?[a-z][a-z0-9_.-]{0,39}$ ]] || word='_'
  else
    hide=false
  fi
  shape+=" $word"
  (( ${#shape} < 180 )) || break
done
printf '%s\t%s\t%s\t%s%s\n' "$(<"$report/step")" "${owner:-unknown}" "${chain:-unknown}" "${0##*/}" "$shape" >> "$report/calls"
exit 127
