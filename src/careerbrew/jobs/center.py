"""The job-search command center (US-117): one page that answers "where is my search, and what do I do next?".

It reads only what careerbrew already keeps in the data folder, so any user gets the page from their own data:

- the target: the nearest upcoming goal of kind `job-search` (its title and date: the day the new job starts),
  plus `jobs/target.yaml` for the notice period, the longest gap between jobs, and the stage lead times;
- the timeline: milestones planned back from the start day (offer, onsites, screens, applications);
- ranked companies: the tiers you chose in the season strategy (`jobs/strategy.json`, computed again in memory
  when a career-ops report or liveness verdict is newer: `strategy.current`), by expected value;
- latest openings: career-ops evaluation reports (`<data root>/career-ops/reports`), best score first; a posting
  career-ops's liveness check last found closed (`data/liveness-checks.tsv`) is marked and goes last; and the last
  scan with its inbox (`career-ops/data/scan-history.tsv` and `pipeline.md`: a scan writes no report);
- this week's job news: the newest `out/reports/job-trends-<YYYY-MM-DD>.html` page (any agent or task may write it);
- the pipeline: the funnel and stage pass rates of every application (career-ops's tracker, the source of truth,
  plus `jobs log` and the Notion import; `strategy.application_rows`), and each live application;
- hours: this week against the planned pace (`jobs search-start`, `jobs hours`, careerbrew's own clocks), and
  income per hour when that metric exists;
- the next 3 actions, picked from all of the above.

Reading it writes nothing: no file, no event (a read must not move `/api/changes`, AGENTS.md Gotchas 2026-10-22).
It is job-hunt data at `/api/jobs/search`, so the web app refuses it on a corporate-role machine (`server.JOB_PATHS`).
"""

from __future__ import annotations

import argparse
import functools
import json
import math
import re
import shlex
from datetime import date, datetime, timedelta
from html.parser import HTMLParser
from pathlib import Path
from typing import Any, NoReturn

from .. import calendar, goals, paths, store
from . import career_ops, search, strategy, switch_report

# `jobs/target.yaml`: every key is optional; a missing or bad value uses the default (and is named in `problems`).
TARGET_DEFAULTS: dict[str, tuple[float, float, float]] = {  # key: (default, low, high), in weeks
    "notice_weeks": (2, 0, 26),  # notice to give your current employer after you accept an offer
    "max_gap_weeks": (0, 0, 52),  # the longest break you accept between the old job and the new one
    "negotiate_weeks": (1, 0, 8),  # from the last onsite to a signed offer
    "loop_weeks": (3, 1, 12),  # from the first screen to the last onsite
    "response_weeks": (2, 0, 12),  # from an application to its first screen
}
LIVE_STAGES = ("applied", "screen", "onsite", "offer")
FOLLOW_UP_DAYS = 7  # a live application with no change for this long gets a follow-up action
PREP_STAGES = ("screen", "onsite")  # a live stage with an interview ahead gets a prep action
PREP_DAYS = 14  # a screen or onsite logged within this many days still has its interview ahead
STALE_DAYS = 7  # postings or job news older than this get a refresh action
NEWS_GLOB = "job-trends-*.html"
NEWS_NAME = re.compile(r"job-trends-(\d{4}-\d{2}-\d{2})\.html")
TIER_ORDER = {"dream": 0, "target": 1, "practice": 2}
SWITCH_GLOB = "job-switch-*.json"
SWITCH_NAME = re.compile(r"job-switch-(\d{4}-\d{2}-\d{2})\.json")
FIT_PARTS = ("pay", "ai", "dev", "world", "remote")  # goal-fit points, 0 to 2 each, out of 10
RANKED = ("yes", "region")  # the rows the shortlist ranks; each needs an https proof page
CANADA = (*RANKED, "ask", "no")  # can the owner work remote from their country: named, a region that holds it, unknown, no
TEXT_MAX = 600


def _today() -> date:
    return calendar.now().date()


def _iso(d: date | None) -> str | None:
    return d.isoformat() if d else None


def _day(text: Any) -> date | None:
    try:
        return date.fromisoformat(str(text)[:10])
    except ValueError:
        return None


# ---------- target and timeline ----------


def target_settings() -> tuple[dict[str, float], list[str]]:
    """The `jobs/target.yaml` values with defaults, and the keys that were not valid (named, never their values)."""
    raw = store.read_yaml(paths.data_root() / "jobs" / "target.yaml", {}) or {}
    raw = raw if isinstance(raw, dict) else {}
    out: dict[str, float] = {}
    problems: list[str] = []
    for key, (default, low, high) in TARGET_DEFAULTS.items():
        value = raw.get(key, default)
        try:
            n = float(value)
        except (TypeError, ValueError):
            n = math.nan
        if isinstance(value, bool) or not math.isfinite(n) or not low <= n <= high:
            problems.append(f"{key} must be a number of weeks from {low:g} to {high:g}")
            n = float(default)
        out[key] = n
    return out, problems


