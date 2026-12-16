"""Scheduled plugin steps use the same daily record as day start and day end."""

from datetime import date

import pytest

from careerbrew import cli
from careerbrew.workday import end, status

DAY = date(2026, 10, 28)
START = "2026-10-28T08:00:00-04:00"


def test_day_active_lifecycle(monkeypatch, capsys):
    def check(clock):
        monkeypatch.setenv("CAREERBREW_NOW", clock)
        result = cli.main(["day", "active"])
        assert capsys.readouterr().out == ""
        return result

    assert check(START) == 1
    status.save_start({"at": START}, DAY)
    assert check(START) == 0
    assert check("2026-10-28T21:59:59-04:00") == 0
    assert check("2026-10-28T22:00:00-04:00") == 1
    end._put(DAY, "end", {"at": "2026-10-28T12:00:00-04:00"})
    assert check("2026-10-28T13:00:00-04:00") == 1


def test_midnight_ends_a_recent_start(monkeypatch):
    status.save_start({"at": "2026-10-28T23:59:00-04:00"}, DAY)
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-29T00:00:00-04:00")
    assert cli.main(["day", "active"]) == 1


def test_shorter_window(monkeypatch):
    status.save_start({"at": START}, DAY)
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-28T10:00:00-04:00")
    assert cli.main(["day", "active", "--window-hours", "2"]) == 1
    assert cli.main(["day", "active", "--window-hours", "3"]) == 0
    assert cli.main(["day", "active", "--window-hours", "0"]) == 2


@pytest.mark.parametrize("stamp", ["bad", "2026-10-28", "2026-10-28T09:00:00-04:00", "2026-10-27T23:59:00-04:00"])
def test_invalid_or_out_of_day_start_is_inactive(monkeypatch, stamp):
    status.save_start({"at": stamp}, DAY)
    monkeypatch.setenv("CAREERBREW_NOW", START)
    assert cli.main(["day", "active"]) == 1


def test_catalog_adds_only_the_active_check():
    import json
    from pathlib import Path

    from careerbrew import actions

    fixtures = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
    old = json.loads((fixtures / "actions-reference-prep-time-v22.json").read_text())
    new = json.loads((fixtures / "actions-reference-day-active-v23.json").read_text())
    assert [a for a in new if a["name"] != "day.active"] == old
    assert len(new) == len(old) + 1
    # Pin only this row: a later catalog successor may change other actions.
    live = {a["name"]: a for a in json.loads(json.dumps(actions.catalog()))}
    assert live["day.active"] == next(a for a in new if a["name"] == "day.active")
