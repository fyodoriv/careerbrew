"""scripts/card-refresh.py: the careerbrew-card-refresh skill's check, apply and reapply.

Synthetic cards only. Each test breaks or fixes one rule from prompts/card-rules.md.
"""

import importlib.util
from pathlib import Path

import pytest
import yaml

from careerbrew import paths, store
from careerbrew.tutor import cards, public

ROOT = Path(__file__).resolve().parents[2]
EXPLANATION = "\n\n".join(f"{s}\n" + " ".join(["word"] * 40) for s in public.SECTIONS)


def _load():
    spec = importlib.util.spec_from_file_location("card_refresh", ROOT / "scripts" / "card-refresh.py")
    assert spec and spec.loader
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


cr = _load()


def pub(q="What is a heap?", **kw):
    return {"id": f"kb-{public.qhash(q)}", "question": q, "answer": "A tree where each parent is ordered before its children.", "topic": "computer science", "tags": ["heap"], "explanation": EXPLANATION, "match": [], "prompt": "x", **kw}


@pytest.fixture
def deck(tmp_path, monkeypatch):
    folder = tmp_path / "cards"
    monkeypatch.setattr(public, "cards_dir", lambda: folder)
    return folder


def write_public(folder: Path, rows):
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "computer-science.yaml").write_text(yaml.safe_dump({"cards": rows}, sort_keys=False))


def test_every_card_needs_review_until_it_is_stamped_then_check_passes(deck, capsys):
    write_public(deck, [pub(), pub("What is a trie?")])
    mine = cards.add("Tell me about a time you led a launch?", "Synthetic launch story cue.", ["behavioural"])
    assert cr.main(["check"]) == 1
    assert "2 need review" in capsys.readouterr().out
    plan = [{"deck": "public", "action": "keep", "id": c["id"]} for c in public.load()]
    plan.append({"deck": "private", "action": "keep", "id": mine["id"]})
    cr.apply(plan)
    assert cr.main(["check"]) == 0
    out = capsys.readouterr().out
    assert "0 change(s) needed" in out
    assert "heap" not in out and "launch" not in out, "check never prints card text"


def test_the_hard_rules_refuse_a_plan_and_write_nothing(deck):
    write_public(deck, [pub()])
    cid = pub()["id"]
    before = (deck / "computer-science.yaml").read_text()
    bad = {
        "H1-question": {"question": "Explain a heap."},
        "H2-long-answer": {"answer": " ".join(["word"] * 61)},
        "H3-enumeration": {"answer": "- a\n- b\n- c\n- d"},
        "H5-markup": {"answer": "Use a <br> tag for this answer."},
    }
    for rule, fields in bad.items():
        with pytest.raises(cr.PlanError, match=rule):
            cr.apply([{"deck": "public", "action": "rewrite", "id": cid, **fields}])
    assert (deck / "computer-science.yaml").read_text() == before
    ok = cr.hard_problems({"question": "What does `<link rel=preload>` do?", "answer": "It fetches `<link>` targets early."})
    assert ok == [], "markup inside backticks is code, not noise"


def test_merge_keeps_the_target_and_its_private_matches(deck):
    a, b = pub("What is a heap?", match=["aaa"]), pub("What is a binary heap?", match=["bbb"])
    write_public(deck, [a, b])
    res = cr.apply([{"deck": "public", "action": "merge", "id": b["id"], "into": a["id"]}, {"deck": "public", "action": "keep", "id": a["id"]}])
    left = {c["id"]: c for c in public.load()}
    assert list(left) == [a["id"]]
    assert left[a["id"]]["match"] == ["aaa", "bbb"]
    assert left[a["id"]]["refreshed"] == cr.rules_hash()
    assert res["counts"] == {"public merge": 1, "public keep": 1}


def test_a_rewrite_keeps_the_card_id_and_its_review_history():
    c = cards.add("What is CAP?", "Synthetic answer about consistency and availability.", ["system design"])
    cards.review(c["id"], "good")
    res = cr.apply([{"deck": "private", "action": "rewrite", "id": c["id"], "question": "What does the CAP theorem say?"}])
    assert res["dropped_history"] == 0
    assert c["id"] in cards.scheduled()
    assert cards.all_cards()[c["id"]]["question"] == "What does the CAP theorem say?"
    res = cr.apply([{"deck": "private", "action": "delete", "id": c["id"]}])
    assert res["dropped_history"] == 1, "a delete reports the review history it stops"


def test_a_private_copy_of_a_public_card_is_a_change_unless_it_is_personal(deck):
    q = "Tell me about a time you disagreed with a colleague?"
    write_public(deck, [pub(q, topic="behavioural", refreshed=cr.rules_hash())])
    mine = cards.add(q, "Synthetic disagreement story cue.", ["behavioural"])
    assert cr.review_needed()["private"][mine["id"]] == ["not-reviewed", "H4-repeats-public"]
    cr.apply([{"deck": "private", "action": "keep", "id": mine["id"], "personal": True}])
    assert cr.review_needed() == {"public": {}, "private": {}}


def test_reapply_restores_private_decisions_after_a_notion_reimport():
    rows = [{"id": "notion-1", "question": "What is a heap?", "answer": "Synthetic."}, {"id": "notion-2", "question": "Old question?", "answer": "Synthetic."}]
    cards.write_deck("notion", rows)
    cr.apply([{"deck": "private", "action": "delete", "id": "notion-1"}, {"deck": "private", "action": "rewrite", "id": "notion-2", "question": "New question?", "personal": True}])
    cards.write_deck("notion", rows)  # what a Notion re-import does
    need = cr.review_needed()["private"]
    assert need == {"notion-1": ["drift-removed-card-is-back"], "notion-2": ["drift-rewrite-lost"]}
    assert cr.reapply(dry_run=True) == {"removed": 1, "rewritten": 1}
    assert cr.review_needed()["private"] == need, "a dry run writes nothing"
    cr.reapply()
    assert cr.review_needed()["private"] == {}
    assert [c["question"] for c in cards.all_cards().values()] == ["New question?"]


def test_the_private_ledger_is_encrypted_at_rest():
    c = cards.add("Tell me about a CANARY-STORY-9Z time?", "Synthetic.", ["behavioural"])
    cr.apply([{"deck": "private", "action": "rewrite", "id": c["id"], "answer": "CANARY-STORY-9Z cue.", "personal": True}])
    path = paths.sub("tutor", "card-refresh.json")
    assert "CANARY-STORY-9Z" in (store.read_text(path) or "")
    assert "CANARY-STORY-9Z" not in path.read_bytes().decode("latin-1")


def test_an_added_public_card_must_meet_the_explanation_bar(deck):
    write_public(deck, [pub()])
    add = {"deck": "public", "action": "add", "question": "When do you use union-find?", "answer": "To track connected groups as edges arrive.", "topic": "leetcode", "tags": ["graphs"]}
    with pytest.raises(cr.PlanError, match="explanation"):
        cr.apply([add])
    cr.apply([{**add, "explanation": EXPLANATION}])
    added = next(c for c in public.load() if c["question"] == add["question"])
    assert added["id"] == f"kb-{public.qhash(add['question'])}"
    assert added["prompt"] == public.prompt_version()


def test_the_committed_public_deck_meets_the_current_card_rules(monkeypatch):
    """The public part of `card-refresh.py check`: a rules change or a new card needs the refresh in the same PR."""
    monkeypatch.setattr(public, "cards_dir", lambda: public.REPO_CARDS)
    need = cr.review_needed()["public"]
    assert need == {}, f"{len(need)} public card(s) need the careerbrew-card-refresh skill, e.g. {sorted(need.items())[:3]}"
