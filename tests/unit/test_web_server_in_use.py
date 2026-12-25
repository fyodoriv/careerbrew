"""The Rust server is the only web server: `web_server` takes `native` alone (#1952)."""

from pathlib import Path

import pytest

from careerbrew import config


def test_python_is_no_longer_a_value_and_a_saved_one_still_reads(tmp_path: Path) -> None:
    assert config.get("web_server") == "native"
    with pytest.raises(ValueError, match="use one of native"):
        config.set_value("web_server", "python")
    (tmp_path / "data").mkdir(exist_ok=True)
    (tmp_path / "data" / "settings.yaml").write_text("web_server: python\n")
    row = next(row for row in config.effective() if row["key"] == "web_server")
    assert (row["value"], row["source"]) == ("python", "settings.yaml")
    assert "ignored" in row["help"]
