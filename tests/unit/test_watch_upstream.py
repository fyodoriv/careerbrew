"""Synthetic GitHub responses and a virtual clock exercise the polling contract."""

import json
import runpy
import subprocess
from pathlib import Path
from unittest.mock import patch

import pytest

SCRIPT = Path(__file__).resolve().parents[2] / "scripts/watch-upstream.py"


def page(head, number, updated):
    return {
        "data": {
            "repository": {
                "defaultBranchRef": {"name": "trunk", "target": {"oid": head}},
                "issues": {"nodes": [{"number": number, "updatedAt": updated}]},
            }
        }
    }


def success(*pages):
    return subprocess.CompletedProcess([], 0, json.dumps(pages).encode(), b"")


def run_watch(replies, timeout):
    watch = runpy.run_path(str(SCRIPT))["watch"]
    now = 0

    def sleep(seconds):
        nonlocal now
        now += seconds

    with (
        patch("time.monotonic", lambda: now),
        patch("time.sleep", sleep),
        patch("subprocess.run", side_effect=replies) as run,
    ):
        watch("example/core", 1, timeout)
    return run


def test_only_changes_print_including_issue_on_second_page(capsys):
    old = success(page("abc", 1, "t0"), page("abc", 2, "t0"))
    pushed = success(page("def", 1, "t0"), page("def", 2, "t0"))
    replied = success(page("def", 1, "t0"), page("def", 2, "t1"))
    run = run_watch([old, old, pushed, replied, replied], timeout=5)
    assert capsys.readouterr().out.splitlines() == [
        "example/core head trunk def",
        "example/core issue #2 t1",
    ]
    assert [call.kwargs["timeout"] for call in run.call_args_list] == [5, 4, 3, 2, 1]
    command = run.call_args.args[0]
    assert "--paginate" in command and "--slurp" in command
    assert "owner=example" in command and "name=core" in command


def test_rate_limit_retains_baseline_and_waits_five_minutes(capsys):
    limited = subprocess.CompletedProcess([], 1, b"", b"API rate limit exceeded")
    run = run_watch([success(page("a", 1, "t0")), limited, success(page("b", 1, "t0"))], 302)
    assert [call.kwargs["timeout"] for call in run.call_args_list] == [302, 301, 1]
    output = capsys.readouterr()
    assert output.out.splitlines() == ["example/core head trunk b"]
    assert "300s" in output.err


def test_timeout_during_read_is_quiet(capsys):
    run = run_watch([subprocess.TimeoutExpired("gh", 8)], 8)
    assert run.call_args.kwargs["timeout"] == 8
    assert capsys.readouterr().out == ""


def test_failed_read_does_not_publish_partial_page(capsys):
    failed = subprocess.CompletedProcess([], 1, b"partial", b"unavailable")
    with pytest.raises(ValueError, match="GitHub read failed"):
        run_watch([success(page("a", 1, "t0")), failed], 3)
    assert capsys.readouterr().out == ""
