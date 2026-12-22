"""Pure rules for the profession-switch report (US-131): what a posting says, and the arithmetic on top of it.

No file, no network, no clock. `profession.py` does the reading and the saving.

A posting is the row that `career_ops_postings.mjs` returns: company, title, location, workplace, text,
salary, pay_tiers. Each keyword rule here can be wrong, so each one gets a seeded sample (`sample`) that a
person or an agent labels; until then its count shows as "not checked" (`checked`).
"""

from __future__ import annotations

import html
import math
import random
import re
import statistics
from collections.abc import Iterable, Sequence
from typing import Any

SAMPLE_SIZE = 30
HOURS_YEAR = 2080  # an hourly wage times this is a full-time year
NONE, DIPLOMA, BACHELOR, MASTER, PHD = range(5)
LEVELS = ("none", "diploma", "bachelor", "master", "phd")
PLACES = ("remote", "hybrid", "office", "any")

# ---------- words ----------


def _phrase(phrase: str) -> str:
    return r"(?<!\w)" + r"[\s/-]+".join(re.escape(w) for w in phrase.split()) + r"(?:e?s)?(?!\w)"


def phrases_re(phrases: Iterable[str]) -> re.Pattern[str]:
    """Whole words only: "eval" never matches inside "Retrieval"."""
    return re.compile("|".join(_phrase(p) for p in phrases if p.strip()) or r"(?!)", re.I)


NOT_THE_ROLE = ("intern", "internship", "co-op", "recruiter", "sales", "account executive", "customer success", "marketing", "trainer", "annotator")


def title_matches(title: str, phrases: Sequence[str]) -> bool:
    """The title names the job, and no word that makes it another job (a word the target itself uses is fine)."""
    asked = " ".join(phrases).casefold()
    other = [w for w in NOT_THE_ROLE if w not in asked]
    return bool(phrases_re(phrases).search(title)) and not phrases_re(other).search(title)


# ---------- place ----------

_WORLD = r"(?i:\bworldwide\b|\bglobal(?:ly)?\b|\banywhere\b(?! in))"
_NORTH_AMERICA = r"(?i:\bnorth america\b|\bnamer\b|\bamericas\b|\bus ?(?:/|&|and) ?can(?:ada)?\b)"
_EUROPE = r"(?i:\beurope(?:an union)?\b|\bemea\b)|\bEU\b"
_STATES = r", (?:AL|AK|AZ|AR|CA|CO|CT|DE|FL|GA|HI|ID|IL|IN|IA|KS|KY|LA|ME|MD|MA|MI|MN|MS|MO|MT|NE|NV|NH|NJ|NM|NY|NC|ND|OH|OK|OR|PA|RI|SC|SD|TN|TX|UT|VT|VA|WA|WV|WI|WY|DC)\b"
# code: (name, currency, places a posting names, regions that hold the country for a remote job)
COUNTRIES: dict[str, tuple[str, str, str, str]] = {
    "CA": (
        "Canada",
        "CAD",
        r"(?i:canada|toronto|ontario|vancouver|montr[eé]al|calgary|ottawa|waterloo|kitchener|edmonton|qu[eé]bec|british columbia|alberta|manitoba|winnipeg|saskatchewan|nova scotia|halifax|new brunswick|mississauga)|\bCAN\b|, (?:ON|BC|QC|AB|MB|SK|NS|NB|NL|PE)\b",
        _NORTH_AMERICA,
    ),
    "US": ("United States", "USD", r"(?i:united states|new york|san francisco|seattle|austin|boston|chicago|los angeles|denver|atlanta)|\bUSA?\b|\bU\.S\." + "|" + _STATES, _NORTH_AMERICA),
    "GB": ("United Kingdom", "GBP", r"(?i:united kingdom|england|scotland|wales|london|manchester|edinburgh|bristol)|\bUK\b", _EUROPE),
    "DE": ("Germany", "EUR", r"(?i:germany|deutschland|berlin|munich|münchen|hamburg|frankfurt|cologne|köln)", _EUROPE),
    "FR": ("France", "EUR", r"(?i:france|paris|lyon|toulouse)", _EUROPE),
    "NL": ("Netherlands", "EUR", r"(?i:netherlands|amsterdam|rotterdam|utrecht)", _EUROPE),
    "IE": ("Ireland", "EUR", r"(?i:ireland|dublin)", _EUROPE),
    "ES": ("Spain", "EUR", r"(?i:spain|madrid|barcelona)", _EUROPE),
    "SE": ("Sweden", "SEK", r"(?i:sweden|stockholm|gothenburg|göteborg|malmö)", _EUROPE),
    "PL": ("Poland", "PLN", r"(?i:poland|warsaw|krak[oó]w)", _EUROPE),
    "AU": ("Australia", "AUD", r"(?i:australia|sydney|melbourne|brisbane|perth)", r"(?i:\bapac\b)"),
    "IN": ("India", "INR", r"(?i:india|bangalore|bengaluru|hyderabad|mumbai|delhi|pune)", r"(?i:\bapac\b)"),
}


