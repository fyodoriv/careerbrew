"""The `web_server` row says when team settings keep Python serving (#1499)."""

import pytest

from careerbrew import config, team_settings

NOTE = "(python serves now: team settings are on)"


def _help() -> str:
    return next(row["help"] for row in config.effective() if row["key"] == "web_server")


def test_the_row_says_that_team_settings_keep_python(monkeypatch: pytest.MonkeyPatch) -> None:
    config.set_value("web_server", "native")
    assert NOTE not in _help()
    monkeypatch.setattr(team_settings, "layers", lambda *_a, **_k: {"work_start": ("09:00", "team:example")})
    assert _help().endswith(NOTE)
