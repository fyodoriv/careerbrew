"""Tech Interview Handbook coverage (task handbook-interview-coverage).

scripts/check-handbook-coverage.py must fail whenever an item is missing, listed
twice, lacks a required field, maps to an unknown consumer, claims coverage
without evidence, or the follow-up import task is gone. Each case below breaks
one rule in a scratch copy and expects that rule's FAIL line.
"""

import copy
import importlib.util
import json
import shutil
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[2]
COV = "knowledge/research/tech-interview-handbook-coverage.yaml"
MAN = "knowledge/research/tech-interview-handbook-manifest.json"


def _load(name: str):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), ROOT / "scripts" / f"{name}.py")
    assert spec and spec.loader
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


check_mod = _load("check-handbook-coverage")
gen = _load("gen-handbook-manifest")


@pytest.fixture
def repo(tmp_path: Path) -> Path:
    """A scratch repo with the real coverage, manifest and the folders evidence reads."""
    for rel in (COV, MAN):
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(ROOT / rel, tmp_path / rel)
    for rel in ("skills", "knowledge/cards", "knowledge/exercises", "knowledge/interview", "knowledge/rubrics", "knowledge/ladders", "knowledge/companies"):
        shutil.copytree(ROOT / rel, tmp_path / rel)
    shutil.copy(ROOT / "knowledge/strategy.yaml", tmp_path / "knowledge/strategy.yaml")
    return tmp_path


def _edit(root: Path, fn) -> None:
    p = root / COV
    data = yaml.safe_load(p.read_text(encoding="utf-8"))
    fn(data)
    p.write_text(yaml.safe_dump(data, sort_keys=False), encoding="utf-8")


def _item(data: dict, iid: str) -> dict:
    return next(i for i in data["items"] if i["id"] == iid)


def test_the_committed_coverage_passes_and_covers_every_manifest_item_once():
    problems, data = check_mod.check(ROOT)
    assert problems == []
    man = json.loads((ROOT / MAN).read_text(encoding="utf-8"))
    assert man["count"] == len(man["items"]) == len(data["cov"])
    assert sorted(i["id"] for i in data["cov"]) == sorted(i["id"] for i in man["items"])


def test_the_scratch_copy_passes(repo: Path):
    assert check_mod.check(repo)[0] == []


def test_a_missing_item_fails(repo: Path):
    _edit(repo, lambda d: d["items"].pop(0))
    assert any("has no entry" in p for p in check_mod.check(repo)[0])


def test_a_duplicate_item_fails(repo: Path):
    _edit(repo, lambda d: d["items"].append(copy.deepcopy(d["items"][0])))
    assert any("listed 2 times" in p for p in check_mod.check(repo)[0])


def test_an_id_outside_the_manifest_fails(repo: Path):
    _edit(repo, lambda d: d["items"].append({**copy.deepcopy(d["items"][0]), "id": "tih-made-up"}))
    assert any("tih-made-up: not in the manifest" in p for p in check_mod.check(repo)[0])


@pytest.mark.parametrize("field", ["url", "section", "access", "decision", "reason"])
def test_each_required_field_is_required(repo: Path, field: str):
    _edit(repo, lambda d: _item(d, "tih-resume").pop(field))
    assert any(p.endswith(f"tih-resume: no {field}") for p in check_mod.check(repo)[0])


def test_a_url_that_is_not_the_manifests_fails(repo: Path):
    _edit(repo, lambda d: _item(d, "tih-resume").update(url="https://example.com/resume/"))
    assert any("url is not the manifest" in p for p in check_mod.check(repo)[0])


def test_access_must_agree_with_the_manifest(repo: Path):
    _edit(repo, lambda d: _item(d, "tih-resume-old").update(access="public"))
    assert any("access public but the manifest says unlisted" in p for p in check_mod.check(repo)[0])


def test_an_unknown_consumer_skill_fails(repo: Path):
    _edit(repo, lambda d: _item(d, "tih-resume").update(consumers=["careerbrew-no-such-skill"]))
    assert any("unknown consumer skill" in p for p in check_mod.check(repo)[0])


def test_an_included_item_needs_a_consumer(repo: Path):
    _edit(repo, lambda d: _item(d, "tih-resume").update(consumers=[]))
    assert any("needs >= 1 consumer" in p for p in check_mod.check(repo)[0])


