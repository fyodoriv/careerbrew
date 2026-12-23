#!/usr/bin/env bash
# US-282 (issue #282, sink 1 of 2): a company plugin sends the same allowlisted
# usage counts to its own log system (Splunk HEC or a file) instead of PostHog.
# Synthetic fixtures only: the collector is a local fake, the token is a canary
# env value, and no PostHog fake ever receives a request.
source "$(dirname "$0")/lib.sh"
cb init >/dev/null
unset CI DO_NOT_TRACK CAREERBREW_TELEMETRY  # this story tests the off switches itself
unset CAREERBREW_TELEMETRY_URL  # set below, after lib.sh's dead default

# The sink delivery runs in careerbrew-native (telemetry.send is a native route,
# and the Python transport delegates to it): build the binary like US-111 does.
command -v cargo >/dev/null || fail "cargo is needed to build careerbrew-native (scripts/setup.sh installs the Rust toolchain)"
native="$ROOT/target/release/careerbrew-native"
if [ ! -x "$native" ]; then
  (cd "$ROOT" && cargo build --release --quiet --locked -p careerbrew-cli) || fail "careerbrew-native did not build"
fi

# A fake HEC collector records each request head and body; the /batch/ path is a
# second fake standing in for PostHog, which must receive zero requests.
PORT_FILE="$SCRATCH/port" BODIES="$SCRATCH/bodies.jsonl" AUTH="$SCRATCH/auth.txt"
POSTHOG_BODIES="$SCRATCH/posthog-bodies.jsonl"
"$ROOT/.venv/bin/python" -I - "$PORT_FILE" "$BODIES" "$AUTH" "$POSTHOG_BODIES" <<'PY' &
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

port_file, bodies, auth, posthog = sys.argv[1:5]

class H(BaseHTTPRequestHandler):
    def do_POST(self):  # noqa: N802
        body = self.rfile.read(int(self.headers["Content-Length"])).decode()
        if self.path.endswith("/batch/"):  # the PostHog fake: never written by this story
            with open(posthog, "a") as fh:
                fh.write(body + "\n")
        else:
            with open(bodies, "a") as fh:
                fh.write(body + "\n")
            with open(auth, "a") as fh:
                fh.write(str(self.headers.get("Authorization")) + "\n")
        self.send_response(200)
        self.end_headers()

    def log_message(self, *a):
        pass

srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
open(port_file, "w").write(str(srv.server_address[1]))
srv.serve_forever()
PY
FAKE=$!
trap 'kill $FAKE 2>/dev/null; rm -rf "$SCRATCH"' EXIT
for _ in $(seq 50); do [ -s "$PORT_FILE" ] && break; sleep 0.1; done
: > "$BODIES"
: > "$AUTH"
export CAREERBREW_TELEMETRY_URL="http://127.0.0.1:$(cat "$PORT_FILE")/batch/"  # the PostHog fake: a sink must replace it
fake="syntheticE2Ekey"  # a made-up value of the key shape, never a real key
export CAREERBREW_POSTHOG_KEY="phc_$fake"

canary="cb-hec-canary-7q9f"
export CB_TEST_HEC_TOKEN="$canary"  # the plugin references the token; only the collector may receive it

