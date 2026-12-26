#!/usr/bin/env bash
# Repo-wide checkup: the whole health picture in one command, open work first.
# The gate is the hosted checks (docs/ci.md): the checkup reads their result on main
# (scripts/hosted-gate.sh) and runs no full gate here. CHECKUP_LOCAL_GATE=1 runs
# scripts/check.sh on this machine instead (when the hosted checks are unavailable).
# Run it before a work session and in the weekly checkup (RECURRING.md).
#
# With the run_pages setting on (the default), each section's text goes into one HTML page
# (Done, Blockers, Next) made by scripts/report-html.sh: kept under private/out/reports/, with a
# copy at .metrics/checkup.html (git-ignored). The output is the page path plus one summary line;
# agents read `careerbrew report latest --json`. With it off
# (`uv run careerbrew config set run_pages false`), the sections print as text, as before.
set -uo pipefail
cd "$(dirname "$0")/.."

# No uv: the built program answers, else an existing .venv, else scripts/native.sh builds the program.
py=.venv/bin/python
pages=1
native=target/release/careerbrew-native
enabled=64
if [ -x "$native" ]; then
  "$native" __report-html enabled >/dev/null 2>&1
  enabled=$?
  # Only 0 and 1 are its answer; a broken or older one asks Python, and says so.
  [ "$enabled" = 0 ] || [ "$enabled" = 1 ] ||
    echo "checkup: $native did not answer (exit $enabled): asking Python. An old binary: scripts/build-native.sh. Exit 64 also means that HOME or the data folder is unknown." >&2
fi
if [ "$enabled" != 0 ] && [ "$enabled" != 1 ]; then
  if [ -x "$py" ]; then "$py" -m careerbrew.report enabled >/dev/null 2>&1
  else bash scripts/native.sh __report-html enabled >/dev/null 2>&1; fi
  enabled=$?
fi
# Only 1 means "off". With no answer the pages stay on, and a page that fails prints its text.
[ "$enabled" != 1 ] || pages=0

rc=0
exec 3>&2
logs="$(mktemp -d "${TMPDIR:-/tmp}/careerbrew-checkup.XXXXXX")"
trap 'rm -rf "$logs"' EXIT
n=0
section() {
  # section <id> <title> <command shown on the page> <function>: run one section, keep its text and exit code.
  local id="$1" title="$2" cmd="$3" fn="$4" f code
  n=$((n + 1))
  f="$logs/$(printf '%02d' "$n")-$id"
  printf '%s\n' "$title" > "$f.title"
  printf '%s\n' "$cmd" > "$f.cmd"
  if [ "$pages" = 1 ]; then
    printf '.. %s\n' "$title" >&2
    "$fn" > "$f.log" 2>&1
    code=$?
  else
    printf '\n== %s\n' "$title"
    "$fn" 2>&1 | tee "$f.log"
    code=${PIPESTATUS[0]}
  fi
  echo "$code" > "$f.rc"
  return "$code"
}

# When this checkup last ran on this machine and at which commit (issue #232): ${XDG_STATE_HOME:-~/.local/state}/checkups/careerbrew.json
history_cmd=(cargo run --quiet --locked -p careerbrew-cli --bin checkup-runs --)
last_run() {
  local text
  text="$("${history_cmd[@]}" last careerbrew . 2>/dev/null)" || text="checkup history unavailable"
  printf '%s\n' "$text"
  [ "$pages" = 1 ] && printf '%s\n' "$text" >&3  # the real stderr: a section's own stderr goes to its log
  return 0
}

record_run() { "${history_cmd[@]}" record careerbrew "$([ "$rc" = 0 ] && echo green || echo blocked)" . >/dev/null 2>&1 || true; }

open_prs() { scripts/open-prs.sh; }

open_work_skill() {
  local open_work="${WRAP_UP_SKILL:-$HOME/.claude/skills/wrap-up}/scripts/open-work.sh"
  if [ -f "$open_work" ]; then
    bash "$open_work" . && return 0
    echo "-> finish these first: conflicts, red checks, review comments, then merge (wrap-up skill, \"Continue open work\")"
    return 1
  fi
  git status --short
  echo "(wrap-up skill not installed; showed git status; open PRs are listed above)"
}

health() { scripts/doctor.sh; }

gate() {
  if [ "${CHECKUP_LOCAL_GATE:-0}" = 1 ]; then scripts/check.sh; else scripts/hosted-gate.sh; fi
}

