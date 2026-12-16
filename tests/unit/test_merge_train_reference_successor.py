"""The merge-train successor joins the train's sibling successors of the action catalog into one frozen catalog.

Main froze signed-releases-v19, then session-pr-v20 (work session pr-state, #601). Seven pull requests on the
train each froze their own successor from an older base: job-plan (the funnel metric choice, #403), project-status (project activate and deactivate, #520),
feed-analysis (work feed pending and analyze, #425), project-sources (#424), indie-readback (#385),
indie-reading (#353) and jobs-log-date (#722). merge-train-v20 is the live catalog with all of them and main's session-pr-v20; every action it
changes or adds comes from one sibling, and the HTTP pair changes only its two catalog answers.
"""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
SIBLINGS = ("job-plan-v17", "project-status-v17", "feed-analysis-v17", "project-sources-v17", "indie-readback-v17", "indie-reading-v17", "jobs-log-date-v18", "session-pr-v20")
PINS = {
    "actions-reference-signed-releases-v19.json": "3e264f95d7a63d7bf117d1bb1de106496ec058386ef212af82401e76a03dfd8e",
    "http-reference-signed-releases-v19.json": "65205cf624472ac69ea36b5fa1465b2409c15185d926feea0d0fa1762e333a8a",
}
CHANGED = {
    "jobs.log": "jobs-log-date-v18",
    "jobs.metric": "job-plan-v17",
    "work.project.source": "project-sources-v17",
    "work.project.list": "project-status-v17",
    "work.project.deactivate": "project-status-v17",
    "work.project.activate": "project-status-v17",
    "work.feed.pending": "feed-analysis-v17",
    "work.feed.analyze": "feed-analysis-v17",
    "work.session.handoff": "indie-readback-v17",
    "indie.bet": "indie-reading-v17",
    "indie.measure": "indie-reading-v17",
    "work.session.pr-state": "session-pr-v20",
}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v19_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_each_change_comes_from_one_sibling_successor():
    base = _load("actions-reference-signed-releases-v19.json")
    new = _load("actions-reference-merge-train-v20.json")
    assert [a["name"] for a in new if a["name"] in {b["name"] for b in base}] == [b["name"] for b in base]
    siblings = {s: {a["name"]: a for a in _load(f"actions-reference-{s}.json")} for s in SIBLINGS}
    kept = {a["name"]: a for a in base}
    changed = {}
    for action in new:
        if kept.get(action["name"]) == action:
            continue
        sources = [s for s, rows in siblings.items() if rows.get(action["name"]) == action]
        assert len(sources) == 1, action["name"]
        changed[action["name"]] = sources[0]
    assert changed == CHANGED


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-merge-train-v20.json")
    old_http = _load("http-reference-signed-releases-v19.json")
    new_http = _load("http-reference-merge-train-v20.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_latest_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    # The first entry of the catalog chain names the current frozen pair.
    chain = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture/catalog-chain.in"
    revision = chain.read_text().split('"')[1]
    latest = chain.with_name(f"actions-reference-{revision}.json")
    assert json.loads(json.dumps(actions.catalog())) == json.loads(latest.read_bytes())


def test_prep_time_changes_only_the_event_hints():
    before = _load("actions-reference-peer-carry-v20.json")
    after = _load("actions-reference-prep-time-v22.json")
    changed = []
    for old, new in zip(before, after, strict=True):
        if old != new:
            changed.append(new["name"])
            for args in (old["args"], new["args"]):
                next(arg for arg in args if arg["name"] == "event_on").pop("help")
            assert old == new
    assert sorted(changed) == ["work.project.add", "work.project.set"]
