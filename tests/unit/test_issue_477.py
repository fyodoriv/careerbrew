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
    monkeypatch.setattr(self_update, "repair", lambda argv, cwd: calls.append(argv[0]) or True)
    return calls


def test_recent_success_skips_fetch_and_repairs(refresh_calls):
    assert self_update.run()["ok"]
    assert refresh_calls == ["fetch", "uv", "bash", "uv"]
    refresh_calls.clear()
    assert self_update.run()["ok"]
    assert refresh_calls == []


def test_skips_do_not_extend_the_window(refresh_calls, monkeypatch):
    clock = [1000]
    monkeypatch.setattr(self_update, "time", lambda: clock[0])
    assert self_update.run()["ok"]
    refresh_calls.clear()
    clock[0] += 1799
    assert self_update.run()["skipped_minutes_ago"] == 29
    assert not refresh_calls
    clock[0] += 1
    assert self_update.run()["ok"]
    assert refresh_calls == ["fetch", "uv", "bash", "uv"]


def test_force_failure_invalidates_previous_success(refresh_calls, monkeypatch):
    assert self_update.run()["ok"]
    refresh_calls.clear()
    monkeypatch.setattr(self_update, "repair", lambda argv, cwd: False)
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
    from careerbrew import cli

    monkeypatch.setenv("CAREERBREW_NATIVE", "on")
    monkeypatch.setenv("CAREERBREW_ROUTE_DAY_START", "native")
    monkeypatch.setattr(cli, "_native_routes", lambda: {"day.start": "native"})
    monkeypatch.setattr(cli, "NATIVE_BIN", paths.REPO_ROOT / "missing-binary")
    monkeypatch.setattr(cli.events, "emit", lambda *args, **kwargs: pytest.fail("unexpected native dispatch"))
    assert cli._native_route(["day", "start", "--update-only", "--json"]) is None


def test_refresh_v17_successor_adds_only_force_to_ops_install_v16(tmp_path, monkeypatch):
    import hashlib
    import json
    from pathlib import Path

    from careerbrew import actions

    fixtures = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
    pins = {
        "actions-reference-refresh-v15.json": "637ac384c51d5b679c3eedaf049af31e9bd5b9f50db1d036b2ded43e4846179c",
        "http-reference-refresh-v15.json": "0e5de19526c32b6d323d95f2587e8bd4e835b1dd2f6bc5cb1568a79e97ddb959",
        "actions-reference-refresh-v17.json": "6087db13637305bd2cbb2bf22ccaa1de62bf0bfeb643600fbda667f8133692ad",
        "http-reference-refresh-v17.json": "48ac0dc9859fb8b145e4ca9f20e76ab2d8a2112aac89f543ec71e9f72ea233da",
    }
    for name, digest in pins.items():
        assert hashlib.sha256((fixtures / name).read_bytes()).hexdigest() == digest

    previous = json.loads((fixtures / "actions-reference-ops-install-v16.json").read_text())
    current = json.loads((fixtures / "actions-reference-refresh-v17.json").read_text())
    assert [a["name"] for a in current] == [a["name"] for a in previous]
    changed = [after["name"] for before, after in zip(previous, current, strict=True) if before != after]
    assert changed == ["day.start"]
    start = next(action for action in current if action["name"] == "day.start")
    assert [arg["flag"] for arg in start["args"]].count("--force") == 1
    start["args"] = [arg for arg in start["args"] if arg["flag"] != "--force"]
    assert current == previous

    old_http = json.loads((fixtures / "http-reference-ops-install-v16.json").read_text())
    new_http = json.loads((fixtures / "http-reference-refresh-v17.json").read_text())
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = json.loads((fixtures / "actions-reference-refresh-v17.json").read_text())
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    assert json.loads(json.dumps(actions.catalog())) == json.loads((fixtures / "actions-reference-refresh-v17.json").read_text())
