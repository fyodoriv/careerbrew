"""Tech Interview Handbook manifest generator (task handbook-interview-coverage).

scripts/gen-handbook-manifest.py writes the committed manifest. The coverage
check itself is native now (`cargo xtask handbook`, tested in
xtask/tests/handbook.rs). These cases keep the generator honest.
"""

import importlib.util
import json
from pathlib import Path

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


gen = _load("gen-handbook-manifest")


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
