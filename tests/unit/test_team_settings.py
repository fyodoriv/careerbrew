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
