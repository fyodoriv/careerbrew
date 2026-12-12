"""Keep the always-loaded agent guide within the repository budget (#532)."""

from pathlib import Path

GUIDE = Path(__file__).resolve().parents[2] / "AGENTS.md"


def test_agent_guide_fits_repo_budget():
    assert GUIDE.stat().st_size < 16_000