def target_goal(today: date | None = None) -> dict[str, Any] | None:
    """The nearest job-search goal still ahead (else the first undated one): its title is the role, its date the start."""
    t = (today or _today()).isoformat()
    queue = [g for g in goals.load()["queue"] if g.get("kind") == "job-search"]
    ahead = sorted((g for g in queue if g.get("date") and g["date"] >= t), key=lambda g: g["date"])
    return ahead[0] if ahead else next((g for g in queue if not g.get("date")), None)


def timeline(start: date | None, s: dict[str, float], today: date) -> list[dict[str, Any]]:
    """Milestones planned back from the start day, latest last; each is `done` (past), `next`, or `later`."""
    if start is None:
        return []
    weeks = lambda n: timedelta(days=round(n * 7))  # noqa: E731
    offer = start - weeks(s["notice_weeks"])
    onsite = offer - weeks(s["negotiate_weeks"])
    screen = onsite - weeks(s["loop_weeks"])
    apply = screen - weeks(s["response_weeks"])
    rows = [
        ("apply", "Applications out to your target companies", apply),
        ("screen", "First screens done", screen),
        ("onsite", "Last onsites done", onsite),
        ("offer", "Offer signed; give notice", offer),
    ]
    if s["max_gap_weeks"] > 0:
        rows.append(("leave", "Earliest last day at your current job (longest gap you accept)", start - weeks(s["max_gap_weeks"])))
    rows.append(("start", "First day at the new job", start))
    rows.sort(key=lambda r: r[2])
    out: list[dict[str, Any]] = []
    seen_next = False
    for mid, label, d in rows:
        state = "done" if d < today else ("later" if seen_next else "next")
        seen_next = seen_next or state == "next"
        out.append({"id": mid, "label": label, "date": d.isoformat(), "days": (d - today).days, "state": state})
    return out


def _plan_end(sw: dict[str, Any] | None) -> date | None:
    """The last day of the plan the owner follows (issue 825): the job-switch file's study plan when it has weeks
    (its last week's Sunday), else the generic week plan from `jobs plan`."""
    if sw and sw["weeks"]:
        last = _day(sw["weeks"][-1]["date"])
        return last + timedelta(days=6) if last else None
    plan = search.plan() or {}
    return _day((plan.get("weeks") or [{}])[-1].get("to")) if plan.get("weeks") else None


def _target(today: date, sw: dict[str, Any] | None = None) -> dict[str, Any]:
    s, problems = target_settings()
    goal = target_goal(today)
    start = _day(goal.get("date")) if goal else None
    milestones = timeline(start, s, today)
    plan_end = _plan_end(sw)
    offer_by = next((_day(m["date"]) for m in milestones if m["id"] == "offer"), None)
    late_days = (plan_end - offer_by).days if plan_end and offer_by else None
    return {
        "role": goal.get("title") if goal else None,
        "start": _iso(start),
        "weeks_left": round((start - today).days / 7, 1) if start else None,
        "settings": s,
        "problems": problems,
        "milestones": milestones,
        "plan_end": _iso(plan_end),
        "plan_late_days": late_days if late_days and late_days > 0 else 0,
    }


# ---------- companies and openings ----------


def _latest_stage(rows: list[dict[str, Any]] | None = None) -> dict[str, dict[str, Any]]:
    """The newest stage per company (`strategy.company_key`), from the career-ops tracker, `jobs log` and the Notion import.
    `origin` says which one tracks it, so a follow-up names that tracker's step."""
    latest: dict[str, dict[str, Any]] = {}
    for r in strategy.application_rows() if rows is None else rows:
        name = str(r.get("company") or "").strip()
        if not name or r.get("stage") not in strategy.STAGES:
            continue
        key = strategy.company_key(name)
        if key not in latest or str(r.get("at") or "") >= str(latest[key].get("at") or ""):
            latest[key] = {"company": name, "stage": r["stage"], "at": str(r.get("at") or ""), "tier": r.get("tier") or (latest.get(key) or {}).get("tier"), "origin": r.get("origin") or "user"}
    return latest


def _companies(plan: dict[str, Any], latest: dict[str, dict[str, Any]]) -> tuple[list[dict[str, Any]], bool]:
    """Chosen companies by expected value (P(offer) x Want); with none chosen, the strategy's suggestions."""
    tiers = plan.get("tiers") or {}
    chosen = any(tiers.get(t) for t in TIER_ORDER)
    pool = tiers if chosen else (plan.get("suggested") or {})
    rows: dict[str, dict[str, Any]] = {}
    for tier in TIER_ORDER:
        for r in pool.get(tier) or []:
            name = str(r.get("company") or "")
            if not name:
                continue
            ev = r.get("ev")
            row = {
                "company": name,
                "tier": tier,
                "title": r.get("title"),
                "want": r.get("want"),
                "ev": ev if isinstance(ev, int | float) else None,
                "url": r.get("url"),
                "stage": (latest.get(strategy.company_key(name)) or {}).get("stage"),
                "expired": bool(r.get("expired")),
            }
            old = rows.get(strategy.company_key(name))
            if old is None or (row["ev"] or row["want"] or 0) > (old["ev"] or old["want"] or 0):
                rows[strategy.company_key(name)] = row
    ranked = sorted(rows.values(), key=lambda r: (-(r["ev"] if r["ev"] is not None else (r["want"] or 0)), TIER_ORDER[r["tier"]], r["company"]))
    return ranked[:12], chosen


