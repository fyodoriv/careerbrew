"""Job-market facts by role, level and city: pay, postings, hiring demand and work permits (docs/cashcast.md).

Your own rows hold offers, so they are read and counted but printed only with `--show`.
careerbrew owns these facts. Public rows live in `knowledge/job-market.yaml`; your own rows live in
`jobs/market.yaml` in the data root and win by `id`. cashcast reads both through
`careerbrew jobs market --json` and does the money maths. Never add tax, rent, price or savings facts here.
No network: every call reads the two files.
"""

from __future__ import annotations

import datetime as dt
import math
from pathlib import Path
from typing import Any

import yaml

from .. import paths, store, vault

SCHEMA = "careerbrew.jobs-market/1"
SECTIONS = ("pay", "postings", "hiring", "permits")
FILTERS = ("role", "level", "city")
_SAFE_LOADER = getattr(yaml, "CSafeLoader", yaml.SafeLoader)
_TEXT = {
    "pay": ("id", "city", "role", "level", "currency"),
    "postings": ("id", "city", "role", "level", "currency"),
    "hiring": ("id", "role", "fact", "source"),
    "permits": ("id", "country", "fact", "source"),
}
_NUMBERS = {"pay": ("low", "mid", "high"), "postings": ("low", "high")}
# The only names `data show --keys` may print for your file: any other key can be a company name.
# The Rust copy is OFFER_KEYS in crates/vault/src/cli.rs.
KEYS = frozenset(
    (*SECTIONS, "as_of", "review_by", "id", "city", "country", "currency", "role", "level", "company", "title", "date")
    + ("low", "mid", "high", "base_low", "base_mid", "base_high", "salary_only", "reports", "basis", "confidence")
    + ("fact", "notes", "source", "rule_source")
)


class UnknownValue(ValueError):
    """A role, level or city that no row has. The message lists the ones on file."""


def public_path() -> Path:
    return paths.REPO_ROOT / "knowledge" / "job-market.yaml"


def private_path() -> Path:
    return paths.data_root(create=False) / "jobs" / "market.yaml"


def _private() -> dict[str, list[dict[str, Any]]]:
    """Your own rows, checked. A file that cannot be used raises ValueError naming the problem, never a value."""
    name = "jobs/market.yaml"
    fix = f"fix it with `careerbrew data edit {name}`"
    try:
        text = store.read_text(private_path())
        data = None if text is None else yaml.load(text, Loader=_SAFE_LOADER)  # noqa: S506 (a safe loader)
    except vault.VaultError:
        raise
    except Exception:  # noqa: BLE001 (a parser error of any class can quote the file's text, so none of it prints)
        raise ValueError(f"{name} is not valid YAML; {fix}") from None
    data = {} if data is None else data
    if not isinstance(data, dict):
        raise ValueError(f"{name} must be a mapping of sections ({', '.join(SECTIONS)}); {fix}")
    unknown = [str(k) for k in data if k not in (*SECTIONS, "as_of", "review_by")]
    if unknown:
        raise ValueError(f"{name} has unknown sections (known: {', '.join(SECTIONS)}); {fix}")  # a key may be a company: never named
    out: dict[str, list[dict[str, Any]]] = {}
    for section in SECTIONS:
        rows = data.get(section) or []
        if not isinstance(rows, list):
            raise ValueError(f"{name}: `{section}` must be a list; {fix}")
        for number, row in enumerate(rows, 1):
            at = f"{name}: `{section}` row {number}"
            if not isinstance(row, dict):
                raise ValueError(f"{at} must be a mapping; {fix}")
            missing = [f for f in _TEXT[section] if not isinstance(row.get(f), str) or not row[f].strip()]
            if missing:
                raise ValueError(f"{at} needs text in: {', '.join(missing)}; {fix}")
            bad = [f for f in _NUMBERS.get(section, ()) if type(row.get(f)) not in (int, float) or not math.isfinite(row[f])]
            if bad:
                raise ValueError(f"{at} needs a number in: {', '.join(bad)}; {fix}")
        out[section] = rows
    return out


