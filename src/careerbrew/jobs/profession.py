"""Is this profession switch realistic? One saved report for "from A to B, in this country" (US-131).

Public side: postings through the installed career-ops (`career_ops_postings.mjs`), O*NET, and Bank of Canada rates.
Private side: education, pay, floor, hours, skills and past results, read here and never sent.
A request carries only profession names and public ids; `check` refuses a name that holds a sensitive term.

`compute` works on the saved rows and labels alone, so labeling a sample never reads the network again.
"""

from __future__ import annotations

import csv
import fcntl
import io
import json
import math
import os
import re
import statistics
import subprocess
import tempfile
from collections import Counter
from collections.abc import Callable, Sequence
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime
from typing import Any

import yaml

from .. import calendar, connectors, events, paths, privacy, store
from . import career_ops, search, strategy
from . import profession_rules as rules

BRIDGE = paths.REPO_ROOT / "crates" / "web" / "src" / "profession" / "career_ops_postings.mjs"
BRIDGE_TIMEOUT_S = 600
INPUTS_FILE = ("jobs", "profession.yaml")
DAY = 24 * 3600
ONET = "https://www.onetcenter.org/dl_files/database/db_31_1_csv/"
ONET_FILES = ("occupation_data", "job_titles", "education", "software_skills", "knowledge")
RATES = "https://www.bankofcanada.ca/valet/observations/group/FX_RATES_DAILY/json?recent=1"
LICENCES = {
    "O*NET 31.1": (
        "https://www.onetcenter.org/license_db.html",
        "CC BY 4.0. Includes information from the O*NET 31.1 Database by the U.S. Department of Labor, Employment and Training Administration (USDOL/ETA). careerbrew modified it. USDOL/ETA has not approved these changes.",
    ),
    "Bank of Canada rates": ("https://www.bankofcanada.ca/terms/", "free to reuse with the source named: Bank of Canada, daily average exchange rates"),
    "Company job boards": ("https://github.com/career-ops-hq/career-ops", "public posting APIs, read through career-ops; kept in this private report only"),
    "Job Bank Canada": ("https://www.jobbank.gc.ca/", "free for non-commercial use with the source named; career-ops waits 5 s between pages, as robots.txt asks"),
    "Hacker News": ("https://hn.algolia.com/api", "public search API; Hacker News terms bar republishing, so posts stay in this private report"),
}
MEANINGS_MAX = 5
BANK_TITLES_MAX = 3  # job titles per meaning sent to a national job bank, which waits 5 s between pages
TITLES_MAX = 12
# Assumptions, used only when your own history is too small. Each one is shown and labeled in the report.
MIN_APPLICATIONS = 10
ASSUMED = {"offer_rate": (0.002, 0.02), "screen_rate": (0.02, 0.10), "switch": (0.25, 0.75)}
NUMBERS = ("current_base", "current_total", "pay_floor", "hours_week", "hours_application", "weeks")
TEXTS = ("education", "currency", "country", "place")
# O*NET education categories 1 to 12 as our levels.
_ONET_LEVEL = {1: rules.NONE, **dict.fromkeys(range(2, 6), rules.DIPLOMA), 6: rules.BACHELOR, 7: rules.BACHELOR, 8: rules.MASTER, 9: rules.MASTER, 10: rules.PHD, 11: rules.PHD, 12: rules.PHD}


class ProfessionError(ValueError):
    """A question or a label careerbrew cannot use. The message holds no private value."""


# ---------- private inputs ----------


def private_inputs() -> dict[str, Any]:
    """Your side of the question, each value with where it came from. It never leaves this machine."""
    raw = store.read_yaml(paths.sub(*INPUTS_FILE), {}) or {}
    profile = store.read_yaml(paths.sub("profile.yaml"), {}) or {}
    prefs = store.read_yaml(paths.sub(*search.PREFERENCES_FILE), {}) or {}
    out: dict[str, Any] = {"hours_application": 2.0, "weeks": 26.0, "hours_week": search.settings()["hours_per_week"]}
    origin = {"hours_application": "assumption", "weeks": "assumption", "hours_week": "job-search settings"}
    if "current_pay_cad_year" in prefs and "current_total" not in raw:
        pay = prefs["current_pay_cad_year"]
        ends = pay if isinstance(pay, list) else [pay]
        if ends and all(isinstance(p, int | float) and not isinstance(p, bool) for p in ends):
            out.update(current_total=sum(ends) / len(ends), current_total_currency="CAD")
            origin["current_total"] = "job preferences"
    for key in (*NUMBERS, *TEXTS):
        if raw.get(key) not in (None, ""):
            out[key], origin[key] = raw[key], "jobs/profession.yaml"
    out["skills"] = sorted(str(k) for k in (profile.get("skills") or {}))
    counts = search.settings().get("baseline_funnel") or search.funnel()
    out["funnel"] = {k: int(counts.get(k) or 0) for k in search.FUNNEL}
    out["origin"] = origin
    return out