def _openings(today: date, apps: list[dict[str, Any]] | None = None) -> dict[str, Any]:
    """career-ops evaluation reports, best score first. `scanned` is the newest report's file date; `scan` is the
    last scan's date and the inbox postings it left to evaluate."""
    folder = career_ops.data_root() / "reports"
    stamps = [f.stat().st_mtime for f in folder.glob("*.md")] if folder.is_dir() else []
    scanned = datetime.fromtimestamp(max(stamps), tz=calendar.local_tz()).date() if stamps else None
    picked, spent = strategy.chosen(), strategy.used_companies(rows=apps)
    checks = career_ops.liveness()
    rows = [
        {
            "id": r["id"],
            "company": r["company"],
            "title": r["role"],
            "where": r.get("posting_location", ""),
            "advertised_comp": r.get("advertised_comp"),
            "remote": False,
            "pay": None,
            "want": round(r["score"] * 20.0, 1),
            "url": r["url"],
            "source": "career-ops",
            "chosen": picked.get(r["id"]),
            "spent": strategy.company_key(r["company"]) in spent,
            "expired": career_ops.expired(r["url"], checks),
        }
        for r in career_ops.reports()
        if r["score"] is not None
    ]
    rows.sort(key=lambda r: (r["spent"] or r["expired"], -r["want"], r["company"], r["id"]))
    state = career_ops.scan_state()
    # The scan's own files date it; with none (reports evaluated one by one), the newest report stands in.
    last = datetime.fromtimestamp(state["mtime"], tz=calendar.local_tz()).date() if state["mtime"] is not None else scanned
    return {
        "scanned": _iso(scanned),
        "days_old": (today - scanned).days if scanned else None,
        "scan": {"date": _iso(last), "days_old": (today - last).days if last else None, "pending": state["pending"]},
        "total": len(rows),
        "by_source": {"career-ops": len(rows)} if rows else {},
        "rows": rows[:8],
    }


# ---------- this week's job news ----------


