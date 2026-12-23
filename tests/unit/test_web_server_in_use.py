"""The `web_server` row says when Python serves although the setting says native (#1499)."""

from pathlib import Path

import pytest

from careerbrew import config, server

NOTE = "(python serves now: native needs a built web app and no team settings)"


def _help() -> str:
    return next(row["help"] for row in config.effective() if row["key"] == "web_server")


def test_the_row_says_which_server_is_in_use(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(server, "DIST", tmp_path)
    assert NOTE not in _help()
    config.set_value("web_server", "native")
    assert _help().endswith(NOTE)
    (tmp_path / "index.html").write_text("<p>app</p>")
    assert NOTE not in _help()
