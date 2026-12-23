"""The `web_server` row says when team settings keep Python serving (#1499)."""

from pathlib import Path

import pytest

from careerbrew import config, plugins, team_settings

NOTE = "(python serves now: team settings are on)"


def _help() -> str:
    return next(row["help"] for row in config.effective() if row["key"] == "web_server")


def test_the_row_says_that_team_settings_keep_python(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    config.set_value("web_server", "native")
    assert NOTE not in _help()
    lock = tmp_path / "plugins.lock.json"
    lock.write_text("{}")
    # A team plugin with no default value: the launcher picks Python, so the row says it.
    monkeypatch.setattr(team_settings, "layers", lambda *_a, **_k: {})
    monkeypatch.setattr(plugins, "lock_path", lambda: lock)
    monkeypatch.setattr(plugins, "installed", lambda *_a, **_k: [{"manifest": {"team_settings": "team.yaml"}}])
    assert _help().endswith(NOTE)
