"""The main session's day page (US-115): what was done today and what each session is working on.

careerbrew cannot read the desktop app, so the host (the main agent session) pipes one JSON document on stdin:
`{"sessions": [...], "merged": [...], "decisions": [...]}`. `parse` checks it strictly: an unknown key, a wrong type,
or a string past its limit is an error, and nothing is stored. `build` merges it with careerbrew's own session
records (`sessions.listing()`, by id): careerbrew's `attention` wins, a host `running: true` lifts a session to
working unless an ask is open, and a host-only session is working when running, else soon.

Every host string is business text: it reaches the run page's tables only (`report.Table`), never the summary JSON
or an event. The page's artifact URL (the /work indie main session publishes the page and updates one URL all day) is
kept per day in `<data root>/day/sessions-page-<day>.json`, encrypted like every data record.
"""

from __future__ import annotations

import json
import re
from typing import Any

from .. import paths, store

MAX_INPUT = 1_000_000
MAX_ROWS = 200
ORDER = ("now", "soon", "working", "done")
CI = ("", "none", "pending", "pass", "fail")
KINDS = ("feat", "fix", "perf")
ID_RE = re.compile(r"^[A-Za-z0-9._:-]{1,80}$")
URL_RE = re.compile(r"^https://[^\s<>\"']{1,490}$")
SESSION = {"id": 80, "title": 120, "cwd": 300, "branch": 200, "pr": 300, "ci": 10, "running": 0, "last": 300, "waits": 200, "deadline": 40}
MERGED = {"repo": 100, "number": 0, "url": 300, "kind": 10}


class PageInputError(ValueError):
    """The host document breaks the contract; the message names the field, never its value."""


def _text(where: str, v: Any, limit: int) -> str:
    if not isinstance(v, str):
        raise PageInputError(f"{where}: must be a string")
    if len(v) > limit:
        raise PageInputError(f"{where}: longer than {limit} characters")
    if any(c in v for c in "\r\n\x00"):
        raise PageInputError(f"{where}: must be one line")
    return v


def _url(where: str, v: str) -> str:
    if v and not URL_RE.match(v):
        raise PageInputError(f"{where}: must be an https:// link")
    return v


def _obj(where: str, v: Any, allowed: dict[str, int], required: tuple[str, ...]) -> dict[str, Any]:
    if not isinstance(v, dict):
        raise PageInputError(f"{where}: must be an object")
    extra = sorted(set(v) - set(allowed))
    if extra:
        raise PageInputError(f"{where}: unknown key {extra[0][:40]!r}")
    missing = [k for k in required if k not in v]
    if missing:
        raise PageInputError(f"{where}: missing {missing[0]!r}")
    return v


def _list(where: str, v: Any) -> list[Any]:
    if not isinstance(v, list):
        raise PageInputError(f"{where}: must be a list")
    if len(v) > MAX_ROWS:
        raise PageInputError(f"{where}: more than {MAX_ROWS} entries")
    return v


