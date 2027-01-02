#!/usr/bin/env bash
# End-to-end tests: one runnable file per user story case in tests/e2e/.
# Each test drives the real program the way a user does, with synthetic data,
# and checks the screen or output, the files, and the log event.
# Every story file tests/e2e/us-*.sh runs (helpers without the us- prefix do not).
# E2E_STORIES="us-62-notifications ..." runs only those files (a short hosted
# run, docs/ci.md). `scripts/e2e.sh check "<names>"` only checks the names.
# E2E_NO_PYTHON=1 (CI only, #2246) runs the stories with a stand-in for python3 and
# uv, on PATH and in .venv. It also stands in for each interpreter of the folders
# that E2E_NO_PYTHON_DIRS names, so an absolute path is refused too. It is a
# report: it prints how many story files pass and exits 0. A story that tried to
# start Python, or that was handed over, never counts.
# E2E_COLD=1 also re-installs dependencies, like a stranger on a new machine.
#
# Story files run in parallel, E2E_JOBS at a time (default: the CPU count;
# E2E_JOBS=1 runs them one by one). Each file prints one line; its log prints
# only when it fails, and every file runs even after a failure.
# Stories that run Playwright take longest, so they start first. Each one calls
# browser_story (tests/e2e/lib.sh) for a port and an output folder of its own.
# A story with a line "# e2e: serial: <reason>" flaked beside the others, so it
# runs alone after them.
# Each file's result (ok or fail) goes to .metrics/e2e-results.json under the
# input hash (scripts/input-key.sh). Capability coverage runs its own fresh
# stories because external runtime inputs are not bound. Results are written only when
# the inputs did not change during the run, and never outside a git checkout.
set -euo pipefail
if [[ "${1:-}" == --help ]]; then
  echo "Usage: scripts/e2e.sh [--help | check \"<story names>\"]"
  exit 0
