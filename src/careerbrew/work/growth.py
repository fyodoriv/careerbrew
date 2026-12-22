"""The growth report: how much of the work is AI engineering, and what to do next (US-133).

`report(day)` is a pure read of the goal queue, the tasks, the lessons and `work.yaml`. With no
`grow` goal it returns only `goal: None` and the command that sets one, and nothing else in
careerbrew changes. The Rust twin is `crates/projects/src/growth.rs`.
"""

from __future__ import annotations

import re
from datetime import date, timedelta
from typing import Any

import yaml

from .. import calendar, config, events, goals, paths, store
from . import priorities

SUGGEST = 'careerbrew goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30'
NOTHING_FINISHED = "no task was finished in the last 28 days"
NOTHING_OPEN = "no open task"
WINDOW_DAYS = 28
MAX_WAITING = 3
_WORD = re.compile(r"[^\W_]+")


def curriculum(name: str) -> dict[str, Any]:
    return yaml.safe_load((paths.REPO_ROOT / "knowledge" / "curricula" / "ai-engineering" / name).read_text(encoding="utf-8"))


def _words(text: str) -> str:
    return f" {' '.join(_WORD.findall(str(text).lower()))} "


def area_of(task: dict[str, Any], work: dict[str, Any] | None = None) -> str | None:
    """The AI engineering area a task is work in: its `ai-<area>` tag, else the longest phrase in its title (whole words)."""
    areas = (work or curriculum("work.yaml"))["areas"]
    ids = {a["id"] for a in areas}
    for tag in task.get("competencies") or []:
        if str(tag).startswith("ai-") and str(tag)[3:] in ids:
            return str(tag)[3:]
    title, best, size = _words(task.get("title", "")), None, 0
    for a in areas:
        for phrase in a["words"]:
            if len(phrase) > size and _words(phrase) in title:
                best, size = a["id"], len(phrase)
    return best


def grow_goal() -> dict[str, Any] | None:
    return next((g for g in goals.load()["queue"] if g.get("kind") == "grow"), None)


def _months(since: str, day: date) -> int:
    """Full months from the day the goal was set."""
    try:
        start = date.fromisoformat(str(since)[:10])
    except ValueError:
        return 0
    return max(0, (day.year - start.year) * 12 + day.month - start.month - (day.day < start.day))


def target(goal: dict[str, Any], day: date, ramp: dict[str, int]) -> int:
    return min(config.get("growth_share_max"), ramp["start"] + ramp["step"] * _months(goal.get("set_at", ""), day))


def lane(goal: dict[str, Any]) -> dict[str, Any] | None:
    """Today's AI lessons of a goal that teaches AI engineering: what `/work` runs beside the tasks."""
    from .. import teacher
    from ..tutor import exercises

    if exercises.AI_TOPIC not in (goal.get("topics") or []):
        return None
    minutes = int(goal.get("minutes_per_day") or goals.DEFAULT_MINUTES)
    left = max(0, minutes - teacher.summary()["minutes"])
    return {
        "id": "ai-lessons",
        "title": "AI lessons",
        "minutes": minutes,
        "minutes_left": left,
        "state": "open" if left else "done for today",
        "skill": "skills/careerbrew-ai-lessons/SKILL.md",
        "start": "careerbrew teach next --json",
        "finish": "careerbrew teach complete <step-id>",
    }


