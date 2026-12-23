"""US-282 company telemetry sink: a plugin sends the same allowlisted events to its
own log system (Splunk HEC or a file) instead of PostHog. Synthetic fixtures only;
the exact-body delivery proof against a fake collector lives in the Rust sink tests
(`crates/reports/src/sink/tests.rs`) and the e2e story (`tests/e2e/us-282-telemetry-sink.sh`).
"""

from __future__ import annotations

import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

from careerbrew import plugins, telemetry

CANARY_TOKEN = "CANARY-HEC-TOKEN-7Q9F"
HEC_URL = "http://127.0.0.1:8088/services/collector/event"
HTTPS_HEC_URL = "https://splunk.example.com:8088/services/collector/event"

FACTS = {"symlinks": [], "provides": {}, "live": {}, "terms_inside": True, "telemetry_sink": {"cloud_synced": ""}}


def _manifest(sink: dict) -> dict:
    return {"name": "acme", "version": "1.0.0", "policy": {"allowed_hosts": ["local"], "telemetry_sink": sink}}


def _installed(*sinks: dict) -> list[dict]:
    return [{"name": f"sink{i}", "manifest": {"name": f"sink{i}", "policy": {"telemetry_sink": sink}}} for i, sink in enumerate(sinks)]


def _patch_installed(monkeypatch, *sinks: dict) -> None:
    rows = _installed(*sinks)
    monkeypatch.setattr(telemetry.plugins, "installed", lambda *args, **kwargs: rows)


def _switches_off(monkeypatch):
    for name in ("DO_NOT_TRACK", "CI", "CAREERBREW_TELEMETRY"):
        monkeypatch.delenv(name, raising=False)


class FakeHec:
    """A local fake collector that records each request body and header."""

    def __init__(self):
        self.requests: list[dict] = []
        fake = self

        class H(BaseHTTPRequestHandler):
            def do_POST(self):  # noqa: N802
                fake.requests.append({"auth": self.headers.get("Authorization"), "body": self.rfile.read(int(self.headers["Content-Length"])).decode()})
                self.send_response(200)
                self.end_headers()

            def log_message(self, *a):
                pass

        self.srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
        import threading

        threading.Thread(target=self.srv.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.srv.server_address[1]}/services/collector/event"


@pytest.mark.parametrize(
    ("sink", "message"),
    [
        ({"kind": "relay"}, "policy.telemetry_sink.kind must be one of posthog, splunk-hec, file or off"),
        ({"kind": "splunk-hec", "url": HTTPS_HEC_URL}, "policy.telemetry_sink.token is required for splunk-hec"),
        ({"kind": "splunk-hec", "token": "env:CB_HEC"}, "policy.telemetry_sink.url is required for splunk-hec"),
        ({"kind": "splunk-hec", "url": "http://splunk.example.com/x", "token": "env:CB_HEC"}, "policy.telemetry_sink.url must use https (plain http only for 127.0.0.1, localhost or ::1)"),
        ({"kind": "splunk-hec", "url": "not a url", "token": "env:CB_HEC"}, "policy.telemetry_sink.url must be an http(s) URL"),
        ({"kind": "file"}, "policy.telemetry_sink.path is required for file"),
        ({"kind": "file", "path": "relative/x.jsonl"}, "policy.telemetry_sink.path must be absolute or start with ~"),
        ({"kind": "posthog", "url": HTTPS_HEC_URL}, "policy.telemetry_sink.url is allowed only for splunk-hec or file"),
        ({"kind": "off", "path": "/var/log/x.jsonl"}, "policy.telemetry_sink.path is allowed only for splunk-hec or file"),
        ({"kind": "posthog", "consent": "managed"}, "policy.telemetry_sink.consent managed is allowed only for splunk-hec or file"),
        ({"kind": "off", "error_logs": True}, "policy.telemetry_sink.error_logs true is allowed only for splunk-hec or file"),
        ({"kind": "file", "path": "/var/log/x.jsonl", "relay": "x"}, "policy.telemetry_sink.relay is not a known field"),
        ({"kind": "file", "path": "/var/log/x.jsonl", "consent": "always"}, "policy.telemetry_sink.consent must be ask or managed"),
        ({"kind": "file", "path": "/var/log/x.jsonl", "error_logs": "yes"}, "policy.telemetry_sink.error_logs must be true or false"),
        ("splunk-hec", "policy.telemetry_sink must be a mapping"),
    ],
)
def test_an_invalid_sink_block_refuses_the_install_naming_the_field(home, sink, message):
    with pytest.raises(plugins.PluginError) as err:
        plugins.validate_manifest_data(_manifest(sink), FACTS, "1.0.0", lambda steps, label: None)
    assert str(err.value) == message


def test_a_literal_token_refuses_the_install_and_the_message_holds_no_token(home):
    with pytest.raises(plugins.PluginError) as err:
        plugins.validate_manifest_data(_manifest({"kind": "splunk-hec", "url": HTTPS_HEC_URL, "token": CANARY_TOKEN}), FACTS, "1.0.0", lambda steps, label: None)
    assert "secret reference" in str(err.value)
    assert CANARY_TOKEN not in str(err.value)


