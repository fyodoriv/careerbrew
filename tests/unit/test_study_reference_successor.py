"""The study successor only adds the three `study` actions to the frozen ops-install-v16 reference (US-125)."""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-indie-v5.json": "342e0a4c7445c846781576f67b348317a7f47ab955d596f3f6bf6f417c5f55c3",
    "http-reference-indie-v5.json": "6f48e7a934d5d9feb008638eb4443d9a9166528e03058fd61e774cdc90e4e4ba",
    "actions-reference-search-v6.json": "8e5b216b6f060850d7fc4f93b3f5225c62269a8eea5930f1e9c3d15f6962fdde",
    "http-reference-search-v6.json": "e4e349a750b8e9549f16f98c30eed9fc0577be288d551df40dd23d072ff5ee72",
    "actions-reference-sessions-page-v7.json": "1e504e6801f1c772a668e05fa6f2493e637b2c4d16e2e5c44978b5c174152dc8",
    "http-reference-sessions-page-v7.json": "e96c5005e659689d95456300b044192526ccd82877a29d9543b8daa1203ad699",
    "actions-reference-income-v8.json": "2f30c375b2cc2fe56d0b8ef22ac00e29e02eac94092594aacf6eec3b55d81d33",
    "http-reference-income-v8.json": "b1dce73ba91898d5c6dea1897667cfe50349c02b167c4f031dc39f27d02e7791",
    "actions-reference-telemetry-users-v9.json": "76278be59bd19c32b56cd24923990630eabfd1d5a032796b6f3909c2fe604684",
    "http-reference-telemetry-users-v9.json": "f5e9afe1e2165fb24babb665ba78179b7bbf3539e7d795c89b8f6aadd8909d0e",
    "actions-reference-proof-pack-v9.json": "a27dc270b60cd9162bf2ea922be13f4e0672fb277d844eb77f669466fbe42af3",
    "http-reference-proof-pack-v9.json": "8284174ad54a3988d7664ded440eae2ea3d2d61ae4a0087a8de9567ad363cdbc",
    "actions-reference-proof-pack-v10.json": "449dc7a35eea751abd30456f7153be4b4cba1582ea3a80b541caf2c11ffc6737",
    "http-reference-proof-pack-v10.json": "cc61b830bb4a194bfb72d697350d1bfb61089ed7bc18a53163746d352caf90fb",
    "actions-reference-indie-dashboard-v11.json": "5b321c255bd8495896b4f5e35988728591e6ac7be2da286c09c0fd72a42cb71b",
    "http-reference-indie-dashboard-v11.json": "e97869c2cc31bab7eed12ca96195d3ae39661702f73ef79229fded122716df3d",
    "actions-reference-career-gains-v12.json": "f0b776bb3d427e8c4314dda7c2b18111a704a1e92dd369282fa08a00f4de7dd1",
    "http-reference-career-gains-v12.json": "4984292ea48b56e3701fffcd61ab27cf79aa4490c9859dad210c75b94dd0b1fc",
    "actions-reference-ops-install-v16.json": "9b3dfe19ad2342f3271a05566d7f285e430cbbc523df8c26a260c9b298747867",
    "http-reference-ops-install-v16.json": "8941f54f6ce4d91de9dbbacd1d4436105b513ed8ab0ba92fbb450c533d45b0e9",
}
ADDED = ["study.next", "study.answer", "study.stats"]


def test_the_older_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_only_adds_the_study_actions():
    old = json.loads((FIXTURES / "actions-reference-ops-install-v16.json").read_text())
    new = json.loads((FIXTURES / "actions-reference-study-v17.json").read_text())
    assert [a["name"] for a in new if a["name"] in ADDED] == ADDED
    assert [a for a in new if a["name"] not in ADDED] == old


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = json.loads((FIXTURES / "actions-reference-study-v17.json").read_text())
    old_http = json.loads((FIXTURES / "http-reference-ops-install-v16.json").read_text())
    new_http = json.loads((FIXTURES / "http-reference-study-v17.json").read_text())
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_study_v18_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == json.loads((FIXTURES / "actions-reference-study-v18.json").read_text())
