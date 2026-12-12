"""Issue #651: the documented local gate line must not leak the caller's keys into test children.

`UNIT_JOBS=2 E2E_JOBS=2 CHECK_EVALS=1 heavy-run scripts/check.sh` runs the unit tests with
`CHECK_EVALS=1`, and a dotfiles shell exports `BASH_ENV` and `ENV`. A scratch `scripts/check.sh`
child then demanded `evals/run.sh`, and the startup file put real tools ahead of a test's stubs.
"""

from __future__ import annotations

import os
import shlex
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PROBE = "tests/unit/test_issue_651.py::test_a_child_shell_sees_none_of_the_callers_gate_keys"


def test_a_child_shell_sees_none_of_the_callers_gate_keys():
    script = 'printf "%s %s %s" "${CHECK_EVALS-unset}" "${BASH_ENV-unset}" "${ENV-unset}"'
    r = subprocess.run(["bash", "-c", script], env=dict(os.environ), capture_output=True, text=True, check=True, timeout=30)
    assert r.stdout == "unset unset unset", r.stdout


def test_a_unit_run_started_with_the_local_gate_keys_drops_them_for_its_children(tmp_path):
    marker = tmp_path / "startup-ran"
    startup = tmp_path / "synthetic-shell-startup.sh"
    startup.write_text(f"printf ran > {shlex.quote(str(marker))}\n")
    env = {**os.environ, "CHECK_EVALS": "1", "BASH_ENV": str(startup), "ENV": str(startup)}
    cmd = [sys.executable, "-m", "pytest", "-q", "-p", "no:cacheprovider", "--basetemp", str(tmp_path / "inner"), PROBE]
    r = subprocess.run(cmd, cwd=ROOT, env=env, capture_output=True, text=True, check=False, timeout=300)
    assert r.returncode == 0, r.stdout[-2000:] + r.stderr[-2000:]
    assert not marker.exists(), "the caller's shell startup file ran in a test child"
