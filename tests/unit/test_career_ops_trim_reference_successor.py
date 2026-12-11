"""The career-ops trim successor removes the overlap job actions from the frozen career-ops-v13 reference and adds `jobs levels` (US-126).

careerbrew no longer scans boards, filters, rates or learns from jobs: career-ops does. Four kept actions changed only
their help text (and, for `jobs choose` and `jobs unchoose`, which id they take: a career-ops report number).
One action is added: `jobs levels`, the levels.fyi pay bands careerbrew keeps as an extra on career-ops's offer modes;
before, they came only inside the removed `jobs scan`.
"""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-career-ops-v13.json": "db14b7de284001fec617d47b0421c56ab87b491b7bddffe120438af7131fa2ba",
    "http-reference-career-ops-v13.json": "310ae3b2a2cdc61498536102c6106361c02b9c23f370a5c1e0a187c9068df1af",
}
REMOVED = {"jobs.learn", "jobs.linkedin-import", "jobs.list", "jobs.preset", "jobs.rate", "jobs.scan"}
ADDED = {"jobs.levels"}
REWORDED = {"jobs.choose": {"args", "help"}, "jobs.unchoose": {"args", "help"}, "jobs.strategy": {"help"}, "mail.scan": {"help"}}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v13_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_the_successor_removes_the_overlap_actions_rewords_four_and_adds_jobs_levels():
    old = {a["name"]: a for a in _load("actions-reference-career-ops-v13.json")}
    new = _load("actions-reference-career-ops-trim-v14.json")
    assert set(old) - {a["name"] for a in new} == REMOVED
    assert {a["name"] for a in new} - set(old) == ADDED
    assert [a["name"] for a in new if a["name"] not in ADDED] == [n for n in old if n not in REMOVED], "same order"
    for action in new:
        if action["name"] in ADDED:
            continue
        before = old[action["name"]]
        changed = {k for k in set(before) | set(action) if before.get(k) != action.get(k)}
        assert changed == REWORDED.get(action["name"], set()), action["name"]


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-career-ops-trim-v14.json")
    old_http = _load("http-reference-career-ops-v13.json")
    new_http = _load("http-reference-career-ops-trim-v14.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_trim_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert [a for a in live if a["name"] != "settings.team"] == _load("actions-reference-career-ops-trim-v14.json")


def test_team_settings_successor_changes_only_the_action_catalog():
    actions = _load("actions-reference-team-settings-v15.json")
    assert [a for a in actions if a["name"] != "settings.team"] == _load("actions-reference-career-ops-trim-v14.json")
    assert sum(a["name"] == "settings.team" for a in actions) == 1
    expected = _load("http-reference-career-ops-trim-v14.json")
    for index in (0, 4):
        row = expected[index]
        row["body"]["actions"] = actions
        row["headers"]["content-length"] = str(len(json.dumps(row["body"]).encode()))
    assert _load("http-reference-team-settings-v15.json") == expected
