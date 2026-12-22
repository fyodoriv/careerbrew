"""A failed day-start repair names its exit code and the tail of its output (#1137).

Synthetic scripts only: the output carries no real path or payload.
"""

import json
import stat

from careerbrew import cli, paths
from careerbrew.workday import self_update, start


def _script(tmp_path, body, name="tool"):
    path = tmp_path / name
    path.write_text("#!/bin/sh\n" + body + "\n")
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    return path


def test_failure_detail_keeps_the_last_three_clean_lines(monkeypatch, tmp_path):
    monkeypatch.setenv("HOME", str(tmp_path))
    output = f"one\ntwo\r\n\x1b[31mthree\x1b[0m\n\n   \nfour {tmp_path}/private\x07\n\x1b[2K\nfive\n".encode()
    assert self_update.failure_detail(3, output) == "exit code 3\nthree\nfour ~/private\nfive"


def test_failure_detail_cuts_long_lines_and_old_output(monkeypatch, tmp_path):
    monkeypatch.setenv("HOME", str(tmp_path))
    long_line = "x" * 500
    assert self_update.failure_detail(1, long_line.encode()) == "exit code 1\n" + "x" * 200
    huge = (b"old line\n" * 20000) + b"last\n"
    assert self_update.failure_detail(1, huge).splitlines()[-1] == "last"
    assert self_update.failure_detail(1, b"") == "exit code 1"


def test_repair_detail_reports_a_failed_command(tmp_path):
    tool = _script(tmp_path, "echo out-1\necho err-2 1>&2\necho out-3\nexit 3")
    assert self_update.repair_detail([str(tool)], tmp_path) == (False, "exit code 3\nout-1\nerr-2\nout-3")
    assert self_update.repair([str(tool)], tmp_path) is False


def test_repair_detail_is_empty_when_the_command_passes(tmp_path):
    tool = _script(tmp_path, "echo private output\nexit 0")
    assert self_update.repair_detail([str(tool)], tmp_path) == (True, "")
    assert self_update.repair([str(tool)], tmp_path) is True


def test_repair_detail_names_a_command_that_cannot_start(tmp_path):
    assert self_update.repair_detail([str(tmp_path / "missing")], tmp_path) == (False, "could not start")


def _failing_run(monkeypatch, tmp_path, outcomes):
    (tmp_path / "Agentfile.yaml").write_text("commands: [./commands]\n")
    monkeypatch.setattr(paths, "REPO_ROOT", tmp_path)
    monkeypatch.setattr(start, "checkouts", lambda declared, **kwargs: [{"top": str(tmp_path), "for": ["careerbrew"], "duplicate_of": ""}])
    monkeypatch.setattr(start, "refresh_one", lambda top: {"status": "current", "before": "a", "after": "a", "path": top})
    monkeypatch.setattr(self_update, "declared_steps", lambda: [])
    monkeypatch.setattr(self_update, "primary_agent_roots", lambda: {"codex": tmp_path / "agent"})
    monkeypatch.setattr(self_update, "launcher_ready", lambda: True)
    monkeypatch.setattr(self_update.shutil, "which", lambda command: "/fake/agentbrew")
    seen = []

    def repair_detail(argv, cwd):
        seen.append(argv[0])
        return outcomes[len(seen) - 1]

    monkeypatch.setattr(self_update, "repair_detail", repair_detail)
    return seen


def test_run_adds_the_detail_only_to_the_failed_repair(monkeypatch, tmp_path):
    seen = _failing_run(monkeypatch, tmp_path, [(True, ""), (True, ""), (True, ""), (False, "exit code 1\nMemory sync skipped")])
    got = self_update.run()
    assert got["ok"] is False
    assert got["repairs"] == [
        {"check": "dependencies", "ok": True},
        {"check": "launcher", "ok": True},
        {"check": "plugins", "ok": True},
        {"check": "agent commands", "ok": False, "detail": "exit code 1\nMemory sync skipped"},
    ]
    assert len(seen) == 4


def test_run_names_a_launcher_that_is_not_ready(monkeypatch, tmp_path):
    _failing_run(monkeypatch, tmp_path, [(True, ""), (True, "")])
    monkeypatch.setattr(self_update, "launcher_ready", lambda: False)
    got = self_update.run()
    assert got["repairs"][-1] == {"check": "launcher", "ok": False, "detail": "exit code 0\nlauncher not ready"}


def test_day_start_prints_the_detail_in_json_and_text(monkeypatch, capsys):
    got = {"ok": False, "updated": False, "changed_files": [], "refresh": [], "repairs": [{"check": "dependencies", "ok": False, "detail": "exit code 2\nno index\nretry later"}]}
    monkeypatch.setattr(self_update, "run", lambda *, force: got)
    assert cli.main(["day", "start", "--update-only", "--json"]) == 1
    assert json.loads(capsys.readouterr().out)["repairs"][0]["detail"] == "exit code 2\nno index\nretry later"
    assert cli.main(["day", "start", "--update-only"]) == 1
    text = capsys.readouterr().out
    assert "  dependencies: failed; repair this before starting /work\n    exit code 2\n    no index\n    retry later\n" in text
