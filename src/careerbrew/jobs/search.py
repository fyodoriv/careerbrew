"""Measure a job search against the owner's last one (US-116).

The main question: is careerbrew making the search cheaper? Two primary numbers answer it:

- hours of job-search work per offer;
- calendar weeks from the search start to the first offer.

Both compare with a baseline the owner sets once (default: the last search, about 6 h a week
for 39 weeks, 234 hours). The target is 3x better (78 hours, 13 weeks), unless a saved job-switch
plan (`out/reports/job-switch-<day>.json`) sets its own: then the target is the sum of its weeks'
hours and its week count, as on the plan page. The pivot line is 2x (117 hours, 19.5 weeks):
below 2x, the approach changes, not only the plan. When a saved plan sets a longer target, the
pivot moves to at least that target, so a plan is never at pivot before its own target (issue 763).

Leading numbers: the funnel (applied -> screen -> onsite -> offer, by company), drill scores
over time, and card retention. Hours come from two clocks, added together:

- the owner's log (`careerbrew jobs hours`): work outside careerbrew (applications, calls, research);
- careerbrew's own clocks: seconds recorded on card reviews, drill attempts, exercise attempts and lessons.

So log only work careerbrew did not time. Every number here is a count, a duration, or a ratio:
no company name or text leaves this module (the run page shows only careerbrew's own words).
Data: `jobs/search.json` (settings), `jobs/search-hours.jsonl` (the owner's log),
`jobs/search-plan.json` (the week plan), all through `store`.
"""

from __future__ import annotations

import math
from datetime import date, datetime, timedelta
from typing import Any

import yaml

from .. import calendar, config, events, indie, paths, store
from ..tutor import cards, exercises
from ..tutor import engine as tutor
from . import strategy

BASELINE_HOURS = 234.0  # the owner's last search: about 6 h a week for about 39 weeks
BASELINE_WEEKS = 39.0
TARGET_FACTOR = 3.0  # success: 3x better than the baseline
PIVOT_FACTOR = 2.0  # pivot: worse than 2x better
HOURS_PER_WEEK = 6.0  # the planned pace
MIN_LOG_HOURS = 0.05
MAX_LOG_HOURS = 16
CAP_HOURS_WEEK = 8.0  # default cap for the search plan and actual hours
MAX_HOURS_PER_WEEK = 7 * 24
KINDS = ("apply", "referral", "research", "prep", "interview", "negotiate", "other")
FUNNEL = config.JOB_FUNNEL
PIVOT_LINES = ("past-pivot", "past-pivot-hours")  # a crossed pivot line sets status "pivot"; any other crossed line sets "watch"
METRICS = {
    "hours-per-offer": ("hours", "hours of job-search work per offer; with no offer yet, hours so far (a lower bound)"),
    "weeks-to-offer": ("weeks", "calendar weeks from the search start to the first offer; with no offer yet, weeks so far (a lower bound)"),
    "hours-total": ("hours", "job-search hours since the start (owner log + careerbrew clocks)"),
    "hours-week": ("hours", "job-search hours in the last 7 days"),
    "applied-to-screen": ("ratio", "companies that reached a screen per company applied to"),
    "screen-to-onsite": ("ratio", "companies that reached an onsite per company screened"),
    "onsite-to-offer": ("ratio", "companies that made an offer per company onsite"),
    "drill-score": ("ratio", "mean rubric score of drill attempts in the last 14 days (0 to 1)"),
    "card-retention": ("ratio", "share of card reviews in the last 30 days recalled (0 to 1)"),
    "income-per-hour": ("CAD per hour", "yearly pay divided by yearly hours worked (hours a week x working weeks); higher is better"),
}
# income-per-hour reads two owner-typed keys (and an optional third) from this private file.
PREFERENCES_FILE = ("jobs", "preferences-2027.yaml")
WORKING_WEEKS = 48.0  # working weeks a year when `working_weeks_year` is not set


class SearchError(ValueError):
    """A value careerbrew cannot record (a bad date, hours out of range)."""


def _settings_path():
    return paths.sub("jobs", "search.json")


def _hours_path():
    return paths.sub("jobs", "search-hours.jsonl")


def _plan_path():
    return paths.sub("jobs", "search-plan.json")


def _today() -> date:
    return calendar.now().astimezone(calendar.local_tz()).date()


def _day(text: str) -> date:
    try:
        return date.fromisoformat(text)
    except (TypeError, ValueError):
        raise SearchError(f"not a date: use YYYY-MM-DD (got {text!r})") from None


def _parses(text: str) -> bool:
    try:
        _day(text)
    except SearchError:
        return False
    return True


def _local_day(stamp: str) -> date | None:
    try:
        dt = datetime.fromisoformat(str(stamp).replace("Z", "+00:00"))
    except ValueError:
        return None
    return (dt if dt.tzinfo else dt.replace(tzinfo=calendar.local_tz())).astimezone(calendar.local_tz()).date()


