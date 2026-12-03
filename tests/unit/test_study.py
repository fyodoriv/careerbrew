"""US-125: the study coach (careerbrew.tutor.study). Synthetic data only: scratch data root, made-up cards."""

import json
import math
from datetime import UTC, datetime, timedelta

import pytest

from careerbrew import cli, machine, store
from careerbrew.tutor import cards, study
from careerbrew.workday import mode

AT = datetime(2026, 12, 10, 10, 0, tzinfo=UTC)  # a Thursday


@pytest.fixture(autouse=True)
def pinned(monkeypatch, tmp_path):
    monkeypatch.setenv("CAREERBREW_NOW", AT.isoformat())
    empty = tmp_path / "no-public-cards"
    empty.mkdir()
    monkeypatch.setenv("CAREERBREW_PUBLIC_CARDS", str(empty))


def _ask_rows(*rows):
    """Write a synthetic study log: (p, p_fsrs, correct, seconds, answers_before, at) per ask."""
    out = []
    for i, (p, pf, ok, sec, before, at) in enumerate(rows, 1):
        out.append({"kind": "ask", "id": f"s{i}", "item": f"screen:x{i}", "source": "screen", "group": "screen", "topic": "pitch", "p": p, "p_fsrs": pf, "x": [1, 0, 0, 0], "streak": 0, "answers_before": before, "at": at})
        out.append({"kind": "answer", "id": f"s{i}", "correct": ok, "confidence": 3, "seconds": sec, "rating": "good", "due": at, "at": at})
    store.write_jsonl(store_path(), out)


def store_path():
    from careerbrew import paths

    return paths.sub("tutor", "study-log.jsonl")


# 1. The FSRS adapter and the grade


@pytest.mark.parametrize(("correct", "confidence", "grade"), [(False, 4, "again"), (True, 1, "hard"), (True, 2, "hard"), (True, 3, "good"), (True, 4, "easy")])
def test_an_answer_becomes_an_fsrs_grade(correct, confidence, grade):
    assert study.rating(correct, confidence) == grade


def test_the_fsrs_adapter_schedules_and_reads_recall():
    assert study.fsrs_recall(None, AT) is None
    state = study.fsrs_review(None, "good", AT)
    state = study.fsrs_review(state, "good", AT + timedelta(days=1))
    due = datetime.fromisoformat(state["due"])
    assert due > AT + timedelta(days=1)
    soon, late = study.fsrs_recall(state, AT + timedelta(days=1)), study.fsrs_recall(state, AT + timedelta(days=60))
    assert soon is not None and late is not None and 0 < late < soon <= 1


# 2. The learner model


def test_the_model_starts_at_the_fsrs_recall():
    for base in (0.2, 0.5, 0.9):
        assert study.predict(study.W0, study.features(base, 0, False)) == pytest.approx(base, abs=1e-6)


def test_three_right_answers_teach_the_model_to_predict_the_fourth():
    """The owner's theory: after 3 right answers, the 4th is likely right, even when FSRS alone says 50%."""
    w = list(study.W0)
    x = study.features(0.5, 3, False)
    before = study.predict(w, x)
    for _ in range(40):
        w = study.learn(w, x, True)
    assert before == pytest.approx(0.5, abs=1e-6)
    assert study.predict(w, x) > 0.7
    assert w[2] > 0, "the streak weight grew"


def test_a_wrong_answer_moves_the_prediction_down():
    x = study.features(0.8, 0, False)
    w = study.learn(study.W0, x, False)
    assert study.predict(w, x) < study.predict(study.W0, x)


# 3. One turn: predict first, then answer


def test_the_prediction_is_recorded_before_the_question_and_a_repeat_adds_none():
    q = study.next_item()
    assert q["item"] == "screen:screen-pitch-60s", "screen-first: the pitch comes first"
    assert q["question"] and q["explain"] and q["rubric"]
    asks = [r for r in study.log() if r["kind"] == "ask"]
    assert [a["id"] for a in asks] == [q["id"]] and asks[0]["p"] == q["p"]
    again = study.next_item()
    assert again["repeat"] and again["id"] == q["id"]
    assert len([r for r in study.log() if r["kind"] == "ask"]) == 1


