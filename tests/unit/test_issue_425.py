"""Issue #425. A plugin can drain an oldest-first queue through the work feed CLI."""

import json

from careerbrew import cli
from careerbrew.work import feed


def test_analyze_removes_only_the_reviewed_event_from_pending(home, monkeypatch, capsys):
    monkeypatch.setattr(cli, "may_show_business", lambda: True)
    feed.ingest([{"id": f"sample-{hour}", "source": "chat", "at": f"2026-12-01T{hour}:00:00Z", "title": "Queue fixture"} for hour in (12, 11, 10)])
    command = ["work", "feed"]
    row = {"summary": "Review the sample", "project": "sample", "needs_user": True}
    assert cli.main([*command, "analyze", "sample-11", "--json", json.dumps(row)]) == 0
    assert cli.main([*command, "analyze", "sample-10", "--json", "[]"]) != 0
    capsys.readouterr()
    assert cli.main([*command, "pending"]) == 0
    pending = capsys.readouterr().out
    assert "sample-11" not in pending
    assert pending.index("sample-10") < pending.index("sample-12")