def workplace(row: dict[str, Any]) -> str:
    """remote, hybrid, onsite, or "" when the posting does not say. The board's own field decides when it is set."""
    field = str(row.get("workplace") or "").lower()
    if field in ("remote", "hybrid", "onsite"):
        return field
    blob = f"{row.get('location') or ''} | {row.get('title') or ''}"
    if re.search(r"\bhybrid\b", blob, re.I):
        return "hybrid"
    if re.search(r"\bremote\b", blob, re.I) and not re.search(r"\b(?:no|not|non)[ -]remote\b|\bremote\W{0,3}no\b", blob, re.I):
        return "remote"
    return "onsite" if re.search(r"\bon-?site\b|\bin[- ]office\b", blob, re.I) else ""


def in_country(location: str, country: str, remote: bool) -> bool:
    """The location names the country or, for a remote job, a region that holds it."""
    _name, _cur, places, regions = COUNTRIES[country]
    return bool(re.search(places, location) or remote and re.search(f"{regions}|{_WORLD}", location))


def place_ok(row: dict[str, Any], country: str, place: str) -> tuple[bool, str]:
    """Whether the job is open here, and why not. An unstated workplace counts as an office job, never as remote."""
    kind = workplace(row) or "onsite"
    if not in_country(str(row.get("location") or ""), country, kind == "remote"):
        return False, "another country, or none named"
    want = {"remote": ("remote",), "hybrid": ("hybrid",), "office": ("onsite",)}.get(place)
    return (True, "") if want is None or kind in want else (False, kind)


_PLACE_WORDS = re.compile("|".join([*(c[2] for c in COUNTRIES.values()), _WORLD, _NORTH_AMERICA, _EUROPE, r"(?i:\b(?:remote|hybrid|on-?site)\b)"]))


def title_key(title: str) -> str:
    """The title without its place, so "AI Engineer (Canada)" and "AI Engineer, New York" are one job."""
    return " ".join(re.findall(r"[\w+#]+", _PLACE_WORDS.sub(" ", title).casefold()))


# ---------- Hacker News ----------

_SEEKER = re.compile(r"^\W*(?:seeking (?:work|a (?:job|role|position)|freelance)|looking for (?:work|a (?:job|role|position))|available for (?:work|hire))|willing to relocate\s*:|r[eé]sum[eé](?:/cv)?\s*:", re.I | re.M)
_AUDIENCE = re.compile(r"\b(?:work(?:s|ing)?(?: closely)? with|alongside|support(?:s|ing)?|(?:tools?|platform|software|product|built|made) for|sell(?:s|ing)? to|used by|help(?:s|ing)?|your|our|team of)\s+(?:\w+\s+){0,2}$", re.I)


