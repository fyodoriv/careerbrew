"""HTML and schedule checks for the job-switch strategy report writer."""

import functools
import re
import unicodedata
from collections.abc import Iterable, Mapping, Sequence
from datetime import date, timedelta
from html import escape
from typing import Any

import yaml

from .. import paths

MAX_QUIET_WEEKS = 4  # plan weeks in a row with no behavioral drill before it is a problem (issue 1331)
MONTHS = ("jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec")


@functools.lru_cache(maxsize=1)
def _patterns() -> dict[str, re.Pattern[str]]:
    raw = yaml.safe_load((paths.config_dir() / "plan-checks.yaml").read_text(encoding="utf-8"))
    return {name: re.compile(text.replace("DATE", raw["date"]), re.IGNORECASE) for name, text in raw.items()}


def _word(phrase: str) -> re.Pattern[str]:
    words = r"[\s_-]+".join(re.escape(w) for w in re.split(r"[\s_-]+", unicodedata.normalize("NFC", phrase)))
    return re.compile(rf"(?<![^\W_]){words}(?:s|es)?(?![^\W_])", re.IGNORECASE)


@functools.lru_cache(maxsize=1)
def _work_words() -> tuple[list[tuple[str, re.Pattern[str]]], list[re.Pattern[str]]]:
    data = yaml.safe_load((paths.config_dir() / "work-safe-words.yaml").read_text(encoding="utf-8"))
    allowed = [_word(w) for w in data["allowed"]] + [re.compile(p, re.IGNORECASE | re.MULTILINE) for p in data["allowed_patterns"]]
    return [(w, _word(w)) for w in data["blocked"]], allowed


def find_job_words(text: str) -> list[str]:
    """The words in a text meant for use at work that give away a job search (issue 1331), from
    `config/work-safe-words.yaml`, in list order; an empty list means the text is safe there."""
    blocked, allowed = _work_words()
    left = unicodedata.normalize("NFC", text)
    for pattern in allowed:
        left = pattern.sub(" | ", left)  # a mark, so the words around it never join into a phrase
    return [word for word, pattern in blocked if pattern.search(left)]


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


def validate_no_employer_asks(part: object, where: str = "plan") -> None:
    """A safety net, not the judge (issue 1331): refuse the clearest lines that send the person to their employer
    about a résumé, CV, job search or interview. "Do not ask ..." passes."""
    if isinstance(part, str):
        rules = _patterns()
        for sentence in re.split(r"(?<=[.!?;])\s+|\n", part):
            if rules["employer_topic"].search(sentence) and any(not rules["negation"].search(sentence[: ask.start()]) for ask in rules["employer_ask"].finditer(sentence)):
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
    """The first real day written in the text. A day with no year is the first one on or after two months before `start`."""
    for found in _patterns()["date"].finditer(text):
        try:
            if found["iso"]:
                return date.fromisoformat(found["iso"])
            number = MONTHS.index((found["month"] or found["month2"])[:3].lower()) + 1
            written = found["year"] or found["year2"]
            for year in [int(written)] if written else [start.year - 1, start.year, start.year + 1]:
                when = date(year, number, int(found["day"] or found["day2"]))
                if written or when >= start - timedelta(days=60):
                    return when
        except ValueError:
            continue
    return None


def _last_top_pick(weeks: Sequence[Mapping[str, Any]], ranked: Sequence[Mapping[str, Any]], phases: Sequence[Mapping[str, Any]]) -> date | None:
    """The day the last top-pick application goes out: from the top-pick companies' `when`, else the last week of the
    Top pick phase. None when the file says only when it starts."""
    start, top = date.fromisoformat(weeks[0]["date"]), _patterns()["top_pick"]
    dates = [d for c in ranked if (top.match(c["stage"]) or top.match(c["when"])) and (d := _written_day(c["when"], start))]
    if dates:
        return max(dates)
    by_number = {w["week"]: date.fromisoformat(w["date"]) for w in weeks}
    for phase in phases:
        numbers = [int(n) for n in re.findall(r"\d+", phase["weeks"])]
        if top.match(phase["stage"]) and len(numbers) > 1 and numbers[-1] in by_number:
            return by_number[numbers[-1]]
    return None


def _late_practice(weeks: Sequence[Mapping[str, Any]], ranked: Sequence[Mapping[str, Any]], phases: Sequence[Mapping[str, Any]]) -> list[str]:
    last, rules = _last_top_pick(weeks, ranked, phases), _patterns()
    if last is None:
        return []
    for week in weeks:
        if date.fromisoformat(week["date"]) + timedelta(days=7) <= last and rules["practice"].search(rules["booking"].sub("", f"{week['main']}\n{week['side']}")):
            return []
    return [f"no study week has a mock or practice interview before the last top-pick application goes out ({last.isoformat()}); add one in an earlier week"]


def _undated_drill_score(measures: Iterable[Mapping[str, str]]) -> list[str]:
    for measure in measures:
        baseline = measure["baseline"]
        if "drill-score" not in measure["command"] or not baseline:
            continue
        found = _patterns()["drill_start"].search(baseline)
        if not (found and _written_day(baseline[found.start("from") :], date(2024, 1, 1))):  # a leap year: Feb 29 is real
            return ["the drill score has no starting value with a date; run `careerbrew jobs metric drill-score` and write the number and today's date as its baseline"]
    return []


def plan_gaps(plan: Mapping[str, Any]) -> list[str]:
    """Practice gaps in a saved job-switch plan (issue 1331), as `center.switch` read it. Each says what is wrong and
    the next step. A part the file does not have is never required here."""
    weeks, problems = plan["weeks"], []
    if weeks:
        problems += _quiet_behavioral(weeks, plan["loop_coverage"])
        problems += _late_practice(weeks, plan["ranked"], plan["phases"])
        if plan["before_start"] and not _patterns()["lesson_command"].search(plan["before_start"]):
            problems.append("the Day 1 line (`before_start`) names no command that starts the lessons; add `careerbrew teach next` to it")
    return problems + _undated_drill_score(plan["measures"])
