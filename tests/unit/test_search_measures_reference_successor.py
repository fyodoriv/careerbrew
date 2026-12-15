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
        "actions-reference-signed-releases-v19.json": "3e264f95d7a63d7bf117d1bb1de106496ec058386ef212af82401e76a03dfd8e",
        "http-reference-signed-releases-v19.json": "65205cf624472ac69ea36b5fa1465b2409c15185d926feea0d0fa1762e333a8a",
    }
    for name, digest in pins.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == digest

    previous = _load("actions-reference-signed-releases-v19.json")
    current = _load("actions-reference-search-measures-v20.json")
    assert [a["name"] for a in current] == [a["name"] for a in previous]
    assert sorted(a["name"] for b, a in zip(previous, current, strict=True) if b != a) == sorted(SEARCH)

    old_http = _load("http-reference-signed-releases-v19.json")
    new_http = _load("http-reference-search-measures-v20.json")
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = current
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_this_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    current = json.loads((FIXTURES / "actions-reference-search-measures-v20.json").read_text())
    assert json.loads(json.dumps(actions.catalog())) == current
