"""A plugin's omitted step and stale instruction path surface before dispatch."""

from pathlib import Path

from careerbrew import cli, plugins


def test_day_check_reports_dropped_step_and_stale_path(tmp_path, monkeypatch, capsys):
    plugin = tmp_path / "scratch-plugin"
    commands = plugin / "commands"
    commands.mkdir(parents=True)
    (plugin / plugins.MANIFEST).write_text("name: scratch\nversion: 1.0.0\nprovides:\n  commands: commands/\nwork_steps: [/planned]\n")
    agentfile = plugin / "Agentfile.yaml"
    agentfile.write_text("workSteps: [/planned, /omitted]\n")
    (commands / "planned.md").write_text("Read ~/example-resource.md before continuing.\n")
    cli.main(["init"])
    plugins.add(str(plugin))
    monkeypatch.setattr(cli, "may_show_business", lambda: True)
    capsys.readouterr()
    assert cli.main(["day", "check"]) != 0
    output = capsys.readouterr().out
    assert "/omitted" in output
    assert "~/example-resource.md" in output

    agentfile.write_text("workSteps: [/planned]\n")
    (Path.home() / "example-resource.md").touch()
    plugins.add(str(plugin))
    assert cli.main(["day", "check"]) == 0
