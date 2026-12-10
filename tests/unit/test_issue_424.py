"""Repair a project's watch list without losing its other sources."""

import json
import shlex

from careerbrew import cli
from careerbrew.work import projects, research


def test_replace_bad_repo_with_exact_pages_url(home, capsys):
    name = "demo"
    url = "https://github.example.com/pages/sample/site/index.html?view=full#top"
    projects.add(name)
    projects.add_source(name, "repo", "pages/sample")
    projects.add_source(name, "tracker", "PROJ-12")
    assert cli.main(["work", "project", "source", name, "--remove", "pages/sample"]) == 0
    assert research.detect(url) == ("url", url)
    assert cli.main(["work", "project", "source", name, "repo", url]) == 0
    capsys.readouterr()
    assert cli.main(["work", "project", "list", "--json"]) == 0
    (project,) = json.loads(capsys.readouterr().out)
    assert [(s["kind"], s["ref"]) for s in project["sources"]] == [("tracker", "PROJ-12"), ("url", url)]


def test_remove_prints_replayable_undo(home, capsys):
    projects.add("demo")
    url = "https://example.com/doc?q='abc'&version=1"
    projects.add_source("demo", "url", url)
    assert cli.main(["work", "project", "source", "demo", "--remove", url]) == 0
    (undo,) = [line for line in capsys.readouterr().out.splitlines() if line.startswith("undo: ")]
    command = shlex.split(undo.removeprefix("undo: "))
    assert command[0] == "careerbrew"
    assert cli.main(command[1:]) == 0
    assert projects.show("demo")["sources"][0]["ref"] == url
