"""Issue 715: one application tracker. careerbrew reads career-ops's tracker (`data/applications.md`)
for the funnel, the Command center pipeline and the spent companies, so no application needs a second
entry in `jobs log`. Synthetic data only."""

from datetime import date

import pytest

from careerbrew import paths
from careerbrew.jobs import career_ops as cops
from careerbrew.jobs import center, search, strategy

TODAY = date(2026, 12, 7)
HEAD = "| # | Date | Company | Role | Score | Status | PDF | Report | Notes |\n|---|------|---------|------|-------|--------|-----|--------|-------|\n"


@pytest.fixture(autouse=True)
def _clock(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T10:00:00")


def _tracker(*rows: str, ledger: str = "") -> None:
    folder = paths.data_root() / "career-ops" / "data"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "applications.md").write_text("# Applications Tracker\n\n" + HEAD + "".join(r + "\n" for r in rows), encoding="utf-8")
    if ledger:
        (folder / "status-log.tsv").write_text(ledger, encoding="utf-8")


def _report(num: int, company: str, score: str = "4.0/5") -> None:
    folder = paths.data_root() / "career-ops" / "reports"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / f"{num:03d}-x.md").write_text(f"# Evaluation: {company} — Staff Engineer\n\n**Score:** {score}\n", encoding="utf-8")


def test_three_tracker_rows_reach_the_funnel_and_the_pipeline_with_no_jobs_log():
    """The issue's measurement: Applied, Interview and Discarded rows, and an empty `jobs log`."""
    search.start("2026-11-30")
    _tracker(
        "| 1 | 2026-12-01 | Northwind | Staff | 4.6/5 | Applied | ❌ | [001](reports/001-x.md) | synthetic |",
        "| 2 | 2026-12-02 | Contoso | Senior | 3.8/5 | Interview | ❌ | [002](reports/002-x.md) | synthetic |",
        "| 3 | 2026-12-03 | Fabrikam | Platform | 3.1/5 | Discarded | ❌ | — | synthetic |",
    )
    assert not strategy.applications_path().exists() or not strategy.applications_path().read_bytes(), "no `jobs log` entry"
    assert search.compute(TODAY)["funnel"] == {"applied": 3, "screen": 1, "onsite": 1, "offer": 0}
    pipe = center.build(TODAY)["pipeline"]
    assert pipe["funnel"]["applied"] == 3
    assert [(a["company"], a["stage"], a["origin"]) for a in pipe["live"]] == [("Contoso", "onsite", "career-ops"), ("Northwind", "applied", "career-ops")]
    assert search.compute(TODAY)["weeks"][0]["applied"] == 3, "the week funnel counts them too"


def test_every_career_ops_state_maps_to_one_careerbrew_stage_or_to_none():
    want = {"Applied": "applied", "Responded": "screen", "Assessment": "screen", "Interview": "onsite", "Offer": "offer", "Hired": "offer", "Rejected": "rejected", "Discarded": "withdrawn"}
    assert {s: cops.stage(s) for s in want} == want
    assert set(cops.STATE_STAGES.values()) <= set(strategy.STAGES)
    for not_sent in ("Evaluated", "Speculative", "SKIP", "", "Applied 2026-12-01", "Ghosted"):
        assert cops.stage(not_sent) is None, not_sent
    assert cops.stage("**applied**") == cops.stage("  SENT ") == cops.stage("aplicado") == "applied"
    assert cops.stage("online  assessment") == "screen" and cops.stage("entrevista") == "onsite"


def test_the_status_ledger_dates_each_stage_and_a_discard_before_applying_is_no_application():
    _tracker(
        "| 1 | 2026-11-20 | Northwind | Staff | 4.6/5 | Rejected | ❌ | [001](reports/001-x.md) | synthetic |",
        "| 2 | 2026-11-21 | Contoso | Senior | 3.8/5 | Discarded | ❌ | — | synthetic |",
        "| 3 | 2026-11-22 | Fabrikam | Senior | 3.8/5 | Discarded | ❌ | — | synthetic |",
        "| 4 | 2026-11-23 | Tailspin | Senior | 3.8/5 | Evaluated | ❌ | — | synthetic |",
        ledger="1\t2026-11-24\tEvaluated\tApplied\tset-status\t\n"
        "001\t2026-12-02\tApplied\tInterview\tset-status\t\n"
        "1\t2026-12-05\tInterview\tRejected\tset-status\t\n"
        "2\t2026-11-25\tEvaluated\tDiscarded\tset-status\t\n"
        "3\t2026-11-26\tApplied\tDiscarded\tclose-stale\t\n"
        "not a row\n",
    )
    rows = [(r["company"], r["stage"], r["at"], r["report"]) for r in cops.applications()]
    assert rows == [
        ("Northwind", "applied", "2026-11-24", "1"),
        ("Northwind", "onsite", "2026-12-02", "1"),
        ("Northwind", "rejected", "2026-12-05", "1"),
        ("Fabrikam", "withdrawn", "2026-11-26", ""),
    ], "Contoso was discarded before it was sent; Tailspin is not sent yet"
    assert search.funnel(date(2026, 11, 1)) == {"applied": 2, "screen": 1, "onsite": 1, "offer": 0}, "a rejection after an interview still reached the onsite"


