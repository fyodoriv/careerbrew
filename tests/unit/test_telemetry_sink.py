"""US-282 company telemetry sink, Python side: one fail-closed guard.

A plugin's `policy.telemetry_sink` block names a company log system whose
delivery comes with its own pull request. Until then Python refuses such
blocks everywhere: `plugin add` and `plugin refresh` refuse them before any
file is replaced, and while any installed plugin names one, the PostHog
transport stands down — re-checked before every batch — and events logged
during that time never reach PostHog later. The Rust installer
(`crates/cbcli/src/steps/plugin_install.rs`) applies the same rule.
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


def _saved_yes_and_key(monkeypatch):
    """A saved yes and a key, so a test fails when the guard is removed."""
    monkeypatch.setenv("CAREERBREW_POSTHOG_KEY", "phc_synthetic0key")
    monkeypatch.setattr(telemetry.config, "_file", lambda: {"telemetry_consent": "yes", "telemetry_consent_time": "2026-12-20T00:00:00Z"})


def _record_posts(monkeypatch) -> list[dict]:
    posts: list[dict] = []
    monkeypatch.setattr(telemetry, "_post", lambda payload, timeout=10: posts.append(payload))
    return posts


@pytest.mark.parametrize("kind", ["splunk-hec", "file", "off"])
def test_with_a_sink_set_python_never_sends_to_posthog(home, monkeypatch, kind):
    _switches_off(monkeypatch)
    _saved_yes_and_key(monkeypatch)
    block = {"kind": kind, "url": HEC_URL, "token": "env:CB_HEC"} if kind == "splunk-hec" else {"kind": kind, "path": "/var/log/cb.jsonl"}
    _patch_installed(monkeypatch, {"telemetry_sink": block})
    posts = _record_posts(monkeypatch)
    assert "a plugin telemetry sink is set" in telemetry.blocked()
    assert telemetry.enabled() == (False, telemetry.blocked())
    assert telemetry.send() == {"sent": 0, "status": "off", "why": telemetry.blocked()}
    assert posts == []  # zero requests reach the PostHog transport


@pytest.mark.parametrize("block", [{}, [], "", None, {"kind": "relay"}, {"url": HEC_URL}])
def test_a_block_that_is_not_readable_posthog_refuses(home, monkeypatch, block):
    _switches_off(monkeypatch)
    _saved_yes_and_key(monkeypatch)
    _patch_installed(monkeypatch, {"telemetry_sink": block})
    posts = _record_posts(monkeypatch)
    assert "a plugin telemetry sink is set" in telemetry.blocked()
    assert telemetry.send()["status"] == "off"
    assert posts == []


def test_an_explicit_posthog_sink_keeps_the_default_service(home, monkeypatch):
    _switches_off(monkeypatch)
    _saved_yes_and_key(monkeypatch)
    _patch_installed(monkeypatch, {"telemetry_sink": {"kind": "posthog"}})
    assert telemetry.blocked() == ""  # only the guard would refuse; without it the send path is open


def test_an_unreadable_plugin_policy_fails_closed(home, monkeypatch, capsys):
    _switches_off(monkeypatch)
    _saved_yes_and_key(monkeypatch)

    def boom(*args, **kwargs):
        raise RuntimeError("damaged lock")

    monkeypatch.setattr(telemetry.plugins, "installed", boom)
    posts = _record_posts(monkeypatch)
    assert "unreadable" in telemetry.blocked()
    from careerbrew.cli import main

    assert main(["telemetry", "send"]) == 0  # the command prints the refusal, never raises
    assert "nothing sent: the plugin policy is unreadable" in capsys.readouterr().out  # printed without say(): the list is damaged
    assert posts == []


def test_a_telemetry_false_plugin_keeps_its_message_with_a_sink_set(home, monkeypatch):
    _switches_off(monkeypatch)
    _saved_yes_and_key(monkeypatch)
    _patch_installed(monkeypatch, {"telemetry": False}, {"telemetry_sink": {"kind": "file", "path": "/var/log/cb.jsonl"}})
    # The sink guard speaks first; the telemetry:false message stays for sink-less machines.
    assert "a plugin telemetry sink is set" in telemetry.enabled()[1]
    _patch_installed(monkeypatch, {"telemetry": False})
    assert telemetry.enabled() == (False, "a plugin policy forbids telemetry on this machine")


def test_the_guard_runs_again_before_each_batch(home, monkeypatch):
    """A sink appears between two real batches: the first posts, the second is
    refused, and the saved position stays after the first batch."""
    _switches_off(monkeypatch)
    _saved_yes_and_key(monkeypatch)
    monkeypatch.setattr(telemetry, "BATCH_SIZE", 1)
    state = {"install_id": "a" * 32, "telemetry_consent_time": "2026-12-20T00:00:00Z", "offset": 0}

    def patch_state(**kw):
        state.update(kw)
        return dict(state)

    monkeypatch.setattr(telemetry, "_state", lambda: dict(state))
    monkeypatch.setattr(telemetry, "_patch", patch_state)
    flipping = {"on": False}

    def post_then_sink(payload, timeout=10):
        posts.append(payload)
        flipping["on"] = True  # a plugin with a sink appears after the first batch

    def installed_now(*args, **kwargs):
        return _installed({"telemetry_sink": {"kind": "file", "path": "/var/log/cb.jsonl"}}) if flipping["on"] else []

    monkeypatch.setattr(telemetry.plugins, "installed", installed_now)
    monkeypatch.setattr(telemetry, "pending", lambda: ([({"event": "cli.run"}, 10), ({"event": "cli.run"}, 20)], 20))
    posts: list[dict] = []
    monkeypatch.setattr(telemetry, "_post", post_then_sink)
    result = telemetry.send()
    assert [p["batch"][0]["event"] for p in posts] == ["cli.run"]  # only the first batch posted
    assert result["status"] == "off" and "a plugin telemetry sink is set" in result["why"]
    assert state["offset"] == 10  # the saved position stays after the first batch; the rest waits


def test_events_stay_queued_while_the_sink_guard_refuses(home, monkeypatch):
    """Without the guard this test fails: a saved yes and a key would let the
    send through to the (mocked) PostHog transport."""
    _switches_off(monkeypatch)
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    _saved_yes_and_key(monkeypatch)
    _patch_installed(monkeypatch, {"telemetry_sink": {"kind": "file", "path": "/var/log/cb.jsonl", "consent": "managed"}})
    posts = _record_posts(monkeypatch)
    from careerbrew import events

    events.emit("cli.run", command="start", story="us-282")
    monkeypatch.setattr(telemetry, "_state", lambda: {"offset": 0, "telemetry_consent_time": "2026-12-20T00:00:00Z", "install_id": "a" * 32})
    items, _ = telemetry.pending()
    assert len(items) == 1  # the event waits; the company sink delivers it
    assert telemetry.send() == {"sent": 0, "status": "off", "why": telemetry.blocked()}
    assert posts == []  # and nothing reached the PostHog transport
    items, _ = telemetry.pending()
    assert len(items) == 1  # and still waits after the refused send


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


def _write_plugin(folder, block: str) -> None:
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "careerbrew-plugin.yaml").write_text(f"name: acme\nversion: 1.0.0\ndescription: Synthetic.\npolicy:\n  telemetry_sink: {block}\n")


@pytest.mark.parametrize("block", ["{kind: 'file', path: /var/log/cb.jsonl}", "{}", "''", "null"])
def test_plugin_add_refuses_a_sink_block_before_any_file_lands(home, monkeypatch, tmp_path, block):
    plugin = tmp_path / "plugin"
    _write_plugin(plugin, block)
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(tmp_path / "no-such-binary"))  # the Python path is forced
    from careerbrew.cli import main

    assert main(["plugin", "add", str(plugin)]) == 2
    assert not (home / "plugins" / "acme").exists()  # no file stays behind in the plugins folder
    assert all(p["name"] != "acme" for p in plugins.installed())


def test_the_refusal_names_the_pull_request(home, monkeypatch, tmp_path, capsys):
    plugin = tmp_path / "plugin"
    _write_plugin(plugin, "{kind: 'file', path: /var/log/cb.jsonl}")
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(tmp_path / "no-such-binary"))
    from careerbrew.cli import main

    assert main(["plugin", "add", str(plugin)]) == 2
    captured = capsys.readouterr().out
    assert "policy.telemetry_sink names a company log system" in captured
    assert "comes with its own pull request" in captured
    assert "build-native" not in captured  # the error text must not promise a native build


def test_plugin_add_without_a_sink_still_installs_on_the_python_path(home, tmp_path):
    plugin = tmp_path / "plugin"
    plugin.mkdir()
    (plugin / "careerbrew-plugin.yaml").write_text("name: acme\nversion: 1.0.0\ndescription: Synthetic.\npolicy:\n  allowed_routes: [local]\n")
    from careerbrew.cli import main

    assert main(["plugin", "add", str(plugin)]) == 0
    assert (home / "plugins" / "acme").exists()


def test_plugin_refresh_refuses_the_sink_source_before_that_plugin_changes(home, monkeypatch, tmp_path):
    """The second source grows a sink block: refresh refuses at that plugin; an
    earlier plugin in the same refresh may already be updated, as for each other
    invalid plugin on main."""
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(tmp_path / "no-such-binary"))  # the Python path throughout
    one = tmp_path / "one"
    one.mkdir()
    (one / "careerbrew-plugin.yaml").write_text("name: one\nversion: 1.0.0\ndescription: Synthetic.\n")
    two = tmp_path / "two"
    two.mkdir()
    (two / "careerbrew-plugin.yaml").write_text("name: two\nversion: 1.0.0\ndescription: Synthetic.\npolicy:\n  allowed_routes: [local]\n")
    from careerbrew.cli import main

    assert main(["plugin", "add", str(one)]) == 0
    assert main(["plugin", "add", str(two)]) == 0
    (two / "careerbrew-plugin.yaml").write_text(  # the second source gains a sink block
        "name: two\nversion: 1.0.0\ndescription: Synthetic.\npolicy:\n  telemetry_sink: {kind: 'file', path: /var/log/cb.jsonl}\n"
    )
    assert main(["plugin", "refresh"]) == 2
    rows = {p["name"]: p for p in plugins.installed()}
    assert "telemetry_sink" not in (rows["two"]["manifest"].get("policy") or {})  # the installed copy stays as it was
    assert all(name != "acme" for name in rows)


def test_the_answer_is_checked_again_before_each_batch(home, monkeypatch):
    """The saved answer is no by the time the batch check runs: 0 posts, and the
    queue and position stay as they are."""
    _switches_off(monkeypatch)
    _saved_yes_and_key(monkeypatch)
    monkeypatch.setattr(telemetry, "BATCH_SIZE", 1)
    state = {"install_id": "a" * 32, "telemetry_consent_time": "2026-12-20T00:00:00Z", "offset": 0}

    def patch_state(**kw):
        state.update(kw)
        return dict(state)

    monkeypatch.setattr(telemetry, "_state", lambda: dict(state))
    monkeypatch.setattr(telemetry, "_patch", patch_state)
    flipping = {"no": False}

    def consent_now(*args, **kwargs):
        return {"telemetry_consent": "no"} if flipping["no"] else {"telemetry_consent": "yes", "telemetry_consent_time": "2026-12-20T00:00:00Z"}

    def post_then_no(payload, timeout=10):
        posts.append(payload)
        flipping["no"] = True  # the user says no after the first batch

    monkeypatch.setattr(telemetry.config, "_file", consent_now)
    monkeypatch.setattr(telemetry, "pending", lambda: ([({"event": "cli.run"}, 10), ({"event": "cli.run"}, 20)], 20))
    posts: list[dict] = []
    monkeypatch.setattr(telemetry, "_post", post_then_no)
    result = telemetry.send()
    assert [p["batch"][0]["event"] for p in posts] == ["cli.run"]  # only the first batch went out
    assert result == {"sent": 1, "status": "off", "why": "you said no; turn on: careerbrew telemetry on"}
    assert state["offset"] == 10  # the position stays after the first batch; the rest waits


def test_the_shared_rule_matches_the_installer(home):
    # The Rust installer (crates/cbcli/src/steps/plugin_install.rs) applies the
    # same rule; these cases keep the twins honest until the sink PR lands.
    assert not plugins.policy_names_sink({})
    assert plugins.policy_names_sink({"telemetry_sink": {"kind": "file", "path": "/x"}})
    assert plugins.policy_names_sink({"telemetry_sink": {}})
    assert plugins.policy_names_sink({"telemetry_sink": None})
    assert plugins.policy_names_sink({"telemetry_sink": "x"})
    assert not plugins.policy_names_sink({"telemetry_sink": {"kind": "posthog"}})
    assert not plugins.policy_names_sink({"allowed_routes": ["local"]})
