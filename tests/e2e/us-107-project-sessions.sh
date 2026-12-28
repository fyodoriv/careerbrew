#!/usr/bin/env bash
# US-107: one long-lived session per project, talking through careerbrew: claims, one question queue, a cap, and one handoff per project (issue #274).
source "$(dirname "$0")/lib.sh"
export CAREERBREW_NOW="2026-10-28T09:00+00:00"
cb init >/dev/null
for p in billing ledger search; do cb work project add "$p" >/dev/null; done
cb config set work_session_cap 2 >/dev/null

# 1. One session per project, reused all day, under the cap.
expect "$(cb work session open billing --id sess-a1)" "session sess-a1 opened and recorded as a session loop" "the agent opens a project's session"
# Try another project while a slot is still free. The id belongs to billing.
code=0
out="$(cb work session open ledger --id sess-a1 2>&1)" || code=$?
[ "$code" -eq 2 ] || fail "a session id in use on another project must exit 2 (got $code)"
expect "$out" "belongs to another open session" "a project cannot take another project's session id"
expect "$out" "work session list" "the refusal tells the caller how to find open sessions"
refute "$out" "billing" "the refusal must not name the project that owns the id"
cb work session open ledger --id sess-b2 >/dev/null
expect "$(cb work session open billing)" "session sess-a1 reused" "later the same day the project gets its live session back"
out="$(cb work session open billing --id sess-a1)"
expect "$out" "session sess-a1 reused" "the same id again is a reuse with exit 0, not a refusal (#221)"
out="$(cb work session open billing --id sess-two 2>&1 || true)"
expect "$out" "already has a live session today" "error case: a second session for one project"
expect "$out" 'careerbrew work session handoff sess-a1 "<status and next step>"' "the conflict explains how to record a handoff"
expect "$out" "careerbrew work session end sess-a1" "the conflict gives the exact end command"
out="$(cb work session open search --id sess-search 2>&1 || true)"
expect "$out" "2 of 2 sessions are live (work_session_cap)" "error case: a session past the cap"
expect "$out" "breaks US-107" "the refusal names the story"
event_seen work.session

# 2. Sessions write through the store.
expect "$(cb work agent event billing-bot "CANARYSESSION drafting the release reply" --session sess-a1)" "event stored: billing-bot running (run sess-a1)" "a session's step is an agent event under its project"
cb work project update billing project "Release moved to Friday" >/dev/null || fail "a session's project change is a project update"
cb work project update ledger approval "Synthetic PR pending" >/dev/null || fail "a session can label an approval note"
expect "$(cb work project rules-set billing --yes --text 'SYNTHETIC-RULE-438')" "standing rules saved" "a project can save session rules"
out="$(cb work project rules billing --json 2>&1 || true)"
expect "$out" "business data" "restricted session output refuses the rule"
refute "$out" "SYNTHETIC-RULE-438" "restricted output does not leak the rule"
expect "$(cb work project rules-set billing --yes --clear)" "standing rules saved" "a project can clear its rules"
expect "$(cb work project list --json)" '"kind": "approval"' "the latest project update exposes its approval kind"
expect "$(cb work session ask sess-a1 'The synthetic release reply is drafted and reviewed: send it now or hold?' --option send --option hold --pick hold --recheck true)" "saved for session:sess-a1" "a session saves its question for the batched ask"
touch "$SCRATCH/ledger-open"
cb work session ask sess-b2 'The synthetic ledger PR is green and reviewed: should it merge now?' --option yes --option no --pick no --recheck "test -f $SCRATCH/ledger-open" >/dev/null
rm "$SCRATCH/ledger-open"

# 3. Claims: the second session skips a claimed draft.
printf 'Looks good, approved.\n' >"$SCRATCH/draft-a.txt"
printf 'Please rename the flag.\n' >"$SCRATCH/draft-b.txt"
expect "$(cb work claim take slack-draft:C0SYN/1700000000.000100 --session sess-a1)" "claimed slack-draft:C0SYN/1700000000.000100 for session sess-a1" "a session claims the shared draft before it writes"
expect "$(cb draft replace C0SYN/1700000000.000100 --file "$SCRATCH/draft-a.txt" --session sess-a1)" "draft saved and read back" "the holder writes the draft"
set +e
out="$(cb draft replace C0SYN/1700000000.000100 --file "$SCRATCH/draft-b.txt" --session sess-b2 2>&1)"; rc=$?
set -e
[ "$rc" = 1 ] || fail "a write to another session's claimed draft must exit 1 (got $rc)"
expect "$out" "claimed by session sess-a1" "error case: the other session skips the claimed draft"
expect "$(cb work claim take slack-draft:C0SYN/1700000000.000100 --session sess-b2 2>&1 || true)" "skip it" "error case: another session cannot take a held claim"
expect "$(cb work claim list)" "claims: 1 held" "the claims list"
refute "$(cb work claim list)" "C0SYN" "privacy: an agent never sees a claimed resource"
event_seen work.claim
expect "$(cb work claim release slack-draft:C0SYN/1700000000.000100 --session sess-a1)" "released" "the holder releases it"
expect "$(cb work claim release slack-draft:C0SYN/1700000000.000100 --session sess-a1 2>&1 || true)" "holds no claim" "error case: releasing twice"