class _Sections(HTMLParser):
    """The page title and each `<h2>` section with its first list items or paragraphs, as plain text."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.title = ""
        self.sections: list[dict[str, Any]] = []
        self._tag: str | None = None
        self._buf: list[str] = []
        self._skip = 0

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        if tag in ("script", "style"):
            self._skip += 1
        elif tag in ("title", "h1", "h2", "li", "p") and self._tag is None:
            self._tag, self._buf = tag, []

    def handle_endtag(self, tag: str) -> None:
        if tag in ("script", "style"):
            self._skip = max(0, self._skip - 1)
            return
        if tag != self._tag:
            return
        text = " ".join("".join(self._buf).split())[:240]
        self._tag = None
        if not text:
            return
        if tag in ("title", "h1"):
            self.title = self.title or text
        elif tag == "h2":
            self.sections.append({"heading": text, "items": []})
        elif self.sections and len(self.sections[-1]["items"]) < 3:
            self.sections[-1]["items"].append(text)

    def handle_data(self, data: str) -> None:
        if self._tag and not self._skip:
            self._buf.append(data)


def news(today: date) -> dict[str, Any] | None:
    """The newest job news page in `out/reports/` (named job-trends-<YYYY-MM-DD>.html), read as plain text."""
    folder = paths.data_root() / "out" / "reports"
    pages = sorted((m.group(1), p) for p in folder.glob(NEWS_GLOB) if (m := NEWS_NAME.fullmatch(p.name)) and _day(m.group(1))) if folder.is_dir() else []
    if not pages:
        return None
    day, page = pages[-1]
    parsed = _Sections()
    parsed.feed(_read(page))
    when = _day(day)
    return {"date": day, "days_old": (today - when).days if when else None, "title": parsed.title or "Job news", "sections": parsed.sections[:8], "file": f"out/reports/{page.name}"}


def _read(page: Path) -> str:
    return (store.read_text(page, create_key=False) or "")[:2_000_000]


# ---------- job switch: ranked shortlist and study plan ----------


def _text(v: Any) -> str:
    return " ".join(str(v).split())[:TEXT_MAX] if isinstance(v, (str, int, float)) and not isinstance(v, bool) else ""


def _link(v: Any) -> str | None:
    t = _text(v)
    return t if t.startswith("https://") else None  # never a javascript: or a local link


def _fit(v: Any) -> dict[str, int] | None:
    if not isinstance(v, dict):
        return None
    out = {}
    for k in FIT_PARTS:
        n = v.get(k)
        if not isinstance(n, int) or isinstance(n, bool) or not 0 <= n <= 2:
            return None
        out[k] = n
    return out


# A company that misses one of the owner's must-haves stays on the list but ranks below every company that meets them all:
# "post" (no matching post open today), then "pay" (posted pay below the floor) last.
MISSES = ("post", "pay")
TEXT_KEYS = ("role", "fit_note", "where_remote", "canada_label", "canada_note", "evidence", "when", "pay", "rounds", "judge", "ai", "prep", "story", "next", "stage", "loop_source_kind")


def _company(row: Any, i: int, problems: list[str]) -> dict[str, Any] | None:
    name = _text(row.get("company")) if isinstance(row, dict) else ""
    fit = _fit(row.get("fit")) if isinstance(row, dict) else None
    canada = row.get("canada") if isinstance(row, dict) else None
    if not name or fit is None or canada not in CANADA:
        bad = "company" if not name else "fit" if fit is None else "canada"
        problems.append(f"companies[{i}]: {bad} is missing or wrong")
        return None
    pay_known = row.get("pay_known") is True
    if not pay_known:
        fit["pay"] = 0
    out: dict[str, Any] = {"company": name, "fit": fit, "score": sum(fit.values()), "canada": canada, "pay_known": pay_known}
    out |= {k: _text(row.get(k)) for k in TEXT_KEYS}
    out["canada_url"], out["loop_source"] = _link(row.get("canada_url")), _link(row.get("loop_source"))
    if canada in RANKED and out["canada_url"] is None:  # a ranked row needs its proof page (issue 708)
        problems.append(f"companies[{i}]: canada_url is missing or not an https link")
    out["post_date"], out["ask_by"], out["checked"] = (_iso(_day(row.get(k))) if row.get(k) else None for k in ("post_date", "ask_by", "checked"))
    misses = row.get("misses", [])
    if not isinstance(misses, list) or any(m not in MISSES for m in misses):
        problems.append(f"companies[{i}]: misses is wrong")
        misses = []
    out["misses"] = [m for m in MISSES if m in misses]
    for k in CELL_KEYS:  # the table cell keeps about 15 words; the company card shows the whole text
        out[f"{k}_cell"] = _cell(out[k])
    return out


CELL_KEYS = ("where_remote", "when")
CELL_WORDS = 15


def _cell(text: str) -> str:
    words = text.split()
    return text if len(words) <= CELL_WORDS else " ".join(words[:CELL_WORDS]) + " …"


# The three interview-loop parts every study plan must drill (Dunlosky et al. 2013: practice what is tested).
LOOP_PARTS = {"system_design": "system design", "behavioral": "behavioral (scope and influence)", "deep_dive": "technical deep dive"}
COVERAGE_MISSING = "loop_coverage: missing; say which weeks drill system design, behavioral and technical deep dive"
RULES_MISSING = "learning_rules: missing; cite the learning rule each practice follows"


def _coverage(data: dict[str, Any], weeks: list[dict[str, Any]], problems: list[str]) -> list[dict[str, Any]]:
    v = data.get("loop_coverage")
    if not isinstance(v, dict):
        if weeks:
            problems.append(COVERAGE_MISSING)
        return []
    known = {w["week"] for w in weeks}
    out = []
    for key, name in LOOP_PARTS.items():
        raw = v.get(key)
        raw = raw if isinstance(raw, list) else []
        for j, n in enumerate(raw):
            if not _whole(n):
                problems.append(f"loop_coverage.{key}: entry {j} is not a whole week number")
        nums = [n for n in raw if _whole(n)]
        if not raw:
            problems.append(f"loop_coverage: no week drills {name}")
        for n in nums:
            if n not in known:
                problems.append(f"loop_coverage.{key}: week {n} is not in the plan")
        out.append({"part": key, "name": name, "weeks": sorted({n for n in nums if n in known})})
    return out


def _rules(data: dict[str, Any], weeks: list[dict[str, Any]], problems: list[str]) -> list[dict[str, Any]]:
    v = data.get("learning_rules")
    if not isinstance(v, list) or not v:
        if weeks:
            problems.append(RULES_MISSING)
        return []
    out = []
    for i, r in enumerate(v):
        rule = _text(r.get("rule")) if isinstance(r, dict) else ""
        source = _link(r.get("source")) if isinstance(r, dict) else None
        if not rule:
            problems.append(f"learning_rules[{i}]: rule is missing")
            continue
        if source is None:
            problems.append(f"learning_rules[{i}]: source is missing or not an https link")
        out.append({"rule": rule, "cite": _text(r.get("cite")), "source": source})
    return out


def _list(data: dict[str, Any], key: str) -> list[Any]:
    v = data.get(key)
    return v if isinstance(v, list) else []


MEASURE_KEYS = ("metric", "baseline", "target", "pivot", "command")
PHASE_KEYS = ("weeks", "dates", "stage", "do", "check")


def _command_problem(command: str) -> str | None:
    """Why a measure's command cannot run, named without its text; None when careerbrew's own parser accepts it."""
    try:
        argv = shlex.split(command)
    except ValueError:
        argv = []
    if len(argv) < 2 or argv[0] != "careerbrew":
        return "the command is not a careerbrew command"
    return None if _parses(tuple(argv[1:])) else "careerbrew does not know this command or one of its arguments"


class _Refused(Exception):
    pass


def _refuse(*_a: Any, **_k: Any) -> NoReturn:
    raise _Refused


@functools.lru_cache(maxsize=1)
def _parser() -> Any:
    """The CLI parser, made silent: an error, --help or exit raises instead of printing or exiting."""
    from ..cli import build_parser  # late: the CLI imports this module

    root = build_parser()  # once per process: a build costs about 0.2 s of CPU
    todo = [root]
    while todo:  # this parser instance only; never the process's stdout or stderr, which the web app may capture
        p = todo.pop()
        p.error = p.exit = p.print_help = p.print_usage = _refuse  # type: ignore[method-assign]
        todo += [sp for a in p._actions if isinstance(a, argparse._SubParsersAction) for sp in a.choices.values()]
    return root


@functools.lru_cache(maxsize=64)
def _parses(argv: tuple[str, ...]) -> bool:
    """Whether the CLI parser accepts argv; it only parses, it never runs the command."""
    try:
        args = _parser().parse_args(list(argv))
    except (_Refused, SystemExit):  # an unknown command, a bad choice, or --help
        return False
    return getattr(args, "fn", None) is not None  # a group with no action under it is not a command


def _whole(v: Any) -> bool:
    return isinstance(v, int) and not isinstance(v, bool)


def _hours_ok(v: Any) -> bool:
    """A week's planned hours: a finite number above 0 (issue 829). Text, zero or a negative value is a plan problem."""
    return isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v) and v > 0