def _number(value: Any, name: str, low: float, high: float) -> float:
    try:
        n = float(value)
    except (OverflowError, TypeError, ValueError):
        raise SearchError(f"{name} must be a number") from None
    if not math.isfinite(n) or not low <= n <= high:
        raise SearchError(f"{name} must be between {low:g} and {high:g}")
    return n


def _funnel_counts(counts: list[Any]) -> dict[str, int]:
    if len(counts) != len(FUNNEL) or any(type(n) is not int or n < 0 for n in counts) or counts != sorted(counts, reverse=True):
        raise SearchError("baseline funnel needs four nonnegative counts in descending stage order: applied,screen,onsite,offer")
    return dict(zip(FUNNEL, counts, strict=True))


def settings() -> dict[str, Any]:
    """The search settings: start day (or None), baseline, and the weekly cap."""
    raw = store.read_json(_settings_path(), {}) or {}
    raw = raw if isinstance(raw, dict) else {}

    def num(key: str, default: float) -> float:
        # A hand-edited or odd value falls back to the default instead of breaking every search command.
        try:
            n = float(raw.get(key) or default)
        except (TypeError, ValueError):
            return default
        return n if math.isfinite(n) and n > 0 else default

    saved = raw.get("baseline_funnel")
    try:
        prior = _funnel_counts([saved.get(k) for k in FUNNEL]) if isinstance(saved, dict) else None
    except SearchError:
        prior = None
    started = raw.get("started")
    return {
        "started": started if isinstance(started, str) and _parses(started) else None,
        **({"baseline_funnel": prior} if prior is not None else {}),
        "baseline_hours": num("baseline_hours", BASELINE_HOURS),
        "baseline_weeks": num("baseline_weeks", BASELINE_WEEKS),
        "cap_hours_week": num("cap_hours_week", CAP_HOURS_WEEK),
        "hours_per_week": num("hours_per_week", HOURS_PER_WEEK),
    }


def start(day: str | None = None, baseline_hours: Any = None, baseline_weeks: Any = None, hours_per_week: Any = None, baseline_funnel: str | None = None) -> dict[str, Any]:
    """Set the search start and, optionally, the baseline and the planned pace.

    Without `day`, a start already set stays (issue 827): a baseline fix never moves week 1. With no start yet, today.
    A start in the future is refused (issue 399).
    """
    today = _today()
    started = _day(day) if day else None
    if started is not None and started > today:
        raise SearchError("search start cannot be in the future")
    cur = settings()
    pace = _number(hours_per_week, "hours per week", 0.5, MAX_HOURS_PER_WEEK) if hours_per_week is not None else cur["hours_per_week"]
    new = {
        "started": started.isoformat() if started else cur["started"] or today.isoformat(),
        "baseline_hours": _number(baseline_hours, "baseline hours", 1, 5000) if baseline_hours is not None else cur["baseline_hours"],
        "baseline_weeks": _number(baseline_weeks, "baseline weeks", 1, 260) if baseline_weeks is not None else cur["baseline_weeks"],
        "cap_hours_week": max(CAP_HOURS_WEEK, pace) if hours_per_week is not None else cur["cap_hours_week"],
        "hours_per_week": pace,
    }
    if baseline_funnel is not None:
        try:
            counts = [int(part) for part in baseline_funnel.split(",")]
        except ValueError:
            raise SearchError("baseline funnel needs four integer counts: applied,screen,onsite,offer") from None
        new["baseline_funnel"] = _funnel_counts(counts)
    elif "baseline_funnel" in cur:
        new["baseline_funnel"] = cur["baseline_funnel"]
    store.write_json(_settings_path(), new)
    events.emit("search.start", action="start", baseline_hours=new["baseline_hours"], baseline_weeks=new["baseline_weeks"], hours_per_week=new["hours_per_week"])
    return new


def log_hours(hours: Any, kind: str = "other", day: str | None = None) -> dict[str, Any]:
    """Log job-search hours careerbrew did not time (an application, a call, research)."""
    if kind not in KINDS:
        raise SearchError(f"kind must be one of {', '.join(KINDS)}")
    h = _number(hours, "hours", MIN_LOG_HOURS, MAX_LOG_HOURS)
    row = {"day": (_day(day) if day else _today()).isoformat(), "hours": round(h, 2), "kind": kind, "at": calendar.now_utc().isoformat(timespec="seconds")}
    store.append_jsonl(_hours_path(), [row])
    events.emit("search.hours", action="add", hours=row["hours"])
    return row


def _logged_hours() -> list[tuple[date, float]]:
    entries = []
    for row in store.read_jsonl(_hours_path()):
        if isinstance(row.get("hours"), bool):
            continue
        try:
            day = _day(str(row.get("day")))
            hours = _number(row.get("hours"), "hours", MIN_LOG_HOURS, MAX_LOG_HOURS)
        except SearchError:
            continue
        entries.append((day, hours))
    return entries


