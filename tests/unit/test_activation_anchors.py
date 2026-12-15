"""Fast feedback for activation-table anchors after Python edits (#378, #934)."""

import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
CHECK = ROOT / "scripts/check-activation-anchors.py"
HEADER = "activation-manifest-v2\trevision\tpartial\n"
MANIFEST = "2026-11-04-rust-activation-manifest.tsv"
SUPPLEMENT = "2026-11-04-rust-activation-providers.tsv"
SOURCE = "import sys\n\n\ndef run():\n    call()\n\n\ndef call():\n    pass\n"


def _tree(tmp_path: Path, nodes: str, edges: str, source: str = SOURCE) -> Path:
    plans = tmp_path / "docs/plans"
    plans.mkdir(parents=True)
    path = tmp_path / "src/careerbrew/cli.py"
    path.parent.mkdir(parents=True)
    path.write_text(source)
    (plans / MANIFEST).write_text(HEADER + nodes)
    (plans / SUPPLEMENT).write_text(HEADER + edges)
    return path


def _check(tmp_path: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([sys.executable, str(CHECK)], cwd=tmp_path, capture_output=True, text=True, timeout=10, check=False)


RUN = "node\tcli.run\trust-26\tsrc/careerbrew/cli.py\n"
EDGES = ["cross\tcli.run\thelper.call\t1\tcall()\n", "unresolved\tcli.run\t1\tcall()\tdynamic\n", "data\tsnapshot\tread\tcli.run\t1\tcall()\n"]


@pytest.mark.parametrize("edge", EDGES)
def test_edit_outside_the_function_changes_no_row(tmp_path: Path, edge: str):
    """#934: parallel PRs that add code elsewhere in the file leave every row as it is."""
    source = _tree(tmp_path, RUN, edge)
    assert _check(tmp_path).returncode == 0
    text = source.read_text()
    source.write_text("import os\n" * 40 + text.replace("def call():", "def added():\n    pass\n\n\ndef call():"))
    moved = _check(tmp_path)
    assert moved.returncode == 0, moved.stderr
    assert "2 anchors verified across 2 tables" in moved.stdout


@pytest.mark.parametrize("edge", EDGES)
def test_shifted_call_in_another_manifest(tmp_path: Path, edge: str):
    source = _tree(tmp_path, RUN, edge)
    clean = _check(tmp_path)
    assert clean.returncode == 0, clean.stderr
    source.write_text(source.read_text().replace("    call()", "\n    call()"))
    stale = _check(tmp_path)
    assert stale.returncode == 1
    assert "src/careerbrew/cli.py:5 (offset 1 from the declaration at line 4)" in stale.stderr
    assert "set the offset to 2" in stale.stderr
    assert SUPPLEMENT in stale.stderr


def test_decorator_and_method_anchors(tmp_path: Path):
    source = "import functools\n\n\n@functools.cache\ndef run():\n    return 1\n\n\nclass Handler:\n    # A comment at the margin of the class body.\n\n    def guard(self):\n        return run()\n"
    nodes = RUN + "node\tcli.Handler.guard\trust-26\tsrc/careerbrew/cli.py\n"
    edges = "unresolved\tcli.run\t-1\t@functools.cache\tcache\nlocal\tcli.Handler.guard\tcli.run\t1\trun()\n"
    path = _tree(tmp_path, nodes, edges, source)
    clean = _check(tmp_path)
    assert clean.returncode == 0, clean.stderr
    # A decorator anchor is the line right above the declaration, and nothing else above it.
    (tmp_path / "docs/plans" / SUPPLEMENT).write_text(HEADER + "unresolved\tcli.run\t-4\timport\tcache\n")
    assert "precedes cli.run without being its decorator" in _check(tmp_path).stderr
    # A method is found inside its class only: the same name at the left margin is another function.
    (tmp_path / "docs/plans" / SUPPLEMENT).write_text(HEADER + edges)
    path.write_text(source.replace("class Handler:", "class Other:"))
    lost = _check(tmp_path)
    assert lost.returncode == 1
    assert "must declare 'def guard(' once in class Handler; found nowhere" in lost.stderr


def test_anchor_outside_its_function(tmp_path: Path):
    _tree(tmp_path, RUN, "cross\tcli.run\thelper.call\t4\tdef call():\n")
    outside = _check(tmp_path)
    assert outside.returncode == 1
    assert "src/careerbrew/cli.py:8 is outside its function" in outside.stderr


@pytest.mark.parametrize(
    ("nodes", "edge", "source", "finding"),
    [
        (RUN, EDGES[0], SOURCE + "\n\ndef run():\n    pass\n", "must declare 'def run(' once at the left margin; found 2 times (lines 4, 12)"),
        (RUN, EDGES[0], SOURCE.replace("def run():", "def start():"), "found nowhere"),
        ("node\tjobs.run\trust-26\tsrc/careerbrew/cli.py\n", "cross\tjobs.run\thelper.call\t1\tcall()\n", SOURCE, "src/careerbrew/cli.py cannot own this symbol"),
        (RUN.rstrip("\n") + "\t4\n", EDGES[0], SOURCE, f"docs/plans/{MANIFEST}:2: invalid row"),
        (RUN, "cross\tcli.run\thelper.call\t+1\tcall()\n", SOURCE, f"docs/plans/{SUPPLEMENT}:2: invalid cross row"),
        (RUN, "cross\tcli.run\thelper.call\t01\tcall()\n", SOURCE, f"docs/plans/{SUPPLEMENT}:2: invalid cross row"),
        (RUN, "cross\tcli.run\thelper.call\t900\tcall()\n", SOURCE, "src/careerbrew/cli.py:904 (offset 900 from the declaration at line 4) does not contain 'call()'"),
    ],
)
def test_invalid_rows_are_findings(tmp_path: Path, nodes: str, edge: str, source: str, finding: str):
    _tree(tmp_path, nodes, edge, source)
    result = _check(tmp_path)
    assert result.returncode == 1
    assert finding in result.stderr


def test_absolute_line_table_is_refused(tmp_path: Path):
    """A v1 table pinned absolute lines; its numbers must never be read as offsets."""
    _tree(tmp_path, RUN, EDGES[0])
    old = "activation-manifest-v1\trevision\tpartial\nnode\tcli.run\trust-26\tsrc/careerbrew/cli.py\t4\n"
    (tmp_path / "docs/plans" / MANIFEST).write_text(old)
    result = _check(tmp_path)
    assert result.returncode == 1
    assert f"docs/plans/{MANIFEST}:1: invalid activation-manifest-v2 header" in result.stderr
