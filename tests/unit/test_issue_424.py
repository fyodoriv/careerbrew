"""Repair a project's watch list without losing its other sources."""

import json
import shlex

import pytest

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
    projects.check("demo", url, "synthetic status")
    projects.set_reference("demo", url)
    original = projects.show("demo")["sources"]
    assert cli.main(["work", "project", "source", "demo", "--remove", url]) == 0
    (undo,) = [line for line in capsys.readouterr().out.splitlines() if line.startswith("undo: ")]
    command = shlex.split(undo.removeprefix("undo: "))
    assert command[0] == "careerbrew"
    assert cli.main(command[1:]) == 0
    assert projects.show("demo")["sources"] == original
    assert cli.main(command[1:]) != 0


def test_undo_cannot_overwrite_a_later_removal_or_readded_source(home):
    projects.add("demo")
    projects.add_source("demo", "repo", "sample/site")
    projects.add_source("demo", "url", "sample/site")
    with pytest.raises(projects.ProjectError, match="multiple sources"):
        projects.remove_source("demo", "sample/site")
    first = projects.remove_source("demo", "sample/site", "repo")
    second = projects.remove_source("demo", "sample/site", "url")
    with pytest.raises(projects.ProjectError, match="no longer available"):
        projects.restore_source("demo", first)
    projects.add_source("demo", "url", "sample/site")
    with pytest.raises(projects.ProjectError, match="already been added"):
        projects.restore_source("demo", second)


def test_absorb_preserves_pages_links_even_with_an_item_shaped_path(home):
    url = "https://github.example.com/pages/demo/issues/42/report.html?q=1#section"
    projects.add("demo")
    assert research.github_item(url) is None
    result = research.absorb(url, "demo", read_allowed=False)
    assert (result["kind"], result["ref"]) == ("url", url)
    assert projects.show("demo")["sources"][0]["ref"] == url