def test_an_answer_schedules_updates_the_model_and_rewrites_the_plan():
    q = study.next_item()
    r = study.answer(q["id"], True, 3, 75)
    assert r["rating"] == "good" and r["due"] > AT.isoformat()
    assert study.model()["n"] == 1 and study.model()["w"] != study.W0
    from careerbrew import paths

    assert store.read_json(paths.sub("tutor", "study-plan.json"))["phase"] == "screen-first"
    assert study.next_item()["item"] != q["item"], "the answered item waits for its FSRS due date"


def test_bad_answers_are_refused_and_record_nothing():
    q = study.next_item()
    with pytest.raises(study.StudyError):
        study.answer("s99", True, 3)
    with pytest.raises(study.StudyError):
        study.answer(q["id"], True, 7)
    with pytest.raises(study.StudyError):
        study.answer(q["id"], True, 3, 0)
    study.answer(q["id"], False, 2)
    with pytest.raises(study.StudyError):
        study.answer(q["id"], True, 3)
    assert sum(r["kind"] == "answer" for r in study.log()) == 1


def test_a_card_answer_goes_through_the_card_scheduler():
    card = cards.add("What does a load balancer do?", "Spreads requests across servers", ["design"], deck="mine")
    # Only cards: no screen prompts.
    pool = {k: v for k, v in study.items().items() if v["source"] == "card"}
    assert list(pool) == [f"card:{card['id']}"] and pool[f"card:{card['id']}"]["group"] == "design"
    rows = [{"kind": "ask", "id": "s1", "item": f"card:{card['id']}", "source": "card", "group": "design", "topic": "design", "p": 0.5, "p_fsrs": 0.5, "x": [1, 0, 0, 0], "streak": 0, "answers_before": 0, "at": AT.isoformat()}]
    store.write_jsonl(store_path(), rows)
    study.answer("s1", True, 4, 30)
    assert [r["card"] for r in cards.reviews()] == [card["id"]]
    assert cards.reviews()[0]["rating"] == "easy" and cards.reviews()[0]["seconds"] == 30


# 4. The teaching plan


@pytest.mark.parametrize(("today", "phase"), [("2027-01-10", "screen-first"), ("2027-01-18", "applying"), ("2027-02-22", "loops")])
def test_the_phase_follows_the_search_start(monkeypatch, today, phase):
    assert cli.main(["jobs", "search-start", "--date", "2027-01-03"]) == 0
    monkeypatch.setenv("CAREERBREW_NOW", f"{today}T10:00+00:00")
    assert study.phase() == phase


def test_with_no_search_start_the_screen_comes_first():
    assert study.phase() == "screen-first"
    assert study.MIX["screen-first"]["screen"] == max(study.MIX["screen-first"].values())


def test_a_weak_group_gets_more_weight():
    cards.add("What is a quorum?", "A majority of replicas", ["design"], deck="mine")
    strong = study.plan(AT, [])["target"]["screen"]
    _ask_rows(*[(0.5, 0.5, False, 30, 0, AT.isoformat()) for _ in range(6)])
    assert study.plan(AT)["target"]["screen"] > strong


# 5. The numbers


def test_brier_log_loss_and_skill_against_fsrs_alone():
    at = AT.isoformat()
    _ask_rows((0.9, 0.5, True, 60, 0, at), (0.2, 0.5, False, 60, 0, at), (0.7, 0.5, True, 60, 1, at), (0.6, 0.5, False, 60, 1, at))
    s = study.stats()
    brier = ((0.1**2) + (0.2**2) + (0.3**2) + (0.6**2)) / 4
    assert s["brier"] == pytest.approx(brier, abs=1e-4)
    assert s["brier_fsrs"] == pytest.approx(0.25, abs=1e-4)
    assert s["skill"] == pytest.approx(1 - brier / 0.25, abs=1e-3)
    ll = -(math.log(0.9) + math.log(0.8) + math.log(0.7) + math.log(0.4)) / 4
    assert s["log_loss"] == pytest.approx(ll, abs=1e-4)
    assert s["retention_at_review"] == 0.5 and s["reviews"] == 2
    table = {c["bin"]: c for c in s["calibration"]}
    assert table["0.8-1.0"] == {"bin": "0.8-1.0", "n": 1, "predicted": 0.9, "observed": 1.0}
    assert table["0.6-0.8"]["n"] == 2 and table["0.6-0.8"]["observed"] == 0.5


