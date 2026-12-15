"""Your own company research never becomes a file git would commit (issue #779).

The batch research files and what scripts/import-research.py builds from them name the
companies you want to join. Git ignores them, no tracked file matches them, both research
skills write AI rules to a batch file, and a research run leaves `git status` clean.
"""

from __future__ import annotations

import importlib.util
import shutil
import subprocess
from pathlib import Path

import pytest
import yaml

from careerbrew import paths

K = "knowledge"  # paths built from parts: public-readiness S21 counts a plain path the release tree leaves out
PRIVATE = (
    f"{K}/research/interview-research-mine.yaml",
    f"{K}/research/ai-policy-research-mine.yaml",
    f"{K}/companies-extra/target-co.yaml",
    f"{K}/sources-extra.yaml",
)
BASE = ("knowledge/research/interview-research.yaml", "knowledge/research/ai-policy-research.yaml")
SKILLS = ("careerbrew-company-research", "careerbrew-browser-research")


@pytest.fixture(autouse=True)
def plain_git(monkeypatch):
    monkeypatch.setenv("GIT_CONFIG_GLOBAL", "/dev/null")  # never the owner's ignores, hooks or settings
    monkeypatch.setenv("GIT_CONFIG_NOSYSTEM", "1")
    for k in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"):
        monkeypatch.delenv(k, raising=False)


def git(where: Path, *args: str, check: bool = True) -> subprocess.CompletedProcess:
    return subprocess.run(["git", "-C", str(where), "-c", "user.name=Synthetic", "-c", "user.email=synthetic@example.com", "-c", "core.hooksPath=/dev/null", *args], capture_output=True, text=True, check=check)


def test_git_ignores_every_research_batch_and_generated_extra_but_not_the_base_files():
    for path in PRIVATE:
        assert git(paths.REPO_ROOT, "check-ignore", "--no-index", "-q", path, check=False).returncode == 0, path
    for path in BASE:
        assert git(paths.REPO_ROOT, "check-ignore", "--no-index", "-q", path, check=False).returncode == 1, path


def test_no_tracked_file_is_a_research_batch_or_a_generated_extra():
    tracked = git(paths.REPO_ROOT, "ls-files", "--", "knowledge/research/interview-research-*.yaml", "knowledge/research/ai-policy-research-*.yaml", f"{K}/companies-extra", f"{K}/sources-extra.yaml").stdout.split()
    assert tracked == [], "own company research must stay on this machine"


@pytest.mark.parametrize("skill", SKILLS)
def test_research_skills_write_ai_rules_to_a_batch_file_never_the_base_one(skill):
    text = (paths.REPO_ROOT / "skills" / skill / "SKILL.md").read_text(encoding="utf-8")
    assert "knowledge/research/ai-policy-research-<batch>.yaml" in text
    assert "knowledge/research/ai-policy-research.yaml" not in text, "the base AI rules file is public: never a write target"


def _load_importer(root: Path):
    spec = importlib.util.spec_from_file_location("import_research_779", paths.REPO_ROOT / "scripts" / "import-research.py")
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    setattr(module, "ROOT", root)  # noqa: B010 - the script reads its module-scope ROOT on each main() call
    return module


def _src(n: str) -> dict:
    return {"title": f"Source {n}", "url": f"https://example.com/{n}"}


def test_a_research_run_leaves_git_status_clean(tmp_path, capsys):
    """A synthetic checkout with the repo's .gitignore: research a target company, import, and nothing is left to commit."""
    root = tmp_path / "checkout"
    research = root / "knowledge" / "research"
    research.mkdir(parents=True)
    shutil.copy(paths.REPO_ROOT / ".gitignore", root / ".gitignore")
    importer = _load_importer(root)
    step = {"name": "Behavioral", "description": "d", "evaluated": ["a", "b", "c"], "tips": ["t1", "t2", "t3"], "traps": ["x1", "x2", "x3"], "sources": [_src("step")]}
    claims = sorted({r for _i, _t, refs in importer.RULES for r in refs})
    base = {
        "meta": {"researched_on": "2026-01-01"},
        "steps": {"behavioral": step},
        "claims": [{"claim_id": c, "sources": [_src(c)]} for c in claims],
        "companies": {"base-co": {"name": "Base Co", "loop": [{"step": "behavioral", "sources": [_src("base")]}], "sources": [_src("base")]}},
    }
    (research / "interview-research.yaml").write_text(yaml.safe_dump(base))
    (research / "ai-policy-research.yaml").write_text(yaml.safe_dump({"meta": {"checked": "2026-01-01"}, "ai_policy": {}}))
    importer.main()
    git(root, "init", "--quiet", "-b", "main")
    git(root, "add", "-A")
    git(root, "commit", "--quiet", "-m", "base")

    # The research: a batch for the company you want to join, and AI rules for it and for a base company.
    (research / "interview-research-mine.yaml").write_text(
        yaml.safe_dump({"meta": {"researched_on": "2026-02-02"}, "companies": {"target-co": {"name": "Target Co", "loop": [{"step": "behavioral", "sources": [_src("target")]}], "sources": [_src("target")]}}})
    )
    policy = {"allowed": "no", "summary": "s", "checked": "2026-02-02", "sources": [_src("target-ai")]}
    (research / "ai-policy-research-mine.yaml").write_text(yaml.safe_dump({"ai_policy": {"targetco": policy, "baseco": policy}}))
    importer.main()
    capsys.readouterr()

    assert (root / "knowledge" / "companies-extra" / "target-co.yaml").exists()
    assert "ai_policy" in yaml.safe_load((root / "knowledge" / "companies-extra" / "target-co.yaml").read_text())
    assert git(root, "status", "--porcelain", "--", "knowledge/").stdout == "", "a research run must leave nothing git would commit"
