"""Unit tests for scripts/release-on-need.py (issue #870)."""

from __future__ import annotations

import importlib.util
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "release-on-need.py"
SPEC = importlib.util.spec_from_file_location("release_on_need", SCRIPT)
assert SPEC and SPEC.loader
ron = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = ron
SPEC.loader.exec_module(ron)

TIP = "a" * 40
OLD = "b" * 40


def _outputs(path: Path) -> dict[str, str]:
    if not path.exists():
        return {}
    return dict(line.split("=", 1) for line in path.read_text(encoding="utf-8").splitlines() if "=" in line)


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("0.0.0", (0, 0, 0)),
        ("v1.2.3", (1, 2, 3)),
        ("0.10.0", (0, 10, 0)),
        ("1.2", None),
        ("v1.2.3-rc1", None),
        ("v01.2.3", None),
        ("archive/ci-cache-rust-trial", None),
        ("pre-revamp-2026-12", None),
        ("", None),
    ],
)
def test_parse_version_accepts_only_plain_semver(text, expected):
    assert ron.parse_version(text) == expected


@pytest.mark.parametrize(
    ("subject", "expected"),
    [
        ("feat: add a thing", "feat"),
        ("feat(web): add a thing", "feat"),
        ("fix: repair a thing", "fix"),
        ("fix(cli): repair a thing", "fix"),
        ("perf: speed up a thing", "perf"),
        ("perf(db): speed up a thing", "perf"),
        ("feat!: break the api", "breaking"),
        ("fix(core)!: break the api", "breaking"),
        ("chore!: drop node 18", "breaking"),
        ("BREAKING CHANGE: config moved", "breaking"),
        ("docs: update readme", None),
        ("chore: bump deps", None),
        ("test: add a test", None),
        ("refactor: tidy up", None),
        ("ci: adjust workflow", None),
        ("style: whitespace", None),
        ("revert: undo a thing", None),
        ("feature: not the feat type", None),
        ("feat:no space after colon", None),
        ("Update stuff", None),
        ("", None),
    ],
)
def test_classify_commit_headers(subject, expected):
    assert ron.classify_commit(subject) == expected


def test_classify_commit_reads_breaking_change_footers():
    assert ron.classify_commit("refactor: move config", "Some details.\n\nBREAKING CHANGE: settings.yaml moved") == "breaking"
    assert ron.classify_commit("fix: adjust parser", "BREAKING-CHANGE: old flag removed") == "breaking"
    assert ron.classify_commit("docs: explain migration", "mentions BREAKING CHANGE: inline only") is None


def test_breaking_bumps_minor_while_0x_and_major_otherwise():
    commits = [ron.Commit("1", "feat!: drop old config")]
    assert ron.plan_release(commits, ["v0.4.2"], "0.4.2").version == "0.5.0"
    assert ron.plan_release(commits, ["v1.4.2"], "1.4.2").version == "2.0.0"


def test_feat_bumps_minor_and_fix_or_perf_bump_patch():
    assert ron.plan_release([ron.Commit("1", "feat: x")], ["v0.4.2"], "0.4.2").version == "0.5.0"
    assert ron.plan_release([ron.Commit("1", "feat: x")], ["v1.4.2"], "1.4.2").version == "1.5.0"
    assert ron.plan_release([ron.Commit("1", "fix: x")], ["v0.4.2"], "0.4.2").version == "0.4.3"
    assert ron.plan_release([ron.Commit("1", "perf: x")], ["v1.4.2"], "1.4.2").version == "1.4.3"


def test_highest_bump_wins_across_commits():
    mixed = [ron.Commit("1", "docs: a"), ron.Commit("2", "fix: b"), ron.Commit("3", "feat: c")]
    plan = ron.plan_release(mixed, ["v0.1.0"], "0.1.0")
    assert (plan.version, plan.bump) == ("0.2.0", "minor")
    mixed.append(ron.Commit("4", "chore!: drop python 3.11"))
    plan = ron.plan_release(mixed, ["v0.1.0"], "0.1.0")
    assert (plan.version, plan.bump) == ("0.2.0", "minor")
    plan = ron.plan_release(mixed, ["v1.1.0"], "1.1.0")
    assert (plan.version, plan.bump) == ("2.0.0", "major")


def test_latest_semver_tag_wins_numerically_and_non_semver_tags_are_ignored():
    tags = ["v0.2.0", "v0.10.0", "archive/ci-cache-rust-trial", "pre-revamp-2026-12", "v9.0.0-rc1"]
    plan = ron.plan_release([ron.Commit("1", "fix: x")], tags, "0.10.0")
    assert (plan.previous_tag, plan.version, plan.tag) == ("v0.10.0", "0.10.1", "v0.10.1")


