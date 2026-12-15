"""HTML and schedule checks for the job-switch strategy report writer."""

from collections.abc import Iterable, Mapping
from html import escape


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
