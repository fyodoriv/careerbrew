"""careerbrew wraps career-ops (US-126): the manifest maps every feature of the pinned release."""

from __future__ import annotations

import json
import subprocess
from pathlib import Path
from types import SimpleNamespace

import pytest
import yaml

from careerbrew import actions, cli
from careerbrew.jobs import career_ops as cops


def _checkout(tmp_path: Path, scripts: list[str], modes: list[str]) -> Path:
    root = tmp_path / "career-ops"
    (root / "modes" / "interview").mkdir(parents=True)
    (root / "modes" / "regional").mkdir()
    (root / "modes" / "de").mkdir()
    (root / "package.json").write_text(json.dumps({"scripts": {s: "node x.mjs" for s in scripts}}))
    for m in modes:
        (root / "modes" / f"{m}.md").write_text(f"# Mode: {m}\n")
    for f in ("_shared.md", "_onboarding.md", "README.md", "interview/README.md"):
        (root / "modes" / f).write_text("x\n")
    (root / "modes" / "interview" / "practice.md").write_text("x\n")
    (root / "modes" / "regional" / "eu-swe.md").write_text("x\n")
    return root


@pytest.mark.parametrize("output_args", [[], ["--json"]], ids=["text", "json"])
@pytest.mark.parametrize(
    "installed, head_matches, node, expected",
    [
        (False, False, "22.13.0", 1),
        (True, False, "22.13.0", 1),
        (True, True, "22.12.0", 1),
        (True, True, None, 1),
        (True, True, "22.13.0", 0),
    ],
    ids=["absent", "wrong-commit", "old-node", "missing-node", "ready"],
)
def test_status_exit_code(monkeypatch, output_args, installed, head_matches, node, expected):
    state = {
        "installed": installed,
        "head_matches": head_matches,
        "node": node,
        "node_ok": node == "22.13.0",
        "tag": "example",
        "commit": "a" * 40,
        "home": "/example/code",
        "data_root": "/example/data",
        "data_marker": True,
    }
    monkeypatch.setattr(cops, "status", lambda: state)
    assert cli.main(["ops", "status", *output_args]) == expected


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
        "mode:onboarding",
        "script:scan",
        "script:tracker",
    ]


def test_the_onboarding_mode_is_reachable_and_other_shared_context_is_not(tmp_path, monkeypatch):
    # Issue #713: upstream's first-run mode is `modes/_onboarding.md`; it writes portals.yml,
    # without which the first scan fails. `_shared.md` and the rest of `_*.md` stay context.
    root = _checkout(tmp_path, [], [])
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path / "home"))
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(root))
    assert cops.manifest()["features"]["mode:onboarding"]["via"] == "mode"
    assert "mode:onboarding" in cops.locked_features()
    assert cops.mode_file("onboarding") == root / "modes" / "_onboarding.md"
    # The writer finds the data root through the checkout's marker (issue #714), so portals.yml lands there.
    assert cops.marker_ok(root)
    for name in ("_onboarding", "_shared", "shared"):
        with pytest.raises(cops.CareerOpsError, match="not a career-ops mode"):
            cops.mode_file(name)


def test_the_first_run_guides_name_the_onboarding_mode_and_never_the_template_copy():
    # Issue #713: the runbook went from intake straight to scan, and doctor's own fix
    # (`cp templates/portals.example.yml portals.yml`) lands outside the data root.
    root = Path(__file__).resolve().parents[2]
    runbook = (root / "docs" / "career-ops.md").read_text()
    assert runbook.index("ops mode intake") < runbook.index("ops mode onboarding") < runbook.index("ops run scan`, then")
    for rel in ("docs/career-ops.md", "skills/careerbrew-career-ops/SKILL.md"):
        text = (root / rel).read_text()
        assert "careerbrew ops mode onboarding" in text, rel
        assert "<data root>/career-ops" in text, rel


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


def test_the_posting_recheck_the_shortlist_skills_use_stays_runnable():
    # careerbrew-company-shortlist and careerbrew-switch-strategy re-check postings
    # with `careerbrew ops run liveness` (issue #535); a pin that drops or skips it breaks them.
    assert cops.manifest()["features"]["script:liveness"]["via"] == "run"
    for skill in ("careerbrew-company-shortlist", "careerbrew-switch-strategy"):
        text = (Path(__file__).resolve().parents[2] / "skills" / skill / "SKILL.md").read_text()
        assert "careerbrew ops run liveness" in text


