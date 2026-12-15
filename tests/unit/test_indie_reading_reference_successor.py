"""The indie-reading-v17 successor changes only the `indie bet` and `indie measure` actions (a first reading date, and undo of the latest reading) in the frozen ops-install-v16 reference (issue 353).

Every other action is unchanged, in the same order, and the HTTP reference changes only its two catalog answers.
"""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-ops-install-v16.json": "9b3dfe19ad2342f3271a05566d7f285e430cbbc523df8c26a260c9b298747867",
    "http-reference-ops-install-v16.json": "8941f54f6ce4d91de9dbbacd1d4436105b513ed8ab0ba92fbb450c533d45b0e9",
}
ADDED = []
CHANGED = ["indie.bet", "indie.measure"]


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v16_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_changes_only_its_own_actions():
    old = {a["name"]: a for a in _load("actions-reference-ops-install-v16.json")}
    new = _load("actions-reference-indie-reading-v17.json")
    assert [a["name"] for a in new if a["name"] not in old] == ADDED
    assert [a["name"] for a in new if a["name"] in old and a != old[a["name"]]] == CHANGED
    kept = [a for a in new if a["name"] not in ADDED]
    assert [a["name"] for a in kept] == list(old), "every older action stays, in the same order"


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-indie-reading-v17.json")
    old_http = _load("http-reference-ops-install-v16.json")
    new_http = _load("http-reference-indie-reading-v17.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_indie_reading_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    assert json.loads(json.dumps(actions.catalog())) == _load("actions-reference-indie-reading-v17.json")
