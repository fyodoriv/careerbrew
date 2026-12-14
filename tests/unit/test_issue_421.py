"""A plugin's omitted step and stale instruction path surface before dispatch."""

import json
from pathlib import Path

from careerbrew import cli, paths, plugins
from careerbrew.workday import workflow_check


def test_day_check_reports_dropped_step_and_stale_path(tmp_path, monkeypatch, capsys):
    plugin = tmp_path / "scratch-plugin"
    commands = plugin / "commands"
    commands.mkdir(parents=True)
    (plugin / plugins.MANIFEST).write_text("name: scratch\nversion: 1.0.0\nprovides:\n  commands: commands/\nwork_steps: [{step: /planned, verify: 'test -e ~/example-check'}]\n")
    agentfile = plugin / "Agentfile.yaml"
    agentfile.write_text("workSteps: [/planned, /omitted]\n")
    (commands / "planned.md").write_text("Read ~/example-resource.md before continuing.\n")
    cli.main(["init"])
    plugins.add(str(plugin))
    source = (paths.REPO_ROOT / "commands/work.md").resolve()
    target = tmp_path / "installed-work.md"
    target.write_text("Synthetic wrapper for /work.")
    host_target = {"agent": "codex", "path": str(target), "ready": False, "status": "kept"}
    monkeypatch.setattr(workflow_check, "primary_agent_roots", lambda: {"codex": tmp_path})
    monkeypatch.setattr(workflow_check, "command_report", lambda repo: {"version": 1, "commands": [{"sourcePath": str(source), "targets": [host_target]}]})
    monkeypatch.setattr(cli, "may_show_business", lambda: False)
    capsys.readouterr()
    assert cli.main(["day", "check", "--json"]) == 1
    restricted = json.loads(capsys.readouterr().out)
    assert restricted["ready"] == []
    assert restricted["checked"] == 0
    assert all(value not in str(restricted) for value in ["/omitted", "example-resource.md", "example-check"])
    monkeypatch.setattr(cli, "may_show_business", lambda: True)
    capsys.readouterr()
    assert cli.main(["day", "check"]) != 0
    output = capsys.readouterr().out
    assert "/omitted" in output
    assert "~/example-resource.md" in output
    assert "~/example-check" in output
    assert "installed-command" in output

    agentfile.write_text("workSteps: [/planned]\n")
    (Path.home() / "example-resource.md").touch()
    (Path.home() / "example-check").touch()
    plugins.add(str(plugin))
    assert cli.main(["day", "check"]) == 1
    host_target.update(ready=True, status="ready")
    assert cli.main(["day", "check"]) == 0
