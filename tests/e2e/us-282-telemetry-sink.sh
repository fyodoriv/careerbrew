#!/usr/bin/env bash
# US-282: exercise the native company collector with synthetic data only.
source "$(dirname "$0")/lib.sh"
trap 'status=$?; printf "US-282: unexpected exit %d at line %d\n" "$status" "$LINENO" >&2' ERR
cb init >/dev/null
unset CI DO_NOT_TRACK CAREERBREW_TELEMETRY
export CAREERBREW_EVENTS=off
printf 'role: corporate\n' | data_write machine.yaml

native="$ROOT/target/release/careerbrew-native"
if [ ! -x "$native" ]; then
  (cd "$ROOT" && cargo build --release --quiet --locked -p careerbrew-cli)
fi
native_run() { HOME="$CAREERBREW_CLIENT_HOME" "$native" "$@"; }
run() { native_run telemetry "$@"; }

export CB_TEST_HEC_TOKEN="synthetic-token-7q9f"
"$ROOT/.venv/bin/python" -I - "$SCRATCH" <<'PY' &
import json
import os
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

root = Path(sys.argv[1])

class RedirectTarget(BaseHTTPRequestHandler):
    def do_GET(self):
        (root / "redirect-hit").touch()
        self.send_response(200)
        self.end_headers()

    do_POST = do_GET


target = ThreadingHTTPServer(("127.0.0.1", 0), RedirectTarget)
threading.Thread(target=target.serve_forever, daemon=True).start()


