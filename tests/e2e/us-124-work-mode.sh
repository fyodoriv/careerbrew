#!/usr/bin/env bash
# US-124: /work is careerbrew's one main command. `day run --json` names its tracks from the machine and the settings:
# corporate setup and the work day on a corporate machine; indie, plus a job-switch study session while a search is active,
# on a personal machine. Synthetic data only: each machine is its own scratch data folder.
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-12-02T10:00+00:00"
# `mode.tracks` lists the tracks in run order; the JSON keeps that order (`"tracks": [{"id": "<first>"`).

# 1. A new personal machine: the indie track only, and each other track says why it is skipped.
cb init >/dev/null
out="$(cb day run --json)"
expect "$out" '"tracks": [{"id": "indie"' "a personal machine runs the indie track first"
refute "$out" '"id": "job-switch"' "no job search: no study session"
refute "$out" '"id": "work-day"' "a personal machine has no company work day"
expect "$out" "no active job search" "the skipped job-switch track says why"

# 2. A job search starts: the study session comes first, then indie.
cb jobs search-start >/dev/null
out="$(cb day run --json)"
expect "$out" '"tracks": [{"id": "job-switch"' "an active job search puts the study session first"
expect "$out" '"id": "indie"' "indie still runs after the study session"

# 3. A corporate machine with no company plugin: setup first, then the work day; never indie or job-switch.
corp="$SCRATCH/corporate"
mkdir -p "$corp"
CAREERBREW_HOME="$corp" cb init >/dev/null
CAREERBREW_HOME="$corp" cb machine set corporate --label synthetic >/dev/null
out="$(CAREERBREW_HOME="$corp" cb day run --json)"
expect "$out" '"tracks": [{"id": "corporate-setup"' "a corporate machine without a plugin sets up first"
expect "$out" '"id": "work-day"' "then the work day runs"
refute "$out" '"id": "indie"' "a corporate machine never runs indie"
refute "$out" '"id": "job-switch"' "a corporate machine never runs the job-switch track"
expect "$out" "employer hardware" "the skipped job-switch track says why on a corporate machine"
out="$(CAREERBREW_HOME="$corp" CAREERBREW_WORK_ARGS="indie" cb day run --json)"
expect "$out" "personal-only" "/work indie on a corporate machine is refused by careerbrew"
expect "$out" '"tracks": [{"id": "corporate-setup"' "the refused argument keeps the corporate plan"

# 4. One command: the old entry commands are gone, and /work routes by the mode.
expect "$(ls "$ROOT/commands")" "work.md" "/work ships"
refute "$(ls "$ROOT/commands")" "indie.md" "/indie is a track of /work now"
refute "$(ls "$ROOT/commands")" "careerbrew-corporate.md" "/careerbrew-corporate is a track of /work now"
refute "$(ls "$ROOT/commands")" "careerbrew-learn.md" "/careerbrew-learn is a track of /work now"
expect "$(cat "$ROOT/commands/work.md")" "read its \`mode\` field" "/work reads the mode before any track"

# 5. Issue #1167: every work-session start (`/work`, `/work setup`, `careerbrew day run`) calls the one
# dotfiles weekly entry point asynchronously on a personal machine; corporate and missing dotfiles never run it.
maint_bin="$SCRATCH/maint-bin"
mkdir -p "$maint_bin"
export MAINT_CALLS="$SCRATCH/maint-calls" MAINT_PASSES="$SCRATCH/maint-passes"
cat >"$maint_bin/dotfiles" <<'SH'
#!/usr/bin/env python3
import fcntl, json, os, sys, time
from pathlib import Path

with Path(os.environ["MAINT_CALLS"]).open("a") as fh:
    fh.write(" ".join(sys.argv[1:]) + "\n")
if sys.argv[1:] != ["maintenance", "work-session"]:
    sys.exit(2)
state = Path(os.environ["XDG_STATE_HOME"]) / "dotfiles" / "maintenance"
state.mkdir(parents=True, exist_ok=True)
now = int(time.time())
with (state / "pass.lock").open("a") as lock:
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        sys.exit(0)
    receipt = state / "receipt.json"
    prev = json.loads(receipt.read_text()) if receipt.exists() else {}
    if now < prev.get("attempted", 0) + 604800:
        sys.exit(0)
    time.sleep(0.3)
    passes = Path(os.environ["MAINT_PASSES"])
    passes.write_text(str(int(passes.read_text()) + 1 if passes.exists() else 1))
    receipt.write_text(json.dumps({"attempted": now, "successful": now, "next_eligible": now + 604800, "status": "succeeded"}))
