"""Only the peer.export and peer.import actions are added in the peer-carry catalog successor (issue #352, US-113)."""

import hashlib
import json
from pathlib import Path

from careerbrew import actions

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
ADDED = {"peer.export", "peer.import"}
PINS = {
    "actions-reference-ops-install-v16.json": "9b3dfe19ad2342f3271a05566d7f285e430cbbc523df8c26a260c9b298747867",
    "http-reference-ops-install-v16.json": "8941f54f6ce4d91de9dbbacd1d4436105b513ed8ab0ba92fbb450c533d45b0e9",
    "actions-reference-ops-run-args-v17.json": "d33ca0a9fd88b0fe0931e502c283349b3bb67500781ce8cc2490185f90fa8512",
    "http-reference-ops-run-args-v17.json": "115521670d8ec1ffa09c9fc11f6f78b83baade7f888da55bb85b714ea698e3fd",
    "actions-reference-team-settings-v18.json": "4deb47d6a9fc7cbc78ffb78765791e98446ddf4fd0adfda4606a5535281aa3ba",
    "http-reference-team-settings-v18.json": "260a075d36117e2d34ab6fda966ecd13e7190440950fc3c66a0f4be91cbf1ab6",
    "actions-reference-work-indie-v22.json": "ffb8e9c9aa5573fb90563334541833cae705672ec4268df3b4e55291a9591bd4",
    "http-reference-work-indie-v22.json": "c04cbf3da665ceaf594ce220f638bfa2391b28f7f0a0eb11b29b38cc7dcd3b95",
    "actions-reference-peer-carry-v25.json": "59a5fb72facab696896c3d2bf7549a5bbada40559accf2d801e0d8435146e2d6",
    "http-reference-peer-carry-v25.json": "53d2e4f62129b378cf102d9975f0370b0f4cd993783e3d1dc1bc20778da0bcf8",
}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_predecessor_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_peer_carry_successor_changes_only_the_action_catalog(tmp_path, monkeypatch):
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    old = _load("actions-reference-work-indie-v22.json")
    new = _load("actions-reference-peer-carry-v25.json")
    assert json.loads(json.dumps(actions.catalog())) == new
    assert [a for a in new if a["name"] not in ADDED] == old
    assert {a["name"] for a in new if a["name"] in ADDED} == ADDED
    for action in new:
        if action["name"] in ADDED:
            assert action["ui"] is False and action["terminal_only"]
    expected = _load("http-reference-work-indie-v22.json")
    for index in (0, 4):
        row = expected[index]
        row["body"]["actions"] = new
        row["headers"]["content-length"] = str(len(json.dumps(row["body"]).encode()))
    assert _load("http-reference-peer-carry-v25.json") == expected
