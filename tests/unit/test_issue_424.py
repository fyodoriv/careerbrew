"""Repair a project's watch list without losing its other sources."""

import json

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


def test_absorb_preserves_pages_links_even_with_an_item_shaped_path(home):
    url = "https://github.example.com/pages/demo/issues/42/report.html?q=1#section"
    projects.add("demo")
    assert research.github_item(url) is None
    result = research.absorb(url, "demo", read_allowed=False)
    assert (result["kind"], result["ref"]) == ("url", url)
    assert projects.show("demo")["sources"][0]["ref"] == url
