#!/usr/bin/env bash
# rust-tooling: enforce the hosted Python boundary after setup.
set -euo pipefail
# Non-Linux jobs and draft-only replay keep their normal command.
if [[ $1 == replay && ${REHEARSE:-} == false ]]; then
  shift
  exec "$@"
fi
[[ ${GITHUB_ACTIONS:-} == true && ${REHEARSAL_RUNNER:-} == github-hosted &&
   ${RUNNER_OS:-} == Linux ]] || exit 2
report="$RUNNER_TEMP/no-python"
finish() {
  local status=$1 failed=0 target
  if [[ -d $report/venv ]]; then
    rm -f "$report/venv/bin/learner-python" || failed=1
    if [[ -e .venv ]] && ! mv -T .venv "$report/stubs"; then
      failed=1
    elif ! mv -T "$report/venv" .venv; then
      failed=1
    fi
    if [[ -d $report/venv ]]; then
      echo "no-python: restore failed. Saved environment at $report/venv" >&2
      failed=1
    fi
  fi
  while read -r target; do
    sudo -n umount "$target" || failed=1
  done < "$report/mounts" || failed=1
  echo "no-python: blocked calls (count, step, suite or story, test thread)"
  sort "$report/calls" | uniq -c | sed 's/^/blocked /' || failed=1
  wc -l < "$report/calls" | sed 's/^/no-python: total /' || failed=1
  sort "$report/allowed" | uniq -c | sed 's/^/learner /' || failed=1
  if [[ ! -e $report/venv && $failed == 0 ]]; then
    if [[ -s $report/calls ]]; then failed=1; fi
    rm -rf "$report" || failed=1
  fi
  if (( status != 0 )); then exit "$status"; fi
  exit "$failed"
}

