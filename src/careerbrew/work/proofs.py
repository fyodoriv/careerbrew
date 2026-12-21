"""A private proof pack (US-118): accomplishments, their proof links, and a suggested LinkedIn profile.

Rows come from the evidence log and from every installed plugin that `provides: {proofs: <files>}`.
A plugin proof file is YAML: `proofs: [{title, impact, at, tags, metric, ticket, links}]`, where each
link is a URL or `{url, public: true}`. Plugins stay declarative: careerbrew only reads the file.

Owner decision: public facts only. The pack keeps numbers, role titles and public product names. When a
plugin policy sets `public_metrics: false`, it keeps no number at all: no `metric`, no digit or number
word in a row's text, the role, or the suggestion (#787). It
drops internal project names (sensitive terms, the plugins' own terms included), ticket keys, internal
URLs and private repo names, and shows each dropped item as "held back: internal" with no text.
A link is public only when it is an https link on a public code host and its `owner/repo` is listed in
`public_repos` in profile.yaml, or the plugin marks it `public: true`; a final leak check runs on it either way.
The page is private (`out/reports/`); the summary and stdout hold counts only.
"""

from __future__ import annotations

import re
from datetime import date, datetime
from typing import Any
from urllib.parse import urlparse

import yaml

from .. import paths, plugins, privacy, store
from . import evidence, linkedin

HELD = "held back: internal"
PUBLIC_HOSTS = ("github.com", "gitlab.com")
MAX_ROWS = 40


def _public_repos() -> set[str]:
    profile = store.read_yaml(paths.data_root() / "profile.yaml", {}) or {}
    repos = profile.get("public_repos") if isinstance(profile, dict) else None
    return {r.strip().lower() for r in repos if isinstance(r, str) and r.strip()} if isinstance(repos, list) else set()


def _approved_words() -> set[str]:
    """Words the owner marked public in profile.yaml (`approved_words`): they never hold a row back as a suspect."""
    profile = store.read_yaml(paths.data_root() / "profile.yaml", {}) or {}
    words = profile.get("approved_words") if isinstance(profile, dict) else None
    return {w.strip() for w in words if isinstance(w, str) and w.strip()} if isinstance(words, list) else set()


def _plugin_rows() -> tuple[list[dict[str, Any]], int]:
    """Rows from each plugin's proofs files; a file that is not `proofs: [...]` counts as skipped."""
    rows: list[dict[str, Any]] = []
    skipped = 0
    for origin, path in plugins.resources("proofs"):
        try:
            data = store.read_yaml(path, {}) or {}
        except (ValueError, OSError, yaml.YAMLError):  # invalid YAML is skipped and counted, never a traceback
            skipped += 1
            continue
        items = data.get("proofs") if isinstance(data, dict) else None
        if not isinstance(items, list):
            skipped += 1
            continue
        for it in items:
            row = _normal(it)
            if row is None:
                skipped += 1
            else:
                rows.append({**row, "origin": origin})
    return rows, skipped


def _normal(it: Any) -> dict[str, Any] | None:
    """One plugin row with the types ranking needs, or None when a field has a type that cannot be read.

    YAML reads `at: 2026-09-01` as a date and `impact: 40` as a number, so they become text; an empty `tags:`
    becomes no tags, and a tag that is not text is dropped."""
    if not isinstance(it, dict) or not isinstance(it.get("title"), str):
        return None
    row = dict(it)
    at = row.get("at")
    if isinstance(at, datetime | date):
        row["at"] = at.isoformat()
    elif at is None:
        row.pop("at", None)
    elif not isinstance(at, str):
        return None
    impact = row.get("impact")
    if isinstance(impact, bool) or not isinstance(impact, str | int | float | type(None)):
        return None
    if impact is None:
        row.pop("impact", None)
    else:
        row["impact"] = str(impact)
    tags = row.get("tags")
    if tags is None:
        row["tags"] = []
    elif isinstance(tags, str):
        row["tags"] = [tags]
    elif isinstance(tags, list):
        row["tags"] = [t for t in tags if isinstance(t, str)]
    else:
        return None
    return row


def _links(row: dict[str, Any]) -> list[tuple[str, bool]]:
    """(url, marked public) for each proof link a row carries."""
    out: list[tuple[str, bool]] = []
    if isinstance(row.get("url"), str):
        out.append((row["url"], False))
    links = row.get("links")
    for link in links if isinstance(links, list) else []:
        if isinstance(link, str):
            out.append((link, False))
        elif isinstance(link, dict) and isinstance(link.get("url"), str):
            out.append((link["url"], link.get("public") is True))
    return out


def _public_link(url: str, marked: bool, public_repos: set[str], terms: list[str]) -> bool:
    try:
        parsed = urlparse(url)
        host = (parsed.hostname or "").lower()
    except ValueError:  # a malformed link (`https://[bad/x`) is held back, never a crash
        return False
    if parsed.scheme != "https" or host not in PUBLIC_HOSTS:
        return False
    parts = [p for p in parsed.path.split("/") if p]
    if len(parts) < 2:
        return False
    if not marked and f"{parts[0]}/{parts[1]}".lower() not in public_repos:
        return False
    return not privacy.find_leaks(url, terms)


def _tickets(row: dict[str, Any]) -> int:
    found = {key.strip(": ") for key in linkedin._TICKET.findall(str(row.get("title", "")))}
    if row.get("ticket"):
        found.add(str(row["ticket"]).strip())
    return len(found)


def _metric(row: dict[str, Any], terms: list[str]) -> str:
    """The numbers a row states (its `metric`, else the numbers in its title and impact), or "" when none survive."""
    said = f"{row.get('title') or ''} {row.get('impact') or ''}"
    text = str(row.get("metric") or "") or "; ".join(m.group(0) for m in linkedin._NUM.finditer(linkedin._TICKET.sub("", said)))
    clean = privacy.scrub_public(text, terms) if text else ""
    return clean if clean and linkedin._NUM.search(clean) and not privacy.find_leaks(clean, terms) else ""


