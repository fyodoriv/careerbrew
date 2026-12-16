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
    assert cli.main(command[:-1]) != 0
    assert "--recheck" in capsys.readouterr().out
    assert questions.records() == []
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
    assert cli.main(["day", "question", "close", q["id"], "--already-done"]) == 0
    capsys.readouterr()
    assert cli.main(["day", "question", "list", "--all", "--json"]) == 0
    out = capsys.readouterr().out
    assert json.loads(out)["questions"][0]["closed"] == "already done"
    assert "example.com" not in out and "synthetic draft" not in out
    assert cli.main(["day", "question", "check-text", "Unrecorded question?"]) != 0


def test_page_displays_a_host_message_receipt():
    host = daypage.parse(json.dumps({"sessions": [], "messages": [{"from": "sess-a", "to": "sess-b", "sent": "09:00"}]}))
    page = runs.day_sessions(daypage.build(host, [], []), "2026-10-28")
    assert next(t for t in page.tables if t.title == "Session messages").rows == [["sess-a", "sess-b", "09:00", "Unread"]]


def test_live_catalog_matches_question_reference():
    from careerbrew import actions

    fixture = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture/actions-reference-questions-v23.json"
    # Pin only the question actions: a later catalog successor may change other actions.
    names = {"day.question.add", "day.question.check-text", "day.question.close", "day.question.list", "day.question.stamp", "work.session.ask"}
    live = {a["name"]: a for a in json.loads(json.dumps(actions.catalog())) if a["name"] in names}
    assert live == {a["name"]: a for a in json.loads(fixture.read_text()) if a["name"] in names}
    assert len(live) == len(names)


def test_live_command_change_blocks_hook_without_exposing_the_question(tmp_path, capsys):
    cli.main(["init"])
    marker = tmp_path / "pending"
    marker.touch()
    text = "Approve the synthetic release?"
    assert cli.main(["day", "question", "add", "/careerbrew", text, "--recheck", f"test -e {marker}"]) == 0
    capsys.readouterr()
    assert cli.main(["day", "question", "check-text", text]) == 0
    marker.unlink()
    assert cli.main(["day", "question", "check-text", text]) != 0
    assert text not in capsys.readouterr().out


def test_carried_question_closed_today_blocks_until_tomorrow(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-27T09:00+00:00")
    cli.main(["init"])
    q = questions.save_ask(questions.record("session:first", "Ship the draft?", recheck="https://example.com/draft/1"))
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-28T09:00+00:00")
    other = questions.record("session:second", "Publish the reply?", recheck="https://example.com/draft/1")
    assert questions.save_ask(other)["id"] == q["id"]
    assert questions.close(q["id"])
    with pytest.raises(ValueError, match="already closed"):
        questions.save_ask(other)
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-29T09:00+00:00")
    assert questions.save_ask(other)["id"] == other["id"]


@pytest.mark.parametrize(
    ("a", "b", "same"),
    [
        ("Please approve synthetic rollout today", "Approve synthetic rollout today", True),
        ("Approve EXAMPLE-21 rollout", "Approve EXAMPLE-22 rollout", False),
        ("Look at https://example.com/view?id=1", "Look at https://example.com/view?id=2", False),
    ],
)
def test_matching_overlap_and_distinct_targets(a, b, same):
    assert questions._same_ask({"text": a}, {"text": b}) is same
