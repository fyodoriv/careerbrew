"""Issue 418. A team settings file belongs to the plugin that declares it."""

import pytest

from careerbrew import plugins
from careerbrew.cli import main


def test_install_and_recheck_two_team_file(home, tmp_path):
    root = tmp_path / "example-plugin"
    root.mkdir()
    (root / plugins.MANIFEST).write_text("name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\n")
    (root / "teams.yaml").write_text("team-a: {work_start: '07:30'}\nteam-b: {work_start: '10:30'}\n")
    assert main(["plugin", "add", str(root)]) == 0
    (entry,) = plugins.installed()
    assert entry["manifest"]["team_settings"] == "teams.yaml"
    (home / "plugins" / "example-plugin" / "teams.yaml").write_text("team-a: []\n")
    with pytest.raises(plugins.PluginError, match="team_settings"):
        plugins.installed()


@pytest.mark.parametrize("body", ["[team-a]", "team-a: 3", "1: {}", "team-a: {1: true}", "team-a: [", "null"])
def test_invalid_team_file(tmp_path, body):
    (tmp_path / "teams.yaml").write_text(body)
    with pytest.raises(plugins.PluginError, match="team_settings"):
        plugins.validate_manifest({"name": "example-plugin", "version": "1", "team_settings": "teams.yaml"}, tmp_path)


@pytest.mark.parametrize("ref", [None, [], "", "missing.yaml", ".", "../teams.yaml"])
def test_invalid_team_reference(tmp_path, ref):
    root = tmp_path / "source"
    root.mkdir()
    (tmp_path / "teams.yaml").write_text("team-a: {}")
    with pytest.raises(plugins.PluginError, match="team_settings"):
        plugins.validate_manifest({"name": "example-plugin", "version": "1", "team_settings": ref}, root)


def test_select_switch_and_override_schedule(home, tmp_path, capsys):
    from careerbrew import config
    from careerbrew.day import planner

    root = tmp_path / "example-plugin"
    root.mkdir()
    (root / plugins.MANIFEST).write_text("name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {work_start: '08:00'}\n")
    (root / "teams.yaml").write_text("team-a: {work_start: '07:30'}\nteam-b: {work_start: '10:30'}\n")
    assert config.get("work_start") == "09:00"
    assert main(["plugin", "add", str(root)]) == 0
    assert config.get("work_start") == "08:00"
    assert main(["settings", "team", "team-a"]) == 0
    assert planner.settings()["work_start"] == "07:30"
    config.set_value("work_start", "09:00")
    assert main(["settings", "team", "team-b"]) == 0
    assert config.get("work_start") == "09:00"
    config.unset("work_start")
    assert main(["settings", "team", "missing"]) != 0
    output = capsys.readouterr()
    assert "fix:" in output.out + output.err
    assert config.get("work_start") == "10:30"


def test_refresh_and_removal_preserve_explicit_level(home, tmp_path):
    from careerbrew import config
    from careerbrew.work import ladder_grade

    root = tmp_path / "example-plugin"
    root.mkdir()
    (root / plugins.MANIFEST).write_text("name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {ladder: example, target_level: principal}\n")
    (root / "teams.yaml").write_text("team-a: {target_level: staff}\n")
    config.set_value("target_level", "senior")
    plugins.add(str(root))
    assert main(["settings", "team", "team-a"]) == 0
    plugins.refresh()
    assert ladder_grade.target() == ("example", "senior")
    config.unset("target_level")
    assert ladder_grade.target() == ("example", "staff")
    plugins.remove("example-plugin")
    assert ladder_grade.target() == ("generic-swe", "senior")