class Collector(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"])).decode()
        if self.path == "/batch/":
            with (root / "posthog").open("a") as log:
                log.write(body + "\n")
            self.send_response(200)
            self.end_headers()
            return
        assert self.headers["Authorization"] == "Splunk " + os.environ["CB_TEST_HEC_TOKEN"]
        events = [json.loads(line)["event"] for line in body.splitlines()]
        with (root / "received").open("a") as log:
            log.write(json.dumps({"path": self.path, "events": events, "body": body}) + "\n")
        reply = (root / "reply").read_text().strip() if (root / "reply").exists() else ""
        if reply == "hold":
            (root / "held").touch()
            for _ in range(200):
                if (root / "release").exists():
                    break
                time.sleep(0.025)
        if reply == "redirect":
            self.send_response(302)
            self.send_header("Location", f"http://127.0.0.1:{target.server_port}/target")
            self.end_headers()
            return
        if reply == "http":
            self.send_response(403, os.environ["CB_TEST_HEC_TOKEN"])
        else:
            self.send_response(200)
        self.end_headers()
        code = 6 if reply == "hec" and events[0].get("count") == 501 else 0
        self.wfile.write(json.dumps({"code": code, "text": os.environ["CB_TEST_HEC_TOKEN"]}).encode())

    def log_message(self, *_args):
        pass

server = ThreadingHTTPServer(("127.0.0.1", 0), Collector)
(root / "port").write_text(str(server.server_port))
server.serve_forever()
PY
collector=$!
trap 'kill "$collector" 2>/dev/null; rm -rf "$SCRATCH"' EXIT
wait_for() {
  for _ in $(seq 200); do
    [ ! -e "$1" ] || return 0
    sleep 0.025
  done
  fail "timed out waiting for collector"
}
wait_for "$SCRATCH/port"
base="http://127.0.0.1:$(cat "$SCRATCH/port")"
# Python adds /batch/ to this address.
export CAREERBREW_TELEMETRY_URL="$base" CAREERBREW_POSTHOG_KEY=phc_synthetic
: > "$SCRATCH/received"
request_count() { wc -l < "$SCRATCH/received" | tr -d ' '; }

plugin="$SCRATCH/plugin"
mkdir "$plugin"
manifest() {
  cat <<YAML
name: example-hec
version: 1.0.0
requires: ">=0.1.0"
policy:
  $1
YAML
}
sink() {
  manifest "allowed_hosts: [${3:-127.0.0.1}]
  telemetry_sink: {kind: splunk-hec, url: '$1', token: '${4:-env:CB_TEST_HEC_TOKEN}', consent: ${2:-ask}}"
}
manifest 'telemetry_sink: {kind: file}' > "$plugin/careerbrew-plugin.yaml"
if native_run plugin add "$plugin" > "$SCRATCH/out"; then fail "unsupported sink installed"; fi
expect "$(cat "$SCRATCH/out")" "policy.telemetry_sink.kind" "add refuses an unsupported sink natively"
[ ! -e "$CAREERBREW_HOME/plugins/.staging" ] || fail "add left staging files"

sink "$base/first" > "$plugin/careerbrew-plugin.yaml"
expect "$(native_run plugin add "$plugin")" "added plugin example-hec" "plugin install"
installed="$CAREERBREW_HOME/plugins/example-hec/careerbrew-plugin.yaml"
previous="$(cksum "$installed" "$CAREERBREW_HOME/plugins.lock.json")"
manifest 'telemetry_sink: {kind: file}' > "$plugin/careerbrew-plugin.yaml"
if native_run plugin refresh > "$SCRATCH/out"; then fail "unsupported sink refreshed"; fi
expect "$(cat "$SCRATCH/out")" "policy.telemetry_sink.kind" "refresh refuses an unsupported sink natively"
[ ! -e "$CAREERBREW_HOME/plugins/.staging" ] || fail "refresh left staging files"
[ "$previous" = "$(cksum "$installed" "$CAREERBREW_HOME/plugins.lock.json")" ] || fail "refused refresh changed the installation"
sink "$base/first" > "$plugin/careerbrew-plugin.yaml"
mkdir -p "$CAREERBREW_HOME/logs"
log="$CAREERBREW_HOME/logs/events.jsonl"
append_rows() {
  local start="$1" end="$2" stamp
  stamp="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  for i in $(seq "$start" "$end"); do
    printf '{"event":"work.task","ts":"%s","count":%s,"note":"%s"}\n' "$stamp" "$i" "$CANARY_EMPLOYER"
  done >> "$log"
}

# First sends take the lock before writing an install id or an initial cursor.
default_state="$(cksum "$CAREERBREW_HOME/telemetry.json" 2>/dev/null || true)"
(
  # A Mac has no `flock` command. The lock stays with descriptor 9 after Perl ends.
  perl -MFcntl=:flock -e 'open(my $dir, "<&=", 9) or die $!; flock($dir, LOCK_EX) or die $!'
  sink "$base/first" managed > "$installed"
  expect "$(run send)" "another send is running" "lock precedes state writes"
  [ ! -e "$CAREERBREW_HOME/telemetry-hec.json" ] || fail "the locked send wrote company state"
  [ "$default_state" = "$(cksum "$CAREERBREW_HOME/telemetry.json" 2>/dev/null || true)" ] || fail "the locked send wrote default state"
) 9<"$CAREERBREW_HOME/plugins"
sink "$base/first" > "$installed"

# Ask mode works on a corporate machine. Previous records never cross a
# destination change, even when they and consent have the same second stamp.
append_rows 901 901
expect "$(run send)" "your organization's log system at 127.0.0.1:" "the consent question names the host"
[ "$(request_count)" = 0 ] || fail "sent before consent"
expect "$(run on)" "your organization's log system at 127.0.0.1:" "corporate consent names the host"
append_rows 902 902
sink "$base/second" > "$installed"
expect "$(run send)" "To agree" "a changed destination needs its own consent"
expect "$(run status)" "sink: splunk-hec to 127.0.0.1:" "status names the company sink"
refute "$(run status)" "posthog" "status shows only the active destination"
[ "$(request_count)" = 0 ] || fail "a new destination used old consent"
expect "$(run on)" "telemetry on" "accept the new destination"

# A stored consent older than 30 days still permits only the current window.
data_cat telemetry-hec.json | "$ROOT/.venv/bin/python" -c '
import json
import sys
state = json.load(sys.stdin)
state["since"] = "2000-01-01T00:00:00Z"
json.dump(state, sys.stdout)
' | data_write telemetry-hec.json
printf '{"event":"work.task","ts":"2000-01-02T00:00:00Z","count":903}\n' >> "$log"
append_rows 1 501
before="$(cksum "$log" "$CAREERBREW_HOME/telemetry-hec.json")"
dry="$(CAREERBREW_EVENTS=on run send --dry-run --json)"
[ "$before" = "$(cksum "$log" "$CAREERBREW_HOME/telemetry-hec.json")" ] || fail "dry run wrote local state"
[ "$(request_count)" = 0 ] || fail "dry run sent a request"
refute "$dry" "$CB_TEST_HEC_TOKEN" "dry run contains no token"
refute "$dry" "$CANARY_EMPLOYER" "dry run contains no event text"
jq -e '.events_pending == 501 and (.body | split("\n") | length) == 500' <<< "$dry" >/dev/null ||
  fail "preview must report 501 eligible events and contain one batch of 500"
jq -er '.body' <<< "$dry" | jq -se 'all(.event.event == "work.task") and ([.[].event.count] == [range(1;501)])' >/dev/null ||
  fail "preview must name work.task and exclude rows before consent or outside 30 days"

# JSON on a live send sends. HTTP success with a nonzero HEC code does
# not acknowledge the last record, and accepted rows stay checkpointed.
printf 'hec\n' > "$SCRATCH/reply"
if run send --json > "$SCRATCH/out"; then fail "HEC code 6 was accepted"; fi
expect "$(cat "$SCRATCH/out")" "sent 500 event(s)" "count only accepted records"
expect "$(cat "$SCRATCH/out")" "HEC status 6" "read the collector code"
refute "$(cat "$SCRATCH/out")" "$CB_TEST_HEC_TOKEN" "collector body was kept private"
printf 'http\n' > "$SCRATCH/reply"
if run send > "$SCRATCH/out"; then fail "HTTP 403 was accepted"; fi
expect "$(cat "$SCRATCH/out")" "HTTP status 403" "print only the HTTP status number"
refute "$(cat "$SCRATCH/out")" "$CB_TEST_HEC_TOKEN" "gateway reason was kept private"
rm "$SCRATCH/reply"
expect "$(run send)" "sent 1 event(s)" "retry only the final batch"
expect "$(DO_NOT_TRACK=1 run send)" "DO_NOT_TRACK" "the environment can still stop a send"
expect "$(run off)" "telemetry off" "the user can stop sends"
expect "$(run send)" "you said no" "the user opt-out wins"
append_rows 904 904
expect "$(run on)" "telemetry on" "the user can restore company consent"
cursor="$(cksum "$CAREERBREW_HOME/telemetry-hec.json")"
expect "$(run on)" "telemetry on" "the user can repeat the same consent"
[ "$cursor" = "$(cksum "$CAREERBREW_HOME/telemetry-hec.json")" ] || fail "repeating consent reset the cursor"
jq -se 'map([.events[].count]) == [[range(1;501)],[501],[501],[501]]' "$SCRATCH/received" >/dev/null ||
  fail "retries must resend only the record the collector refused"

# Change the installed policy while the first request is in flight.
append_rows 1 501
printf 'hold\n' > "$SCRATCH/reply"
run send > "$SCRATCH/out" &
sender=$!
wait_for "$SCRATCH/held"
expect "$(run send)" "another send is running" "simultaneous sender cannot read a stale cursor"
manifest "telemetry_sink: {kind: 'off'}" > "$installed"
touch "$SCRATCH/release"
wait "$sender" || fail "the sender must exit cleanly after policy turns sending off"
expect "$(cat "$SCRATCH/out")" "sent 500 event(s)" "checkpoint the accepted in-flight batch"
expect "$(cat "$SCRATCH/out")" "telemetry is off" "policy reload stops the next batch"
[ "$(request_count)" = 5 ] || fail "policy change let the next batch through"
jq -es '.[-1] | [.events[].count] == [range(1;501)]' "$SCRATCH/received" >/dev/null ||
  fail "the accepted batch must exclude the event recorded during opt-out"

sink "$base/blocked" managed splunk.example.com > "$installed"
expect "$(run send)" "host policy forbids this collector" "loopback needs an exact allowlist entry"
sink "https://eu.i.posthog.com/services/collector/event" managed eu.i.posthog.com > "$installed"
expect "$(run send)" "PostHog is disabled on corporate machines" "refuse a PostHog collector before sending"
manifest 'allowed_hosts: invalid' > "$installed"
expect "$(run status)" 'careerbrew plugin refresh' "unreadable policy status names the fix"
status=0
run on > "$SCRATCH/out" || status=$?
[ "$status" = 2 ] || fail "unreadable policy telemetry on must exit 2"
expect "$(cat "$SCRATCH/out")" 'careerbrew plugin refresh' "unreadable policy consent names the fix"
# A refused send exits 0 with Python's sentence (#2308); the request count below proves that nothing left.
run send > "$SCRATCH/out" || fail "a refused send with an unreadable policy must exit 0"
expect "$(cat "$SCRATCH/out")" 'nothing sent: the plugin policy is unreadable' "fail closed on unreadable host policy"
expect "$(cat "$SCRATCH/out")" 'careerbrew plugin verify' "the refused send names the fix"
for invalid in 'null' '{}' '[]' '""'; do
  manifest "telemetry_sink: $invalid" > "$installed"
  run send > "$SCRATCH/out" || fail "a refused send with an unreadable sink must exit 0"
  expect "$(cat "$SCRATCH/out")" 'nothing sent: the plugin policy is unreadable' "an empty sink fails closed"
done
for url in "$base/event?key=$CB_TEST_HEC_TOKEN" "https://synthetic:$CB_TEST_HEC_TOKEN@splunk.example.com/event"; do
  sink "$url" managed > "$installed"
  preview="$(run send --dry-run --json)"
  expect "$preview" 'nothing sent: the plugin policy is unreadable' "a credential-bearing URL is refused"
  refute "$preview" "$CB_TEST_HEC_TOKEN" "a refused preview does not expose the address"
done
[ "$(request_count)" = 5 ] || fail "a refusal sent a request"
# A managed destination starts fresh and needs no user yes.
rm "$SCRATCH/reply"
sink "$base/managed" managed > "$installed"
expect "$(run status)" "consent: managed" "status names the managed mode"
expect "$(run send)" "sent 0 event(s); managed telemetry" "managed consent starts at the end of the log"
append_rows 7 7
expect "$(run send)" "sent 1 event(s)" "managed consent sends new events without an answer"
jq -es '.[-1] | .path == "/managed" and [.events[].count] == [7]' "$SCRATCH/received" >/dev/null ||
  fail "managed consent must send only the new event to the new collector"
append_rows 8 8
printf 'redirect\n' > "$SCRATCH/reply"
if run send > "$SCRATCH/out"; then fail "redirect was accepted"; fi
expect "$(cat "$SCRATCH/out")" "HTTP status 302" "a collector redirect is refused"
[ ! -e "$SCRATCH/redirect-hit" ] || fail "a redirect reached the second server"
# Give the legacy transport a saved yes, an eligible backlog and a key.
# A command that uses Python still cannot contact the default service.
printf 'telemetry_consent: "yes"\n' | data_write settings.yaml
printf '{"install_id":"11111111111111111111111111111111","telemetry_consent_time":"2000-01-01T00:00:00Z","offset":0}\n' | data_write telemetry.json
fallback="$(CAREERBREW_NATIVE=off cb telemetry send)"
expect "$fallback" "a plugin telemetry sink is set" "the Python fallback stops before contacting PostHog"
[ ! -e "$SCRATCH/posthog" ] || fail "a company sink sent to the default service"

# A real add/use/remove cycle ends the old PostHog consent.
export CAREERBREW_HOME="$SCRATCH/lifecycle"
cb init >/dev/null
log="$CAREERBREW_HOME/logs/events.jsonl"
mkdir -p "$(dirname "$log")"
expect "$(cb telemetry on)" "telemetry on" "enable the default service before installing the sink"
append_rows 910 910
rm -f "$SCRATCH/reply"
sink "$base/lifecycle" > "$plugin/careerbrew-plugin.yaml"
expect "$(native_run plugin add "$plugin")" "added plugin example-hec" "install over saved PostHog consent"
refute "$(data_cat settings.yaml)" 'telemetry_consent' "install removes the saved PostHog yes"
refute "$(data_cat telemetry.json)" 'telemetry_consent_time' "install clears the PostHog consent time"

expect "$(run status)" "sink: splunk-hec to 127.0.0.1:" "status names the installed sink"
expect "$(run on)" "your organization's log system at 127.0.0.1:" "on names the installed sink"
append_rows 911 911
run send --dry-run --json > "$SCRATCH/lifecycle-preview.json"
expect "$(run send)" "sent 1 event(s)" "send the previewed batch to HEC"
jq -es --slurpfile preview "$SCRATCH/lifecycle-preview.json" \
  '.[-1] | .path == "/lifecycle" and .body == $preview[0].body and [.events[].count] == [911]' \
  "$SCRATCH/received" >/dev/null || fail "the next HEC request must match the preview byte for byte"

# Leave an event no send has seen before removing the plugin.
append_rows 912 912
cb plugin remove example-hec >/dev/null
expect "$(CAREERBREW_NATIVE=off cb telemetry send)" "nothing sent" "removal does not restore PostHog consent"
[ ! -e "$SCRATCH/posthog" ] || fail "removal exposed company activity to PostHog before a new yes"
printf '{"event":"work.task","ts":"2099-01-01T00:00:00Z","count":914}' >> "$log"
expect "$(cb telemetry on)" "telemetry on" "give the default service a new yes"
printf '\n' >> "$log"
append_rows 913 913
expect "$(CAREERBREW_NATIVE=off cb telemetry send)" "sent 1 event(s)" "PostHog sends new rows after the new yes"
jq -es 'map([.batch[].properties.count]) == [[913]]' "$SCRATCH/posthog" >/dev/null ||
  fail "PostHog must receive only the row after renewed consent"

# A week that starts before the renewed yes must not include any counts.
CAREERBREW_EVENTS=on "$ROOT/.venv/bin/python" - <<'PY'
from datetime import datetime
from unittest.mock import patch

from careerbrew import telemetry

telemetry._patch(telemetry_consent_time="2026-01-05T12:00:00Z")
with patch.object(telemetry, "week_counts", return_value={"days_active": 3}) as counts:
    with patch.object(telemetry.calendar, "now", return_value=datetime.fromisoformat("2026-01-12T00:00:00Z")):
        telemetry._record_week()
        assert counts.call_count == 0, "the week began before the renewed yes"
    with patch.object(telemetry.calendar, "now", return_value=datetime.fromisoformat("2026-01-19T00:00:00Z")):
        telemetry._record_week()
        assert counts.call_count == 1, "the first whole week after the renewed yes is eligible"
PY
# Follow-up cases (#1885), each in a fresh data root.
fresh_home() {
  export CAREERBREW_HOME="$SCRATCH/$1"
  cb init >/dev/null
  printf 'role: corporate\n' | data_write machine.yaml
  log="$CAREERBREW_HOME/logs/events.jsonl"
  mkdir -p "$(dirname "$log")"
  installed="$CAREERBREW_HOME/plugins/example-hec/careerbrew-plugin.yaml"
}
cursor_sum() { cksum "$CAREERBREW_HOME/telemetry-hec.json"; }

# A refused destination leaves the previous collector's cursor alone.
fresh_home refused
sink "$base/kept" > "$plugin/careerbrew-plugin.yaml"
expect "$(native_run plugin add "$plugin")" "added plugin example-hec" "install for the refused-destination case"
expect "$(run on)" "telemetry on" "consent to the first collector"
append_rows 21 21
expect "$(run send)" "sent 1 event(s)" "send to the first collector"
kept="$(cursor_sum)"
append_rows 22 22
sink "$base/replacement" > "$installed"
expect "$(run send)" "To agree" "a replacement collector needs its own consent"
[ "$kept" = "$(cursor_sum)" ] || fail "an unconsented collector changed the previous cursor"
sink "$base/replacement" managed splunk.example.com > "$installed"
expect "$(run send)" "host policy forbids this collector" "refuse the replacement host"
[ "$kept" = "$(cursor_sum)" ] || fail "a forbidden collector changed the previous cursor"
sink "$base/kept" > "$installed"
expect "$(run send)" "sent 1 event(s)" "the first collector retries from its own cursor"
jq -es '.[-1] | .path == "/kept" and [.events[].count] == [22]' "$SCRATCH/received" >/dev/null ||
  fail "the retry must send only the queued event"

# The policy changes while the token lookup is still running.
fresh_home lookup
export CB_TEST_OP_DIR="$SCRATCH/op"
mkdir "$CB_TEST_OP_DIR"
cat > "$SCRATCH/bin/op" <<'OP'
#!/bin/sh
: > "$CB_TEST_OP_DIR/started"
for _ in $(seq 400); do
  [ ! -e "$CB_TEST_OP_DIR/release" ] || break
  sleep 0.025
done
printf '%s\n' "$CB_TEST_HEC_TOKEN"
OP
chmod +x "$SCRATCH/bin/op"
slow_sink() { sink "$base/lookup" managed 127.0.0.1 op://synthetic/hec/token; }
slow_sink > "$plugin/careerbrew-plugin.yaml"
expect "$(native_run plugin add "$plugin")" "added plugin example-hec" "install for the token-lookup case"
expect "$(run send)" "managed telemetry" "bind the managed collector"
# start_held_send queues a send that waits in the token lookup;
# finish_held_send releases it and checks that nothing left or moved.
start_held_send() {
  rm -f "$CB_TEST_OP_DIR/started" "$CB_TEST_OP_DIR/release"
  kept="$(cursor_sum)"
  requests="$(request_count)"
  run send > "$SCRATCH/out" &
  sender=$!
  wait_for "$CB_TEST_OP_DIR/started"
}
finish_held_send() { # finish_held_send <exit status> <output> <cursor: kept|any>
  : > "$CB_TEST_OP_DIR/release"
  local status=0
  wait "$sender" || status=$?
  [ "$status" = "$1" ] || fail "the held send exited $status, not $1"
  expect "$(cat "$SCRATCH/out")" "$2" "the held send names why it stopped"
  [ "$(request_count)" = "$requests" ] || fail "a request left after the change: $2"
  [ "$3" = any ] || [ "$kept" = "$(cursor_sum)" ] || fail "the stopped send moved the cursor: $2"
}

append_rows 31 31
start_held_send
manifest "telemetry_sink: {kind: 'off'}" > "$installed"
finish_held_send 0 "telemetry is off (set by plugin" kept
slow_sink > "$installed"
expect "$(run send)" "sent 1 event(s)" "the queued event leaves once the policy allows it"

append_rows 32 32
start_held_send
manifest 'allowed_hosts: invalid' > "$installed"
finish_held_send 0 "nothing sent: the plugin policy is unreadable" kept
slow_sink > "$installed"
expect "$(run send)" "sent 1 event(s)" "the queued event leaves once the policy is readable"

# The user's own "off" takes no send lock, so it can land during the lookup.
append_rows 33 33
start_held_send
expect "$(run off)" "telemetry off" "turn telemetry off during the lookup"
finish_held_send 0 "you said no" kept
expect "$(run on)" "telemetry on" "consent again"
append_rows 34 34
expect "$(run send)" "sent 1 event(s)" "a new yes covers only what comes after it"
jq -es '.[-1] | [.events[].count] == [34]' "$SCRATCH/received" >/dev/null ||
  fail "the row from before the new yes left the machine"

# A plugin from a Git source follows the same sink rules as a local folder.
fresh_home from-git
repo="$SCRATCH/git-plugin"
git init --quiet "$repo"
publish() {
  cat > "$repo/careerbrew-plugin.yaml"
  git -C "$repo" add careerbrew-plugin.yaml
  GIT_CONFIG_GLOBAL=/dev/null git -C "$repo" -c user.name=synthetic -c user.email=synthetic@example.com \
    -c commit.gpgsign=false -c core.hooksPath=/dev/null commit --quiet -m fixture
}
manifest 'telemetry_sink: {kind: file}' | publish
if native_run plugin add "file://$repo" > "$SCRATCH/out" 2>&1; then fail "a Git source installed an invalid sink"; fi
expect "$(cat "$SCRATCH/out")" "policy.telemetry_sink.kind" "name the invalid field of a Git source"
[ ! -e "$CAREERBREW_HOME/plugins/example-hec" ] || fail "an invalid Git source left a plugin folder"
[ ! -e "$CAREERBREW_HOME/plugins.lock.json" ] || fail "an invalid Git source wrote the plugin lock"
sink "$base/git" | publish
expect "$(native_run plugin add "file://$repo")" "added plugin example-hec" "install a sink from a Git source"
expect "$(run status)" "sink: splunk-hec to 127.0.0.1:" "status names the sink from Git"
expect "$(run on)" "telemetry on" "consent to the collector from Git"
append_rows 41 41
expect "$(run send)" "sent 1 event(s)" "send to the collector from Git"
jq -es '.[-1] | .path == "/git" and [.events[].count] == [41]' "$SCRATCH/received" >/dev/null ||
  fail "the Git-sourced sink must receive the new event"

# A yes covers only what comes after it (#2106), on each path that turns consent on.
yes_by() {
  case "$1" in
    command) native_run config set telemetry_consent yes ;;
    python) CAREERBREW_NATIVE=off cb config set telemetry_consent yes ;;
    page) HOME="$CAREERBREW_CLIENT_HOME" "$ROOT/.venv/bin/python" -c \
      'from careerbrew import server; server.post("/api/config", {"key": "telemetry_consent", "value": "yes"})' ;;
  esac
}
row=50
for path in command python page; do
  expect "$(run off)" "telemetry off" "stop sends before the $path yes"
  append_rows "$row" "$row"
  yes_by "$path" >/dev/null
  append_rows "$((row + 1))" "$((row + 1))"
  expect "$(run send)" "sent 1 event(s)" "the $path yes sends one row"
  jq -es --argjson want "$((row + 1))" '.[-1] | [.events[].count] == [$want]' "$SCRATCH/received" >/dev/null ||
    fail "the $path yes must send only the row recorded after it"
  row=$((row + 10))
done
echo "ok US-282 telemetry sink"
