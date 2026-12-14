"""The block-local-tests hook lets only the local gate of a PR run tests here (docs/ci.md)."""

import shutil
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
# A hang guard, not a speed check (issue #668): the fixture makes 136 hook
# calls, 30 s alone at load 35, and passed 120 s in a fast gate shared with five others.
FIXTURE_SECONDS = 600


@pytest.mark.skipif(shutil.which("perl") is None, reason="the hook needs perl")
def test_the_hook_fixture_passes() -> None:
    run = subprocess.run(
        ["bash", str(ROOT / "hooks" / "block-local-tests.test.sh")],
        capture_output=True,
        text=True,
        timeout=FIXTURE_SECONDS,
        env={"PATH": "/usr/bin:/bin:/usr/local/bin", "HOME": str(ROOT), "TMPDIR": "/tmp"},
    )
    assert run.returncode == 0, run.stdout + run.stderr
    assert "block-local-tests: all passed" in run.stdout


def test_the_agentfile_registers_the_hook() -> None:
    text = (ROOT / "Agentfile.yaml").read_text()
    assert "hooks/block-local-tests.sh" in text
    assert "event: PreToolUse" in text