def _week(row: Any, today: date) -> dict[str, Any] | None:
    start = _day(row.get("date")) if isinstance(row, dict) else None
    if start is None or not _whole(row.get("week")):
        return None
    hours = row.get("hours")
    now = start <= today < start + timedelta(days=7)
    return {
        "week": row["week"],
        "date": start.isoformat(),
        "stage": _text(row.get("stage")),
        "main": _text(row.get("main")),
        "side": _text(row.get("side")),
        "check": _text(row.get("check")),
        "hours": hours if _hours_ok(hours) else None,
        "now": now,
    }


PLAN_PARTS = ("weeks", "phases", "measures", "open_questions", "resources", "loop_coverage", "learning_rules", "before_start")


def _load(page: Path) -> dict[str, Any] | None:
    """One job-switch file as a version 1 object, else None."""
    try:
        data = json.loads(_read(page) or "null")
    except (ValueError, RecursionError):  # a deeply nested file is broken too, never a server error
        return None
    return data if isinstance(data, dict) and data.get("version") == 1 else None


def _borrow(data: dict[str, Any], older: list[Path], out: dict[str, Any]) -> None:
    """Issue 823: the shortlist skill re-run writes a newer file with companies only, and the strategy skill may
    write one with a plan only. A part the newest file lacks (its companies, or its study plan: no weeks) comes
    whole from the newest older file that has it, and the page names that file, so the plan and its target stay."""
    for marker, keys, notes, said in (
        ("companies", ("companies",), out["problems"], "it has no companies, so they come from {}: copy them into this file"),
        ("weeks", PLAN_PARTS, out["plan_problems"], "it has no study plan, so the plan comes from {}: copy that plan into this file"),
    ):
        if _list(data, marker):
            continue
        for page in reversed(older):
            old = _load(page)
            if old is not None and _list(old, marker):
                data.update({k: old.get(k) for k in keys})
                notes.append(said.format(page.name))
                break


