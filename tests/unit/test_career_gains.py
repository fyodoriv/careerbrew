"""US-118: the career gain ledger and its attribution judges (careerbrew.career_gains). Synthetic data only."""

import json

import pytest

from careerbrew import career_gains as cg
from careerbrew import events, store
from careerbrew.jobs import search
from careerbrew.work import priorities

PR = "https://github.com/example/agentbrew/pull/12"
HOW = "CANARY-HOW-117"


def _answers(*verdicts: tuple[str, str]):
    """A fake model: one answer per call, in order, and every prompt it saw."""
    seen: list[str] = []
    queue = list(verdicts)

    def transport(payload, _url):
        seen.append(payload["messages"][0]["content"])
        v, cite = queue.pop(0)
        return f"VERDICT: {v}\nCITE: {cite}\nREASON: synthetic."

    return transport, seen


@pytest.fixture(autouse=True)
def pinned(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-10T10:00+00:00")


@pytest.fixture
def llm(monkeypatch):
    monkeypatch.setenv("CAREERBREW_LLM", "on")


def _add(**kw):
    args = {"stage": "screen", "tool": "agentbrew", "how": HOW, "evidence": PR, "spend_usd": 80, "day": "2026-12-01"} | kw
    return cg.add(**args)


def test_a_gain_is_saved_encrypted_with_the_how_text_and_public_rows_leave_it_out():
    g = _add()
    assert g["id"] == "g001" and g["state"] == "pending" and g["evidence_kind"] == "url"
    assert cg.gains()[0]["how"] == HOW
    assert HOW not in cg._path().read_bytes().decode(errors="ignore"), "encrypted at rest"
    assert HOW not in json.dumps(cg.public(g))


def test_two_of_three_cited_caused_or_helped_confirm_and_the_measure_counts_it(llm):
    _add()
    t, seen = _answers(("caused", PR), ("helped", PR), ("no", "none"))
    r = cg.judge("g001", transport=t)
    assert r["result"] == "confirmed" and r["votes"] == {"caused": 1, "helped": 1, "no": 1} and r["cited"] == 2
    assert cg.count("agentbrew", confirmed=True, since="2026-12-01") == 1
    assert cg.count("agentbrew", confirmed=True, since="2026-12-02") == 0
    assert cg.count("dotfiles", confirmed=True) == 0
    assert len(seen) == 3


def test_judges_are_blind_they_never_see_the_how_text_the_spend_or_each_other(llm):
    _add(spend_usd=73.5)
    t, seen = _answers(("caused", PR), ("caused", PR), ("caused", PR))
    cg.judge("g001", transport=t)
    for i, p in enumerate(seen):
        assert HOW not in p and "73.5" not in p and "VERDICT: caused\nCITE" not in p.split("Reply with")[0]
        assert cg.LENSES[i][1] in p
    assert len(set(seen)) == 3, "each judge has its own lens"


def test_an_uncited_vote_does_not_count_and_two_rounds_leave_it_unconfirmed_with_a_task(llm):
    _add()
    t, _ = _answers(*[("caused", "none")] * 6)
    assert cg.judge("g001", transport=t)["result"] == "pending"
    r = cg.judge("g001", transport=t)
    assert r["result"] == "unconfirmed" and r["final"]
    g = cg.get("g001")
    task = next(x for x in priorities.load() if x["id"] == g["task"])
    assert task["status"] == "proposed" and HOW not in task["title"]
    assert cg.judge("g001", transport=t)["result"] == "unconfirmed", "a final gain is not judged again"


def test_no_model_answer_does_not_use_up_a_round():
    _add()
    r = cg.judge("g001")  # CAREERBREW_LLM=off: the fallback answers
    assert r["result"] == "no-model" and cg.get("g001")["rounds"] == []


@pytest.mark.parametrize(("hours", "spend", "why"), [(9, 80, "hours_ok"), (0, 150, "spend_ok")])
def test_a_gain_that_needed_more_hours_or_spend_is_rejected_before_any_call(llm, hours, spend, why):
    if hours:
        search.log_hours(hours, "apply", "2026-11-30")
    _add(spend_usd=spend)
    t, seen = _answers()
    r = cg.judge("g001", transport=t)
    assert r["result"] == "rejected" and r[why] is False and seen == []


@pytest.mark.parametrize(
    ("kw", "why"),
    [
        ({"stage": "hired"}, "stage"),
        ({"tool": "other"}, "tool"),
        ({"how": "  "}, "--how"),
        ({"evidence": "https://example.com/page"}, "evidence"),
        ({"evidence": "event:cli.run@2020-01-01T00:00:00Z"}, "no such event"),
        ({"evidence": "drill:x@2026-12-01T10:00:00+00:00"}, "no such drill"),
        ({"spend_usd": -1}, "spend"),
        ({"day": "2099-01-01"}, "future"),
    ],
)
def test_bad_input_is_refused_and_records_nothing(kw, why):
    with pytest.raises(cg.GainError, match=why):
        _add(**kw)
    assert cg.gains() == []


def test_an_event_and_a_drill_pointer_give_judges_content_free_facts(monkeypatch):
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    events.emit("cli.run", command="jobs", status="ok")
    row = json.loads(events.log_path().read_text().splitlines()[-1])
    ev = f"event:cli.run@{row['ts']}"
    assert cg.facts(ev) | {"found": True} == cg.facts(ev) and cg.facts(ev)["command"] == "jobs"
    from careerbrew.tutor import engine

    store.append_jsonl(engine._attempts_path(), [{"item": "staff-design-1", "round": "onsite", "score": 0.8, "at": "2026-12-01T10:00:00+00:00", "met": ["secret"]}])
    f = cg.facts("drill:staff-design-1@2026-12-01T10:00:00+00:00")
    assert f == {"kind": "drill", "found": True, "item": "staff-design-1", "round": "onsite", "score": 0.8, "at": "2026-12-01T10:00:00+00:00"}


def test_a_url_that_names_a_private_term_is_refused(monkeypatch):
    from careerbrew import privacy

    monkeypatch.setattr(privacy, "find_leaks", lambda text, terms=None: ["t1"] if "secretco" in text else [])
    with pytest.raises(cg.GainError, match="private term"):
        _add(evidence="https://github.com/secretco/app/pull/3")


def test_a_messy_answer_parses_or_counts_as_no():
    assert cg.parse("<think>hm</think>\nverdict: **Caused**\ncite: `x`\nreason: r") == {"verdict": "caused", "cite": "x", "reason": "r"}
    assert cg.parse("I think it helped")["verdict"] == "no"


def test_events_hold_numbers_only(llm, monkeypatch):
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    _add()
    t, _ = _answers(*[("caused", PR)] * 3)
    cg.judge("g001", transport=t)
    log = events.log_path().read_text()
    assert HOW not in log and PR not in log and "synthetic" not in log
    rows = [json.loads(x) for x in log.splitlines() if "career." in x]
    assert {r["event"] for r in rows} == {"career.gain", "career.judge"}
    assert all(isinstance(v, int | float) for r in rows for k, v in r.items() if k not in ("event", "ts", "v"))
