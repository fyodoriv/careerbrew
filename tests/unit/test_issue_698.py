"""Issue #698: `ops.run` from the web Actions view takes the script's own arguments and never holds the server (US-126).

The catalog read argparse's REMAINDER argument as required and single-valued, and refused values that start
with "-", so `liveness --file u.txt`, the form the skills use, could not run. A web run also had no limit, so a
script that serves a page (`serve:dashboard`, `ui`) would hold a server thread for good. Issue #718 already
shows the script's output; these tests cover the rest.
"""

from __future__ import annotations

import os
import time
from pathlib import Path

import pytest

from careerbrew import actions
from careerbrew.jobs import career_ops as cops

HANG_GUARD_SECONDS = 120  # a hang guard, never a speed check: the stopped group goes away in well under a second alone


def _install(tmp_path: Path, monkeypatch) -> Path:
    code = tmp_path / "code"
    code.mkdir()
    (code / "package.json").write_text("{}")
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(code))
    return code


def _fake_npm(tmp_path: Path, monkeypatch, body: str) -> None:
    bin_dir = tmp_path / "fake-npm-bin"
    bin_dir.mkdir()
    npm = bin_dir / "npm"
    npm.write_text("#!/bin/sh\n" + body)
    npm.chmod(0o755)
    monkeypatch.setenv("PATH", f"{bin_dir}{os.pathsep}{os.environ['PATH']}")


def _ops_run() -> dict:
    return next(a for a in actions.catalog() if a["name"] == "ops.run")


def test_ops_run_args_are_optional_and_take_the_scripts_own_flags(tmp_path, monkeypatch):
    _install(tmp_path, monkeypatch)
    _fake_npm(tmp_path, monkeypatch, 'echo "npm $*"\nexit 3\n')
    row = _ops_run()
    rest = next(a for a in row["args"] if a["name"] == "args")
    assert row["ui"] is True and row["terminal_only"] is None
    assert rest["required"] is False and rest["many"] is True

    assert actions.argv_for(row, {"script": "scan"}) == ["ops", "run", "--", "scan"]
    assert actions.argv_for(row, {"script": "liveness", "args": "--file u.txt"}) == ["ops", "run", "--", "liveness", "--file", "u.txt"]
    assert actions.argv_for(row, {"script": "scan", "args": ["--dry-run", "--limit 5"]}) == ["ops", "run", "--", "scan", "--dry-run", "--limit", "5"]
    with pytest.raises(actions.ActionError, match="cannot start with"):
        actions.argv_for(row, {"script": "--help"})  # only the pass-through argument takes flags
    with pytest.raises(actions.ActionError, match="args"):
        actions.argv_for(row, {"script": "scan", "args": "'unclosed"})

    bare = actions.run("ops.run", {"script": "scan"})
    assert (bare["exit"], bare["output"].strip()) == (3, "npm run --silent scan")
    flagged = actions.run("ops.run", {"script": "scan", "args": "--dry-run"})
    assert (flagged["exit"], flagged["output"].strip()) == (3, "npm run --silent scan -- --dry-run")


def test_a_web_run_refuses_a_server_script_before_npm_runs(tmp_path, monkeypatch):
    _install(tmp_path, monkeypatch)
    ran = tmp_path / "npm-ran"
    _fake_npm(tmp_path, monkeypatch, f'touch "{ran}"\n')
    for script in sorted(cops.WEB_REFUSED):
        result = actions.run("ops.run", {"script": script})
        assert result["exit"] == 2
        assert "serves a page until you stop it" in result["output"]
        assert f"careerbrew ops run {script}` in a terminal" in result["output"]
    assert not ran.exists(), "npm never started"


def test_a_web_run_stops_a_script_that_outlives_its_limit_with_its_whole_group(tmp_path, monkeypatch):
    _install(tmp_path, monkeypatch)
    pid_file = tmp_path / "grandchild.pid"
    # npm starts a long-lived child, like `node` under `npm run`, and waits for it.
    _fake_npm(tmp_path, monkeypatch, f'sleep 600 &\necho $! > "{pid_file}"\necho "scan started"\nwait\n')
    monkeypatch.setattr(cops, "WEB_SECONDS", 1)

    result = actions.run("ops.run", {"script": "scan"})

    assert result["exit"] == 124
    assert "scan started" in result["output"]
    assert "stopped `scan` after 1 s" in result["output"]
    grandchild = int(pid_file.read_text())
    for _ in range(HANG_GUARD_SECONDS * 10):
        try:
            os.kill(grandchild, 0)
        except ProcessLookupError:
            break
        time.sleep(0.1)  # init reaps it once its parent, the stopped npm, is gone
    else:
        pytest.fail("the script's own child outlived the stopped web run")