def test_the_guides_keep_the_posting_url_list_in_the_career_ops_data_folder():
    # Issue #662: a URL list in the agent's current folder left the owner's target
    # companies as a plaintext file in the repo tree. Every guide names the data folder.
    root = Path(__file__).resolve().parents[2]
    guides = [
        "skills/careerbrew-company-shortlist/SKILL.md",
        "skills/careerbrew-switch-strategy/SKILL.md",
        "docs/career-ops.md",
        "docs/user-stories.md",
        "docs/privacy.md",
    ]
    for rel in guides:
        text = (root / rel).read_text()
        assert "<data root>/career-ops/liveness-urls.txt" in text, rel
        assert "--file urls.txt" not in text, rel
        assert "`urls.txt` in your current folder" not in text, rel
    for rel in guides[:3]:
        assert "delete" in (root / rel).read_text().lower(), rel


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


@pytest.mark.parametrize("joined", [False, True])
def test_liveness_file_is_relative_to_the_caller(tmp_path, monkeypatch, joined):
    checkout = _checkout(tmp_path, ["liveness"], [])
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(checkout))
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path / "home"))
    monkeypatch.chdir(tmp_path)
    urls = Path("posting urls.txt")
    urls.write_text("https://example.com/job/1\n")

    def runner(cmd, **kw):
        assert kw["cwd"] == checkout
        assert cmd == ["npm", "run", "--silent", "liveness", "--", "--no-record", *expected]
        return SimpleNamespace(returncode=1)

    args = [f"--file={urls}"] if joined else ["--file", str(urls)]
    expected = [f"--file={urls.absolute()}"] if joined else ["--file", str(urls.absolute())]
    assert cops.run("liveness", ["--no-record", *args], runner) == 1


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


@pytest.mark.parametrize(("step", "diagnostic"), [("git fetch", "upstream unavailable"), ("npm install", "unsupported engine")])
def test_web_install_shows_child_output_on_failure(tmp_path, monkeypatch, capfd, home, step, diagnostic):
    home.mkdir(exist_ok=True)
    (home / "sensitive-terms.txt").write_text("PROJECTZEBRA\n")
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(tmp_path / "code"))
    monkeypatch.setenv("PATH", str(tmp_path))
    fetch = 'echo "upstream unavailable" >&2; exit 1' if step == "git fetch" else "exit 0"
    for name, body in {
        "node": "echo v22.13.0",
        "git": f"""case "$3" in
            init) echo "starting checkout PROJECTZEBRA" ;;
            fetch) {fetch} ;;
            rev-parse) echo "{cops.manifest()["commit"]}" ;;
        esac""",
        "npm": 'echo "installing packages"; echo "unsupported engine" >&2; exit 1',
    }.items():
        tool = tmp_path / name
        tool.write_text("#!/bin/sh\n" + body + "\n")
        tool.chmod(0o755)

    result = actions.run("ops.install", confirm=True)

    assert result["exit"] == 2
    assert f"{step} failed with exit 1" in result["output"]
    assert result["output"].count(diagnostic) == 1
    assert "starting checkout [REDACTED]" in result["output"]
    assert "PROJECTZEBRA" not in result["output"]
    assert ("installing packages" in result["output"]) == (step == "npm install")
    out, err = capfd.readouterr()
    assert diagnostic not in out + err
    assert "starting checkout" not in out + err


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


def test_install_writes_the_data_root_marker_so_agent_modes_find_it_without_the_env_var(tmp_path, monkeypatch):
    # Agent hosts drop env vars between shell calls; career-ops's own resolver reads
    # `<checkout>/.career-ops-data` next (upstream modes/_shared.md, path-resolver.mjs).
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path / "home"))
    code = tmp_path / "code"
    code.mkdir()
    (code / "package.json").write_text("{}")
    (code / ".git").mkdir()
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(code))
    monkeypatch.setattr(cops.shutil, "which", lambda name: "/usr/bin/node")
    pinned = cops.manifest()["commit"]

    def runner(cmd, **kw):
        if cmd[:2] == ["node", "--version"]:
            return SimpleNamespace(returncode=0, stdout="v22.13.0\n")
        if "rev-parse" in cmd:
            return SimpleNamespace(returncode=0, stdout=pinned + "\n")
        return SimpleNamespace(returncode=0, stdout="")

    assert cops.status(runner)["data_marker"] is False
    st = cops.install(runner)
    marker = code / ".career-ops-data"
    assert marker.read_text(encoding="utf-8").strip() == str(cops.data_root())
    assert Path(marker.read_text(encoding="utf-8").strip()).is_absolute()
    assert st["data_marker"] is True

    # A marker that points elsewhere (an older data root) is not the data root.
    marker.write_text(str(tmp_path / "elsewhere") + "\n", encoding="utf-8")
    assert cops.status(runner)["data_marker"] is False

    # An install made before the marker existed is repaired when an agent asks for a mode.
    marker.unlink()
    (code / "modes").mkdir()
    (code / "modes" / "oferta.md").write_text("# Mode: oferta\n")
    assert cops.mode_file("oferta") == code / "modes" / "oferta.md"
    assert marker.read_text(encoding="utf-8").strip() == str(cops.data_root())


