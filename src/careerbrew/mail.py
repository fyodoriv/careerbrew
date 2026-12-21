"""Read-only mail metadata: Outlook (Microsoft Graph), Fastmail (JMAP), Proton (Bridge IMAP).

careerbrew reads only message metadata (id, sender address, subject, date),
never bodies, and never sends. Config: `<data root>/mail.yaml`

  accounts:
    - {name: personal, kind: jmap, token: keychain:careerbrew.fastmail}                   # Fastmail API token, read-only mail scope
    - {name: proton, kind: imap, host: 127.0.0.1, port: 1143, starttls: true,             # Proton Mail Bridge
       user: env:PROTON_USER, password: keychain:careerbrew.proton-bridge}

Set up Outlook with `careerbrew connect outlook`. The connector adds its inbox.

`machine` (personal | corporate | any; default personal) keeps job-hunt mail
off corporate machines: on a corporate-role machine only corporate/any
accounts are read.

Uses:
- job hunt: recruiter or interview emails become suggested application
  updates (career-ops reads job alerts; LinkedIn mail is only counted);
- work: nothing is stored beyond counts (the day watcher uses calendar facts).
Sources: knowledge/research/api-notes.md sections 9-11.
"""

from __future__ import annotations

import email.utils
import imaplib
import re
import ssl
from collections.abc import Callable
from dataclasses import dataclass
from datetime import datetime, timedelta
from email.header import decode_header, make_header
from typing import Any
from urllib.error import HTTPError

from . import calendar, connectors, events, machine, msauth, paths, secrets, store


@dataclass(frozen=True)
class Message:
    id: str
    sender: str
    subject: str
    received: str
    account: str


PAGE_SIZE = 100
PAGE_LIMIT = 5
IMAP_LIMIT = 200
LEGACY_OUTLOOK_REF = "keychain:careerbrew.graph"


@dataclass(frozen=True)
class MailboxRead:
    messages: list[Message]
    cut_at: int | None = None


@dataclass(frozen=True)
class Scan:
    messages: list[Message]
    account_count: int
    errors: list[str]
    cuts: list[str]


def accounts() -> list[dict[str, Any]]:
    accs = list((store.read_yaml(paths.data_root() / "mail.yaml", {}) or {}).get("accounts", []))
    outlook = connectors.graph_sources("mail")
    have = {a.get("token") for a in accs if a.get("kind") == "graph"}
    # The old setup and device sign-in each reserve one Outlook slot.
    device_by_api = {src["api"].rstrip("/"): src for src in outlook if src.get("auth") == "device" and src["token"] == f"keychain:{msauth.REFRESH_SERVICE}"}
    configured = []
    for acc in accs:
        device = None
        if acc.get("kind") == "graph" and acc.get("token") == LEGACY_OUTLOOK_REF and acc.get("auth") != "device":
            device = device_by_api.get(str(acc.get("api", connectors.GRAPH_API)).rstrip("/"))
        if device is None:
            configured.append(acc)
        elif device["token"] not in have:
            configured.append({**acc, **device, "name": acc.get("name", "graph"), "machine": acc.get("machine", "personal")})
            have.add(device["token"])
    configured.extend(g for g in outlook if g["token"] not in have)
    if machine.role() == "corporate":
        configured = [a for a in configured if a.get("machine", "personal") in ("corporate", "any")]
    return configured


def _since(days: int) -> datetime:
    return calendar.now_utc() - timedelta(days=days)