def _started(at: date | None = None) -> date:
    """The set day, else the first valid hour entry, else the report day."""
    started = settings()["started"]
    if started:
        return _day(started)
    through = at or _today()
    return min((day for day, _ in _logged_hours() if day <= through), default=through)


def hour_rows(since: date | None = None, through: date | None = None) -> list[dict[str, Any]]:
    """Logged and timed hours between two inclusive local dates."""
    through = through or _today()
    since = since or _started(through)
    from .. import teacher  # the teacher reads goals, so the import waits until a call

    out = [{"day": day, "hours": hours, "source": "log"} for day, hours in _logged_hours() if since <= day <= through]
    # The teach log also holds cards and exercises; those keep their own logs, so only its lessons count here.
    lessons = [r for r in teacher.log() if r.get("kind") == "lesson"]
    for source, rows in (("cards", cards.reviews()), ("drills", tutor.attempts()), ("exercises", exercises.attempts()), ("lessons", lessons)):
        for r in rows:
            sec = r.get("seconds")
            d = _local_day(str(r.get("at") or ""))
            if isinstance(sec, int | float) and not isinstance(sec, bool) and math.isfinite(sec) and 0 < sec <= 4 * 3600 and d and since <= d <= through:
                out.append({"day": d, "hours": sec / 3600, "source": source})
    return out


def funnel(since: date | None = None, before: date | None = None, rows: list[dict[str, Any]] | None = None) -> dict[str, int]:
    """Companies that reached each stage (a later stage counts as reaching the earlier ones), within the window.
    The rows are `strategy.application_rows()`: the career-ops tracker and `jobs log` (issue 715)."""
    reached: dict[str, set[str]] = {}
    for r in strategy.application_rows() if rows is None else rows:
        d = _local_day(str(r.get("at") or ""))
        if d is None or (since and d < since) or (before and d >= before):
            continue
        stage = r.get("stage")
        company = strategy.company_key(str(r.get("company") or ""))
        if not company or stage not in strategy.STAGES:
            continue
        got = reached.setdefault(company, {"applied"})
        if stage in FUNNEL:
            got.update(FUNNEL[: FUNNEL.index(stage) + 1])
    return {s: sum(1 for v in reached.values() if s in v) for s in FUNNEL}


def _first_reached(since: date, rows: list[dict[str, Any]]) -> list[dict[str, date]]:
    """Per company, the first day since `since` it reached each funnel stage, a later stage counting as reaching
    the earlier ones (as in `funnel`). Issue 830: a week row counts a stage only in the week a company first
    reached it, so one application is applied in one week, and the week rows add up to the search's funnel."""
    first: dict[str, dict[str, date]] = {}
    for r in rows:
        d = _local_day(str(r.get("at") or ""))
        stage = r.get("stage")
        company = strategy.company_key(str(r.get("company") or ""))
        if d is None or d < since or not company or stage not in strategy.STAGES:
            continue
        got = first.setdefault(company, {})
        for s in FUNNEL[: FUNNEL.index(stage) + 1] if stage in FUNNEL else ("applied",):
            if s not in got or d < got[s]:
                got[s] = d
    return list(first.values())


def _first_offer_day(since: date, through: date, rows: list[dict[str, Any]]) -> date | None:
    days = [d for r in rows if r.get("stage") == "offer" and strategy.company_key(str(r.get("company") or "")) and (d := _local_day(str(r.get("at") or ""))) and since <= d <= through]
    return min(days) if days else None


def _ratio(n: int, d: int) -> float:
    return round(n / d, 3) if d else 0.0


def _pct(value: float, base: float) -> float:
    """The % change against the baseline (negative is fewer hours or weeks)."""
    return round((value - base) / base * 100, 1) if base else 0.0


# Weekly review policy. A ratio has no observation until it has a denominator.
# The first funnel gate retains the existing ten-application minimum.
RATIO_LIMITS = {
    "applied-to-screen": (0.25, 0.2, 10),
    "screen-to-onsite": (0.5, 0.25, 1),
    "onsite-to-offer": (0.5, 0.25, 1),
    "drill-score": (0.7, 0.3, 1),
    "card-retention": (0.8, 0.6, 1),
}


def _practice(rows: list[dict[str, Any]], key: str, end: date, days: int) -> tuple[float | None, int]:
    scores = []
    for row in rows:
        day = _local_day(str(row.get("at") or ""))
        if day and end - timedelta(days=days) < day <= end:
            scores.append(float(row.get(key) or 0) if key == "score" else float(row[key] != "again"))
    return (round(sum(scores) / len(scores), 3) if scores else None, len(scores))


