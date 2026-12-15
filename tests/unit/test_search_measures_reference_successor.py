"""The search-measures action catalog successor (#398) changes only `jobs search-start` and `drill next`."""

import hashlib
import json
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
SEARCH = ["jobs.search-start", "drill.next"]


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_search_measures_successor_changes_only_the_search_actions():
    pins = {
        "actions-reference-session-pr-v20.json": "c927f4e899f175269c810246522607604d1ca877eaf12018c2b078fdc0df8369",
        "http-reference-session-pr-v20.json": "29cf38f32f4e9ac7027d9f250bac921332977e186231cb435035251290d2e601",
    }
    for name, digest in pins.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == digest

    previous = _load("actions-reference-session-pr-v20.json")
    current = _load("actions-reference-search-measures-v20.json")
    assert [a["name"] for a in current] == [a["name"] for a in previous]
    assert sorted(a["name"] for b, a in zip(previous, current, strict=True) if b != a) == sorted(SEARCH)

    old_http = _load("http-reference-session-pr-v20.json")
    new_http = _load("http-reference-search-measures-v20.json")
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = current
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before