def test_without_a_ledger_a_row_counts_once_on_its_own_date_and_a_hand_edit_after_the_ledger_wins():
    _tracker(
        "| 1 | 2026-11-20 | Northwind | Staff | 4.6/5 | Interview | ❌ | — | synthetic |",
        "| 2 | 2026-11-21 | ? | Staff | 4.6/5 | Applied | ❌ | — | agency, Leeds |",
        ledger="1\t2026-11-24\tEvaluated\tApplied\tset-status\t\n",
    )
    rows = [(r["company"], r["stage"], r["at"]) for r in cops.applications()]
    assert rows == [("Northwind", "applied", "2026-11-24"), ("Northwind", "onsite", "2026-11-24"), ("? #2", "applied", "2026-11-21")]
    assert cops.applications(paths.data_root() / "nowhere") == []


def test_a_tracker_company_spends_its_loop_under_any_spelling_and_joins_its_report():
    _report(1, "Northwind")
    _report(2, "Contoso", "4.8/5")
    _tracker("| 1 | 2026-12-01 | Northwind Inc. | Staff | 4.6/5 | Interview | ❌ | [001](reports/001-x.md) | synthetic |")
    strategy.log_application("CONTOSO, LLC", "target", "screen")
    assert strategy.used_companies() == {"northwind", "contoso"}
    openings = {r["company"]: r["spent"] for r in center.build(TODAY)["openings"]["rows"]}
    assert openings == {"Northwind": True, "Contoso": True}
    plan = strategy.build()
    assert set(plan["used_this_season"]) == {"Northwind", "Contoso"}
    assert not any(plan["suggested"].values())


def test_a_report_row_takes_the_report_company_and_the_chosen_tier():
    _report(1, "Northwind")
    strategy.choose("1", "practice")
    _tracker("| 7 | 2026-12-01 | northwind | Staff | 4.6/5 | Responded | ❌ | [001](reports/001-x.md) | synthetic |")
    tracked = [r for r in strategy.application_rows() if r.get("origin") == "career-ops"]
    assert tracked == [{"company": "Northwind", "tier": "practice", "stage": "screen", "at": "2026-12-01", "origin": "career-ops", "report": "1"}]
    assert strategy.pass_rates()["practice"]["loops"] == 1


def test_company_key_folds_case_spaces_and_a_trailing_legal_form():
    k = strategy.company_key
    assert k("Acme") == k("Acme Inc.") == k("  ACME,  LLC. ") == k("acme corp") == "acme"
    assert k("B, Co, Ltd") == "b" and k("Bco") == "bco" and k("Inc") == "inc" and k("Example Shop") == "example shop"


def test_a_follow_up_names_the_tracker_that_holds_the_application():
    search.start("2026-11-02")
    _tracker("| 1 | 2026-11-10 | Northwind | Staff | 4.6/5 | Applied | ❌ | — | synthetic |")
    # `applied`, not `screen`: a recent screen gets the prep action (#720), which takes one of the 3 slots.
    strategy.log_application("Contoso", "target", "applied")
    got = center.build(date(2026, 12, 20))
    follow = {a["id"]: a["command"] for a in got["next"] if a["id"].startswith("follow-up-")}
    assert follow == {"follow-up-northwind": "careerbrew ops mode followup", "follow-up-contoso": "careerbrew jobs log 'Contoso' target <stage>"}, follow
    live = {a["company"]: a["origin"] for a in got["pipeline"]["live"]}
    assert live == {"Northwind": "career-ops", "Contoso": "user"}