def test_the_drift_workflow_compares_the_latest_release_with_the_lock():
    wf = Path(cops.paths.REPO_ROOT / ".github" / "workflows" / "career-ops-drift.yml").read_text()
    assert "schedule:" in wf and "releases/latest" in wf
    assert "careerbrew ops coverage" in wf or "ops coverage" in wf
    assert "--label tasks.md" in wf


@pytest.mark.parametrize("same_release", [True, False], ids=["ahead-of-tag", "new-release"])
def test_drift_checks_the_pin_until_a_new_release_appears(tmp_path, same_release):
    manifest = cops.manifest()
    tag = manifest["tag"] if same_release else "career-ops-v999.0.0"
    workflow = cops.paths.REPO_ROOT / ".github/workflows/career-ops-drift.yml"
    steps = yaml.safe_load(workflow.read_text())["jobs"]["drift"]["steps"]
    # Run the checkout portion only. Record Git calls without contacting upstream.
    checkout = next(step["run"] for step in steps if "releases/latest" in step.get("run", ""))
    checkout = checkout.split("export CAREERBREW_HOME")[0]
    result = subprocess.run(
        ["bash", "-ec", 'gh() { echo "$LATEST"; }; git() { echo "$*"; }; ' + checkout],
        cwd=cops.paths.REPO_ROOT,
        env={**cops.os.environ, "RUNNER_TEMP": str(tmp_path), "LATEST": tag},
        capture_output=True,
        text=True,
        check=True,
    )
    expected = manifest["commit"] if same_release else f"refs/tags/{tag}"
    calls = result.stdout.splitlines()
    assert " fetch " in calls[-2] and calls[-2].endswith(f" {expected}")
    assert " checkout " in calls[-1] and calls[-1].endswith(" FETCH_HEAD")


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


FIXTURE = Path(__file__).parents[1] / "fixtures" / "career-ops"


def test_reports_read_number_company_role_and_score_from_career_ops_reports():
    rows = cops.reports(FIXTURE)
    assert [r["id"] for r in rows] == ["1", "2", "3"]
    assert rows[0] == {
        "id": "1",
        "company": "Example Shop",
        "role": "Staff Engineer",
        "score": 4.6,
        "url": "https://jobs.example.com/example-shop/staff-engineer",
        "date": "2026-11-20",
        "decision": "Apply",
    }
    assert cops.parse_report("notes.md", "# Evaluation: A — B\n") is None, "a report needs its number"
    assert cops.parse_report("004-x.md", "**Score:** N/A\n") is None, "a report needs a company"


@pytest.mark.parametrize(
    ("score", "want"),
    [("4.2/5", 4.2), ("4,2/5", 4.2), ("3,9 / 5", 3.9), ("2,5/5", 2.5), ("**4,6/5**", 4.6), ("4/5", 4.0), ("N/A", None), ("4.2/50", None)],
)
def test_a_decimal_comma_score_reads_as_career_ops_wrote_it(score, want):
    """Issue 832: career-ops writes `4,2/5` in its nl, de and fr modes; reading it as 2/5 sank a strong job to practice."""
    row = cops.parse_report("004-x.md", f"# Evaluation: Synthetic Co — Staff Engineer\n\n**Score:** {score}\n")
    assert row is not None and row["score"] == want
    tracked = cops.parse_tracker(f"| # | Company | Score |\n|---|---|---|\n| 4 | Synthetic Co | {score} |\n")
    assert tracked[0]["score"] == want


def test_padding_is_not_identity_for_report_and_tracker_numbers():
    assert cops.report_id("007") == cops.report_id("7") == cops.report_id("#7") == "7"