def test_reviews_per_week_and_minutes_per_work_day():
    old = (AT - timedelta(days=10)).isoformat()
    _ask_rows((0.5, 0.5, True, 600, 0, AT.isoformat()), (0.5, 0.5, True, 600, 0, AT.isoformat()), (0.5, 0.5, True, 1200, 0, old))
    s = study.stats()
    assert s["reviews_week"] == 2 and s["weeks"][1]["answers"] == 1
    assert s["minutes_per_workday"] == pytest.approx(40 / 10, abs=0.05), "40 minutes over the last 10 work days"
    assert s["minutes_today"] == 20.0


def test_no_answers_give_no_numbers_not_zeros():
    s = study.stats()
    assert s["answered"] == 0 and s["brier"] is None and s["skill"] is None and s["retention_at_review"] is None


def test_the_streak_theory_is_tested_against_the_log():
    at = AT.isoformat()
    rows = []
    for i, (streak, p, ok) in enumerate([(3, 0.8, True), (3, 0.7, True), (3, 0.75, False), (0, 0.5, True)], 1):
        rows.append({"kind": "ask", "id": f"s{i}", "item": "screen:x", "source": "screen", "group": "screen", "topic": "pitch", "p": p, "p_fsrs": 0.5, "x": [1, 0, streak / 3, 0], "streak": streak, "answers_before": 3, "at": at})
        rows.append({"kind": "answer", "id": f"s{i}", "correct": ok, "confidence": 3, "seconds": 20, "rating": "good", "due": at, "at": at})
    store.write_jsonl(store_path(), rows)
    theory = next(t for t in study.stats()["theories"] if t["id"] == "streak")
    assert theory["claim"].startswith("after 3 right answers")
    assert theory == {**theory, "n": 3, "predicted": 0.75, "observed": 0.667}


# 6. /work and the CLI


def test_every_personal_work_run_keeps_one_study_session():
    for job_search in (False, True):
        got = mode.decide(role="personal", plugins=0, plugin_problem=False, job_search=job_search, argument="indie")
        assert got["study"]["runs"] and got["study"]["start"] == "careerbrew study next --json"
        assert got["study"]["skills"][0].endswith("careerbrew-study-coach/SKILL.md")
    corp = mode.decide(role="corporate", plugins=1, plugin_problem=False, job_search=False)
    assert not corp["study"]["runs"] and "employer hardware" in corp["study"]["why"]


def test_the_cli_prints_the_turn_and_the_numbers(capsys):
    assert cli.main(["study", "next", "--json"]) == 0
    q = json.loads(capsys.readouterr().out)
    assert cli.main(["study", "answer", q["id"], "--correct", "yes", "--confidence", "3", "--seconds", "45", "--json"]) == 0
    assert json.loads(capsys.readouterr().out)["correct"] is True
    assert cli.main(["study", "stats"]) == 0
    out = capsys.readouterr().out
    assert "Brier" in out and "retention at review" in out and "plan: phase screen-first" in out
    assert cli.main(["study", "answer", "s42", "--correct", "no", "--confidence", "1"]) == 2


def test_a_corporate_machine_refuses_study(capsys):
    assert cli.main(["machine", "set", "corporate", "--label", "synthetic"]) == 0
    assert machine.role() == "corporate"
    capsys.readouterr()
    assert cli.main(["study", "next"]) == 2
    assert "personal-only" in capsys.readouterr().out
    assert study.log() == []
