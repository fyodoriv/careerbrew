"""A durable store of judged proofs of work (US-129, issue #647).

One record per proof: the claim, its day or window, project, status, the owner's role, co-owners, a metric with its
scope, and every source behind it (URL, fetch time, a raw snapshot), plus the judge verdict and round. LinkedIn
updates, monthly updates, status updates and promotion cases read from here, so nothing is collected or judged twice.

Owner and lifecycle: every function reads and writes files under `<data root>/work/proofs/`; nothing is kept in
process memory between calls. `records.jsonl` holds the records and `snapshots/<sha256>.txt` holds each raw source
once (content-addressed). Both are encrypted at rest through `store`. Writers hold the file lock
`.records.jsonl.lock` from read to write; readers take no lock.

Nothing is deleted: a re-save merges sources and keeps the newest verdict, a correction keeps the old value, the
reason and the time in the record's `history`, and a retired record stays in the file and readers skip it.

Privacy: a record is business text. Errors and events name fields, ids and counts, never a claim, a project or a URL.
"""

from __future__ import annotations

import fcntl
import hashlib
import json
import re
from collections.abc import Iterator
from contextlib import contextmanager
from datetime import UTC, date, datetime, timedelta
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit, urlunsplit

import yaml

from .. import calendar, events, paths, privacy, store, vault

STORY = "US-129"
STATUSES = ("shipped", "merged", "in-review", "draft", "poc", "research", "closed", "open")
ROLES = ("led", "co-led", "executed")
VERDICTS = ("pass", "fail", "unjudged")
VIEWS = ("promo", "monthly", "linkedin")
FIELDS = ("claim", "when", "project", "status", "role", "co-owners", "metric", "metric-scope")
PUBLIC_STATUSES = ("shipped", "merged")  # the only statuses the LinkedIn view shows
MAX_CLAIM = 2000
MAX_SNAPSHOT = 2_000_000
_STATUS_ALIASES = {"proof-of-concept": "poc", "review": "in-review", "in-progress": "draft"}
_DAY = re.compile(r"^\d{4}-\d{2}-\d{2}$")
_MONTH = re.compile(r"^\d{4}-(0[1-9]|1[0-2])$")
_INDEX_NAMES = ("index.json", "index.yaml", "index.yml", "index.jsonl")
_LIST_KEYS = ("proofs", "claims", "entries", "items")
_TEXT_KEYS = ("snapshot", "content", "raw", "text", "body")
_FETCH_KEYS = ("fetched_at", "fetched", "fetch_time")


class ProofError(ValueError):
    """A refusal that names a field, an id or a file kind; never the business text."""


def _dir() -> Path:
    return paths.data_root() / "work" / "proofs"  # made by the first write, so a read creates nothing


def _records_path() -> Path:
    return _dir() / "records.jsonl"


def load() -> list[dict[str, Any]]:
    """Every record, retired ones included, in first-saved order."""
    return store.read_jsonl(_records_path())


