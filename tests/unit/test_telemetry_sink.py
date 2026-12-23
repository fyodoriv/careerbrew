"""US-282 company telemetry sink, Python side: one fail-closed guard.

A plugin's `policy.telemetry_sink` block installs and delivers only in the native
program. Python keeps exactly two duties: refuse a sink install that reaches the
Python path (naming the fix), and never send to PostHog — keeping the events
queued — while a sink is set, including for a sink block Python cannot read. The
validation, merge, and delivery live in Rust (`crates/setup`, `crates/reports`,
`crates/cbcli`); their tests do not repeat here.
"""

from __future__ import annotations

import json

import pytest

from careerbrew import plugins, telemetry

HEC_URL = "https://splunk.example.com:8088/services/collector/event"


def _installed(*policies: dict) -> list[dict]:
    return [{"name": f"sink{i}", "manifest": {"name": f"sink{i}", "policy": policy}} for i, policy in enumerate(policies)]


def _patch_installed(monkeypatch, *policies: dict) -> None:
    rows = _installed(*policies)
    monkeypatch.setattr(telemetry.plugins, "installed", lambda *args, **kwargs: rows)


def _switches_off(monkeypatch):
    for name in ("DO_NOT_TRACK", "CI", "CAREERBREW_TELEMETRY"):
        monkeypatch.delenv(name, raising=False)


def test_a_sink_block_refuses_the_python_install_path_naming_the_fix(home, monkeypatch, tmp_path, capsys):
    plugin = tmp_path / "plugin"
    plugin.mkdir()
    (plugin / "careerbrew-plugin.yaml").write_text(f"name: acme\nversion: 1.0.0\ndescription: Synthetic.\npolicy:\n  telemetry_sink: {{kind: 'file', path: {tmp_path}/out.jsonl, consent: managed}}\n")
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(tmp_path / "no-such-binary"))  # the Python path is forced
    from careerbrew.cli import main

    assert main(["plugin", "add", str(plugin)]) == 2
    out = capsys.readouterr().out
    assert "policy.telemetry_sink installs through the native program only" in out
    assert "scripts/build-native.sh" in out
    assert not (home / "plugins" / "acme").exists()  # refused before the first write
    from careerbrew import plugins as mod

    assert all(p["name"] != "acme" for p in mod.installed())


@pytest.mark.parametrize("block", ["{}", "''", "{kind: 'file', path: /var/log/cb.jsonl}"])
def test_a_sink_block_even_empty_refuses_the_install_and_copies_nothing(home, monkeypatch, tmp_path, block):
    plugin = tmp_path / "plugin"
    plugin.mkdir()
    (plugin / "careerbrew-plugin.yaml").write_text(f"name: acme\nversion: 1.0.0\ndescription: Synthetic.\npolicy:\n  telemetry_sink: {block}\n")
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(tmp_path / "no-such-binary"))  # the Python path is forced
    from careerbrew.cli import main

    assert main(["plugin", "add", str(plugin)]) == 2
    assert not (home / "plugins" / "acme").exists()  # no file stays behind in the plugins folder
    from careerbrew import plugins as mod

    assert all(p["name"] != "acme" for p in mod.installed())


def test_a_manifest_without_a_sink_still_installs_on_the_python_path(home, tmp_path):
    plugin = tmp_path / "plugin"
    plugin.mkdir()
    (plugin / "careerbrew-plugin.yaml").write_text("name: acme\nversion: 1.0.0\ndescription: Synthetic.\npolicy:\n  allowed_routes: [local]\n")
    from careerbrew.cli import main

    assert main(["plugin", "add", str(plugin)]) == 0
    assert (home / "plugins" / "acme").exists()


@pytest.mark.parametrize("kind", ["splunk-hec", "file", "off"])
def test_with_a_sink_set_python_never_sends_to_posthog(home, monkeypatch, kind):
    _switches_off(monkeypatch)
    block = {"kind": kind, "url": HEC_URL, "token": "env:CB_HEC"} if kind == "splunk-hec" else {"kind": kind, "path": "/var/log/cb.jsonl"}
    _patch_installed(monkeypatch, {"telemetry_sink": block})


def test_an_empty_sink_block_refuses_too(home, monkeypatch):
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"telemetry_sink": {}})
    posts: list[dict] = []
    monkeypatch.setattr(telemetry, "_post", lambda payload, timeout=10: posts.append(payload))
    assert "a plugin telemetry sink is set" in telemetry.blocked()
    assert telemetry.send()["status"] == "off"
    assert posts == []
    posts: list[dict] = []
    monkeypatch.setattr(telemetry, "_post", lambda payload, timeout=10: posts.append(payload))
    assert "a plugin telemetry sink is set" in telemetry.blocked()
    assert telemetry.enabled() == (False, telemetry.blocked())
    assert telemetry.send() == {"sent": 0, "status": "off", "why": telemetry.blocked()}
    assert posts == []  # zero requests reach the PostHog transport


