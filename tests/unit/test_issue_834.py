"""Issue 834: a career-ops score out of range or inside other text was ranked as a real score.
Only a score career-ops itself would accept counts: it starts the value and lies from 0 to 5. Synthetic data only."""

import pytest

from careerbrew.jobs import career_ops as cops


def _report_score(value: str) -> float | None:
    row = cops.parse_report("004-x.md", f"# Evaluation: Synthetic Co — Staff Engineer\n\n**Score:** {value}\n")
    assert row is not None
    return row["score"]


def _tracker_score(value: str) -> float | None:
    return cops.parse_tracker(f"| # | Company | Score |\n|---|---|---|\n| 4 | Synthetic Co | {value} |\n")[0]["score"]


@pytest.mark.parametrize("value", ["6/5", "4.2/50", "-1/5", "pending — compare with 3/5 baseline", "5.5/5", "about 4/5"])
def test_a_score_out_of_range_or_inside_other_text_is_no_score(value):
    assert _report_score(value) is None
    assert _tracker_score(value) is None


@pytest.mark.parametrize(
    ("value", "want"),
    [("4.2/5", 4.2), ("4,2/5", 4.2), ("**4.6/5**", 4.6), ("0/5", 0.0), ("5/5", 5.0), ("4.2/5 (strong fit)", 4.2), ("4.2/5.", 4.2), ("４．２/5", 4.2)],
)
def test_a_score_career_ops_writes_still_reads(value, want):
    assert _report_score(value) == want
    assert _tracker_score(value) == want
