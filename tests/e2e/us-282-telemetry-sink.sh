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
  telemetry_sink: {kind: splunk-hec, url: '$1', token: 'env:CB_TEST_HEC_TOKEN', consent: ${2:-ask}}"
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
if run send > "$SCRATCH/out"; then fail "unreadable policy was accepted"; fi
expect "$(cat "$SCRATCH/out")" 'careerbrew plugin refresh' "fail closed on unreadable host policy"
for invalid in 'null' '{}' '[]' '""'; do
  manifest "telemetry_sink: $invalid" > "$installed"
  if run send > "$SCRATCH/out"; then fail "unreadable sink was accepted"; fi
  expect "$(cat "$SCRATCH/out")" 'careerbrew plugin refresh' "an empty sink fails closed"
done
for url in "$base/event?key=$CB_TEST_HEC_TOKEN" "https://synthetic:$CB_TEST_HEC_TOKEN@splunk.example.com/event"; do
  sink "$url" managed > "$installed"
  preview="$(run send --dry-run --json)"
  expect "$preview" 'careerbrew plugin refresh' "a credential-bearing URL is refused"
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
echo "ok US-282 telemetry sink"
