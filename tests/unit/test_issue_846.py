"""Issue #846: Teach me's 'Save my fix' updates the card in place and survives a Notion re-import."""

import json
import shutil

import pytest

from careerbrew import goals, notion_import, paths, store, teacher
from careerbrew.tutor import cards

from .conftest import FIXTURES

BUNDLE = FIXTURES / "notion-bundle"


def _import(home, folder=BUNDLE):
    home.mkdir(parents=True, exist_ok=True)
    store.write_yaml(home / "settings.yaml", {"cards_new_per_day": 0})
    goals.set_upcoming({"kind": "promotion", "title": "Promo case", "minutes_per_day": 90})
    return notion_import.run(folder)


def _next_validate():
    step = teacher.next_step()
    assert step["kind"] == "validate", f"expected a validate step, got {step['kind']}"
    return step


def test_save_my_fix_on_a_notion_card_updates_it_in_place_without_a_second_card(home):
    _import(home)
    step = _next_validate()
    cid = step["card"]["id"]
    assert cid == "notion-f1"

    reply = teacher.complete(step, {"decision": "fix", "answer": "Append at the end, then sift up."})

    assert reply["message"] == "Fixed and validated."
    deck = {k: c for k, c in cards.all_cards().items() if c["deck"] == "notion"}
    assert len(deck) == 4, "a fix updates the card, never adds a second one"
    assert deck[cid]["answer"] == "Append at the end, then sift up."
    assert deck[cid]["question"] == step["card"]["question"]
    assert _next_validate()["card"]["id"] == "notion-f2", "the fixed card leaves the check queue"


def test_a_fix_survives_a_notion_reimport_and_keeps_its_review_schedule(home):
    _import(home)
    cards.review("notion-f1", "good")
    step = _next_validate()
    teacher.complete(step, {"decision": "fix", "answer": "Append at the end, then sift up."})

    notion_import.run(BUNDLE)

    deck = {k: c for k, c in cards.all_cards().items() if c["deck"] == "notion"}
    assert len(deck) == 4
    assert deck["notion-f1"]["answer"] == "Append at the end, then sift up."
    assert "notion-f1" in cards.scheduled()
    assert cards.stats()["reviewed_today"] == 1
    assert "notion-f1" in teacher.state()["validated_cards"]


def test_editing_the_answer_in_notion_replaces_a_stale_fix(home, tmp_path):
    _import(home)
    teacher.complete(_next_validate(), {"decision": "fix", "answer": "Append at the end, then sift up."})

    bundle = tmp_path / "bundle"
    shutil.copytree(BUNDLE, bundle)
    rows = json.loads((bundle / "flashcards.json").read_text(encoding="utf-8"))
    rows[0]["answer"] = "Edited in Notion after the fix."
    (bundle / "flashcards.json").write_text(json.dumps(rows), encoding="utf-8")
    notion_import.run(bundle)

    assert cards.all_cards()["notion-f1"]["answer"] == "Edited in Notion after the fix."


def test_save_my_fix_on_a_mine_card_updates_it_in_place(home):
    c = cards.add("What is a heap?", "A wrong answer.", ["cs"])
    step = {"kind": "validate", "card": c}
    teacher.complete(step, {"decision": "fix", "answer": "A tree where each parent beats its children."})
    mine = [x for x in cards.all_cards().values() if x["deck"] == "mine"]
    assert len(mine) == 1
    assert mine[0]["id"] == c["id"]
    assert mine[0]["answer"] == "A tree where each parent beats its children."


def test_cards_update_validates_its_input_and_encrypts_the_override(home):
    _import(home)
    with pytest.raises(ValueError, match="answer"):
        cards.update("notion-f1", "   ")
    with pytest.raises(KeyError):
        cards.update("notion-missing", "an answer")
    cards.update("notion-f1", "CANARY-FIX-8K answer")
    raw = (paths.sub("tutor", "card-overrides.json")).read_bytes().decode("latin-1")
    assert "CANARY-FIX-8K" not in raw
