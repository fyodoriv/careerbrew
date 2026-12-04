"""careerbrew wraps career-ops (US-126): the manifest maps every feature of the pinned release."""

from __future__ import annotations

import json
import subprocess
from pathlib import Path
from types import SimpleNamespace

import pytest

from careerbrew.jobs import career_ops as cops


def _checkout(tmp_path: Path, scripts: list[str], modes: list[str]) -> Path:
    root = tmp_path / "career-ops"
    (root / "modes" / "interview").mkdir(parents=True)
    (root / "modes" / "regional").mkdir()
    (root / "modes" / "de").mkdir()
    (root / "package.json").write_text(json.dumps({"scripts": {s: "node x.mjs" for s in scripts}}))
    for m in modes:
        (root / "modes" / f"{m}.md").write_text(f"# Mode: {m}\n")
    for f in ("_shared.md", "README.md", "interview/README.md"):
        (root / "modes" / f).write_text("x\n")
    (root / "modes" / "interview" / "practice.md").write_text("x\n")
    (root / "modes" / "regional" / "eu-swe.md").write_text("x\n")
    return root


def test_the_manifest_maps_every_feature_of_the_pinned_release_and_nothing_else():
    cov = cops.coverage(cops.locked_features(), cops.manifest())
    assert cov["unmapped"] == [], "a career-ops feature has no line in config/career-ops.yaml"
    assert cov["stale"] == [], "config/career-ops.yaml maps a feature the pinned release does not have"
    assert cov["invalid"] == [], "every feature needs via run, mode, or skip with a why"
    assert cov["mapped"] == cov["total"] > 100


def test_the_pin_names_a_release_tag_and_a_full_commit():
    m = cops.manifest()
    assert m["tag"].startswith("career-ops-v")
    assert len(m["commit"]) == 40 and int(m["commit"], 16) >= 0
    assert m["upstream"] == "https://github.com/career-ops-hq/career-ops.git"


def test_features_are_scripts_routable_modes_and_language_sets_not_shared_context(tmp_path):
    root = _checkout(tmp_path, ["scan", "tracker"], ["oferta", "deep"])
    assert cops.upstream_features(root) == [
        "lang:de",
        "mode:deep",
        "mode:eu-swe",
        "mode:interview/practice",
        "mode:oferta",
        "script:scan",
        "script:tracker",
    ]


def test_a_new_upstream_feature_is_reported_unmapped_and_a_dropped_one_stale():
    m = {"features": {"script:scan": {"via": "run"}, "script:gone": {"via": "run"}}}
    cov = cops.coverage(["script:scan", "script:new"], m)
    assert cov["unmapped"] == ["script:new"]
    assert cov["stale"] == ["script:gone"]
    assert cov["mapped"] == 1 and cov["reachable"] == 1


def test_a_skip_without_a_reason_is_invalid_and_does_not_count_as_reachable():
    m = {"features": {"script:star": {"via": "skip"}, "script:lint": {"via": "skip", "why": "upstream's own checks"}}}
    cov = cops.coverage(["script:star", "script:lint"], m)
    assert cov["invalid"] == ["script:star"]
    assert cov["reachable"] == 0


def test_careerbrew_never_runs_a_feature_that_posts_for_the_owner():
    f = cops.manifest()["features"]
    for name in ("script:star", "script:manifesto", "script:update", "mode:update"):
        assert f[name]["via"] == "skip" and f[name]["why"]


def test_run_passes_the_script_to_npm_with_the_careerbrew_data_root(tmp_path, monkeypatch):
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path / "home"))
    install_dir = tmp_path / "code"
    install_dir.mkdir()
    (install_dir / "package.json").write_text("{}")
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(install_dir))
    calls = []

    def runner(cmd, **kw):
        calls.append((cmd, kw))
        return SimpleNamespace(returncode=3)

    assert cops.run("scan", ["--dry-run"], runner) == 3
    cmd, kw = calls[0]
    assert cmd == ["npm", "run", "--silent", "scan", "--", "--dry-run"]
    assert kw["cwd"] == install_dir
    assert kw["env"]["CAREER_OPS_ROOT"] == str(tmp_path / "home" / "career-ops")