def test_the_tracker_maps_columns_by_header_name_and_skips_the_separator():
    rows = cops.tracker(FIXTURE)
    assert [(r["num"], r["company"], r["status"], r["score"]) for r in rows] == [("1", "Example Shop", "Applied", 4.6), ("2", "Synthetic Labs", "Evaluated", 3.8)]
    moved = cops.parse_tracker("| Company | # | Status | Score |\n|---|---|---|---|\n| Acme | 3 | Offer | — |\n")
    assert moved == [{"company": "Acme", "num": "3", "status": "Offer", "score": None}]


def test_score_separation_is_the_gap_between_the_highest_and_lowest_rated_bands():
    bands = [{"band": "<3.5", "interviewRate": 10}, {"band": "3.5-4.4", "interviewRate": None}, {"band": ">=4.5", "interviewRate": 35}]
    assert cops.score_separation({"verdict": {"kind": "separating"}, "bands": bands}) == 25.0
    inverted = [{"interviewRate": 40}, {"interviewRate": 20}]
    assert cops.score_separation({"verdict": {"kind": "inverted"}, "bands": inverted}) == -20.0


def test_score_separation_is_none_without_data_never_zero():
    assert cops.score_separation(None) is None
    assert cops.score_separation({"verdict": {"kind": "insufficient"}, "bands": [{"interviewRate": 0}, {"interviewRate": 0}]}) is None
    assert cops.score_separation({"verdict": {"kind": "flat"}, "bands": [{"interviewRate": 30}]}) is None


def test_calibrate_is_none_without_career_ops_data_and_on_a_failed_or_slow_run(tmp_path, monkeypatch):
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path / "home"))
    code = tmp_path / "code"
    code.mkdir()
    (code / "calibrate.mjs").write_text("// fake\n")
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(code))
    monkeypatch.setattr(cops.shutil, "which", lambda _name: "/usr/bin/node")
    calls = []

    def never(cmd, **kw):
        calls.append(cmd)
        raise AssertionError("no career-ops data: calibrate must not start Node")

    assert cops.calibrate(never) is None and calls == []
    cops.data_root().mkdir(parents=True)

    def slow(cmd, **kw):
        assert kw["timeout"] == cops.CALIBRATE_TIMEOUT and kw["env"]["CAREER_OPS_ROOT"] == str(cops.data_root())
        raise subprocess.TimeoutExpired(cmd, kw["timeout"])

    assert cops.calibrate(slow) is None
    assert cops.calibrate(lambda cmd, **kw: SimpleNamespace(returncode=1, stdout="")) is None
    good = json.dumps({"verdict": {"kind": "separating"}, "bands": [{"interviewRate": 20}, {"interviewRate": 45}]})
    assert cops.score_separation(cops.calibrate(lambda cmd, **kw: SimpleNamespace(returncode=0, stdout=good))) == 25.0


def test_no_guide_claims_a_pay_floor_check_that_code_runs():
    # Issue #723: the docs said careerbrew's pay check reads `compensation.minimum`,
    # but no careerbrew code reads career-ops's profile. The agent applies the floor
    # during `oferta`; every guide must say so and none may promise a code check.
    root = Path(__file__).resolve().parents[2]
    guides = ["docs/career-ops.md", "skills/careerbrew-career-ops/SKILL.md", "config/career-ops.yaml"]
    for rel in guides:
        text = (root / rel).read_text()
        assert "pay check reads it" not in text, rel
        assert "no code check" in text, rel
    extra = cops.manifest()["features"]["mode:oferta"]["extra"]
    assert "agent" in extra and "no code check" in extra


# ---------- the daily scan (issue #644) ----------

RECEIPT = {
    "version": "careerops.scan.receipt@1",
    "date": "2026-12-28",
    "scanned": 40,
    "skipped": 0,
    "found": 900,
    "filtered": 860,
    "duplicates": 37,
    "added": 3,
    "added_urls": ["https://jobs.example.com/canary-url-1"],
    "errors": [{"company": "CanaryCo", "error": "HTTP 429 canary-text"}],
    "failed_boards": [{"company": "CanaryCo", "reason": "rate limit", "kind": "http"}],
    "dry_run": False,
}


def _installed(tmp_path, monkeypatch) -> Path:
    code = tmp_path / "code"
    code.mkdir()
    (code / "package.json").write_text("{}")
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(code))
    return code


