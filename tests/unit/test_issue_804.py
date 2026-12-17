"""Mail scan reads later pages and says when a provider still has more mail."""

import pytest

from careerbrew import mail
from careerbrew.cli import main

GRAPH = "https://graph.microsoft.com/v1.0/me/mailFolders/inbox/messages"
JMAP = "https://api.fastmail.com/jmap/"


def _scan(monkeypatch, kind):
    monkeypatch.setenv("CB_MAIL", "test-value")
    monkeypatch.setattr(mail, "accounts", lambda: [{"name": "test inbox", "kind": kind, "token": "env:CB_MAIL", "user": "env:CB_MAIL", "password": "env:CB_MAIL", "starttls": False}])
    assert main(["mail", "scan", "--days", "7"]) == 0


@pytest.mark.parametrize(("pages", "expected_count", "cut"), [(2, 200, False), (5, 500, False), (6, 500, True)])
def test_graph_follows_the_full_link_up_to_five_pages(home, monkeypatch, capsys, pages, expected_count, cut):
    urls = []

    def http(url, headers):
        page = len(urls)
        urls.append(url)
        if page == 0:
            assert url.startswith(GRAPH + "?")
        else:
            assert url == f"{GRAPH}?$skiptoken=page%2B{page}"
        rows = [{"id": f"graph-{page}-{i}"} for i in range(100)]
        if page == 1:
            rows[0]["subject"] = "Interview invite"
        result = {"value": rows}
        if page + 1 < pages:
            result["@odata.nextLink"] = f"{GRAPH}?$skiptoken=page%2B{page + 1}"
        return result

    monkeypatch.setattr(mail.connectors, "http_json", http)
    _scan(monkeypatch, "graph")
    out = capsys.readouterr().out
    assert len(urls) == min(pages, 5)
    assert f"{expected_count} message(s)" in out
    assert "interview=1" in out
    assert ("test inbox (cut at 500)" in out) is cut


def test_graph_never_sends_its_token_to_another_origin(home, monkeypatch, capsys):
    urls = []

    def http(url, headers):
        urls.append(url)
        return {"value": [], "@odata.nextLink": "https://another.example.com/messages"}

    monkeypatch.setattr(mail.connectors, "http_json", http)
    _scan(monkeypatch, "graph")
    assert len(urls) == 1
    assert "account error test inbox" in capsys.readouterr().out


@pytest.mark.parametrize(("total", "expected_count", "cut"), [(120, 120, False), (300, 300, False), (301, 300, True)])
def test_jmap_advances_by_ids_when_server_uses_a_smaller_page(home, monkeypatch, capsys, total, expected_count, cut):
    positions = []

    def http(url, headers, body=None):
        if url.endswith("/session"):
            return {"primaryAccounts": {"urn:ietf:params:jmap:mail": "account"}, "apiUrl": JMAP}
        method, args, _ = body["methodCalls"][0]
        if method == "Mailbox/query":
            return {"methodResponses": [["Mailbox/query", {"ids": ["inbox"]}, "0"]]}
        position = args.get("position", 0)
        positions.append(position)
        assert args["filter"]["inMailbox"] == "inbox"
        ids = [f"jmap-{i}" for i in range(position, min(position + 60, total))]
        rows = [{"id": key, "subject": "Interview invite" if key == "jmap-60" else ""} for key in ids]
        return {"methodResponses": [["Email/query", {"position": position, "ids": ids, "limit": 60, "total": total}, "0"], ["Email/get", {"list": rows}, "1"]]}

    monkeypatch.setattr(mail.connectors, "http_json", http)
    _scan(monkeypatch, "jmap")
    out = capsys.readouterr().out
    assert positions == list(range(0, expected_count, 60))
    assert f"{expected_count} message(s)" in out
    assert "interview=1" in out
    assert ("test inbox (cut at 300)" in out) is cut


@pytest.mark.parametrize("count", [200, 201])
def test_imap_warns_only_when_matching_ids_exceed_its_cap(home, monkeypatch, capsys, count):
    fetched = []

    class FakeImap:
        def __init__(self, host, port):
            pass

        def login(self, user, password):
            pass

        def select(self, mailbox, readonly):
            assert readonly

        def search(self, charset, criteria):
            return "OK", [" ".join(str(i) for i in range(count)).encode()]

        def fetch(self, num, what):
            assert what.startswith("(BODY.PEEK[HEADER.FIELDS")
            fetched.append(int(num))
            return "OK", [(b"", b"Subject: Other\r\n\r\n")]

        def logout(self):
            pass

    monkeypatch.setattr(mail.imaplib, "IMAP4", FakeImap)
    _scan(monkeypatch, "imap")
    assert fetched == list(range(count - 200, count))
    assert ("test inbox (cut at 200)" in capsys.readouterr().out) is (count > 200)