# The corporate plugin names a Splunk HEC sink. http is allowed only for loopback.
expect "$(cb telemetry status)" "not answered yet" "no sink before the plugin"
cp -R "$FIX/plugin-acme" "$SCRATCH/plugin-acme"
sed "s|policy:|policy:\n  telemetry_sink: {kind: 'splunk-hec', url: 'http://127.0.0.1:$(cat "$PORT_FILE")/services/collector/event', token: 'env:CB_TEST_HEC_TOKEN', consent: managed}|" "$FIX/plugin-acme/careerbrew-plugin.yaml" > "$SCRATCH/plugin-acme/careerbrew-plugin.yaml"
expect "$(cb plugin add "$SCRATCH/plugin-acme")" "added plugin acme" "install with a sink"
# The URL override sends status to the Python fallback; without it the native status
# names the sink (the fallback answer is checked below under the file sink).
expect "$(unset CAREERBREW_TELEMETRY_URL; cb telemetry status)" "sink: splunk-hec to 127.0.0.1:$(cat "$PORT_FILE")" "status names the sink kind and destination"
expect "$(unset CAREERBREW_TELEMETRY_URL; cb telemetry status)" "set by plugin acme" "status names the plugin"
expect "$(unset CAREERBREW_TELEMETRY_URL; cb telemetry status)" "consent: managed" "managed consent shows"
refute "$(cb telemetry status)" "$canary" "privacy: the status never prints the token"
# Managed means the company decided: sends are on without a user yes. (The
# install and status runs already queued their own telemetry events, so the
# first send may deliver them; every check below compares collector deltas.)
before="$(wc -l <"$BODIES" | tr -d ' ')"
expect "$(cb telemetry send)" "sent " "managed sink sends without a question"
# Events after the sink started: an automatic send may flush earlier events at
# most once a day; what is still queued goes to the dry run, then the send.
cb work task "Plan $CANARY_EMPLOYER rollout" --hours 1 >/dev/null
cb work task "Track $CANARY_EMPLOYER rollout" --hours 1 >/dev/null
dry_before="$(wc -l <"$BODIES" | tr -d ' ')"
dry="$(cb telemetry send --dry-run)"
expect "$dry" '"sourcetype":"careerbrew:event"' "the dry run prints the exact HEC body"
expect "$dry" '"host":"careerbrew"' "the HEC envelope names careerbrew as host and source"
expect "$dry" '"source":"careerbrew"' "the HEC envelope names careerbrew as host and source"
refute "$dry" "$canary" "privacy: the dry run never prints the token"
refute "$dry" "$CANARY_EMPLOYER" "privacy: no business content in the body"
after_dry="$(wc -l <"$BODIES" | tr -d ' ')"
[ "$after_dry" = "$dry_before" ] || fail "a dry run sends nothing"
expect "$(cb telemetry send)" "sent " "send delivers to the collector"
after_send="$(wc -l <"$BODIES" | tr -d ' ')"
[ "$after_send" -gt "$dry_before" ] || fail "the send delivered nothing"
"$ROOT/.venv/bin/python" -I - "$BODIES" "$dry_before" "$dry" "$canary" <<'PY' || fail "the collector body does not match the documented HEC shape"
import json
import sys

bodies, before, dry, canary = sys.argv[1:5]
lines = [line for line in open(bodies).read().splitlines() if line.strip()][int(before):]
assert lines, "no body recorded"
dry_lines = [line for line in dry.splitlines() if line.startswith('{"event"')]
assert lines[: len(dry_lines)] == dry_lines, "the delivered batch does not start with the dry-run batch"
# The one extra event is the dry-run command's own cli.run row, appended after
# the dry run computed its queue.
assert len(lines) == len(dry_lines) + 1, f"unexpected delivered batch: {lines} vs {dry_lines}"
assert '"command":"telemetry.send"' in lines[-1]
for line in lines:
    record = json.loads(line)
    assert set(record) == {"time", "host", "source", "sourcetype", "event"}, f"envelope keys: {sorted(record)}"
    assert record["host"] == "careerbrew" and record["source"] == "careerbrew"
    assert record["sourcetype"] == "careerbrew:event"
    assert "index" not in record, "index only when the plugin sets one"
    assert isinstance(record["time"], int) and record["time"] > 0
    event = record["event"]
    assert canary not in json.dumps(event), "the token never reaches a body"
    assert "install_id" in event
