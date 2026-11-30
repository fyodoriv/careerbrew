"""The proof-pack successor only adds the `--pack` flag to `work linkedin` in the frozen income-v8 reference (US-117)."""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-sessions-page-v7.json": "1e504e6801f1c772a668e05fa6f2493e637b2c4d16e2e5c44978b5c174152dc8",
    "http-reference-sessions-page-v7.json": "e96c5005e659689d95456300b044192526ccd82877a29d9543b8daa1203ad699",
    "actions-reference-income-v8.json": "2f30c375b2cc2fe56d0b8ef22ac00e29e02eac94092594aacf6eec3b55d81d33",
    "http-reference-income-v8.json": "b1dce73ba91898d5c6dea1897667cfe50349c02b167c4f031dc39f27d02e7791",
}
PACK = {
    "name": "pack",
    "flag": "--pack",
    "kind": "flag",
    "choices": None,
    "required": False,
    "many": False,
    "help": "write a private proof pack page: accomplishments, public proof links, and a suggested LinkedIn headline, about text and bullets (public facts only)",
    "default": None,
}


def test_the_older_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_only_adds_the_pack_flag():
    old = json.loads((FIXTURES / "actions-reference-income-v8.json").read_text())
    new = json.loads((FIXTURES / "actions-reference-proof-pack-v9.json").read_text())
    assert len(old) == len(new)
    for before, after in zip(old, new):
        if before["name"] != "work.linkedin":
            assert after == before
            continue
        added = [arg for arg in after["args"] if arg not in before["args"]]
        assert [{k: arg.get(k) for k in PACK} for arg in added] == [PACK]
        assert [arg for arg in after["args"] if arg["name"] != "pack"] == before["args"]
        assert {k: v for k, v in after.items() if k != "args"} == {k: v for k, v in before.items() if k != "args"}


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = json.loads((FIXTURES / "actions-reference-proof-pack-v9.json").read_text())
    old_http = json.loads((FIXTURES / "http-reference-income-v8.json").read_text())
    new_http = json.loads((FIXTURES / "http-reference-proof-pack-v9.json").read_text())
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_proof_pack_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == json.loads((FIXTURES / "actions-reference-proof-pack-v9.json").read_text())