def compute(at: date | None = None) -> dict[str, Any]:
    """Every search number for `at` (default today), with the baseline comparison and the pivot lines."""
    s = settings()
    today = at or _today()
    since = _started(today)
    before = today + timedelta(days=1)
    rows = hour_rows(since, today)
    total = round(sum(r["hours"] for r in rows), 2)
    week = round(sum(r["hours"] for r in rows if r["day"] > today - timedelta(days=7)), 2)
    apps = strategy.application_rows()
    f = funnel(since, before, rows=apps)
    offer_day = _first_offer_day(since, today, apps)
    weeks_elapsed = round(max((today - since).days + 1, 0) / 7, 2)
    weeks_to_offer = round(((offer_day - since).days + 1) / 7, 2) if offer_day else weeks_elapsed
    hours_per_offer = round(total / f["offer"], 2) if f["offer"] else total
    prior = s["baseline_funnel"] if "baseline_funnel" in s else funnel(None, min(since, before), rows=apps)
    attempts = tutor.attempts()
    reviews = cards.reviews()
    if reviews:
        known_cards = cards.all_cards()
        reviews = [r for r in reviews if r.get("card") in known_cards]
    day_before = since - timedelta(days=1)
    drill, drills = _practice(attempts, "score", today, 14)
    ret, reviewed = _practice(reviews, "rating", today, 30)
    weeks = []
    first = _first_reached(since, apps)
    for i in range(max(math.ceil(((today - since).days + 1) / 7), 0)):
        lo = since + timedelta(days=7 * i)
        hi = lo + timedelta(days=7)
        wf = {st: sum(1 for c in first if st in c and lo <= c[st] < min(hi, before)) for st in FUNNEL}
        weeks.append({"week": i + 1, "from": lo.isoformat(), "hours": round(sum(r["hours"] for r in rows if lo <= r["day"] < hi), 2), "applied": wf["applied"], "screen": wf["screen"], "onsite": wf["onsite"], "offer": wf["offer"]})
    values = {
        "hours-per-offer": hours_per_offer,
        "weeks-to-offer": weeks_to_offer,
        "hours-total": total,
        "hours-week": week,
        "applied-to-screen": _ratio(f["screen"], f["applied"]),
        "screen-to-onsite": _ratio(f["onsite"], f["screen"]),
        "onsite-to-offer": _ratio(f["offer"], f["onsite"]),
        "drill-score": drill or 0.0,
        "card-retention": ret or 0.0,
    }
    bh, bw = s["baseline_hours"], s["baseline_weeks"]
    target = plan_target(today) or {"hours": round(bh / TARGET_FACTOR, 1), "weeks": round(bw / TARGET_FACTOR, 1), "source": "factor"}
    pivot_hours, pivot_weeks = _pivot(target, bh, bw)
    pace = min(target.get("pace", s["hours_per_week"]), s["cap_hours_week"])  # Command center names a plan week over the limit
    lines = _lines(weeks, f, offer_day is not None, s["cap_hours_week"], target, total, bh, bw, weeks_elapsed, _plan_weeks(target, since, today))

    def comparison(base: float | None, goal: float, pivot: float, line: str) -> dict[str, Any]:
        return {"baseline": base, "target": goal, "pivot": pivot, "line": line}

    hours_limit = comparison(bh, target["hours"], pivot_hours, "past-pivot-hours")
    comparisons = {
        "hours-total": hours_limit,
        "hours-per-offer": hours_limit,
        "weeks-to-offer": comparison(bw, target["weeks"], pivot_weeks, "past-pivot"),
        "hours-week": comparison(round(bh / bw, 3), pace, s["cap_hours_week"], "over-cap"),
    }
    history = {}
    samples = {}
    for previous, stage in zip(FUNNEL, FUNNEL[1:], strict=False):
        name = f"{previous}-to-{stage}"
        history[name] = _ratio(prior[stage], prior[previous]) if prior[previous] else None
        samples[name] = f[previous]
    history["drill-score"], _ = _practice(attempts, "score", day_before, 14)
    history["card-retention"], _ = _practice(reviews, "rating", day_before, 30)
    samples.update({"drill-score": drills, "card-retention": reviewed})
    for name, (goal, pivot, minimum) in RATIO_LIMITS.items():
        line = "few-screens" if name == "applied-to-screen" else f"low-{name}"
        comparisons[name] = {**comparison(history[name], goal, pivot, line), "samples": samples[name]}
        if name != "applied-to-screen":
            lines.append({"id": line, "from_week": 6, "rule": f"from week 6, {name} below {pivot:g} with observations", "tripped": len(weeks) >= 6 and samples[name] >= minimum and values[name] < pivot})
    return {
        "started": since.isoformat(),
        "set": s["started"] is not None,
        "today": today.isoformat(),
        "weeks_elapsed": weeks_elapsed,
        "pace": {"plan": pace, "cap": s["cap_hours_week"]},
        "offers": f["offer"],
        "funnel": f,
        "baseline_funnel": prior,
        "comparisons": comparisons,
        "values": values,
        "baseline": {"hours": bh, "weeks": bw, "target_hours": target["hours"], "target_weeks": target["weeks"], "target_source": target["source"], "pivot_hours": pivot_hours, "pivot_weeks": pivot_weeks},
        # With no offer yet the primary numbers are lower bounds, so a % change would flatter them: show the share used instead.
        "change_pct": {"hours-per-offer": _pct(hours_per_offer, bh) if offer_day else None, "weeks-to-offer": _pct(weeks_to_offer, bw) if offer_day else None, "hours-week": _pct(week, bh / bw) if (today - since).days >= 6 else None},
        "used_pct": {"hours": round(total / bh * 100, 1), "weeks": round(weeks_elapsed / bw * 100, 1)},
        "sources": {src: round(sum(r["hours"] for r in rows if r["source"] == src), 2) for src in ("log", "cards", "drills", "exercises", "lessons")},
        "weeks": weeks,
        "lines": lines,
        "status": "offer" if offer_day else ("pivot" if any(x["tripped"] and x["id"] in PIVOT_LINES for x in lines) else "on-track" if not any(x["tripped"] for x in lines) else "watch"),
    }


