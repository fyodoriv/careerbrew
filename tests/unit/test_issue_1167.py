"""Issue #1167 (US-124, US-102): a personal work-session start triggers the weekly dotfiles maintenance pass.

Every entry point (`/work`, `/work setup`, `careerbrew day run`) goes through `day run`, which calls
`dotfiles maintenance work-session` without waiting. Dotfiles owns the profile check, the per-user lock,
the seven-day receipt and the bounded steps (never finance or app deployment).
"""

from __future__ import annotations

import json
import os
import stat
import statistics
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

from careerbrew import cli, events, telemetry
from careerbrew.workday import maintenance, plan

# A synthetic dotfiles entry point with the same lock and seven-day receipt contract as
# dotfiles' `maintenance work-session` (dotfiles #1388). It records every argv it receives.
FAKE_DOTFILES = """#!/usr/bin/env python3
import fcntl, json, os, sys, time
from pathlib import Path

with Path(os.environ["FAKE_DOTFILES_CALLS"]).open("a") as fh:
    fh.write(json.dumps(sys.argv[1:]) + "\\n")
if sys.argv[1:] != ["maintenance", "work-session"]:
    sys.exit(2)
state = Path(os.environ["XDG_STATE_HOME"]) / "dotfiles" / "maintenance"
state.mkdir(parents=True, exist_ok=True)
now = int(time.time())
with (state / "pass.lock").open("a") as lock:
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        sys.exit(0)
    receipt = state / "receipt.json"
    try:
        prev = json.loads(receipt.read_text()) if receipt.exists() else {}
    except ValueError:
        prev = {}
    if now < prev.get("attempted", 0) + 604800:
        sys.exit(0)
    time.sleep(0.2)
    passes = Path(os.environ["FAKE_DOTFILES_PASSES"])
    count = int(passes.read_text()) + 1 if passes.exists() else 1
    passes.write_text(str(count))
    receipt.write_text(json.dumps({"attempted": now, "successful": now, "next_eligible": now + 604800, "status": "succeeded"}))
"""