def switch(today: date, weekly_hours: float | None = None) -> dict[str, Any] | None:
    """The newest job-switch file in `out/reports/` (job-switch-<YYYY-MM-DD>.json, written by the
    careerbrew-company-shortlist and careerbrew-switch-strategy skills; a part it lacks comes from an older file,
    `_borrow`): the companies ranked by goal fit in code,
    the Ask-first and excluded ones apart, and the study plan with this week marked. None when there is no file.
    A week planned above the owner's saved pace (`jobs search-start`) is a plan problem."""
    folder = paths.data_root() / "out" / "reports"
    named = sorted((m.group(1), p) for p in folder.glob(SWITCH_GLOB) if (m := SWITCH_NAME.fullmatch(p.name))) if folder.is_dir() else []
    files = [(d, p) for d, p in named if _day(d)]
    bad_names = [f"{p.name}: the date in its name is not a real day, so it is not read" for d, p in named if not _day(d)]
    if not files and not bad_names:
        return None
    day, page = files[-1] if files else (None, None)
    when = _day(day) if day else None
    out: dict[str, Any] = {
        "date": day,
        "days_old": (today - when).days if when else None,
        "file": f"out/reports/{page.name}" if page else "out/reports",
        "rule": "",
        "ranked": [],
        "ask": [],
        "excluded": [],
        "counts": dict.fromkeys(CANADA, 0),
        "weeks": [],
        "this_week": None,
        "starts": None,
        "phases": [],
        "measures": [],
        "before_start": "",
        "ended": None,
        "open_questions": [],
        "resources": [],
        "loop_coverage": [],
        "learning_rules": [],
        "problems": list(bad_names),
        "plan_problems": [],
    }
    if page is None:
        return out
    data = _load(page)
    if data is None:
        out["problems"].append("the file is not a version 1 job-switch object")
        return out
    _borrow(data, [p for _, p in files[:-1]], out)
    weekly_hours = search.settings()["hours_per_week"] if weekly_hours is None else weekly_hours
    rows = _list(data, "companies")
    companies = []
    seen: set[str] = set()
    for i, r in enumerate(rows):
        c = _company(r, i, out["problems"])
        if c and c["company"].casefold() in seen:  # one row per company: a repeat is named, never shown or counted twice
            out["problems"].append(f"companies: {c['company']} is listed twice")
        elif c:
            seen.add(c["company"].casefold())
            companies.append(c)
    for c in companies:
        out["counts"][c["canada"]] += 1
    ranked = sorted((c for c in companies if c["canada"] in RANKED), key=lambda c: ("pay" in c["misses"], "post" in c["misses"], -c["score"], -c["fit"]["pay"], -c["fit"]["ai"], c["company"].lower()))
    out["ranked"] = [{**c, "rank": i + 1} for i, c in enumerate(ranked)]
    out["ask"] = sorted(({**c, "overdue": bool(c["ask_by"] and c["ask_by"] < today.isoformat())} for c in companies if c["canada"] == "ask"), key=lambda c: (c["ask_by"] or "9999", c["company"].lower()))
    out["excluded"] = sorted((c for c in companies if c["canada"] == "no"), key=lambda c: c["company"].lower())
    out["rule"] = (
        "Goal fit = Pay + AI + Dev (developer tools) + World (helps the world or creativity) + Remote (remote-first), 0 to 2 points each; Pay 0? means pay is not posted. A company with no matching post today ranks below the rest, and one whose posted pay is under your floor ranks last. Ties: pay, then AI, then name."
    )
    plan_problems: list[str] = out["plan_problems"]
    weeks = []
    for i, r in enumerate(_list(data, "weeks")):
        w = _week(r, today)
        if w is None:
            plan_problems.append(f"weeks[{i}]: week or date is missing or wrong")
        elif any(x["week"] == w["week"] for x in weeks):
            plan_problems.append(f"weeks[{i}]: week {w['week']} is listed twice")
        else:
            weeks.append(w)
            if w["hours"] is None:  # named by place and field, never by value; the target then stays the default
                plan_problems.append(f"weeks[{i}].hours: {'missing' if r.get('hours') is None else 'not a number of hours above 0'}")
            elif w["hours"] > weekly_hours:
                plan_problems.append(f"week {w['week']}: {w['hours']:g} h is over your limit of {weekly_hours:g} h a week")
    weeks.sort(key=lambda w: w["date"])
    out["weeks"] = weeks
    now = next((w for w in weeks if w["now"]), None)
    out["this_week"] = now["week"] if now else None
    out["starts"] = weeks[0]["date"] if weeks else None
    last = _day(weeks[-1]["date"]) if weeks else None
    out["ended"] = (last + timedelta(days=7)).isoformat() if last and today >= last + timedelta(days=7) else None
    for i, p in enumerate(_list(data, "phases")):
        if isinstance(p, dict):
            out["phases"].append({k: _text(p.get(k)) for k in PHASE_KEYS})
        else:
            plan_problems.append(f"phases[{i}]: not a phase")
    for i, m in enumerate(_list(data, "measures")):
        if not isinstance(m, dict):
            plan_problems.append(f"measures[{i}]: not a measure")
            continue
        row = {k: _text(m.get(k)) for k in MEASURE_KEYS}
        missing = [k for k in MEASURE_KEYS if not row[k]]
        if missing:
            plan_problems.append(f"measures[{i}]: {', '.join(missing)} missing")
        if row["pivot"] and not re.search(r"\d", row["pivot"]):
            plan_problems.append(f"measures[{i}]: the pivot has no number")
        if row["command"] and (why := _command_problem(row["command"])):  # checked apart from the pivot (issue 708)
            plan_problems.append(f"measures[{i}]: {why}")
        out["measures"].append(row)
    for i, q in enumerate(_list(data, "open_questions")):
        text = _text(q.get("question")) if isinstance(q, dict) else ""
        if not text:
            plan_problems.append(f"open_questions[{i}]: question is missing")
            continue
        by = _iso(_day(q.get("by"))) if q.get("by") else None
        out["open_questions"].append({"question": text, "next": _text(q.get("next")), "by": by, "overdue": bool(by and by < today.isoformat())})
    for i, r in enumerate(_list(data, "resources")):
        row = {k: _text(r.get(k)) for k in ("gap", "resource", "cost", "hours")} if isinstance(r, dict) else {}
        if not row.get("gap") or not row.get("resource"):
            plan_problems.append(f"resources[{i}]: gap or resource is missing")
            continue
        out["resources"].append(row | {"link": _link(r.get("link"))})
    out["loop_coverage"] = _coverage(data, weeks, plan_problems)
    out["learning_rules"] = _rules(data, weeks, plan_problems)
    out["before_start"] = _text(data.get("before_start"))
    plan_problems += switch_report.plan_gaps(out)
    return out


# ---------- pipeline and hours ----------


