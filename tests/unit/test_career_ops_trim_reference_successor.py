"""The career-ops trim successor removes the overlap job actions from the frozen career-ops-v13 reference and adds `jobs levels` (US-126).

careerbrew no longer scans boards, filters, rates or learns from jobs: career-ops does. Four kept actions changed only
their help text (and, for `jobs choose` and `jobs unchoose`, which id they take: a career-ops report number).
One action is added: `jobs levels`, the levels.fyi pay bands careerbrew keeps as an extra on career-ops's offer modes;
before, they came only inside the removed `jobs scan`.
"""

import hashlib
import json
import runpy
import subprocess
from pathlib import Path

import pytest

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
    assert live == _load("actions-reference-career-ops-trim-v14.json")


def test_generator_reproduces_the_reviewed_successor_and_refuses_drift(tmp_path, capsys):
    generate = runpy.run_path(str(ROOT / "scripts/action-reference.py"))["generate"]
    for filename in PINS:
        (tmp_path / filename).write_bytes((FIXTURES / filename).read_bytes())
    before = "career-ops-v13"
    after = "career-ops-trim-v14"
    rows = _load(f"actions-reference-{after}.json")

    generate(tmp_path, before, after, rows, check=False)
    printed = capsys.readouterr().out.splitlines()
    for line, kind in zip(printed, ["actions", "http"], strict=True):
        name = f"{kind}-reference-{after}.json"
        frozen = (FIXTURES / name).read_bytes()
        assert (tmp_path / name).read_bytes() == frozen
        assert line == f"{hashlib.sha256(frozen).hexdigest()}  {name}"
    generate(tmp_path, before, after, rows, check=True)

    changed = tmp_path / f"http-reference-{after}.json"
    changed.write_bytes(b"altered")
    for check in [False, True]:
        with pytest.raises(ValueError, match="frozen reference differs"):
            generate(tmp_path, before, after, rows, check=check)
        assert changed.read_bytes() == b"altered"

    generate(tmp_path, before, "unchanged", _load(f"actions-reference-{before}.json"), check=False)
    assert not list(tmp_path.glob("*-unchanged.json"))


def test_disjoint_action_edits_merge_and_generate_both_responses(tmp_path):
    tool = runpy.run_path(str(ROOT / "scripts/action-reference.py"))

    def git(*args):
        subprocess.run(["git", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.com", "-c", "commit.gpgSign=false", *args], cwd=tmp_path, check=True)

    git("init", "-b", "base", "--template=")
    git("config", "core.hooksPath", "/dev/null")
    before = "career-ops-trim-v14"
    for kind in ("actions", "http"):
        name = f"{kind}-reference-{before}.json"
        (tmp_path / name).write_bytes((FIXTURES / name).read_bytes())
    git("add", ".")
    git("commit", "-m", "fixture")
    previous = _load(f"actions-reference-{before}.json")
    edits = tmp_path / "changes"
    for branch in ("left", "right"):
        git("checkout", "-b", branch, "base")
        edits.mkdir(exist_ok=True)
        row = {**previous[0], "name": branch}
        (edits / f"{branch}.json").write_text(json.dumps({"before": None, "after": row, "insert_after": previous[0]["name"]}))
        git("add", "changes")
        git("commit", "-m", branch)
    git("merge", "--no-edit", "left")
    merged = tool["compose"](previous, edits)
    assert [r["name"] for r in merged] == [previous[0]["name"], "left", "right", *[r["name"] for r in previous[1:]]]
    tool["generate"](tmp_path, before, "merged", merged, check=False)
    assert json.loads((tmp_path / "actions-reference-merged.json").read_bytes()) == merged
    http = json.loads((tmp_path / "http-reference-merged.json").read_bytes())
    assert [case["body"]["actions"] for case in http if case["path"] == "/api/actions" and case["status"] == 200] == [merged, merged]