def test_public_cards_need_a_real_deck_and_private_cards_take_none(repo: Path):
    def fn(d):
        _item(d, "tih-system-design")["deck"] = "no-such-deck"
        _item(d, "tih-resume")["deck"] = "behavioural"

    _edit(repo, fn)
    problems = check_mod.check(repo)[0]
    assert any("tih-system-design: public cards need a deck" in p for p in problems)
    assert any("tih-resume: private cards take no public deck" in p for p in problems)


def test_coverage_needs_evidence_that_matches_and_a_title_is_not_enough(repo: Path):
    def fn(d):
        _item(d, "tih-algorithms-trie")["evidence"] = [{"path": "knowledge/exercises", "match": "^pattern: suffix automata$"}]
        _item(d, "tih-algorithms-heap").pop("evidence")

    _edit(repo, fn)
    problems = check_mod.check(repo)[0]
    assert any("tih-algorithms-trie: evidence" in p and "no line matching" in p for p in problems)
    assert any("tih-algorithms-heap: covered needs evidence" in p for p in problems)


@pytest.mark.parametrize("pattern", [r"\S", ".", ".*"])
def test_trivial_evidence_fails(repo: Path, pattern: str):
    def fn(d):
        _item(d, "tih-algorithms-trie")["evidence"] = [{"path": "knowledge/rubrics/coding.yaml", "match": pattern}]

    _edit(repo, fn)
    assert any("tih-algorithms-trie: trivial evidence" in p for p in check_mod.check(repo)[0])


def test_evidence_never_reads_private_data_or_leaves_the_repo(repo: Path):
    (repo / "private").mkdir()
    (repo / "private" / "notes.md").write_text("pattern: anything\n", encoding="utf-8")
    assert not check_mod.evidence_ok(repo, "private", "anything")
    assert not check_mod.evidence_ok(repo, "../", ".")


def test_a_long_reason_fails_so_no_page_text_is_pasted(repo: Path):
    _edit(repo, lambda d: _item(d, "tih-resume").update(reason="x" * 161))
    assert any("reason is over 160 characters" in p for p in check_mod.check(repo)[0])


def test_a_revision_that_differs_from_the_manifest_fails(repo: Path):
    _edit(repo, lambda d: d["source"].update(revision="0" * 40))
    assert any("differs from the manifest" in p for p in check_mod.check(repo)[0])


def test_the_follow_up_import_task_and_its_issue_must_be_named(repo: Path):
    _edit(repo, lambda d: d.update(follow_up_issue="not-a-number"))
    assert any("follow_up_issue must be" in p for p in check_mod.check(repo)[0])
    _edit(repo, lambda d: d.pop("follow_up_task"))
    assert any("follow_up_task must name" in p for p in check_mod.check(repo)[0])


def test_the_manifest_holds_ids_paths_and_urls_only():
    man = json.loads((ROOT / MAN).read_text(encoding="utf-8"))
    assert man["revision"] == yaml.safe_load((ROOT / COV).read_text(encoding="utf-8"))["source"]["revision"]
    for it in man["items"]:
        assert set(it) == {"id", "path", "blob", "kind", "github_url", "site_url", "in_sidebar"}
        assert it["github_url"] == f"https://github.com/{gen.REPO}/blob/{man['revision']}/{it['path']}"


def test_the_generator_names_and_routes_pages_like_the_site():
    assert gen.item_id("apps/website/contents/algorithms/array.md") == "tih-algorithms-array"
    assert gen.item_id("apps/website/README.md") == "tih-apps-website-readme"
    assert gen.item_id("README.md") == "tih-readme"
    assert gen.kind_of("apps/website/contents/_courses/AlgorithmCourses.md") == "partial"
    assert gen.kind_of("apps/website/contents/algorithms/__template__.md") == "partial"
    assert gen.kind_of("apps/website/blog/2020-05-28-x.md") == "blog"
    page = "apps/website/contents/resume-old.md"
    assert gen.site_url(page, "guide", {"slug": "resume-overview"}) == f"{gen.SITE}/resume-overview/"
    assert gen.site_url("apps/website/contents/algorithms/tree.md", "guide", {"id": "tree"}) == f"{gen.SITE}/algorithms/tree/"
    assert gen.site_url("apps/website/blog/2020-05-28-x.md", "blog", {}) == f"{gen.SITE}/blog/2020/05/28/x/"
    assert gen.front_matter("---\nid: a\nslug: /b\ntitle: T\n---\nbody") == {"id": "a", "slug": "/b"}
