"""Teach me starts the AI engineering cards while the exercises run, not after the last one."""

import pytest
import yaml

from careerbrew import goals, paths, store, teacher
from careerbrew.tutor import cards, exercises

AREAS = yaml.safe_load((paths.REPO_ROOT / "knowledge/curricula/ai-engineering/areas.yaml").read_text(encoding="utf-8"))["areas"]
TAGS = [a["card_tag"] for a in AREAS]


@pytest.fixture(autouse=True)
def clock(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2027-01-04T09:00+00:00")
    monkeypatch.setenv("CAREERBREW_PUBLIC_CARDS", str(paths.REPO_ROOT / "knowledge" / "cards"))  # the shipped deck
    monkeypatch.delenv("CAREERBREW_EXERCISES")  # and the shipped exercises


def _goal(topics=("ai engineering",)):
    goals.set_upcoming({"kind": "job-search", "title": "AI Engineer", "topics": list(topics), "minutes_per_day": 600})


def _answer(step):
    if step["kind"] == "lesson":
        return {"confirmed": True}
    if step["kind"] == "card":
        return {"rating": "easy"}
    return {"code": exercises.get(step["exercise"]["id"])["solution"]}


def _walk(count):
    """Do `count` steps the right way. Returns (kind, area card tag) for each."""
    out = []
    for _ in range(count):
        step = teacher.next_step()
        out.append((step["kind"], next((t for t in (step.get("card") or {}).get("tags") or [] if t in TAGS), "")))
        teacher.complete(step, _answer(step))
    return out


def _after(kind, outcome, confirmed, ref="x"):
    store.write_json(teacher._state_path(), {"confirmed_patterns": confirmed})
    store.append_jsonl(teacher._log_path(), [{"at": "2027-01-04T09:00:00+00:00", "kind": kind, "outcome": outcome, "seconds": 0, "ref": ref, "rules": "x"}])


def test_a_new_card_follows_each_solved_exercise_from_an_area_already_taught():
    _goal()
    steps = _walk(9)
    # Python has 6 cards and 4 exercises: a second card follows, so all six are out before the last exercise (#1329).
    assert [k for k, _ in steps] == ["lesson", "exercise", "card", "card", "exercise", "card", "card", "exercise", "card"]
    assert {tag for kind, tag in steps if kind == "card"} == {"ai-python"}, "no card about an area with no lesson yet"


def test_the_area_just_practiced_gives_the_next_card():
    _goal()
    second = AREAS[1]
    solved = next(e["id"] for e in exercises.load() if e["pattern"] == second["pattern"])
    _after("exercise", "pass", [AREAS[0]["pattern"], second["pattern"]], ref=solved)
    assert second["card_tag"] in teacher.next_step()["card"]["tags"]


def test_a_card_seen_once_comes_back_before_new_material(monkeypatch):
    _goal()
    _walk(3)
    monkeypatch.setenv("CAREERBREW_NOW", "2027-02-20T09:00+00:00")
    step = teacher.next_step()
    assert step["kind"] == "card" and step["card"]["mode"] == "review"


def test_a_review_in_between_does_not_cancel_the_new_card():
    _goal()
    first = AREAS[0]
    seen = cards.next_new([first["card_tag"]])
    store.write_json(teacher._state_path(), {"confirmed_patterns": [first["pattern"]]})
    done = {"exercise": {"id": next(e["id"] for e in exercises.load() if e["pattern"] == first["pattern"])}}
    teacher._record("card", "good", 0, {"card": seen})
    teacher._record("exercise", "pass", 0, done)
    teacher._record("card", "good", 0, {"card": {**seen, "mode": "review"}})
    teacher._record("approve", "yes", 0, {})
    step = teacher.next_step()
    assert (step["kind"], step["card"]["mode"]) == ("card", "new"), "the solved exercise still earns its card"
    teacher._record("card", "good", 0, {"card": step["card"]})
    second = teacher.next_step()
    assert second["kind"] == "card", "this area has more cards than exercises"
    teacher._record("card", "good", 0, {"card": second["card"]})
    assert teacher.next_step()["kind"] == "exercise", "never a third card"


def test_a_failed_exercise_brings_no_new_card():
    _goal()
    _after("exercise", "fail", [AREAS[0]["pattern"]])
    assert teacher.next_step()["kind"] == "exercise"


def test_system_design_cards_open_after_every_other_lesson():
    _goal()
    patterns = [a["pattern"] for a in AREAS if a["pattern"]]
    for card in cards.all_cards().values():
        if set(card.get("tags") or []).intersection(TAGS[:-1]):
            cards.suspend(card["id"])
    teacher._record("drill", "good", 0, {"drill": {"id": "ai-debug-rag-1"}})  # this week's drill is done
    _after("exercise", "pass", patterns[1:])
    assert teacher.next_step()["kind"] == "lesson", "one lesson is still open"
    _after("exercise", "pass", patterns)
    assert "ai-system-design" in teacher.next_step()["card"]["tags"]


def test_no_new_card_without_the_topic():
    _goal(topics=())
    _after("exercise", "pass", [AREAS[0]["pattern"]])
    assert teacher.next_step()["kind"] == "lesson"


def test_no_new_card_after_low_ratings_or_past_the_daily_share():
    _goal()
    _after("exercise", "pass", [AREAS[0]["pattern"]])
    assert teacher.next_step()["kind"] == "card"
    for _ in range(teacher.LOW_TIMES):
        teacher.feedback("too many cards", "card", 1)
    assert teacher.next_step()["kind"] == "exercise"
    teacher._feedback_path().unlink()
    store.write_yaml(paths.data_root() / "settings.yaml", {"cards_new_per_day": 0})
    assert teacher.next_step()["kind"] == "exercise"