def push_tasks(tasks: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """The growth ideas careerbrew proposed: agent tasks titled as a work.yaml move."""
    titles = {a["move"] for a in curriculum("work.yaml")["areas"]}
    return [t for t in tasks if t.get("source") == "agent" and t.get("title") in titles]


def propose(day: date | None = None) -> dict[str, Any] | None:
    """Put the first next move in the inbox as a proposed task: at most one a day, none while 3 wait."""
    day = day or calendar.now().date()
    if not grow_goal():
        return None
    tasks = priorities.load()
    mine = push_tasks(tasks)
    if any(str(t.get("added_at", ""))[:10] == day.isoformat() for t in mine) or sum(t.get("status") == "proposed" for t in mine) >= MAX_WAITING:
        return None
    work = curriculum("work.yaml")
    found = moves(_areas(tasks, work), tasks, work)
    if not found:
        return None
    m = found[0]
    task = priorities.add(m["move"], 3, 3, 2.0, [f"ai-{m['area']}"], source="agent", why=f"{m['benefit']} First step: {m['first_step']}")
    from ..day import inbox

    inbox.offer_task(task)
    events.emit("growth.idea", status="proposed")
    return task


def _days_path():
    return paths.sub("growth", "days.jsonl")


def record_day(day: date | None = None) -> None:
    """At the end of the day, keep the day's counts: hours and target, no titles. A second end replaces the row."""
    day = day or calendar.now().date()
    goal = grow_goal()
    if not goal:
        return
    work = curriculum("work.yaml")
    finished = [t for t in priorities.load() if t.get("status") == "done" and str(t.get("done_at", ""))[:10] == day.isoformat()]
    row = {
        "day": day.isoformat(),
        "ai_h": round(float(sum(_hours(t) for t in finished if area_of(t, work))), 2),
        "hours": round(float(sum(_hours(t) for t in finished)), 2),
        "target": target(goal, day, work["ramp"]),
    }
    rows = [r for r in store.read_jsonl(_days_path()) if r.get("day") != row["day"]]
    store.write_jsonl(_days_path(), [*rows, row])
    events.emit("growth.day", ai_h=row["ai_h"], hours=row["hours"], target=row["target"])


def weeks(day: date) -> list[dict[str, float]]:
    """AI hours and all hours of the last 4 weeks from the evening counts, oldest first."""
    rows = store.read_jsonl(_days_path())
    out = []
    for back in (3, 2, 1, 0):
        last = day - timedelta(days=7 * back)
        first = last - timedelta(days=6)
        mine = [r for r in rows if first.isoformat() <= str(r.get("day", "")) <= last.isoformat()]
        out.append({k: round(float(sum(r.get(k, 0) for r in mine)), 2) for k in ("ai_h", "hours")})
    return out


def _hours(task: dict[str, Any]) -> float:
    try:
        actual = priorities.hours(task["actual_h"])
    except (KeyError, TypeError, ValueError):
        return priorities.estimate(task)
    return actual


def _share(rows: list[tuple[str | None, float]]) -> int | None:
    total = sum(h for _, h in rows)
    return round(100 * sum(h for a, h in rows if a) / total) if total else None


def _recent(task: dict[str, Any], day: date) -> bool:
    done = str(task.get("done_at", ""))[:10]
    return task.get("status") == "done" and (day - timedelta(days=WINDOW_DAYS - 1)).isoformat() <= done <= day.isoformat()


def share_now(day: date, tasks: list[dict[str, Any]], work: dict[str, Any]) -> int | None:
    return _share([(area_of(t, work), _hours(t)) for t in tasks if _recent(t, day)])


def bonus(now: int | None, goal_target: int) -> float:
    """The ranking bonus of an open AI task: 1.5 to 2.5, more while the share is further below the target."""
    gap = 1.0 if now is None else min(1.0, max(0.0, (goal_target - now) / goal_target))
    return round(1.5 + gap, 2)


def push(day: date, tasks: list[dict[str, Any]]) -> tuple[float, dict[str, Any]] | None:
    """(bonus, work.yaml) while a grow goal exists, else None: ranking is unchanged."""
    goal = grow_goal()
    if not goal:
        return None
    work = curriculum("work.yaml")
    return bonus(share_now(day, tasks, work), target(goal, day, work["ramp"])), work


def _areas(tasks: list[dict[str, Any]], work: dict[str, Any]) -> list[dict[str, Any]]:
    from ..tutor import exercises

    catalog = curriculum("areas.yaml")["areas"]
    from .. import teacher

    known = set(teacher.state().get("confirmed_patterns", []))
    solved = exercises.status()
    every = exercises.load()
    done = [area_of(t, work) for t in tasks if t.get("status") == "done"]
    out = []
    for a in catalog:
        mine = [e for e in every if e["pattern"] == a["pattern"]]
        out.append(
            {
                "id": a["id"],
                "title": a["title"],
                "lesson": a["pattern"] in known,
                "solved": sum(1 for e in mine if solved.get(e["id"], {}).get("solved")),
                "exercises": len(mine),
                "done_tasks": done.count(a["id"]),
            }
        )
    return out


def moves(areas: list[dict[str, Any]], tasks: list[dict[str, Any]], work: dict[str, Any]) -> list[dict[str, Any]]:
    """Up to 3 next moves: areas learned but not yet used at work first, then the next untaught areas."""
    taken = {_words(t.get("title", "")) for t in tasks}
    ready = [a["id"] for a in areas if a["lesson"] and not a["done_tasks"]]
    order = ready + [a["id"] for a in areas if not a["lesson"] and a["id"] not in ready]
    by_id = {a["id"]: a for a in work["areas"]}
    out = []
    for aid in order:
        a = by_id[aid]
        if _words(a["move"]) not in taken:
            out.append({"area": aid, **{k: a[k] for k in ("move", "benefit", "first_step", "evidence")}})
        if len(out) == 3:
            break
    return out


def report(day: date | None = None) -> dict[str, Any]:
    day = day or calendar.now().date()
    goal = grow_goal()
    if not goal:
        return {"goal": None, "suggest": SUGGEST, "lane": None}
    work = curriculum("work.yaml")
    tasks = priorities.load()
    finished = [(area_of(t, work), _hours(t)) for t in tasks if _recent(t, day)]
    waiting = [(area_of(t, work), priorities.estimate(t)) for t in tasks if priorities.is_open(t)]
    now, open_now, goal_target = _share(finished), _share(waiting), target(goal, day, work["ramp"])
    amount = bonus(now, goal_target)
    areas = _areas(tasks, work)
    from ..day import planner

    ranked = priorities.rank(planner._gap_priorities(), today=day)
    top = [{"id": t["id"], "title": t["title"], "area": a} for t in ranked if (a := area_of(t, work))][:3]
    why = f"AI tasks rank {amount:g} points higher while your share is " + ("unknown" if now is None else f"{now}%") + f" and the target is {goal_target}%"
    return {
        "goal": {k: goal.get(k) for k in ("title", "topics", "minutes_per_day", "set_at")},
        "share": {
            "now": now,
            "now_why": None if now is not None else NOTHING_FINISHED,
            "open": open_now,
            "open_why": None if open_now is not None else NOTHING_OPEN,
            "target": goal_target,
        },
        "tasks": top,
        "areas": areas,
        "moves": moves(areas, tasks, work),
        "push": {"bonus": amount, "why": why},
        "lane": lane(goal),
        "weeks": weeks(day),
    }


def public(r: dict[str, Any]) -> dict[str, Any]:
    """The report without task titles (business text): ids, areas and counts."""
    return {**r, "tasks": [{k: v for k, v in t.items() if k != "title"} for t in r["tasks"]]} if r.get("tasks") else r


def text(r: dict[str, Any]) -> str:
    """One screen: share against target, top AI tasks, areas, next moves."""
    if not r["goal"]:
        return f"No growth goal yet. Only you set it, in your own terminal:\n  {r['suggest']}"
    s = r["share"]
    pct = lambda v, why: why if v is None else f"{v}%"  # noqa: E731
    lines = [f"Growing into AI engineering: {r['goal']['title']}", f"AI share of finished work (28 days): {pct(s['now'], s['now_why'])}; target {s['target']}%; open tasks: {pct(s['open'], s['open_why'])}", r["push"]["why"] + "."]
    lines.append("Top AI tasks:" if r["tasks"] else "Top AI tasks: none open")
    lines += [f"  {t['id']} [{t['area']}] {t.get('title', '')}".rstrip() for t in r["tasks"]]
    lines.append("AI hours of all hours by week, last 4: " + ", ".join(f"{w['ai_h']:g}/{w['hours']:g}" for w in r["weeks"]))
    lines.append("Areas (lesson, exercises, work done):")
    lines += [f"  {a['title']}: {'learned' if a['lesson'] else 'not yet'}, {a['solved']}/{a['exercises']}, {a['done_tasks']}" for a in r["areas"]]
    lines.append("Next moves:" if r["moves"] else "Next moves: all are already tasks")
    lines += [f"  [{m['area']}] {m['move']}. First step: {m['first_step']}" for m in r["moves"]]
    return "\n".join(lines)
