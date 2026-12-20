import re
from datetime import UTC, datetime

import pytest
import yaml

from careerbrew import machine, mail, review, store
from careerbrew.cli import main
from careerbrew.day import results, watch
from careerbrew.jobs import strategy
from careerbrew.work import projects

from .conftest import CANARIES, FIXTURES


def _mail(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", str(FIXTURES / "http"))
    monkeypatch.setenv("CB_G", "x")
    monkeypatch.setenv("CB_FM", "x")
    home.mkdir(parents=True, exist_ok=True)
    (home / "mail.yaml").write_text(yaml.safe_dump({"accounts": [{"name": "w", "kind": "graph", "token": "env:CB_G", "machine": "any"}, {"name": "f", "kind": "jmap", "token": "env:CB_FM"}]}))


def test_watcher_reads_mail_once_per_15_minutes_and_notifies_without_content(home, monkeypatch):
    _mail(home, monkeypatch)
    sent = []
    monkeypatch.setattr(watch, "notify", lambda text: sent.append(text))
    s = watch.run_cycle()
    assert s["added"] == 1 and results.summary().get("mail-interview") == 1
    assert "1 new interview email(s). Log each stage with: careerbrew jobs log <company> <tier> <stage>" in sent
    assert all(re.fullmatch(r"(\d+ new interview email.*|careerbrew has \d+ proposal\(s\) and \d+ question\(s\) for you\. Open: careerbrew)", t) for t in sent), "counts only, no titles"
    calls = []
    monkeypatch.setattr("careerbrew.mail.fetch", lambda days=1: calls.append(days) or mail.Scan([], 2, [], []))
    watch.run_cycle()
    assert calls == [], "mail is throttled to every 15 minutes"


def test_corporate_watcher_keeps_no_job_mail(home, monkeypatch):
    _mail(home, monkeypatch)
    machine.set_role("corporate")
    monkeypatch.setattr(watch, "notify", lambda text: None)
    watch.run_cycle()
    assert results.summary().get("mail-interview") is None
    assert not (home / "jobs").exists()


def test_morning_plan_notification_once_per_day_counts_only(home, monkeypatch):
    home.mkdir(parents=True, exist_ok=True)
    (home / "profile.yaml").write_text(f"employer: {CANARIES[1]}\n")
    main(["work", "task", f"secret {CANARIES[1]} work", "--hours", "1"])
    sent = []
    monkeypatch.setattr(watch, "notify", lambda text: sent.append(text))
    watch._maybe_plan()
    watch._maybe_plan()
    assert len(sent) == 1 and sent[0].startswith("Today's plan is ready:") and CANARIES[1] not in sent[0]


def test_interview_gaps_lists_pipeline_companies_without_loops(job_home, capsys):
    assert main(["jobs", "interview-gaps"]) == 0
    out = capsys.readouterr().out
    assert "pipeline companies have a sourced interview loop" in out and "research next:" in out


def test_manual_and_watcher_scans_share_one_inbox_row(home, monkeypatch):
    _mail(home, monkeypatch)
    monkeypatch.setattr(watch, "notify", lambda text: None)
    for _ in range(3):
        assert main(["mail", "scan"]) == 0
    watch.run_cycle()
    assert len(store.read_jsonl(home / "jobs" / "inbox.jsonl")) == 1


def test_followup_counts_each_legacy_message_once(home):
    now = datetime(2026, 11, 2, 10, tzinfo=UTC)
    store.append_jsonl(strategy.applications_path(), [{"at": now.isoformat()}])
    inbox = home / "jobs" / "inbox.jsonl"
    hit = {"id": "a", "received": now.isoformat()}
    store.append_jsonl(inbox, [hit, {"id": "b", "received": "2026-10-01T10:00:00Z"}])
    assert review.story_metrics(now)["interview_followup"] == 0.5
    store.append_jsonl(inbox, [hit] * 9)
    assert review.story_metrics(now)["interview_followup"] == 0.5


def _mail_clock(home, monkeypatch):
    _mail(home, monkeypatch)

    class Clock(datetime):
        instant = "2026-10-30T17:05"

        @classmethod
        def now(cls, tz=None):
            return cls.fromisoformat(cls.instant)

    monkeypatch.setattr(watch, "datetime", Clock)
    monkeypatch.setattr(watch, "SOURCES", {"mail": watch._src_mail})
    monkeypatch.setattr(results, "today", lambda: Clock.now().date())
    return Clock


def test_mail_window_reaches_last_good_check_across_failed_retry(home, monkeypatch):
    clock = _mail_clock(home, monkeypatch)
    calls = []

    def fetch(days):
        calls.append(days)
        return mail.Scan([], 1, ["account unavailable"] if len(calls) == 2 else [], [])

    monkeypatch.setattr(mail, "fetch", fetch)
    monkeypatch.setattr(watch, "notify", lambda text: None)
    watch.run_cycle()
    clock.instant = "2026-11-02T09:00"
    watch.run_cycle()
    clock.instant = "2026-11-02T09:16"
    watch.run_cycle()
    clock.instant = "2026-12-01T09:00"
    watch.run_cycle()
    assert calls == [1, 3, 3, 14]


def test_yesterdays_interview_is_not_new_again(home, monkeypatch):
    clock = _mail_clock(home, monkeypatch)
    sent = []
    monkeypatch.setattr(watch, "notify", sent.append)
    msg = mail.Message("id", "sender@example.com", "Interview invite", "2026-10-30T17:00:00Z", "test")
    monkeypatch.setattr(mail, "fetch", lambda days: mail.Scan([msg], 1, [], []))
    watch.run_cycle()
    assert results.summary() == {"mail-interview": 1}
    clock.instant = "2026-10-31T09:00"
    watch.run_cycle()
    assert len([t for t in sent if "new interview" in t]) == 1
    assert results.summary() == {}


def test_watcher_suggests_tomorrows_prep_gate_once(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00+00:00")
    projects.add("demo", kind="prep", event_on="2026-11-03")
    sent = []
    monkeypatch.setattr(watch, "notify", sent.append)
    watch._maybe_suggest()
    watch._maybe_suggest()
    rows = store.read_jsonl(home / "day" / "suggestions.jsonl")
    assert [(r["kind"], r["task"]) for r in rows] == [("gate", "gate:demo:tool")]
    assert len(sent) == 1 and "demo" not in sent[0]
    assert review.story_metrics(datetime.now(UTC))["suggestion_follow_rate"] is None


@pytest.mark.parametrize("partial_reason", ["error", "cutoff"])
def test_partial_check_keeps_mail_without_advancing_last_good(home, monkeypatch, partial_reason):
    clock = _mail_clock(home, monkeypatch)
    sent = []
    monkeypatch.setattr(watch, "notify", sent.append)
    msg = mail.Message("partial", "sender@example.com", "Interview invite", "2026-10-31T10:00:00Z", "test")
    errors = ["other account failed"] if partial_reason == "error" else []
    cuts = ["test (cut at 200)"] if partial_reason == "cutoff" else []
    replies = iter([mail.Scan([], 2, [], []), mail.Scan([msg], 2, errors, cuts), mail.Scan([msg], 2, [], [])])
    monkeypatch.setattr(mail, "fetch", lambda days: next(replies))
    watch.run_cycle()
    clock.instant = "2026-11-02T09:00"
    watch.run_cycle()
    assert results.summary() == {"mail-interview": 1}
    cursor = store.read_json(watch.cursors_path())["mail"]
    assert not cursor["ok"] and cursor["last_good"].startswith("2026-10-30")
    clock.instant = "2026-11-02T09:16"
    watch.run_cycle()
    assert store.read_json(watch.cursors_path())["mail"]["ok"]
    assert len([t for t in sent if "new interview" in t]) == 1
