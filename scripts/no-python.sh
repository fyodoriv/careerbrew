#!/usr/bin/env bash
# rust-tooling: measure hosted gate dependencies after the runner build.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${REHEARSAL_RUNNER:-} == github-hosted &&
   ${RUNNER_OS:-} == Linux && ${GITHUB_EVENT_NAME:-} == workflow_dispatch ]] || exit 2
report="$RUNNER_TEMP/no-python"
finish() {
  [[ -d $report ]] || return 0
  if [[ -d $report/venv ]]; then
    mv .venv "$report/stubs"
    mv "$report/venv" .venv
  fi
  while read -r target; do sudo -n umount "$target"; done < "$report/mounts"
  echo "no-python: blocked calls (count, step, case, caller chain, arguments)"
  sort "$report/calls" | uniq -c | sed 's/^/blocked /'
  echo "no-python: total $(wc -l < "$report/calls")"
  rm -rf "$report"
}

start() {
  mkdir "$report"
  : > "$report/mounts"
  : > "$report/calls"
  echo replay > "$report/step"
  trap finish EXIT
  stub="$report/stand-in"
  {
    printf '#!/bin/bash\nreport=%q\nworkspace=%q\n' "$report" "$PWD"
    cat scripts/no-python-call.sh
  } > "$stub"
  chmod +x "$stub"
  git ls-files 'tests/e2e/us-*.sh' > "$report/stories"

  # Cover absolute paths and cleared environments. Mount over the canonical
  # file once, so aliases also fail. Unmount before setup or cache cleanup.
  IFS=: read -ra dirs <<< "$PATH"
  dirs+=(/usr/bin /usr/local/bin /opt/hostedtoolcache/Python/*/*/bin
    "${UV_PYTHON_INSTALL_DIR:-$HOME/.local/share/uv/python}"/*/bin "$HOME/.local/bin")
  declare -A seen=()
  for dir in "${dirs[@]}"; do
    for file in "$dir"/{python,python[0-9]*,uv,uvx}; do
      [[ -x $file && -f $file && $file != *-config ]] || continue
      target=$(realpath "$file")
      [[ ! ${seen[$target]+set} ]] || continue
      seen[$target]=1
      sudo -n mount --bind "$stub" "$target"
      echo "$target" >> "$report/mounts"
    done
  done
  if [[ -d .venv ]]; then
    mv .venv "$report/venv"
    mkdir -p .venv/bin
    for file in "$report"/venv/bin/* python python3 uv uvx careerbrew; do
      cp "$stub" ".venv/bin/${file##*/}"
    done
  fi
  # A successful parent must not hide a blocked child. Exclude these controls.
  cp /bin/bash "$report/probe-0123456789abcdef"
  printf '%s\n' '/usr/bin/env -i /usr/bin/python3 --version || :' > "$report/control"
  "$report/probe-0123456789abcdef" "$report/control" --exact logs_case
  grep -q $'\tprobe::logs_case\t' "$report/calls"
  echo "no-python: attributed a blocked child of a passing test"
  : > "$report/calls"
  # A caller can choose argv[0], a script name and values that look like commands.
  printf '%s\n' '"$1" --token privatevalue --token=joinedvalue positional file.py --unknownflag || :' > "$report/privatecaller.sh"
  cp "$stub" "$report/privateprogram"
  (exec -a privatecaller /bin/bash "$report/privatecaller.sh" "$report/privateprogram")
  grep -q $'\tother --token _ --token=_ _ _ _$' "$report/calls"
  if grep -Eq 'private|joinedvalue|positional|file\.py|unknownflag' "$report/calls"; then exit 1; fi
  echo "no-python: masked positional values, both flag forms and unknown programs"
  : > "$report/calls"
  for file in python python3 uv uvx .venv/bin/python; do
    command -v "$file" >/dev/null || continue
    status=0
    "$file" --version || status=$?
    [[ $status == 127 && -s $report/calls ]] || exit 1
    : > "$report/calls"
    echo "no-python: blocked control $file"
  done
}

measure_steps() {
  local step status first=0
  for step in ${CHECK_STEPS:?}; do
    echo "$step" > "$report/step"
    status=0
    CHECK_STEPS="$step" "$@" || status=$?
    echo "no-python: $step exit $status"
    if (( first == 0 )); then first=$status; fi
  done
  return "$first"
}

synthetic_step() { return "$CHECK_STEPS"; }

check_status() {
  local result=0
  CHECK_STEPS='0 17 23 0' measure_steps synthetic_step > "$report/status" || result=$?
  [[ $result == 17 && $(wc -l < "$report/status") == 4 && $(<"$report/step") == 0 ]]
}

case $1 in
  start) start; trap - EXIT ;;
  finish) finish ;;
  gate)
    start
    check_status
    echo "no-python: kept exit 17 across four steps"
    # Run the same named steps independently. A missing tool in one step
    # must not suppress the next measurement.
    export NO_CACHE=1 NEXTEST_STATUS_LEVEL=pass CARGO_TERM_COLOR=never
    measure_steps scripts/check.sh
    ;;
  *) exit 2 ;;
esac