def _scan_runner(calls, stdout, returncode=2):
    def runner(cmd, **kw):
        calls.append((cmd, kw))
        return SimpleNamespace(returncode=returncode, stdout=stdout)

    return runner


def test_parse_receipt_keeps_counts_only_and_ignores_log_lines():
    out = "Scanning 40 boards...\n{not json\n" + json.dumps(RECEIPT) + "\n"
    got = cops.parse_receipt(out)
    assert got == {"scanned": 40, "found": 900, "filtered": 860, "duplicates": 37, "added": 3, "errors": 1, "boards_failed": 1}
    assert "canary" not in json.dumps(got).lower()
    assert cops.parse_receipt('{"version": "other@1", "added": 3}\n') is None
    assert cops.parse_receipt("") is None


def test_a_scan_with_some_failed_boards_is_ok_and_one_that_read_none_failed():
    assert cops.scan_result(cops.parse_receipt(json.dumps(RECEIPT))) == "ok"
    every_board_failed = {**RECEIPT, "scanned": 2, "failed_boards": [{"company": "a"}, {"company": "b"}]}
    assert cops.scan_result(cops.parse_receipt(json.dumps(every_board_failed))) == "failed"
    assert cops.scan_result(None) == "failed"


def test_daily_scan_runs_once_a_day_and_keeps_counts_only(tmp_path, monkeypatch):
    from datetime import datetime

    from careerbrew import config, store

    code = _installed(tmp_path, monkeypatch)
    config.set_value("jobs_scan_daily", "true")
    calls: list = []
    runner = _scan_runner(calls, "log line\n" + json.dumps(RECEIPT) + "\n")
    morning = datetime(2026, 12, 28, 9, 5)
    row = cops.daily_scan(morning, runner)
    assert row["result"] == "ok" and row["added"] == 3 and row["exit"] == 2
    cmd, kw = calls[0]
    assert cmd == ["npm", "run", "--silent", "scan", "--", "--json"]
    assert kw["cwd"] == code and kw["env"]["CAREER_OPS_ROOT"].endswith("career-ops") and kw["timeout"] == cops.SCAN_TIMEOUT
    # The second cycle of the same day runs nothing; the next day runs again.
    assert cops.daily_scan(datetime(2026, 12, 28, 16, 0), runner) is None
    assert len(calls) == 1
    assert cops.daily_scan(datetime(2026, 12, 29, 9, 0), runner)["day"] == "2026-12-29"
    assert len(calls) == 2
    # The record is encrypted and holds no URL, company or error text.
    raw = cops.scan_record_path().read_bytes()
    assert b"canary" not in raw.lower() and b"added" not in raw
    kept = json.dumps(store.read_json(cops.scan_record_path(), {})).lower()
    assert "canary" not in kept and "example.com" not in kept


def test_daily_scan_is_off_by_default_and_never_runs_on_a_corporate_machine(tmp_path, monkeypatch):
    from careerbrew import config, machine

    _installed(tmp_path, monkeypatch)

    def runner(cmd, **kw):
        raise AssertionError("the scan must not run")

    assert cops.daily_scan(runner=runner) is None
    assert not cops.scan_record_path().exists()
    config.set_value("jobs_scan_daily", "true")
    monkeypatch.setattr(machine, "role", lambda: "corporate")
    assert cops.daily_scan(runner=runner) is None


def test_daily_scan_records_a_failure_without_an_install_or_on_a_timeout(tmp_path, monkeypatch):
    from datetime import datetime

    from careerbrew import config

    config.set_value("jobs_scan_daily", "true")
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(tmp_path / "missing"))
    row = cops.daily_scan(datetime(2026, 12, 28, 9, 0), lambda *a, **k: None)
    assert row["result"] == "failed" and row["error"] == "not-installed"
    _installed(tmp_path, monkeypatch)

    def slow(cmd, **kw):
        raise subprocess.TimeoutExpired(cmd, kw["timeout"])

    row = cops.daily_scan(datetime(2026, 12, 29, 9, 0), slow)
    assert row["result"] == "failed" and row["error"] == "timeout"
    status = cops.scan_status(datetime(2026, 12, 29).date())
    assert status["on"] and status["failed_days"] == 2 and status["ok_days"] == 0 and status["last"]["error"] == "timeout"