start() {
  local cargo_target target stub probe hash role host
  cargo_target=$(cargo metadata --locked --offline --no-deps --format-version 1 | jq -er .target_directory)
  mkdir -p "$cargo_target"
  cargo_target=$(realpath "$cargo_target")
  mkdir "$report"
  mkdir "$report/suites"
  : > "$report/mounts"
  : > "$report/calls"
  : > "$report/allowed"
  cp crates/exercises/src/harness.txt "$report/harness"
  echo replay > "$report/step"
  trap 'finish "$?"' EXIT
  stub="$report/stand-in"
  for role in stand-in runner; do
    {
      printf '#!/bin/bash\nreport=%q\ntarget=%q\nrole=%q\ncheckout=%q\n' "$report" "$cargo_target" "$role" "$(pwd -P)"
      cat scripts/no-python-call.sh
    } > "$report/$role"
    chmod +x "$report/$role"
  done
  host=$(rustc -vV | awk '/^host:/ {print $2}')
  [[ $host =~ ^[a-z0-9_]+(-[a-z0-9_]+)+$ ]]
  runner_var=CARGO_TARGET_${host^^}_RUNNER
  runner_var=${runner_var//-/_}
  git ls-files 'tests/e2e/us-*.sh' > "$report/stories"

  # Retain the exercise interpreter and its installed grader in the moved
  # environment. Only the exact practice commands in the shim may use it.
  if [[ -x .venv/bin/python ]]; then
    cp -L .venv/bin/python "$report/learner-python"
  fi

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
    if [[ -x $report/learner-python ]]; then mv "$report/learner-python" "$report/venv/bin/learner-python"; fi
    for file in "$report"/venv/bin/* python python3 uv uvx careerbrew; do
      cp "$stub" ".venv/bin/${file##*/}"
    done
  fi
  # Call the stand-in from the same control inside and outside the verified
  # binary directory. A passing parent must still contribute one call.
  printf -v hash '%016x' "$$"
  probe="$cargo_target/debug/build/rehearsal-probe/$hash/out/rehearsal_probe-$hash"
  mkdir -p "${probe%/*}"
  cp /bin/bash "$probe"
  printf '%s\n' '[[ ${LC_ALL:-} == C.UTF-8 ]] || exit 1' 'printf logs_case > "/proc/$$/comm"' \
    '/usr/bin/env -i /usr/bin/python3 --token privatevalue --token=joinedvalue positional file.py || :' > "$report/control"
  LC_ALL=C.UTF-8 "$report/runner" "$probe" "$report/control"
  if [[ ! -f "$report/suites/rehearsal_probe" ||
        $(<"$report/calls") != $'replay\trehearsal_probe\tlogs_case' ]]; then
    echo "no-python: suite marker control failed" >&2
    return 1
  fi
  : > "$report/calls"
  LC_ALL=C.UTF-8 "$probe" "$report/control"
  rm -f "$probe"
  [[ $(<"$report/calls") == $'replay\tunknown\t'*-python ]]
  : > "$report/calls"
  (export LC_ALL=C.UTF-8; exec -a rehearsal_probe /bin/bash "$report/control")
  [[ $(<"$report/calls") == $'replay\tunknown\tbash-python' ]]
  echo "no-python: counted one blocked call with and without a named caller"
  echo "no-python: preserved the test locale"
  echo "no-python: attributed a blocked child of a passing test"
  echo "no-python: wrote only step and caller names"
  : > "$report/calls"
  # A foreign script claims both a reviewed basename and its environment.
  echo e2e > "$report/step"
  printf '%s\n' 'export E2E_STORY=us-46-exercises' \
    '/usr/bin/python3 -I -m ruff check --no-cache --select E,F,B,SIM,C4 --ignore E501 --output-format json - </dev/null' \
    'exit $?' > "$report/us-46-exercises.sh"
  status=0
  bash "$report/us-46-exercises.sh" || status=$?
  [[ $status == 127 && $(<"$report/calls") == $'e2e\tunknown\tbash-python' ]]
  : > "$report/calls"
  status=0
  E2E_STORY=us-46-exercises /usr/bin/python3 -I -c '' || status=$?
  [[ $status == 127 && $(<"$report/calls") == $'e2e\tunknown\t'*-python ]]
  : > "$report/calls"
  echo replay > "$report/step"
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
    if [[ $step == rust-test ]]; then
      env "$runner_var=$report/runner" CHECK_STEPS="$step" "$@" || status=$?
    else
      CHECK_STEPS="$step" "$@" || status=$?
    fi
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

# A blocked call must not hide the original exit code. Use only scratch
# files here, including when a conflicting path prevents the restore.
check_finish() {
  local report="$report/control-report" result original
  for original in 0 17; do
    mkdir "$report"
    : > "$report/mounts"
    : > "$report/allowed"
    echo unexpected > "$report/calls"
    result=0
    (finish "$original") > "$report.log" || result=$?
    [[ $result == "$((original == 0 ? 1 : original))" ]]
    grep -q 'blocked .*unexpected' "$report.log"
  done
  mkdir -p "$report/venv" "$report/.venv" "$report/stubs"
  : > "$report/mounts"
  : > "$report/allowed"
  : > "$report/calls"
  touch "$report/stubs/busy" "$report/venv/saved"
  result=0
  (cd "$report" && finish 0) > "$report.log" 2>&1 || result=$?
  [[ $result == 1 && -f $report/venv/saved ]]
  grep -Fq "$report/venv" "$report.log"
}

case $1 in
  gate|replay)
    # Keep host services outside the gate's mounts. Drop privileges before
    # starting this script again. All gate descendants inherit the mounts,
    # even when they clear the environment or detach from the test.
    outer=$(readlink /proc/self/ns/mnt)
    exec sudo -n -E /usr/bin/unshare --mount --propagation private \
      --setgid "$(id -g)" --setuid "$(id -u)" -- /usr/bin/env \
      HOME="$HOME" PATH="$PATH" USER="$USER" LOGNAME="$USER" \
      /bin/bash "$0" isolated "$outer" "$@"
    ;;
  isolated)
    [[ $EUID != 0 && $(readlink /proc/self/ns/mnt) != "$2" ]]
    shift 2
    start
    if [[ $1 == replay ]]; then
      shift
      export REHEARSAL_TEST_RUNNER="$report/runner"
      "$@"
      exit 0
    fi
    check_finish
    check_status
    echo "no-python: kept exit 17 across four steps"
    # Run the same named steps independently. A missing tool in one step
    # must not suppress the next measurement.
    export NO_CACHE=1 NEXTEST_STATUS_LEVEL=pass CARGO_TERM_COLOR=never
    measure_steps scripts/check.sh
    ;;
  *) exit 2 ;;
esac
