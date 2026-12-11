"""Fast feedback for activation-table anchors after Python edits (#378)."""

import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
CHECK = ROOT / "scripts/check-activation-anchors.py"


@pytest.mark.parametrize("edge", ["cross\tcli.run\thelper.call\t2\tcall()", "unresolved\tcli.run\t2\tcall()\tdynamic"])
def test_shifted_call_in_another_manifest(tmp_path: Path, edge: str):
    plans = tmp_path / "docs/plans"
    plans.mkdir(parents=True)
    source = tmp_path / "src/careerbrew/cli.py"
    source.parent.mkdir(parents=True)
    source.write_text("def run():\n    call()\n\ndef call():\n    pass\n")
    header = "activation-manifest-v1\trevision\tpartial\n"
    (plans / "2026-11-04-rust-activation-manifest.tsv").write_text(header + "node\tcli.run\trust-26\tsrc/careerbrew/cli.py\t1\n")
    supplement = plans / "2026-11-04-rust-activation-providers.tsv"
    supplement.write_text(header + edge + "\n")

    def check():
        return subprocess.run([sys.executable, str(CHECK)], cwd=tmp_path, capture_output=True, text=True, timeout=10, check=False)

    clean = check()
    assert clean.returncode == 0, clean.stderr
    source.write_text(source.read_text().replace("    call()", "\n    call()"))
    stale = check()
    assert stale.returncode == 1
    assert "src/careerbrew/cli.py:2" in stale.stderr
    assert supplement.name in stale.stderr
