"""A second update-only start can reuse a recent successful refresh."""

import pytest

from careerbrew import config, paths, plugins
from careerbrew.workday import self_update, start
from tests.unit.test_issue_260 import remote_with_clone


@pytest.fixture
def refresh_calls(monkeypatch, tmp_path):
    monkeypatch.setenv("GIT_CONFIG_GLOBAL", "/dev/null")
    monkeypatch.setenv("GIT_CONFIG_NOSYSTEM", "1")
    _, checkout = remote_with_clone(tmp_path, "source")
    monkeypatch.setattr(paths, "REPO_ROOT", checkout)
    monkeypatch.setattr(config, "get", lambda key: ["careerbrew"] if key == "work_checkouts" else None)
    monkeypatch.setattr(plugins, "installed", lambda: [])
    monkeypatch.setattr(self_update, "declared_steps", lambda: [])
    monkeypatch.setattr(self_update, "launcher_ready", lambda: True)
    monkeypatch.setattr(self_update, "primary_agent_roots", lambda: {})
    calls = []
    refresh = start.refresh_one

    def observe(top):
        calls.append("fetch")
        return refresh(top)

    monkeypatch.setattr(start, "refresh_one", observe)
    monkeypatch.setattr(self_update, "repair_detail", lambda argv, cwd: (calls.append(argv[0]) or True, ""))
    return calls


def test_recent_success_skips_fetch_and_repairs(refresh_calls):
    assert self_update.run()["ok"]
    assert refresh_calls == ["fetch", "uv", "bash", "uv"]
    refresh_calls.clear()
    assert self_update.run()["ok"]
    assert refresh_calls == []


def test_skips_do_not_extend_the_window(refresh_calls, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
    assert self_update.run()["ok"]
    refresh_calls.clear()
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-20T09:29:59+00:00")
    assert self_update.run()["skipped_minutes_ago"] == 29
    assert not refresh_calls
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-20T09:30:00+00:00")
    assert self_update.run()["ok"]
    assert refresh_calls == ["fetch", "uv", "bash", "uv"]


def test_force_failure_invalidates_previous_success(refresh_calls, monkeypatch):
    assert self_update.run()["ok"]
    refresh_calls.clear()
    monkeypatch.setattr(self_update, "repair_detail", lambda argv, cwd: (False, ""))
    assert not self_update.run(force=True)["ok"]
    assert not self_update.run()["ok"]
    assert refresh_calls == ["fetch", "fetch"]


def test_local_changes_and_new_heads_force_refresh(refresh_calls):
    from tests.unit.test_issue_260 import git

    assert self_update.run()["ok"]
    refresh_calls.clear()
    checkout = paths.REPO_ROOT
    (checkout / "README.md").write_text("edited\n")
    assert not self_update.run()["ok"]
    git(checkout, "commit", "-am", "local change")
    git(checkout, "push")
    assert self_update.run()["ok"]
    git(checkout, "commit", "--allow-empty", "-m", "another change")
    git(checkout, "push")
    assert self_update.run()["ok"]
    assert refresh_calls.count("fetch") == 3


def test_update_only_prints_skip_age_and_accepts_force(refresh_calls, capsys):
    import json

    from careerbrew import cli

    assert cli.main(["day", "start", "--update-only", "--force", "--json"]) == 0
    assert json.loads(capsys.readouterr().out)["ok"]
    refresh_calls.clear()
    assert cli.main(["day", "start", "--update-only"]) == 0
    assert "refresh: skipped, passed 0 min ago" in capsys.readouterr().out
    assert not refresh_calls


def test_launcher_uses_one_stamp_owner_even_with_native_enabled(monkeypatch):
    from careerbrew import console, events

    monkeypatch.setenv("CAREERBREW_NATIVE", "on")
    monkeypatch.setenv("CAREERBREW_ROUTE_DAY_START", "native")
    monkeypatch.setattr(console, "_native_routes", lambda: {"day.start": "native"})
    monkeypatch.setattr(console, "NATIVE_BIN", paths.REPO_ROOT / "missing-binary")
    monkeypatch.setattr(events, "emit", lambda *args, **kwargs: pytest.fail("unexpected native dispatch"))
    assert console._native_route(["day", "start", "--update-only", "--json"]) is None


def test_refresh_successor_adds_only_force():
    import hashlib
    import json
    from pathlib import Path

    fixtures = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
    pins = {
        "actions-reference-merge-train-v20.json": "c4a34a9d6ec043ca2703446453ed325ee2f42df48e93114cbae4a08cb5afffac",
        "http-reference-merge-train-v20.json": "623aa33ccd5347e19708efcd173627ec8e440cd2b9ef48014bc9040d894dd598",
    }
    for name, digest in pins.items():
        assert hashlib.sha256((fixtures / name).read_bytes()).hexdigest() == digest

    previous = json.loads((fixtures / "actions-reference-merge-train-v20.json").read_text())
    current = json.loads((fixtures / "actions-reference-refresh-v21.json").read_text())
    assert [a["name"] for a in current] == [a["name"] for a in previous]
    changed = [after["name"] for before, after in zip(previous, current, strict=True) if before != after]
    assert changed == ["day.start"]
    start = next(action for action in current if action["name"] == "day.start")
    assert [arg["flag"] for arg in start["args"]].count("--force") == 1
    start["args"] = [arg for arg in start["args"] if arg["flag"] != "--force"]
    assert current == previous

    old_http = json.loads((fixtures / "http-reference-merge-train-v20.json").read_text())
    new_http = json.loads((fixtures / "http-reference-refresh-v21.json").read_text())
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = json.loads((fixtures / "actions-reference-refresh-v21.json").read_text())
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before
