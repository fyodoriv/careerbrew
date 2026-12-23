"""Keep the live Python reader guard while absorb can run in Python."""

from careerbrew.work import projects, research


def test_absorb_preserves_pages_links_even_with_an_item_shaped_path(home):
    url = "https://github.example.com/pages/demo/issues/42/report.html?q=1#section"
    projects.add("demo")
    assert research.github_item(url) is None
    result = research.absorb(url, "demo", read_allowed=False)
    assert (result["kind"], result["ref"]) == ("url", url)
    assert projects.show("demo")["sources"][0]["ref"] == url
