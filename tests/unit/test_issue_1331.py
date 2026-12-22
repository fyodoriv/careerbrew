"""Issue 1331: six gaps a job-switch plan can have. Synthetic data only."""

import copy
import json
from datetime import date, timedelta
from pathlib import Path
from typing import Any

import pytest

from careerbrew import paths
from careerbrew.jobs import center, switch_report, work_words

TODAY = date(2026, 12, 21)
SAMPLE: dict[str, Any] = json.loads((Path(__file__).parents[1] / "fixtures" / "job-switch" / "sample-plan.json").read_text(encoding="utf-8"))


def _problems(body: dict[str, Any]) -> list[str]:
    folder = paths.data_root() / "out" / "reports"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "job-switch-2026-12-21.json").write_text(json.dumps(body), encoding="utf-8")
    got = center.switch(TODAY, weekly_hours=5)
    assert got is not None and got["problems"] == []
    return got["plan_problems"]


def _plan(**changes: Any) -> dict[str, Any]:
    return {**copy.deepcopy(SAMPLE), **changes}


def _long(n: int = 24) -> dict[str, Any]:
    """A longer plan: behavioral every fifth week (four quiet weeks between), one mock in week 3."""
    start = date(2027, 1, 4)
    weeks = [{"week": i, "date": (start + timedelta(weeks=i - 1)).isoformat(), "stage": "Study", "main": "Coding: timed set", "side": "System design: one design", "hours": 4} for i in range(1, n + 1)]
    weeks[2]["side"] = "System design: a practice interview"
    return _plan(weeks=weeks, loop_coverage={"system_design": [1], "behavioral": list(range(5, n + 1, 5)), "deep_dive": [2]})


def _no_dates_in_when() -> dict[str, Any]:
    body = _long()
    for company in body["companies"]:
        company["when"] = company["stage"]
    body["phases"] = [{"weeks": "3-9", "dates": "nine weeks", "stage": "Top pick", "do": "Apply", "check": "1 reply"}]
    return body


def _drill_baseline(text: str) -> list[dict[str, str]]:
    measures = copy.deepcopy(SAMPLE["measures"])
    measures[1]["baseline"] = text
    return measures


GOOD = {
    "sample": _plan(),
    "long": _long(),
    "top pick from the phases": _no_dates_in_when(),
    "work command and a written date": _plan(before_start="Day 1: run /work (30 min)", measures=_drill_baseline("0 drills passed, Dec 21")),
    "drill session and no drill measure": _plan(before_start="Start with `careerbrew drill session`", measures=SAMPLE["measures"][:1]),
    "older file with no day 1 line or measures": _plan(before_start="", measures=[]),
    "no top pick at all": _plan(companies=[], phases=[], weeks=[{**w, "stage": "Study"} for w in SAMPLE["weeks"]]),
}


@pytest.mark.parametrize("name", GOOD)
def test_a_good_plan_has_no_problem(name):
    assert _problems(GOOD[name]) == []
    switch_report.validate_no_employer_asks(GOOD[name])


def test_the_sample_plan_passes_the_skill_checks():
    switch_report.validate_study_weeks(SAMPLE["weeks"])
    switch_report.validate_no_employer_asks(SAMPLE)


def _late_mock() -> dict[str, Any]:
    body = _plan()
    for week in body["weeks"][:9]:  # weeks 1 to 9 start on or before Mar 1, the last top-pick day
        for part in ("main", "side", "check"):
            week[part] = week[part].replace("mock interview", "design").replace("Mock", "Design")
    return body


BROKEN = {
    "behavioral": (
        _plan(loop_coverage={**SAMPLE["loop_coverage"], "behavioral": [1, 12]}),
        ["weeks 2 to 11 have no behavioral drill; add one so that no more than 4 weeks in a row go without it"],
    ),
    "practice interview": (
        _late_mock(),
        ["no study week has a mock or practice interview before the last top-pick application goes out (2027-03-01); add one in an earlier week"],
    ),
    "day 1 line": (
        _plan(before_start="Day 1: block 5 hours a week in your calendar."),
        ["the Day 1 line (`before_start`) names no command that starts the lessons; add `careerbrew teach next` to it"],
    ),
    "drill score": (
        _plan(measures=_drill_baseline("not measured yet")),
        ["the drill score has no starting value with a date; run `careerbrew jobs metric drill-score` and write the number and today's date as its baseline"],
    ),
}


@pytest.mark.parametrize("name", BROKEN)
def test_each_gap_is_flagged_by_its_own_check_alone(name):
    body, problems = BROKEN[name]
    assert _problems(body) == problems


@pytest.mark.parametrize("baseline", ["0.4", "2026-12-21", "none as of Dec 21"])
def test_a_drill_score_start_needs_both_a_number_and_a_date(baseline):
    assert len(_problems(_plan(measures=_drill_baseline(baseline)))) == 1


def test_a_week_that_sends_the_person_to_their_employer_is_refused_by_place():
    """Gap 5."""
    body = _plan()
    body["weeks"][1]["check"] = "Ask your employer to confirm the résumé line about the migration"
    with pytest.raises(ValueError, match=r"^plan\.weeks\.1\.check: asks the person to go to their employer"):
        switch_report.validate_no_employer_asks(body)
    assert _problems(body) == [], "it is the skill's check, not a Command center problem"


def test_work_text_with_job_search_words_is_named():
    """Gap 6."""
    assert work_words.find("Lesson: rehearse for Friday's Mock-Interview, then update your résumé and CVs.") == ["interview", "résumé", "CV"]
    assert work_words.find("Job_search block, then the hiring managers") == ["job search", "hiring manager"]


@pytest.mark.parametrize(
    "text",
    [
        "Resume the queue from the last offset and rank the candidate results.",
        "Design a rate limiter; the worker will resume after a crash. Notes from a user interview.",
        "Cut a release candidate, then review the CVE list and the resumption plan.",
        "",
    ],
)
def test_work_talk_is_left_alone(text):
    assert work_words.find(text) == []