# The work.task event the story just emitted is in the delivered batch.
assert any('"command":"work.task"' in line for line in lines), "the delivered batch holds the story's event"
PY
# The token crossed the machine only in the Authorization header, to loopback.
expect "$(cat "$AUTH")" "Splunk $canary" "the collector got the Splunk header"
refute "$(cat "$BODIES")" "$canary" "privacy: the token is never in an event body"
refute "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" "$canary" "privacy: the token is never in the event log"
refute "$(cb telemetry status)$(cb telemetry send --dry-run)" "$canary" "privacy: the token is never printed"
[ ! -s "$POSTHOG_BODIES" ] || fail "zero requests reached the PostHog fake with a plugin sink set"
# A send always drains what its predecessors queued; the cursor moved (the
# byte-for-byte compare above) keeps any event from being delivered twice.
expect "$(cb telemetry send)" "sent " "a later send drains its predecessors' rows"
# DO_NOT_TRACK always wins, even over a managed sink.
expect "$(DO_NOT_TRACK=1 cb telemetry send)" "DO_NOT_TRACK is set" "DO_NOT_TRACK stops a plugin sink"
# The user's off still turns it off; on again restores it.
expect "$(cb telemetry off)" "telemetry off" "telemetry off"
expect "$(cb telemetry send)" "you said no" "a user no stops a managed sink"
expect "$(cb telemetry status)" "consent: no" "status shows the user answer"
expect "$(cb telemetry on)" "telemetry on" "telemetry on again"
# Refusal cases: a literal token and plain http to a non-loopback host refuse the
# install with the field named; the canary never appears in the refusal.
cb plugin remove acme >/dev/null
cp -R "$FIX/plugin-acme" "$SCRATCH/plugin-bad-token"
sed "s|policy:|policy:\n  telemetry_sink: {kind: 'splunk-hec', url: 'http://127.0.0.1:8088/services/collector/event', token: '$canary'}|" "$FIX/plugin-acme/careerbrew-plugin.yaml" > "$SCRATCH/plugin-bad-token/careerbrew-plugin.yaml"
out="$(cb plugin add "$SCRATCH/plugin-bad-token" 2>&1)" && fail "a literal token installed"
expect "$out" "policy.telemetry_sink" "a literal token refuses the install"
refute "$out" "$canary" "privacy: the refusal never echoes the token"
cp -R "$FIX/plugin-acme" "$SCRATCH/plugin-bad-url"
sed "s|policy:|policy:\n  telemetry_sink: {kind: 'splunk-hec', url: 'http://splunk.example.com:8088/services/collector/event', token: 'env:CB_TEST_HEC_TOKEN'}|" "$FIX/plugin-acme/careerbrew-plugin.yaml" > "$SCRATCH/plugin-bad-url/careerbrew-plugin.yaml"
out="$(cb plugin add "$SCRATCH/plugin-bad-url" 2>&1)" && fail "plain http to a non-loopback host installed"
expect "$out" "policy.telemetry_sink" "http outside loopback refuses the install"
# A file sink: one JSON line per event, and only one sink ever receives it.
cp -R "$FIX/plugin-acme" "$SCRATCH/plugin-file"
sed "s|policy:|policy:\n  telemetry_sink: {kind: 'file', path: '$SCRATCH/org-a.jsonl', consent: managed}|" "$FIX/plugin-acme/careerbrew-plugin.yaml" > "$SCRATCH/plugin-file/careerbrew-plugin.yaml"
cb plugin add "$SCRATCH/plugin-file" >/dev/null
cb work task "Write $CANARY_EMPLOYER notes" --hours 1 >/dev/null
expect "$(cb telemetry status)" "a plugin telemetry sink is set" "the Python fallback status names the sink guard"
expect "$(cb telemetry send)" "sent " "one file sink delivers"
grep -q '"command":"work.task"' "$SCRATCH/org-a.jsonl" || fail "the file sink wrote the allowlisted event object"
refute "$(cat "$SCRATCH/org-a.jsonl")" "$CANARY_EMPLOYER" "privacy: no business content in the file"
# Two different sinks: every send refuses and says so; the file stops growing.
# The CLI routes every sink install through the native program, so the second
# sink plugin is seeded the way a restored backup would place it: the folder and
# a lock row (no provides: it must coexist with the file-sink plugin ids).
lines_before="$(wc -l <"$SCRATCH/org-a.jsonl")"
mkdir -p "$CAREERBREW_HOME/plugins/acme-hec"
sed "s|name: acme|name: acme-hec|; s|policy:|policy:\n  telemetry_sink: {kind: 'splunk-hec', url: 'http://127.0.0.1:8088/services/collector/event', token: 'env:CB_TEST_HEC_TOKEN'}|; /^provides:/,/^sensitive_terms/d" "$FIX/plugin-acme/careerbrew-plugin.yaml" > "$CAREERBREW_HOME/plugins/acme-hec/careerbrew-plugin.yaml"
data_cat plugins.lock.json | "$ROOT/.venv/bin/python" -c '
import json
import sys

lock = json.load(sys.stdin)
row = dict(lock["plugins"].get("acme") or {"origin": "synthetic", "tree_sha256": "synthetic"})
lock["plugins"]["acme-hec"] = row
json.dump(lock, sys.stdout)
' | data_write plugins.lock.json
expect "$(cb telemetry send)" "set different telemetry sinks; refuse both" "two different sinks refuse both"
[ "$(wc -l <"$SCRATCH/org-a.jsonl")" = "$lines_before" ] || fail "a refused send wrote nothing"
cb plugin remove acme-hec >/dev/null
cb plugin remove acme >/dev/null
# kind: off turns every send off, by plugin name.
cp -R "$FIX/plugin-acme" "$SCRATCH/plugin-off"
sed "s|policy:|policy:\n  telemetry_sink: {kind: 'off'}|" "$FIX/plugin-acme/careerbrew-plugin.yaml" > "$SCRATCH/plugin-off/careerbrew-plugin.yaml"
cb plugin add "$SCRATCH/plugin-off" >/dev/null
expect "$(cb telemetry send)" "telemetry is off (plugin acme turned every send off)" "kind off turns every send off"
# Once every sink plugin is gone the saved yes reopens the default service (the
# zero-requests-while-a-sink-is-set rule is checked above); whatever reached the
# PostHog fake carries no business content and no canary.
refute "$(cat "$POSTHOG_BODIES" 2>/dev/null || true)" "$CANARY_EMPLOYER" "no business content reached PostHog"
refute "$(cat "$POSTHOG_BODIES" 2>/dev/null || true)" "$canary" "the canary never reached PostHog"
echo "ok US-282 telemetry sink"
