"""The merge-train successor joins the three v17 siblings of ops-run-args-v17 into one frozen catalog.

Three pull requests each froze their own successor of ops-install-v16: job-plan (the funnel metric choice,
#403), project-status (project activate and deactivate, #520) and feed-analysis (work feed pending and
analyze, #425). Main had frozen ops-run-args-v17. v18 is the live catalog with all four; every action it
changes or adds comes from one sibling, and the HTTP pair changes only its two catalog answers.
"""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
SIBLINGS = ("job-plan", "project-status", "feed-analysis")
PINS = {
    "actions-reference-ops-run-args-v17.json": "d33ca0a9fd88b0fe0931e502c283349b3bb67500781ce8cc2490185f90fa8512",
    "http-reference-ops-run-args-v17.json": "115521670d8ec1ffa09c9fc11f6f78b83baade7f888da55bb85b714ea698e3fd",
}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v17_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_each_change_comes_from_one_sibling_successor():
    v16 = {a["name"]: a for a in _load("actions-reference-ops-install-v16.json")}
    base = _load("actions-reference-ops-run-args-v17.json")
    new = _load("actions-reference-merge-train-v18.json")
    names = [a["name"] for a in new]
    assert [n for n in names if n in {a["name"] for a in base}] == [a["name"] for a in base]
    siblings = [{a["name"]: a for a in _load(f"actions-reference-{s}-v17.json")} for s in SIBLINGS]
    kept = {a["name"]: a for a in base}
    changed = []
    for action in new:
        if kept.get(action["name"]) == action:
            continue
        sources = [s for s in siblings if s.get(action["name"]) == action and v16.get(action["name"]) != action]
        assert len(sources) == 1, action["name"]
        changed.append(action["name"])
    assert sorted(changed) == sorted(["jobs.metric", "work.project.list", "work.project.deactivate", "work.project.activate", "work.feed.pending", "work.feed.analyze"])


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-merge-train-v18.json")
    old_http = _load("http-reference-ops-run-args-v17.json")
    new_http = _load("http-reference-merge-train-v18.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before


def test_the_live_catalog_equals_the_merge_train_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    assert json.loads(json.dumps(actions.catalog())) == _load("actions-reference-merge-train-v18.json")
