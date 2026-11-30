"""The sessions-page successor only adds the `day sessions-page` action to the frozen search-v6 reference (US-115)."""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-indie-v5.json": "342e0a4c7445c846781576f67b348317a7f47ab955d596f3f6bf6f417c5f55c3",
    "http-reference-indie-v5.json": "6f48e7a934d5d9feb008638eb4443d9a9166528e03058fd61e774cdc90e4e4ba",
    "actions-reference-search-v6.json": "8e5b216b6f060850d7fc4f93b3f5225c62269a8eea5930f1e9c3d15f6962fdde",
    "http-reference-search-v6.json": "e4e349a750b8e9549f16f98c30eed9fc0577be288d551df40dd23d072ff5ee72",
}
ADDED = ["day.sessions-page"]


def test_the_older_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_only_adds_the_sessions_page_action():
    old = json.loads((FIXTURES / "actions-reference-search-v6.json").read_text())
    new = json.loads((FIXTURES / "actions-reference-sessions-page-v7.json").read_text())
    assert [a["name"] for a in new if a["name"] in ADDED] == ADDED
    assert [a for a in new if a["name"] not in ADDED] == old


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = json.loads((FIXTURES / "actions-reference-sessions-page-v7.json").read_text())
    old_http = json.loads((FIXTURES / "http-reference-search-v6.json").read_text())
    new_http = json.loads((FIXTURES / "http-reference-sessions-page-v7.json").read_text())
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_sessions_page_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == json.loads((FIXTURES / "actions-reference-sessions-page-v7.json").read_text())
