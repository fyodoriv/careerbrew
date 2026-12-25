"""Owner-set goals: long-term goals and a queue of upcoming goals; the nearest one drives the schedule and the teacher.

Only the owner sets goals. careerbrew never writes this file on its own: the web app
(which only the owner's browser can reach, with the web token) and the CLI on an
interactive terminal can change it; agents may suggest, never set (see the `teacher` skill).

Upcoming goals form a queue the owner edits freely (add, change, remove, reorder by date).
The current one is the nearest dated goal still ahead (else the first undated one); when
its date passes, the next takes over. The current goal decides the focus (which exercise patterns, card topics, and lessons
come first) and a daily study budget. Changing it re-plans today at once, so the day
plan and the teacher queue follow the new goal in the same response.
"""

from __future__ import annotations

import re
from datetime import date
from pathlib import Path
from typing import Any

from . import calendar, events, paths, store

KINDS = ("interview", "learn", "job-search", "promotion", "custom", "grow")
JOB_HUNT_KINDS = ("interview", "job-search")  # job-hunt data: never saved on a corporate machine
DEFAULT_MINUTES = 90
CODING_STEPS = {"technical-phone-screen", "coding-onsite", "online-assessment", "pair-programming", "take-home"}
APPLICATION_STAGES = {"warm-up", "applications", "top pick", "stretch", "interview loops", "negotiation"}  # job-switch weeks


class GoalError(ValueError):
    pass


def _path() -> Path:
    return paths.sub("goals.yaml")


def _current(queue: list[dict[str, Any]], today: date | None = None) -> dict[str, Any] | None:
    """The goal that drives the schedule: the nearest dated goal still ahead, else the first undated one."""
    t = (today or calendar.now().date()).isoformat()
    ahead = sorted((g for g in queue if g.get("date") and g["date"] >= t), key=lambda g: g["date"])
    return ahead[0] if ahead else next((g for g in queue if not g.get("date")), None)


def study_goal(today: date | None = None) -> dict[str, Any] | None:
    """The goal that drives lessons and study blocks: the current goal, except that on a corporate role
    a `grow` goal anywhere in the queue wins over a promotion or custom goal (US-133)."""
    from . import machine

    queue = load()["queue"]
    goal = _current(queue, today)
    if (not goal or goal.get("kind") in ("promotion", "custom")) and machine.role() == "corporate":
        return next((g for g in queue if g.get("kind") == "grow"), goal)
    return goal


def load() -> dict[str, Any]:
    data = store.read_yaml(_path(), {}) or {}
    queue = data.get("queue")
    if queue is None:  # files written before the queue existed hold one "upcoming" goal
        queue = [data["upcoming"]] if data.get("upcoming") else []
    return {"long_term": data.get("long_term", []), "queue": queue, "upcoming": _current(queue), "history": data.get("history", [])}


def job_hunt_goals(data: Any) -> int:
    """How many saved goals (upcoming or past) are job-hunt data. A file that is not a mapping counts as one: refuse, do not guess."""
    if data in (None, {}):
        return 0
    if not isinstance(data, dict):
        return 1
    rows = [*(data.get("queue") or []), *(data.get("history") or []), *([data["upcoming"]] if data.get("upcoming") else [])]
    return sum(1 for g in rows if not isinstance(g, dict) or g.get("kind") in JOB_HUNT_KINDS)


def _save(data: dict[str, Any]) -> None:
    store.write_yaml(_path(), {"long_term": data["long_term"], "queue": data["queue"], "history": data["history"][-20:]})


