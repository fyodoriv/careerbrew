"""Issue #47: `work_session_cap` allows up to 20, and finished or earlier-day records stop filling it.

Synthetic names only."""

from __future__ import annotations

import pytest

from careerbrew import cli, config, config_io
from careerbrew.work import agents, sessions

NAMES = [f"proj{n:02d}" for n in range(1, 14)]


@pytest.fixture(autouse=True)
def pinned(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-28T09:00+00:00")
    cli.main(["init"])
    for name in NAMES:
        cli.main(["work", "project", "add", name])


def _at(monkeypatch, stamp: str) -> None:
    monkeypatch.setenv("CAREERBREW_NOW", stamp)


def test_the_cap_range_is_one_to_twenty():
    assert config.set_value("work_session_cap", "20") == 20
    assert config.get("work_session_cap") == 20
    with pytest.raises(ValueError, match="work_session_cap: use a whole number from 1 to 20"):
        config.set_value("work_session_cap", "21")
    with pytest.raises(ValueError, match="1 to 20"):
        config.set_value("work_session_cap", "0")


def test_thirteen_sessions_open_under_a_cap_of_twenty():
    config.set_value("work_session_cap", "20")
    for n, name in enumerate(NAMES):
        sessions.open_session(name, f"sess-{n}")
    assert len(sessions.listing()) == 13


def test_config_names_a_stored_value_outside_the_range():
    data = config_io.read_settings()
    data["work_session_cap"] = 99
    config_io.write_settings(data)
    assert config.get("work_session_cap") == 99, "the reader takes the file as is"
    row = next(r for r in config.effective() if r["key"] == "work_session_cap")
    assert "stored value 99 is outside 1 to 20" in row["help"] and "careerbrew config set work_session_cap" in row["help"]
    data["work_session_cap"] = 20
    config_io.write_settings(data)
    row = next(r for r in config.effective() if r["key"] == "work_session_cap")
    assert "outside" not in row["help"], "a value inside the range gets no note"


def test_a_session_with_a_handoff_still_counts_against_the_cap(capsys):
    """Sessions are reused all day and write handoffs mid-day, so only an ended or earlier-day record leaves the cap."""
    config.set_value("work_session_cap", "2")
    sessions.open_session("proj01", "s1")
    sessions.open_session("proj02", "s2")
    sessions.write_handoff("s1", "Done for now; next: review")
    with pytest.raises(sessions.SessionError, match="2 of 2 sessions are live"):
        sessions.open_session("proj03", "s3")
    capsys.readouterr()
    assert cli.main(["work", "session", "list"]) == 0
    assert "sessions: 2 of 2 live" in capsys.readouterr().out
    sessions.end("s1")
    assert sessions.open_session("proj03", "s3")["reused"] is False, "an ended record frees its seat"


def test_sweep_archives_earlier_day_records_with_a_handoff_and_lists_the_rest(monkeypatch):
    config.set_value("work_session_cap", "2")
    sessions.open_session("proj01", "old-done")
    sessions.open_session("proj02", "old-open")
    sessions.write_handoff("old-done", "Finished; next: nothing")
    _at(monkeypatch, "2026-10-29T09:00+00:00")
    sessions.open_session("proj03", "today-1")
    assert sessions.sweep() == {"ended": ["old-done"], "stale": ["old-open"]}
    rows = {r["id"]: r["state"] for r in sessions.listing(include_ended=True)}
    assert rows == {"today-1": "live", "old-open": "stale", "old-done": "ended"}
    sessions.open_session("proj04", "today-2")  # two live today: stale and ended records took no seat
    assert sessions.sweep() == {"ended": [], "stale": ["old-open"]}, "a second sweep changes nothing"


def test_sweep_leaves_today_alone(monkeypatch):
    sessions.open_session("proj01", "s1")
    sessions.write_handoff("s1", "Done; next: nothing")
    assert sessions.sweep() == {"ended": [], "stale": []}
    assert [r["state"] for r in sessions.listing()] == ["live"]


def test_sweep_keeps_an_earlier_day_session_that_is_still_running(monkeypatch):
    config.set_value("work_session_cap", "20")
    for n, ident in enumerate(("night-run", "quiet-run", "held", "done-run", "idle")):
        sessions.open_session(f"proj0{n + 1}", ident)
        sessions.write_handoff(ident, "Handed off; next: continue")
    _at(monkeypatch, "2026-10-29T06:00+00:00")
    agents.record("agent-x", "quiet by now", "running", run="quiet-run")  # silent for 3 hours at 09:00: status quiet
    agents.record("agent-x", "finished", "done", run="done-run")
    _at(monkeypatch, "2026-10-29T09:00+00:00")
    agents.record("agent-x", "still working", "running", run="night-run")  # the run id is the session id
    with sessions._changing() as st:  # a claim that is still held the next morning
        st["claims"].append({"resource": "slack-draft:C0SYN/1", "session": "held", "at": "2026-10-29T08:00:00+00:00", "until": "2026-10-29T12:00:00+00:00"})
    statuses = {r["run"]: r["status"] for r in agents.runs()}
    assert (statuses["night-run"], statuses["quiet-run"], statuses["done-run"]) == ("running", "quiet", "done")
    assert sessions.sweep() == {"ended": ["done-run", "idle"], "stale": ["night-run", "quiet-run", "held"]}
    assert {r["id"] for r in sessions.listing()} == {"night-run", "quiet-run", "held"}