def test_nothing_to_release_cases():
    assert ron.plan_release([], ["v0.1.0"], "0.1.0") is None
    only_other = [ron.Commit("1", "docs: a"), ron.Commit("2", "chore: b"), ron.Commit("3", "test: c")]
    assert ron.plan_release(only_other, ["v0.1.0"], "0.1.0") is None
    assert ron.plan_release(only_other, [], "0.1.0") is None
    assert ron.plan_release([ron.Commit("1", "not conventional")], ["v0.1.0"], "0.1.0") is None


def test_first_release_uses_pyproject_version_and_never_tags_below_it():
    commits = [ron.Commit("1", "feat: initial public feature")]
    plan = ron.plan_release(commits, ["archive/old"], "0.1.0")
    assert (plan.previous_tag, plan.version, plan.bump) == (None, "0.1.0", "pyproject")
    bumped = ron.plan_release([ron.Commit("2", "fix: x")], ["v0.1.0"], "0.3.0")
    assert (bumped.previous_tag, bumped.version, bumped.bump) == ("v0.1.0", "0.3.0", "pyproject")


def test_build_notes_uses_commit_subjects_only_and_escapes_html():
    commits = [
        ron.Commit("a" * 40, "feat: add <script>alert(1)</script> & more", "body must never appear"),
        ron.Commit("b" * 40, "fix: repair\n\x1b[31mred\x1b[0m", "CANARY-PERSON-7Q"),
        ron.Commit("c" * 40, "refactor!: move store", "BREAKING CHANGE: secret footer detail"),
        ron.Commit("d" * 40, "perf: cache reads"),
        ron.Commit("e" * 40, "docs: update guide"),
    ]
    plan = ron.plan_release(commits, ["v0.1.0"], "0.1.0")
    notes = ron.build_notes(plan, "example/careerbrew")
    assert "### Breaking changes" in notes and "### Features" in notes and "### Fixes" in notes
    assert "### Performance" in notes and "### Other changes" in notes
    assert "&lt;script&gt;alert(1)&lt;/script&gt; &amp; more" in notes
    assert "\x1b" not in notes and "\nred" not in notes
    assert "body must never appear" not in notes
    assert "CANARY-PERSON-7Q" not in notes
    assert "secret footer detail" not in notes
    assert "https://github.com/example/careerbrew/compare/v0.1.0...v0.2.0" in notes


def _check(name, status="completed", conclusion="success", run_id=1):
    return {"id": run_id, "name": name, "status": status, "conclusion": conclusion}


def _green_runs():
    return [
        _check("gate (ubuntu-24.04)", run_id=1),
        _check("public-readiness", run_id=3),
        _check("e2e-1 (ubuntu-24.04) / part", conclusion="skipped", run_id=4),
        _check("checks (ubuntu-24.04) / part", run_id=5),
    ]


def test_evaluate_checks_passes_when_required_checks_are_green_and_allows_a_skipped_part():
    status, detail = ron.evaluate_checks(_green_runs())
    assert status == "pass", detail


@pytest.mark.parametrize(
    "runs",
    [
        [r for r in _green_runs() if r["name"] != "public-readiness"],
        _green_runs()[:1] + [_check("public-readiness", status="queued", conclusion=None, run_id=3)],
        _green_runs()[:1] + [_check("public-readiness", status="in_progress", conclusion=None, run_id=3)],
        _green_runs() + [_check("extra-check", status="in_progress", conclusion=None, run_id=6)],
    ],
    ids=["missing-required", "required-queued", "required-in-progress", "extra-pending"],
)
def test_evaluate_checks_waits_for_pending_or_missing_checks(runs):
    status, _ = ron.evaluate_checks(runs)
    assert status == "pending"


@pytest.mark.parametrize("conclusion", ["failure", "cancelled", "timed_out", "action_required"])
def test_evaluate_checks_blocks_on_any_failed_or_cancelled_check(conclusion):
    runs = _green_runs() + [_check("extra-check", conclusion=conclusion, run_id=6)]
    status, detail = ron.evaluate_checks(runs)
    assert status == "blocked" and conclusion in detail
    runs = [_check("gate (ubuntu-24.04)", conclusion=conclusion, run_id=1)] + _green_runs()[1:]
    status, _ = ron.evaluate_checks(runs)
    assert status == "blocked"


