"""Issue #938: the console script answers `--version` and `where` before it imports the whole CLI.

`careerbrew.cli` imports every command module, which costs seconds right after a `git pull`. The two quick answers
must not load it, must print what they printed before, and every other argv must still reach `cli.main` (after the
native route, rust-26).
"""

from __future__ import annotations

import subprocess
import sys
import tomllib
from pathlib import Path

import pytest

from careerbrew import __version__, cli, console

ROOT = Path(__file__).resolve().parents[2]

PROBE = """
import sys
sys.argv = ["careerbrew", *sys.argv[1:]]
from careerbrew import console
rc = console.main()
print("cli-loaded" if "careerbrew.cli" in sys.modules else "cli-not-loaded")
raise SystemExit(rc)
"""


def _probe(*argv: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run([sys.executable, "-c", PROBE, *argv], capture_output=True, text=True, timeout=60, check=False)


def test_the_careerbrew_script_starts_in_the_console_module():
    scripts = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))["project"]["scripts"]
    assert scripts["careerbrew"] == "careerbrew.console:main"


@pytest.mark.parametrize(("argv", "first_line"), [(["--version"], f"careerbrew {__version__}"), (["where"], str(ROOT))])
def test_version_and_where_answer_without_importing_the_cli(argv, first_line):
    done = _probe(*argv)
    assert done.returncode == 0, done.stderr
    assert done.stdout.splitlines() == [first_line, "cli-not-loaded"]
    assert done.stderr == ""


def test_the_fast_version_matches_the_argparse_version(capsys):
    with pytest.raises(SystemExit) as stop:
        cli.main(["--version"])
    assert stop.value.code == 0
    assert capsys.readouterr().out == f"careerbrew {__version__}\n"


@pytest.mark.parametrize("argv", [["--version", "actions"], ["where", "--json"], ["actions"], []])
def test_every_other_argv_runs_the_full_cli(argv, monkeypatch):
    seen: list[list[str]] = []

    def fake_main(argv=None):
        seen.append(sys.argv[1:])
        return 7

    monkeypatch.setenv("CAREERBREW_NATIVE", "off")  # a routed argv (`actions`) tries the binary first (test_native_route.py)
    monkeypatch.setattr(sys, "argv", ["careerbrew", *argv])
    monkeypatch.setattr(cli, "main", fake_main)
    assert console.main() == 7
    assert seen == [argv]
