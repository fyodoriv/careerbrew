"""rust-17 native day results, handoff, sent-PM receipt and PM lesson assertions."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
ORACLE = ROOT / "tests" / "oracles" / "rust17.py"
CASES = {"difflib-vectors", "results-records", "handoff-records", "pm-sent-receipts", "pm-lessons", "promise-histories"}
MARKERS = (b"SYNTHCANARY", b"private-name")


@pytest.fixture(scope="module")
def candidate():
    if shutil.which("cargo") is None:
        pytest.skip("cargo is not installed: the component checks need the Rust toolchain")
    subprocess.run(
        ["cargo", "build", "--locked", "--offline", "-p", "careerbrew-day", "--bin", "day-component"],
        cwd=ROOT,
        check=True,
        capture_output=True,
    )
    return ROOT / "target" / "debug" / "day-component"


def synthetic_env(root: Path) -> dict[str, str]:
    home = root / "data"
    home.mkdir(parents=True)
    return {
        "HOME": str(root / "home"),
        "CAREERBREW_HOME": str(home),
        "CAREERBREW_KEY_FILE": str(root / "keys" / "backup.key"),
        "CAREERBREW_EVENTS": "off",
        "CAREERBREW_ENCRYPT": "on",
        "CAREERBREW_NOW": "2026-11-02T09:00:00+00:00",
        "TZ": "UTC",
        "USER": "synthetic",
        "LOGNAME": "synthetic",
        "PATH": os.environ.get("PATH", ""),
    }


def case(report: dict, case_id: str) -> dict:
    return next(row for row in report["cases"] if row["id"] == case_id)["result"]


def i(value: int) -> dict:
    return {"int": str(value)}


def test_day_records_handoff_sent_pm_and_lessons_match_python(candidate, tmp_path):
    answers = []
    for engine in ("python", "rust"):
        root = tmp_path / engine
        command = [sys.executable, "-I", "-B", str(ORACLE), "--all"] if engine == "python" else [str(candidate), "--all"]
        done = subprocess.run(command, cwd=ROOT, env=synthetic_env(root), capture_output=True, timeout=180)
        assert done.returncode == 0, done.stderr.decode(errors="replace")
        assert all(marker not in done.stdout + done.stderr for marker in MARKERS), engine
        report = json.loads(done.stdout)
        ids = [row["id"] for row in report["cases"]]
        assert len(ids) == len(set(ids)) and set(ids) == CASES
        assert all("error" not in row["result"] for row in report["cases"])

        vectors = case(report, "difflib-vectors")
        assert vectors["ratios"][:5] == [{"float": "1.0"}, {"float": "0.0"}, {"float": "0.9259259259259259"}, {"float": "0.7555555555555555"}, {"float": "0.75"}]
        assert vectors["ratios"][6] == vectors["ratios"][7]
        assert [op[0] for op in vectors["opcodes_b"]] == ["insert", "equal", "replace"]

        results = case(report, "results-records")
        assert results["added"] == i(2) and results["repeat"] == i(0) and results["repeat_writes"] == i(0)
        assert results["moved_at"] == i(0) and results["corrected"] == i(2) and results["draft"] == i(1)
        assert results["titles_plain"] == ["Fix login flow <canary>", "Review search v2", "Wrote notes"]
        assert results["summary"] == {"note": i(1), "pr": i(1), "review": i(1)} and results["empty_summary"] == {}
        assert [row["id"] for row in results["evidence"]] == ["e1", "e3", "e6"]
        assert results["sealed"] is True and results["plain_absent"] is True

        handoff = case(report, "handoff-records")
        assert handoff["errors"] == ["ValueError"] * 3 and handoff["edge_len"] == i(200)
        assert handoff["extra"]["text"] == "Ask the team" and "empty" not in handoff["extra"] and "fixed" not in handoff["extra"]
        assert handoff["again_same"] is True and handoff["repeat_writes"] == i(0) and handoff["owned_repeat_writes"] == i(0)
        assert [row["owner"] for row in handoff["after_replace"]] == ["", "wrap", "wrap"]
        assert handoff["done"] == [True, False]
        assert handoff["latest"][0] == "2026-10-30" and handoff["latest_none"] == [None, []]
        assert handoff["sealed"] is True and handoff["plain_absent"] is True

        sent = case(report, "pm-sent-receipts")
        assert sent["no_target"] == [None, None] and sent["no_target_writes"] == i(0)
        assert sent["manual"] == sent["malformed"] == "Manual <canary> update"
        assert sent["receipt_id"] == {"id": "slack:C0SYN:200.5"}
        assert "(edited <canary>)" in sent["receipt_text"]
        assert sent["learned"] == [True, False, True, True, False]
        assert sent["idle_writes"] == i(0) and sent["revision_ok"] is True
        assert sent["channel"] == "Billing: shipped invoices today.\nSearch: tuned ranking more."
        assert sent["dm"] == "Billing: shipped invoices.\nSearch: DM to the right person."
        assert sent["none"] is None and sent["cleared"] is None
        assert sent["after_manual"] == "Billing: manual correction."
        assert sent["files"]["2026-10-27"] == [True, False, False]
        assert [row[0] for row in sent["history"]] == ["2026-10-27", "2026-10-29", "2026-10-30"]
        assert sent["locks"] == [f".pm-sent-{day}.lock" for day in [*sent["files"], "2026-11-02"]]
        (promise,) = sent["promise_records"].values()
        assert promise["kind"] == "promise" and promise["incarnation_id"] is True
        assert promise["title"] == "Review the checklist"
        assert promise["promise"]["pm_day"] == "2026-11-02" and promise["promise"]["due"] == "2026-11-03"
        assert sent["sealed"] is True and sent["plain_absent"] is True

        histories = case(report, "promise-histories")
        expected = {"O01": "done", "O02": "moved", "O03": "not-mentioned", "O04": "ambiguous", "edit": "done", "gap": "moved", "ambiguous": "ambiguous"}
        expected["linked"] = "done"
        corrections = {"keep": "done", "reopen": None, "drop": "dropped", "keep-moved": None}
        assert set(histories) == set(expected) | set(corrections) | {"O05", "unrelated", "no-receipt"}
        for name, history in histories.items():
            assert history["sealed"] and history["replay_writes"] == i(0)
            rows = history["rows"]
            original = rows[history["original"]]["promise"]
            assert original.get("original_due", original["due"]) == "2026-11-02"
            assert all("text" not in item for item in history["restricted"])
            assert history["restricted"] == [{key: value for key, value in item.items() if key != "text"} for item in history["live"]]
            stale = "PM promise proposal is no longer current"
            if name in {"O01", "O02", "gap"}:
                assert history["decisions"] == ["accepted", stale]
                assert original["pm_decision"]["revision"] is True
                if name == "O01":
                    assert original["closed"] == "done"
                    assert all(item["id"] != history["original"] for item in history["live"])
                else:
                    assert original["pm_moved"] and original["due"] == original["pm_observation"]["due"]
                    assert [item["id"] for item in history["live"]] == [history["original"]]
            if name == "edit":
                assert history["decisions"] == [stale, stale]
                assert "pm_decision" not in original
            if name == "linked":
                promises = [row for row in rows.values() if "promise" in row]
                parents = {row["title"]: row.get("parent") for row in promises}
                assert len(promises) == len(parents) == 8
                assert parents["Straße https://EXAMPLE.test/Über?A#"] == "ledger"
                assert parents["Straße https://example.test/über?A#"] is None
                assert parents["Straße https://example.test/Über?A"] is None
                assert parents["Review https://github.com/demo/sample/issues/2"] == "atlas"
                assert parents["Check https://github.com.example.test/demo/sample"] is None
                assert parents["Check Atlas and Ledger"] is None
                assert parents["Review Ledger"] == "ledger"
                assert parents["Καλημέρα κόσμε"] is None
            if name in corrections:
                choice = name.removesuffix("-moved")
                assert history["decisions"] == [choice, stale]
                (prior,) = original["pm_decision_history"]
                assert prior["resolution"] == choice and prior["revision"] is True
                assert prior["state"] == ("moved" if name == "keep-moved" else "done")
                assert "pm_decision" not in original and original.get("closed") == corrections[name]
                assert original["due"] == ("2026-11-03" if name == "keep-moved" else "2026-11-02")
                assert (history["original"] in {item["id"] for item in history["live"]}) == (corrections[name] is None)
            assert all(row["incarnation_id"] for row in rows.values())
            if name in expected:
                obs = original["pm_observation"]
                assert obs["state"] == expected[name] and obs["revision"] is True
                if obs["state"] == "moved":
                    assert len(rows) == 1
                    assert obs["due"] == ("2026-11-04" if name == "gap" else "2026-11-03")
            else:
                assert "pm_observation" not in original
            if name == "O05":
                assert original["closed"] == "dropped"
            if name == "ambiguous":
                assert len(rows) == 3
                assert sum(row["promise"].get("pm_observation", {}).get("state") == "ambiguous" for row in rows.values()) == 2

        lessons = case(report, "pm-lessons")
        assert lessons["after_one"]["cut"] == [] and lessons["after_two"]["cut"] == ["Ops"]
        assert lessons["after_two"]["added"] == {"meeting": i(2), "other": i(2)}
        assert lessons["unchanged_writes"] == i(0) and lessons["web_after_sent_writes"] == i(0)
        assert lessons["applied"][0].startswith("Ledger:") and "Ops: status check: no action needed." not in lessons["applied"]
        assert lessons["all_cut"] == ["Ops: status check: no action needed."]
        assert lessons["left_out"] == ["Ops"]
        assert lessons["projection"][0] == ["Ops"] and lessons["projection_present"][0] == []
        assert lessons["hints"] == ["announcement", "meeting", "own post", "other"]
        assert lessons["reset_had"] == i(3) and lessons["reset_missing"] == "ValueError"
        assert lessons["after_reset_cut"] == []
        assert len(lessons["kept_days"]) == 14
        assert lessons["sealed"] is True and lessons["plain_absent"] is True
        answers.append(done.stdout)
    assert answers[0] == answers[1]


def test_the_component_refuses_an_unknown_case(candidate, tmp_path):
    done = subprocess.run([str(candidate), "--case", "nope"], cwd=ROOT, env=synthetic_env(tmp_path), capture_output=True, timeout=60)
    assert done.returncode == 2
    assert done.stdout == b""
