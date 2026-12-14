"""The jobs-log-date successor adds `--date` to `jobs log` in the frozen ops-install-v16 reference (issue 722, US-116).

A stage logged late keeps the day it happened. Every other action is unchanged, in the same order.
"""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-proof-store-v15.json": "2ae9c3ea64a01ee6f6a8b0344acd2b2824c7e3847cbc0e59a49cd0bf4dc7f915",
    "http-reference-proof-store-v15.json": "ca4b0a9e02dc47530cf0df324956a489e7c784831a624bf18322fe9c26fbd8d1",
    "actions-reference-jobs-log-date-v16.json": "7d5cdfe52a6779041479dbd724313a6d1418c23296f0a739ebf56e8b576291d5",
    "http-reference-jobs-log-date-v16.json": "dfa875c13b9f21a1f855484a99f9fc12cb84557b08ed919e4905f8306d49da57",
    "actions-reference-jobs-log-date-v17.json": "cc9513a5e8d18cddf1c167fdafce86ec3178e26252051ad50c7dd6ab2b5a4d9d",
    "http-reference-jobs-log-date-v17.json": "c515ad01aa85bb281599dc5da2d388bed0e1c8890c69859bfc661239a1cf4b3c",
}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_earlier_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_only_adds_the_date_option_to_jobs_log():
    old = _load("actions-reference-ops-install-v16.json")
    new = _load("actions-reference-jobs-log-date-v17.json")
    assert [a["name"] for a in new] == [a["name"] for a in old]
    for before, after in zip(old, new, strict=True):
        if before["name"] != "jobs.log":
            assert after == before, before["name"]
    after = next(a for a in new if a["name"] == "jobs.log")
    before = next(a for a in old if a["name"] == "jobs.log")
    assert after["args"][:-1] == before["args"] and {k: v for k, v in after.items() if k != "args"} == {k: v for k, v in before.items() if k != "args"}
    date = after["args"][-1]
    assert (date["name"], date["flag"], date["kind"], date["required"], date["default"]) == ("date", "--date", "text", False, None)


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-jobs-log-date-v17.json")
    old_http = _load("http-reference-ops-install-v16.json")
    new_http = _load("http-reference-jobs-log-date-v17.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_jobs_log_date_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == _load("actions-reference-jobs-log-date-v17.json")
