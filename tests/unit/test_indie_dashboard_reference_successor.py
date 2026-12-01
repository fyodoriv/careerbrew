"""The indie-dashboard successor adds `indie dashboard` and the new `indie bet` source flags to proof-pack-v10 (US-119)."""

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
    "actions-reference-income-v8.json": "2f30c375b2cc2fe56d0b8ef22ac00e29e02eac94092594aacf6eec3b55d81d33",
    "http-reference-income-v8.json": "b1dce73ba91898d5c6dea1897667cfe50349c02b167c4f031dc39f27d02e7791",
    "actions-reference-telemetry-users-v9.json": "76278be59bd19c32b56cd24923990630eabfd1d5a032796b6f3909c2fe604684",
    "http-reference-telemetry-users-v9.json": "f5e9afe1e2165fb24babb665ba78179b7bbf3539e7d795c89b8f6aadd8909d0e",
    "actions-reference-proof-pack-v10.json": "449dc7a35eea751abd30456f7153be4b4cba1582ea3a80b541caf2c11ffc6737",
    "http-reference-proof-pack-v10.json": "cc61b830bb4a194bfb72d697350d1bfb61089ed7bc18a53163746d352caf90fb",
}
ADDED = ["indie.dashboard"]
CHANGED = ["indie.bet"]
NEW_BET_FLAGS = {"--deadline", "--goal", "--users", "--users-command", "--mrr", "--mrr-command", "--mrr-stripe"}


def test_the_older_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_only_adds_the_dashboard_and_the_bet_flags():
    old = json.loads((FIXTURES / "actions-reference-proof-pack-v10.json").read_text())
    new = json.loads((FIXTURES / "actions-reference-indie-dashboard-v11.json").read_text())
    assert [a["name"] for a in new if a["name"] in ADDED] == ADDED
    keep = [a for a in new if a["name"] not in ADDED + CHANGED]
    assert keep == [a for a in old if a["name"] not in CHANGED]
    before = next(a for a in old if a["name"] == "indie.bet")
    after = next(a for a in new if a["name"] == "indie.bet")
    old_flags = {arg["flag"] for arg in before["args"]}
    new_args = [arg for arg in after["args"] if arg["flag"] not in old_flags]
    assert {arg["flag"] for arg in new_args} == NEW_BET_FLAGS
    assert [arg for arg in after["args"] if arg["flag"] in old_flags] == before["args"]


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = json.loads((FIXTURES / "actions-reference-indie-dashboard-v11.json").read_text())
    old_http = json.loads((FIXTURES / "http-reference-proof-pack-v10.json").read_text())
    new_http = json.loads((FIXTURES / "http-reference-indie-dashboard-v11.json").read_text())
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_indie_dashboard_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == json.loads((FIXTURES / "actions-reference-indie-dashboard-v11.json").read_text())