def _tags(row: dict[str, Any]) -> list[str]:
    """careerbrew's own tag words only: a plugin's free-form tag may be an internal name."""
    tags = row.get("tags")
    return sorted({t for t in tags if t in linkedin.TAG_RANK}) if isinstance(tags, list) else []


def _safe(text: str, terms: list[str]) -> bool:
    return bool(text) and not privacy.find_leaks(text, terms) and not linkedin._TICKET.search(text) and not any(p.search(text) for p in privacy.PUBLIC_PATTERNS[:4])


def _why(gutted: bool, suspects: list[str], safe: bool) -> str:
    """Why a row's text was held back, in careerbrew's words; a suspect word is quoted so the owner can approve or rephrase it."""
    if suspects:
        return "unusual word: " + ", ".join(suspects)
    if gutted:
        return "mostly internal names or ids"
    return "has a sensitive term, ticket key, link or personal detail" if not safe else "too short after the filter"


def _report_day(value: Any) -> str:
    """Show only an ISO calendar day, even when the source carries a timestamp."""
    try:
        return datetime.fromisoformat(str(value)).date().isoformat()
    except ValueError:
        return ""


def build(role: str = "", max_rows: int = MAX_ROWS, since: str | None = None) -> dict[str, Any]:
    """The filtered pack. Every text in it passed the public-facts filter; dropped items are counted, never kept."""
    terms = privacy.sensitive_terms()
    metrics = linkedin.public_metrics()
    public_repos = _public_repos()
    approved = _approved_words()
    items = [e for e in evidence.load() if e.get("kind") not in ("slack", "zoom") and not e.get("personal")]
    extra, skipped = _plugin_rows()
    items += extra
    if since:
        items = [e for e in items if str(e.get("at") or "") >= since]
    repos = {str(e.get("repo", "")).split("/")[-1] for e in items if e.get("repo")} - {r.split("/")[-1] for r in public_repos}
    rows: list[dict[str, Any]] = []
    held = {"text": 0, "links": 0, "tickets": 0}
    for it in linkedin._ranked(items)[:max_rows]:
        base = str(it.get("title", ""))
        if it.get("impact"):
            base = f"{base}: {it['impact']}"
        text = linkedin._clean(base, repos, terms, metrics)
        gutted = len(text) < 12 or len(text) < 0.5 * len(linkedin._said(base, metrics))
        suspects = [w for w in privacy.public_suspects(text, approved) if not privacy.find_leaks(w, terms)]
        safe = _safe(text, terms)
        keep_text = not gutted and not suspects and safe
        if not keep_text:
            held["text"] += 1
        links = [(url, _public_link(url, marked, public_repos, terms)) for url, marked in _links(it)]
        held["links"] += sum(1 for _, ok in links if not ok)
        tickets = _tickets(it)
        held["tickets"] += tickets
        rows.append(
            {
                "text": text if keep_text else "",
                "why": "" if keep_text else _why(gutted, suspects, safe),
                "links": [url for url, ok in links if ok],
                "held_links": sum(1 for _, ok in links if not ok),
                "tickets": tickets,
                "metric": _metric(it, terms) if metrics else "",
                "tags": _tags(it),
                "source": "plugin" if str(it.get("origin", "")).startswith("plugin:") else "evidence",
                "at": _report_day(it.get("at")),
            }
        )
    role_text = privacy.scrub_public(role, terms).strip() if role else ""
    if role_text and not metrics:
        role_text = linkedin._no_numbers(role_text)
    if role_text and not _safe(role_text, terms):
        role_text = ""
    suggestion = _suggest(role_text, rows, items)
    return {"rows": rows, "held": held, "skipped": skipped, "role": role_text, "suggestion": suggestion, "plugins": len({e["origin"] for e in extra})}


def _suggest(role: str, rows: list[dict[str, Any]], items: list[dict[str, Any]]) -> dict[str, Any]:
    """A suggested headline, about text and role bullets, built only from rows that passed the filter."""
    tags = sorted({t for e in items for t in _tags(e)}, key=lambda t: (-linkedin.TAG_RANK.get(t, 0), t))
    focus = ", ".join(tags[:3]) or "delivery"
    bullets = [r["text"] for r in rows if r["text"]][:6]
    with_numbers = [r["text"] for r in rows if r["text"] and r["metric"]][:2]
    headline = f"{role} | {focus}" if role else f"Software engineer | {focus}"
    about = f"{role.rstrip('.') + '. ' if role else ''}I focus on {focus}."
    if with_numbers:
        about += " Recent results: " + " ".join(with_numbers)
    return {"headline": headline[:220], "about": about[: linkedin.LIMIT], "bullets": bullets}


def leaks(pack: dict[str, Any], terms: list[str] | None = None) -> list[str]:
    """Ids of sensitive terms (or a ticket key) anywhere in the pack's kept text: must be empty before a page is written."""
    terms = privacy.sensitive_terms() if terms is None else terms
    s = pack["suggestion"]
    texts = [pack["role"], s["headline"], s["about"], *s["bullets"]]
    for r in pack["rows"]:
        texts += [r["text"], r["metric"], r["at"], *r["links"], *r["tags"]]
        if r.get("why", "").startswith("unusual word: "):  # the page shows the suspect words, so they get the leak check too
            texts += r["why"].removeprefix("unusual word: ").split(", ")
    blob = "\n".join(texts)
    return privacy.find_leaks(blob, terms) + (["ticket-key"] if linkedin._TICKET.search(re.sub(r"https://\S+", "", blob)) else [])
