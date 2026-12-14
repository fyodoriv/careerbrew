"""Synthetic contract for the stage board and weekly blocks in a generated report."""

import pytest

from careerbrew.jobs.switch_report import stage_board, validate_study_weeks


def test_stage_board_lists_every_ranked_row_in_its_stage_in_rank_order():
    companies = [{"company": f"Sample {i}", "stage": "Warm-up"} for i in range(1, 8)]
    companies.insert(1, {"company": "A & B", "stage": "Top pick"})
    companies.append({"company": "<Sample>", "stage": ""})

    board = stage_board(companies)
    warm_up, top_pick = board.split("<h3>Top pick</h3>")
    assert "<h3>Warm-up</h3>" in warm_up
    assert "".join(f"<li>Sample {i}</li>" for i in range(1, 8)) in warm_up
    assert "<li>A &amp; B</li>" in top_pick
    assert "<h3>Stage to confirm</h3>" in top_pick
    assert "<li>&lt;Sample&gt;</li>" in top_pick
    assert board.count("<li>") == len(companies)


def test_every_study_week_needs_two_different_rounds():
    weeks = [{"main": "System design: design a queue", "side": "Behavioral: rehearse a conflict story"} for _ in range(12)]
    validate_study_weeks(weeks)
    weeks[-1]["side"] = "system DESIGN: review queue sizing"
    with pytest.raises(ValueError, match="12"):
        validate_study_weeks(weeks)


@pytest.mark.parametrize("side", ["", "Behavioral", "Behavioral:  ", ": rehearse a story"])
def test_each_block_needs_a_round_name_and_a_task(side):
    with pytest.raises(ValueError, match="1"):
        validate_study_weeks([{"main": "Coding: trace a traversal", "side": side}])