def test_run_refuses_unknown_and_skipped_scripts_before_calling_npm(tmp_path, monkeypatch):
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(tmp_path))
    (tmp_path / "package.json").write_text("{}")

    def runner(cmd, **kw):
        raise AssertionError("npm must not run")

    with pytest.raises(cops.CareerOpsError, match="not a career-ops script"):
        cops.run("no-such-script", [], runner)
    with pytest.raises(cops.CareerOpsError, match="never posts for you"):
        cops.run("star", [], runner)


def test_run_without_an_install_says_how_to_install(tmp_path, monkeypatch):
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(tmp_path / "missing"))
    with pytest.raises(cops.CareerOpsError, match="careerbrew ops install"):
        cops.run("scan", [], lambda *a, **k: None)


def test_install_refuses_a_checkout_at_another_commit(tmp_path, monkeypatch):
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path / "home"))
    code = tmp_path / "code"
    code.mkdir()
    (code / "package.json").write_text("{}")
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(code))
    monkeypatch.setattr(cops.shutil, "which", lambda name: "/usr/bin/node")

    def runner(cmd, **kw):
        if cmd[:2] == ["node", "--version"]:
            return SimpleNamespace(returncode=0, stdout="v24.1.0\n")
        if "rev-parse" in cmd:
            return SimpleNamespace(returncode=0, stdout="0" * 40 + "\n")
        raise AssertionError(f"unexpected {cmd}")

    with pytest.raises(cops.CareerOpsError, match="not the pinned"):
        cops.install(runner)


def test_install_turns_off_the_community_asks_and_needs_node_22(tmp_path, monkeypatch):
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path / "home"))
    code = tmp_path / "code"
    code.mkdir()
    (code / "package.json").write_text("{}")
    (code / ".git").mkdir()
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(code))
    monkeypatch.setattr(cops.shutil, "which", lambda name: "/usr/bin/node")
    pinned = cops.manifest()["commit"]
    seen = []

    def runner(cmd, **kw):
        seen.append(cmd[0])
        if cmd[:2] == ["node", "--version"]:
            return SimpleNamespace(returncode=0, stdout="v22.13.0\n")
        if "rev-parse" in cmd:
            return SimpleNamespace(returncode=0, stdout=pinned + "\n")
        return SimpleNamespace(returncode=0, stdout="")

    st = cops.install(runner)
    assert "npm" in seen and st["installed"] and st["head_matches"]
    assert (tmp_path / "home" / "career-ops" / "data" / ".community-asks" / "off").is_file()

    def old_node(cmd, **kw):
        return SimpleNamespace(returncode=0, stdout="v20.11.0\n")

    with pytest.raises(cops.CareerOpsError, match="Node 22.13"):
        cops.install(old_node)


def test_the_drift_workflow_compares_the_latest_release_with_the_lock():
    wf = Path(cops.paths.REPO_ROOT / ".github" / "workflows" / "career-ops-drift.yml").read_text()
    assert "schedule:" in wf and "releases/latest" in wf
    assert "careerbrew ops coverage" in wf or "ops coverage" in wf
    assert "--label tasks.md" in wf


def test_coverage_cli_exits_1_on_an_unmapped_checkout_feature(tmp_path):
    root = _checkout(tmp_path, ["brand-new-script"], [])
    r = subprocess.run(
        ["python", "-m", "careerbrew", "ops", "coverage", "--checkout", str(root), "--json"],
        capture_output=True,
        text=True,
        check=False,
        env={**cops.os.environ, "CAREERBREW_HOME": str(tmp_path / "h")},
    )
    assert r.returncode == 1
    assert "script:brand-new-script" in json.loads(r.stdout)["unmapped"]
