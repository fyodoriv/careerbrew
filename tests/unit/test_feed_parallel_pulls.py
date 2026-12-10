"""Independent feed reads overlap. The caller still stores in configuration order."""

from threading import Event
from time import monotonic, sleep

from careerbrew import connectors
from careerbrew.work import evidence, feed

KINDS = ("slack", "pagerduty", "outlook")


def test_three_one_second_sources_finish_in_under_two_seconds(monkeypatch):
    monkeypatch.setattr(evidence, "sources_list", lambda: [{"kind": kind} for kind in KINDS])
    stored = []

    def read(cfg):
        sleep(1)
        return [cfg["kind"]]

    def ingest(items, origin, source_kind, sources):
        stored.extend(items)
        return {"new": len(items), "updated": 0}

    monkeypatch.setattr(connectors, "feed", read)
    monkeypatch.setattr(feed, "ingest", ingest)
    started = monotonic()
    result = feed.pull()
    assert monotonic() - started < 2
    assert stored == list(KINDS)
    assert result["new"] == 3


def test_timeout_keeps_healthy_sources_and_discards_late_result(monkeypatch):
    release = Event()
    finished = Event()
    monkeypatch.setattr(feed, "PULL_TIMEOUT_SECONDS", 0.5, raising=False)
    monkeypatch.setattr(evidence, "sources_list", lambda: [{"kind": kind} for kind in KINDS])

    def read(cfg):
        if cfg["kind"] == "slack":
            release.wait(5)
            finished.set()
        return []

    monkeypatch.setattr(connectors, "feed", read)
    try:
        result = feed.pull()
        assert not finished.is_set()
        assert result["not_stored"] == ["slack"]
        assert result["errors"] == 1
    finally:
        release.set()
    assert finished.wait(2)
    cycle = feed.mark_cycle(KINDS)
    assert cycle["not_stored"] == ["slack"]
    assert cycle["stored"] == ["outlook", "pagerduty"]