def _pipeline(data: dict[str, Any], latest: dict[str, dict[str, Any]], today: date) -> dict[str, Any]:
    live = []
    for row in latest.values():
        if row["stage"] not in LIVE_STAGES:
            continue
        at = search._local_day(row["at"]) if row["at"] else None  # noqa: SLF001 (the module's own day reader)
        quiet = (today - at).days if at else None
        live.append({**row, "at": _iso(at), "quiet_days": quiet, "follow_up": quiet is not None and quiet >= FOLLOW_UP_DAYS and row["stage"] != "offer"})
    live.sort(key=lambda r: (-LIVE_STAGES.index(r["stage"]), r["quiet_days"] if r["quiet_days"] is not None else 9999, r["company"]))
    v = data["values"]
    return {
        "funnel": data["funnel"],
        "rates": {k: v[k] for k in ("applied-to-screen", "screen-to-onsite", "onsite-to-offer")},
        "status": data["status"],
        "lines": [x for x in data["lines"] if x["tripped"]],
        "live": live[:12],
    }


def _income() -> dict[str, Any]:
    """Income per hour when this careerbrew has that metric (`jobs metric income-per-hour`); else why not."""
    fn = getattr(search, "income_per_hour", None)
    if fn is None:
        return {"value": None, "why": "this careerbrew has no income-per-hour metric yet"}
    try:
        value, _ = fn()
    except search.SearchError as exc:
        return {"value": None, "why": str(exc)}
    return {"value": value, "why": None}


def _hours(data: dict[str, Any]) -> dict[str, Any]:
    v = data["values"]
    total, target = v["hours-total"], data["baseline"]["target_hours"]
    return {
        "week": v["hours-week"],
        "plan": data["pace"]["plan"],
        "cap": data["pace"]["cap"],
        "total": total,
        "target_total": target,
        # The page shows this share beside the target, so it is a share of that target (issue 826).
        # `search.compute`'s own `used_pct` is a share of the last search's baseline, which `jobs week` labels so.
        "used_pct": round(total / target * 100, 1) if target else None,
        "weeks_elapsed": data["weeks_elapsed"],
        "started": data["started"],
        "set": data["set"],
        "income_per_hour": _income(),
    }


# ---------- the next 3 actions ----------


def _plan_step(today: date, sw: dict[str, Any] | None = None) -> dict[str, Any] | None:
    if sw and sw["weeks"]:  # the job-switch study plan is the plan: its week is the step (issue 825)
        return None
    plan = search.plan() or {}
    for w in plan.get("weeks") or []:
        lo, hi = _day(w.get("from")), _day(w.get("to"))
        if lo and hi and lo <= today <= hi and w.get("steps"):
            return {"week": w.get("week"), "phase": w.get("phase"), **w["steps"][0]}
    return None


def _recheck(sw: dict[str, Any] | None) -> dict[str, Any] | None:
    """Issue 831: a shortlist file STALE_DAYS old or more, or a passed Ask-first or open-question date, asks for a
    re-check (the shortlist skill re-checks postings and sets re-check dates 7 days out)."""
    if not sw or sw["date"] is None:
        return None
    overdue = sum(1 for c in sw["ask"] if c.get("overdue")) + sum(1 for q in sw["open_questions"] if q.get("overdue"))
    old = (sw["days_old"] or 0) >= STALE_DAYS
    if not overdue and not old:
        return None
    why = [f"{overdue} ask-by or open-question date{'' if overdue == 1 else 's'} passed" if overdue else "", f"the shortlist is {sw['days_old']} days old" if old else ""]
    return {"id": "recheck", "do": "Re-check the shortlist: postings, ask-by dates and open questions", "why": "; ".join(x for x in why if x), "command": None, "link": None, "skill": "careerbrew-company-shortlist"}


