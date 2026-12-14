"""`day next` names the goal's study blocks that the plan puts first (issue #811, US-24, US-47)."""

import pytest

from careerbrew import goals, store
from careerbrew.day import planner, watch
from careerbrew.work import priorities


@pytest.fixture
def clock(home, monkeypatch):
    def at(iso):
        monkeypatch.setenv("CAREERBREW_NOW", iso)

    at("2026-11-02T09:00+00:00")  # a Monday
    return at


def _interview_on_friday():
    r = goals.set_upcoming({"kind": "interview", "title": "Onsite", "company": "Datadog", "date": "2026-11-06"})
    schedule = r["plan"]["schedule"]
    assert schedule and schedule[0]["task"].startswith("goal:"), "the plan puts study first"
    return schedule


def test_the_next_step_is_the_first_study_block_of_the_plan(clock):
    schedule = _interview_on_friday()
    nxt = planner.next_step()
    assert (nxt["kind"], nxt["task"], nxt["title"]) == ("study", schedule[0]["task"], schedule[0]["title"]), nxt
    assert "careerbrew teach next" in nxt["text"], "it names the command that gives the study step"
    assert "Teach me" in nxt["plain"], "the web app names its own view, not a command"


def test_a_study_block_comes_before_an_open_task(clock):
    priorities.add("write design doc", impact=3, urgency=3, estimate_h=0.5, competencies=[])
    schedule = _interview_on_friday()
    assert any(not s["task"].startswith("goal:") for s in schedule), "the task is planned after the study blocks"
    assert planner.next_step()["kind"] == "study"


def test_a_study_block_whose_time_passed_gives_way_to_the_next_one(clock):
    schedule = _interview_on_friday()
    study = [s for s in schedule if s["task"].startswith("goal:")]
    assert len(study) >= 2, study
    clock(study[0]["end"])
    assert planner.next_step()["task"] == study[1]["task"], "a block with no done state is not named forever"
    clock(study[-1]["end"])
    assert planner.next_step()["kind"] != "study", "after the last block, the plan's tasks or a small step follow"


def test_a_goal_removed_since_the_plan_was_written_is_skipped(clock):
    _interview_on_friday()
    path = planner.plan_path(planner.calendar.now().date())
    stale = store.read_json(path, {})
    goals.remove(goals.load()["queue"][0]["id"])
    store.write_json(path, stale)  # the plan written before the goal went still holds its study blocks
    assert planner.next_step()["kind"] != "study"


def test_the_watcher_suggests_the_study_block(clock, monkeypatch):
    schedule = _interview_on_friday()
    notes = []
    monkeypatch.setattr(watch, "notify", notes.append)
    watch._maybe_suggest()
    assert len(notes) == 1 and schedule[0]["title"] in notes[0], notes
    watch._maybe_suggest()
    assert len(notes) == 1, "the same suggestion is not sent twice"
