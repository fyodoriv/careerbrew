"""Issue #526: a question whose recheck already says closed must never enter the batched ask."""

from careerbrew import cli
from careerbrew.workday import questions


def test_add_refuses_completed_work_before_saving(capsys):
    cli.main(["init"])
    capsys.readouterr()
    command = ["day", "question", "add", "/careerbrew", "Complete the synthetic action?", "--recheck"]
    assert cli.main([*command, "false"]) != 0
    assert "closed" in capsys.readouterr().out
    assert questions.records() == []
    assert cli.main([*command, "true"]) == 0
    assert len(questions.open_records()) == 1
