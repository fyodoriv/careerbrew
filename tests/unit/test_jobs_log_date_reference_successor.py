"""The jobs-log-date successor adds `--date` to `jobs log` in the frozen ops-run-args-v17 reference (issue 722, US-116).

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
    "actions-reference-ops-install-v16.json": "9b3dfe19ad2342f3271a05566d7f285e430cbbc523df8c26a260c9b298747867",
    "http-reference-ops-install-v16.json": "8941f54f6ce4d91de9dbbacd1d4436105b513ed8ab0ba92fbb450c533d45b0e9",
    "actions-reference-ops-run-args-v17.json": "d33ca0a9fd88b0fe0931e502c283349b3bb67500781ce8cc2490185f90fa8512",
    "http-reference-ops-run-args-v17.json": "115521670d8ec1ffa09c9fc11f6f78b83baade7f888da55bb85b714ea698e3fd",
    "actions-reference-jobs-log-date-v18.json": "0c3f8f3227ca03d811fd2fc458a1f542ceac8692f88dd4e1dd9cb1c23391d257",
    "http-reference-jobs-log-date-v18.json": "c6fe5c50f9917e698bce2dc08b48a99486fab12f3d10dbfe82e56ad9ac940404",
}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_earlier_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_only_adds_the_date_option_to_jobs_log():
    old = _load("actions-reference-ops-run-args-v17.json")
    new = _load("actions-reference-jobs-log-date-v18.json")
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
    new_actions = _load("actions-reference-jobs-log-date-v18.json")
    old_http = _load("http-reference-ops-run-args-v17.json")
    new_http = _load("http-reference-jobs-log-date-v18.json")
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
    assert live == _load("actions-reference-jobs-log-date-v18.json")
