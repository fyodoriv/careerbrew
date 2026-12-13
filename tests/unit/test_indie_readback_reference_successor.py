"""The indie read-back successor adds two handoff flags to the frozen ops-install-v16 reference (US-112, issue #385).

`work session handoff` takes `--actual-model` and `--actual-effort`, the model and effort the host reports a bet
session started on. Every other action is unchanged, in the same order.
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


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v16_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_only_adds_the_two_handoff_flags():
    old = _load("actions-reference-ops-install-v16.json")
    new = _load("actions-reference-indie-readback-v17.json")
    assert [a["name"] for a in new] == [a["name"] for a in old], "same actions, same order"
    changed = {b["name"]: {k for k in set(a) | set(b) if a.get(k) != b.get(k)} for a, b in zip(old, new, strict=True) if a != b}
    assert changed == {"work.session.handoff": {"args"}}
    before = {arg["name"] for arg in next(a for a in old if a["name"] == "work.session.handoff")["args"]}
    after = {arg["name"] for arg in next(a for a in new if a["name"] == "work.session.handoff")["args"]}
    assert after - before == {"actual_model", "actual_effort"}
    assert before <= after


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-indie-readback-v17.json")
    old_http = _load("http-reference-ops-install-v16.json")
    new_http = _load("http-reference-indie-readback-v17.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_indie_readback_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == _load("actions-reference-indie-readback-v17.json")