fi
script_dir="$(dirname "$0")"
# The story files of a list of names, one per line. A name that is not a story
# file stops the run. The list comes from a workflow input: it is only data.
story_files() {
  local LC_ALL=C name names=() seen=" "
  read -r -d '' -a names <<< "$1" || true
  [ ${#names[@]} -gt 0 ] || { echo "e2e: no story name given" >&2; return 2; }
  for name in "${names[@]}"; do
    if ! [[ "$name" =~ ^us-[0-9a-z-]+$ ]] || [ ! -f "$script_dir/../tests/e2e/$name.sh" ]; then
      printf "e2e: unknown story '%s': give names of the files in tests/e2e/ without .sh, such as us-62-notifications\n" "$name" >&2
      return 2
    fi
    [[ "$seen" == *" $name "* ]] || printf 'tests/e2e/%s.sh\n' "$name"
    seen+="$name "
  done
}
if [[ "${1:-}" == check ]]; then
  files="$(story_files "${2:-}")"
  printf '%s\n' "$files"
  exit 0
fi
if [[ -z "${HEAVY_RUN_HELD:-}" ]] && command -v heavy-run >/dev/null 2>&1; then
  # The stories start Playwright: a browser run (heavy_run_browser_slots, dotfiles #887). A browser
  # started inside the slot does not count by itself, so the outer run carries the flag.
  browser_flag=()
  heavy_usage="$(heavy-run 2>&1 || true)"
  [[ "$heavy_usage" == *--browser* ]] && browser_flag=(--browser)
  exec heavy-run ${browser_flag[@]+"${browser_flag[@]}"} "$script_dir/${0##*/}" "$@"
fi
cd "$script_dir/.."
key="$(scripts/input-key.sh 2>/dev/null)" || key=""

shopt -s nullglob
tests=(tests/e2e/us-*.sh)
[ ${#tests[@]} -gt 0 ] || { echo "e2e: no tests/e2e/us-*.sh yet" >&2; exit 1; }

export -n E2E_STORIES # as E2E_SHARD below: a nested run takes all its files
if [ -n "${E2E_STORIES:-}" ]; then
  script_dir=scripts
  files="$(story_files "$E2E_STORIES")"
  tests=()
  while IFS= read -r t; do tests+=("$t"); done <<< "$files"
  E2E_SHARD="" # the named files are the whole run
  echo "e2e: only ${#tests[@]} named file(s)"
fi

# E2E_SHARD=i/n runs one share of the story files (the hosted gate runs the
# shares in parallel jobs, docs/ci.md). A story's line "# e2e: weight: <s>"
# gives its usual seconds on a hosted runner (default 10). The heaviest story
# goes first, each to the share with the least weight so far, so the shares
# take about the same time and together run every file exactly once.
export -n E2E_SHARD # a story that runs e2e.sh in a scratch copy runs all its files
if [ -n "${E2E_SHARD:-}" ]; then
  if ! [[ "$E2E_SHARD" =~ ^([1-9][0-9]*)/([1-9][0-9]*)$ ]] || [ "${BASH_REMATCH[1]}" -gt "${BASH_REMATCH[2]}" ]; then
    echo "e2e: E2E_SHARD must be i/n with 1 <= i <= n (got: $E2E_SHARD)" >&2; exit 2
  fi
  shard="${BASH_REMATCH[1]}" shards="${BASH_REMATCH[2]}"
  weight() { local w; w="$(sed -nE 's/^# e2e: weight: ([0-9]+)([[:space:]].*)?$/\1/p' "$1" | head -1)"; echo "${w:-10}"; }
  mine=() load=()
  for ((s = 1; s <= shards; s++)); do load[s]=0; done
  while IFS=$'\t' read -r w t; do
    best=1
    for ((s = 2; s <= shards; s++)); do [ "${load[s]}" -lt "${load[best]}" ] && best=$s; done
    load[best]=$(( load[best] + w ))
    [ "$best" = "$shard" ] && mine+=("$t")
  done < <(for t in "${tests[@]}"; do printf '%s\t%s\n' "$(weight "$t")" "$t"; done | sort -t$'\t' -k1,1nr -k2,2)
  tests=(${mine[@]+"${mine[@]}"})
  echo "e2e: share $shard of $shards: ${#tests[@]} file(s)"
  [ ${#tests[@]} -gt 0 ] || { echo "e2e: 0 file(s) passed"; exit 0; }
fi

serial=() browser=() other=()
for t in "${tests[@]}"; do
  if grep -q 'npx playwright' "$t"; then
    grep -q '^browser_story' "$t" || { echo "e2e: $t runs Playwright without browser_story, so it would share a port and web/test-results with the others (fix: call browser_story after sourcing lib.sh)" >&2; exit 1; }
  fi
  if grep -q '^# e2e: serial' "$t"; then serial+=("$t")
  elif grep -q 'npx playwright' "$t"; then browser+=("$t")
  else other+=("$t")
  fi
done
jobs="${E2E_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)}"
E2E_LOGS="$(mktemp -d "${TMPDIR:-/tmp}/careerbrew-e2e-logs.XXXXXX")"
trap 'rm -rf "$E2E_LOGS"' EXIT
export E2E_LOGS
export E2E_PYTHON_STARTS="$E2E_LOGS/python-starts"
: > "$E2E_LOGS/.e2e-runner" # tests/e2e/lib.sh writes logs only into a folder with this mark

# The hand-overs of a story that tests/e2e/handovers.tsv does not hold, as lines of that file.
unlisted() { # unlisted <story> <its hand-overs>
  local line
  sort -u "$2" | while IFS= read -r line; do
    grep -qxF -- "$1"$'\t'"$line" tests/e2e/handovers.tsv 2>/dev/null || printf '%s\t%s\n' "$1" "$line"
  done
}
export -f unlisted

no_python="${E2E_NO_PYTHON:-}"
export -n E2E_NO_PYTHON # a story that runs e2e.sh gets the normal run
if [ "$no_python" = 1 ]; then
  [ "${CI:-}" = true ] || { echo "e2e: E2E_NO_PYTHON moves .venv away, so it runs on CI only" >&2; exit 2; }
  # The stand-in notes who tried to start Python, so a story that drops the exit status is still left out.
  mkdir "$E2E_LOGS/no-python"
  printf '%s\n' "${tests[@]}" > "$E2E_LOGS/stories"
  stand_in="$E2E_LOGS/no-python/python3"
  {
    # Privileged mode skips caller startup files and imported shell functions.
    printf '#!/bin/bash -p\nlogs=%q\n' "$(cd "$E2E_LOGS" && pwd -P)"
    cat <<'BLOCK'
# The grader clears the environment. Browser launchers can also close
# descriptors, so find the live run_file worker up the process tree.
pid=$PPID
for ((depth=0; depth<32 && pid>1; depth++)); do
  owner="$logs/owner-$pid"
  if [[ -f $owner ]]; then
    if [[ -d /proc/$$/fd ]]; then
      [[ /proc/$pid/fd/198 -ef $owner ]] || break
      [[ ! -L /proc/$$/fd/198 || /proc/$$/fd/198 -ef $owner ]] || break
    else
      # Without procfs the caller must still hold the worker's descriptor.
      [[ /dev/fd/198 -ef $owner ]] || break
    fi
    while IFS= read -r file; do
      story=${file##*/}
      story=${story%.sh}
      [[ $story =~ ^us-[a-z0-9-]+$ && $file == "tests/e2e/$story.sh" ]] || continue
      [[ "$logs/$story.python" -ef $owner ]] || continue
      [[ ! ${E2E_STORY+x} || $E2E_STORY == "$story" ]] || break
      printf '1\n' >> "$owner" && exit 127
      break
    done < "$logs/stories"
    break
  fi
  pid=$(/bin/ps -o ppid= -p "$pid" 2>/dev/null) || break
  pid=${pid//[[:space:]]/}
  [[ $pid =~ ^[0-9]+$ ]] || break
done
printf '1\n' >> "$logs/no-story.python"
exit 127
BLOCK
  } > "$stand_in"
  chmod +x "$stand_in"
  for name in python uv uvx; do cp "$stand_in" "$E2E_LOGS/no-python/$name"; done
  export PATH="$E2E_LOGS/no-python:$PATH"
  replaced=()
  restore_python() {
    local i owner
    for ((i = ${#replaced[@]} - 1; i >= 0; i--)); do
      owner=()
      [ -w "$(dirname "${replaced[i]}")" ] || owner=(sudo -n)
      ${owner[@]+"${owner[@]}"} mv -f "${replaced[i]}.e2e-off" "${replaced[i]}"
    done
    # Out of the checkout, so that no story reads it as files of the repository.
    if [ -d "$E2E_LOGS/venv" ]; then
      rm -rf .venv
      mv "$E2E_LOGS/venv" .venv
    fi
  }
  trap 'restore_python; rm -rf "$E2E_LOGS"' EXIT
  for dir in ${E2E_NO_PYTHON_DIRS:-}; do
    for program in "$dir"/python "$dir"/python[0-9]* "$dir"/uv "$dir"/uvx; do
      case "$program" in *-config | *.e2e-off) continue ;; esac
      [ -x "$program" ] && [ ! -d "$program" ] && [ ! -e "$program.e2e-off" ] && [ "$dir" != "$E2E_LOGS/no-python" ] || continue
      owner=()
      [ -w "$dir" ] || owner=(sudo -n)
      ${owner[@]+"${owner[@]}"} mv "$program" "$program.e2e-off"
      replaced+=("$program")
      ${owner[@]+"${owner[@]}"} cp "$stand_in" "$program"
    done
  done
  if [ -d .venv ]; then
    mv .venv "$E2E_LOGS/venv"
    mkdir -p .venv/bin
    for name in python python3 careerbrew; do cp "$stand_in" ".venv/bin/$name"; done
    for program in "$E2E_LOGS"/venv/bin/python[0-9]*; do # also python3.12
      [ ! -L "$program" ] && [ ! -e "$program" ] || cp "$stand_in" ".venv/bin/${program##*/}"
    done
  fi
fi

run_file() { # run_file <file>: run one story file; write <name>.log and <name>.result to $E2E_LOGS
  local log start r found
  log="$E2E_LOGS/$(basename "$1" .sh)"; start=$(date +%s)
  # Only the report has stand-ins. Bind this worker's open descriptor to
  # its story by inode. A supplied story name never selects a file.
  if [[ -d $E2E_LOGS/no-python ]]; then
    if ! exec 198>>"$log.python" || ! ln -f "$log.python" "$E2E_LOGS/owner-$$"; then
      printf '1\n' >> "$E2E_LOGS/no-story.python"
    fi
  fi
  if E2E_STORY="$(basename "$1" .sh)" bash "$1" > "$log.log" 2>&1; then
    r=ok
  else
    local child_status=$?
    r=FAIL
    printf '%s\n' "$child_status" > "$log.status"
  fi
  if [[ -d $E2E_LOGS/no-python ]]; then exec 198>&-; fi
  if [ "${CI:-}" = true ] && [ -s "$log.handovers" ] && found="$(unlisted "$(basename "$1" .sh)" "$log.handovers")" && [ -n "$found" ]; then
    r=FAIL
    printf 'FAIL: the native program handed over (exit 64) and tests/e2e/handovers.tsv does not hold:\n%s\n' "$found" >> "$log.log"
  fi
  echo "$r" > "$log.result"
  echo "e2e: $r $1 ($(( $(date +%s) - start )) s)"
  grep -m 12 -E "^slowest: " "$log.log" || true # what a passing log still shows (#3056)
}
export -f run_file

if [ $(( ${#browser[@]} + ${#other[@]} )) -gt 0 ]; then
  printf '%s\0' ${browser[@]+"${browser[@]}"} ${other[@]+"${other[@]}"} |
    xargs -0 -n 1 -P "$jobs" bash -c 'run_file "$1"' _ || true
fi
for t in ${serial[@]+"${serial[@]}"}; do run_file "$t"; done

if [ "$no_python" != 1 ] && [ -z "${E2E_SHARD:-}${E2E_STORIES:-}" ] && [ -n "$key" ] && [ "$(scripts/input-key.sh 2>/dev/null)" = "$key" ]; then
  mkdir -p .metrics
  saved="$(mktemp .metrics/e2e-results.XXXXXX)"
  sep=""
  { printf '{"key": "%s", "results": {' "$key"
    for t in "${tests[@]}"; do
      r=fail; [ "$(cat "$E2E_LOGS/$(basename "$t" .sh).result" 2>/dev/null)" = ok ] && r=ok
      printf '%s\n"%s": "%s"' "$sep" "$t" "$r"; sep=","
    done
    printf '\n}}\n'
  } > "$saved"
  mv "$saved" .metrics/e2e-results.json
fi

# How often the stories still start Python through `cb` (#2246), the most frequent stories first.
if [ -s "$E2E_PYTHON_STARTS" ]; then
  echo "e2e: $(wc -l < "$E2E_PYTHON_STARTS" | tr -d ' ') Python start(s) from cb"
  cut -f1 "$E2E_PYTHON_STARTS" | sort | uniq -c | sort -rn
  echo "e2e: commands that started Python"
  cut -f2 "$E2E_PYTHON_STARTS" | sort | uniq -c | sort -rn
  echo "e2e: hand-overs by story, command and reason"
  sort "$E2E_PYTHON_STARTS" | uniq -c
fi

if [ "$no_python" = 1 ]; then
  passed=0
  for t in "${tests[@]}"; do
    log="$E2E_LOGS/$(basename "$t" .sh)"
    # A listed hand-over counts too: a story can drop the status of the Python call that failed.
    if [ -s "$log.python" ] || [ -s "$log.handovers" ]; then
      echo "---- $t used Python: left out"
    elif [ "$(cat "$log.result" 2>/dev/null)" = ok ]; then
      passed=$((passed + 1))
    else
      echo "---- last lines of $t"
      tail -n 5 "$log.log" 2>/dev/null || echo "(it did not run)"
    fi
  done
  if [ -s "$E2E_LOGS/no-story.python" ]; then
    echo "e2e: Python was started with no story name, so no story file counts"
    passed=0
  fi
  line="e2e: $passed of ${#tests[@]} story file(s) pass without Python"
  echo "$line"
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "$line" >> "$GITHUB_STEP_SUMMARY"
  exit 0
fi

failed=()
for t in "${tests[@]}"; do
  log="$E2E_LOGS/$(basename "$t" .sh)"
  [ "$(cat "$log.result" 2>/dev/null)" = ok ] && continue
  failed+=("$t")
  echo "---- log of $t" >&2
  if [ -f "$log.status" ] && child_status=$(<"$log.status") && [[ "$child_status" =~ ^([1-9]|[1-9][0-9]|1[0-9][0-9]|2[0-4][0-9]|25[0-5])$ ]]; then
    printf 'story exit status: %s\n' "$child_status" >&2
  else
    echo "story exit status: unavailable" >&2
  fi
  cat "$log.log" >&2 2>/dev/null || echo "(it did not run)" >&2
done
if [ ${#failed[@]} -gt 0 ]; then
  echo "e2e: ${#failed[@]} of ${#tests[@]} file(s) failed: ${failed[*]}" >&2
  exit 1
fi
echo "e2e: ${#tests[@]} file(s) passed"
