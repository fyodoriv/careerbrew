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
