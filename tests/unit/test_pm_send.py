"""Send the PM update to Slack by default; email stays a draft option (goal 2026-10-20)."""

from pathlib import Path

import pytest

from careerbrew import config, connectors
from careerbrew.cli import main
from careerbrew.day import log as daylog

FIX = Path(__file__).resolve().parents[1] / "fixtures" / "http"


@pytest.fixture
def slack(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", str(FIX))
    monkeypatch.setenv("CB_SLACK", "synthetic")
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-16T16:00")
    assert main(["connect", "slack", "--ref", "env:CB_SLACK", "--no-verify"]) == 0
    config.set_value("pm_slack", "#billing-pm")


def test_slack_is_the_default_and_posts_the_text(slack, monkeypatch):
    sent = {}
    real = connectors.http_json

    def spy(url, headers, body=None):
        sent.update(url=url, body=body)
        return real(url, headers, body)

    monkeypatch.setattr(connectors, "http_json", spy)
    assert config.get("pm_send_via") == "slack"
    r = daylog.send_pm("Done today: shipped the export")
    assert r["via"] == "slack" and r["to"] == "#billing-pm" and r["ts"]
    assert sent["url"].endswith("/api/chat.postMessage") and sent["body"] == {"channel": "#billing-pm", "text": "Done today: shipped the export"}


def test_missing_destination_and_missing_connector_name_the_fix(home):
    with pytest.raises(daylog.SendError, match="config set pm_slack"):
        daylog.send_pm("x")
    config.set_value("pm_slack", "#pm")
    with pytest.raises(daylog.SendError, match="connect slack"):
        daylog.send_pm("x")


def test_slack_refusal_is_reported(slack, monkeypatch):
    monkeypatch.setattr(connectors, "http_json", lambda url, headers, body=None: {"ok": False, "error": "channel_not_found"})
    with pytest.raises(daylog.SendError, match="channel_not_found"):
        daylog.send_pm("x")


def test_cli_send_needs_yes_and_email_is_a_draft(slack, capsys):
    assert main(["day", "send"]) == 2
    assert "add --yes" in capsys.readouterr().out
    assert main(["day", "send", "--yes"]) == 0
    assert "sent to Slack #billing-pm" in capsys.readouterr().out
    config.set_value("pm_email", "pm@example.com")
    assert main(["day", "send", "--via", "email"]) == 0
    assert "mailto:pm%40example.com?subject=" in capsys.readouterr().out


def test_issue375_missing_connector_post_refuses_before_secrets_or_http(home, monkeypatch):
    from careerbrew import secrets, server

    config.set_value("pm_slack", "#billing-pm")
    attempts = []

    def forbidden(*_args, **_kwargs):
        attempts.append("send boundary")
        pytest.fail("missing Slack connector must refuse before secret resolution or HTTP")

    monkeypatch.setattr(secrets, "resolve", forbidden)
    monkeypatch.setattr(connectors, "http_json", forbidden)
    with pytest.raises(server.ApiError, match="careerbrew connect slack") as caught:
        server.post("/api/pm/send", {"text": "Synthetic PM update", "to": "#billing-pm"})
    assert caught.value.status == 400
    assert attempts == []


@pytest.mark.parametrize("configured", [False, True])
def test_issue375_pm_view_reports_connector_presence_without_reading_secrets(home, monkeypatch, configured):
    from careerbrew import secrets, server

    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-16T16:00")
    config.set_value("pm_slack", "#billing-pm")
    token_ref = "env:CB_SYNTHETIC_SLACK_375"
    if configured:
        monkeypatch.setenv("CB_SYNTHETIC_SLACK_375", "synthetic-test-value")
        assert main(["connect", "slack", "--ref", token_ref, "--no-verify"]) == 0

    def forbidden(*_args, **_kwargs):
        pytest.fail("PM view must not resolve a secret or call HTTP")

    monkeypatch.setattr(secrets, "resolve", forbidden)
    monkeypatch.setattr(connectors, "http_json", forbidden)
    pm = server.daylog_view()["pm"]
    assert pm["slack_configured"] is configured
    assert pm["to"] == "#billing-pm"
    assert token_ref not in repr(pm)


def test_a_changed_destination_is_refused_before_the_post(slack, monkeypatch):
    posts = []
    monkeypatch.setattr(connectors, "http_json", lambda *a, **k: posts.append(a) or {"ok": True})
    with pytest.raises(daylog.SendError, match="destination is now #billing-pm"):
        daylog.send_pm("synthetic", to="#old-channel")
    assert posts == []
    assert daylog.send_pm("synthetic", to="#billing-pm")["via"] == "slack"


def test_the_same_update_needs_a_second_confirmation(slack, monkeypatch, capsys):
    posts, answers = [], [OSError("synthetic timeout"), {"ok": True}, {"ok": False, "error": "synthetic"}, {"ok": True}]

    def post(*args, **kwargs):
        posts.append(args)
        answer = answers.pop(0)
        if isinstance(answer, Exception):
            raise answer
        return answer

    monkeypatch.setattr(connectors, "http_json", post)
    with pytest.raises(daylog.SendError, match="could not be reached"):
        daylog.send_pm("synthetic")
    with pytest.raises(daylog.AlreadySentError, match="may be sent already"):
        daylog.send_pm("synthetic")
    daylog.send_pm("synthetic", again=True)
    with pytest.raises(daylog.AlreadySentError, match="already sent to #billing-pm"):
        daylog.send_pm("synthetic")
    assert len(posts) == 2
    for _ in range(2):  # a refusal by Slack sent nothing, so the next try needs no confirmation
        answers[:] = [{"ok": False, "error": "synthetic"}]
        with pytest.raises(daylog.SendError, match="Slack refused"):
            daylog.send_pm("another")
    assert len(posts) == 4


def test_the_web_route_answers_conflict_for_a_second_send(slack, monkeypatch):
    from careerbrew import server

    monkeypatch.setattr(connectors, "http_json", lambda *a, **k: {"ok": True})
    body = {"text": "synthetic", "to": "#billing-pm"}
    server.post("/api/pm/send", body)
    with pytest.raises(server.ApiError) as caught:
        server.post("/api/pm/send", body)
    assert caught.value.status == 409
    server.post("/api/pm/send", {**body, "again": True})


def _fake_slack(monkeypatch, *answers):
    posts, waiting = [], list(answers)

    def post(*args, **kwargs):
        posts.append(args)
        return waiting.pop(0) if waiting else {"ok": True}

    monkeypatch.setattr(connectors, "http_json", post)
    return posts


def test_a_page_that_names_no_destination_must_reload(slack, monkeypatch):
    from careerbrew import server

    posts = _fake_slack(monkeypatch)
    with pytest.raises(server.ApiError, match="reload the page") as caught:
        server.post("/api/pm/send", {"text": "synthetic"})
    assert caught.value.status == 400 and posts == []


def test_a_refused_resend_keeps_the_earlier_mark(slack, monkeypatch):
    posts = _fake_slack(monkeypatch, {"ok": True}, {"ok": False, "error": "synthetic"})
    daylog.send_pm("synthetic")
    with pytest.raises(daylog.SendError, match="Slack refused"):
        daylog.send_pm("synthetic", again=True)
    with pytest.raises(daylog.AlreadySentError, match="already sent"):
        daylog.send_pm("synthetic")
    assert len(posts) == 2


def test_a_send_around_midnight_is_not_posted_twice(slack, monkeypatch):
    posts = _fake_slack(monkeypatch)
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-16T23:59")
    daylog.send_pm("synthetic")
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-17T00:01")
    with pytest.raises(daylog.AlreadySentError):
        daylog.send_pm("synthetic")
    assert len(posts) == 1


def test_a_failed_write_after_the_post_still_reads_as_sent(slack, monkeypatch):
    from careerbrew.day import pm_learn

    posts = _fake_slack(monkeypatch)

    def broken(*args, **kwargs):
        raise OSError("synthetic disk full")

    monkeypatch.setattr(pm_learn, "save_sent", broken)
    assert daylog.send_pm("synthetic")["warning"] == "sent, but the receipt was not saved"
    with pytest.raises(daylog.AlreadySentError):
        daylog.send_pm("synthetic")
    assert len(posts) == 1


def test_the_web_route_refuses_the_destination_the_page_no_longer_has(slack, monkeypatch):
    from careerbrew import server

    posts = _fake_slack(monkeypatch)
    with pytest.raises(server.ApiError, match="destination is now #billing-pm") as caught:
        server.post("/api/pm/send", {"text": "synthetic", "to": "#old-channel"})
    assert caught.value.status == 400 and posts == []


def test_a_failed_event_write_changes_neither_the_result_nor_the_receipt(slack, monkeypatch):
    posts = _fake_slack(monkeypatch)

    def broken(*args, **kwargs):
        raise OSError("synthetic disk full")

    monkeypatch.setattr(daylog.events, "emit", broken)
    sent = daylog.send_pm("synthetic")
    assert sent["via"] == "slack" and "warning" not in sent
    with pytest.raises(daylog.AlreadySentError, match="already sent"):
        daylog.send_pm("synthetic")
    assert len(posts) == 1