def hn_row(post: dict[str, Any], phrases: Sequence[str]) -> dict[str, Any] | None:
    """One hiring post as a posting row, or None: a job seeker, no company name, or the words name a customer or a colleague."""
    text = html.unescape(str(post.get("text") or "")).strip()
    header = next((ln.strip() for ln in text.splitlines() if ln.strip()), "")
    company = str(post.get("company") or "") or (header.split("|")[0].strip() if "|" in header else "")
    if not company or _SEEKER.search(text):
        return None
    hit = next((m for m in phrases_re(phrases).finditer(text) if not _AUDIENCE.search(text[max(0, m.start() - 60) : m.start()])), None)
    if hit is None:
        return None
    line = text[text.rfind("\n", 0, hit.start()) + 1 : (text.find("\n", hit.end()) + 1 or len(text) + 1) - 1].strip()
    title = next((p.strip() for p in line.split("|") if hit.group(0) in p), line)
    if not title_matches(title[:120], phrases):
        return None
    return {"source": "hackernews", "company": company, "title": title[:120], "url": post.get("url") or "", "location": header, "workplace": "", "text": text, "month": post.get("month") or ""}


# ---------- education ----------

_DEGREE = {
    PHD: re.compile(r"\bph\.?\s?d\b|\bdoctorate\b|\bdoctoral degree\b", re.I),
    MASTER: re.compile(
        r"\bmaster(?:[’']?s)\b(?!\s+(?:service|plan|data|agreement))|\bmaster(?= (?:degree|in|of|or)\b)|(?<=/ )master\b|\bM\.?Sc\b|\bMS\b(?=\s*(?:[/,)]|or\b|in\b|degree))|\b(?:advanced|graduate|post-?graduate) degree\b", re.I
    ),
    BACHELOR: re.compile(r"\bbachelor(?:[’']?s)?\b|\bB\.?Sc\b|\bB\.?[SA]\b(?=\s*(?:[/,)]|or\b|in\b|degree))|\b(?:undergraduate|college|university|four-year|4-year) degree\b", re.I),
    DIPLOMA: re.compile(r"\bhigh school\b|\bsecondary school diploma\b|\bGED\b|\bassociate(?:[’']?s)? degree\b|\bcollege diploma\b", re.I),
}
_ANY_DEGREE = re.compile(r"\bdegree (?:in|or equivalent)\b", re.I)  # no level named: a bachelor's
_SOFT = re.compile(
    r"prefer|recommend|nice[- ]to[- ]have|\bbonus\b|\ba plus\b|\bis plus\b|\bideal|\basset\b|\badvantage|desir|not (?:required|necessary)|\bno\b[^.]{0,20}\brequired|\bequivalent\b|\bor (?:related|relevant|comparable|similar)\b[^.]{0,30}\bexperience|\bin lieu\b",
    re.I,
)
_SOFT_HEAD = re.compile(r"nice[- ]to[- ]have|bonus|preferred|good to have|pluses|extra credit|even better|great if|ideal|stand out|set you apart", re.I)
_HEAD = re.compile(r":\s*$|^(?:minimum |basic |key |required )?(?:requirements?|qualifications?|responsibilities|benefits|compensation|about\b.*|what you.*|who you are|you (?:have|bring|will).*|must[- ]haves?)\s*$", re.I)
_CLAUSE = re.compile(r";|(?<=[a-z)]\.)\s+|,\s+(?=(?:and |but )?(?:an? )?(?:ph\.?\s?d|master|advanced)[^,;.]*(?:prefer|plus|bonus|ideal|asset))", re.I)


def _around(clause: str, levels: Sequence[int]) -> str:
    """At most 240 characters, with the degree inside: some boards return a whole posting as one line."""
    at = min(m.start() for rx in (_ANY_DEGREE, *(_DEGREE[level] for level in levels)) if (m := rx.search(clause)))
    return clause[max(0, at - 100) :][:240].strip()


