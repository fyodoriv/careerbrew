"""The income successor only adds the `income-per-hour` choice to `jobs metric` in the frozen sessions-page-v7 reference (US-116)."""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-search-v6.json": "8e5b216b6f060850d7fc4f93b3f5225c62269a8eea5930f1e9c3d15f6962fdde",
    "http-reference-search-v6.json": "e4e349a750b8e9549f16f98c30eed9fc0577be288d551df40dd23d072ff5ee72",
    "actions-reference-sessions-page-v7.json": "1e504e6801f1c772a668e05fa6f2493e637b2c4d16e2e5c44978b5c174152dc8",
    "http-reference-sessions-page-v7.json": "e96c5005e659689d95456300b044192526ccd82877a29d9543b8daa1203ad699",
}


def test_the_older_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def _with_income_choice(actions: list[dict]) -> list[dict]:
    out = json.loads(json.dumps(actions))
    [metric] = [a for a in out if a["name"] == "jobs.metric"]
    [name] = [arg for arg in metric["args"] if arg["name"] == "name"]
    name["choices"].append("income-per-hour")
    return out


def test_the_successor_only_adds_the_income_choice():
    old = json.loads((FIXTURES / "actions-reference-sessions-page-v7.json").read_text())
    new = json.loads((FIXTURES / "actions-reference-income-v8.json").read_text())
    assert new == _with_income_choice(old)


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = json.loads((FIXTURES / "actions-reference-income-v8.json").read_text())
    old_http = json.loads((FIXTURES / "http-reference-sessions-page-v7.json").read_text())
    new_http = json.loads((FIXTURES / "http-reference-income-v8.json").read_text())
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_income_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == json.loads((FIXTURES / "actions-reference-income-v8.json").read_text())