def comparison_text(name: str, data: dict[str, Any]) -> str:
    row = data["comparisons"][name]
    baseline = "unknown" if row["baseline"] is None else f"{row['baseline']:g}"
    value = "no observations" if row.get("samples") == 0 else f"{data['values'][name]:g}"
    if name == "hours-week" and data["change_pct"][name] is None:
        value += " so far (weekly comparison starts on day seven)"
    return f"{name:<18} {value} (baseline {baseline}, target {row['target']:g}, pivot {row['pivot']:g})"


def plan_target(today: date) -> dict[str, Any] | None:
    """The saved job-switch plan's own target (issue 534): the sum of its weeks' hours and its week count.

    One target, one source (Basili et al. 1994): the tool then shows the target the plan page shows.
    `pace` is the planned hours of the week that holds `today` (the first week before the plan starts, the last
    one after it ends), so a plan that grows from 5 to 8 hours has the right weekly target in each week.
    None with no plan, or when the plan's weeks do not add up to one target (a week with no hours or a broken week row).
    """
    from . import center  # center imports this module, so the import waits until a call

    sw = center.switch(today) or {}
    weeks = sw.get("weeks") or []
    if not weeks or any(w["hours"] is None for w in weeks) or any(p.startswith("weeks[") for p in sw["plan_problems"]):
        return None
    begun = [w for w in weeks if str(w["date"]) <= today.isoformat()]
    return {"hours": round(float(sum(w["hours"] for w in weeks)), 1), "weeks": float(len(weeks)), "source": "plan", "from": weeks[0]["date"], "pace": float((begun or weeks[:1])[-1]["hours"])}


def _pivot(target: dict[str, Any], base_hours: float, base_weeks: float) -> tuple[float, float]:
    """The pivot hours and weeks: 2x the baseline, never before a saved plan's own target (issue 763).

    A plan longer than 2x the baseline is still on track until its own target passes.
    """
    return max(round(base_hours / PIVOT_FACTOR, 1), target["hours"]), max(round(base_weeks / PIVOT_FACTOR, 1), target["weeks"])


