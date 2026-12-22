"""The public drill bank and rubrics are well formed, and the staff+ material follows its evidence.

Synthetic checks on repo files only; no private data.
"""

from datetime import UTC, datetime
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
ITEM_KEYS = {"id", "topic", "round", "rubric", "teach", "prompt"}


def _items() -> list[dict]:
    return yaml.safe_load((ROOT / "knowledge" / "topics.yaml").read_text())["items"]


def _rubrics() -> dict[str, dict]:
    out = {}
    for p in sorted((ROOT / "knowledge" / "rubrics").glob("*.yaml")):
        d = yaml.safe_load(p.read_text())
        out[d["id"]] = d
    return out


def test_every_rubric_criterion_is_one_whole_sentence_with_lowercase_cues():
    # A comma in an unquoted flow-mapping value splits the text into a stray key.
    for rid, rub in _rubrics().items():
        ids = [c["id"] for c in rub["criteria"]]
        assert len(ids) == len(set(ids)), rid
        for c in rub["criteria"]:
            assert set(c) == {"id", "text", "cues"}, f"{rid}/{c['id']}: extra keys {set(c) - {'id', 'text', 'cues'}}; quote the text"
            assert isinstance(c["text"], str) and len(c["text"]) > 20, f"{rid}/{c['id']}"
            assert c["cues"] and all(isinstance(x, str) and x == x.lower() for x in c["cues"]), f"{rid}/{c['id']}"


def test_every_drill_item_is_complete_unique_and_names_a_real_rubric():
    items, rubrics = _items(), _rubrics()
    ids = [it["id"] for it in items]
    assert len(ids) == len(set(ids))
    for it in items:
        assert ITEM_KEYS <= set(it), it["id"]
        assert it["rubric"] in rubrics, it["id"]
        assert it["round"] in {"coding", "system-design", "behavioral"}, it["id"]


def test_each_staged_topic_goes_from_worked_to_faded_to_solo():
    topics: dict[str, list[dict]] = {}
    for it in _items():
        if it.get("stage"):
            topics.setdefault(it["topic"], []).append(it)
    assert {"staff system design", "llm system design"} <= set(topics)
    for topic, staged in topics.items():
        order = [it["stage"] for it in staged]
        assert order[0] == "worked" and "faded" in order and order[-1] == "solo", topic
        assert order == sorted(order, key=["worked", "faded", "solo"].index), f"{topic}: a later stage never comes before an earlier one"
    worked = topics["staff system design"][0]["teach"]
    assert all(step in worked for step in ("Scope", "Numbers", "Design", "Trade-off", "10x", "Operations")), "the worked example shows every step"
    ai = topics["llm system design"][0]["teach"]
    assert all(step in ai for step in ("Scope", "Scoring", "Data", "Flow", "Numbers", "Failure")), "the worked example shows every step"


def test_a_new_learner_is_served_the_worked_example_before_the_faded_ones(home):
    # Review of #368: new items are served by (topic mastery, id), so the ids must keep the fading order.
    from careerbrew.tutor import engine

    order = []
    for _ in range(3):
        it = engine.next_item(focus_topics=["staff system design"])
        assert it is not None
        order.append(it["id"])
        engine.record(it["id"], [])
    stages = {x["id"]: x.get("stage") for x in _items()}
    assert [stages[i] for i in order] == ["worked", "faded", "faded"], order


def test_unfiltered_picker_reviews_then_teaches_worked_example_from_weakest_topic(monkeypatch):
    from careerbrew.tutor import engine

    bank = {iid: it for iid, it in engine.items().items() if it["topic"] in {"behavioral", "staff system design"}}
    monkeypatch.setattr(engine, "items", lambda: bank)

    # A successful review gives behavioral some mastery. Its other new drill sorts before the staff IDs.
    review_id = "beh-conflict-1"
    met = [c["id"] for c in engine.rubrics()["behavioral"]["criteria"]]
    engine.record(review_id, met, at=datetime(2026, 1, 1, tzinfo=UTC))
    due = engine.cards()[review_id].due

    review = engine.next_item(at=due)
    assert review is not None
    assert (review["mode"], review["id"]) == ("review", review_id)
    engine.record(review_id, met, at=due)

    new = engine.next_item(at=due)
    assert new is not None
    assert (new["mode"], new["topic"], new.get("stage")) == ("learn", "staff system design", "worked")


def test_the_staff_loop_is_covered():
    by_rubric: dict[str, int] = {}
    for it in _items():
        by_rubric[it["rubric"]] = by_rubric.get(it["rubric"], 0) + 1
    assert by_rubric.get("staff-system-design", 0) >= 5
    assert by_rubric.get("staff-behavioral", 0) >= 5
    assert by_rubric.get("deep-dive", 0) >= 3
    assert len(list((ROOT / "knowledge" / "exercises").glob("*.yaml"))) >= 100, "graded coding drills"


def test_each_learning_method_is_a_rule_with_a_cited_source():
    strategy = yaml.safe_load((ROOT / "knowledge" / "strategy.yaml").read_text())
    sources = yaml.safe_load((ROOT / "knowledge" / "sources.yaml").read_text())["sources"]
    rules = {r["id"]: r for r in strategy["rules"]}
    for rid in ("drill-retrieval", "drill-spacing", "drill-interleave", "drill-deliberate", "drill-fading", "weekly-calibration"):
        assert rules[rid]["sources"], rid
        assert all(s in sources and sources[s]["url"].startswith("https://") for s in rules[rid]["sources"]), rid
