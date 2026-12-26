"""Checks for the legacy checkup wrapper (#1986)."""

import os
import subprocess
import sys

import pytest

from careerbrew import paths


@pytest.mark.parametrize(
    ("argv", "sent"),
    [
        (["last", "acme"], ["last", "acme", "{here}"]),
        (["record", "acme", "green", "repo"], ["record", "acme", "green", "{here}/repo"]),
        (["record", "acme", "green"], ["record", "acme", "green", "{here}"]),
        (["nope", "acme"], ["nope", "acme"]),
    ],
)
def test_the_checkup_runs_module_a_plugin_calls_starts_the_rust_program(tmp_path, argv, sent):
    """Issue #1957: `python -m careerbrew.checkup_runs` works from the plugin's folder."""
    cargo = tmp_path / "bin" / "cargo"
    cargo.parent.mkdir()
    cargo.write_text('#!/bin/sh\npwd -P\nprintf "%s\\n" "$@"\nexit 7\n')
    cargo.chmod(0o755)
    env = {**os.environ, "PATH": f"{cargo.parent}{os.pathsep}{os.environ['PATH']}"}

    done = subprocess.run([sys.executable, "-m", "careerbrew.checkup_runs", *argv], cwd=tmp_path, env=env, capture_output=True, text=True, check=False)

    lines = done.stdout.splitlines()
    assert done.returncode == 7, done.stderr
    assert lines[0] == str(paths.REPO_ROOT.resolve())
    assert lines[lines.index("--") + 1 :] == [word.format(here=tmp_path.resolve()) for word in sent]
