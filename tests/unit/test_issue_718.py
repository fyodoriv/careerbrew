"""Issue #718: `ops run` from the web Actions view shows the career-ops script's output (US-126).

The web app captures an action's output in a Python buffer. A child process that inherits file
descriptor 1 writes past that buffer, into the server's terminal. `career_ops.run` pipes the child
when Python's stdout has no descriptor, and the action router gives a captured thread none.
"""

from __future__ import annotations

import io
import os
import subprocess
import sys
import threading
from pathlib import Path
from types import SimpleNamespace

from careerbrew import actions
from careerbrew.jobs import career_ops as cops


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


def test_a_web_run_of_ops_run_shows_the_scripts_output_and_keeps_its_exit_code(tmp_path, monkeypatch):
    _install(tmp_path, monkeypatch)
    _fake_npm(tmp_path, monkeypatch, 'echo "scan: 3 new ($*)"\necho "warn: one board timed out" >&2\nexit 4\n')

    result = actions.run("ops.run", {"script": "scan", "args": "remote"}, confirm=True)

    assert result["exit"] == 4
    assert "scan: 3 new (run --silent scan -- remote)" in result["output"]
    assert "scan: 3 new" in result["output"]
    assert "warn: one board timed out" in result["output"]


def test_captured_output_gives_the_child_a_pipe_and_writes_its_text_through_python(tmp_path, monkeypatch):
    _install(tmp_path, monkeypatch)
    buf = io.StringIO()
    monkeypatch.setattr(sys, "stdout", buf)
    calls = []

    def runner(cmd, **kw):
        calls.append(kw)
        return SimpleNamespace(returncode=3, stdout="scan: 3 new\n")

    assert cops.run("scan", [], runner) == 3
    assert calls[0]["stdout"] is subprocess.PIPE and calls[0]["stderr"] is subprocess.STDOUT and calls[0]["text"] is True
    assert buf.getvalue() == "scan: 3 new\n"


def test_a_terminal_run_lets_the_child_keep_the_real_stdout(tmp_path, monkeypatch):
    _install(tmp_path, monkeypatch)
    with open(tmp_path / "terminal.txt", "w") as real:  # a stream with a file descriptor, like a terminal
        monkeypatch.setattr(sys, "stdout", real)
        calls = []

        def runner(cmd, **kw):
            calls.append(kw)
            return SimpleNamespace(returncode=0)

        assert cops.run("scan", [], runner) == 0
    assert "stdout" not in calls[0] and "stderr" not in calls[0]


def test_the_router_hides_the_descriptor_only_from_the_capturing_thread(tmp_path):
    with open(tmp_path / "real.txt", "w") as real:
        router = actions._Router(real, "out")
        seen = {}

        def other_thread():
            seen["fd"] = router.fileno()

        actions._LOCAL.out = io.StringIO()
        try:
            try:
                router.fileno()
                seen["captured"] = "descriptor"
            except io.UnsupportedOperation:
                seen["captured"] = "none"
            t = threading.Thread(target=other_thread)
            t.start()
            t.join()
        finally:
            actions._LOCAL.out = None
        assert seen == {"captured": "none", "fd": real.fileno()}
        assert router.fileno() == real.fileno()
