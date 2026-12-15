"""Issue #425. A plugin can drain an oldest-first queue through the work feed CLI."""

import json

import pytest

from careerbrew import cli, server
from careerbrew.day import inbox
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


def test_review_survives_ingest_and_retriage_and_reaches_both_views(home):
    event = {"id": "sample-1", "source": "chat", "at": "2026-12-01T11:00:00Z", "title": "Sample event"}
    feed.ingest([event])
    review = {"summary": "REVIEWCANARY check the sample", "project": "sample", "needs_user": True}
    feed.store_analysis("sample-1", review)
    feed.ingest([event])
    feed.retriage()
    assert feed.load()[0]["agent_analysis"] == review
    assert b"REVIEWCANARY" not in feed.events_path().read_bytes()
    assert server.feed_asks()["asks"][0]["title"] == review["summary"]
    inbox.regenerate()
    proposals = [i for i in server.inbox_view()["inbox"] if i["kind"] == "feed-task"]
    assert [(i["data"]["title"], i["project"]) for i in proposals] == [(review["summary"], "sample")]
    feed.store_analysis("sample-1", {**review, "needs_user": False})
    assert feed.pending() == []
    assert not server.feed_asks()["asks"]
    with pytest.raises(inbox.InboxError):
        inbox.accept(proposals[0]["id"])
    inbox.regenerate()
    assert not [i for i in server.inbox_view()["inbox"] if i["kind"] == "feed-task"]


def test_review_validation_and_restricted_queue_are_content_free(home, monkeypatch, capsys):
    monkeypatch.setattr(cli, "may_show_business", lambda: False)
    event = {"id": "IDCANARY", "at": "2026-12-01T11:00:00Z", "title": "TITLECANARY"}
    feed.ingest([event])
    assert cli.main(["work", "feed", "pending"]) == 0
    assert capsys.readouterr().out.strip() == "1 pending event(s)"
    review = {"summary": "SUMMARYCANARY", "project": "", "needs_user": True}
    feed.store_analysis("IDCANARY", review)
    for bad in ({**review, "needs_user": 1}, {**review, "extra": True}, {**review, "summary": " "}, {**review, "project": "x" * 121}, {}):
        with pytest.raises(feed.FeedError):
            feed.store_analysis("IDCANARY", bad)
    with pytest.raises(feed.FeedError):
        feed.store_analysis("missing", review)
    assert [r["agent_analysis"] for r in feed.load()] == [review]
    feed.mark("IDCANARY", personal=True)
    assert not server.feed_asks()["asks"]
    assert not [i for i in inbox.candidates() if i["kind"] == "feed-task"]