def test_a_sink_block_python_cannot_read_fails_closed(home, monkeypatch):
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"telemetry_sink": ["not", "a", "mapping"]})
    assert "a plugin telemetry sink is set" in telemetry.blocked()


def test_an_unreadable_plugin_policy_fails_closed(home, monkeypatch):
    _switches_off(monkeypatch)

    def boom(*args, **kwargs):
        raise RuntimeError("damaged lock")

    monkeypatch.setattr(telemetry.plugins, "installed", boom)
    assert "unreadable" in telemetry.blocked()
    assert telemetry.send()["status"] == "off"


def test_an_explicit_posthog_sink_keeps_the_default_service(home, monkeypatch):
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"telemetry_sink": {"kind": "posthog"}})
    assert telemetry.blocked() in (
        "not answered yet; turn on: careerbrew telemetry on",
        "no key: set one with `careerbrew secret set posthog_key`",
    )


def test_a_telemetry_false_plugin_keeps_its_message_with_a_sink_set(home, monkeypatch):
    _switches_off(monkeypatch)
    _patch_installed(monkeypatch, {"telemetry": False}, {"telemetry_sink": {"kind": "file", "path": "/var/log/cb.jsonl"}})
    # The sink guard speaks first; the telemetry:false message stays for sink-less machines.
    assert "a plugin telemetry sink is set" in telemetry.enabled()[1]
    _patch_installed(monkeypatch, {"telemetry": False})
    assert telemetry.enabled() == (False, "a plugin policy forbids telemetry on this machine")


def test_the_guard_never_prints_a_token(home, monkeypatch, capsys):
    _switches_off(monkeypatch)
    canary = "CANARY-HEC-TOKEN-7Q9F"
    _patch_installed(monkeypatch, {"telemetry_sink": {"kind": "splunk-hec", "url": HEC_URL, "token": "env:CB_TEST_TOKEN"}})
    monkeypatch.setenv("CB_TEST_TOKEN", canary)
    from careerbrew import events

    events.emit("cli.run", command="start", story="us-282")
    text = json.dumps(telemetry.status()) + telemetry.brief() + json.dumps(telemetry.dry_run())
    text += capsys.readouterr().out + capsys.readouterr().err
    assert canary not in text


def test_events_stay_queued_while_the_sink_guard_refuses(home, monkeypatch):
    _switches_off(monkeypatch)
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    _patch_installed(monkeypatch, {"telemetry_sink": {"kind": "file", "path": "/var/log/cb.jsonl", "consent": "managed"}})
    from careerbrew import events

    events.emit("cli.run", command="start", story="us-282")
    monkeypatch.setattr(telemetry, "_state", lambda: {"offset": 0, "telemetry_consent_time": "2026-12-20T00:00:00Z", "install_id": "x" * 32})
    items, _ = telemetry.pending()
    assert len(items) == 1  # the event waits; the native program delivers it later
    assert telemetry.send()["sent"] == 0
    items, _ = telemetry.pending()
    assert len(items) == 1  # and still waits after the refused send


def test_the_guard_runs_again_before_each_batch(home, monkeypatch):
    """A sink can appear between batches: `_send_locked` re-checks before every
    batch — the first batch posts, the second is refused and stays queued."""
    _switches_off(monkeypatch)
    monkeypatch.setenv("CAREERBREW_POSTHOG_KEY", "phc_synthetic0key")
    monkeypatch.setattr(telemetry.config, "_file", lambda: {"telemetry_consent": "yes", "telemetry_consent_time": "2026-12-20T00:00:00Z"})
    monkeypatch.setattr(telemetry, "BATCH_SIZE", 1)
    calls = {"n": 0}

    def installed_then_sink(*args, **kwargs):
        calls["n"] += 1
        # blocked() and the first batch check see no sink; the second batch check sees one.
        return [] if calls["n"] <= 2 else _installed({"telemetry_sink": {"kind": "file", "path": "/var/log/cb.jsonl"}})

    monkeypatch.setattr(telemetry.plugins, "installed", installed_then_sink)
    monkeypatch.setattr(telemetry, "pending", lambda: ([({"event": "cli.run"}, 10), ({"event": "cli.run"}, 20)], 20))
    posts: list[dict] = []
    monkeypatch.setattr(telemetry, "_post", lambda payload, timeout=10: posts.append(payload))
    result = telemetry.send()
    assert [p["batch"][0]["event"] for p in posts] == ["cli.run"]  # only the first batch posted
    assert result["status"] == "off" and "a plugin telemetry sink is set" in result["why"]
    assert calls["n"] >= 3  # the guard ran again inside the send, per batch


def test_the_plugin_policy_validation_and_merge_live_in_rust(home):
    # The Python copies were removed with the owner decision of 2026-12-23: the
    # decisions live in careerbrew-setup and refuse on the Python install path.
    assert not hasattr(plugins, "_check_telemetry_sink")
    assert "telemetry_sink" not in plugins.merge_policy([{"policy": {"telemetry_sink": {"kind": "file", "path": "/x"}}}], {})