# Project sessions use one canonical claim for each GitHub PR.
expect "$(cb work claim take 'pr:Example/Tools#17' --session sess-a1)" "claimed pr:example/tools#17" "the session claims a canonical PR"
expect "$(cb work claim take 'pr:example/tools#17' --session sess-b2 2>&1 || true)" "skip it" "another session skips the claimed PR"
expect "$(cb work claim release 'pr:EXAMPLE/TOOLS#17' --session sess-a1)" "released" "the holder releases the same PR"

# 4. The main session's one view and one ask.
out="$(cb work session list)"
expect "$out" "sessions: 2 of 2 live" "the main session reads every session in one list"
refute "$out" "billing" "privacy: an agent never sees a project name"
refute "$(cb work session list --json)" "CANARYSESSION" "privacy: the JSON hides event titles"
expect "$(cb day question recheck)" "questions: 1 to ask, 1 dropped as closed" "every session's questions are in the one batched ask"

# 5. End of day: one handoff per project, then archive.
out="$(cb work session end --all 2>&1 || true)"
expect "$out" "write its handoff first" "error case: a session with no handoff stays open"
expect "$(cb work session handoff sess-a1 'Reply drafted; next: the owner sends it')" "handoff written for session sess-a1" "a session writes its project's handoff"
cb work session handoff ledger 'PR closed; nothing left' >/dev/null
expect "$(cb day handoff show --today)" "Project sessions (2)" "one handoff item per project"
expect "$(cb day loop end 2>&1 || true)" "careerbrew work session end sess-a1" "end of day names each session's end command"
expect "$(cb work session end --all)" "sessions: 2 ended, 0 still open" "end archives every session that wrote its handoff"
expect "$(cb work session list --all)" "ended" "the archive keeps ended sessions"
expect "$(cb day loop end)" "0 loop(s) running" "no session loop outlives the day"
out="$(cb day run --json)"
expect "$out" "runs only the work process" "the day plan carries the session contract"
expect "$out" "full scope" "sessions read full tickets, not only their brief"
expect "$out" "one at a time, in order" "sessions deliver tasks in order"
expect "$out" "shipped and verified" "a plan alone is not delivery"
expect "$out" "foreseeable approvals" "sessions batch approvals and continue independent work"
expect "$out" "each scope item marked done or not done" "reports keep unfinished scope visible"
export CAREERBREW_NOW="2026-10-29T08:00+00:00"
expect "$(cb day handoff show)" "Project sessions (2)" "the next morning starts from each project's handoff"
# Sent Tomorrow items get coverage even without ranked projects (#331).
export CAREERBREW_NOW="2026-11-02T09:00:00-04:00"
# A story has no terminal: the program is told it has one for the owner's own view.
owner() { HOME="$CAREERBREW_CLIENT_HOME" CAREERBREW_NATIVE_STDOUT_TTY=1 "$NATIVE" "$@"; }
# The day's draft as the owner saw it, then the text they sent.
printf '{"raw": "Today", "shown": "Today"}' | data_write day/pm-shown-2026-10-30.json
printf 'Today\n- Delivered prototype\nTomorrow\n- Deliver billing export\n- Review RFC\n- Share hiring notes\n' >"$SCRATCH/sent-pm.txt"
expect "$(cb day pm-sent --day 2026-10-30 "$SCRATCH/sent-pm.txt")" "learned" "sent Tomorrow bullets are recorded"
expect "$(cb work promise list)" "promises: 3 open" "every sent bullet becomes a promise"
cb day pm-sent --day 2026-10-30 "$SCRATCH/sent-pm.txt" >/dev/null
expect "$(cb work promise list)" "promises: 3 open" "repeated saves create no duplicates"
for heading in "Tomorrow (Mon)" "Tomorrow - Monday" "Next week"; do
  printf 'Today\n- Delivered prototype\n%s\n- Deliver billing export\n- Review RFC\n- Share hiring notes\nRisks\n- Do not record this\n' \
    "$heading" >"$SCRATCH/sent-pm.txt"
  cb day pm-sent --day 2026-10-30 "$SCRATCH/sent-pm.txt" >/dev/null
  expect "$(cb work promise list)" "promises: 3 open" "named future section records each promise once"
  titles="$(owner work promise list --json | jq -c '[.promises[].title] | sort')"
  [ "$titles" = '["Deliver billing export","Review RFC","Share hiring notes"]' ] || fail "the three promises by name: $titles"
