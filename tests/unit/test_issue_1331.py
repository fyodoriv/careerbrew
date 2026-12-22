"""Issue 1331: six gaps a job-switch plan can have. Synthetic data only."""

import copy
import json
from datetime import date, timedelta
from pathlib import Path
from typing import Any

import pytest

from careerbrew import paths
from careerbrew.jobs import center, switch_report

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


@pytest.mark.parametrize("baseline", ["0.4", "2026-12-21", "none as of Dec 21", "0.4 on 2027-02-30", "2nd attempt on 2027-02-01; score not measured"])
def test_a_drill_score_start_needs_both_a_number_and_a_date(baseline):
    assert len(_problems(_plan(measures=_drill_baseline(baseline)))) == 1


def test_a_week_that_sends_the_person_to_their_employer_is_refused_by_place():
    """Gap 5."""
    body = _plan()
    body["weeks"][1]["check"] = "Ask your employer to confirm the résumé line about the migration"
    with pytest.raises(ValueError, match=r"^plan\.weeks\.1\.check: asks the person to go to their employer"):
        switch_report.validate_no_employer_asks(body)
    assert _problems(body) == [], "it is the skill's check, not a Command center problem"


@pytest.mark.parametrize("baseline", ["0.4 on 2027-02-01", "0 on 2027-02-01", "40% on Feb 1", "0.6 (Dec 21, 2026)"])
def test_a_scored_and_dated_drill_start_passes(baseline):
    assert _problems(_plan(measures=_drill_baseline(baseline))) == []


@pytest.mark.parametrize("line", ["Speak to your current supervisor about whether your résumé claim is accurate.", "Check with HR before the interview."])
def test_each_clear_employer_pair_is_refused(line):
    with pytest.raises(ValueError, match="their employer"):
        switch_report.validate_no_employer_asks([line])


@pytest.mark.parametrize("line", ["Do not ask your manager about your résumé.", "Never tell your boss about the job search.", "Ask the hiring manager about the interview.", "Ask your manager for feedback on the design."])
def test_a_negated_or_unrelated_line_passes_the_safety_net(line):
    switch_report.validate_no_employer_asks([line])


def _last_day_on(monday: str, *mains: tuple[int, str]) -> dict[str, Any]:
    """The long plan with one top-pick company applying on `monday` and only the named practice lines."""
    body = _long()
    body["weeks"][2]["side"] = "System design: one design"
    for number, text in mains:
        body["weeks"][number - 1]["main"] = text
    body["companies"] = [{**SAMPLE["companies"][1], "when": f"Top pick · {monday}"}]
    return body


@pytest.mark.parametrize(
    "mains",
    [
        ((7, "System design: mock interview"),),  # the week of the last application, not an earlier one
        ((3, "Admin: Book a practice interview for week 8"), (9, "System design: mock interview")),
        ((3, "Coding: Mock the cache dependency"), (9, "System design: mock interview")),
    ],
    ids=["same week", "only a booking", "a test double"],
)
def test_practice_needs_a_real_interview_drill_in_an_earlier_week(mains):
    got = _problems(_last_day_on("Mon Feb 15", *mains))
    assert [p for p in got if "mock or practice interview" in p] == got and len(got) == 1


@pytest.mark.parametrize(("weeks", "start_only"), [("4–7", False), ("4", True)])
def test_the_phase_fallback_counts_to_its_last_week_and_never_from_its_start(weeks, start_only):
    body = _last_day_on("Mon Feb 15", (7 if start_only else 5, "System design: mock interview"))
    body["companies"], body["phases"] = [], [{"weeks": weeks, "dates": "", "stage": "Top pick", "do": "Apply each Monday", "check": ""}]
    assert _problems(body) == []


@pytest.mark.parametrize("line", ["Run `careerbrew day run --help`", "Run careerbrew teach next -h today"])
def test_a_help_flag_does_not_start_a_lesson(line):
    assert len(_problems(_plan(before_start=line))) == 1


@pytest.mark.parametrize("text", ["Update your resume from home.", "I am applying for jobs.", "Send the resume the recruiter asked for."])
def test_a_resume_the_document_is_never_read_as_the_verb(text):
    assert switch_report.find_job_words(text) != []


@pytest.mark.parametrize("text", ["Resume the run.", "Resume from the saved state.", "Save a checkpoint to resume later."])
def test_resume_the_verb_is_work_talk(text):
    assert switch_report.find_job_words(text) == []


def test_work_text_with_job_search_words_is_named():
    """Gap 6."""
    assert switch_report.find_job_words("Lesson: rehearse for Friday's Mock-Interview, then update your résumé and CVs.") == ["interview", "résumé", "CV"]
    assert switch_report.find_job_words("Job_search block, then the hiring managers") == ["job search", "hiring manager"]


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
    assert switch_report.find_job_words(text) == []
