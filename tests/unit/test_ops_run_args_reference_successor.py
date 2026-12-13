"""The ops-run-terminal successor marks `ops.run` terminal-only in the frozen proof-store-v15 reference (issue #698).

From the Actions view, `ops.run` failed on its `--` arguments and dropped the npm script's output, and a script such
as `serve:dashboard` never ends. Only its `ui` and `terminal_only` fields change; every other action is unchanged, in
the same order.
"""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-proof-store-v15.json": "2ae9c3ea64a01ee6f6a8b0344acd2b2824c7e3847cbc0e59a49cd0bf4dc7f915",
    "http-reference-proof-store-v15.json": "ca4b0a9e02dc47530cf0df324956a489e7c784831a624bf18322fe9c26fbd8d1",
}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v15_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_only_marks_ops_run_terminal_only():
    old = _load("actions-reference-proof-store-v15.json")
    new = _load("actions-reference-ops-run-terminal-v16.json")
    assert [a["name"] for a in new] == [a["name"] for a in old]
    changed = [(o, n) for o, n in zip(old, new, strict=True) if o != n]
    assert [n["name"] for _, n in changed] == ["ops.run"]
    before, after = changed[0]
    assert before["ui"] is True and before["terminal_only"] is None
    assert after["ui"] is False and "terminal" in after["terminal_only"]
    assert {**after, "ui": True, "terminal_only": None} == before, "only ui and terminal_only change"


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-ops-run-terminal-v16.json")
    old_http = _load("http-reference-proof-store-v15.json")
    new_http = _load("http-reference-ops-run-terminal-v16.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_ops_run_terminal_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == _load("actions-reference-ops-run-terminal-v16.json")
