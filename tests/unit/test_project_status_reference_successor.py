"""The project-status successor (v17) adds activate/deactivate and `work project list --status` to the frozen ops-install-v16 reference (#520)."""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-ops-install-v16.json": "9b3dfe19ad2342f3271a05566d7f285e430cbbc523df8c26a260c9b298747867",
    "http-reference-ops-install-v16.json": "8941f54f6ce4d91de9dbbacd1d4436105b513ed8ab0ba92fbb450c533d45b0e9",
}
ADDED = {"work.project.activate", "work.project.deactivate"}
CHANGED = {"work.project.list"}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v16_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_adds_status_actions_and_the_list_filter_only():
    old = {a["name"]: a for a in _load("actions-reference-ops-install-v16.json")}
    new = _load("actions-reference-project-status-v17.json")
    assert {a["name"] for a in new} - set(old) == ADDED
    assert set(old) <= {a["name"] for a in new}
    for action in new:
        if action["name"] in ADDED:
            continue
        before = old[action["name"]]
        changed = {k for k in set(before) | set(action) if before.get(k) != action.get(k)}
        assert changed == ({"args"} if action["name"] in CHANGED else set()), action["name"]
    old_args = {a["name"]: a for a in old["work.project.list"]["args"]}
    new_args = {a["name"]: a for a in next(a for a in new if a["name"] == "work.project.list")["args"]}
    assert set(new_args) - set(old_args) == {"status"}
    assert new_args["status"]["choices"] == ["active", "inactive", "all"]
    for name, arg in old_args.items():
        assert new_args[name] == arg


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-project-status-v17.json")
    old_http = _load("http-reference-ops-install-v16.json")
    new_http = _load("http-reference-project-status-v17.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_project_status_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == _load("actions-reference-project-status-v17.json")