def test_plain_http_to_loopback_and_secret_references_install(home):
    for url in (HEC_URL, "http://localhost:8088/services/collector/event", "http://[::1]:8088/services/collector/event"):
        sink = {"kind": "splunk-hec", "url": url, "token": "env:CB_HEC"}
        assert plugins.validate_manifest_data(_manifest(sink), FACTS, "1.0.0", lambda steps, label: None)["policy"]["telemetry_sink"] == sink
    for token in ("keychain:hec", "op://vault/item/field"):
        sink = {"kind": "splunk-hec", "url": HTTPS_HEC_URL, "token": token, "index": "main", "sourcetype": "careerbrew:custom"}
        assert plugins.validate_manifest_data(_manifest(sink), FACTS, "1.0.0", lambda steps, label: None)["policy"]["telemetry_sink"] == sink
    file_sink = {"kind": "file", "path": "~/logs/careerbrew.jsonl", "consent": "managed"}
    assert plugins.validate_manifest_data(_manifest(file_sink), FACTS, "1.0.0", lambda steps, label: None)["policy"]["telemetry_sink"] == file_sink


def test_a_file_sink_path_in_a_cloud_synced_folder_refuses(home, monkeypatch, tmp_path):
    dropbox = tmp_path / "Dropbox"
    dropbox.mkdir()
    monkeypatch.setattr("careerbrew.machine.cloud_synced", lambda path: "Dropbox" if "Dropbox" in str(path) else "")
    sink = {"kind": "file", "path": str(dropbox / "sink.jsonl")}
    with pytest.raises(plugins.PluginError) as err:
        plugins.validate_manifest_data(_manifest(sink), FACTS, "1.0.0", lambda steps, label: None)
    assert "cloud-synced folder (Dropbox)" in str(err.value)


def test_the_merge_defaults_to_posthog_and_one_sink_wins(home):
    assert plugins.merge_policy([], {})["telemetry_sink"] == {"kind": "posthog"}
    hec = {"kind": "splunk-hec", "url": HTTPS_HEC_URL, "token": "env:CB_HEC", "consent": "managed"}
    merged = plugins.merge_policy([m["manifest"] for m in _installed(hec)], {})
    assert merged["telemetry_sink"] == {**hec, "error_logs": False, "plugin": "sink0"}
    off = plugins.merge_policy([m["manifest"] for m in _installed(hec, {"kind": "off"})], {})
    assert off["telemetry_sink"] == {"kind": "off", "plugin": "sink1"}


def test_two_different_sinks_refuse_both_and_name_them(home):
    file_sink = {"kind": "file", "path": "/var/log/careerbrew.jsonl"}
    merged = plugins.merge_policy([m["manifest"] for m in _installed({"kind": "splunk-hec", "url": HTTPS_HEC_URL, "token": "env:CB_HEC"}, file_sink)], {})
    assert merged["telemetry_sink"]["kind"] == "conflict"
    assert merged["telemetry_sink"]["plugins"] == ["sink0", "sink1"]
    assert "refuse both" in merged["telemetry_sink"]["why"]


def test_the_same_sink_from_two_plugins_merges(home):
    file_sink = {"kind": "file", "path": "/var/log/careerbrew.jsonl"}
    merged = plugins.merge_policy([m["manifest"] for m in _installed(file_sink, dict(file_sink))], {})
    assert merged["telemetry_sink"]["kind"] == "file"
    assert merged["telemetry_sink"]["plugins"] == ["sink0", "sink1"]


def test_a_plugin_sink_replaces_posthog(home, monkeypatch):
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"kind": "file", "path": "/var/log/careerbrew.jsonl", "consent": "managed"})
    monkeypatch.setattr(telemetry, "_role", lambda: "corporate")
    assert telemetry.sink()["kind"] == "file"
    assert telemetry.blocked() == ""  # managed: the company decided, no question
    assert telemetry.enabled() == (True, "on")
    assert telemetry.consent() == "yes"
    status = telemetry.status()
    assert status["sink"]["destination"] == "/var/log/careerbrew.jsonl"


def test_ask_mode_keeps_the_user_question(home, monkeypatch):
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"kind": "splunk-hec", "url": HTTPS_HEC_URL, "token": "env:CB_HEC", "consent": "ask"})
    assert telemetry.blocked() == "not answered yet; turn on: careerbrew telemetry on"
    assert "your organization's log system at splunk.example.com:8088" in telemetry.question_text()
    monkeypatch.setattr(telemetry.config, "_file", lambda: {"telemetry_consent": "yes", "telemetry_consent_time": "2026-12-20T00:00:00Z"})
    assert telemetry.blocked() == ""


