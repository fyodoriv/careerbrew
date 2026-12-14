"""The search-measures-v18 successor joins two v17 successors built on ops-install-v16.

ops-run-args-v17 (issue #698) changed `ops.run`; search-measures-v17 (issue #398) changed `jobs.search-start`
and `drill.next`. v18 is ops-run-args-v17 with the two search actions from search-measures-v17, so both v17
pairs stay byte-identical and the live catalog matches v18.
"""

import hashlib
import json
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-ops-run-args-v17.json": "d33ca0a9fd88b0fe0931e502c283349b3bb67500781ce8cc2490185f90fa8512",
    "http-reference-ops-run-args-v17.json": "115521670d8ec1ffa09c9fc11f6f78b83baade7f888da55bb85b714ea698e3fd",
    "actions-reference-search-measures-v17.json": "3668dbaeedb6f1255770c34188955e9f4d34e07c5c771909e128eef9ca0c01e2",
    "http-reference-search-measures-v17.json": "10efc3423e365953ee82bab719a7c9d4fd4852808b6af81d9d6b02849cecddf3",
}
SEARCH = ["jobs.search-start", "drill.next"]


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v17_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_v18_takes_the_search_actions_from_one_v17_and_the_rest_from_the_other():
    ops = _load("actions-reference-ops-run-args-v17.json")
    search = _load("actions-reference-search-measures-v17.json")
    new = _load("actions-reference-search-measures-v18.json")
    assert [a["name"] for a in new] == [a["name"] for a in ops] == [a["name"] for a in search]
    for o, s, n in zip(ops, search, new, strict=True):
        assert n == (s if n["name"] in SEARCH else o)
    assert [o["name"] for o, n in zip(ops, new, strict=True) if o != n] == SEARCH


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-search-measures-v18.json")
    old_http = _load("http-reference-ops-run-args-v17.json")
    new_http = _load("http-reference-search-measures-v18.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_v18_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    assert json.loads(json.dumps(actions.catalog())) == _load("actions-reference-search-measures-v18.json")