SH
chmod +x "$maint_bin/dotfiles"
wait_passes() { # wait_passes <count>
  for _ in $(seq 1 100); do
    [ -f "$MAINT_PASSES" ] && [ "$(cat "$MAINT_PASSES")" = "$1" ] && return 0
    sleep 0.05
  done
  fail "expected $1 maintenance pass(es), got $(cat "$MAINT_PASSES" 2>/dev/null || echo 0)"
}

# Two concurrent session starts on a fresh personal home trigger one pass, without waiting on it.
conc="$SCRATCH/concurrent"
mkdir -p "$conc"
CAREERBREW_HOME="$conc" cb init >/dev/null
start_ms() { "$ROOT/.venv/bin/python" -c 'import time; print(int(time.time() * 1000))'; }
t0="$(start_ms)"
CAREERBREW_HOME="$conc" PATH="$maint_bin:$PATH" cb day run --json >"$SCRATCH/conc-1.json" &
p1=$!
CAREERBREW_HOME="$conc" PATH="$maint_bin:$PATH" cb day run --json >"$SCRATCH/conc-2.json" &
p2=$!
wait "$p1" "$p2"
elapsed_ms=$(( $(start_ms) - t0 ))
[ "$elapsed_ms" -lt 1000 ] || fail "two concurrent day runs took ${elapsed_ms} ms; the maintenance call must not delay the session"
expect "$(cat "$SCRATCH/conc-1.json")" '"maintenance": {"status": "started"' "a personal day run starts the weekly pass in the background"
wait_passes 1
sleep 0.5
expect "$(cat "$MAINT_PASSES")" "1" "two concurrent session starts run exactly one pass"
expect "$(cat "$MAINT_CALLS")" "maintenance work-session" "only the weekly dotfiles entry point is called"

# `/work setup` routes through the same gate: inside seven days no second pass runs.
CAREERBREW_HOME="$conc" CAREERBREW_WORK_ARGS="setup" PATH="$maint_bin:$PATH" cb day run --json >"$SCRATCH/conc-setup.json"
expect "$(cat "$SCRATCH/conc-setup.json")" '"maintenance": {"status": "recent"' "/work setup shares the seven-day receipt"
expect "$(cat "$MAINT_CALLS" | wc -l | tr -d ' ')" "2" "/work setup inside seven days does not spawn another pass"

# A corporate profile triggers no pass.
before_calls="$(wc -l <"$MAINT_CALLS" | tr -d ' ')"
out="$(CAREERBREW_HOME="$corp" PATH="$maint_bin:$PATH" cb day run --json)"
expect "$out" '"maintenance": {"status": "refused"' "a corporate machine refuses the weekly maintenance call"
expect "$(wc -l <"$MAINT_CALLS" | tr -d ' ')" "$before_calls" "a corporate start spawns nothing"

# A failed pass is never retried on the next start; after seven elapsed days it runs again.
receipt="$XDG_STATE_HOME/dotfiles/maintenance/receipt.json"
now="$(date +%s)"
printf '{"attempted": %s, "successful": 0, "next_eligible": %s, "status": "failed"}\n' "$((now - 3600))" "$((now + 604800 - 3600))" >"$receipt"
out="$(CAREERBREW_HOME="$conc" PATH="$maint_bin:$PATH" cb day run --json)"
expect "$out" '"maintenance": {"status": "failed"' "a failed receipt is reported without retrying"
expect "$out" 'dotfiles maintenance retry' "the summary names the explicit retry command"
expect "$(wc -l <"$MAINT_CALLS" | tr -d ' ')" "$before_calls" "a failed pass is not retried on every start"
printf '{"attempted": %s, "successful": 0, "next_eligible": %s, "status": "failed"}\n' "$((now - 604801))" "$((now - 1))" >"$receipt"
out="$(CAREERBREW_HOME="$conc" PATH="$maint_bin:$PATH" cb day run --json)"
expect "$out" '"maintenance": {"status": "started"' "after seven elapsed days the next start runs the pass"
wait_passes 2

# A missing dotfiles entry point never fails the session.
out="$(PATH="/usr/bin:/bin" cb day run --json)"
expect "$out" '"maintenance": {"status": "missing"' "a start without dotfiles on PATH still succeeds"
event_seen workday.maintenance

echo "ok US-124"