def education(text: str) -> dict[str, Any]:
    """The lowest education a posting requires, and the words that say so.

    "Master's or PhD" is one requirement: a master's. A degree under a "nice to have" heading, or beside
    "preferred", "highly recommended" or "or equivalent experience", is not required.
    """
    required: list[tuple[int, str]] = []
    wished = ""
    soft_part = False
    for line in (ln.strip(" \t•*-–·") for ln in (text or "").splitlines()):
        named = any(rx.search(line) for rx in (_ANY_DEGREE, *_DEGREE.values()))
        if len(line) <= 70 and not named:
            if _SOFT_HEAD.search(line):
                soft_part = True
            elif _HEAD.search(line):
                soft_part = False
            continue
        for clause in _CLAUSE.split(line) if named else ():
            levels = [level for level, rx in _DEGREE.items() if rx.search(clause)] or ([BACHELOR] if _ANY_DEGREE.search(clause) else [])
            if not levels:
                continue
            if soft_part or _SOFT.search(clause):
                wished = wished or _around(clause, levels)
            else:
                required.append((min(levels), _around(clause, levels)))
    level, quote = min(required, key=lambda r: r[0]) if required else (NONE, wished)
    return {"level": level, "quote": quote, "wished": bool(wished) and not required}


# ---------- pay ----------

_SYMBOL = {"ca$": "CAD", "c$": "CAD", "us$": "USD", "€": "EUR", "£": "GBP"}
_CODES = r"CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN"
_CUR = rf"(?:CA\$|C\$|US\$|(?:{_CODES})\s?\$?|[$€£])"
_NUM = r"\d{1,3}(?:,\d{3})+(?:\.\d{1,2})?|\d+(?:\.\d{1,2})?"
_RANGE = re.compile(rf"({_CUR})?\s?({_NUM})\s?(k)?\s*({_CUR})?\s*(?:-|–|—|to)\s*({_CUR})?\s?({_NUM})\s?(k)?\s*({_CODES})?\b", re.I)
_TOTAL = re.compile(r"\bOTE\b|on[- ]target|total (?:target )?(?:cash|comp|reward|pay)", re.I)


def _currency(m: re.Match[str], near: str) -> str:
    for mark in (m.group(8), m.group(5), m.group(1), m.group(4)):
        code = re.search(_CODES, mark or "", re.I)
        found = code.group(0).upper() if code else _SYMBOL.get((mark or "").strip().lower(), "")
        if found:
            return "CAD" if found == "CDN" else found
    codes = {("CAD" if c.upper() == "CDN" else c.upper()) for c in re.findall(rf"\b(?:{_CODES})\b", near)}
    return codes.pop() if len(codes) == 1 else ""  # a bare "$" names no currency


def _text_pay(text: str) -> list[dict[str, Any]]:
    out = []
    for m in _RANGE.finditer(text or ""):
        before, after = text[max(0, m.start() - 90) : m.start()], text[m.end() : m.end() + 40]
        near = before.rsplit("\n", 1)[-1] + m.group(0) + after.split("\n", 1)[0]
        if not any(m.group(i) for i in (1, 4, 5, 8)) and not re.search(rf"\b(?:{_CODES})\b", near):
            continue
        low, high = (float(m.group(i).replace(",", "")) for i in (2, 6))
        low, high = low * (1000 if m.group(3) or m.group(7) and low < 1000 else 1), high * (1000 if m.group(7) else 1)
        unit = re.match(r"\W*(?:(?:per|an?|/)\W*)?(hour|hr|month)", after, re.I)
        times = {"hour": HOURS_YEAR, "hr": HOURS_YEAR, "month": 12}[unit.group(1).lower()] if unit else 1
        low, high = low * times, high * times
        if not 10_000 <= low <= high <= 3_000_000:
            continue
        region = next((name for name, _c, places, _r in COUNTRIES.values() if re.search(places, near)), "")
        out.append({"currency": _currency(m, near), "low": round(low), "high": round(high), "region": region, "basis": "total" if _TOTAL.search(near) else "base", "from": "text", "quote": " ".join(near.split())[:200]})
    return out


def pay_ranges(row: dict[str, Any]) -> list[dict[str, Any]]:
    """Every yearly pay range of a posting: the board's own pay field first, then the text. Each keeps its currency and region."""
    fields = [(t.get("region") or "", t) for t in row.get("pay_tiers") or []]
    if not fields and row.get("salary"):
        fields = [("", row["salary"])]
    out = []
    for region, f in fields:
        low, high = f.get("min") or f.get("max"), f.get("max") or f.get("min")
        if low and high:
            out.append({"currency": str(f.get("currency") or "").upper(), "low": round(low), "high": round(high), "region": region, "basis": "base", "from": "board", "quote": f"board pay field {region}".strip()})
    seen = {(p["currency"], p["low"], p["high"]) for p in out}
    return out + [p for p in _text_pay(str(row.get("text") or "")) if (p["currency"], p["low"], p["high"]) not in seen]


