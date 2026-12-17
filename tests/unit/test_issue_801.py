"""Issue #801: a message with a null subject or sender never stops a mail scan.

JMAP (RFC 8621 section 4.1.3) and Microsoft Graph send `null`, not a missing
key, for a message with no subject; `.get("subject", "")` then returns None.
"""

import yaml

from careerbrew import connectors, mail
from careerbrew.cli import main

SESSION = {"primaryAccounts": {"urn:ietf:params:jmap:mail": "acc-1"}, "apiUrl": "https://api.fastmail.com/jmap/api/"}
JMAP_NULLS = {"methodResponses": [["Email/query", {"ids": ["j1"], "total": 1}, "0"], ["Email/get", {"list": [{"id": "j1", "messageId": None, "from": None, "subject": None, "receivedAt": None}]}, "1"]]}
GRAPH_NULLS = {"value": [{"id": "g1", "internetMessageId": None, "from": {"emailAddress": {"address": None}}, "subject": None, "receivedDateTime": None}]}
GRAPH_INTERVIEW = {"value": [{"id": "g2", "from": {"emailAddress": {"address": "Talent@Northco.example.com"}}, "subject": "Interview invite", "receivedDateTime": "2026-10-17T10:00:00Z"}]}


def _fake_http(graph_reply):
    def http_json(url, headers, body=None, **_kw):
        if url.endswith("/jmap/session"):
            return SESSION
        if url == SESSION["apiUrl"]:
            if body["methodCalls"][0][0] == "Mailbox/query":
                return {"methodResponses": [["Mailbox/query", {"ids": ["box1"]}, "0"]]}
            return JMAP_NULLS
        return graph_reply

    return http_json


def test_null_subject_sender_and_date_read_as_empty_text(home, monkeypatch):
    monkeypatch.setenv("CB_FM", "test-value")
    monkeypatch.setenv("CB_GRAPH", "test-value")
    monkeypatch.setattr(connectors, "http_json", _fake_http(GRAPH_NULLS))
    j = mail.jmap({"name": "fastmail", "kind": "jmap", "token": "env:CB_FM"}, 7).messages
    g = mail.graph({"name": "work", "kind": "graph", "token": "env:CB_GRAPH"}, 7).messages
    for m in j + g:
        assert (m.subject, m.sender, m.received) == ("", "", "")
    assert [m.id for m in j + g] == ["j1", "g1"]
    groups = mail.classify(j + g)
    assert len(groups["other"]) == 2 and not groups["interview"]


def test_mail_scan_with_a_null_subject_still_reports_the_other_accounts(home, monkeypatch, capsys):
    for k in ("CB_GRAPH", "CB_FM"):
        monkeypatch.setenv(k, "test-value")
    home.mkdir(parents=True, exist_ok=True)
    (home / "mail.yaml").write_text(
        yaml.safe_dump(
            {
                "accounts": [
                    {"name": "fastmail", "kind": "jmap", "token": "env:CB_FM"},
                    {"name": "work", "kind": "graph", "token": "env:CB_GRAPH", "machine": "any"},
                ]
            }
        )
    )
    monkeypatch.setattr(connectors, "http_json", _fake_http(GRAPH_INTERVIEW))
    assert main(["mail", "scan", "--days", "7"]) == 0
    assert "1 interview or recruiter email" in capsys.readouterr().out