def set_input(pair: str) -> str:
    key, sep, value = pair.partition("=")
    key, value = key.strip(), value.strip()
    if not sep or key not in (*NUMBERS, *TEXTS):
        raise ProfessionError(f"use KEY=VALUE with one of: {', '.join((*NUMBERS, *TEXTS))}")
    allowed = {"education": rules.LEVELS, "country": tuple(rules.COUNTRIES), "place": rules.PLACES}
    path = paths.sub(*INPUTS_FILE)
    clean: Any = value.upper() if key in ("country", "currency") else value.lower()
    if value and key in NUMBERS:
        try:
            clean = float(value)
        except ValueError:
            raise ProfessionError(f"{key} must be a number") from None
        if not 0 < clean < 100_000_000:
            raise ProfessionError(f"{key} must be above 0")
    elif value and key in allowed and clean not in allowed[key]:
        raise ProfessionError(f"{key} must be one of: {', '.join(allowed[key])}")
    elif value and key == "currency" and not re.fullmatch(r"[A-Z]{3}", clean):
        raise ProfessionError("currency must be a three-letter code, such as CAD")
    with path.with_name(f".{path.name}.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        kept = store.read_yaml(path, {}) or {}
        if value:
            kept[key] = clean
        else:
            kept.pop(key, None)
        store.write_yaml(path, kept)
    return key if value else f"{key} (removed)"


# ---------- O*NET ----------


def _csv(name: str) -> list[dict[str, str]]:
    return list(csv.DictReader(io.StringIO(connectors.http_get(f"{ONET}{name}.csv").decode("utf-8-sig"))))


def _occupations() -> dict[str, Any]:
    """The O*NET files, reduced to what a report needs. Whole files are read, so the request says nothing about you."""
    with ThreadPoolExecutor(len(ONET_FILES)) as pool:
        tables = dict(zip(ONET_FILES, pool.map(_csv, ONET_FILES), strict=True))
    code = "O*NET-SOC Code"
    out: dict[str, Any] = {r[code]: {"title": r["Title"], "titles": [], "education": {}, "tools": [], "knowledge": {}} for r in tables["occupation_data"]}
    for r in tables["job_titles"]:
        if r[code] in out:
            out[r[code]]["titles"].append(r["Job Title"])
    for r in tables["education"]:
        if r[code] in out and r["Scale ID"] == "RL":
            level = str(_ONET_LEVEL[int(r["Category"])])
            out[r[code]]["education"][level] = round(out[r[code]]["education"].get(level, 0) + float(r["Data Value"]), 2)
    for r in tables["software_skills"]:
        if r[code] in out and "Y" in (r["In Demand"], r["Hot Technology"]):
            out[r[code]]["tools"].append(r["Workplace Example"])
    for r in tables["knowledge"]:
        if r[code] in out and r["Scale ID"] == "IM":
            out[r[code]]["knowledge"][r["Element Name"]] = float(r["Data Value"])
    return out


def occupations(fresh: bool = False) -> dict[str, Any]:
    return store.cached(["profession-onet", ONET, 1], _occupations, 0 if fresh else None)[0]


def _single(title: str) -> str:
    """ "Registered Nurses" -> "registered nurse"."""
    word = re.sub(r"\s*\(.*?\)", "", title).split(",")[0].strip().casefold()
    return word[:-1] if word.endswith("s") and not word.endswith("ss") else word


def find_occupations(name: str, table: dict[str, Any]) -> list[str]:
    """Occupation codes whose title or job titles hold the asked words, best match first."""
    rx, asked = rules.phrases_re([name]), _single(name)
    ranked = []
    for soc, occ in table.items():
        exact = sum(_single(t) == asked for t in (occ["title"], *occ["titles"]))
        hits = sum(bool(rx.search(t)) for t in occ["titles"])
        if exact or hits or rx.search(occ["title"]):
            ranked.append((_single(occ["title"]) != asked, -exact, not rx.search(occ["title"]), -hits, soc))
    return [r[-1] for r in sorted(ranked)]


def _slug(name: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", name.casefold()).strip("-")[:40] or "meaning"


def meanings(to: str, given: Sequence[str], table: dict[str, Any]) -> list[dict[str, Any]]:
    """The 1 to 5 things the target name can mean. `given` rows look like "Name=title one,title two@15-2051.00"."""
    out = []
    for row in given:
        name, _, rest = row.partition("=")
        titles, _, soc = rest.partition("@")
        soc = soc.strip()
        if soc and table and soc not in table:
            raise ProfessionError("use a valid O*NET 31.1 occupation code")
        names = [t.strip() for t in titles.split(",") if t.strip()] or [name.strip()]
        out.append({"name": name.strip(), "titles": names[:TITLES_MAX], "soc": soc or next(iter(find_occupations(names[0], table)), "")})
    if not given:
        rx = rules.phrases_re([to])
        for soc in find_occupations(to, table)[:MEANINGS_MAX]:
            occ = table[soc]
            own = [_single(t) for t in occ["titles"] if rx.search(t)]
            name = occ["title"] if rx.search(occ["title"]) else f"{to} ({occ['title']})"
            out.append({"name": name, "titles": list(dict.fromkeys([_single(occ["title"]), *own]))[:TITLES_MAX], "soc": soc})
        out = out or [{"name": to, "titles": [to], "soc": ""}]
    if not all(m["name"] for m in out) or len(out) > MEANINGS_MAX:
        raise ProfessionError(f"give 1 to {MEANINGS_MAX} meanings, each with a name")
    for m in out:
        m["slug"] = _slug(m["name"])
    if len({m["slug"] for m in out}) != len(out):
        raise ProfessionError("two meanings have the same name")
    return out


# ---------- public reads ----------


def _bridge(home: str, request: dict[str, Any]) -> dict[str, Any]:
    """Run the career-ops bridge with an empty data root, so it cannot read a private profile."""
    with tempfile.TemporaryDirectory() as empty:
        env = {k: v for k in ("PATH", "SYSTEMROOT", "TMPDIR") if (v := os.environ.get(k))} | {"HOME": empty, "CAREER_OPS_ROOT": empty}
        try:
            done = subprocess.run(["node", str(BRIDGE), home], input=json.dumps(request), capture_output=True, text=True, timeout=BRIDGE_TIMEOUT_S, env=env, cwd=empty, check=False)
        except subprocess.TimeoutExpired:
            raise career_ops.CareerOpsError(f"the posting reader took more than {BRIDGE_TIMEOUT_S // 60} minutes; ask about fewer meanings, or try again later") from None
    if done.returncode:
        raise career_ops.CareerOpsError(f"the posting reader stopped with exit code {done.returncode}")
    return json.loads(done.stdout)


def _entries(home: Any, country: str, titles: list[str]) -> list[dict[str, Any]]:
    """career-ops's own public company list (never your portals.yml), and the national job bank where it has one."""
    listed = yaml.safe_load((home / "templates" / "portals.example.yml").read_text(encoding="utf-8")).get("tracked_companies") or []
    out = [e for e in listed if e.get("enabled", True)]
    national = {"CA": "jobbankca", "SE": "platsbanken"}.get(country)
    if national:
        out.append({"name": national, "provider": national, national: {"keywords": titles}, "max_pages": 2})
    return out


def read_postings(question: dict[str, Any], fresh: bool = False) -> dict[str, Any]:
    m = career_ops.manifest()
    home = career_ops._require_installed(m)
    titles = list(dict.fromkeys(t for x in question["meanings"] for t in x["titles"][:BANK_TITLES_MAX]))
    request = {"entries": _entries(home, question["country"], titles), "phrases": sorted({t for x in question["meanings"] for t in x["titles"]}), "hn_months": 1}

    def read() -> dict[str, Any]:
        reply = _bridge(str(home), request)
        if all(b["error"] for b in reply["boards"]):  # raised before the cache and the report are written
            raise career_ops.CareerOpsError("no job source could be read, so nothing was saved; check the network and try again")
        return reply

    return store.cached(["profession-postings", m["commit"], request], read, 0 if fresh else DAY)[0]


def _rates() -> dict[str, float]:
    """Units of each currency for one Canadian dollar."""
    # The reply also holds the last day of currencies that ended years ago, so take the newest day only.
    day = max(json.loads(connectors.http_get(RATES))["observations"], key=lambda o: o["d"])
    return {"CAD": 1.0, **{k[2:5]: 1 / float(v["v"]) for k, v in day.items() if re.fullmatch(r"FX[A-Z]{3}CAD", k)}}


SHORT_NAMES = {"Excel", "PowerPoint", "Azure", "Kafka", "Spark", "Hadoop", "Airflow", "Photoshop", "Illustrator", "Kubernetes"}
PLAIN_WORD = {"Go": r"(?!-| to\b| the\b| above\b| beyond\b| through\b| live\b)"}  # "Go to market" is not the language


def _tool_names(name: str) -> list[str]:
    """ "Amazon Web Services AWS software" is written as "Amazon Web Services" or "AWS" in a posting."""
    base = re.sub(r"\s+software$", "", name).strip()
    words = base.split()
    out = [base]
    if len(words) > 2 and re.fullmatch(r"[A-Z]{2,6}", words[-1]):
        out += [" ".join(words[:-1]), words[-1]]
    if len(words) == 2 and words[1] in SHORT_NAMES:  # never "Teams", "Access" or "Cloud": they are plain words
        out.append(words[1])
    return [n for n in out if len(n) > 1]


def rows_from(reply: dict[str, Any], question: dict[str, Any], table: dict[str, Any]) -> list[dict[str, Any]]:
    """Each posting of a meaning as the facts the report needs. The full text is not kept."""
    tools = {t for m in question["meanings"] if m["soc"] in table for t in table[m["soc"]]["tools"]}
    named = {t: re.compile("|".join(rf"(?<!\w){re.escape(n)}(?!\w){PLAIN_WORD.get(n, '')}" for n in _tool_names(t)) or r"(?!)") for t in tools}
    every = [(t, m["slug"], rules.phrases_re([t])) for m in question["meanings"] for t in m["titles"]]
    phrases = [t for t, _slug_, _rx in every]
    found = [p for p in reply["postings"] if rules.title_matches(p["title"], phrases)]
    found += [r for p in reply["hn"] if (r := rules.hn_row(p, phrases))]
    out = []
    for p in found:
        # A title that fits two meanings belongs to the one with the longest matching words.
        slug = max(((len(t), s) for t, s, rx in every if rx.search(p["title"])), default=(0, ""))[1]
        # A Hacker News post is a few lines long: a missing degree or tool there means nothing.
        text = "" if p["source"] == "hackernews" else str(p.get("text") or "")
        ok, why = rules.place_ok(p, question["country"], question["place"])
        out.append(
            {
                "id": store.digest(p["url"], p["title"], p["company"])[:12],
                "meaning": slug,
                **{k: str(p.get(k) or "")[:300] for k in ("source", "company", "title", "url", "location")},
                "workplace": rules.workplace(p),
                "posted_ms": p.get("posted_ms"),
                "open_here": ok,
                "why_not": why,
                "has_text": bool(text.strip()),
                "education": rules.education(text),
                "pay": rules.pay_ranges(p),
                "tools": sorted(t for t, rx in named.items() if rx.search(text)),
            }
        )
    return list({r["id"]: r for r in out}.values())


def _companies(rows: Sequence[dict[str, Any]]) -> list[dict[str, Any]]:
    """One row per company, the newest first: five posts by one company are one place to work."""
    newest = sorted(rows, key=lambda r: (-(r["posted_ms"] or 0), r["id"]))
    return list({strategy.company_key(r["company"]): r for r in reversed(newest)}.values())


def _jobs(rows: Sequence[dict[str, Any]], country: str) -> list[dict[str, Any]]:
    """One row per job. A job posted once per country keeps the version for this country, whatever order they came in."""
    ranked = sorted(rows, key=lambda r: (rules.version_rank(r, country), r["posted_ms"] or 0, r["id"]))
    return list({(strategy.company_key(r["company"]), rules.title_key(r["title"])): r for r in ranked}.values())


def _ask_jobs(rows: Sequence[dict[str, Any]], country: str) -> list[dict[str, Any]]:
    return _jobs([r for r in rows if r["why_not"].startswith(rules.ASK_FIRST)], country)


def _ask_companies(rows: Sequence[dict[str, Any]], country: str, meaning: str, open_rows: Sequence[dict[str, Any]]) -> list[dict[str, Any]]:
    """One "ask first" job for each company that has no open job of this meaning, so no company counts twice."""
    known = {strategy.company_key(r["company"]) for r in open_rows}
    return _companies([r for r in _ask_jobs(rows, country) if r["meaning"] == meaning and strategy.company_key(r["company"]) not in known])


def _rule_rows(report: dict[str, Any]) -> dict[str, list[dict[str, Any]]]:
    """The rows each keyword rule found: what its sample is drawn from."""
    rows, country = report["rows"], report["question"]["country"]
    here = _jobs([r for r in rows if r["open_here"]], country)
    out = {f"openings:{m['slug']}": _companies([r for r in here if r["meaning"] == m["slug"]]) for m in report["question"]["meanings"]}
    out["ask-first"] = [r for m in report["question"]["meanings"] for r in _ask_companies(rows, country, m["slug"], out[f"openings:{m['slug']}"])]
    # One row per job in every country, so a repost or a job in nine cities counts once.
    out["education"] = _jobs([r for r in rows if r["has_text"]], country)
    out["pay"] = [r for r in [*here, *out["ask-first"]] if any(rules.pay_here(r["pay"], country, basis) for basis in ("base", "total"))]
    out["tools"] = [r for r in out["education"] if r["tools"]]
    return out


def _wrong(report: dict[str, Any]) -> dict[str, set[str]]:
    """The rows a person marked wrong, by rule. A row that is not an opening feeds no other number."""
    out = {rule: {r["id"] for r in rows if r["label"] == "wrong"} for rule, rows in report["samples"].items()}
    out["openings"] = {i for rule, ids in out.items() if rule.startswith("openings:") for i in ids}
    out.setdefault("ask-first", set())  # a report saved before this sample existed has none
    return {rule: ids | out["openings"] for rule, ids in out.items()}


def _may_fit(row: dict[str, Any], report: dict[str, Any]) -> bool:
    """False only when the posting itself asks for more education, or pays less than the floor."""
    me, country = report["private"], report["question"]["country"]
    if me.get("education") and row["has_text"] and row["education"]["level"] > rules.LEVELS.index(me["education"]):
        return False
    band = rules.pay_here(row["pay"], country)
    top = rules.convert(band["high"], band["currency"], me.get("currency") or rules.COUNTRIES[country][1], report["rates"]) if band else None
    return not (me.get("pay_floor") and top is not None and top < me["pay_floor"])


def _spread(share: float, check: dict[str, Any]) -> tuple[float, float]:
    """A share widened by the wrong-label rate its sample still allows (the 95% end of it)."""
    slack = 1 - (check["share_low"] or 0)
    return max(0.0, share - slack), min(1.0, share + slack)


def _rate(k: int, n: int, assumed: tuple[float, float]) -> dict[str, Any]:
    low, high = rules.wilson(k, n) if n >= MIN_APPLICATIONS else assumed
    return {"low": low, "high": high, "from": f"your {n} past applications" if n >= MIN_APPLICATIONS else f"assumption (you have under {MIN_APPLICATIONS} logged applications)"}


def _pay_facts(rows: list[dict[str, Any]], report: dict[str, Any]) -> dict[str, Any]:
    """Posted yearly pay in one currency, base and total apart, next to the current pay."""
    me, country = report["private"], report["question"]["country"]
    currency = me.get("currency") or rules.COUNTRIES[country][1]
    out: dict[str, Any] = {"currency": currency}
    for basis in ("base", "total"):
        bands = []
        middles = []
        for r in rows:
            band = rules.pay_here(r["pay"], country, basis)
            ends = [rules.convert(band[k], band["currency"], currency, report["rates"]) for k in ("low", "high")] if band else [None]
            if all(e is not None for e in ends):
                bands.append((float(ends[0] or 0), float(ends[1] or 0)))
                middles.append((strategy.company_key(r["company"]), sum(bands[-1]) / 2))
        now = me.get(f"current_{basis}")
        if now:
            now = rules.convert(now, me.get(f"current_{basis}_currency") or currency, currency, report["rates"])
        median = statistics.median(m for _, m in middles) if middles else None
        named = {strategy.company_key(r["company"]): r["company"] for r in rows}
        out[basis] = {
            "postings": len(bands),
            "low": round(min((a for a, _ in bands), default=0)) or None,
            "median": round(median) if median else None,
            "note": rules.leans_on([(named[c], m) for c, m in middles]),
            "high": round(max((b for _, b in bands), default=0)) or None,
            "current": round(now) if now else None,
            "change_pct": round((median / now - 1) * 100, 1) if median and now else None,
        }
        if basis == "base" and me.get("pay_floor") and bands:
            floor = me["pay_floor"]
            out["floor_share"] = (sum(a >= floor for a, _ in bands) / len(bands), sum(b >= floor for _, b in bands) / len(bands))
    return out


def _gaps(m: dict[str, Any], texted: list[dict[str, Any]], report: dict[str, Any], checked: set[str]) -> list[dict[str, Any]]:
    me, own = report["private"], rules.LEVELS.index(report["private"].get("education") or "none")
    out = []
    if me.get("education") and texted and "education" in checked:
        above = Counter(rules.LEVELS[r["education"]["level"]] for r in texted if r["education"]["level"] > own)
        if above:
            out.append({"kind": "education", "what": " or ".join(above), "share": sum(above.values()) / len(texted), "of": len(texted)})
    if "tools" in checked and texted:
        skills = " | ".join(me["skills"]).casefold()
        misread = _wrong(report)["tools"]
        asked = Counter(t for r in texted if r["id"] not in misread for t in r["tools"])
        missing = [(t, n) for t, n in asked.most_common() if not any(n_.casefold() in skills for n_ in _tool_names(t))]
        out += [{"kind": "tool", "what": t, "share": n / len(texted), "of": len(texted)} for t, n in missing[:5]]
    here, there = report["occupations"].get(report["question"]["from_soc"]), report["occupations"].get(m["soc"])
    if here and there:
        more = sorted(((v - here["knowledge"].get(k, 0), k) for k, v in there["knowledge"].items()), reverse=True)
        out += [{"kind": "knowledge", "what": k, "points": round(d, 1)} for d, k in more[:3] if d >= 1]
    return out


def _first_step(name: str, gaps: list[dict[str, Any]]) -> str:
    tools = [g["what"] for g in gaps if g["kind"] == "tool"][:2]
    degree = next((g for g in gaps if g["kind"] == "education"), None)
    if degree and degree["share"] >= 0.5:
        return f"Ask one person who hires for this job if experience can replace a {degree['what']}. Most postings read here ask for one."
    if tools:
        return f"Build one small public project that uses {' and '.join(tools)}. Postings ask for them and your profile does not list them."
    known = next((g for g in gaps if g["kind"] == "knowledge"), None)
    if known and known["points"] >= 2:
        return f"Ask the regulator or one school which licence and program this job needs ({name}). It needs much more {known['what']} than your job now."
    return f"Take one short course in {known['what']}. It is the largest knowledge difference between the two jobs." if known else "Apply to the three newest openings in the sample and log each one."


def compute(report: dict[str, Any]) -> dict[str, Any]:
    """Every number of the report, from the saved rows and labels alone."""
    q, me = report["question"], report["private"]
    found = _rule_rows(report)
    # A wrong "ask first" row is an open job, not a bad count, so no number of them withholds a verdict.
    checks = {rule: rules.checked(len(found[rule]), rows, math.inf if rule == "ask-first" else rules.WRONG_MAX) for rule, rows in report["samples"].items()}
    offer = _rate(me["funnel"]["offer"], me["funnel"]["applied"], ASSUMED["offer_rate"])
    screen = _rate(me["funnel"]["screen"], me["funnel"]["applied"], ASSUMED["screen_rate"])
    switch = ASSUMED["switch"]
    now_ms = datetime.fromisoformat(report["at"]).timestamp() * 1000
    wrong = _wrong(report)
    reopened = [r for r in found["ask-first"] if r["id"] in wrong["ask-first"]]
    open_jobs = [r for r in _jobs([r for r in report["rows"] if r["open_here"]], q["country"]) if r["id"] not in wrong["openings"]] + reopened
    verdicts = []
    for m in q["meanings"]:
        mine = [r for r in open_jobs if r["meaning"] == m["slug"]]
        texted = [r for r in found["education"] if r["meaning"] == m["slug"] and r["id"] not in wrong["education"]]
        openings = checks[f"openings:{m['slug']}"]
        good = [r for r in found[f"openings:{m['slug']}"] if r["id"] not in wrong["openings"]]
        again = [r for r in reopened if r["meaning"] == m["slug"]]
        ask = [r for r in _ask_companies(report["rows"], q["country"], m["slug"], good) if r["id"] not in wrong["ask-first"]]
        needed = [f"openings:{m['slug']}"]
        inputs: dict[str, Any] = {"country": q["country"], "place": q["place"], **{k: me[k] for k in ("hours_week", "weeks", "hours_application")}}
        inputs |= {"offer_rate_low": offer["low"], "offer_rate_high": offer["high"], "offer_rate_from": offer["from"], "switch_low": switch[0], "switch_high": switch[1], "switch_from": "assumption"}
        shares: list[tuple[float, float]] = []
        own = me.get("education")
        enough = sum(r["education"]["level"] <= rules.LEVELS.index(own) for r in texted) if own else None
        if own and texted:
            needed.append("education")
            inputs["education"] = own
            shares.append(_spread((enough or 0) / len(texted), checks["education"]))
        pay = _pay_facts([r for r in mine if r["id"] not in wrong["pay"]], report)
        if "floor_share" in pay:
            needed.append("pay")
            inputs["pay_floor"] = me["pay_floor"]
            low, high = pay["floor_share"]
            shares.append((_spread(low, checks["pay"])[0], _spread(high, checks["pay"])[1]))
        waiting = [r for r in needed if checks[r]["status"] != "checked"]
        stopped = [r for r in needed if checks[r]["status"] == "too many wrong" and (openings["found"] or again or ask)]
        withheld = openings["status"] == "too many wrong"
        pay["status"] = "not shown" if withheld else checks["pay"]["status"]
        if pay["status"] != "checked":  # no number before its sample is checked, or from rows that are not openings
            pay |= {basis: {**dict.fromkeys(pay[basis]), "note": "", "current": pay[basis]["current"]} for basis in ("base", "total")}
            pay.pop("floor_share", None)
        read = checks["education"]["status"] == "checked"
        out = {**m, "openings": openings, "openings_text": rules.count_text(openings, len(again), len(ask)), "pay": pay, "waiting": waiting, "stopped": stopped, "estimate": None, "text": ""}
        out["education"] = {
            "own": own,
            "read": len(texted),
            "enough": enough if read else None,
            "levels": dict(Counter(rules.LEVELS[r["education"]["level"]] for r in texted)) if read else {},
            "checked": read,
            "onet": report["occupations"].get(m["soc"], {}).get("education", {}),
        }
        if not (openings["found"] or again or ask):
            # No posting found is a limit of the sources, never a 0% chance.
            out["text"] = f"{m['name']}: no opening found here in the sources read, so there is no estimate. It does not mean that there are no jobs."
        elif stopped:
            out["text"] = f"{m['name']}: not shown. {rules.WRONG_MAX} or more sample rows were wrong for {', '.join(stopped)}. Change the job titles of this meaning and check again."
        elif waiting:
            out["text"] = f"{m['name']}: not checked. Label the samples first: {', '.join(waiting)}."
        else:
            here = [*good, *again, *ask]
            most = openings["high"] + len(again) + len(ask)  # the low end leaves the "ask first" jobs out
            recent = sum(1 for r in here if r["posted_ms"] and now_ms - r["posted_ms"] <= 30 * DAY * 1000) / len(here) if here else 0
            new = most * recent * inputs["weeks"] / (52 / 12)
            low = high = 1.0
            for a, b in shares:
                low, high = low * a, high * b
            inputs |= {"jobs_low": int((openings["low"] + len(again)) * low), "jobs_high": math.ceil((most + new) * high - 1e-9)}
            if not inputs["jobs_high"] and any(_may_fit(r, report) for r in [*mine, *ask]):
                inputs["jobs_high"] = 1  # the shares come from all countries; an opening here that fits still counts
            if not most:
                out["text"] = f"{m['name']}: every sample row was wrong, so no opening counts here. Change the job titles of this meaning and check again."
            elif inputs["jobs_high"]:
                out["estimate"] = rules.estimate(inputs)
                out["text"] = rules.verdict_text(m["name"], out["estimate"], inputs)
            else:
                limits = [words for key, words in (("education", "the education you have now"), ("pay_floor", "your pay floor")) if key in inputs]
                out["text"] = f"{m['name']}: openings here: {out['openings_text']}, and none fits {' and '.join(limits) or 'the place you asked for'}."
        out["inputs"] = inputs
        out["gaps"] = _gaps(m, texted, report, {rule for rule, c in checks.items() if c["status"] == "checked"})
        out["first_step"] = _first_step(m["name"], out["gaps"])
        out["stop_after"] = rules.stop_line(screen["low"] * switch[0], screen["high"] * switch[1])
        out["state"] = "estimate" if out["estimate"] else "not shown" if stopped else "not checked" if waiting else "no estimate"
        if stopped:  # nothing that rests on the withheld value looks finished
            out |= {"gaps": [], "first_step": "", "stop_after": None}
        verdicts.append(out)
    return {"verdicts": verdicts, "checks": checks, "screen_rate": screen, "unread": _unread(report)}


def ask_first(report: dict[str, Any]) -> list[dict[str, Any]]:
    """Jobs whose label and text disagree about who can apply, without those a person marked wrong."""
    return [r for r in _ask_jobs(report["rows"], report["question"]["country"]) if r["id"] not in _wrong(report)["ask-first"]]


def _unread(report: dict[str, Any]) -> list[str]:
    q, rows = report["question"], report["rows"]
    failed = [b for b in report["boards"] if b["error"]]
    out = [f"{len(failed)} of {len(report['boards'])} job sources could not be read: {', '.join(b['name'] for b in failed[:12])}."] if failed else []
    silent = sum(not r["has_text"] for r in rows)
    if silent:
        out.append(f"{silent} of {len(rows)} postings came without their text, so their education and tools are unknown.")
    jobs = _jobs([r for r in rows if r["has_text"]], q["country"])
    biggest = Counter(strategy.company_key(r["company"]) for r in jobs).most_common(1)
    if biggest and biggest[0][1] * 4 > len(jobs):
        out.append(f"One company wrote {biggest[0][1]} of the {len(jobs)} jobs read, so the education and tool shares lean toward it.")
    if ask := ask_first(report):
        words = "1 job is open here by its label, but its text opens it" if len(ask) == 1 else f"{len(ask)} jobs are open here by their label, but their text opens them"
        out.append(f"{words} to another country only. The low end of a count leaves such a job out and the high end counts it. Ask the employer first.")
    bare = sum(any(not p["currency"] for p in r["pay"]) for r in rows)
    if bare:
        out.append(f'{bare} postings give pay with a bare "$". The currency is unknown, so that pay is not used.')
    if q["country"] not in ("CA", "SE"):
        out.append("No national job bank was read for this country. The counts come from tech company boards and Hacker News, so they are too low for most other jobs.")
    else:
        out.append("The national job bank gives only its first results for each meaning, so the real number of openings can be higher.")
    if not report["private"].get("education"):
        out.append("Your education is not set, so no verdict says if it is enough: careerbrew jobs profession set --set education=bachelor")
    me = report["private"]
    typed_total = me.get("current_total") and not me.get("current_total_currency")
    if not me.get("currency") and (typed_total or any(me.get(k) for k in ("current_base", "pay_floor"))):
        out.append(f"Your pay has no currency, so it was read as {rules.COUNTRIES[q['country']][1]}: careerbrew jobs profession set --set currency=CAD")
    if not report["private"].get("pay_floor"):
        out.append("Your pay floor is not set, so no verdict includes pay: careerbrew jobs profession set --set pay_floor=100000")
    return [
        *out,
        "The subject of a degree is not checked, only its level.",
        "A licence or registration that the job needs is not checked. Look at the regulator for this country.",
        "O*NET describes jobs in the United States. It can differ here.",
        "A sample finds wrong rows. It cannot find postings that the search missed.",
        "Months without a posting date count as no new jobs.",
    ]


# ---------- the report ----------


def _folder():
    return paths.sub("jobs", "profession", "x").parent


def saved() -> list[str]:
    folder = _folder()
    return sorted(p.stem for p in folder.glob("*.json")) if folder.is_dir() else []


def load(ref: str = "latest") -> dict[str, Any]:
    ids = saved()
    newest = max((store.read_json(_folder() / f"{i}.json") for i in ids), key=lambda r: r["at"], default=None) if ref == "latest" else None
    if ref in ids:
        newest = store.read_json(_folder() / f"{ref}.json")
    if newest is None:
        raise ProfessionError("no such report" if ids else "no report yet: careerbrew jobs profession check --from <job> --to <job> --country CA")
    newest["result"] = compute(newest)  # an older report has no newer fields, and its rows and labels are enough
    return newest


def save(report: dict[str, Any]) -> dict[str, Any]:
    report["result"] = compute(report)
    store.write_json(_folder() / f"{report['id']}.json", report)
    checks = report["result"]["checks"].values()
    events.emit("jobs.profession", action="save", rows=len(report["rows"]), meanings=len(report["question"]["meanings"]), checked=sum(c["status"] == "checked" for c in checks), rules=len(checks))
    return report


def collect(source: str, target: str, country: str, place: str, given: Sequence[str] = (), fresh: bool = False, reader: Callable[..., dict[str, Any]] = read_postings) -> dict[str, Any]:
    """Read public facts and draw samples for one question, without opening or saving a report."""
    country, place = country.upper(), place.lower()
    if country not in rules.COUNTRIES:
        raise ProfessionError(f"country must be one of: {', '.join(rules.COUNTRIES)}")
    if place not in rules.PLACES:
        raise ProfessionError(f"place must be one of: {', '.join(rules.PLACES)}")
    if not source.strip() or not target.strip():
        raise ProfessionError("name both professions")
    privacy.assert_clean("\n".join([source, target, *given]), "a public job search")
    unread: list[dict[str, Any]] = []

    def read(name: str, get: Callable[[], Any]) -> Any:
        try:
            return get()
        except (OSError, ValueError, KeyError, RuntimeError, subprocess.SubprocessError) as exc:
            unread.append({"name": name, "provider": "", "read": 0, "error": type(exc).__name__})
            return {}

    table = read("O*NET 31.1", lambda: occupations(fresh))
    question = {"from": source.strip(), "to": target.strip(), "country": country, "place": place, "meanings": meanings(target.strip(), given, table), "from_soc": next(iter(find_occupations(source, table)), "")}
    at = calendar.now_utc().isoformat(timespec="seconds")
    reply = reader(question, fresh)
    rates = read("Bank of Canada rates", lambda: store.cached(["profession-rates", RATES], _rates, 0 if fresh else DAY)[0])
    seed = store.digest(question)[:8]
    report: dict[str, Any] = {
        "version": 1,
        "id": f"{at[:10]}-{seed}",
        "at": at,
        "question": question,
        "boards": [*reply["boards"], *unread],
        "rates": rates,
        "occupations": {s: {k: table[s][k] for k in ("title", "education", "knowledge")} for s in {question["from_soc"], *(m["soc"] for m in question["meanings"])} if s in table},
        "rows": rows_from(reply, question, table),
        "sources": [{"name": n, "url": u, "terms": t} for n, (u, t) in LICENCES.items()],
    }
    return {**report, "samples": {rule: rules.sample(rows, rule, seed) for rule, rows in _rule_rows(report).items()}}


def check(source: str, target: str, country: str, place: str, given: Sequence[str] = (), fresh: bool = False, reader: Callable[..., dict[str, Any]] = read_postings) -> dict[str, Any]:
    report = collect(source, target, country, place, given, fresh, reader)
    report["private"] = private_inputs()
    seed, country = report["id"][-8:], report["question"]["country"]
    kept = {key: label for ref in saved() if ref.endswith(seed) for key, label in _labels(load(ref)).items()}
    report["labels"] = [[*key, value] for key, value in kept.items()]
    for rule, rows in report["samples"].items():
        for r in rows:
            r["label"] = kept.get((rule, r["id"], claim(rule, r, country)), "")
    return save(report)


def _labels(report: dict[str, Any]) -> dict[tuple[str, str, str], str]:
    """Every label of this question: those of rows that left the sample, then those of the sample."""
    country = report["question"]["country"]
    kept = {(rule, i, said): value for rule, i, said, value in report.get("labels", [])}
    return kept | {(rule, r["id"], claim(rule, r, country)): r["label"] for rule, rows in report["samples"].items() for r in rows if r["label"]}


def label(ref: str, rule: str, letters: str) -> dict[str, Any]:
    """One letter per sample row, in order: r (right), w (wrong), - (not read). Then every number is computed again."""
    report = load(ref)
    rows = report["samples"].get(rule)
    if rows is None:
        raise ProfessionError(f"rule must be one of: {', '.join(report['samples'])}")
    if len(letters) != len(rows) or set(letters) - set("rw-"):
        raise ProfessionError(f"give {len(rows)} letters for {rule}: r (right), w (wrong) or - (not read)")
    for row, letter in zip(rows, letters, strict=True):
        row["label"] = {"r": "right", "w": "wrong", "-": ""}[letter]
    here = {(rule, r["id"]) for r in rows}
    report["labels"] = [k for k in report.get("labels", []) if (k[0], k[1]) not in here]  # a cleared label stays cleared
    return save(report)


def mark(ref: str, rule: str, marks: dict[str, str]) -> dict[str, Any]:
    """Marks by row id. A row that is not named keeps its label, so a page that was read earlier erases nothing."""
    rows = load(ref)["samples"].get(rule, [])
    if not marks:
        raise ProfessionError("mark at least one row first")
    if set(marks) - {r["id"] for r in rows}:
        raise ProfessionError("the sample changed since this page was read; load the page again, then mark the rows")
    if set(marks.values()) - set("rw-"):
        raise ProfessionError("a mark is r (right), w (wrong) or - (not read)")
    return label(ref, rule, "".join(marks.get(r["id"], {"right": "r", "wrong": "w"}.get(r["label"], "-")) for r in rows))


def claim(rule: str, row: dict[str, Any], country: str) -> str:
    """What the rule says about this row: the sentence a person marks right or wrong."""
    if rule == "education":
        e = row["education"]
        return f'needs: {rules.LEVELS[e["level"]]} | "{e["quote"]}"'
    if rule == "pay":
        found = [(basis, p) for basis in ("base", "total") if (p := rules.pay_here(row["pay"], country, basis))]
        return " | ".join(f'{basis} pay here: {p["low"]:,} to {p["high"]:,} {p["currency"]} | "{p["quote"]}"' for basis, p in found)
    if rule == "ask-first":
        return f'closed to you, another country only | "{row["why_not"].removeprefix(rules.ASK_FIRST)}"'
    if rule == "tools":
        return f"asks for: {', '.join(row['tools'])}"
    return f"an opening for {rule.partition(':')[2]} here, {row['workplace'] or 'workplace not stated'} | {row['location'][:120]}"


# ---------- the web page ----------

WEB_INPUTS = ("education", "pay_floor", "current_base", "currency")


def view() -> dict[str, Any]:
    """The newest report as the Job hunt page shows it. Its tables are the ones of the report page, so both show the same numbers."""
    from .. import runs

    me = private_inputs()
    out: dict[str, Any] = {
        "report": None,
        "me": {k: me[k] for k in WEB_INPUTS if k in me},
        "countries": [[code, words[0]] for code, words in rules.COUNTRIES.items()],
        "places": list(rules.PLACES),
        "levels": list(rules.LEVELS),
    }
    if not saved():
        return out
    rep = load()
    q, checks = rep["question"], rep["result"]["checks"]
    out["report"] = {
        "id": rep["id"],
        "at": rep["at"],
        "question": {k: q[k] for k in ("from", "to", "country", "place")} | {"meanings": [f"{m['name']}={','.join(m['titles'])}" + (f"@{m['soc']}" if m["soc"] else "") for m in q["meanings"]]},
        "verdicts": [
            {"name": v["name"], "text": v["text"], "first_step": v["first_step"], "stop_after": v["stop_after"], "state": v["state"], "estimate": v["estimate"] and rules.range_text(v["estimate"])} for v in rep["result"]["verdicts"]
        ],
        "tables": [{"title": t.title, "headers": t.headers, "rows": t.rows, "empty": t.empty} for t in runs.profession_switch(rep).tables if not t.title.startswith("Sample for ")],
        "samples": [
            {
                "rule": rule,
                "status": checks[rule]["status"],
                "right": checks[rule]["right"],
                "labelled": checks[rule]["labelled"],
                "rows": [{**{k: r[k] for k in ("id", "company", "title", "url", "label")}, "claim": claim(rule, r, q["country"])} for r in rows],
            }
            for rule, rows in rep["samples"].items()
        ],
    }
    return out


def act(body: dict[str, Any]) -> dict[str, Any]:
    """The page's two controls: `check` asks the question (your side is saved first), `label` saves the marked rows of one sample."""
    if body.get("action") == "check":
        for key, value in dict(body.get("me") or {}).items():
            if key not in WEB_INPUTS:
                raise ProfessionError(f"use one of: {', '.join(WEB_INPUTS)}")
            set_input(f"{key}={value}")
        check(str(body.get("from") or ""), str(body.get("to") or ""), str(body.get("country") or "CA"), str(body.get("place") or "any"), [str(m) for m in body.get("meanings") or []], bool(body.get("fresh")))
    elif body.get("action") == "label":
        mark(str(body.get("id") or "latest"), str(body.get("rule") or ""), {str(k): str(v) for k, v in dict(body.get("marks") or {}).items()})
    else:
        raise ProfessionError("send action check or label")
    return view()
