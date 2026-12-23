"""Direct gate calls share the machine queue, including calls outside agent shells."""

import os
import shutil
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]


@pytest.mark.parametrize(("name", "args"), [("check", ["fast"]), ("e2e", [])])
@pytest.mark.parametrize("queue", ["available", "held", "absent"])
def test_gate_queue(tmp_path: Path, name: str, args: list[str], queue: str):
    scripts = tmp_path / "gate scripts"
    scripts.mkdir()
    script = scripts / f"{name}.sh"
    shutil.copy2(ROOT / "scripts" / script.name, script)
    # Cheap, deterministic stop inside each script, before any real gate work.
    (tmp_path / "web").mkdir()
    (tmp_path / "web/package.json").touch()
    log = tmp_path / "calls"
    env = {"PATH": f"{tmp_path}:/usr/bin:/bin", "HOME": str(tmp_path), "QUEUE_LOG": str(log)}
    if queue != "absent":
        wrapper = tmp_path / "heavy-run"
        # With no arguments heavy-run prints its usage, like the real one: the scripts read it to see --browser.
        wrapper.write_text(
            '#!/bin/sh\n[ $# -gt 0 ] || { echo "Usage: heavy-run [--browser] <command...>" >&2; exit 2; }\n'
            'printf "%s\\n" "$@" >> "$QUEUE_LOG"\nexport HEAVY_RUN_HELD=1\n'
            '[ "$1" != --browser ] || shift\nexec "$@"\n'
        )
        wrapper.chmod(0o755)
    if queue == "held":
        env["HEAVY_RUN_HELD"] = "1"
    result = subprocess.run([str(script), *args], cwd=tmp_path, env=env, capture_output=True, text=True, timeout=5)
    assert result.returncode == 1
    assert ("web/node_modules is missing" if name == "check" else "no tests/e2e") in result.stderr
    if queue == "available":
        # The e2e script starts browsers, so it queues as a browser run; the fast gate starts none.
        browser = ["--browser"] if name == "e2e" else []
        assert log.read_text().splitlines() == [*browser, str(script), *args]
    else:
        assert not log.exists()


@pytest.mark.parametrize(("script", "args", "output"), [("check", ["inputs", "unit"], "unit\t"), ("check", ["--help"], "Usage"), ("e2e", ["--help"], "Usage")])
def test_gate_queries_skip_queue(tmp_path: Path, script: str, args: list[str], output: str):
    wrapper = tmp_path / "heavy-run"
    wrapper.write_text("#!/bin/sh\nexit 78\n")
    wrapper.chmod(0o755)
    # Run a scratch copy so a broken --help cannot launch the actual gate.
    scripts = tmp_path / "scripts"
    scripts.mkdir()
    entry = scripts / f"{script}.sh"
    shutil.copy2(ROOT / "scripts" / entry.name, entry)
    env = {"PATH": f"{tmp_path}:{os.defpath}", "HOME": str(tmp_path)}
    result = subprocess.run([str(entry), *args], env=env, capture_output=True, text=True, timeout=5)
    assert result.returncode == 0
    assert output in result.stdout