def load(*, show: bool = False) -> dict[str, Any]:
    """The public facts. With `show`, your rows are merged by id: yours replace the public row, a new id is appended.

    Without it no private value enters the result, only `private_hidden`, the number of your rows left out."""
    public = yaml.safe_load(public_path().read_text(encoding="utf-8"))
    private = _private()
    merged: dict[str, Any] = {"schema": SCHEMA, "as_of": str(public["as_of"]), "review_by": str(public["review_by"])}
    for section in SECTIONS:
        rows = {row["id"]: row for row in public.get(section) or []}
        for row in private[section] if show else []:
            rows[row["id"]] = {**row, "private": True}
        merged[section] = list(rows.values())
    hidden = sum(len(rows) for rows in private.values())
    if hidden and not show:
        merged["private_hidden"] = hidden
    return merged


def hidden_note(market: dict[str, Any]) -> str:
    count = market.get("private_hidden")
    return f"{count} private row(s) hidden; they print only in your own terminal, with `--show`." if count else ""


def known(market: dict[str, Any], field: str) -> list[str]:
    return sorted({str(row[field]) for section in ("pay", "postings", "hiring") for row in market[section] if row.get(field)})


def select(market: dict[str, Any], *, role: str | None = None, level: str | None = None, city: str | None = None) -> dict[str, Any]:
    """Filter pay, postings and hiring. A hiring row with no level or city covers every one; permits always stay."""
    wanted: dict[str, str] = {}
    for field, value in zip(FILTERS, (role, level, city), strict=True):
        if value is None:
            continue
        value = "-".join(value.lower().split())
        if value not in known(market, field):
            raise UnknownValue(" ".join(filter(None, (f"unknown {field} `{value}`; on file: {', '.join(known(market, field))}.", hidden_note(market)))))
        wanted[field] = value
    out = dict(market)
    for section in ("pay", "postings", "hiring"):
        out[section] = [row for row in market[section] if all(row.get(f) == v or (section == "hiring" and not row.get(f)) for f, v in wanted.items())]
    return out


def stale(market: dict[str, Any], today: dt.date) -> bool:
    return today > dt.date.fromisoformat(market["review_by"])


def _money(value: float) -> str:
    return f"{value:,.0f}"


def lines(market: dict[str, Any], today: dt.date) -> list[str]:
    """The plain view: pay rows, the postings behind each median, then hiring and permit facts with links."""
    out = [f"Job market facts as of {market['as_of']} (yearly pay before tax)"]
    if stale(market, today):
        out.append(f"These facts are stale: their review was due {market['review_by']}. Check them again before you rely on them.")
    header = ("city", "role", "level", "company", "low", "mid", "high", "currency", "pay", "basis", "confidence")
    table: list[tuple[str, ...]] = [header]
    for row in market["pay"]:
        table.append(
            (
                row["city"],
                row["role"],
                row["level"],
                str(row.get("company") or "-") + (" (private)" if row.get("private") else ""),
                _money(row["low"]),
                _money(row["mid"]),
                _money(row["high"]),
                row["currency"],
                "salary only" if row.get("salary_only") else "total",
                str(row.get("basis") or "-"),
                str(row.get("confidence") or "-"),
            )
        )
    if len(table) > 1:
        widths = [max(len(r[i]) for r in table) for i in range(len(header))]
        out += ["", *("  ".join(cell.ljust(width) for cell, width in zip(r, widths, strict=True)).rstrip() for r in table)]
    else:
        out += ["", "No pay rows match."]
    if market["pay"]:
        out += ["", "Sources and notes:"]
        out += [f"  {row['city']} {row['role']} {row['level']}{' ' + str(row['company']) if row.get('company') else ''}: {row.get('source') or 'no source'} {row.get('notes') or ''}".rstrip() for row in market["pay"]]
    medians = [row for row in market["pay"] if row.get("basis") == "postings" and not row.get("company")]
    if medians:
        out += ["", "Postings behind each median:"]
        for row in medians:
            count = sum(all(p[f] == row[f] for f in FILTERS) and bool(p.get("private")) == bool(row.get("private")) for p in market["postings"])
            out.append(f"  {row['city']} {row['role']} {row['level']}: {count}")
    for section, title, scope in (("hiring", "Hiring", "role"), ("permits", "Work permits", "country")):
        if market[section]:
            out += ["", f"{title}:"]
            out += [f"  [{row[scope]}{' ' + row['city'] if row.get('city') else ''}] {row['fact']} {row['source']}" for row in market[section]]
    if hidden_note(market):
        out += ["", hidden_note(market)]
    out += ["", "For tax, rent, take-home pay or savings, use cashcast (`cashcast jobs compare`)."]
    return out
