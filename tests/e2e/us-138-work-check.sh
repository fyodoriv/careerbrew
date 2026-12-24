#!/usr/bin/env bash
# US-138: recurring checks. When each last ran, what it found, what is still pending, and which are due.
# Synthetic check names, results and company.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-10-16T10:00"
if [ -z "${CAREERBREW_NATIVE_BIN:-}" ]; then
  (cd "$ROOT" && cargo build --release --quiet --locked -p careerbrew-cli) || fail "careerbrew-native did not build"
  export CAREERBREW_NATIVE_BIN="$ROOT/target/release/careerbrew-native"
fi
# A story has no terminal: the binary is told it has one for the owner's own view.
owner() { HOME="$CAREERBREW_CLIENT_HOME" CAREERBREW_NATIVE_REPO="$ROOT" CAREERBREW_NATIVE_STDOUT_TTY=1 "$CAREERBREW_NATIVE_BIN" "$@"; }
cb init >/dev/null

expect "$(cb work check list)" "no checks yet" "an empty list names the command that adds one"
expect "$(cb work check add "metrics read" --every 1w --about "weekly numbers" --link https://example.com/m)" "added the check metrics read" "add"
cb work check add "status pass" --every 2w --project exampleproj >/dev/null
out="$(cb work check list)"
expect "$out" "never    metrics read" "a check with no run is never"
expect "$(cb work check done "metrics read" --at 2026-10-01 --result "CANARY-RESULT-1" --pending "CANARY-PENDING-1" --pending "second")" "next due 2026-10-08" "done records a run"
cb work check done "status pass" --result "fine" >/dev/null
out="$(cb work check list)"
expect "$out" "overdue  metrics read  every 1w  last 2026-10-01  next 2026-10-08  2 pending" "the overdue row"
expect "$out" "ok       status pass" "a fresh run is ok"
[ "$(printf '%s\n' "$out" | head -1 | awk '{print $1}')" = "overdue" ] || fail "overdue rows sort first"
refute "$out" "CANARY" "no terminal, no result text"
expect "$(owner work check list)" "CANARY-RESULT-1" "the owner's terminal shows the result"
refute "$(cb work check list --due)" "status pass" "--due leaves out what is ok"

# An agent without the owner's terminal sees names, states and counts only.
out="$(CAREERBREW_TEST_OWNER=0 cb work check list --json)"
expect "$out" '"pending_count":2' "the count is shown"
refute "$out" "CANARY" "no result or pending text for an agent"
refute "$(CAREERBREW_TEST_OWNER=0 cb work check list)" "CANARY" "nor in the text form"
refute "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "CANARY" "events hold no check text"
refute "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "metrics read" "events hold no check name"
grep -q "CANARY" "$CAREERBREW_HOME/work/checks.yaml" && fail "work/checks.yaml is not encrypted"

rc=0; out="$(cb work check done "no such check" 2>&1)" || rc=$?
[ "$rc" -eq 2 ] || fail "an unknown check exits 2 (got $rc)"
expect "$out" "no check named no such check" "the error says how to add it"
rc=0; out="$(cb work check add "bad" --every soon 2>&1)" || rc=$?
[ "$rc" -eq 2 ] || fail "a bad interval exits 2 (got $rc)"

# A plugin ships checks as data. Its last_known counts until the first done.
mkdir "$SCRATCH/plugin-checks"
printf 'name: example-checks\nversion: "1"\nprovides:\n  checks: checks.yaml\n' > "$SCRATCH/plugin-checks/careerbrew-plugin.yaml"
cat > "$SCRATCH/plugin-checks/checks.yaml" <<'YAML'
checks:
  - {name: "parity check", every: "1w", last_known: {at: "2026-10-02", result: "CANARY-SEEDED", evidence: "doc 4"}}
  - {name: "starts a command", every: "1w", verify: "touch /nonexistent"}
YAML
expect "$(cb plugin add "$SCRATCH/plugin-checks")" "added plugin example-checks" "provides checks loads"
out="$(cb work check list)"
expect "$out" "overdue  parity check" "a plugin check with real history"
expect "$(owner work check list)" "result: CANARY-SEEDED" "last_known shows"
refute "$out" "starts a command" "an entry with a command is skipped"
expect "$out" "1 plugin entry(s) skipped" "and said"
cb work check done "parity check" --result "CANARY-DONE" >/dev/null
out="$(owner work check list)"
expect "$out" "result: CANARY-DONE" "the run replaces last_known"
refute "$out" "CANARY-SEEDED" "last_known no longer counts"

# The day plan, the day log and /api/checks name what waits.
# With no task the native planner answers; with one, this home is planned by Python.
for step in native python; do
  [ "$step" = native ] || cb work task "write design doc" --hours 1 >/dev/null
  cb day plan >/dev/null
  expect "$(cat "$CAREERBREW_HOME"/out/reports/latest.html)" "check overdue: metrics read" "the $step plan page lists the due check"
  plan="$(data_cat day/plan-2026-10-16.json)"
  expect "$plan" '"recurring_checks"' "the $step plan record has the key"
  refute "$plan" "CANARY" "the $step plan record holds no result or pending text"
done
cb day watch once >/dev/null
cb day log >/dev/null
expect "$(data_cat day/log-2026-10-16.md)" "check overdue: metrics read (due 2026-10-08), 2 pending" "a housekeeping line"
api="$("$ROOT/.venv/bin/python" -c 'import json; from urllib.parse import urlsplit; from careerbrew import server; print(json.dumps(server.view(urlsplit("/api/checks"))))')"
expect "$api" '"name": "metrics read"' "/api/checks gives the rows"
expect "$api" "CANARY-PENDING-1" "the owner's web app shows pending items"
event_seen cli.run
echo "US-138 ok"
