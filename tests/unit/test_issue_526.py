"""Issue #526: a question whose recheck already says closed must never enter the batched ask."""

import json
from pathlib import Path

import pytest

from careerbrew import cli, runs
from careerbrew.work import daypage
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


def test_sessions_share_an_id_and_same_day_closure_blocks_a_reworded_ask():
    cli.main(["init"])
    left = questions.record("session:left", "Start the synthetic ticket EXAMPLE-17?", recheck="true")
    right = questions.record("session:right", "Begin work on EXAMPLE-17?", recheck="true")
    assert questions.save_ask(left)["id"] == questions.save_ask(right)["id"]
    assert len(questions.open_records()) == 1
    assert questions.check_text(right["text"]) == left["id"]
    assert questions.close(left["id"])
    with pytest.raises(ValueError, match="closed"):
        questions.save_ask(right)
    with pytest.raises(ValueError, match="closed"):
        questions.check_text(right["text"])


def test_hook_requires_fresh_evidence_and_list_all_hides_it(capsys, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-28T09:00+00:00")
    cli.main(["init"])
    q = questions.add("/careerbrew", 'Check "synthetic draft"?', recheck="https://example.com/drafts/1")
    hook = ["day", "question", "check-text", 'Review "synthetic draft" now?']
    assert cli.main(hook) != 0
    assert cli.main(["day", "question", "stamp", q["id"], "--evidence", "https://example.com/evidence/1"]) == 0
    assert cli.main(hook) == 0
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-28T09:15:01+00:00")
    assert cli.main(hook) != 0
    assert questions.close(q["id"])
    capsys.readouterr()
    assert cli.main(["day", "question", "list", "--all", "--json"]) == 0
    out = capsys.readouterr().out
    assert json.loads(out)["questions"][0]["closed"] == "answered"
    assert "example.com" not in out and "synthetic draft" not in out
    assert cli.main(["day", "question", "check-text", "Unrecorded question?"]) != 0


def test_page_displays_a_host_message_receipt():
    host = daypage.parse(json.dumps({"sessions": [], "messages": [{"from": "sess-a", "to": "sess-b", "sent": "09:00"}]}))
    page = runs.day_sessions(daypage.build(host, [], []), "2026-10-28")
    assert next(t for t in page.tables if t.title == "Session messages").rows == [["sess-a", "sess-b", "09:00", "Unread"]]


def test_live_catalog_matches_question_reference():
    from careerbrew import actions

    fixture = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture/actions-reference-questions-v15.json"
    assert json.loads(json.dumps(actions.catalog())) == json.loads(fixture.read_text())