def graph(acc: dict[str, Any], days: int) -> MailboxRead:
    tok = msauth.bearer(acc)
    since = _since(days).strftime("%Y-%m-%dT%H:%M:%SZ")
    api = acc.get("api", connectors.GRAPH_API).rstrip("/")
    url = f"{api}/me/mailFolders/inbox/messages?$select=id,internetMessageId,from,subject,receivedDateTime&$top={PAGE_SIZE}&$orderby=receivedDateTime%20desc&$filter=receivedDateTime%20ge%20{since}"
    headers = {"Authorization": f"Bearer {tok}"}
    messages = []
    for page in range(PAGE_LIMIT):
        data = connectors.http_json(url, headers)
        messages.extend(
            Message(m.get("internetMessageId") or m["id"], (((m.get("from") or {}).get("emailAddress") or {}).get("address") or "").lower(), m.get("subject") or "", m.get("receivedDateTime") or "", acc.get("name", "graph"))
            for m in data["value"]
        )
        next_url = data.get("@odata.nextLink")
        if not next_url:
            return MailboxRead(messages)
        if page == PAGE_LIMIT - 1:
            break
        if connectors._origin(next_url) != connectors._origin(api):
            raise RuntimeError("Mail page points to another origin")
        url = next_url
    return MailboxRead(messages, cut_at=len(messages))


def jmap(acc: dict[str, Any], days: int) -> MailboxRead:
    tok = secrets.resolve(acc["token"])
    hdr = {"Authorization": f"Bearer {tok}"}
    session = connectors.http_json(acc.get("session_url", "https://api.fastmail.com/jmap/session"), hdr)
    account_id = session["primaryAccounts"]["urn:ietf:params:jmap:mail"]
    api_url = session["apiUrl"]
    using = ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"]
    query = {"using": using, "methodCalls": [["Mailbox/query", {"accountId": account_id, "filter": {"role": "inbox"}}, "0"]]}
    boxes = connectors.http_json(api_url, hdr, body=query)
    ids = next((r[1]["ids"] for r in boxes["methodResponses"] if r[0] == "Mailbox/query"), [])
    if len(ids) != 1:
        raise RuntimeError("Cannot identify the inbox")
    since = _since(days).strftime("%Y-%m-%dT%H:%M:%SZ")
    messages = []
    position = 0
    for _ in range(PAGE_LIMIT):
        req = {
            "using": using,
            "methodCalls": [
                ["Email/query", {"accountId": account_id, "filter": {"inMailbox": ids[0], "after": since}, "sort": [{"property": "receivedAt", "isAscending": False}], "limit": PAGE_SIZE, "position": position, "calculateTotal": True}, "0"],
                ["Email/get", {"accountId": account_id, "#ids": {"resultOf": "0", "name": "Email/query", "path": "/ids"}, "properties": ["id", "messageId", "from", "subject", "receivedAt"]}, "1"],
            ],
        }
        response = {name: args for name, args, _ in connectors.http_json(api_url, hdr, body=req)["methodResponses"]}
        if "Email/query" not in response or "Email/get" not in response:
            raise RuntimeError("Inbox read failed")
        queried, got = response["Email/query"], response["Email/get"]
        page_ids = queried["ids"]
        rows = got["list"]
        if queried.get("position", position) != position or set(page_ids) != {row["id"] for row in rows}:
            raise RuntimeError("Inbox changed during read")
        messages.extend(Message((m.get("messageId") or [m["id"]])[0], ((m.get("from") or [{}])[0].get("email") or "").lower(), m.get("subject") or "", m.get("receivedAt") or "", acc.get("name", "jmap")) for m in rows)
        position += len(page_ids)
        total = queried.get("total")
        if total is not None:
            if position >= total:
                return MailboxRead(messages)
            if not page_ids:
                raise RuntimeError("Inbox page made no progress")
        elif len(page_ids) < queried.get("limit", PAGE_SIZE):
            return MailboxRead(messages)
    return MailboxRead(messages, cut_at=len(messages))


ImapFactory = Callable[[str, int], Any]


def _decode(value: str) -> str:
    try:
        return str(make_header(decode_header(value)))
    except (ValueError, LookupError):
        return value


