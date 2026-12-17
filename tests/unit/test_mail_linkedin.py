import pytest
import yaml

from careerbrew import machine, mail
from careerbrew.cli import main

from .conftest import FIXTURES


@pytest.fixture
def accounts(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", str(FIXTURES / "http"))
    for k in ("CB_GRAPH", "CB_FM", "CB_PU", "CB_PP"):
        monkeypatch.setenv(k, "test-value")
    home.mkdir(parents=True, exist_ok=True)
    (home / "mail.yaml").write_text(
        yaml.safe_dump(
            {
                "accounts": [
                    {"name": "work", "kind": "graph", "token": "env:CB_GRAPH", "machine": "corporate"},
                    {"name": "fastmail", "kind": "jmap", "token": "env:CB_FM"},
                    {"name": "proton", "kind": "imap", "host": "127.0.0.1", "port": 1143, "user": "env:CB_PU", "password": "env:CB_PP"},
                ]
            }
        )
    )
    return home


class FakeImap:
    """Minimal imaplib.IMAP4 stand-in, like Proton Mail Bridge on localhost."""

    log: list[str] = []

    def __init__(self, host, port):
        FakeImap.log = [f"connect {host}:{port}"]

    def starttls(self, ssl_context=None):
        FakeImap.log.append("starttls")

    def login(self, user, password):
        FakeImap.log.append("login")

    def select(self, mailbox, readonly=False):
        FakeImap.log.append(f"select {mailbox} readonly={readonly}")
        return "OK", [b"1"]

    def search(self, charset, criteria):
        return "OK", [b"1 2"]

    def fetch(self, num, what):
        assert "BODY.PEEK[HEADER.FIELDS" in what, "only headers, never bodies"
        hdr = {
            "1": b"Message-ID: <p1@proton.me>\r\nFrom: Talent <talent@cedarco.example.com>\r\nSubject: =?utf-8?q?Next_steps=3A_technical_screen?=\r\nDate: Fri, 17 Oct 2026 10:00:00 -0400\r\n\r\n",
            "2": b"Message-ID: <p2@proton.me>\r\nFrom: news@example.com\r\nSubject: Weekly digest\r\nDate: Fri, 17 Oct 2026 11:00:00 -0400\r\n\r\n",
        }[num]
        return "OK", [(b"1 (BODY[HEADER] {100}", hdr), b")"]

    def logout(self):
        FakeImap.log.append("logout")


def test_graph_jmap_and_imap_read_metadata_only(accounts):
    g = mail.graph(mail.accounts()[0], 7).messages
    assert g[0].sender == "recruiter@northco.example.com" and g[0].subject.startswith("Interview invite")
    j = mail.jmap(mail.accounts()[1], 7).messages
    assert {m.sender for m in j} == {"jobalerts-noreply@linkedin.com", "jobs-noreply@linkedin.com"}
    p = mail.imap(mail.accounts()[2], 7, factory=FakeImap).messages
    assert p[0].subject == "Next steps: technical screen" and p[0].sender == "talent@cedarco.example.com"
    assert "select INBOX readonly=True" in FakeImap.log and "starttls" in FakeImap.log and FakeImap.log[-1] == "logout"


def test_classify_groups(accounts):
    msgs = mail.graph(mail.accounts()[0], 7).messages + mail.jmap(mail.accounts()[1], 7).messages + mail.imap(mail.accounts()[2], 7, factory=FakeImap).messages
    groups = mail.classify(msgs)
    assert len(groups["linkedin_alert"]) == 1 and len(groups["linkedin_application"]) == 1
    assert {m.sender for m in groups["interview"]} == {"recruiter@northco.example.com", "talent@cedarco.example.com"}


def test_corporate_machine_reads_only_corporate_accounts(accounts):
    machine.set_role("corporate")
    assert [a["name"] for a in mail.accounts()] == ["work"]


def test_mail_scan_cli_on_personal_machine(accounts, monkeypatch, capsys):
    monkeypatch.setattr(mail, "READERS", {**mail.READERS, "imap": lambda acc, days: mail.imap(acc, days, factory=FakeImap)})
    assert main(["mail", "scan"]) == 0
    out = capsys.readouterr().out
    assert "LinkedIn alerts" not in out, "career-ops scans for jobs; mail keeps only interview mail"
    assert "2 interview or recruiter email" in out
    assert (accounts / "jobs" / "inbox.jsonl").exists()


def test_interview_subject_precision_and_recall():
    invites = [
        "Your interviews are scheduled",
        "Interviewing with us: schedule",
        "Interview invite",
        "Recruiter call",
        "Phone screen",
        "Technical screen",
        "On-site schedule",
        "Coding challenge",
        "Job offer",
        "Your offer letter",
    ]
    other = [
        "Our best offer",
        "Product availability update",
        "Try Recruiter Lite free",
        "Next steps on your application",
        "Limited time offer",
        "New product availability",
        "Recruiter newsletter",
        "Next steps",
        "Your weekly digest",
        "Free trial",
    ]
    messages = [mail.Message(str(i), "", subject, "", "test") for i, subject in enumerate(invites + other)]
    found = {m.subject for m in mail.classify(messages)["interview"]}
    assert found == set(invites)


@pytest.mark.parametrize("kind", ["graph", "jmap"])
def test_received_inbox_only(accounts, monkeypatch, kind):
    folders = ["inbox", "sent", "drafts", "junk", "deleted"]
    rows = [{"id": folder, "subject": "Interview invite"} for folder in folders]
    rows.append({"id": "copy", "subject": "Re: Interview", "from": [{"email": "ME@example.com"}]})

    def http(url, headers, body=None):
        if url.endswith("/jmap/session"):
            return {"primaryAccounts": {"urn:ietf:params:jmap:mail": "a"}, "apiUrl": "https://example.com/api"}
        if body is None:
            messages = rows[:1] if "/me/mailFolders/inbox/messages?" in url else rows[:-1]
            return {"value": [*messages, {**rows[-1], "from": {"emailAddress": {"address": "ME@example.com"}}}]}
        method, args, _ = body["methodCalls"][0]
        if method == "Mailbox/query":
            assert args["filter"] == {"role": "inbox"}
            return {"methodResponses": [["Mailbox/query", {"ids": ["box1"]}, "0"]]}
        assert method == "Email/query" and "after" in args["filter"]
        messages = [rows[0], rows[-1]] if args["filter"].get("inMailbox") == "box1" else rows
        return {"methodResponses": [["Email/query", {"ids": [m["id"] for m in messages], "total": len(messages)}, "0"], ["Email/get", {"list": messages}, "1"]]}

    monkeypatch.setattr(mail.connectors, "http_json", http)
    acc = next(a for a in mail.accounts() if a["kind"] == kind)
    monkeypatch.setattr(mail, "accounts", lambda: [{**acc, "me": ["me@example.com"]}])
    scan = mail.fetch()
    assert not scan.errors
    assert [m.id for m in scan.messages] == ["inbox"]


def test_missing_inbox_never_falls_back_to_all_mail(accounts, monkeypatch):
    def http(url, headers, body=None):
        if body is None:
            return {"primaryAccounts": {"urn:ietf:params:jmap:mail": "a"}, "apiUrl": "https://example.com/api"}
        assert body["methodCalls"][0][0] == "Mailbox/query"
        return {"methodResponses": [["Mailbox/query", {"ids": []}, "0"]]}

    monkeypatch.setattr(mail.connectors, "http_json", http)
    with pytest.raises(RuntimeError, match="inbox"):
        mail.jmap(mail.accounts()[1], 7)