broken_stories() {
  if [ -f .metrics/events.jsonl ]; then
    local broken
    broken="$(grep '"ok":false' .metrics/events.jsonl | grep -oE '"story":"[^"]+"' | sort | uniq -c | sort -rn || true)"
    if [ -n "$broken" ]; then echo "$broken"; echo "-> each one is a P0 task"; else echo "none"; fi
  else
    echo "no events yet"
  fi
}

speed() { scripts/metrics.sh; }

# Telemetry on this machine: the answer, the events waiting, and the last send day. Never a key or the install id:
# the checkup page is not personal, so an agent may publish it.
native_line() {
  # An older downloaded program does not know this word: print no text of its.
  local line
  line="$(bash scripts/native.sh __telemetry-brief 2>/dev/null)" && [[ "$line" == "telemetry: "* ]] && printf '%s\n' "$line"
}

telemetry() {
  local said
  # The built program first, when it is there: it writes nothing and prints no host name.
  if bash scripts/build-native.sh --check >/dev/null 2>&1 && native_line; then return; fi
  # No error text of Python reaches the page: it can hold paths.
  if [ -x "$py" ] && said="$("$py" -c 'from careerbrew import telemetry; print(telemetry.brief())' 2>/dev/null)" &&
    [[ "$said" == "telemetry: "* ]]; then
    # The same rule as the built program: no host name, and only a date as the last send day.
    said="$(printf '%s\n' "${said//$'\n'/ }" |
      sed -E 's/(allowed_hosts does not list ).*(\); answer: )/\1the telemetry host\2/')"
    # The whole value after the first `last send: ` must be one of these.
    [[ "${said#*last send: }" =~ ^(never|unknown|[0-9]{4}-[0-9]{2}-[0-9]{2})$ ]] ||
      said="${said%%last send: *}last send: unknown"
    printf '%s\n' "$said"
    return
  fi
  native_line && return
  echo "telemetry: no line from this careerbrew program; run: careerbrew telemetry status"
  return 1
}

open_work() { scripts/open-work.sh; }

# Tasks are GitHub issues (Agentfile.yaml task_backend: github-issues). A failed listing is never "no P0 tasks".
p0_tasks() {
  local out
  if ! out="$(gh issue list --label tasks.md --label priority/P0 --state open --limit 100 --json number,title --jq '.[] | "- #\(.number) \(.title)"' 2>&1)"; then
    echo "could not list P0 task issues: ${out%%$'\n'*}"
    return 1
  fi
  [ -z "$out" ] || printf '%s\n' "$out"
}

audit() {
  local skill="${NEW_PROJECT_SKILL:-$HOME/.claude/skills/new-project}"
  if [ -x "$skill/scripts/audit-due.sh" ]; then
    if "$skill/scripts/audit-due.sh" .; then
      echo "-> run it: $skill/references/requirements-map.md, section 4"
    fi
  else
    echo "new-project skill not installed; skipped"
  fi
}

section last-run "Last checkup on this machine" "cargo run --quiet --locked -p careerbrew-cli --bin checkup-runs -- last careerbrew" last_run || true
section open-prs "Open pull requests (finish these first)" "scripts/open-prs.sh" open_prs || rc=1
section open-work-skill "Open work (unmerged branches, uncommitted files)" "wrap-up skill: scripts/open-work.sh" open_work_skill || rc=1
section health "Health" "scripts/doctor.sh" health || rc=1
if [ "${CHECKUP_LOCAL_GATE:-0}" = 1 ]; then
  section gate "Gate on this machine (cached by input hash; NO_CACHE=1 forces a full run)" "scripts/check.sh" gate || rc=1
else
  section gate "Gate (the hosted checks on main)" "scripts/hosted-gate.sh" gate || rc=1
fi
section broken-stories "Broken stories (failed events by story)" "grep '\"ok\":false' .metrics/events.jsonl" broken_stories || true
section speed "Speed" "scripts/metrics.sh" speed || true
section telemetry "Telemetry on this machine" "telemetry.brief() (the telemetry status summary line; no id, no endpoint)" telemetry || true
section open-work "Open work (PRs, branches, unpushed or uncommitted changes)" "scripts/open-work.sh" open_work || true
section p0 "Open P0 tasks" "gh issue list --label tasks.md --label priority/P0 --state open" p0_tasks || true
section audit "Monthly requirements audit" "new-project skill: scripts/audit-due.sh" audit || true

record_run
if [ "$pages" = 1 ]; then
  bash scripts/report-html.sh "careerbrew checkup" "$logs" .metrics/checkup.html "$rc" && exit "$rc"
  echo "checkup: could not write the run page; the section text follows" >&2
  for f in "$logs"/*.log; do printf '\n== %s\n' "$(cat "${f%.log}.title")"; cat "$f"; done
fi
printf '\ncheckup: %s\n' "$([ "$rc" = 0 ] && echo healthy || echo "needs work (see above)")"
exit "$rc"
