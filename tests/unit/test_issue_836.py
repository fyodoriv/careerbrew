"""Issues 836, 837, 839 and 706: `jobs choose` saves only the job the owner saw and one that will show in a
tier, `jobs strategy` prints the report numbers the next step needs, and no output claims a skill-gap
feature that no longer exists. Synthetic data only."""

import pytest

from careerbrew import cli, paths
from careerbrew.jobs import strategy


@pytest.fixture(autouse=True)
def _clock(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T10:00:00")


def _report(name: str, company: str, score: str = "4.0/5") -> None:
    folder = paths.data_root() / "career-ops" / "reports"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / name).write_text(f"# Evaluation: {company} — Staff Engineer\n\n**Score:** {score}\n", encoding="utf-8")


def test_choose_refuses_a_number_two_reports_share_and_names_both_files():
    """836: `choose 2` used to save whichever report sorted last, not the one the owner saw."""
    _report("002-northwind-2026-12-01.md", "Northwind")
    _report("002-contoso-2026-12-02.md", "Contoso")
    with pytest.raises(ValueError) as refused:
        strategy.choose("2", "practice")
    assert "002-northwind-2026-12-01.md" in str(refused.value) and "002-contoso-2026-12-02.md" in str(refused.value)
    assert strategy.chosen() == {}


def test_the_strategy_warns_about_a_shared_report_number():
    _report("002-northwind-2026-12-01.md", "Northwind")
    _report("002-contoso-2026-12-02.md", "Contoso")
    steps = " ".join(strategy.build()["steps"])
    assert "share number 2" in steps


def test_choose_refuses_a_report_with_no_score():
    """837: an unscored pick never shows in a tier, and the next strategy asked to unchoose it."""
    _report("003-fabrikam-2026-12-01.md", "Fabrikam", score="N/A")
    with pytest.raises(ValueError, match="no score"):
        strategy.choose("3", "dream")
    assert strategy.chosen() == {}


def test_choose_refuses_a_company_that_used_its_loop_this_season():
    _report("004-tailspin-2026-12-01.md", "Tailspin")
    strategy.log_application("Tailspin", "practice", "screen")
    with pytest.raises(ValueError, match="used its interview loop"):
        strategy.choose("4", "target")
    assert strategy.chosen() == {}


def test_chosen_counts_only_picks_shown_in_a_tier():
    """837: a pick saved before its company was spent counts as chosen but never shows in a tier."""
    _report("005-litware-2026-12-01.md", "Litware")
    _report("006-proseware-2026-12-01.md", "Proseware")
    strategy.choose("5", "target")
    strategy.choose("6", "practice")
    strategy.log_application("Litware", "target", "onsite")
    plan = strategy.build()
    assert sum(len(rows) for rows in plan["tiers"].values()) == 1
    assert plan["chosen"] == 1


def test_the_text_output_prints_each_suggestion_by_report_number_and_no_gap_claim(capsys):
    """839 and 706: the skill's next step needs the report numbers; no gaps are added as drill items."""
    _report("007-northwind-2026-12-01.md", "Northwind", "4.6/5")
    _report("008-contoso-2026-12-01.md", "Contoso", "3.8/5")
    assert cli.main(["jobs", "strategy"]) == 0
    out = capsys.readouterr().out
    assert "suggestions" in out
    assert "dream: 7 (Want 92.0)" in out and "8 (Want 76.0)" in out
    assert "added as drill items" not in out and "gaps:" not in out
    assert "Northwind" not in out and "Contoso" not in out, "company names stay in out/strategy.md"