def _slug(text: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", text.casefold()).strip("-")[:40] or "goal"


def _free_id(title: str, taken: set[str]) -> str:
    """The title's slug, with `-2`, `-3`, ... when an id is taken (a renamed goal keeps its old id, issue #859)."""
    base, n = _slug(title), 1
    while (gid := base if n == 1 else f"{base}-{n}") in taken:
        n += 1
    return gid


def _date(value: Any, field: str) -> str | None:
    if value in (None, ""):
        return None
    try:
        return date.fromisoformat(str(value)).isoformat()
    except ValueError as e:
        raise GoalError(f"{field} must be a date like 2026-11-05") from e


def set_long_term(items: list[dict[str, Any]]) -> dict[str, Any]:
    clean = []
    for it in items:
        text = " ".join(str(it.get("text", "")).split())
        if not text:
            continue
        clean.append({"id": it.get("id") or _slug(text), "text": text[:300], "by": _date(it.get("by"), "by")})
    data = load()
    data["long_term"] = clean
    _save(data)
    events.emit("goals.update", status="long_term", items=len(clean))
    return data


def _clean(goal: dict[str, Any]) -> dict[str, Any]:
    kind = str(goal.get("kind") or "custom")
    if kind not in KINDS:
        raise GoalError(f"kind must be one of {', '.join(KINDS)}")
    title = " ".join(str(goal.get("title", "")).split())
    if not title:
        raise GoalError("give the goal a title")
    minutes = goal.get("minutes_per_day", DEFAULT_MINUTES)
    try:
        minutes = int(minutes)
    except (TypeError, ValueError) as e:
        raise GoalError("minutes_per_day must be a whole number") from e
    if not 10 <= minutes <= 600:
        raise GoalError("minutes_per_day must be between 10 and 600")
    return {
        "id": str(goal.get("id") or "") or _slug(title),
        "kind": kind,
        "title": title[:200],
        "date": _date(goal.get("date"), "date"),
        "company": (str(goal.get("company") or "").strip() or None),
        "topics": [str(t).casefold().strip() for t in goal.get("topics") or [] if str(t).strip()],
        "minutes_per_day": minutes,
        "set_at": goal.get("set_at") or calendar.now_utc().isoformat(timespec="seconds"),
    }


def set_queue(queue: list[dict[str, Any]]) -> dict[str, Any]:
    """Replace every upcoming goal at once (add, edit, remove, reorder) and re-plan.

    Titles must differ. An edited goal keeps its id, even after a rename; a goal sent
    without an id gets its title's slug, with `-2`, `-3`, ... when that id is taken.
    """
    since = {g["title"].casefold(): g.get("set_at") for g in load()["queue"]}  # an edit keeps its date
    clean = [_clean({**g, "set_at": g.get("set_at") or since.get(" ".join(str(g.get("title", "")).split()).casefold())}) for g in queue]
    titles = [g["title"].casefold() for g in clean]
    if len(titles) != len(set(titles)):
        raise GoalError("two upcoming goals have the same title; make them different")
    taken: set[str] = set()
    fresh = []  # an edited goal keeps its id, even after a rename; a new goal gets a free one (issue #859)
    for given, g in zip(queue, clean, strict=True):
        if given.get("id") and g["id"] not in taken:
            taken.add(g["id"])
        else:
            fresh.append(g)
    for g in fresh:
        g["id"] = _free_id(g["title"], taken)
        taken.add(g["id"])
    from . import machine

    if machine.role() == "corporate" and any(g["kind"] in JOB_HUNT_KINDS for g in clean):
        raise GoalError("interview and job-search goals are personal-only and this machine's role is corporate. Set them on your personal machine (job-hunt data never goes on employer hardware).")
    data = load()
    before = data["upcoming"]
    data["queue"] = clean
    after = _current(clean)
    if before and (not after or after["id"] != before["id"]):
        data["history"] = [*data["history"], {**before, "replaced_at": calendar.now_utc().isoformat(timespec="seconds")}]
    _save(data)
    events.emit("goals.update", status="upcoming", items=len(clean))
    return {**load(), "plan": replan()}


def set_upcoming(goal: dict[str, Any] | None) -> dict[str, Any]:
    """Set the goal that drives the schedule now: replace the current one (None removes it) and re-plan."""
    data = load()
    current = data["upcoming"]
    queue = [g for g in data["queue"] if not current or g["id"] != current["id"]]
    if goal is not None:
        queue.insert(0, {**goal, "id": None})
    return set_queue(queue)


def set_or_queue(goal: dict[str, Any]) -> dict[str, Any]:
    """`goals set`: make the goal current, unless the current goal is dated before it (issue #828).

    Then the new goal joins the queue behind it, so a far target (a job switch months away)
    never drops a nearer goal (next week's onsite). A goal with the current goal's title is
    an edit of it. The result adds `kept` (the nearer goal that stayed current) and `replaced`.
    """
    data = load()
    current = data["upcoming"]
    new = _clean({**goal, "id": None})
    same = next((g for g in data["queue"] if g["title"].casefold() == new["title"].casefold()), None)
    new["id"] = same["id"] if same else _free_id(new["title"], {g["id"] for g in data["queue"]})
    new["set_at"] = (same or new).get("set_at") or new["set_at"]  # an edit never restarts a ramp (US-133)
    others = [g for g in data["queue"] if g["id"] != new["id"]]
    if current and current["id"] != new["id"] and current.get("date") and (not new["date"] or current["date"] < new["date"]):
        return {**set_queue([*others, new]), "kept": current, "replaced": None}
    replaced = current if current and current["id"] != new["id"] else None
    queue = [new, *(g for g in others if not current or g["id"] != current["id"])]
    return {**set_queue(queue), "kept": None, "replaced": replaced}


def set_or_queue_line(r: dict[str, Any], title: str) -> str:
    """What `goals set` prints: never drop or keep a goal without saying which one (issue #828)."""
    blocks = len([s for s in r["plan"]["schedule"] if s.get("goal")])
    replan = f"Today re-planned: {blocks} study block(s) first."
    if kept := r.get("kept"):
        name = " ".join(title.split())
        drives = (study_goal() or {}).get("title") == name
        then = ". Your lessons already follow the new goal." if drives else "; to switch sooner, remove it in Goals in the web app."
        return f"goal added to the queue: {name}. {kept['title']} stays current until {kept['date']}{then} {replan}"
    gone = r.get("replaced")
    return f"upcoming goal set: {r['upcoming']['title']}." + (f" It replaced: {gone['title']} (kept in history)." if gone else "") + f" {replan}"


def remove(goal_id: str) -> dict[str, Any]:
    return set_queue([g for g in load()["queue"] if g["id"] != goal_id])


def replan() -> dict[str, Any]:
    """Rebuild today's plan so it follows the current goal (study blocks first, then work)."""
    from .day import planner

    return planner.build(persist=True)


def days_left(goal: dict[str, Any] | None = None, today: date | None = None) -> int | None:
    goal = goal if goal is not None else load()["upcoming"]
    if not goal or not goal.get("date"):
        return None
    return max(0, (date.fromisoformat(goal["date"]) - (today or calendar.now().date())).days)


def teaches_ai(goal: dict[str, Any] | None) -> bool:
    """The goal asks for AI engineering (a promotion goal has no exercises to teach)."""
    from .tutor import exercises

    return bool(goal) and goal.get("kind") != "promotion" and exercises.AI_TOPIC in (goal.get("topics") or [])


def focus(goal: dict[str, Any] | None = None) -> dict[str, Any]:
    """What the goal means for study: exercise patterns, card topics, and the activities in order."""
    from .tutor import exercises

    goal = goal if goal is not None else load()["upcoming"]
    if goal and goal.get("kind") == "grow":
        return _grow_focus(goal)
    out = _focus_by_kind(goal)
    if teaches_ai(goal):  # the AI track first, then the classic patterns the kind picked
        out["patterns"] = [*exercises.AI_PATTERNS, *out["patterns"]]
        if "exercise" not in out["activities"]:
            out["activities"] = ["exercise", *out["activities"]]
    return out


def _grow_focus(goal: dict[str, Any]) -> dict[str, Any]:
    from .tutor import exercises

    topics = goal.get("topics") or []
    if exercises.AI_TOPIC in topics:
        patterns = list(exercises.AI_PATTERNS)
    else:
        patterns = [p for p in exercises.PATTERNS if p in topics] or list(exercises.PATTERNS)
    return {"patterns": patterns, "card_topics": topics, "activities": ["exercise", "lesson", "cards"], "why": "growing at your current job"}


def _focus_by_kind(goal: dict[str, Any] | None) -> dict[str, Any]:
    from .tutor import exercises

    all_patterns = list(exercises.PATTERNS)
    if not goal:
        return {"patterns": all_patterns, "card_topics": [], "activities": ["exercise", "cards", "lesson"], "why": "the default order (no upcoming goal yet)"}
    topics = goal.get("topics") or []
    if goal["kind"] == "interview":
        from . import interview

        info = interview.loop_for(goal.get("company") or "") if goal.get("company") else {"loop": []}
        steps = [s["id"] for s in info["loop"]]
        # A partly sourced loop keeps the default loop's rounds its research did not cover (issue #780).
        study = set(steps) | set(info.get("uncovered") or [])
        activities = []
        if CODING_STEPS & study or not steps:
            activities.append("exercise")
        if "system-design" in study:
            activities.append("system-design")
        if {"behavioral", "hiring-manager", "bar-raiser"} & study or not steps:
            activities.append("behavioural")
        activities += ["cards", "mistakes"]
        card_topics = ["system design"] * ("system-design" in study) + ["behavioural", "leadership"]
        why = f"{goal.get('company') or 'the'} interview loop"
        if info.get("known") is False:
            why = f"shared default loop for {goal['company']}. Ask the careerbrew-company-research skill to research this company."
        return {"patterns": [p for p in all_patterns if p in topics] or all_patterns, "card_topics": card_topics + topics, "activities": activities, "loop": steps, "why": why}
    if goal["kind"] == "learn":
        pats = [p for p in all_patterns if p in topics]
        return {"patterns": pats or all_patterns, "card_topics": [t for t in topics if t not in pats], "activities": (["exercise"] if pats else []) + ["lesson", "cards", "mistakes"], "why": "your learning topics"}
    if goal["kind"] == "job-search":
        return {"patterns": all_patterns, "card_topics": topics, "activities": ["applications", "exercise", "cards"], "why": "the jobs you chose"}
    if goal["kind"] == "promotion":
        return {"patterns": [], "card_topics": topics, "activities": ["promotion", "cards"], "why": "your promotion case"}
    return {"patterns": all_patterns, "card_topics": topics, "activities": ["exercise", "cards", "lesson"], "why": "your goal"}


def _before_applications(day: date) -> bool:
    """True before the first application week of the saved job-switch plan (goals.rs `before_applications`)."""
    from .jobs import center

    weeks = (center.switch(day) or {}).get("weeks", [])
    starts = [date.fromisoformat(w["date"]) for w in weeks if w["stage"].casefold() in APPLICATION_STAGES]
    return bool(starts) and day < min(starts)


def study_blocks(today: date | None = None) -> list[dict[str, Any]]:
    """Today's study blocks for the upcoming goal, sized to its daily budget and the days left."""
    from . import machine
    from .tutor import exercises

    goal = study_goal(today)
    if not goal or (machine.role() == "corporate" and goal["kind"] in ("interview", "job-search")):
        return []  # job-hunt study never lands on a corporate machine
    f = focus(goal)
    minutes = int(goal.get("minutes_per_day") or DEFAULT_MINUTES)
    left = days_left(goal, today)
    if left == 0:
        return [{"id": "goal:review", "title": f"Goal day: {goal['title']}. Light review only, then rest.", "minutes": min(minutes, 30), "goal": True, "reason": "the goal is today"}]
    blocks: list[dict[str, Any]] = []
    acts = f["activities"]
    if goal["kind"] == "job-search" and _before_applications(today or calendar.now().date()):
        acts = [a for a in acts if a != "applications"]  # study first, as the plan says
    share = {a: 1 for a in acts}
    if "exercise" in share:
        share["exercise"] = 2
    total = sum(share.values())
    for a in acts:
        m = max(10, round(minutes * share[a] / total / 5) * 5)
        if a == "exercise":
            todo = [e for e in exercises.track_order(exercises.load(), f["patterns"]) if e["pattern"] in f["patterns"] and not exercises.status().get(e["id"], {}).get("solved")]
            per_day = max(1, -(-len(todo) // left)) if left else 2
            title = f"Coding: {min(per_day, max(1, m // 20))} exercise(s) in {todo[0]['pattern']}" if todo else "Coding: review solved exercises"
            blocks.append({"id": "goal:exercise", "title": title, "minutes": m, "goal": True, "reason": f.get("why", "")})
        elif a == "cards":
            blocks.append({"id": "goal:cards", "title": "Flashcards: due reviews, then new cards" + (f" ({', '.join(f['card_topics'][:2])})" if f["card_topics"] else ""), "minutes": m, "goal": True, "reason": f.get("why", "")})
        elif a == "mistakes":
            blocks.append({"id": "goal:mistakes", "title": "Mistake review: your prevention cards", "minutes": max(10, m // 2), "goal": True, "reason": "so mistakes do not repeat"})
        else:
            label = {
                "system-design": "System design: one practice design",
                "behavioural": "Behavioural: one STAR story out loud",
                "lesson": "Lesson: learn and confirm one topic",
                "applications": "Applications: prepare one chosen job",
                "promotion": "Promotion: close one gap",
            }.get(a, a)
            blocks.append({"id": f"goal:{a}", "title": label, "minutes": m, "goal": True, "reason": f.get("why", "")})
    return blocks