def test_the_fallback_required_checks_match_the_branch_rule_and_name_no_mac():
    # CI is Linux only (issue #880). A fallback that still named `gate (macos-15)`
    # would wait forever for a check no workflow on main reports any more.
    assert not [name for name in ron.DEFAULT_REQUIRED_CHECKS if "macos" in name.lower()]
    rule = (ROOT / "docs/ci.md").read_text(encoding="utf-8").split("## Branch rule on `main`", 1)[1].split("```", 2)[1]
    documented = tuple(json.loads(rule.split("<<'JSON'\n", 1)[1].split("\nJSON", 1)[0])["required_status_checks"]["checks"][i]["context"] for i in range(len(ron.DEFAULT_REQUIRED_CHECKS)))
    assert documented == ron.DEFAULT_REQUIRED_CHECKS
    reported = set()
    for name in ("ci.yml", "public-readiness.yml"):
        text = (ROOT / ".github/workflows" / name).read_text(encoding="utf-8")
        reported |= {line.split("name:", 1)[1].strip() for line in text.splitlines() if line.startswith("    name:")}
    assert set(ron.DEFAULT_REQUIRED_CHECKS) <= reported, reported


def test_evaluate_checks_uses_the_latest_run_per_name():
    runs = _green_runs() + [_check("public-readiness", conclusion="failure", run_id=10)]
    assert ron.evaluate_checks(runs)[0] == "blocked"
    runs.append(_check("public-readiness", conclusion="success", run_id=11))
    assert ron.evaluate_checks(runs)[0] == "pass"


def test_evaluate_workflow_run_requires_a_successful_push_to_main_at_its_head():
    push = {"workflow_run": {"event": "push", "head_branch": "main", "conclusion": "success"}}
    assert ron.evaluate_workflow_run("workflow_run", push, TIP, TIP, "success")[0] is True
    assert ron.evaluate_workflow_run("workflow_run", push, OLD, TIP, "success")[0] is False
    assert ron.evaluate_workflow_run("workflow_dispatch", {}, OLD, TIP, "success")[0] is False
    assert ron.evaluate_workflow_run("workflow_dispatch", {}, TIP, TIP, None)[0] is False
    assert ron.evaluate_workflow_run("workflow_dispatch", {}, TIP, TIP, "failure")[0] is False
    red = {"workflow_run": {"event": "push", "head_branch": "main", "conclusion": "failure"}}
    assert ron.evaluate_workflow_run("workflow_run", red, TIP, TIP, "failure")[0] is False
    pr = {"workflow_run": {"event": "pull_request", "head_branch": "feat/x", "conclusion": "success"}}
    assert ron.evaluate_workflow_run("workflow_run", pr, TIP, TIP, "success")[0] is False


def _git(cwd: Path, *args: str) -> str:
    run = subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True, text=True, timeout=30)
    return run.stdout.strip()


def _commit(repo: Path, subject: str, body: str = "") -> str:
    _git(repo, "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-q", "-m", subject, "-m", body)
    return _git(repo, "rev-parse", "HEAD")


def _scratch_repo(tmp_path: Path) -> tuple[Path, Path]:
    origin = tmp_path / "origin.git"
    subprocess.run(["git", "init", "--bare", "-q", "-b", "main", str(origin)], check=True, timeout=30)
    repo = tmp_path / "clone"
    subprocess.run(["git", "clone", "-q", str(origin), str(repo)], check=True, timeout=30)
    _git(repo, "config", "user.name", "Test Author")
    _git(repo, "config", "user.email", "test@example.com")
    _git(repo, "config", "commit.gpgsign", "false")
    (repo / "pyproject.toml").write_text('[project]\nname = "careerbrew"\nversion = "0.1.0"\n', encoding="utf-8")
    _git(repo, "add", "pyproject.toml")
    return origin, repo


