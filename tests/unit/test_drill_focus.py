"""#771, #772, #774, #775. One checked grade drives scheduling and progress."""

import json
from datetime import datetime, timedelta

import pytest

from careerbrew import cli, config, goals, server, store
from careerbrew.tutor import cards, engine, voice


def test_checked_voice_grade_is_the_only_review(home):
    item = "arrays-two-pointers-1"
    voice.answer(item, text="clarify brute force correct linear test case")
    assert not engine.cards()
    engine.record(item, ["clarify"])
    assert [row["score"] for row in engine.attempts()] == [0.2]
    assert len(store.read_jsonl(home / "tutor/readiness.jsonl")) == 1


def test_good_drill_stays_out_of_the_same_session():
    at = engine.now()
    item = "arrays-two-pointers-1"
    row = engine.record(item, ["clarify", "approach", "correct", "test"], at=at)
    assert datetime.fromisoformat(row["due"]) >= at + timedelta(days=1)
    assert engine.next_item(at=at + timedelta(minutes=30))["id"] != item


def test_next_gives_gradeable_criteria(capsys):
    assert cli.main(["drill", "next", "--json"]) == 0
    item = json.loads(capsys.readouterr().out)
    assert item["criteria"] == [{"id": c["id"], "text": c["text"]} for c in engine.rubrics()[item["rubric"]]["criteria"]]
    assert cli.main(["drill", "answer", item["id"], "--met", "clarify, approach"]) == 0
    assert engine.attempts()[0]["score"] == 0.4


def test_staff_progress_and_selection(home, capsys):
    config.set_value("target_level", "staff")
    for item in ["sd-staff-feed-1-worked", "beh-staff-scope-1", "deep-dive-overview-1"]:
        criteria = engine.rubrics()[engine.items()[item]["rubric"]]["criteria"]
        engine.record(item, [c["id"] for c in criteria])
    latest = store.read_jsonl(home / "tutor/readiness.jsonl")[-1]["readiness"]
    assert latest > 0
    assert cli.main(["drill", "progress"]) == 0
    assert f"readiness {latest:.0%} over" in capsys.readouterr().out
    config.set_value("target_level", "senior")
    engine.record("arrays-two-pointers-1", [])
    assert store.read_jsonl(home / "tutor/readiness.jsonl")[-1]["readiness"] == 0


def test_staff_items_compete_before_core_is_exhausted():
    config.set_value("target_level", "staff")
    for _ in range(5):
        item = server.drill_view()["item"]
        if item["topic"].startswith("staff"):
            return
        engine.record(item["id"], [])
    raise AssertionError("only core drills offered")


@pytest.mark.parametrize("topics", [["ai engineering"], []])
def test_the_ai_engineering_goal_serves_its_drill_topics_first(topics):
    goals.set_upcoming({"kind": "job-search", "title": "Synthetic", "topics": topics})
    served = engine.next_item(["arrays and hashing"])["topic"]
    assert (served in engine.AI_DRILL_TOPICS) is bool(topics)


def test_ai_cards_come_up_under_the_ai_engineering_goal(monkeypatch):
    monkeypatch.delenv("CAREERBREW_PUBLIC_CARDS")  # the shipped deck holds the AI cards
    goals.set_upcoming({"kind": "job-search", "title": "Synthetic", "topics": ["ai engineering"]})
    assert cards.queue(limit=1, topics=goals.focus()["card_topics"])[0]["topic"] == "ai engineering"


def test_an_ai_learner_meets_the_worked_example_first():
    goals.set_upcoming({"kind": "job-search", "title": "Synthetic", "topics": ["ai engineering"]})
    assert engine.next_item()["id"] == "ai-sd-support-1-worked"
    for item, row in engine.items().items():
        if row["topic"] in engine.AI_DRILL_TOPICS and item not in ("ai-sd-support-2-faded", "ai-sd-support-3-solo"):
            engine.record(item, [])
    assert engine.next_item()["id"] == "ai-sd-support-2-faded"


def test_without_the_ai_goal_ties_still_break_by_id():
    others = [iid for iid, it in engine.items().items() if it["topic"] not in engine.AI_DRILL_TOPICS]
    assert engine.next_item()["id"] == min(others)


def test_without_the_ai_goal_no_ai_drill_is_offered_after_the_focus_is_done():
    for iid, it in engine.items().items():
        if it["topic"] in engine.target_topics():
            engine.record(iid, [])
    assert engine.next_item(engine.target_topics())["topic"] not in engine.AI_DRILL_TOPICS
