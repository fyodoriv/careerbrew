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


def test_padding_is_not_identity_for_report_and_tracker_numbers():
    assert cops.report_id("007") == cops.report_id("7") == cops.report_id("#7") == "7"


def test_the_tracker_maps_columns_by_header_name_and_skips_the_separator():
    rows = cops.tracker(FIXTURE)
    assert [(r["num"], r["company"], r["status"], r["score"]) for r in rows] == [("1", "Example Shop", "Applied", 4.6), ("2", "Synthetic Labs", "Interview", 3.8)]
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
    assert cli.main(["ops", "status", "--json"]) == 0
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