def parse(text: str) -> dict[str, Any]:
    """The host document, checked: every key known, every value of its type and length. Raises PageInputError."""
    if len(text) > MAX_INPUT:
        raise PageInputError(f"input: larger than {MAX_INPUT} characters")
    try:
        doc = json.loads(text)
    except ValueError:
        raise PageInputError("input: not valid JSON") from None
    doc = _obj("input", doc, {"sessions": 0, "merged": 0, "decisions": 0, "messages": 0}, ("sessions",))
    out: dict[str, Any] = {"sessions": [], "merged": [], "decisions": []}
    seen: set[str] = set()
    for n, s in enumerate(_list("sessions", doc["sessions"])):
        w = f"sessions[{n}]"
        s = _obj(w, s, SESSION, ("id", "title"))
        row: dict[str, Any] = {}
        for k, limit in SESSION.items():
            if k == "running":
                v = s.get(k, False)
                if not isinstance(v, bool):
                    raise PageInputError(f"{w}.running: must be true or false")
                row[k] = v
            else:
                row[k] = _text(f"{w}.{k}", s.get(k, ""), limit)
        if not ID_RE.match(row["id"]):
            raise PageInputError(f"{w}.id: use letters, digits, and . _ : - (at most 80)")
        if row["id"] in seen:
            raise PageInputError(f"{w}.id: listed twice")
        seen.add(row["id"])
        if not row["title"].strip():
            raise PageInputError(f"{w}.title: empty")
        if row["ci"] not in CI:
            raise PageInputError(f"{w}.ci: one of {', '.join(c for c in CI if c)}")
        _url(f"{w}.pr", row["pr"])
        out["sessions"].append(row)
    for n, m in enumerate(_list("merged", doc.get("merged", []))):
        w = f"merged[{n}]"
        m = _obj(w, m, MERGED, tuple(MERGED))
        num = m["number"]
        if not isinstance(num, int) or isinstance(num, bool) or not 0 < num < 10**9:
            raise PageInputError(f"{w}.number: must be a positive whole number")
        row = {"repo": _text(f"{w}.repo", m["repo"], MERGED["repo"]), "number": num, "url": _url(f"{w}.url", _text(f"{w}.url", m["url"], MERGED["url"])), "kind": _text(f"{w}.kind", m["kind"], MERGED["kind"])}
        if row["kind"] not in KINDS:
            raise PageInputError(f"{w}.kind: one of {', '.join(KINDS)}")
        if not row["repo"].strip():
            raise PageInputError(f"{w}.repo: empty")
        out["merged"].append(row)
    for n, d in enumerate(_list("decisions", doc.get("decisions", []))):
        d = _text(f"decisions[{n}]", d, 300)
        if not d.strip():
            raise PageInputError(f"decisions[{n}]: empty")
        out["decisions"].append(d)
    if "messages" in doc:
        out["messages"] = []
        fields = {"from": 80, "to": 80, "sent": 40, "read": 40}
        for n, m in enumerate(_list("messages", doc["messages"])):
            w = f"messages[{n}]"
            m = _obj(w, m, fields, ("from", "to", "sent"))
            row = {k: _text(f"{w}.{k}", m.get(k, ""), limit) for k, limit in fields.items()}
            if not ID_RE.fullmatch(row["from"]) or not ID_RE.fullmatch(row["to"]) or not row["sent"].strip():
                raise PageInputError(f"{w}: needs sender and recipient session ids and a sent time")
            out["messages"].append(row)
    return out


def _repo(cwd: str) -> str:
    return cwd.rstrip("/").rsplit("/", 1)[-1] if cwd else ""


def build(host: dict[str, Any], rows: list[dict[str, Any]], open_q: list[dict[str, Any]]) -> dict[str, Any]:
    """The page model: sessions sorted by attention (now, soon, working, done), every open ask, and what merged.

    `rows` are careerbrew's `sessions.listing()` rows, `open_q` its open question records."""
    from . import sessions

    mine = {r["id"]: r for r in rows}
    asks_by_step: dict[str, list[dict[str, Any]]] = {}
    for q in open_q:
        asks_by_step.setdefault(str(q.get("step", "")), []).append(q)
    out = []
    for h in host["sessions"]:
        r = mine.pop(h["id"], None)
        asks = asks_by_step.get(sessions.step_of(h["id"]), [])
        if r is not None:
            att = r["attention"]
            if h["running"] and att != "now":
                att = "working"
            doing = h["last"] or r.get("handoff", "") or r["activity"].get("title", "")
        else:
            att = "now" if asks else ("working" if h["running"] else "soon")
            doing = h["last"]
        out.append({**h, "attention": att, "doing": doing, "ask": asks[0].get("text", "") if asks else "", "asks": len(asks), "source": "both" if r else "host"})
    for r in mine.values():  # careerbrew knows it, the host did not list it
        asks = asks_by_step.get(sessions.step_of(r["id"]), [])
        out.append(
            {
                "id": r["id"],
                "title": r["project"],
                "cwd": "",
                "branch": "",
                "pr": r.get("handoff_link", ""),
                "ci": "",
                "running": r["activity"].get("status") == "running",
                "last": "",
                "waits": "",
                "deadline": "",
                "attention": r["attention"],
                "doing": r.get("handoff", "") or r["activity"].get("title", ""),
                "ask": asks[0].get("text", "") if asks else "",
                "asks": len(asks),
                "source": "careerbrew",
            }
        )
    out.sort(key=lambda s: (ORDER.index(s["attention"]), s["title"].lower(), s["id"]))
    counts = {k: sum(1 for s in out if s["attention"] == k) for k in ORDER}
    return {"sessions": out, "asks": list(open_q), "merged": host["merged"], "decisions": host["decisions"], "counts": counts, "messages": host.get("messages", [])}


# ---------- the day's artifact URL ----------


def url_path(day: str):
    return paths.sub("day", f"sessions-page-{day}.json")


def save_url(day: str, url: str) -> None:
    if not URL_RE.match(url):
        raise PageInputError("artifact URL: must be an https:// link without spaces")
    store.write_json(url_path(day), {"artifact_url": url})


def read_url(day: str) -> str:
    p = url_path(day)
    got = store.read_json(p, {}) if p.exists() else {}
    url = got.get("artifact_url", "") if isinstance(got, dict) else ""
    return url if isinstance(url, str) and URL_RE.match(url) else ""