done
out="$(cb day run --json)"
expect "$out" "pm_promises" "the plan exposes promise coverage"
refute "$out" "Deliver billing export" "restricted plan keeps promise text private"
jq -e '.pm_promises | has("missing") and (.missing == false or .missing == []) and (.items | length) == 3 and all(.items[]; .due == "2026-11-02")' <<<"$out" >/dev/null ||
  fail "the three promises are due and covered by the plan"
# A session belongs to the promise's parent project, which the restricted plan leaves out.
promise="$(jq -er '.pm_promises.items[0].promise' <<<"$out")"
project="$(data_cat work/projects.yaml | name="$promise" yq '.projects[strenv(name)].parent // strenv(name)')"
cb work session open "$project" --id pm-session >/dev/null
cb day run --json | jq -e '.pm_promises.items[0].covered == true' >/dev/null || fail "a session covers its promise"
# Render the draft without learned edits or ranked projects, as in the original fixture.
update="$(cd "$ROOT" && cargo run --quiet --locked -p careerbrew-day --example story_pm)"
for title in "Deliver billing export" "Review RFC" "Share hiring notes"; do
  expect "$update" "$title" "the PM update names each promise"
done
# A quiet project stays out of new sessions until its return date.
cb work project add quiet-test >/dev/null
cb work project set quiet-test --quiet-until 2026-11-04 >/dev/null
expect "$(cb work project list)" "quiet until 2026-11-04" "the saved quiet date is visible"
expect "$(cb work session open quiet-test --id quiet-session 2>&1 || true)" "project is quiet" "a quiet project gets no new session"
cb work project set quiet-test --quiet-until none >/dev/null
expect "$(cb work session open quiet-test --id quiet-session)" "session quiet-session opened" "clearing the date resumes the project"
cb work project archive quiet-test >/dev/null
if out="$(cb work session open quiet-test 2>&1)"; then
    echo "an archived project reused a live session" >&2
    exit 1
fi
expect "$out" "work project unarchive" "a refused open shows how to resume"
cb work project unarchive quiet-test >/dev/null
expect "$(cb work session open quiet-test)" "session quiet-session reused" "unarchiving restores session admission"
# Explicit status (#520): deactivate requires a reason, lists filter by status, add warns on overlap, activate restores opens.
if out="$(cb work project deactivate quiet-test --reason "" 2>&1)"; then
    echo "an empty deactivation reason was accepted" >&2
    exit 1
fi
expect "$out" "one-line reason" "deactivate requires a one-line reason"
cb work project deactivate quiet-test --reason "paused after the launch" >/dev/null
out="$(cb work project list --status inactive)"
expect "$out" "inactive" "the inactive list shows the explicit status"
expect "$out" "2026-11-02" "the inactive list shows the status date"
refute "$out" "paused after the launch" "restricted output hides the free-text reason"
refute "$(cb work project list --status active)" "quiet-test" "the active list leaves out the inactive project"
expect "$(cb work project list --status inactive --json)" '"status": "inactive"' "JSON carries the explicit status"
if out="$(cb work session open quiet-test 2>&1)"; then
    echo "a deactivated project reused a live session" >&2
    exit 1
fi
expect "$out" "work project activate" "a deactivated project's refusal names activate"
expect "$(cb work project add quiet-test-followup)" "overlaps an inactive project" "adding an overlapping name warns"
cb work project activate quiet-test >/dev/null
expect "$(cb work session open quiet-test)" "session quiet-session reused" "activating restores session admission"
# The next day's opened session can resume its prior-day handoff without leaking it in restricted output.
cb config set work_session_cap 3 >/dev/null
cb work project add resume-test >/dev/null
cb work session open resume-test --id prior-session >/dev/null
cb work session handoff prior-session 'SYNTHETIC-SESSION-RESUME' >/dev/null
for state in ready merged; do
  expect "$(cb work session pr-state prior-session "$state")" "session PR state recorded: $state" "record PR state after handoff"
  attention=soon
  [ "$state" = ready ] || attention=done
  cb work session list --json | jq -e --arg want "$attention" '
    [.sessions[] | select(.id == "prior-session")] | length == 1 and .[0].attention == $want
  ' >/dev/null || fail "expected one prior-session with attention $attention after PR state $state"
done
cb work session end prior-session >/dev/null
export CAREERBREW_NOW="2026-11-03T09:00:00-04:00"
out="$(cb work session open resume-test --id resumed-session --json)"
refute "$out" "SYNTHETIC-SESSION-RESUME" "restricted output hides the prior handoff"
brief="$(owner work session open resume-test --id resumed-session --json | jq -r .brief)"
[ "$brief" = SYNTHETIC-SESSION-RESUME ] || fail "the owner gets the prior handoff"
echo "ok US-107 project sessions"
