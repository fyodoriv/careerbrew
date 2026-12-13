"""Issue #780: a partly sourced company loop keeps the default loop's study rounds and says it is partial."""

from __future__ import annotations

import pytest

from careerbrew import goals, interview

PARTIAL = {"id": "examplecorp", "name": "Examplecorp", "loop": [{"step": "recruiter-screen"}, {"step": "system-design"}]}


@pytest.fixture
def examplecorp(monkeypatch):
    real = interview.companies()

    def with_examplecorp(extra=None):
        monkeypatch.setattr(interview, "companies", lambda: {**real, "examplecorp": {**PARTIAL, **(extra or {})}})

    with_examplecorp()
    return with_examplecorp


def _focus(company: str) -> dict:
    return goals.focus({"kind": "interview", "title": "Onsite", "company": company})


def test_a_partly_sourced_loop_keeps_coding_and_behavioral_study(home, examplecorp):
    f = _focus("Examplecorp")
    assert {"exercise", "system-design", "behavioural"} <= set(f["activities"])
    assert f["loop"] == ["recruiter-screen", "system-design"], "the loop itself stays what the research sourced"


def test_the_guide_labels_a_partly_sourced_loop_partial(home, examplecorp):
    info = interview.loop_for("Examplecorp")
    assert info["known"] and info["uncovered"], "the default loop's coding and behavioral steps are not covered"
    assert [s["id"] for s in info["loop"]] == ["recruiter-screen", "system-design"], "no invented step joins the loop"
    text = interview.render(info)
    assert "Partial loop: the sources name no coding or behavioral round." in text


def test_a_loop_marked_complete_is_trusted(home, examplecorp):
    examplecorp({"complete": True})
    assert interview.loop_for("Examplecorp")["uncovered"] == []
    assert "Partial loop" not in interview.render(interview.loop_for("Examplecorp"))
    assert _focus("Examplecorp")["activities"] == ["system-design", "cards", "mistakes"]


def test_a_full_sourced_loop_is_not_partial(home):
    info = interview.loop_for("Stripe")
    assert info["uncovered"] == []
    assert "Partial loop" not in interview.render(info)
    assert _focus("Stripe")["activities"] == ["exercise", "system-design", "behavioural", "cards", "mistakes"]


def test_a_junior_level_does_not_ask_for_system_design(home):
    assert interview.uncovered(["recruiter-screen", "coding-onsite", "behavioral"], seniority=2) == []
    assert interview.uncovered(["recruiter-screen", "coding-onsite", "behavioral"]) == ["system-design"]
