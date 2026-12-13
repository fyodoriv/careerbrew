"""The proof-store successor adds the six `work proofs` actions to the frozen career-ops-trim-v14 reference (US-129).

The durable store of judged proofs (issue #647) adds save, import, list, view, correct and retire. Every other action
is unchanged, in the same order.
"""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-career-ops-trim-v14.json": "9f606d2290812d41e46ce1019af9f2494ba546186b26f1b1d5c2be363ad425d6",
    "http-reference-career-ops-trim-v14.json": "4b5047628dd789a322bb7e409d29a1b92a5f684af50e121f9104f95e7056ac23",
}
ADDED = ["work.proofs.save", "work.proofs.import", "work.proofs.list", "work.proofs.view", "work.proofs.correct", "work.proofs.retire"]


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v14_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_only_adds_the_six_proof_store_actions():
    old = _load("actions-reference-career-ops-trim-v14.json")
    new = _load("actions-reference-proof-store-v15.json")
    assert [a["name"] for a in new if a["name"] not in {o["name"] for o in old}] == ADDED
    assert [a for a in new if a["name"] not in ADDED] == old, "every other action is unchanged, in the same order"
    notes = {a["name"]: a for a in new if a["name"] in ADDED}
    assert all(a["ui"] and a["terminal_only"] is None and a["confirm"] is None for a in notes.values())
    assert notes["work.proofs.save"]["agent_note"].startswith("agents: run it after every judge pass")


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-proof-store-v15.json")
    old_http = _load("http-reference-career-ops-trim-v14.json")
    new_http = _load("http-reference-proof-store-v15.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_proof_store_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == _load("actions-reference-proof-store-v15.json")
