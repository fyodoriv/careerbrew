"""Issue #63: one `outlook` connector (Microsoft Graph) feeds evidence, mail metadata, and the calendar."""

import json
from datetime import date
from urllib.error import HTTPError

import pytest

from careerbrew import calendar, connectors, machine, mail
from careerbrew.cli import main

from .conftest import FIXTURES

OUTLOOK = {"kind": "outlook", "token": "env:CB_TEST_TOKEN"}
DEVICE = {"kind": "outlook", "auth": "device", "client_id": "test-client", "token": "keychain:careerbrew.outlook.refresh"}
LEGACY = {"name": "work", "kind": "graph", "token": "keychain:careerbrew.graph", "me": ["self@example.com"]}


@pytest.fixture
def http(monkeypatch):
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", str(FIXTURES / "http"))
    monkeypatch.setenv("CB_TEST_TOKEN", "test-token-not-real")
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-19T10:00+00:00")


def _connect(home, conns):
    (home / "work").mkdir(parents=True, exist_ok=True)
    (home / "work" / "connectors.yaml").write_text(json.dumps({"connectors": conns}))


def test_outlook_is_a_connector_kind_with_a_guide():
    assert "outlook" in connectors.KINDS
    assert "Calendars.ReadBasic" in connectors.GUIDE["outlook"]["scope"]


def test_outlook_evidence_is_meetings_you_organized(home, http):
    items = connectors.run(OUTLOOK, "user")
    assert [i["title"] for i in items] == ["Organized: Design review"]
    assert "design" in items[0]["tags"] and items[0]["kind"] == "outlook"
    assert items[0]["at"] == "2026-10-19T19:00:00Z"  # timezone-aware, as promo compares it with aware times


def test_outlook_connector_feeds_todays_meetings_without_calendars_yaml(home, http):
    _connect(home, [OUTLOOK])
    evs, errors = calendar.events_for(date(2026, 10, 19))
    assert errors == [] and [e.title for e in evs] == ["Focus time", "Design review"]


def test_outlook_calendar_not_doubled_when_also_in_calendars_yaml(home, http):
    _connect(home, [OUTLOOK])
    (home / "day").mkdir(parents=True, exist_ok=True)
    (home / "day" / "calendars.yaml").write_text(json.dumps({"calendars": [{"kind": "graph", "token": "env:CB_TEST_TOKEN"}]}))
    evs, _ = calendar.events_for(date(2026, 10, 19))
    assert len(evs) == 2


def test_outlook_connector_feeds_mail_metadata(home, http):
    _connect(home, [OUTLOOK])
    assert [a["kind"] for a in mail.accounts()] == ["graph"]


def _mail_config(home, accounts):
    home.mkdir(parents=True, exist_ok=True)
    (home / "mail.yaml").write_text(json.dumps({"accounts": accounts}))


def test_legacy_mail_uses_the_device_sign_in_once(home, monkeypatch, capsys):
    _mail_config(home, [LEGACY])
    _connect(home, [DEVICE])
    calls = []

    def bearer(cfg):
        calls.append(cfg["token"])
        return "test-access"

    monkeypatch.setattr(mail.msauth, "bearer", bearer)
    monkeypatch.setattr(
        connectors,
        "http_json",
        lambda url, headers: {"value": [{"id": "invite", "subject": "Interview invite"}, {"id": "own", "from": {"emailAddress": {"address": "self@example.com"}}}]},
    )

    configured = mail.accounts()
    assert [account["token"] for account in configured] == [DEVICE["token"]]
    assert configured[0]["auth"] == "device"
    assert main(["mail", "scan"]) == 0
    assert calls == [DEVICE["token"]]
    assert "1 message(s) from 1 account(s)" in capsys.readouterr().out


@pytest.mark.parametrize(
    "other",
    [
        {**LEGACY, "token": "env:CB_OTHER_MAIL"},
        {**LEGACY, "api": "https://graph.example.com/v1.0"},
        {**LEGACY, "auth": "device"},
    ],
)
def test_distinct_outlook_mail_accounts_are_retained(home, other):
    _mail_config(home, [other])
    _connect(home, [DEVICE])
    assert len(mail.accounts()) == 2


def test_legacy_mail_keeps_its_machine_scope(home):
    _mail_config(home, [{**LEGACY, "machine": "personal"}])
    _connect(home, [DEVICE])
    machine.set_role("corporate")

    assert mail.accounts() == []


@pytest.mark.parametrize(("auth", "status", "hint"), [(None, 401, True), (None, 403, False), ("device", 401, False)])
def test_static_mail_401_shows_recovery_only_for_static_401(home, monkeypatch, capsys, auth, status, hint):
    _mail_config(home, [{**LEGACY, "auth": auth}])
    monkeypatch.setattr(mail.msauth, "bearer", lambda cfg: "test-access")

    def refuse(url, headers):
        raise HTTPError(url, status, "test-provider-response", {}, None)

    monkeypatch.setattr(connectors, "http_json", refuse)
    assert main(["mail", "scan"]) == 0
    out = capsys.readouterr().out
    assert "(partial scan)" in out
    assert "account error work:" in out
    assert ("run `careerbrew connect outlook`" in out) is hint
    assert "test-provider-response" not in out


def test_policy_without_outlook_keeps_calendar_and_mail_off(home, http, monkeypatch):
    _connect(home, [OUTLOOK])
    monkeypatch.setattr(connectors.plugins, "effective_policy", lambda: {"allowed_connectors": ["github"], "allowed_hosts": None})
    assert calendar.events_for(date(2026, 10, 19)) == ([], []) and mail.accounts() == []


def test_verify_outlook_calls_me(home, http):
    res = connectors.verify(OUTLOOK, "test-token-not-real")
    assert res["ok"] and "outlook: token works" in res["message"]