def _plan_weeks(target: dict[str, Any], since: date, today: date) -> tuple[int, int] | None:
    """Issue 765: a saved plan's week target counts from the plan's first week, not from the search start.
    Returns (weeks of the plan begun by today, the search week in which the plan's target day falls), or None
    for the 3x target, which counts from the search start."""
    first = _day(target["from"]) if target["source"] == "plan" and target.get("from") else None
    if first is None:
        return None
    begun = max(math.ceil(((today - first).days + 1) / 7), 0)
    end = first + timedelta(days=7 * int(target["weeks"]))
    return begun, max((end - since).days // 7 + 1, 1)


def _lines(
    weeks: list[dict[str, Any]], f: dict[str, int], has_offer: bool, cap: float, target: dict[str, Any], hours: float, base_hours: float, base_weeks: float, elapsed: float, plan_weeks: tuple[int, int] | None = None
) -> list[dict[str, Any]]:
    n = len(weeks)
    over = [w["hours"] > cap for w in weeks[:-1]]
    pivot_hours, pivot_weeks = _pivot(target, base_hours, base_weeks)
    source = "saved plan's" if target["source"] == "plan" else "3x"
    plan_pivot = plan_weeks if target["source"] == "plan" and pivot_weeks == target["weeks"] else None
    week_why = f"past the {source} pivot" if plan_pivot is not None else "under 2x better"
    hours_why = f"past the {source} pivot" if pivot_hours > round(base_hours / PIVOT_FACTOR, 1) else "under 2x better"
    rules = [
        ("over-cap", 1, f"two weeks in a row over {cap:g} h: cut scope, do not add hours", any(a and b for a, b in zip(over, over[1:], strict=False))),
        ("few-screens", 6, "by week 6, 10+ applications but under 1 screen per 5: change positioning or ask for referrals", n >= 6 and f["applied"] >= 10 and f["screen"] * 5 < f["applied"]),
        ("no-onsite", 10, "by week 10, no onsite: change the target list or the loop prep", n >= 10 and f["onsite"] == 0),
        (
            "past-target",
            plan_weeks[1] if plan_weeks else int(target["weeks"]) + 1,
            f"past week {target['weeks']:g} with no offer: the {source} target is missed",
            not has_offer and (plan_weeks[0] if plan_weeks else elapsed) > target["weeks"],
        ),
        (
            "past-pivot",
            plan_pivot[1] if plan_pivot else int(pivot_weeks) + 1,
            f"past week {pivot_weeks:g} with no offer: {week_why}, pivot the approach",
            not has_offer and (plan_pivot[0] if plan_pivot else elapsed) > pivot_weeks,
        ),
        ("past-target-hours", 1, f"over {target['hours']:g} h with no offer: the {source} hours target is missed", not has_offer and hours > target["hours"]),
        ("past-pivot-hours", 1, f"over {pivot_hours:g} h with no offer: {hours_why}, pivot the approach", not has_offer and hours > pivot_hours),
    ]
    return [{"id": line, "from_week": week, "rule": rule, "tripped": crossed} for line, week, rule, crossed in rules]


def _preferences_path():
    return paths.sub(*PREFERENCES_FILE)


def _pay(value: Any) -> float:
    """A yearly pay: a number, or a [low, high] pair whose midpoint counts."""
    if isinstance(value, list | tuple):
        if len(value) != 2:
            raise SearchError("current_pay_cad_year must be a number or a [low, high] pair")
        low, high = (_plain_number(v, "current_pay_cad_year", 0, 100_000_000) for v in value)
        if low > high:
            raise SearchError("current_pay_cad_year: the low end is above the high end")
        return (low + high) / 2
    return _plain_number(value, "current_pay_cad_year", 0, 100_000_000)


def _plain_number(value: Any, name: str, low: float, high: float) -> float:
    """Like `_number`, but a YAML `true` or a text such as "120k" is refused, not read as 1 or an error later."""
    if isinstance(value, bool) or not isinstance(value, int | float | str):
        raise SearchError(f"{name} must be a number")
    return _number(value, name, low, high)


def income_per_hour() -> tuple[float, dict[str, Any]]:
    """Yearly pay / (hours a week x working weeks), read from the owner's private preferences file.

    Only the ratio leaves this function; error messages name keys, never values.
    """
    where = "/".join(PREFERENCES_FILE)
    try:
        prefs = store.read_yaml(_preferences_path(), None)
    except yaml.YAMLError:
        raise SearchError(f"income-per-hour: {where} is not valid YAML") from None
    if prefs is None:
        if store.read_text(_preferences_path()) is not None:
            raise SearchError(f"income-per-hour: {where} is empty; set current_pay_cad_year and current_hours_week there (careerbrew data edit {where})")
        raise SearchError(f"income-per-hour: no {where} in your data folder; set current_pay_cad_year and current_hours_week there (careerbrew data edit {where})")
    if not isinstance(prefs, dict):
        raise SearchError(f"income-per-hour: {where} must hold keys and values")
    for key in ("current_pay_cad_year", "current_hours_week"):
        if prefs.get(key) is None:
            raise SearchError(f"income-per-hour: {key} is missing in {where}")
    pay = _pay(prefs["current_pay_cad_year"])
    hours_week = _plain_number(prefs["current_hours_week"], "current_hours_week", 0, 168)
    weeks = WORKING_WEEKS if prefs.get("working_weeks_year") is None else _plain_number(prefs["working_weeks_year"], "working_weeks_year", 1, 52)
    if hours_week < 1:
        raise SearchError("income-per-hour: current_hours_week is below 1; hours worked a week must be 1 or more")
    if pay <= 0:
        raise SearchError("income-per-hour: current_pay_cad_year is 0; yearly pay must be above 0")
    value = round(pay / (hours_week * weeks), 2)
    return value, {"values": {"income-per-hour": value}, "change_pct": {}, "baseline": None, "started": None}


def metric(name: str, at: date | None = None) -> tuple[float, dict[str, Any]]:
    if name not in METRICS:
        raise SearchError(f"metric must be one of {', '.join(METRICS)}")
    if name == "income-per-hour":
        value, data = income_per_hour()
        b = indie.bets().get("careerbrew", {})
        data.update(target=None, pivot=None)
        if lines := indie.income_bet_lines("careerbrew", b):
            data.update(lines)
            baseline = next((row for row in reversed(indie.readings("careerbrew")) if row.get("baseline")), None)
            if baseline is not None:
                data.update(baseline=baseline["value"], started=baseline["at"][:10])
                if baseline["value"]:
                    data["change_pct"][name] = _pct(value, baseline["value"])
        return value, data
    data = compute(at)
    return float(data["values"][name]), data


# ---------- the week plan ----------

# The plan template: careerbrew's own words. Each block: (phase, outcome, [(hours, step, command)]).
DAILY = [(1.25, "cards: 15 min a day, 5 days (spaced retrieval, mixed topics)", "careerbrew cards review --count 20"), (0.25, "weekly calibration: score yourself, then compare with the rubric and the funnel", "careerbrew jobs week")]
PHASES: list[tuple[range, str, str, list[tuple[float, str, str]]]] = [
    (
        range(1, 2),
        "positioning",
        "profile and headline drafted; 6 STAR stories with numbers; search started",
        [
            (1.5, "LinkedIn headline, about and top 3 roles for staff+ remote (draft only)", "careerbrew work linkedin"),
            (1.5, "story bank: 6 stories (scope, ambiguity, influence, conflict, failure, mentoring)", "careerbrew prep story <title>"),
            (1.0, "first staff system design drill with the worked example", "careerbrew drill speak sd-staff-feed-1-worked"),
            (0.5, "set the interview goal and the daily minutes", "careerbrew goals set"),
        ],
    ),
    (
        range(2, 3),
        "target list",
        "30 remote staff+ companies tiered practice / target / dream; pay band checked",
        [
            (1.5, "scan for openings and evaluate the best with career-ops", "careerbrew ops run scan"),
            (1.5, "research the top 10 companies' loops", "careerbrew research page <url>"),
            (1.0, "tier the list and read the season plan", "careerbrew jobs strategy"),
            (0.5, "story bank: fill the numbers in each story", "careerbrew prep story <title>"),
        ],
    ),
    (
        range(3, 6),
        "applications and referrals",
        "5 to 8 applications a week (practice tier first); 2 referral asks drafted a week",
        [
            (2.0, "apply: practice tier first, then target when the gates pass", "careerbrew jobs log <company> <tier> applied"),
            (0.75, "draft 2 referral asks (you send them)", "careerbrew jobs strategy"),
            (1.0, "2 drills: one coding, one staff system design (faded example)", "careerbrew drill session"),
            (0.5, "log any hours careerbrew did not time", "careerbrew jobs hours <hours> --kind apply"),
        ],
    ),
    (
        range(6, 11),
        "interview loops",
        "every screen and onsite prepped; one timed mock a week; drill score rising",
        [
            (1.0, "prep the next loop step for each live company", "careerbrew prep check <company>"),
            (1.0, "one timed mock: 45 min, then the rubric", "careerbrew drill session"),
            (1.5, "attend interviews and log the actual time", "careerbrew jobs hours <hours> --kind interview"),
            (0.75, "keep 3 to 5 applications a week flowing (target, then dream)", "careerbrew jobs log <company> <tier> applied"),
        ],
    ),
    (
        range(11, 14),
        "negotiation",
        "offers compared on base, equity, level and remote terms; counter drafted",
        [
            (1.5, "research the pay band for each live offer", "careerbrew prep check <company>"),
            (1.5, "draft the counter and the questions (you send them)", "careerbrew interview <company>"),
            (1.0, "keep one loop warm in case an offer falls through", "careerbrew drill session"),
            (0.5, "log the outcome of each stage", "careerbrew jobs log <company> <tier> offer"),
        ],
    ),
]


def _saved_funnel() -> dict[str, int]:
    counts = config.get("jobs_last_funnel")
    if counts == []:
        return {}
    if not isinstance(counts, list) or len(counts) != len(FUNNEL) or not all(type(n) is int and 0 <= n <= 999_999_999 for n in counts) or counts != sorted(counts, reverse=True):
        raise SearchError("jobs_last_funnel needs four non-increasing stage counts")
    return dict(zip(FUNNEL, counts, strict=True))


def stage_rates(counts: dict[str, int]) -> dict[str, float | None]:
    return {f"{a}-to-{b}": counts[b] / counts[a] if counts[a] else None for a, b in zip(FUNNEL, FUNNEL[1:], strict=False)}


def _lowest_stage(counts: dict[str, int]) -> str | None:
    rates = [(rate, stage) for stage, rate in stage_rates(counts).items() if rate is not None and rate < 1]
    return min(rates, key=lambda item: item[0])[1] if rates else None


def funnel_comparison() -> dict[str, Any]:
    since = _started()
    baseline = _saved_funnel() or funnel(before=since)
    current = funnel(since)
    return {"focus_stage": _lowest_stage(baseline), "baseline": baseline, "current": current, "baseline_rates": stage_rates(baseline), "current_rates": stage_rates(current)}


def _practice_blocks() -> list[tuple[float, str, str]]:
    areas = config.get("jobs_weakest_first")
    if not isinstance(areas, list) or any(area not in config.JOB_DRILL_AREAS for area in areas) or len(set(areas)) != len(areas):
        raise SearchError("jobs_weakest_first needs distinct drill areas")
    blocks = []
    if areas:
        command = "careerbrew exercises list" if areas[0] == "coding" else "careerbrew ops mode interview/practice"
        blocks.append((0.75, f"{areas[0]} drill: practice your weakest area", command))
    saved = _saved_funnel()
    stage = _lowest_stage(saved) if saved else None
    if stage:
        task = {"applied-to-screen": "rehearse a targeted application pitch", "screen-to-onsite": "rehearse a recruiter call", "onsite-to-offer": "rehearse an onsite interview"}[stage]
        blocks.append((0.25, f"{stage}: {task}", "careerbrew ops mode interview/practice"))
    return blocks


# Free-text stage names can contain private notes. Only these labels may reach the CLI.
STRATEGY_STAGES = {"study", "foundations", "prep", "warm-up", "applications", "top pick", "stretch", "interview loops", "negotiation"}


def _starter_weeks(since: date, practice: list[tuple[float, str, str]]) -> list[dict[str, Any]]:
    weeks = []
    for phase_weeks, phase, outcome, steps in PHASES:
        blocks = steps + DAILY
        if practice:
            card_hours = DAILY[0][0] - sum(hours for hours, _, _ in practice)
            cards_step = (card_hours, f"cards: {card_hours * 60:g} min of spaced retrieval across the week (mixed topics)", DAILY[0][2])
            blocks = practice + steps + [cards_step, *DAILY[1:]]
        hours = round(sum(h for h, _, _ in blocks), 2)
        for n in phase_weeks:
            lo = since + timedelta(days=7 * (n - 1))
            weeks.append(
                {
                    "week": n,
                    "from": lo.isoformat(),
                    "to": (lo + timedelta(days=6)).isoformat(),
                    "phase": phase,
                    "outcome": outcome,
                    "hours": hours,
                    "steps": [{"hours": h, "do": d, "command": c} for h, d, c in blocks],
                }
            )
    return weeks


def build_plan(start_day: str | None = None) -> dict[str, Any]:
    """Use the dated switch strategy when present. Its free text stays in Command center."""
    from . import center

    practice = _practice_blocks()
    s = settings()
    switch = center.switch(_today())
    if switch is not None:
        rows = switch["weeks"]
        if not rows or any(p.startswith("weeks[") for p in switch["plan_problems"]) or any(w["hours"] is None or w["hours"] < 0 for w in rows):
            raise SearchError("open the strategy page in Command center and update its dated weeks and hours")
        since = _day(rows[0]["date"])
        if start_day and _day(start_day) != since:
            raise SearchError("the start date differs from the saved strategy; update the strategy or omit --start")
        weeks = [
            {
                "week": w["week"],
                "from": w["date"],
                "to": (_day(w["date"]) + timedelta(days=6)).isoformat(),
                "phase": stage if (stage := w["stage"].casefold()) in STRATEGY_STAGES else "saved strategy",
                "outcome": "See the weekly task and checkpoint in Command center.",
                "hours": w["hours"],
                "steps": [],
            }
            for w in rows
        ]
    else:
        if _preferences_path().exists():
            raise SearchError(
                f"{'/'.join(PREFERENCES_FILE)} disables the starter plan even when empty. "
                "No strategy with dated weeks was found. Ask your agent to use careerbrew-switch-strategy "
                "to save dated weeks with hours, then rerun careerbrew jobs plan."
            )
        first_day = start_day or s["started"]
        since = _day(first_day) if first_day else _today()
        weeks = _starter_weeks(since, practice)
    total = round(sum(w["hours"] for w in weeks), 1)
    plan = {
        "started": since.isoformat(),
        "weeks": weeks,
        "total_hours": total,
        "max_week_hours": max(w["hours"] for w in weeks),
        "cap_hours_week": s["cap_hours_week"],
        "baseline": {"hours": s["baseline_hours"], "weeks": s["baseline_weeks"]},
        "change_pct": {"hours": _pct(total, s["baseline_hours"]), "weeks": _pct(len(weeks), s["baseline_weeks"])},
    }
    if plan["max_week_hours"] > s["cap_hours_week"]:
        raise SearchError(f"a plan week needs {plan['max_week_hours']} h, over the {s['cap_hours_week']:g} h cap")
    if switch is None and not start_day and not s["started"]:
        # Issue 764: reading the plan before the search starts is a preview. It writes no file, so it never starts the clock.
        return {**plan, "preview": True}
    if start_day or not s["started"]:
        start(since.isoformat())
    store.write_json(_plan_path(), plan)
    events.emit("search.plan", action="set", weeks=len(weeks), hours=total)
    return plan


def plan() -> dict[str, Any] | None:
    return store.read_json(_plan_path(), None)
