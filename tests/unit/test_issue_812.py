"""An urgent task added after the plan was saved can become the next step."""

from datetime import date

import pytest

from careerbrew import server, store
from careerbrew.day import planner, watch
from careerbrew.work import priorities

DAY = date(2026, 10, 19)


@pytest.fixture
def saved_plan(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-19T09:00")
    priorities.add("Refactor a synthetic module", 3, 3, 2, [])
    assert planner.build(DAY)["schedule"][0]["task"] == "t001"
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-19T12:00")
    return planner.plan_path(DAY)


def test_due_today_task_overtakes_the_saved_recommendation(saved_plan, monkeypatch):
    before = saved_plan.read_bytes()
    new = priorities.add("Send a synthetic interview thank-you", 5, 5, 0.5, [], due=DAY.isoformat())

    suggestion = planner.next_step()
    assert suggestion["task"] == new["id"]
    assert "due 2026-10-19" in suggestion["reason"]
    notes = []
    monkeypatch.setattr(watch, "notify", notes.append)
    watch._maybe_suggest()
    assert len(notes) == 1 and new["title"] in notes[0]
    assert saved_plan.read_bytes() == before
    assert server.today()["next"]["task"] == new["id"]


@pytest.mark.parametrize(
    ("due", "hours", "impact", "urgency", "source", "expected"),
    [
        ("2026-10-18", 0.5, 5, 5, "user", "t002"),  # Overdue and higher ranked
        ("2026-10-20", 0.5, 5, 5, "user", "t001"),  # Due tomorrow
        ("2026-10-19", 3.5, 5, 5, "user", "t001"),  # Exceeds the window after calibration
        ("2026-10-19", 3, 1, 1, "user", "t001"),  # Lower ranked
        ("2026-10-19", 0.5, 5, 5, "agent", "t001"),  # Still awaiting acceptance
    ],
)
def test_saved_task_gives_way_only_to_an_eligible_task(home, saved_plan, due, hours, impact, urgency, source, expected):
    store.append_jsonl(home / "metrics.jsonl", [{"metric": "estimate_ratio", "value": 1.6}])
    priorities.add("Check the synthetic release", impact, urgency, hours, [], due=due, source=source, why="Synthetic fixture")
    assert planner.next_step()["task"] == expected