def pay_here(ranges: Sequence[dict[str, Any]], country: str, basis: str = "base") -> dict[str, Any] | None:
    """The range that applies in this country: its region names the country, else its currency is the country's, else
    a range with a currency and no region. A range for another region is never used."""
    _name, own, places, _regions = COUNTRIES[country]
    usable = [r for r in ranges if r["basis"] == basis and r["currency"]]
    others = "|".join(c[2] for code, c in COUNTRIES.items() if code != country)
    for test in (
        lambda r: re.search(places, r["region"]),
        lambda r: r["currency"] == own and not re.search(others, r["region"]),
        lambda r: not r["region"],
    ):
        hit = next((r for r in usable if test(r)), None)
        if hit:
            return hit
    return None


def version_rank(row: dict[str, Any], country: str) -> tuple[bool, bool, bool]:
    """Of one job posted once per country, the version for this country ranks highest: its own pay, then its place, then any pay."""
    _name, own, places, _regions = COUNTRIES[country]
    here = [p for basis in ("base", "total") if (p := pay_here(row["pay"], country, basis))]
    return any(p["currency"] == own or re.search(places, p["region"]) for p in here), bool(re.search(places, row["location"])), bool(here)


LEANS_PCT = 5  # leaving out one employer moves the middle pay by this much or more: say so


def leans_on(middles: Sequence[tuple[str, float]]) -> str:
    """The note for a middle pay that rests on one employer, or "". `middles` holds (company, middle of its range), one per job."""
    names = sorted({c for c, _ in middles})
    if len(names) == 1:
        return f"one employer only: {names[0]}"
    if not names:
        return ""
    full = statistics.median(v for _, v in middles)
    without = {name: statistics.median(v for c, v in middles if c != name) for name in names}
    name = max(names, key=lambda n: abs(without[n] - full))
    moved = (without[name] / full - 1) * 100
    return f"without {name}: {without[name]:,.0f}, {moved:+.1f}%" if abs(moved) >= LEANS_PCT else ""


def convert(amount: float, currency: str, to: str, per_base: dict[str, float]) -> float | None:
    """`per_base` is a rates table: units of each currency for one unit of the same base currency."""
    if currency == to:
        return amount
    return amount / per_base[currency] * per_base[to] if currency in per_base and to in per_base else None


# ---------- samples ----------


def sample(rows: Sequence[dict[str, Any]], rule: str, seed: str) -> list[dict[str, Any]]:
    """The seeded sample of one rule: the same rows for the same seed, whatever order they came in."""
    ordered = sorted(rows, key=lambda r: r["id"])
    picked = ordered if len(ordered) <= SAMPLE_SIZE else random.Random(f"{seed}:{rule}").sample(ordered, SAMPLE_SIZE)  # noqa: S311 (a repeatable sample, not a secret)
    return [{**r, "label": ""} for r in picked]


def wilson(k: float, n: int, z: float = 1.96) -> tuple[float, float]:
    """The 95% range of a share seen k times in n (Wilson 1927)."""
    if n <= 0:
        return 0.0, 1.0
    p, zz = k / n, z * z / n
    mid, half = (p + zz / 2) / (1 + zz), z * math.sqrt(p * (1 - p) / n + zz / (4 * n)) / (1 + zz)
    return max(0.0, mid - half), min(1.0, mid + half)


