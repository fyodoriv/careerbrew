"""HTML and schedule checks for the job-switch strategy report writer."""

import re
from collections.abc import Iterable, Mapping, Sequence
from datetime import date, timedelta
from html import escape
from typing import Any

MAX_QUIET_WEEKS = 4  # plan weeks in a row with no behavioral drill before it is a problem (issue 1331)
# What starts a lesson: one of careerbrew's teaching commands, or the `/work` job-switch track.
LESSON_COMMAND = re.compile(r"\bcareerbrew (?:teach next|drill (?:next|session|speak)|cards (?:next|review)|day run)\b|(?<![\w/.])/work(?![\w/-])", re.IGNORECASE)
PRACTICE = re.compile(r"\bmocks?\b|\bpractice interviews?\b", re.IGNORECASE)
TOP_PICK = re.compile(r"\s*top[\s-]*pick", re.IGNORECASE)
MONTHS = ("jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec")
_MONTH = r"(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)"
DATE = re.compile(rf"\b(\d{{4}}-\d{{2}}-\d{{2}})\b|\b({_MONTH})\.? (\d{{1,2}})(?:, (\d{{4}}))?\b|\b(\d{{1,2}}) ({_MONTH})\b(?: (\d{{4}}))?", re.IGNORECASE)


def stage_board(ranked: Iterable[Mapping[str, str]]) -> str:
    """Build the static board from the ranked shortlist, preserving rank within each stage."""
    stages: dict[str, list[str]] = {}
    for row in ranked:
        stage = row.get("stage", "").strip() or "Stage to confirm"
        stages.setdefault(stage, []).append(row["company"])
    columns = []
    for stage, companies in stages.items():
        items = "".join(f"<li>{escape(company)}</li>" for company in companies)
        columns.append(f"<section><h3>{escape(stage)}</h3><ol>{items}</ol></section>")
    return '<div class="stage-board">' + "".join(columns) + "</div>"


def validate_study_weeks(weeks: Iterable[Mapping[str, object]]) -> None:
    """Check the labeled blocks before saving a new study plan."""
    for position, week in enumerate(weeks, start=1):
        rounds = []
        for block in ("main", "side"):
            value = week.get(block)
            label, _, task = value.partition(":") if isinstance(value, str) else ("", "", "")
            if not label.strip() or not task.strip():
                raise ValueError(f"study row {position}: {block} needs a round type and a task")
            rounds.append(" ".join(label.casefold().split()))
        if rounds[0] == rounds[1]:
            raise ValueError(f"study row {position}: main and side need different interview round types")


EMPLOYER_ASK = re.compile(
    r"\b(?:ask|tell|email|message|check with|confirm with|verify with)\b[^.;\n]{0,40}?\b(?:(?:your|the|my) (?:current )?(?:employer|manager|boss|company)|HR)\b", re.IGNORECASE
)


def validate_no_employer_asks(part: object, where: str = "plan") -> None:
    """Check that no text of a plan sends the person to their employer (issue 1331): asking there about a résumé line,
    dates or a title shows the job search."""
    if isinstance(part, str) and EMPLOYER_ASK.search(part):
        raise ValueError(f"{where}: asks the person to go to their employer; use their own records, or leave the claim out")
    items = part.items() if isinstance(part, Mapping) else enumerate(part) if isinstance(part, list) else ()
    for key, value in items:
        validate_no_employer_asks(value, f"{where}.{key}")


def _spans(numbers: Sequence[int]) -> str:
    return str(numbers[0]) if len(numbers) == 1 else f"{numbers[0]} to {numbers[-1]}"


def _quiet_behavioral(weeks: Sequence[Mapping[str, Any]], coverage: Sequence[Mapping[str, Any]]) -> list[str]:
    drilled = {n for part in coverage if part["part"] == "behavioral" for n in part["weeks"]}
    if not drilled:  # no behavioral week at all is already its own problem
        return []
    runs: list[list[int]] = [[]]
    for week in weeks:
        if week["week"] in drilled:
            runs.append([])
        else:
            runs[-1].append(week["week"])
    return [f"weeks {_spans(run)} have no behavioral drill; add one so that no more than {MAX_QUIET_WEEKS} weeks in a row go without it" for run in runs if len(run) > MAX_QUIET_WEEKS]


def _written_day(text: str, start: date) -> date | None:
    """The first day written in the text. A day with no year is the first one on or after two months before the plan."""
    for found in DATE.finditer(text):
        iso, month, day, year, day_first, month_after, year_after = found.groups()
        try:
            if iso:
                return date.fromisoformat(iso)
            number = MONTHS.index((month or month_after)[:3].lower()) + 1
            written = year or year_after
            years = [int(written)] if written else [start.year - 1, start.year, start.year + 1]
            for y in years:
                when = date(y, number, int(day or day_first))
                if written or when >= start - timedelta(days=60):
                    return when
        except ValueError:
            continue
    return None


def _last_top_pick(weeks: Sequence[Mapping[str, Any]], ranked: Sequence[Mapping[str, Any]], phases: Sequence[Mapping[str, Any]]) -> date | None:
    """The day the last top-pick application goes out: from the top-pick companies' `when`, else from the day the
    Top pick phase or stage starts. None when the file does not say."""
    start = date.fromisoformat(weeks[0]["date"])
    dates = [d for c in ranked if (TOP_PICK.match(c["stage"]) or TOP_PICK.match(c["when"])) and (d := _written_day(c["when"], start))]
    if dates:
        return max(dates)
    by_number = {w["week"]: date.fromisoformat(w["date"]) for w in weeks}
    for phase in phases:
        first = re.search(r"\d+", phase["weeks"])
        if TOP_PICK.match(phase["stage"]) and first and int(first.group()) in by_number:
            return by_number[int(first.group())]
    return next((date.fromisoformat(w["date"]) for w in weeks if TOP_PICK.match(w["stage"])), None)


def _late_practice(weeks: Sequence[Mapping[str, Any]], ranked: Sequence[Mapping[str, Any]], phases: Sequence[Mapping[str, Any]]) -> list[str]:
    last = _last_top_pick(weeks, ranked, phases)
    if last is None:
        return []
    if any(date.fromisoformat(w["date"]) <= last and PRACTICE.search(f"{w['main']}\n{w['side']}\n{w['check']}") for w in weeks):
        return []
    return [f"no study week has a mock or practice interview before the last top-pick application goes out ({last.isoformat()}); add one in an earlier week"]


def _undated_drill_score(measures: Iterable[Mapping[str, str]]) -> list[str]:
    for measure in measures:
        baseline = measure["baseline"]
        if "drill-score" in measure["command"] and baseline and not (DATE.search(baseline) and re.search(r"\d", DATE.sub("", baseline))):
            return ["the drill score has no starting value with a date; run `careerbrew jobs metric drill-score` and write the number and today's date as its baseline"]
    return []


def plan_gaps(plan: Mapping[str, Any]) -> list[str]:
    """Practice gaps in a saved job-switch plan (issue 1331), as `center.switch` read it. Each says what is wrong and
    the next step. A part the file does not have is never required here."""
    weeks, problems = plan["weeks"], []
    if weeks:
        problems += _quiet_behavioral(weeks, plan["loop_coverage"])
        problems += _late_practice(weeks, plan["ranked"], plan["phases"])
        if plan["before_start"] and not LESSON_COMMAND.search(plan["before_start"]):
            problems.append("the Day 1 line (`before_start`) names no command that starts the lessons; add `careerbrew teach next` to it")
    return problems + _undated_drill_score(plan["measures"])
