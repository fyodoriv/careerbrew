"""Issue 835: a rejection or a withdrawal before any interview closes an application. It spends no company
for the season and counts as no interview loop. Synthetic data only."""

from datetime import UTC, date, datetime

import pytest

from careerbrew import paths
from careerbrew.jobs import center, search, strategy

AT = datetime(2026, 12, 7, 10, tzinfo=UTC)
TODAY = date(2026, 12, 7)
HEAD = "| # | Date | Company | Role | Score | Status | PDF | Report | Notes |\n|---|------|---------|------|-------|--------|-----|--------|-------|\n"


@pytest.fixture(autouse=True)
def _clock(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T10:00:00")


def _row(company: str, stage: str, at: str, tier: str = "practice", origin: str = "user") -> dict[str, str]:
    return {"company": company, "tier": tier, "stage": stage, "at": at, "origin": origin}


def _history(company: str, *stages: str, tier: str = "practice", day: int = 1) -> list[dict[str, str]]:
    """One row per stage, a day apart, from 2026-12-`day`."""
    return [_row(company, s, f"2026-12-{day + i:02d}T10:00:00+00:00", tier) for i, s in enumerate(stages)]


def test_a_rejection_or_a_withdrawal_before_any_interview_spends_no_company_and_is_no_loop():
    """The issue's evidence: `applied` then `rejected`, and `applied` then `withdrawn`."""
    rows = _history("Northwind", "applied", "rejected") + _history("Contoso", "applied", "withdrawn", tier="dream")
    assert strategy.used_companies(AT, rows) == set()
    rates = strategy.pass_rates(rows)
    assert rates["practice"] == {"loops": 0, "pass_rate": 0.0} and rates["dream"] == {"loops": 0, "pass_rate": 0.0}


def test_a_rejection_after_a_screen_spends_the_company_and_is_a_failed_loop():
    rows = _history("Northwind", "applied", "screen", "rejected") + _history("Contoso", "applied", "screen", "withdrawn", tier="dream")
    assert strategy.used_companies(AT, rows) == {"northwind", "contoso"}
    rates = strategy.pass_rates(rows)
    assert rates["practice"] == {"loops": 1, "pass_rate": 0.0} and rates["dream"] == {"loops": 1, "pass_rate": 0.0}


def test_three_resume_rejections_do_not_lower_the_practice_pass_rate():
    """The issue's failure scenario: before the fix the 3 rejections made 6 loops at 0.333, under the target gate."""
    rows = [r for name in ("A", "B", "C") for r in _history(name, "applied", "rejected")]
    rows += _history("D", "applied", "screen", "onsite") + _history("E", "applied", "screen", "onsite", "offer") + _history("F", "applied", "screen", "rejected")
    practice = strategy.pass_rates(rows)["practice"]
    assert practice == {"loops": 3, "pass_rate": 0.667}
    assert practice["loops"] >= strategy.GATES["min_practice_loops"] and practice["pass_rate"] >= strategy.GATES["pass_rate"]


def test_the_loop_count_matches_the_funnel_screen_count():
    """`search.funnel` never counted a bare rejection as reaching a screen; the loop count agrees with it now."""
    rows = _history("Northwind", "applied", "rejected") + _history("Contoso", "applied", "screen", "rejected") + _history("Fabrikam", "applied", "onsite")
    loops = sum(int(r["loops"]) for r in strategy.pass_rates(rows).values())
    assert loops == search.funnel(rows=rows)["screen"] == 2


def test_a_chosen_dream_company_stays_in_the_plan_after_a_resume_rejection(job_home):
    strategy.choose("1", "dream")
    strategy.log_application("Example Shop", "dream", "applied")
    strategy.log_application("Example Shop", "dream", "rejected")
    plan = strategy.build()
    assert [r["company"] for r in plan["tiers"]["dream"]] == ["Example Shop"], "an automatic rejection keeps the owner's choice"
    assert plan["used_this_season"] == [] and plan["pass_rates"]["dream"]["loops"] == 0
    assert {r["company"]: r["spent"] for r in center.build(TODAY)["openings"]["rows"]}["Example Shop"] is False
    strategy.log_application("Example Shop", "dream", "applied")
    strategy.log_application("Example Shop", "dream", "screen")
    strategy.log_application("Example Shop", "dream", "rejected")
    plan = strategy.build()
    assert plan["tiers"]["dream"] == [] and plan["used_this_season"] == ["Example Shop"], "a rejection after a screen spends the loop"
    assert {r["company"]: r["spent"] for r in center.build(TODAY)["openings"]["rows"]}["Example Shop"] is True


def test_the_cooldown_runs_from_the_rejection_that_ends_a_loop():
    """The screen is 13 months old; the rejection that ended that loop is 11 months old."""
    rows = [_row("Northwind", "applied", "2025-10-20T10:00:00+00:00"), _row("Northwind", "screen", "2025-11-01T10:00:00+00:00"), _row("Northwind", "rejected", "2026-01-10T10:00:00+00:00")]
    assert strategy.used_companies(AT, rows) == {"northwind"}
    assert strategy.used_companies(datetime(2027, 1, 11, 10, tzinfo=UTC), rows) == set(), "free again a year after the rejection"


def test_a_resume_rejection_after_an_old_loop_does_not_spend_the_company_again():
    """A loop in 2024 is past its cooldown. A new application rejected before any interview does not bring it back."""
    old = [_row("Northwind", "applied", "2024-02-01T10:00:00+00:00"), _row("Northwind", "onsite", "2024-03-01T10:00:00+00:00"), _row("Northwind", "rejected", "2024-03-10T10:00:00+00:00")]
    new = [_row("Northwind", "applied", "2026-11-20T10:00:00+00:00"), _row("Northwind", "rejected", "2026-12-01T10:00:00+00:00")]
    assert strategy.used_companies(AT, old + new) == set()
    assert strategy.used_companies(AT, new + old) == set(), "the rows are read in date order, not file order"
    assert strategy.used_companies(AT, [*old, new[1]]) == set(), "a second rejection with no new interview is no loop either"
    assert strategy.used_companies(AT, [*old, new[0], _row("Northwind", "screen", "2026-11-25T10:00:00+00:00"), new[1]]) == {"northwind"}


def test_a_rejection_alone_is_a_loop_only_from_the_notion_import():
    """The Notion import sends a resume rejection to `applied`, so its `rejected` always follows an interview."""
    notion = [{"company": "Zzalpha", "tier": "history", "stage": "rejected", "at": "2026-06-01T00:00:00+00:00", "origin": "notion", "notion_id": "j1"}]
    assert strategy.used_companies(AT, notion) == {"zzalpha"}
    assert strategy.used_companies(AT, [_row("Zzalpha", "rejected", "2026-06-01T00:00:00+00:00")]) == set(), "`jobs log` shows no interview"
    assert strategy.used_companies(AT, [{**notion[0], "at": ""}]) == set(), "no date: never block forever"


def test_a_tracker_rejection_is_a_loop_only_when_the_ledger_shows_an_interview():
    folder = paths.data_root() / "career-ops" / "data"
    folder.mkdir(parents=True, exist_ok=True)
    rows = (
        "| 1 | 2026-11-20 | Northwind | Staff | 4.6/5 | Rejected | ❌ | — | synthetic |\n"
        "| 2 | 2026-11-21 | Contoso | Senior | 3.8/5 | Rejected | ❌ | — | synthetic |\n"
        "| 3 | 2026-11-22 | Fabrikam | Senior | 3.8/5 | Discarded | ❌ | — | synthetic |\n"
    )
    (folder / "applications.md").write_text("# Applications Tracker\n\n" + HEAD + rows, encoding="utf-8")
    ledger = (
        "1\t2026-11-24\tEvaluated\tApplied\tset-status\t\n"
        "1\t2026-12-01\tApplied\tRejected\tset-status\t\n"
        "2\t2026-11-24\tEvaluated\tApplied\tset-status\t\n"
        "2\t2026-11-28\tApplied\tResponded\tset-status\t\n"
        "2\t2026-12-02\tResponded\tRejected\tset-status\t\n"
        "3\t2026-11-26\tApplied\tDiscarded\tclose-stale\t\n"
    )
    (folder / "status-log.tsv").write_text(ledger, encoding="utf-8")
    assert strategy.used_companies() == {"contoso"}, "Northwind was rejected on the resume; Fabrikam went stale"