def checked(found: int, rows: Sequence[dict[str, Any]]) -> dict[str, Any]:
    """A count with its check. Until every sampled row has a label, the status is "not checked" and there is no value."""
    right, labelled = sum(r["label"] == "right" for r in rows), sum(r["label"] in ("right", "wrong") for r in rows)
    base = {"found": found, "sampled": len(rows), "labelled": labelled, "right": right}
    if labelled < len(rows) or found and not rows:
        return {**base, "status": "not checked", "value": None, "low": None, "high": None, "share_low": None}
    if len(rows) == found:  # every row was read: the count is exact
        return {**base, "status": "checked", "value": right, "low": right, "high": right, "share_low": right / found if found else 1.0}
    share, (low, high) = right / len(rows), wilson(right, len(rows))
    return {**base, "status": "checked", "value": round(found * share), "low": math.floor(found * low), "high": math.ceil(found * high), "share_low": low}


def count_text(c: dict[str, Any]) -> str:
    if c["status"] != "checked":
        return f"not checked ({c['labelled']} of {c['sampled']} sample rows labeled)"
    return f"{c['value']} ({c['right']} of {c['sampled']} sample rows right)"


# ---------- likelihood ----------


def at_least_one(p: float, n: float) -> float:
    return 1 - (1 - p) ** n


# Each condition the verdict may state, the input that models it, and the words that state it in free text.
CONDITIONS: dict[str, tuple[str, re.Pattern[str]]] = {
    "place": ("place", re.compile(r"\b(?:remote|hybrid|office|on-?site|canada|country)\b", re.I)),
    "education": ("education", re.compile(r"\b(?:education|degree|bachelor|master|ph\.?d|diploma)", re.I)),
    "pay": ("pay_floor", re.compile(r"\b(?:pay|pays|paid|salary|earn|floor|income)\b|[$€£]", re.I)),
    "time": ("weeks", re.compile(r"\b(?:weeks?|months?|years?|hours?)\b", re.I)),
}


def unmodelled(text: str, inputs: dict[str, Any]) -> list[str]:
    """The conditions a verdict text states that no input models."""
    return [name for name, (key, words) in CONDITIONS.items() if words.search(text) and inputs.get(key) in (None, "")]


def estimate(inputs: dict[str, Any]) -> dict[str, Any]:
    """The chance of at least one offer: 1 - (1 - p) ** n, at the low and the high end of every input.

    p is the past offer rate per application times a factor for the change of profession. n is the smaller of
    the applications the hours allow and the jobs that exist, so few jobs lower the range.
    """
    planned = math.floor(inputs["hours_week"] * inputs["weeks"] / inputs["hours_application"])
    n_low, n_high = min(planned, inputs["jobs_low"]), min(planned, inputs["jobs_high"])
    low = at_least_one(inputs["offer_rate_low"] * inputs["switch_low"], n_low)
    high = at_least_one(inputs["offer_rate_high"] * inputs["switch_high"], n_high)
    return {"label": "estimate", "low": round(low, 3), "high": round(high, 3), "planned": planned, "n_low": n_low, "n_high": n_high, "limited_by_jobs": n_high < planned or n_low < planned, "formula": "1 - (1 - p) ** n"}


def verdict_text(name: str, est: dict[str, Any], inputs: dict[str, Any]) -> str:
    """The verdict sentence, one clause for each condition that has an input and none for the rest."""
    where = COUNTRIES[inputs["country"]][0]
    kind = {"any": "any workplace", "office": "in an office"}.get(inputs["place"], inputs["place"])
    clauses = [f"{where}, {kind}", f"within {inputs['weeks']:g} weeks"]
    if inputs.get("education"):
        clauses.append("the education you have now is enough")
    if inputs.get("pay_floor"):
        clauses.append("posted base pay at or above your floor")
    text = f"Estimate: {est['low']:.0%} to {est['high']:.0%} chance of at least one offer as {name} ({'; '.join(clauses)})."
    if missing := unmodelled(text.replace(name, ""), inputs):
        raise ValueError(f"the verdict states {', '.join(missing)} but no input models it")
    return text


def stop_line(screen_low: float, screen_high: float) -> int | None:
    """Applications with no interview after which the middle of the range is under 10% likely to be true."""
    p = (screen_low + screen_high) / 2
    return math.ceil(math.log(0.1) / math.log(1 - p)) if 0 < p < 1 else None
