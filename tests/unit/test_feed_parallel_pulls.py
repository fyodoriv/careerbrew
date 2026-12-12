"""Independent feed reads overlap. The caller still stores in configuration order."""

from threading import Event
from time import monotonic, sleep

from careerbrew import connectors
from careerbrew.work import evidence, feed

KINDS = ("slack", "pagerduty", "outlook")


def test_three_one_second_sources_finish_in_under_two_seconds(monkeypatch):
    monkeypatch.setattr(evidence, "sources_list", lambda: [{"kind": kind} for kind in KINDS])
    stored = []
    last_read = Event()

    def read(cfg):
        sleep(1)
        if cfg["kind"] == KINDS[-1]:
            last_read.set()
        else:
            assert last_read.wait(2)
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
    feed.ingest([], sources=["slack"])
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
    assert cycle["stored"] == ["outlook", "pagerduty", "slack"]


def test_repeated_connector_kind_preserves_configuration_order(monkeypatch):
    configs = [{"kind": "outlook", "origin": "first"}, {"kind": "outlook", "origin": "second"}, {"kind": "slack", "origin": "third"}]
    monkeypatch.setattr(evidence, "sources_list", lambda: configs)
    independent_read = Event()
    first_finished = Event()
    stored = []

    def read(cfg):
        if cfg["kind"] == "slack":
            independent_read.set()
        elif cfg["origin"] == "first":
            assert independent_read.wait(2)
            first_finished.set()
        else:
            assert first_finished.is_set()
        return [cfg["origin"]]

    def ingest(items, origin, source_kind, sources):
        stored.append((items[0], origin))
        return {"new": 1, "updated": 0}

    monkeypatch.setattr(connectors, "feed", read)
    monkeypatch.setattr(feed, "ingest", ingest)
    assert feed.pull()["errors"] == 0
    assert stored == [(label, label) for label in ("first", "second", "third")]