def imap(acc: dict[str, Any], days: int, factory: ImapFactory | None = None) -> MailboxRead:
    """Read-only (EXAMINE) envelope fetch; works with Proton Mail Bridge and any IMAP server."""
    host, port = acc.get("host", "127.0.0.1"), int(acc.get("port", 1143))
    connectors.check_host(host)
    user, password = secrets.resolve(acc["user"]), secrets.resolve(acc["password"])
    conn = (factory or imaplib.IMAP4)(host, port)
    try:
        if acc.get("starttls", True):
            ctx = ssl.create_default_context()
            if host in ("127.0.0.1", "localhost"):
                ctx.check_hostname = False  # Bridge uses a self-signed cert on localhost only
                ctx.verify_mode = ssl.CERT_NONE
            conn.starttls(ssl_context=ctx)
        conn.login(user, password)
        conn.select(acc.get("mailbox", "INBOX"), readonly=True)
        since = _since(days).strftime("%d-%b-%Y")
        _typ, data = conn.search(None, f"(SINCE {since})")
        ids = (data[0] or b"").split()
        out = []
        for raw_num in ids[-IMAP_LIMIT:]:
            num = raw_num.decode()
            _t, parts = conn.fetch(num, "(BODY.PEEK[HEADER.FIELDS (MESSAGE-ID FROM SUBJECT DATE)])")
            raw = b"".join(p[1] for p in parts if isinstance(p, tuple)).decode("utf-8", "replace")
            hdr = email.message_from_string(raw)
            sender = email.utils.parseaddr(hdr.get("From", ""))[1].lower()
            out.append(Message(hdr.get("Message-ID", num), sender, _decode(hdr.get("Subject", "")), hdr.get("Date", ""), acc.get("name", "imap")))
        return MailboxRead(out, cut_at=IMAP_LIMIT if len(ids) > IMAP_LIMIT else None)
    finally:
        try:
            conn.logout()
        except (OSError, imaplib.IMAP4.error):
            pass


READERS = {"graph": graph, "jmap": jmap, "imap": imap}

INTERVIEW = re.compile(r"\b(interview(?:s|ing)?|phone screen|onsite|on-site|technical screen|recruiter (?:call|screen|chat)|(?:job|employment) offer|offer letter|coding challenge|take[- ]home|assessment)\b", re.IGNORECASE)


def fetch(days: int = 7) -> Scan:
    out: list[Message] = []
    errors: list[str] = []
    cuts: list[str] = []
    configured = accounts()
    for acc in configured:
        name = acc.get("name", acc.get("kind"))
        try:
            own = {address.lower() for address in acc.get("me", [])}
            result = READERS[acc["kind"]](acc, days)
            out.extend(m for m in result.messages if m.sender not in own)
            if result.cut_at is not None:
                cuts.append(f"{name} (cut at {result.cut_at})")
        except (OSError, KeyError, ValueError, RuntimeError, imaplib.IMAP4.error) as exc:
            detail = type(exc).__name__
            if isinstance(exc, HTTPError) and exc.code == 401 and acc.get("kind") == "graph" and acc.get("auth") != "device":
                detail = "Graph rejected the static token (HTTP 401). Fix: run `careerbrew connect outlook`"
            errors.append(f"{name}: {detail}")
            events.emit("mail.error", source_kind=str(acc.get("kind")), error=type(exc).__name__)
    events.emit("mail.fetch", status="partial" if errors or cuts else "ok", messages=len(out))
    return Scan(out, len(configured), errors, cuts)


# LinkedIn's own senders: its job alerts and its application notices stay apart from interview mail.
ALERT_SENDERS = {"jobalerts-noreply@linkedin.com"}
APPLICATION_SENDERS = {"jobs-noreply@linkedin.com"}


def classify(msgs: list[Message]) -> dict[str, list[Message]]:
    out: dict[str, list[Message]] = {"linkedin_alert": [], "linkedin_application": [], "interview": [], "other": []}
    for m in msgs:
        if m.sender in ALERT_SENDERS:
            out["linkedin_alert"].append(m)
        elif m.sender in APPLICATION_SENDERS:
            out["linkedin_application"].append(m)
        elif INTERVIEW.search(m.subject):
            out["interview"].append(m)
        else:
            out["other"].append(m)
    return out


def save_interviews(messages: list[Message]) -> None:
    """Manual scans and the watcher share one inbox per data root."""
    if messages:
        rows = [{"id": m.id, "sender_domain": m.sender.split("@")[-1], "subject": m.subject, "received": m.received} for m in messages]
        store.upsert_jsonl(paths.sub("jobs", "inbox.jsonl"), rows, ("sender_domain", "subject", "received"))