def test_plan_cli_on_a_scratch_repo_releases_once_then_says_nothing_to_release(home, tmp_path):
    _, repo = _scratch_repo(tmp_path)
    _commit(repo, "feat: first feature")
    _commit(repo, "docs: readme")
    _git(repo, "push", "-q", "origin", "main")
    notes = tmp_path / "out" / "notes.md"
    out = tmp_path / "gh-output"

    run = subprocess.run(
        [sys.executable, str(SCRIPT), "plan", "--sha", "origin/main", "--repo", "example/careerbrew", "--notes", str(notes), "--github-output", str(out), "--repo-dir", str(repo)],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert run.returncode == 0, run.stderr
    got = _outputs(out)
    assert got["needed"] == "true" and got["tag"] == "v0.1.0" and got["bump"] == "pyproject"
    assert "- feat: first feature" in notes.read_text(encoding="utf-8")

    _git(repo, "tag", "-a", "v0.1.0", "-m", "careerbrew 0.1.0")
    _git(repo, "push", "-q", "origin", "refs/tags/v0.1.0")
    _commit(repo, "docs: only docs since the tag")
    _git(repo, "push", "-q", "origin", "main")
    out.unlink()
    run = subprocess.run(
        [sys.executable, str(SCRIPT), "plan", "--sha", "origin/main", "--repo", "example/careerbrew", "--notes", str(notes), "--github-output", str(out), "--repo-dir", str(repo)],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert run.returncode == 0, run.stderr
    assert _outputs(out) == {"needed": "false"}
    assert "::notice::" in run.stdout and "nothing to release" in run.stdout


def _fake_gh_gate(tmp_path: Path, checks: list[dict], ci_conclusion: str = "success") -> dict[str, str]:
    tools = tmp_path / "bin"
    tools.mkdir(parents=True, exist_ok=True)
    ci = json.dumps({"workflow_runs": [{"id": 5, "status": "completed", "conclusion": ci_conclusion}]})
    protection = json.dumps({"required_status_checks": {"checks": [{"context": name} for name in ron.DEFAULT_REQUIRED_CHECKS]}})
    lines = "\n".join(json.dumps(c) for c in checks)
    (tools / "gh").write_text(
        f"#!/bin/sh\ncase \"$*\" in\n  *ci.yml/runs*) printf '%s\\n' '{ci}' ;;\n  *protection*) printf '%s\\n' '{protection}' ;;\n  *check-runs*) cat <<'EOF'\n{lines}\nEOF\n ;;\n  *) exit 1 ;;\nesac\n",
        encoding="utf-8",
    )
    (tools / "gh").chmod(0o755)
    return {**os.environ, "PATH": f"{tools}{os.pathsep}/usr/bin:/bin"}


def _run_gate(repo: Path, payload: dict, env: dict[str, str], tmp_path: Path) -> tuple[subprocess.CompletedProcess[str], dict[str, str]]:
    event = tmp_path / "event.json"
    event.write_text(json.dumps(payload), encoding="utf-8")
    out = tmp_path / "gate-output"
    run = subprocess.run(
        [
            sys.executable,
            str(SCRIPT),
            "gate",
            "--repo",
            "example/careerbrew",
            "--event",
            payload["event_name"],
            "--event-json",
            str(event),
            "--repo-dir",
            str(repo),
            "--wait-seconds",
            "0",
            "--github-output",
            str(out),
        ],
        env=env,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    return run, _outputs(out)


def test_gate_cli_releases_only_for_green_ci_and_required_checks_on_mains_head(home, tmp_path):
    _, repo = _scratch_repo(tmp_path)
    sha = _commit(repo, "fix: something")
    _git(repo, "push", "-q", "origin", "main")
    payload = {"event_name": "workflow_run", "workflow_run": {"event": "push", "head_branch": "main", "head_sha": sha, "conclusion": "success"}}

    run, got = _run_gate(repo, payload, _fake_gh_gate(tmp_path / "green", _green_runs()), tmp_path / "green")
    assert run.returncode == 0, run.stderr
    assert got == {"release": "true", "sha": sha}

    run, got = _run_gate(repo, payload, _fake_gh_gate(tmp_path / "red-ci", _green_runs(), ci_conclusion="failure"), tmp_path / "red-ci")
    assert run.returncode == 0 and got == {"release": "false"}
    assert "::notice::" in run.stdout

    pending = _green_runs()[:2] + [_check("public-readiness", status="in_progress", conclusion=None, run_id=3)]
    run, got = _run_gate(repo, payload, _fake_gh_gate(tmp_path / "pending", pending), tmp_path / "pending")
    assert run.returncode == 0 and got == {"release": "false"}

    moved = {**payload, "workflow_run": {**payload["workflow_run"], "head_sha": OLD}}
    run, got = _run_gate(repo, moved, _fake_gh_gate(tmp_path / "moved", _green_runs()), tmp_path / "moved")
    assert run.returncode == 0 and got == {"release": "false"}
    assert "not the head of main" in run.stdout


def test_gate_cli_skips_a_failed_workflow_run_without_calling_gh(home, tmp_path):
    _, repo = _scratch_repo(tmp_path)
    sha = _commit(repo, "fix: something")
    _git(repo, "push", "-q", "origin", "main")
    tools = tmp_path / "bin"
    tools.mkdir()
    (tools / "gh").write_text(f"#!/bin/sh\ntouch '{tmp_path}/gh-called'\nexit 1\n", encoding="utf-8")
    (tools / "gh").chmod(0o755)
    env = {**os.environ, "PATH": f"{tools}{os.pathsep}/usr/bin:/bin"}
    for conclusion in ("failure", "cancelled", "skipped"):
        payload = {"event_name": "workflow_run", "workflow_run": {"event": "push", "head_branch": "main", "head_sha": sha, "conclusion": conclusion}}
        run, got = _run_gate(repo, payload, env, tmp_path)
        assert run.returncode == 0 and got == {"release": "false"}
        assert "::notice::" in run.stdout
    assert not (tmp_path / "gh-called").exists()
