"""Issue #859: after a rename, a new goal with the old title must not be refused as a duplicate."""

import pytest

from careerbrew import goals


def test_a_new_goal_with_a_renamed_goals_old_title_saves(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00")
    [old] = goals.set_queue([{"kind": "learn", "title": "Learn graphs"}])["queue"]
    renamed = {**old, "title": "Learn trees"}  # the Goals form keeps the old id on an edit
    r = goals.set_queue([renamed, {"kind": "learn", "title": "Learn graphs"}])
    assert [g["title"] for g in r["queue"]] == ["Learn trees", "Learn graphs"]
    assert [g["id"] for g in r["queue"]] == ["learn-graphs", "learn-graphs-2"], "the edited goal keeps its id; the new one gets a free id"


def test_goal_set_after_a_rename_adds_a_goal_and_keeps_the_renamed_one(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00")
    [old] = goals.set_queue([{"kind": "learn", "title": "Learn graphs", "date": "2026-12-14"}])["queue"]
    goals.set_queue([{**old, "title": "Learn trees"}])
    r = goals.set_or_queue({"kind": "learn", "title": "Learn graphs"})
    assert [g["title"] for g in r["queue"]] == ["Learn trees", "Learn graphs"], "the renamed goal is not taken for an edit"
    assert [g["id"] for g in r["queue"]] == ["learn-graphs", "learn-graphs-2"]
    assert r["kept"]["title"] == "Learn trees"


def test_two_goals_with_the_same_title_are_still_refused(home):
    with pytest.raises(goals.GoalError, match="same title"):
        goals.set_queue([{"kind": "learn", "title": "Learn graphs"}, {"kind": "custom", "title": "learn  GRAPHS"}])