def next_actions(c: dict[str, Any], today: date) -> list[dict[str, Any]]:
    """Up to 3 actions, most urgent first. Each: what to do, why, and a command or a view link."""
    out: list[dict[str, Any]] = []
    t, pipe, hours, opens, news_page = c["target"], c["pipeline"], c["hours"], c["openings"], c["news"]
    # A live screen or onsite is the most urgent action: its interview is days away (issue #720).
    prep = [a for a in pipe["live"] if a["stage"] in PREP_STAGES and a["quiet_days"] is not None and a["quiet_days"] <= PREP_DAYS]
    for app in prep[:1]:
        out.append(
            {
                "id": f"prep-{app['company'].casefold()}",
                "do": f"Prep for {app['company']} {app['stage']}",
                "why": f"{app['stage']} logged {app['quiet_days']} day(s) ago: run career-ops interview-prep, then careerbrew drills",
                "command": "careerbrew ops mode interview-prep",
                "link": None,
                "skill": "careerbrew-interview-drill",
            }
        )
    if not t["start"]:
        out.append(
            {
                "id": "target",
                "do": "Set your target: a job-search goal with the day the new job starts",
                "why": "the timeline plans back from that day",
                "command": 'careerbrew goals set "<role>" --kind job-search --date <YYYY-MM-DD>',
                "link": "#/goals",
            }
        )
    if not hours["set"]:
        out.append({"id": "start", "do": "Start the search clock and the week plan", "why": "hours, the funnel, and the pivot lines count from the start day", "command": "careerbrew jobs plan --start <YYYY-MM-DD>", "link": None})
    for line in pipe["lines"][:1]:
        out.append({"id": f"line-{line['id']}", "do": "Review the approach: a pivot line is crossed", "why": line["rule"], "command": "careerbrew jobs week", "link": None})
    sw = c.get("switch")
    now = next((w for w in sw["weeks"] if w["now"]), None) if sw else None
    if now:
        why = [now["stage"], f"done when: {now['check']}" if now["check"] else "", f"{now['hours']:g} h planned" if now["hours"] is not None else ""]
        out.append({"id": "study-week", "do": f"Study week {now['week']}: {now['main']}", "why": "; ".join(x for x in why if x), "command": None, "link": None})
    elif sw and sw["starts"] and sw["starts"] > today.isoformat():
        out.append({"id": "study-start", "do": "Get ready: your study plan starts soon", "why": sw["before_start"] or "the study plan below starts on this day", "command": None, "link": None, "date": sw["starts"]})
    recheck = _recheck(sw)
    if recheck:
        out.append(recheck)
    due = next((m for m in t["milestones"] if m["state"] == "next" and m["days"] <= 14 and m["id"] != "start"), None)
    if due:
        out.append({"id": f"milestone-{due['id']}", "do": due["label"], "why": f"due in {due['days']} day(s) on the timeline", "command": None, "link": None, "date": due["date"]})
    for app in [a for a in pipe["live"] if a["follow_up"]][:2]:
        # One tracking step: a career-ops row moves in career-ops (its followup mode), a `jobs log` row in `jobs log`.
        tracked = app.get("origin") == "career-ops"
        out.append(
            {
                "id": f"follow-up-{app['company'].casefold()}",
                "do": f"Follow up with {app['company']}",
                "why": f"{app['stage']} with no change for {app['quiet_days']} days",
                "command": "careerbrew ops mode followup" if tracked else f"careerbrew jobs log {app['company']!r} {app.get('tier') or 'target'} <stage>",
                "link": None,
            }
        )
    scan = opens["scan"]
    if scan["pending"]:  # evaluate the inbox before another scan: a rescan skips every posting already in it
        n = scan["pending"]
        out.append(
            {
                "id": "evaluate",
                "do": f"Evaluate {n} new posting{'' if n == 1 else 's'} from the last scan",
                "why": "the scan left them unscored in career-ops's inbox (data/pipeline.md)",
                "command": "careerbrew ops mode pipeline",
                "link": None,
            }
        )
    elif scan["date"] is None or (scan["days_old"] or 0) >= STALE_DAYS:
        out.append(
            {
                "id": "scan",
                "do": "Scan for new openings and evaluate them",
                "why": "no career-ops scan yet" if scan["date"] is None else f"the last career-ops scan is {scan['days_old']} days old",
                "command": "careerbrew ops run scan",
                "link": None,
            }
        )
    if not c["companies_chosen"] and not (sw and sw["ranked"]):  # a job-switch shortlist is the choice
        if c["picked"]:
            out.append({"id": "choose", "do": "Re-plan the season with the jobs you chose", "why": f"{c['picked']} chosen job(s) are not in the strategy yet", "command": "careerbrew jobs strategy", "link": None})
        else:
            out.append({"id": "choose", "do": "Choose your target companies and their tiers", "why": "the ranking shows only suggestions until you choose", "command": None, "link": "#/jobs"})
    step = _plan_step(today, sw)
    if step and hours["week"] < hours["plan"]:
        out.append({"id": "plan-step", "do": step["do"], "why": f"week {step['week']} ({step['phase']}): {hours['week']:g} of {hours['plan']:g} planned hours done", "command": step.get("command"), "link": None})
    if news_page is None or (news_page["days_old"] or 0) >= STALE_DAYS:
        out.append({"id": "news", "do": "Refresh this week's job news", "why": "no news page yet" if news_page is None else f"the last one is {news_page['days_old']} days old", "command": None, "link": None, "skill": "careerbrew-job-hunt"})
    return out[:3]


def build(today: date | None = None) -> dict[str, Any]:
    """Every block of the command center from the data folder; reads only."""
    today = today or _today()
    data = search.compute(today)
    apps = strategy.application_rows()
    latest = _latest_stage(apps)
    plan = strategy.current()
    companies, chosen = _companies(plan, latest)
    sw = switch(today)  # its limit is the owner's weekly limit, not this week's planned hours
    out: dict[str, Any] = {
        "today": today.isoformat(),
        "target": _target(today, sw),
        "companies": companies,
        "companies_chosen": chosen,
        "picked": len(strategy.chosen()),
        "phase": plan.get("phase"),
        "openings": _openings(today, apps),
        "news": news(today),
        "switch": sw,
        "pipeline": _pipeline(data, latest, today),
        "hours": _hours(data),
    }
    out["next"] = next_actions(out, today)
    return out
