"""Only the two search setup and drill selection flags change in this catalog."""

import hashlib
import json
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-ops-install-v16.json": "9b3dfe19ad2342f3271a05566d7f285e430cbbc523df8c26a260c9b298747867",
    "http-reference-ops-install-v16.json": "8941f54f6ce4d91de9dbbacd1d4436105b513ed8ab0ba92fbb450c533d45b0e9",
}
CHANGED = ["jobs.search-start", "drill.next"]


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v16_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_only_the_weekly_search_options_change_from_v16():
    # The live catalog is checked against the newest successor (test_search_measures_v18_reference_successor.py).
    old = _load("actions-reference-ops-install-v16.json")
    new = _load("actions-reference-search-measures-v17.json")
    assert [a["name"] for a, b in zip(old, new, strict=True) if a != b] == CHANGED


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-search-measures-v17.json")
    old_http = _load("http-reference-ops-install-v16.json")
    new_http = _load("http-reference-search-measures-v17.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before