@contextmanager
def _locked() -> Iterator[list[dict[str, Any]]]:
    """Hold the records lock from read to write: yields the records and saves the list on a clean exit."""
    path = _records_path()
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.with_name(f".{path.name}.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        rows = store.read_jsonl(path)
        before = json.dumps(rows, sort_keys=True, default=str)
        yield rows
        if json.dumps(rows, sort_keys=True, default=str) != before:
            store.write_jsonl(path, rows)


def _stamp() -> str:
    return calendar.now_utc().isoformat(timespec="seconds")


def _time(text: str) -> datetime:
    """A stored ISO time as an aware datetime, so two stamps with different offsets compare by instant."""
    try:
        got = datetime.fromisoformat(text.replace("Z", "+00:00"))
    except ValueError:
        return datetime.min.replace(tzinfo=UTC)
    return got if got.tzinfo else got.replace(tzinfo=UTC)


# ---------- normalizing one proof ----------
def _token(value: Any) -> str:
    return re.sub(r"[\s_]+", "-", str(value or "").strip().lower())


def _status(value: Any) -> str:
    token = _token(value)
    token = _STATUS_ALIASES.get(token, token)
    if token and token not in STATUSES:
        raise ProofError(f"status is one of: {', '.join(STATUSES)}")
    return token


def _role(value: Any) -> str:
    token = _token(value)
    if token and token not in ROLES:
        raise ProofError(f"role is one of: {', '.join(ROLES)}")
    return token


def _verdict(value: Any) -> str:
    token = _token(value)
    if token not in VERDICTS:
        raise ProofError(f"verdict is one of: {', '.join(VERDICTS)}")
    return token


def _day(value: Any) -> str:
    text = value.isoformat()[:10] if isinstance(value, date | datetime) else str(value or "").strip()
    try:
        if not _DAY.match(text):
            raise ValueError
        date.fromisoformat(text)
    except ValueError:
        raise ProofError("a day is written YYYY-MM-DD") from None
    return text


def month_bounds(month: str) -> tuple[str, str]:
    """The first and last day of `YYYY-MM`."""
    if not _MONTH.match(month or ""):
        raise ProofError("a month is written YYYY-MM")
    first = date(int(month[:4]), int(month[5:7]), 1)
    last = (first.replace(day=28) + timedelta(days=4)).replace(day=1) - timedelta(days=1)
    return first.isoformat(), last.isoformat()


def _when(value: Any) -> tuple[str, str]:
    """(start, end) from a day, a month, `start..end`, a pair, or `{start, end}`; ("", "") when nothing is given."""
    if value is None or value == "" or value == []:
        return "", ""
    if isinstance(value, dict):
        value = [value.get("start"), value.get("end")]
    if isinstance(value, str) and ".." in value:
        value = [part.strip() for part in value.split("..", 1)]
    if isinstance(value, list | tuple):
        if len(value) != 2:
            raise ProofError("a window is two days: start and end")
        start, end = _day(value[0]), _day(value[1])
    elif isinstance(value, str) and _MONTH.match(value.strip()):
        start, end = month_bounds(value.strip())
    else:
        start = end = _day(value)
    if end < start:
        raise ProofError("a window ends on or after its start")
    return start, end


def _names(value: Any) -> list[str]:
    if value is None or value == "":
        return []
    items = value.split(",") if isinstance(value, str) else value
    if not isinstance(items, list | tuple):
        raise ProofError("co-owners is a list of names")
    seen: dict[str, None] = {}
    for item in items:
        if not isinstance(item, str):
            raise ProofError("co-owners is a list of names")
        if item.strip():
            seen[item.strip()] = None
    return list(seen)


def _fetched(value: Any) -> str:
    """A fetch time as ISO text. Epoch seconds and datetimes become UTC ISO text; text is kept when it parses."""
    if isinstance(value, bool) or value is None or value == "":
        return ""
    if isinstance(value, int | float):
        try:
            return datetime.fromtimestamp(value, UTC).isoformat(timespec="seconds")
        except (OverflowError, ValueError, OSError):
            raise ProofError("a fetch time is an ISO time, such as 2026-12-01T09:30:00+00:00") from None
    if isinstance(value, datetime):
        return value.isoformat(timespec="seconds")
    if isinstance(value, date):
        return value.isoformat()
    text = str(value).strip()
    try:
        datetime.fromisoformat(text.replace("Z", "+00:00"))
    except ValueError:
        raise ProofError("a fetch time is an ISO time, such as 2026-12-01T09:30:00+00:00") from None
    return text


def norm_url(url: str) -> str:
    """A URL in one spelling: lowercase scheme and host, no fragment, no trailing slash."""
    text = url.strip()
    try:
        parts = urlsplit(text)
    except ValueError:
        return text
    if not parts.scheme or not parts.netloc:
        return text
    return urlunsplit((parts.scheme.lower(), parts.netloc.lower(), parts.path.rstrip("/"), parts.query, ""))


def norm_claim(claim: str) -> str:
    """A claim without case, punctuation and extra spaces, so the same sentence saved twice is one record."""
    return " ".join(re.sub(r"[^\w\s]", " ", claim.lower()).split())


def key_of(claim: str, urls: list[str]) -> str:
    """The stable key: the source URL of a single-source proof, else the normalized claim."""
    return f"url:{urls[0]}" if len(urls) == 1 else f"claim:{norm_claim(claim)}"


def _claims(rec: dict[str, Any]) -> set[str]:
    """The record's claim and every claim the owner corrected away from, normalized."""
    old = [h.get("old") for h in rec.get("history", []) if h.get("kind") == "correct" and h.get("field") == "claim"]
    return {norm_claim(c) for c in [rec["claim"], *old] if isinstance(c, str)}


def _other_claim(rec: dict[str, Any], new: dict[str, Any]) -> bool:
    """True when a judged save names another claim than a judged record: two judged claims are two proofs (#672)."""
    return new["verdict"] != "unjudged" and rec["verdict"] != "unjudged" and norm_claim(new["claim"]) not in _claims(rec)


def _urls(rec: dict[str, Any]) -> set[str]:
    return {s["url"] for s in rec["sources"]}


def _id(key: str) -> str:
    return "p" + hashlib.sha256(key.encode()).hexdigest()[:10]


def _source(raw: Any) -> dict[str, Any]:
    """One source as {url, fetched_at, text}; `text` is the raw snapshot, or None when the source carries none."""
    if isinstance(raw, str):
        raw = {"url": raw}
    if not isinstance(raw, dict):
        raise ProofError("a source is a URL or {url, fetched_at, snapshot}")
    url = raw.get("url") or raw.get("source_url")
    if not isinstance(url, str) or not url.strip() or re.search(r"\s", url.strip()) or len(url) > 2000:
        raise ProofError("a source needs a url with no spaces")
    fetched = _fetched(next((raw[k] for k in _FETCH_KEYS if raw.get(k) not in (None, "")), None))
    if not fetched:
        raise ProofError("a source needs fetched_at: when its snapshot was read")
    text = next((raw[k] for k in _TEXT_KEYS if raw.get(k) is not None), None)
    if text is not None and not isinstance(text, str):
        text = json.dumps(text, sort_keys=True, default=str)
    if text is not None and len(text) > MAX_SNAPSHOT:
        raise ProofError(f"a snapshot holds at most {MAX_SNAPSHOT} characters")
    try:
        (text or "").encode("utf-8")
    except UnicodeEncodeError:
        raise ProofError("a snapshot is UTF-8 text") from None
    return {"url": norm_url(url), "fetched_at": fetched, "text": text}


def normalize(item: Any, verdict: str | None = None, round_: int | None = None) -> dict[str, Any]:
    """One input proof with checked fields. `verdict` and `round_` are defaults for an item that names none."""
    if not isinstance(item, dict):
        raise ProofError("a proof is a mapping with a claim")
    claim = item.get("claim")
    if not isinstance(claim, str) or not claim.strip():
        raise ProofError("a proof needs a claim")
    if len(claim) > MAX_CLAIM:
        raise ProofError(f"a claim holds at most {MAX_CLAIM} characters")
    start, end = _when(item.get("window") if item.get("window") not in (None, "") else item.get("date"))
    metric, scope = item.get("metric"), item.get("metric_scope") or item.get("scope")
    if isinstance(metric, dict):
        metric, scope = metric.get("value"), metric.get("scope") or scope
    metric, scope = ("" if metric is None else str(metric)).strip(), str(scope or "").strip()
    if metric and not scope:
        raise ProofError("a metric needs its scope: what it measures and for whom")
    sources: dict[str, dict[str, Any]] = {}
    raw_sources = item.get("sources")
    if raw_sources is None:  # the one-source shorthand: url, fetched_at and snapshot on the proof itself
        raw_sources = [{k: item[k] for k in ("url", *_FETCH_KEYS, *_TEXT_KEYS) if item.get(k) is not None}] if item.get("url") else []
    if not isinstance(raw_sources, list):
        raise ProofError("sources is a list")
    for raw in raw_sources:
        src = _source(raw)
        sources[src["url"]] = src
    said = _verdict(item.get("verdict") or verdict or "unjudged")
    rounds = item.get("round") if item.get("round") is not None else round_
    if isinstance(rounds, bool) or not isinstance(rounds, int | type(None)) or (rounds is not None and rounds < 0):
        raise ProofError("round is a whole number, 0 or more")
    status, role = _status(item.get("status")), _role(item.get("role"))
    if said == "pass" and not (status and role and start):
        raise ProofError("a proof with verdict pass needs a status, a role and a date or window")
    project = item.get("project")
    if project is not None and not isinstance(project, str):
        raise ProofError("project is text")
    return {
        "claim": claim.strip(),
        "start": start,
        "end": end,
        "project": (project or "").strip(),
        "status": status,
        "role": role,
        "co_owners": _names(item.get("co_owners") if item.get("co_owners") is not None else item.get("co-owners")),
        "metric": metric,
        "metric_scope": scope,
        "sources": list(sources.values()),
        "verdict": said,
        "round": rounds or 0,
        "judged_at": _fetched(item.get("judged_at")) if said != "unjudged" else "",
    }


# ---------- snapshots ----------
def _snapshot_path(sha: str) -> Path:
    return _dir() / "snapshots" / f"{sha}.txt"


def snapshot_put(text: str) -> tuple[str, bool]:
    """Store one raw source by the hash of its text. Returns (hash, True when it was new)."""
    sha = hashlib.sha256(text.encode("utf-8")).hexdigest()
    path = _snapshot_path(sha)
    if path.exists():
        return sha, False
    store.write_text(path, text)
    return sha, True


def snapshot_get(sha: str) -> str | None:
    if not re.fullmatch(r"[0-9a-f]{64}", sha or ""):
        raise ProofError("a snapshot id is 64 hex characters")
    return store.read_text(_snapshot_path(sha))


# ---------- writing ----------
_MERGED = ("claim", "start", "end", "project", "status", "role", "co_owners", "metric", "metric_scope")
_FIELD_KEYS = {"claim": ("claim",), "when": ("start", "end"), "project": ("project",), "status": ("status",), "role": ("role",), "co-owners": ("co_owners",), "metric": ("metric",), "metric-scope": ("metric_scope",)}


def _corrected(rec: dict[str, Any]) -> set[str]:
    """Record keys the owner corrected: a later save never writes over them."""
    return {key for h in rec.get("history", []) if h.get("kind") == "correct" for key in _FIELD_KEYS.get(h.get("field", ""), ())}


def _merge(rec: dict[str, Any], new: dict[str, Any], sources: list[dict[str, Any]], now: str) -> bool:
    """Fold one newer save into a stored record. Returns True when the record changed."""
    history: list[dict[str, Any]] = []
    pinned = _corrected(rec)
    judged = new["judged_at"] or now
    newer = new["verdict"] != "unjudged" and (rec["verdict"] == "unjudged" or _time(judged) >= _time(rec.get("judged_at", "")))
    # A raw row or an older judgment adds sources only: it never rewrites what a judge passed.
    rewrites = newer or rec["verdict"] == "unjudged"
    # A save that replaces the claim also clears the fields it left empty: they described the old claim (#672).
    reclaims = rewrites and "claim" not in pinned and norm_claim(new["claim"]) != norm_claim(rec["claim"])
    paired = {"metric", "metric_scope"} if pinned & {"metric", "metric_scope"} else set()  # a metric keeps its scope
    for key in _MERGED:
        if not rewrites or key in pinned or new[key] == rec.get(key):
            continue
        if new[key] in ("", []) and not (reclaims and key not in paired):
            continue
        history.append({"at": now, "kind": "merge", "field": key, "old": rec.get(key)})
        rec[key] = new[key]
    by_url = {s["url"]: s for s in rec["sources"]}
    for src in sources:
        old = by_url.get(src["url"])
        if old is None:
            rec["sources"].append(src)
            history.append({"at": now, "kind": "source", "field": "added"})
            by_url[src["url"]] = src
            continue
        fresh = {"fetched_at": src["fetched_at"], "snapshot": src["snapshot"] or old["snapshot"]}
        if fresh != {k: old[k] for k in fresh} and _time(src["fetched_at"]) >= _time(old["fetched_at"]):
            history.append({"at": now, "kind": "source", "field": "refetched", "old": {k: old[k] for k in fresh}})
            old.update(fresh)
    if newer and (new["verdict"], new["round"]) != (rec["verdict"], rec["round"]):
        history.append({"at": now, "kind": "verdict", "old": {"verdict": rec["verdict"], "round": rec["round"], "judged_at": rec.get("judged_at", "")}})
        rec["verdict"], rec["round"], rec["judged_at"] = new["verdict"], new["round"], judged
    if history:
        rec.setdefault("history", []).extend(history)
        rec["updated_at"] = now
    return bool(history)


def _store(items: list[dict[str, Any]], action: str, skipped: int = 0) -> dict[str, Any]:
    now = _stamp()
    out: dict[str, Any] = {"added": 0, "merged": 0, "unchanged": 0, "snapshots": 0, "retired": 0, "skipped": skipped, "ids": []}
    with _locked() as rows:
        by_id = {r["id"]: r for r in rows}
        for new in items:
            sources = []
            for src in new["sources"]:
                sha = ""
                if src["text"] is not None:
                    sha, fresh = snapshot_put(src["text"])
                    out["snapshots"] += fresh
                sources.append({"url": src["url"], "fetched_at": src["fetched_at"], "snapshot": sha})
            urls = {s["url"] for s in sources}
            key = key_of(new["claim"], [s["url"] for s in sources])
            claim = norm_claim(new["claim"])
            shared = [r for r in rows if urls & _urls(r)]
            current = [r for r in shared if norm_claim(r["claim"]) == claim]
            matches = current or [r for r in shared if claim in _claims(r)]  # a corrected claim counts only then
            rec = by_id.get(_id(key))
            if rec is not None and _other_claim(rec, new):  # another judged claim about the same one source
                key = f"{key} claim:{claim}"
                rec = by_id.get(_id(key))
            if rec is not None and urls:
                foreign = rec["sources"] and not urls & _urls(rec)  # the same words about other sources (#671)
                outranked = current and rec not in current
                unclear = key.startswith("claim:") and len(matches) > 1 and _urls(rec) != urls
                if foreign or outranked or unclear:
                    rec = None
            if rec is None:  # one more or one fewer source; of two matches, only the same sources name one
                rec = matches[0] if len(matches) == 1 else next((r for r in matches if _urls(r) == urls), None)
            if rec is None and _id(key) in by_id:  # another proof holds this key, so this one adds its URLs
                key += "".join(f" url:{u}" for u in sorted(urls))
                rec = by_id.get(_id(key))
            if rec is None:
                judged = (new["judged_at"] or now) if new["verdict"] != "unjudged" else ""
                rec = {"id": _id(key), "key": key, **{k: new[k] for k in _MERGED}, "sources": sources, "verdict": new["verdict"], "round": new["round"], "judged_at": judged}
                rec.update({"saved_at": now, "updated_at": now, "history": []})
                rows.append(rec)
                by_id[rec["id"]] = rec
                out["added"] += 1
            else:
                out["merged" if _merge(rec, new, sources, now) else "unchanged"] += 1
                out["retired"] += bool(rec.get("retired"))
            if rec["id"] not in out["ids"]:
                out["ids"].append(rec["id"])
    # The event test reads each `action` as a literal, so each action has its own call.
    if action == "import":
        events.emit("work.proofs", status="ok", action="import", added=out["added"], merged=out["merged"], unchanged=out["unchanged"], skipped=out["skipped"], snapshots=out["snapshots"])
    else:
        events.emit("work.proofs", status="ok", action="save", added=out["added"], merged=out["merged"], unchanged=out["unchanged"], skipped=out["skipped"], snapshots=out["snapshots"])
    return out


def parse(text: str) -> list[Any]:
    """The proofs in a save file: a JSON or YAML list, or a mapping with a `proofs` list."""
    try:
        data = yaml.safe_load(text)
    except (yaml.YAMLError, ValueError):  # PyYAML raises a plain ValueError for an impossible unquoted date
        raise ProofError("the file is not JSON or YAML") from None
    if isinstance(data, dict):
        data = next((data[k] for k in _LIST_KEYS if isinstance(data.get(k), list)), None)
    if not isinstance(data, list):
        raise ProofError("the file holds a list of proofs, or {proofs: [...]}")
    return data


def save(items: list[Any], verdict: str | None = None, round_: int | None = None) -> dict[str, Any]:
    """Save a judge pass's proofs. One bad proof refuses the whole save and names its place and field."""
    clean = []
    for n, item in enumerate(items, 1):
        try:
            clean.append(normalize(item, verdict, round_))
        except ProofError as e:
            raise ProofError(f"proof {n}: {e}") from None
    return _store(clean, "save")


def _one(proof_id: str, rows: list[dict[str, Any]]) -> dict[str, Any]:
    rec = next((r for r in rows if r["id"] == proof_id), None)
    if rec is None:
        raise ProofError("no proof has this id (see careerbrew work proofs list)")
    return rec


def correct(proof_id: str, field: str, value: str, reason: str) -> dict[str, Any]:
    """Change one field. The old value, the reason and the time stay in the record's history."""
    if field not in FIELDS:
        raise ProofError(f"field is one of: {', '.join(FIELDS)}")
    if not reason.strip():
        raise ProofError("a correction needs a reason")
    now = _stamp()
    with _locked() as rows:
        rec = _one(proof_id, rows)
        keys = _FIELD_KEYS[field]
        if field == "when":
            new: tuple[Any, ...] = _when(value)
            if not new[0]:
                raise ProofError("a day is written YYYY-MM-DD")
        elif field == "status":
            new = (_status(value),)
        elif field == "role":
            new = (_role(value),)
        elif field == "co-owners":
            new = (_names(value),)
        else:
            new = (value.strip(),)
        if field == "claim" and (not new[0] or len(new[0]) > MAX_CLAIM):
            raise ProofError(f"a claim holds 1 to {MAX_CLAIM} characters")
        if field == "metric" and new[0] and not rec.get("metric_scope"):
            raise ProofError("a metric needs its scope: correct metric-scope first")
        if field == "metric-scope" and not new[0] and rec.get("metric"):
            raise ProofError("a metric needs its scope: correct metric to empty first")
        if rec["verdict"] == "pass" and field in ("status", "role") and not new[0]:
            raise ProofError(f"a proof with verdict pass needs a {field}")
        old = tuple(rec.get(k) for k in keys)
        if old == new:
            return {"id": proof_id, "field": field, "changed": False, "corrections": _corrections(rec)}
        rec.update(dict(zip(keys, new, strict=True)))
        rec.setdefault("history", []).append({"at": now, "kind": "correct", "field": field, "old": old[0] if len(old) == 1 else list(old), "reason": reason.strip()})
        rec["updated_at"] = now
        done = {"id": proof_id, "field": field, "changed": True, "corrections": _corrections(rec)}
    events.emit("work.proofs", status="ok", action="correct")
    return done


def retire(proof_id: str, reason: str) -> dict[str, Any]:
    """Mark a stale proof. It stays in the file with the reason and the time; readers skip it."""
    if not reason.strip():
        raise ProofError("retiring a proof needs a reason")
    now = _stamp()
    with _locked() as rows:
        rec = _one(proof_id, rows)
        if rec.get("retired"):
            return {"id": proof_id, "changed": False}
        rec["retired"] = {"at": now, "reason": reason.strip()}
        rec.setdefault("history", []).append({"at": now, "kind": "retire", "reason": reason.strip()})
        rec["updated_at"] = now
    events.emit("work.proofs", status="ok", action="retire")
    return {"id": proof_id, "changed": True}


# ---------- importing an evidence cache ----------
def _entries(data: Any) -> list[Any]:
    """Index entries from a list, a `{proofs|claims|entries|items: [...]}` mapping, or a claim-to-files mapping."""
    if isinstance(data, list):
        return data
    if not isinstance(data, dict):
        return []
    for key in _LIST_KEYS:
        if isinstance(data.get(key), list):
            return data[key]
        if isinstance(data.get(key), dict):
            data = data[key]
            break
    out: list[Any] = []
    for claim, value in data.items():
        if isinstance(value, dict):
            out.append({"claim": claim, **value})
        elif isinstance(value, list | str):
            out.append({"claim": claim, "files": value})
        else:
            out.append(None)
    return out


def _mtime(path: Path) -> str:
    return datetime.fromtimestamp(path.stat().st_mtime, UTC).isoformat(timespec="seconds")


def _file_source(folder: Path, ref: Any, url: Any = None) -> dict[str, Any] | None:
    """One cache file as a source, or None when it is missing, outside the folder, or names no URL.

    `url` is the index entry's own URL: a plain text file that names none is that source's snapshot."""
    meta = dict(ref) if isinstance(ref, dict) else {"file": ref}
    name = meta.get("file") or meta.get("path")
    if not isinstance(name, str) or not name.strip():
        return None
    path = (folder / name).resolve()
    if not path.is_relative_to(folder.resolve()) or not path.is_file():
        return None
    try:
        text = store.read_text(path) or ""
    except (vault.VaultError, UnicodeDecodeError, OSError):
        return None
    try:
        inner = json.loads(text) if text.lstrip().startswith("{") else None
    except json.JSONDecodeError:
        inner = None
    if isinstance(inner, dict) and (inner.get("url") or inner.get("source_url")) and any(inner.get(k) is not None for k in _TEXT_KEYS):
        meta = {**inner, **{k: v for k, v in meta.items() if k not in ("file", "path")}}
    else:
        meta["snapshot"] = text
    if not (meta.get("url") or meta.get("source_url")):
        if not url:
            return None
        meta["url"] = url
    if not any(meta.get(k) not in (None, "") for k in _FETCH_KEYS):
        meta["fetched_at"] = _mtime(path)
    return meta


def _import_entry(folder: Path, entry: Any, fallback: str) -> tuple[dict[str, Any] | None, int]:
    """(one save item, sources skipped) from an index entry or a JSON line; (None, n) when the entry cannot be read."""
    if not isinstance(entry, dict):
        return None, 0
    item = dict(entry)
    sources: list[Any] = []
    lost = 0
    listed = item.pop("sources", None)
    for raw in listed if isinstance(listed, list) else []:
        if isinstance(raw, dict) and (raw.get("file") or raw.get("path")):
            got = _file_source(folder, raw)
            lost += got is None
            if got is not None:
                sources.append(got)
        else:
            sources.append(raw)
    files = item.pop("files", None)
    one = item.pop("file", None)
    files = files if files is not None else one
    for ref in [files] if isinstance(files, str | dict) else files if isinstance(files, list) else []:
        got = _file_source(folder, ref, item.get("url"))
        lost += got is None
        if got is not None:
            sources.append(got)
    if not sources and item.get("url"):
        sources.append({k: item[k] for k in ("url", *_FETCH_KEYS, *_TEXT_KEYS) if item.get(k) is not None})
    for src in sources:
        if isinstance(src, dict) and not any(src.get(k) not in (None, "") for k in _FETCH_KEYS):
            src["fetched_at"] = fallback
    for k in ("url", *_FETCH_KEYS, *_TEXT_KEYS):
        item.pop(k, None)
    item["sources"] = [{"url": s, "fetched_at": fallback} if isinstance(s, str) else s for s in sources]
    return item, lost


def import_cache(folder: Path, verdict: str | None = None, round_: int | None = None) -> dict[str, Any]:
    """Read an evidence cache folder into the store: an index (`index.json`, `.yaml`, `.jsonl`) that maps each
    claim to its source files, and every other `*.jsonl` file with one proof per line. An entry or a source that
    cannot be read is skipped and counted; the folder itself is never changed. `verdict` is the default for an
    entry that names none; an entry that cannot hold it (a raw row with no role or date) is stored as unjudged."""
    folder = folder.expanduser()
    if not folder.is_dir():
        raise ProofError("the evidence cache folder does not exist")
    entries: list[tuple[Any, str]] = []
    skipped = 0
    seen = 0
    for path in [folder / n for n in _INDEX_NAMES if (folder / n).is_file()][:1] + sorted(p for p in folder.glob("*.jsonl") if p.name != "index.jsonl" and p.is_file()):
        seen += 1
        try:
            text = store.read_text(path) or ""
            if path.suffix == ".jsonl":
                found: list[Any] = []
                for line in text.splitlines():
                    if line.strip():
                        try:
                            found.append(json.loads(line))
                        except json.JSONDecodeError:
                            found.append(None)
            else:
                found = _entries(yaml.safe_load(text))
        except (vault.VaultError, OSError, yaml.YAMLError, ValueError):  # ValueError: bad UTF-8, or an impossible YAML date
            skipped += 1
            continue
        entries += [(e, _mtime(path)) for e in found]
    if not seen:
        raise ProofError("the folder has no index file (index.json, index.yaml or index.jsonl) and no *.jsonl file")
    clean = []
    for entry, fallback in entries:
        item, lost = _import_entry(folder, entry, fallback)
        skipped += lost
        if item is None:
            skipped += 1
            continue
        try:
            clean.append(normalize(item, verdict, round_))
        except ProofError:
            # A raw row (no role, no date) cannot hold the default verdict pass: keep it as unjudged, never lose it.
            try:
                clean.append(normalize({**item, "verdict": item.get("verdict") or "unjudged"}, None, round_))
            except ProofError:
                skipped += 1
    return _store(clean, "import", skipped)


# ---------- reading ----------
def _corrections(rec: dict[str, Any]) -> int:
    return sum(1 for h in rec.get("history", []) if h.get("kind") == "correct")


def public(rec: dict[str, Any]) -> dict[str, Any]:
    """The content-free view of a record: its id, enums, month and counts. No claim, project, name or URL."""
    return {
        "id": rec["id"],
        "month": rec["start"][:7],
        "status": rec["status"],
        "role": rec["role"],
        "verdict": rec["verdict"],
        "round": rec["round"],
        "sources": len(rec["sources"]),
        "snapshots": sum(1 for s in rec["sources"] if s.get("snapshot")),
        "metric": bool(rec.get("metric")),
        "corrections": _corrections(rec),
        "retired": bool(rec.get("retired")),
    }


def in_month(rec: dict[str, Any], month: str) -> bool:
    first, last = month_bounds(month)
    return bool(rec["start"]) and rec["start"] <= last and rec["end"] >= first


def query(month: str | None = None, project: str | None = None, role: str | None = None, status: str | None = None, verdict: str | None = None, retired: bool = False) -> list[dict[str, Any]]:
    """Records that match every given filter, oldest first. A retired record shows only with `retired`."""
    if month:
        month_bounds(month)
    want_role, want_status, want_verdict = _role(role), _status(status), _verdict(verdict) if verdict else ""
    rows = []
    for rec in load():
        if bool(rec.get("retired")) and not retired:
            continue
        if month and not in_month(rec, month):
            continue
        if project and rec["project"].strip().lower() != project.strip().lower():
            continue
        if (want_role and rec["role"] != want_role) or (want_status and rec["status"] != want_status) or (want_verdict and rec["verdict"] != want_verdict):
            continue
        rows.append(rec)
    return sorted(rows, key=lambda r: (r["start"] or "9999", r["id"]))


def view(name: str, month: str | None = None) -> dict[str, Any]:
    """A use view over judged proofs only (verdict pass, not retired).

    promo: grouped by role, led first. monthly: grouped by project. linkedin: shipped or merged only, each row
    flagged for the privacy scan, with the count of sensitive terms found in its text."""
    if name not in VIEWS:
        raise ProofError(f"view is one of: {', '.join(VIEWS)}")
    rows = query(month=month, verdict="pass")
    groups: dict[str, list[dict[str, Any]]] = {}
    if name == "promo":
        groups = {r: [x for x in rows if x["role"] == r] for r in ROLES}
    elif name == "monthly":
        for rec in sorted(rows, key=lambda r: (r["project"].lower(), r["start"], r["id"])):
            groups.setdefault(rec["project"] or "(no project)", []).append(rec)
    else:
        terms = privacy.sensitive_terms()
        flagged = []
        for rec in rows:
            if rec["status"] in PUBLIC_STATUSES:
                text = "\n".join([rec["claim"], rec["project"], rec["metric"], rec["metric_scope"], *rec["co_owners"]])
                flagged.append({**rec, "privacy_scan": "required", "findings": len(privacy.find_leaks(text, terms))})
        groups = {"public": flagged}
    shown = [{"name": g, "rows": rs} for g, rs in groups.items() if rs]
    count = sum(len(g["rows"]) for g in shown)
    events.emit("work.proofs", status="ok", action="view", count=count)
    return {"view": name, "month": month or "", "groups": shown, "count": count}
