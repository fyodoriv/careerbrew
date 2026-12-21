"""Issue #221 (work session open): `work session open` with the id a project's live session already has is a reuse, not a refusal."""

import pytest

from careerbrew import cli
from careerbrew.work import projects, sessions


@pytest.fixture(autouse=True)
def pinned_clock(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-18T09:00+00:00")
    cli.main(["init"])


def test_same_id_twice_is_a_reuse_with_exit_zero(capsys):
    projects.add("sample")
    assert cli.main(["work", "session", "open", "sample", "--id", "sample-session"]) == 0
    assert "opened" in capsys.readouterr().out
    assert cli.main(["work", "session", "open", "sample", "--id", "sample-session"]) == 0
    assert "session sample-session reused" in capsys.readouterr().out
    assert [s["id"] for s in sessions.listing()] == ["sample-session"]


def test_a_different_id_is_refused_and_names_the_owner(capsys):
    projects.add("sample")
    sessions.open_session("sample", "sample-session")
    assert cli.main(["work", "session", "open", "sample", "--id", "other-session"]) == 2
    captured = capsys.readouterr()
    assert "already has a live session today, sample-session" in captured.out + captured.err


def test_an_id_held_by_another_project_is_refused_without_naming_it():
    projects.add("sample")
    projects.add("other")
    sessions.open_session("sample", "sample-session")
    with pytest.raises(sessions.SessionError, match=r"belongs to another open session.*work session list") as refused:
        sessions.open_session("other", "sample-session")
    assert "sample" not in str(refused.value).replace("sample-session", "")
