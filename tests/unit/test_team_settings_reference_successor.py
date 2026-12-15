"""Only the settings.team action is added in the team-settings catalog successor."""

import hashlib
import json
from pathlib import Path

from careerbrew import actions

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-ops-install-v16.json": "9b3dfe19ad2342f3271a05566d7f285e430cbbc523df8c26a260c9b298747867",
    "http-reference-ops-install-v16.json": "8941f54f6ce4d91de9dbbacd1d4436105b513ed8ab0ba92fbb450c533d45b0e9",
    "actions-reference-ops-run-args-v17.json": "d33ca0a9fd88b0fe0931e502c283349b3bb67500781ce8cc2490185f90fa8512",
    "http-reference-ops-run-args-v17.json": "115521670d8ec1ffa09c9fc11f6f78b83baade7f888da55bb85b714ea698e3fd",
}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_predecessor_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_team_settings_successor_changes_only_the_action_catalog():
    old = _load("actions-reference-ops-run-args-v17.json")
    new = _load("actions-reference-team-settings-v18.json")
    live = json.loads(json.dumps(actions.catalog()))
    assert live == _load("actions-reference-session-pr-v19.json")
    assert [a for a in live if a["name"] != "work.session.pr-state"] == new
    assert sum(a["name"] == "work.session.pr-state" for a in live) == 1
    assert [a for a in new if a["name"] != "settings.team"] == old
    assert sum(a["name"] == "settings.team" for a in new) == 1
    expected = _load("http-reference-ops-run-args-v17.json")
    for index in (0, 4):
        row = expected[index]
        row["body"]["actions"] = new
        row["headers"]["content-length"] = str(len(json.dumps(row["body"]).encode()))
    assert _load("http-reference-team-settings-v18.json") == expected