def test_scan_lag_is_the_median_days_from_posting_to_first_seen():
    from datetime import date

    head = "url\tfirst_seen\tportal\ttitle\tcompany\tstatus\tlocation\tfingerprint\tposted_at"
    rows = [
        "u1\t2026-12-28\tgh\tt\tc\tadded\tl\tf\t2026-12-27",  # 1 day
        "u2\t2026-12-27\tgh\tt\tc\tadded\tl\tf\t2026-12-27",  # 0 days
        "u3\t2026-12-26\tgh\tt\tc\tadded\tl\tf\t2026-12-20",  # 6 days
        "u4\t2026-12-28\tgh\tt\tc\tskipped_title\tl\tf\t2026-12-01",  # not added
        "u5\t2026-12-28\tgh\tt\tc\tadded\tl\tf\t",  # no posted date
        "u6\t2026-12-01\tgh\tt\tc\tadded\tl\tf\t2026-11-01",  # outside the 7 days
    ]
    lag = cops.scan_lag("\n".join([head, *rows]), date(2026, 12, 28))
    assert lag == {"postings": 3, "median_days": 1}
    assert cops.scan_lag("\n".join(rows), date(2026, 12, 28)) == lag  # a file with no header reads by position
    assert cops.scan_lag("", date(2026, 12, 28)) == {"postings": 0, "median_days": None}


def test_ops_status_shows_the_daily_scan(tmp_path, monkeypatch, capsys):
    from careerbrew import cli

    assert cli.main(["ops", "status"]) == 1
    out = capsys.readouterr().out
    assert "daily scan: off (turn on: careerbrew config set jobs_scan_daily true)" in out
    assert "last 7 days: 0 ok, 0 failed; no dated postings yet" in out
    assert cli.main(["ops", "status", "--json"]) == 1  # not installed
    st = json.loads(capsys.readouterr().out)
    assert st["daily_scan"]["on"] is False and st["daily_scan"]["last"] is None


def test_the_watcher_runs_the_daily_scan_and_survives_its_failure(monkeypatch):
    from careerbrew.day import watch

    seen = []
    monkeypatch.setattr(cops, "daily_scan", lambda: {"added": 2, "result": "ok"})
    monkeypatch.setattr(watch, "notify", seen.append)
    watch._daily_scan()
    assert seen == ["Daily job scan: 2 new posting(s) passed your filters. Score them: careerbrew ops mode pipeline"]

    def broken():
        raise RuntimeError("boom")

    monkeypatch.setattr(cops, "daily_scan", broken)
    watch._daily_scan()  # never raises
    assert len(seen) == 1


@pytest.mark.parametrize(("tool", "package"), [("git", "git"), ("npm", "node")])
def test_install_names_the_missing_tool_before_creating_checkout(tmp_path, monkeypatch, tool, package):
    checkout = tmp_path / "checkout"
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(checkout))
    monkeypatch.setattr(cops.shutil, "which", lambda name: None if name == tool else "/bin/" + name)
    monkeypatch.setattr(cops, "node_version", lambda runner: (22, 13))
    with pytest.raises(cops.CareerOpsError, match=rf"{tool}.*brew install {package}"):
        cops.install(lambda *args, **kwargs: pytest.fail("started a subprocess"))
    assert not checkout.exists()


def test_each_reachable_mode_opens_its_prompts(tmp_path, monkeypatch):
    root = _checkout(tmp_path, [], ["oferta", "de/angebot"])
    (root / "modes/de/interview").mkdir()
    (root / "modes/de/interview/practice.md").touch()
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(root))
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path / "home"))
    german = cops.mode_files("de")
    assert cops.marker_ok(root)
    features = cops.upstream_features(root)
    opened = {f: cops.mode_files(f.split(":", 1)[1]) for f in features}
    assert len(opened) == cops.coverage(features, cops.manifest())["reachable"]
    assert opened["lang:de"] == german == [root / "modes/de/angebot.md", root / "modes/de/interview/practice.md"]
    assert all(path.is_file() for paths in opened.values() for path in paths)


def test_ops_action_metadata_matches_the_frozen_successor():
    # The live catalog is checked against the newest successor (test_action_registry.py).
    fixtures = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
    current = json.loads((fixtures / "actions-reference-ops-install-v16.json").read_text())
    previous = json.loads((fixtures / "actions-reference-proof-store-v15.json").read_text())
    changed = [after["name"] for before, after in zip(previous, current, strict=True) if before != after]
    assert changed == ["ops.install", "ops.mode"]
    install = next(action for action in current if action["name"] == "ops.install")
    assert "Chromium" in install["confirm"] and "a few minutes" in install["confirm"]
