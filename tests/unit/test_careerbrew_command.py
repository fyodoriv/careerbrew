"""Regression checks for the /careerbrew command (issue #523)."""

from pathlib import Path

COMMAND = Path(__file__).resolve().parents[2] / "commands" / "careerbrew.md"


def test_command_fits_agentbrew_byte_limit():
    assert len(COMMAND.read_bytes()) <= 8_000


def test_telemetry_requires_user_consent():
    text = " ".join(COMMAND.read_text(encoding="utf-8").split())
    assert "`telemetry on` only after they say yes" in text
    assert "Never answer the consent question for them" in text
