"""Only the peer.export and peer.import actions are added in the peer-carry catalog successor (issue #352, US-113)."""

import hashlib
import json
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
ADDED = {"peer.export", "peer.import"}
PINS = {
    "actions-reference-ops-install-v16.json": "9b3dfe19ad2342f3271a05566d7f285e430cbbc523df8c26a260c9b298747867",
    "http-reference-ops-install-v16.json": "8941f54f6ce4d91de9dbbacd1d4436105b513ed8ab0ba92fbb450c533d45b0e9",
    "actions-reference-ops-run-args-v17.json": "d33ca0a9fd88b0fe0931e502c283349b3bb67500781ce8cc2490185f90fa8512",
    "http-reference-ops-run-args-v17.json": "115521670d8ec1ffa09c9fc11f6f78b83baade7f888da55bb85b714ea698e3fd",
    "actions-reference-team-settings-v18.json": "4deb47d6a9fc7cbc78ffb78765791e98446ddf4fd0adfda4606a5535281aa3ba",
    "http-reference-team-settings-v18.json": "260a075d36117e2d34ab6fda966ecd13e7190440950fc3c66a0f4be91cbf1ab6",
    "actions-reference-signed-releases-v19.json": "3e264f95d7a63d7bf117d1bb1de106496ec058386ef212af82401e76a03dfd8e",
    "http-reference-signed-releases-v19.json": "65205cf624472ac69ea36b5fa1465b2409c15185d926feea0d0fa1762e333a8a",
    "actions-reference-search-measures-v20.json": "0a1e5cb29d3f3c548f53b7fcba159aacb0ed6cf1fc60ef2b31f4da1821c002b7",
    "http-reference-search-measures-v20.json": "96e637bcf30c5455dab28ce79e27d3980db7e249bf5ef1b52e2c5d993e391a87",
    "actions-reference-peer-carry-v20.json": "21fb3bd3c3df07c2ee5b8a24a604af834132530106469473a860b6d683583c44",
    "http-reference-peer-carry-v20.json": "7874fcd7eab316bc7d34c4ac4f7588769285846d89b293b4a72c6b836c321cbe",
}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_predecessor_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_peer_carry_successor_changes_only_the_action_catalog():
    old = _load("actions-reference-search-measures-v20.json")
    new = _load("actions-reference-peer-carry-v20.json")
    assert [a for a in new if a["name"] not in ADDED] == old
    assert {a["name"] for a in new if a["name"] in ADDED} == ADDED
    for action in new:
        if action["name"] in ADDED:
            assert action["ui"] is False and action["terminal_only"]
    expected = _load("http-reference-search-measures-v20.json")
    for index in (0, 4):
        row = expected[index]
        row["body"]["actions"] = new
        row["headers"]["content-length"] = str(len(json.dumps(row["body"]).encode()))
    assert _load("http-reference-peer-carry-v20.json") == expected