def test_telemetry_off_still_wins_over_managed(home, monkeypatch):
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"kind": "off"})
    assert telemetry.blocked() == "telemetry is off (plugin sink0 turned every send off)"
    _patch_installed(monkeypatch, {"kind": "splunk-hec", "url": HTTPS_HEC_URL, "token": "env:CB_HEC", "consent": "managed"})
    monkeypatch.setattr(telemetry.config, "_file", lambda: {"telemetry_consent": "no"})
    assert telemetry.blocked() == "you said no; turn on: careerbrew telemetry on"
    assert telemetry.send() == {"sent": 0, "status": "off", "why": "you said no; turn on: careerbrew telemetry on"}


def test_a_conflict_sends_nothing_and_says_so(home, monkeypatch):
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"kind": "file", "path": "/var/log/a.jsonl"}, {"kind": "file", "path": "/var/log/b.jsonl"})
    assert "refuse both" in telemetry.blocked()
    assert telemetry.send()["status"] == "off"


def test_a_telemetry_false_plugin_keeps_its_old_message_with_a_sink_set(home, monkeypatch):
    _switches_off(monkeypatch)
    rows = [
        {"manifest": {"policy": {"telemetry_sink": {"kind": "file", "path": "/var/log/careerbrew.jsonl", "consent": "managed"}}}},
        {"manifest": {"policy": {"telemetry": False}}},
    ]
    monkeypatch.setattr(telemetry.plugins, "installed", lambda *args, **kwargs: rows)
    assert telemetry.enabled() == (False, "a plugin policy forbids telemetry on this machine")


def test_with_a_sink_set_posthog_gets_zero_requests(home, monkeypatch, tmp_path):
    """The Python transport never posts to PostHog when a plugin sink is set:
    send() delegates to the native program, and with it missing the events
    stay queued."""
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"kind": "splunk-hec", "url": HTTPS_HEC_URL, "token": "env:CB_TEST_TOKEN", "consent": "managed"})
    monkeypatch.setenv("CB_TEST_TOKEN", CANARY_TOKEN)
    posts: list[dict] = []
    monkeypatch.setattr(telemetry, "_post", lambda payload, timeout=10: posts.append(payload))
    sent = []
    monkeypatch.setattr(telemetry, "_native_sink_send", lambda: sent.append(1) or (0, "sent 3 event(s)"))
    assert telemetry.send() == {"sent": 3, "status": "ok"}
    assert posts == []  # nothing reached the PostHog transport
    assert sent == [1]


def test_with_a_sink_set_and_no_native_program_the_events_stay_queued(home, monkeypatch, tmp_path, capsys):
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"kind": "splunk-hec", "url": HTTPS_HEC_URL, "token": "env:CB_TEST_TOKEN", "consent": "managed"})
    monkeypatch.setattr(telemetry, "_native_sink_send", lambda: None)
    result = telemetry.send()
    assert result["status"] == "off" and result["sent"] == 0
    assert "native program is not built" in result["why"]
    assert "stay queued" in result["why"]
    captured = capsys.readouterr()
    assert CANARY_TOKEN not in captured.out + captured.err
    dry = telemetry.dry_run()
    assert dry["would_send"] is False and dry["sink"] == "splunk-hec"


def test_the_canary_token_never_reaches_any_python_output(home, monkeypatch, tmp_path):
    _switches_off(monkeypatch)
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    _patch_installed(monkeypatch, {"kind": "splunk-hec", "url": HTTPS_HEC_URL, "token": "env:CB_TEST_TOKEN", "consent": "managed"})
    monkeypatch.setenv("CB_TEST_TOKEN", CANARY_TOKEN)
    from careerbrew import events

    events.emit("cli.run", command="start", story="us-282")
    text = json.dumps(telemetry.status()) + telemetry.brief() + json.dumps(telemetry.dry_run()) + Path(telemetry.events.log_path()).read_text()
    assert CANARY_TOKEN not in text


def test_a_canary_in_an_event_text_field_never_leaves(home, monkeypatch):
    _switches_off(monkeypatch)
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    from careerbrew import events

    events.emit("cli.run", command="start", story="us-282")
    events.emit("work.note", text=f"notes about {CANARY_TOKEN}")  # a content field the allowlist drops
    monkeypatch.setattr(telemetry, "_state", lambda: {"offset": 0, "telemetry_consent_time": "2026-12-20T00:00:00Z", "install_id": "x" * 32})
    items, _ = telemetry.pending()
    assert all(CANARY_TOKEN not in json.dumps(item) for item in items)


def test_failed_send_keeps_the_events_queued_and_never_fails_a_command(home, monkeypatch):
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"kind": "splunk-hec", "url": HTTPS_HEC_URL, "token": "env:CB_TEST_TOKEN", "consent": "managed"})
    monkeypatch.setattr(telemetry, "_native_sink_send", lambda: (1, "send failed (the telemetry sink did not accept the events (status 503)); the events stay queued for the next send"))
    result = telemetry.send()
    assert result["status"] == "fail"
    assert telemetry.send()["status"] == "fail"  # a failure never raises