@pytest.fixture
def fake_dotfiles(tmp_path, monkeypatch):
    cli.main(["init"])
    bin_dir = tmp_path / "fake-dotfiles-bin"
    bin_dir.mkdir()
    exe = bin_dir / "dotfiles"
    exe.write_text(FAKE_DOTFILES)
    exe.chmod(exe.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    calls = tmp_path / "dotfiles-calls.jsonl"
    passes = tmp_path / "dotfiles-passes"
    monkeypatch.setenv("FAKE_DOTFILES_CALLS", str(calls))
    monkeypatch.setenv("FAKE_DOTFILES_PASSES", str(passes))
    monkeypatch.setenv("PATH", str(bin_dir) + os.pathsep + os.environ.get("PATH", ""))
    return calls, passes


def _wait_for(predicate, seconds: float = 3.0) -> bool:
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return True
        time.sleep(0.02)
    return predicate()


def _run_json(*args: str) -> dict:
    assert cli.main([*args, "--json"]) == 0


def test_personal_work_and_work_setup_trigger_the_weekly_pass(fake_dotfiles, monkeypatch, capsys):
    calls, passes = fake_dotfiles
    monkeypatch.setenv("CAREERBREW_WORK_ARGS", "")
    capsys.readouterr()
    _run_json("day", "run")
    first = json.loads(capsys.readouterr().out)
    assert first["maintenance"]["status"] == "started"
    assert first["maintenance"]["command"] == "dotfiles maintenance work-session"
    receipt = Path(os.environ["XDG_STATE_HOME"]) / "dotfiles" / "maintenance" / "receipt.json"
    assert _wait_for(lambda: receipt.exists() and json.loads(receipt.read_text()).get("status") == "succeeded"), "the personal /work start ran one pass"
    assert passes.read_text() == "1"

    # `/work setup` routes through the same `day run` gate; inside seven days dotfiles skips the pass.
    monkeypatch.setenv("CAREERBREW_WORK_ARGS", "setup")
    _run_json("day", "run")
    second = json.loads(capsys.readouterr().out)
    assert second["maintenance"]["status"] == "recent"
    time.sleep(0.3)
    assert passes.read_text() == "1"
    assert [json.loads(line) for line in calls.read_text().splitlines()] == [["maintenance", "work-session"]], "only the weekly entry point is ever called"


def test_two_concurrent_session_starts_trigger_one_pass(fake_dotfiles, capsys):
    calls, passes = fake_dotfiles
    capsys.readouterr()
    with ThreadPoolExecutor(max_workers=2) as pool:
        results = list(pool.map(lambda _: maintenance.start("personal"), range(2)))
    assert [r["status"] for r in results] == ["started", "started"]
    assert _wait_for(lambda: passes.exists() and passes.read_text() == "1")
    time.sleep(0.4)  # let any second (wrongly unlocked) pass finish
    assert passes.read_text() == "1"
    assert len(calls.read_text().splitlines()) == 2, "both starts called the one dotfiles gate; its lock kept one pass"


def test_a_corporate_profile_triggers_no_maintenance(fake_dotfiles, monkeypatch, capsys):
    calls, passes = fake_dotfiles
    assert cli.main(["machine", "set", "corporate", "--label", "synthetic"]) == 0
    for words in ("", "setup"):
        monkeypatch.setenv("CAREERBREW_WORK_ARGS", words)
        capsys.readouterr()
        _run_json("day", "run")
        out = json.loads(capsys.readouterr().out)
        assert out["maintenance"]["status"] == "refused"
    time.sleep(0.2)
    assert not calls.exists() and not passes.exists()


def test_a_missing_dotfiles_entry_point_never_fails_the_session(tmp_path, monkeypatch, capsys):
    cli.main(["init"])
    empty = tmp_path / "empty-bin"
    empty.mkdir()
    monkeypatch.setenv("PATH", str(empty))
    assert cli.main(["day", "run"]) == 0
    text = capsys.readouterr().out
    assert "Work day" in text and "maintenance:" in text and "dotfiles" in text
    _run_json("day", "run")
    out = json.loads(capsys.readouterr().out)
    assert out["maintenance"]["status"] == "missing"


def test_a_spawn_error_never_fails_the_session(monkeypatch, capsys):
    cli.main(["init"])
    monkeypatch.setattr(maintenance.shutil, "which", lambda name: "/fake/dotfiles" if name == "dotfiles" else None)

    def broken(*args, **kwargs):
        raise OSError("synthetic spawn refusal")

    monkeypatch.setattr(maintenance.subprocess, "Popen", broken)
    assert cli.main(["day", "run"]) == 0
    assert "maintenance:" in capsys.readouterr().out
    _run_json("day", "run")
    assert json.loads(capsys.readouterr().out)["maintenance"]["status"] == "error"


def test_a_failed_pass_waits_seven_days_and_names_the_explicit_retry(fake_dotfiles, capsys):
    calls, passes = fake_dotfiles
    state = Path(os.environ["XDG_STATE_HOME"]) / "dotfiles" / "maintenance"
    state.mkdir(parents=True)
    now = int(time.time())
    attempted = now - 3600
    (state / "receipt.json").write_text(json.dumps({"attempted": attempted, "successful": 0, "next_eligible": attempted + 604800, "status": "failed"}))
    capsys.readouterr()
    _run_json("day", "run")
    out = json.loads(capsys.readouterr().out)
    assert out["maintenance"]["status"] == "failed"
    assert "dotfiles maintenance retry" in out["maintenance"]["line"]
    time.sleep(0.3)
    assert not calls.exists() and not passes.exists(), "a failed pass is never retried on the next session start"

    # Seven elapsed days after the attempt, the next session start runs the weekly pass again.
    attempted = now - 604800 - 1
    (state / "receipt.json").write_text(json.dumps({"attempted": attempted, "successful": 0, "next_eligible": attempted + 604800, "status": "failed"}))
    _run_json("day", "run")
    assert json.loads(capsys.readouterr().out)["maintenance"]["status"] == "started"
    assert _wait_for(lambda: passes.exists() and passes.read_text() == "1")


def test_the_async_call_adds_under_100_ms_even_when_dotfiles_is_slow(tmp_path, monkeypatch):
    cli.main(["init"])
    bin_dir = tmp_path / "slow-dotfiles-bin"
    bin_dir.mkdir()
    exe = bin_dir / "dotfiles"
    exe.write_text("#!/bin/sh\nsleep 3\n")
    exe.chmod(0o755)
    monkeypatch.setenv("PATH", str(bin_dir))
    samples = []
    for _ in range(5):
        started = time.perf_counter()
        got = maintenance.start("personal")
        samples.append(time.perf_counter() - started)
        assert got["status"] == "started"
    # Typical added start delay stays under 100 ms; no call ever waits on the 3 s child
    # (a single wall-clock sample can exceed 100 ms under a heavy-run SIGSTOP pause).
    assert statistics.median(samples) < 0.1, f"median added start delay {statistics.median(samples) * 1000:.1f} ms must stay under 100 ms"
    assert max(samples) < 1.0, f"a slow dotfiles child blocked the session for {max(samples):.2f} s"


def test_only_day_run_triggers_maintenance(fake_dotfiles, capsys):
    calls, passes = fake_dotfiles
    plan.build()
    assert cli.main(["day", "check"]) == 0
    assert cli.main(["day", "update", "/careerbrew", "--status", "running"]) == 0
    time.sleep(0.2)
    assert not calls.exists() and not passes.exists()


def test_maintenance_events_are_content_free(fake_dotfiles, monkeypatch):
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    maintenance.start("corporate")
    rows = [json.loads(line) for line in events.log_path().read_text().splitlines()]
    row = rows[-1]
    assert row["event"] == "workday.maintenance" and row["status"] == "refused"
    assert "workday.maintenance" in telemetry.EVENT_NAMES
    assert telemetry.to_event(row, "install-id")["properties"]["status"] == "refused"
