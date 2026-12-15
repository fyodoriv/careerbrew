"""The ops-run-args successor makes `ops.run`'s pass-through `args` optional and many-valued in the frozen ops-install-v16 reference (issue #698).

argparse.REMAINDER was read as required and single-valued, so a web run of `ops.run` with no arguments, or with
several, failed before npm ran. Only those two fields of that one argument change; every other action is
unchanged, in the same order.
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


def test_the_successor_only_changes_the_ops_run_args_argument():
    old = _load("actions-reference-ops-install-v16.json")
    new = _load("actions-reference-ops-run-args-v17.json")
    assert [a["name"] for a in new] == [a["name"] for a in old]
    changed = [(o, n) for o, n in zip(old, new, strict=True) if o != n]
    assert [n["name"] for _, n in changed] == ["ops.run"]
    before, after = changed[0]
    assert {k: v for k, v in after.items() if k != "args"} == {k: v for k, v in before.items() if k != "args"}
    assert after["args"][0] == before["args"][0], "the script argument stays required"
    rest_before, rest_after = before["args"][1], after["args"][1]
    assert (rest_before["required"], rest_before["many"]) == (True, False)
    assert rest_after == {**rest_before, "required": False, "many": True}


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-ops-run-args-v17.json")
    old_http = _load("http-reference-ops-install-v16.json")
    new_http = _load("http-reference-ops-run-args-v17.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_adds_only_the_session_pr_state_action(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert [row for row in live if row["name"] != "work.session.pr-state"] == _load("actions-reference-ops-run-args-v17.json")
    assert live == _load("actions-reference-session-pr-v18.json")
