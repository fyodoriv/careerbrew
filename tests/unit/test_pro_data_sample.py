"""The free Pro data sample (issue #306): a plugin folder read through the plugin path, and one static waitlist link.

Hypothesis: with a sample in the tool and a link on two pages, a visitor who comes from the tool is possible.
These cases check the two parts that make it possible: the sample loads, and the link shows only when `pro_data_url` is set.
"""

import re

import pytest

from careerbrew import config, interview, paths, plugins, store
from careerbrew.cli import main
from careerbrew.work import promo

SAMPLE = paths.REPO_ROOT / "knowledge" / "research" / "pro-data-sample"
LOOPS = ("datadog", "gitlab", "stripe")
LINK = "https://example.com/pro-data?from=careerbrew&x=1"


def _yaml(path):
    return store.read_yaml(path, {})


@pytest.fixture
def sample(home):
    plugins.add(str(SAMPLE))
    return plugins.installed()[0]


def test_sample_loads_through_the_plugin_path(sample):
    assert sample["name"] == "pro-data-sample"
    assert plugins.verify() == [("pro-data-sample", True)]
    ladder = promo.ladders()["gitlab-backend"]
    assert ladder["origin"] == "plugin:pro-data-sample"
    assert ladder["levels"] == ["intermediate", "senior", "staff"]
    assert all(set(c["expect"]) == set(ladder["levels"]) for c in ladder["competencies"])
    assert all(set(c["descriptions"]) == set(ladder["levels"]) for c in ladder["competencies"])
    assert promo.assess("gitlab-backend", "staff")["level"] == "staff"
    for company in LOOPS:
        found = interview.find_company(company)
        assert found and found["changelog"], company


def test_every_sample_loop_has_a_dated_changelog_line_and_known_sources():
    known = interview.sources()
    for company in LOOPS:
        data = _yaml(SAMPLE / "knowledge" / "companies" / f"{company}.yaml")
        assert data["changelog"] and all(re.fullmatch(r"\d{4}-\d{2}-\d{2}", str(row["date"])) and row["text"] for row in data["changelog"])
        assert data["loop"] and all(step["sources"] for step in data["loop"])
        cited = {sid for step in data["loop"] for sid in step["sources"]} | set(data.get("sources", []))
        assert cited <= set(known), sorted(cited - set(known))
    assert _yaml(SAMPLE / "ladders" / "gitlab-backend.yaml")["changelog"]


@pytest.mark.parametrize("company", LOOPS)
def test_sample_loop_equals_the_base_loop_apart_from_its_changelog(company):
    sample = _yaml(SAMPLE / "knowledge" / "companies" / f"{company}.yaml")
    base = _yaml(paths.REPO_ROOT / "knowledge" / "companies" / f"{company}.yaml")
    sample.pop("changelog")
    assert sample == base, f"re-copy knowledge/companies/{company}.yaml into the sample (keep its changelog)"


def test_pro_data_url_is_empty_by_default_and_shows_nothing(sample, capsys):
    assert config.get("pro_data_url") == ""
    assert main(["work", "promo", "--ladder", "gitlab-backend", "--level", "senior"]) == 0
    assert main(["interview", "gitlab"]) == 0
    capsys.readouterr()
    assert "waitlist" not in paths.sub("out", "promo-gitlab-backend-senior.html").read_text(encoding="utf-8")
    assert "waitlist" not in paths.sub("out", "interview-gitlab.md").read_text(encoding="utf-8")


def test_pro_data_url_shows_one_static_link_on_both_pages(sample, capsys):
    config.set_value("pro_data_url", LINK)
    assert main(["work", "promo", "--ladder", "gitlab-backend", "--level", "senior"]) == 0
    assert main(["interview", "gitlab"]) == 0
    capsys.readouterr()
    page = paths.sub("out", "promo-gitlab-backend-senior.html").read_text(encoding="utf-8")
    assert page.count("<a ") == 1 and 'href="https://example.com/pro-data?from=careerbrew&amp;x=1"' in page
    guide = paths.sub("out", "interview-gitlab.md").read_text(encoding="utf-8")
    assert guide.count(LINK) == 1


@pytest.mark.parametrize("raw", ["javascript:alert(1)", "example.com/pro-data", "https://", "https://a b", 'https://a"b', "https://a<b>", "ftp://example.com"])
def test_pro_data_url_refuses_anything_but_one_plain_http_link(home, raw):
    with pytest.raises(ValueError, match="http"):
        config.set_value("pro_data_url", raw)
    assert config.get("pro_data_url") == ""


def test_pro_data_url_can_be_cleared(home):
    config.set_value("pro_data_url", LINK)
    config.set_value("pro_data_url", "")
    assert config.get("pro_data_url") == ""
