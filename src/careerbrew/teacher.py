"""Teacher mode: one step at a time toward the owner's upcoming goal.

`next_step()` returns the single most useful thing to do now, in this order:
1. an approval an agent is waiting on (it blocks work, so it comes first),
2. the prevention card of a mistake that just repeated,
3. due flashcards (spacing before new material), one card per step,
4. a lesson to confirm before the first exercise of a new pattern,
5. one new AI engineering card after each solved exercise (a second one where an area has more cards than
   exercises), from an area whose lesson is confirmed or, for system design, whose first drill is done,
6. the next exercise for the goal's patterns, then this week's drill (the one the saved plan names, else one
   AI drill a week) once an exercise is solved; a drill that did not fit a day comes first the next day,
7. a card the owner wrote that has not been validated yet,
8. a resume to send for a job the owner chose (careerbrew prepares; the owner sends),
then "done for today" when the goal's daily minutes are used.

`complete(step, result)` records the outcome (timed), applies the teaching rules in
`knowledge/teaching.yaml` (hints after failures, the solution after three, a lesson
again after "not yet"), and returns a short, polite message plus the next step.
`improvements()` turns signals (slow steps, stuck exercises, repeated mistakes, skips,
leeches, "not yet" answers) into proposals the `teacher` skill applies, so most
feedback is predicted and fixed before the owner has to write it.
"""

from __future__ import annotations

import fcntl
import re
import statistics
import sys
from collections import Counter
from datetime import UTC, date, datetime, timedelta
from pathlib import Path
from typing import Any

import yaml

from . import approvals, calendar, events, goals, machine, paths, store
from .tutor import cards, engine, exercises, mistakes

HINTS_BEFORE_SOLUTION = 3
DRILL_MINUTES = {"llm system design": 30, "ai debugging": 15, "ai project deep-dive": 15}  # a drill's own `minutes` wins
INTERVIEW_HEADING, TEAM_HEADING = "## In the interview", "## When you explain it to your team"
JOB_WORDING = re.compile("interview", re.IGNORECASE)  # guide links that name job hunting are left out at work


# Fixes the teacher applies on its own, without waiting for anyone; the rest wait for the teacher skill.
AUTO = {
    "repeat-mistake": "applied: exercises now open with a 'watch out' tip for the mistake kinds you make most",
    "stuck-exercise": "applied: a worked example after two failures, the reference solution after three, and the exercise comes back later",
    "low-confirm": "applied: the lesson comes back with a worked example",
    "card-leech": "applied: the card is suspended so it stops costing time",
}


def rules() -> dict[str, Any]:
    return yaml.safe_load((paths.REPO_ROOT / "knowledge" / "teaching.yaml").read_text(encoding="utf-8")) or {}


def rules_version() -> str:
    return store.digest((paths.REPO_ROOT / "knowledge" / "teaching.yaml").read_text(encoding="utf-8"))[:8]


def _log_path() -> Path:
    return paths.data_root() / "teach" / "steps.jsonl"  # reading creates no folder


def _state_path() -> Path:
    return paths.data_root() / "teach" / "state.json"  # reading creates no folder


def _drafts_path() -> Path:
    return paths.data_root() / "teach" / "drafts.json"  # reading creates no folder


def _explanations_path() -> Path:
    return paths.data_root() / "teach" / "explanations.jsonl"  # reading creates no folder


def explanations() -> list[dict[str, Any]]:
    """The lessons the owner explained back in their own words, oldest first (encrypted at rest; issue #858)."""
    return store.read_jsonl(_explanations_path())


def save_draft(exercise_id: str, code: str) -> None:
    """Keep typed exercise code on disk (encrypted at rest), so a restart or reload does not lose it."""
    if not exercise_id or len(code) > 100_000:
        raise ValueError("send an exercise id and at most 100000 characters of code")
    store.write_json(_drafts_path(), {**drafts(), exercise_id: code})


def drafts() -> dict[str, str]:
    return store.read_json(_drafts_path(), {}) or {}


def log() -> list[dict[str, Any]]:
    return store.read_jsonl(_log_path())


def _today_rows() -> list[dict[str, Any]]:
    """Today's log rows. Rows are stamped in UTC; count each by its day in the settings zone, the zone of `calendar.now()`.

    The machine's own zone plays no part: today and each row's day must come from one zone, or a step late in the
    evening (already tomorrow in UTC, or on the machine) counts on no day.
    """
    tz = calendar.local_tz()
    today = calendar.now().astimezone(tz).date()
    return [r for r in log() if datetime.fromisoformat(r["at"]).astimezone(tz).date() == today]


def state() -> dict[str, Any]:
    return store.read_json(_state_path(), {}) or {}


def _save_state(s: dict[str, Any]) -> None:
    store.write_json(_state_path(), s)


def _today_minutes() -> int:
    return sum(int(r.get("seconds") or 0) for r in _today_rows()) // 60


def _confirmed_patterns() -> set[str]:
    return set(state().get("confirmed_patterns", []))


def _validated_cards() -> set[str]:
    return set(state().get("validated_cards", []))


def _sent_jobs() -> set[str]:
    from .jobs import strategy

    applied = {r.get("posting_id") or r.get("company", "").casefold() for r in store.read_jsonl(strategy.applications_path())}
    return applied | set(state().get("skipped_jobs", []))


def _design_drill(row: dict[str, Any]) -> bool:
    return row["kind"] == "drill" and row["outcome"] != "skipped" and str(row.get("ref", "")).startswith("ai-sd-")


def _areas() -> list[dict[str, Any]]:
    return yaml.safe_load((paths.REPO_ROOT / "knowledge" / "curricula" / "ai-engineering" / "areas.yaml").read_text(encoding="utf-8"))["areas"]


def _new_area_card(patterns: list[str]) -> dict[str, Any] | None:
    """The new card due now, from an AI engineering area whose lesson is confirmed.

    A new card used to wait until no exercise was left, so the AI cards never started and spacing had nothing to
    bring back. Taking turns also mixes recall with practice (Rohrer and Taylor 2007, interleaving).
    One card follows each solved exercise. A second follows where an area has at least as many unseen cards as
    unsolved exercises, so all its cards are out by its last exercise (#1329). System design has no exercises: it opens with its first
    finished design drill, which brings its first card, or after every other lesson is confirmed.
    """
    if not any(p in exercises.AI_PATTERNS for p in patterns):
        return None
    rows = log()
    # The last exercise, new card or design drill decides. A review, a lesson or an approval in between does not cancel the card.
    history = [r for r in rows if r["kind"] == "exercise" or r.get("new") or _design_drill(r)]
    second = bool(history) and bool(history[-1].get("new"))
    if len(history) <= second:
        return None
    last = history[-1 - second]
    if last["kind"] == "exercise" and last["outcome"] != "pass" or second and last["kind"] != "exercise":
        return None
    areas = _areas()
    known = _confirmed_patterns()
    opened = all(a["pattern"] in known for a in areas if a["pattern"]) or any(_design_drill(r) for r in rows)
    started = [a for a in areas if (a["pattern"] in known if a["pattern"] else opened)]
    if last["kind"] == "drill":
        started = [a for a in started if not a["pattern"]]
    catalog = exercises.load()
    solved = next((e["pattern"] for e in catalog if e["id"] == last["ref"]), None)
    if second:
        done = exercises.status()
        left = Counter(e["pattern"] for e in catalog if not (done.get(e["id"], {}).get("solved") or done.get(e["id"], {}).get("synced")))
        started = [a for a in started if cards.unseen(a["card_tag"]) >= left[a["pattern"]]]
    return cards.next_new([a["card_tag"] for a in sorted(started, key=lambda a: a["pattern"] != solved)])  # the area just practiced first


def _lesson_name(pattern: str) -> str:
    """The course's own name for an AI engineering pattern, with its capitals; else the pattern."""
    return _course_text(pattern, "title", pattern)


def _lesson_check(ex: dict[str, Any]) -> str:
    """The question that ends a lesson. An AI lesson asks about its own trap."""
    ai = ex["pattern"] in exercises.AI_PATTERNS
    plain = "In one sentence, what is the trap in this lesson, and how do you avoid it?" if ai else f"In one sentence, when would you use {ex['pattern']}?"
    opens = next(e["id"] for e in exercises.load() if e["pattern"] == ex["pattern"]) == ex["id"]
    return _course_text(ex["pattern"], "check", plain) if opens else plain


def _course_text(pattern: str, key: str, plain: str) -> str:
    """One text of an AI engineering area; else `plain`."""
    if pattern not in exercises.AI_PATTERNS:
        return plain
    path = paths.REPO_ROOT / "knowledge" / "curricula" / "ai-engineering" / "areas.yaml"
    data = yaml.safe_load(path.read_text(encoding="utf-8")) if path.is_file() else None
    areas = data.get("areas") if isinstance(data, dict) else None
    return next((t for a in (areas if isinstance(areas, list) else []) if isinstance(a, dict) and a.get("pattern") == pattern and isinstance(t := a.get(key), str) and t.strip()), plain)


def _local_day(at: str) -> date:
    try:
        return datetime.fromisoformat(str(at)).astimezone(calendar.local_tz()).date()
    except ValueError:
        return date.min  # a bad saved date counts for no week


def _plan_drills(today: date, ids: list[str]) -> list[str]:
    """Drill ids the saved job-switch plan names for this week, in the order the week names them (#1330)."""
    from .jobs import center

    folder = paths.data_root() / "out" / "reports"
    named = sorted((m.group(1), p) for p in folder.glob(center.SWITCH_GLOB) if (m := center.SWITCH_NAME.fullmatch(p.name))) if folder.is_dir() else []
    weeks: list[Any] = []
    for _, page in reversed([(d, p) for d, p in named if center._day(d)]):  # noqa: SLF001 (the plan's own readers)
        data = center._load(page)  # noqa: SLF001
        if data is None:
            break
        if weeks := center._list(data, "weeks"):  # noqa: SLF001 (a newer file may hold companies only)
            break
    for row in weeks:
        start = center._day(row.get("date")) if isinstance(row, dict) else None  # noqa: SLF001
        if start is None or not start <= today < start + timedelta(days=7):
            continue
        text = " ".join(str(row.get(k) or "") for k in ("main", "side", "check", "stage"))
        found = sorted((m.start(), i) for i in ids if (m := re.search(rf"(?<![\w-]){re.escape(i)}(?![\w-])", text)))
        return [i for _, i in found]
    return []


def _ai_ladder() -> list[str]:
    """AI drills in teaching order: the areas whose lesson is confirmed, then system design once all are."""
    areas, known = _areas(), _confirmed_patterns()
    out = [d for a in areas if a["pattern"] in known for d in a["drills"]]
    if all(a["pattern"] in known for a in areas if a["pattern"]):
        out += [d for a in areas if not a["pattern"] for d in a["drills"]]
    return out


DEEP_DIVE = "ai project deep-dive"


def _week_drill(goal: dict[str, Any], day: date | None = None) -> tuple[dict[str, Any], str] | None:
    """The drill of `day`'s week and why, or None. A corporate machine never reads a plan and gets AI drills only."""
    today = day or calendar.now().astimezone(calendar.local_tz()).date()
    corporate = machine.role() == "corporate"
    daily = corporate and goals.teaches_ai(goal) and _ai_exercises_done()
    since = today if daily else today - timedelta(days=today.weekday())  # Monday
    tried = {a["item"] for a in engine.attempts() if _local_day(a["at"]) >= since}
    tried |= {r["ref"] for r in log() if r["kind"] == "drill" and _local_day(r["at"]) >= since}
    items = engine.items()
    if not corporate and (named := _plan_drills(today, list(items))):
        pick = next((i for i in named if i not in tried), None)
        return (items[pick], "Your plan names this drill for this week.") if pick else None
    if not goals.teaches_ai(goal) or any(items[i]["topic"] in engine.AI_DRILL_TOPICS for i in tried if i in items):
        return None
    # At work, skip the drills about a past project of your own: they prepare an interview.
    topics = [t for t in engine.AI_DRILL_TOPICS if not (corporate and t == DEEP_DIVE)]
    ladder = [i for i in _ai_ladder() if i in items and items[i]["topic"] in topics]
    done = [a["item"] for a in engine.attempts() if a["item"] in ladder]
    states = engine.cards()
    new = next((i for i in ladder if i not in done), None)
    due = min((i for i in ladder if i in done and i in states and states[i].due <= engine.now()), key=lambda i: states[i].due, default=None)
    # A repeat and a new drill take turns, so one hard drill never holds back the rest.
    pick = (new or due) if done and done.count(done[-1]) > 1 else (due or new)
    pace = "One AI drill a day, now that the exercises are done." if daily else "One AI drill a week."
    return (items[pick], f"{pace} Answer from memory, then mark what you covered.") if pick else None


def _ai_exercises_done() -> bool:
    st = exercises.status()
    return all(st.get(e["id"], {}).get("solved") or st.get(e["id"], {}).get("synced") for e in exercises.load() if e["pattern"] in exercises.AI_PATTERNS)


def _drill_step(item: dict[str, Any], why: str) -> dict[str, Any]:
    drill = {"id": item["id"], "topic": item["topic"], "teach": item.get("teach", ""), "prompt": item["prompt"], "minutes": _drill_minutes(item), "criteria": engine.criteria(item)}
    return _step("drill", f"Drill: {item['topic']}", why, drill=drill)


def _drill_minutes(item: dict[str, Any]) -> int:
    return int(item.get("minutes") or DRILL_MINUTES.get(item["topic"], 20))


def _drill_waited(goal: dict[str, Any], budget: int) -> tuple[dict[str, Any], str] | None:
    """That day's drill, when nothing is studied today and the last study day solved an exercise but had no room for it."""
    if any(r["kind"] in ("card", "lesson", "exercise", "drill") for r in _today_rows()):
        return None
    today = calendar.now().astimezone(calendar.local_tz()).date()
    earlier = [r for r in log() if _local_day(r["at"]) < today]
    if not earlier:
        return None
    last = max(_local_day(r["at"]) for r in earlier)
    rows = [r for r in earlier if _local_day(r["at"]) == last]
    solved = any(r["kind"] == "exercise" and r["outcome"] == "pass" for r in rows)
    drill = _week_drill(goal, last) if solved and not any(r["kind"] == "drill" for r in rows) else None
    return drill if drill and sum(int(r.get("seconds") or 0) for r in rows) // 60 + _drill_minutes(drill[0]) > budget else None


def step_id(step: dict[str, Any]) -> str:
    """A step's stable id: its kind and item, plus how many times that pair is already recorded.

    `teach complete` takes it, so a repeat or an old id never records twice."""
    kind = step["kind"]
    ref = _ref(step) or (step.get("approval") or {}).get("id") or (step.get("mistake") or {}).get("at") or (step.get("job") or {}).get("posting_id") or ""
    seen = sum(1 for r in log() if r["kind"] == kind and r.get("ref", "") == _ref(step))
    return f"{kind}:{str(ref).replace(' ', '-')}" + (f"#{seen}" if seen else "")


def _ref(step: dict[str, Any]) -> str:
    return (step.get("exercise") or {}).get("id") or (step.get("card") or {}).get("id") or (step.get("drill") or {}).get("id") or step.get("pattern") or ""


def for_machine(value: Any) -> Any:
    """Every string a step or a message holds, worded for this machine: at work no job-hunt wording shows."""
    return _at_work(value) if machine.role() == "corporate" else value


def _at_work(value: Any) -> Any:
    if isinstance(value, str):
        return value.replace(INTERVIEW_HEADING, TEAM_HEADING)
    if isinstance(value, dict):
        out = {k: _at_work(v) for k, v in value.items()}
        if isinstance(out.get("guides"), list):
            out["guides"] = [g for g in out["guides"] if not JOB_WORDING.search(f"{g.get('title', '')} {g.get('url', '')}")]
        return out
    if isinstance(value, list):
        return [_at_work(v) for v in value]
    return value


def _step(kind: str, title: str, why: str, **data: Any) -> dict[str, Any]:
    # The step timer runs on the wall clock: it measures real seconds, and a pinned clock never moves.
    return for_machine({"kind": kind, "title": title, "why": why, "started": datetime.now(UTC).isoformat(timespec="seconds"), **data})


def next_step() -> dict[str, Any]:
    goal = goals.study_goal()
    focus = goals.focus(goal)
    budget = int((goal or {}).get("minutes_per_day") or goals.DEFAULT_MINUTES)
    for a in approvals.pending()[:1] if machine.role() != "corporate" else []:  # at work they keep to their own view
        return _step("approve", f"Approve or reject: {a['title']}", "An agent is waiting for your decision.", approval=a)
    if not goal:
        # #54: no goal means no measured reason to study; lessons wait until the owner picks one.
        return _step("goal", "Set a goal first", "Lessons and exercises follow your upcoming goal, and none is set yet.", setup='careerbrew goals set "<your goal>"')
    recent = mistakes.load()[-5:]
    rep = next((m for m in reversed(recent) if m["repeat"] and m["at"] > state().get("last_alarm", "")), None)
    if rep:
        return _step("mistake", f"This mistake repeated: {rep['kind'].replace('-', ' ')} in {rep['pattern']}", "Repeated mistakes get fixed first, so they stop.", mistake=rep)
    if _today_minutes() >= budget:
        return _step("done", "That is today's study time. Well done.", f"You used your {budget} minutes for {'today' if machine.role() == 'corporate' else goal['title']}.", summary=summary())
    if waited := _drill_waited(goal, budget):
        return _drill_step(*waited)
    drill = _week_drill(goal)
    # At work only the cards of the AI areas show: the other decks practise for interviews.
    tags = {a["card_tag"] for a in _areas()} if machine.role() == "corporate" else None
    due = cards.queue(limit=1, topics=focus.get("card_topics"), tags=tags)
    low = _low_rated_kinds()
    # At work an AI goal stays on AI: its drills and cards follow the last exercise, never interview puzzles.
    only_ai = machine.role() == "corporate" and goals.teaches_ai(goal)
    if (back := _retry_due(only_ai)) is not None:  # the exercise the solution was shown for comes back, as promised (issue #185)
        return back
    if due and due[0]["mode"] == "review" and not ("card" in low and "exercise" not in low):
        c = due[0]
        return _step("card", c["question"], "Due cards come before new material, so you keep what you learned.", card=c)
    if not ("card" in low and "exercise" not in low) and (c := _new_area_card(focus["patterns"])) is not None:
        return _step("card", c["question"], "One new card from an area you have started. It comes back later, so you keep it.", card=c)
    later = {r["ref"] for r in _today_rows() if r["kind"] == "lesson" and r["outcome"] == "skipped"}  # back tomorrow
    skip = set(state().get("retry_later", [])) | {e["id"] for e in exercises.load() if e["pattern"] in later}
    ex = exercises.next_exercise(focus["patterns"], skip=skip) if "exercise" in focus["activities"] or not goal else None
    if ex and only_ai and ex["pattern"] not in exercises.AI_PATTERNS:
        ex = None
    if drill and (ex is None or any(r["kind"] == "exercise" and r["outcome"] == "pass" for r in _today_rows())):
        # After the day's exercises, when it still fits; a day with no study yet always has room.
        if _today_minutes() + _drill_minutes(drill[0]) <= budget or not _today_rows():
            return _drill_step(*drill)
    if ex and ex["pattern"] not in _confirmed_patterns():
        extra: dict[str, Any] = {}
        if any(r["kind"] == "lesson" and r["outcome"] == "not-yet" and r["ref"] == ex["pattern"] for r in log()):
            # low-confirm fix, applied automatically: the second time, the lesson comes with a tiny worked example
            first = next(e for e in exercises.load() if e["pattern"] == ex["pattern"])
            extra["example"] = {"title": first["title"], "statement": first["statement"], "solution": first["solution"]}
        if ex.get("guides"):
            extra["guides"] = ex["guides"]
        return _step(
            "lesson",
            f"Lesson: {_lesson_name(ex['pattern'])}",
            f"You are about to start {ex['pattern']} exercises; learn the idea first.",
            pattern=ex["pattern"],
            lesson=ex["lesson"],
            prompt=_lesson_check(ex),
            **extra,
        )
    if ex:
        tries = [a for a in exercises.attempts(ex["id"]) if not a["correct"]]
        public = {k: ex[k] for k in ("id", "order", "pattern", "difficulty", "title", "statement", "signature", "lesson")}
        public["starter"] = drafts().get(ex["id"]) or ex.get("starter") or f"{ex['signature']}\n    pass\n"
        public["hints"] = ex["hints"][: min(len(tries), len(ex["hints"]))]
        if len(tries) >= 2:  # worked-example rule: study a solved example from the same pattern before the third try
            done = exercises.status()
            prior = [e for e in exercises.load() if e["pattern"] == ex["pattern"] and e["order"] < ex["order"] and done.get(e["id"], {}).get("solved")]
            if prior:
                public["worked_example"] = {"title": prior[-1]["title"], "statement": prior[-1]["statement"], "solution": prior[-1]["solution"]}
        public["watch_out"] = watch_out(ex)
        public["tests"] = [{"args": t.get("args", t.get("ops")), "expected": t["expected"], "note": t.get("note", "")} for t in ex["tests"][:2]]
        return _step("exercise", ex["title"], f"Next in the curriculum for {focus['why']}: {ex['pattern']}, {ex['difficulty']}.", exercise=public, attempts=len(tries))
    if due:
        c = due[0]
        return _step("card", c["question"], "A due card." if c["mode"] == "review" else "A new card for your goal.", card=c)
    mine = [c for c in cards.all_cards().values() if c["deck"] in ("mine", "notion") and c["id"] not in _validated_cards() and (tags is None or tags & set(c.get("tags") or []))]
    if mine:
        c = cards.with_explanation(mine[0])
        return _step("validate", f"Check your card: {c['question']}", "Cards you wrote are checked once against the explanation, so you never memorise a wrong answer.", card=c)
    if machine.role() == "corporate":
        return _step("done", "Nothing is waiting. You are ahead of your plan.", "Set a new upcoming goal or add cards.", summary=summary())
    from .jobs import strategy

    plan = store.read_json(paths.sub("jobs", "strategy.json"), {}) or {}
    for tier in ("practice", "target", "dream"):
        for row in (plan.get("tiers") or {}).get(tier, []):
            if row["posting_id"] not in _sent_jobs() and row["company"].casefold() not in _sent_jobs():
                return _step(
                    "resume",
                    f"Send your resume to {row['company']}",
                    f"You chose this {tier} job. careerbrew never sends anything: open the posting, send it yourself, then confirm.",
                    job=row,
                    tier=tier,
                    checklist=[
                        "Open the posting and re-read the requirements.",
                        f"Use careerbrew ops mode pdf to prepare your resume for report {row['posting_id']}.",
                        "Send it from your own email or the company's form.",
                        "Come back and press 'I sent it'.",
                    ],
                )
    _ = strategy
    return _step("done", "Nothing is waiting. You are ahead of your plan.", "Set a new upcoming goal, choose more jobs, or add cards.", summary=summary())


RETRY_DAYS = 3  # an exercise the reference solution was shown for comes back after this many days
LOW_RATING, LOW_TIMES, LOW_DAYS = 2, 2, 30  # this many feedback ratings of LOW_RATING or less on one step kind move it later


def _retry_due(only_ai: bool = False) -> dict[str, Any] | None:
    """The first exercise on the retry list whose last failed try is RETRY_DAYS old and that is still unsolved."""
    # Reads only: the view refetches this, so the retry leaves the list when it is tried (`complete`), not when shown.
    solved = {k for k, v in exercises.status().items() if v.get("solved")}
    keep = [i for i in state().get("retry_later", []) if i not in solved]
    cut = (calendar.now_utc() - timedelta(days=RETRY_DAYS)).isoformat()
    for ex_id in keep:
        tries = exercises.attempts(ex_id)
        if tries and str(tries[-1].get("at", "")) <= cut:
            ex = exercises.get(ex_id)
            if only_ai and ex["pattern"] not in exercises.AI_PATTERNS:
                continue
            public = {k: ex[k] for k in ("id", "order", "pattern", "difficulty", "title", "statement", "signature", "lesson")}
            public["starter"] = drafts().get(ex_id) or ex.get("starter") or f"{ex['signature']}\n    pass\n"
            public["hints"], public["watch_out"] = [], watch_out(ex)
            public["tests"] = [{"args": t.get("args", t.get("ops")), "expected": t["expected"], "note": t.get("note", "")} for t in ex["tests"][:2]]
            return _step("exercise", ex["title"], f"Back after {RETRY_DAYS} days, as promised: try it again from memory.", exercise=public, attempts=0, retry=True)
    return None


def _low_rated_kinds() -> set[str]:
    """Step kinds the owner rated LOW_RATING or less at least LOW_TIMES times in LOW_DAYS days: they move later."""
    cut = (calendar.now_utc() - timedelta(days=LOW_DAYS)).isoformat(timespec="seconds")
    counts: dict[str, int] = {}
    for r in store.read_jsonl(_feedback_path()):
        if r.get("step") and isinstance(r.get("rating"), int) and r["rating"] <= LOW_RATING and str(r.get("at", "")) >= cut:
            counts[r["step"]] = counts.get(r["step"], 0) + 1
    return {k for k, n in counts.items() if n >= LOW_TIMES}


def watch_out(ex: dict[str, Any]) -> list[str]:
    """Predicted mistakes, prevented up front: this exercise's pitfall tips for the mistake kinds you make most."""
    kinds = Counter("timeout" if m["kind"] == "complexity" else m["kind"] for m in mistakes.load() if not m["source"].startswith("lesson:"))
    pit = ex.get("pitfalls") or {}
    return [pit[k] for k, _ in kinds.most_common() if pit.get(k)][:2]


def complete(step: dict[str, Any], result: dict[str, Any], seconds: int | None = None) -> dict[str, Any]:
    """Record a finished step and return the teacher's message and the next step."""
    kind = step["kind"]
    # Wall clock, as in `_step`: the real seconds the owner spent on this step.
    started = datetime.fromisoformat(step["started"]) if step.get("started") else datetime.now(UTC)
    seconds = max(0, int((datetime.now(UTC) - started).total_seconds())) if seconds is None else seconds
    s = state()
    message, outcome = "", "done"
    if result.get("skip"):
        if kind == "resume":
            s["skipped_jobs"] = sorted({*s.get("skipped_jobs", []), step["job"]["posting_id"]})
        message, outcome, seconds = "Skipped for now.", "skipped", 0
    elif kind == "drill":
        answer = str(result.get("answer") or "").strip()[:20_000]
        if not answer:
            raise ValueError("type your answer first")
        row = engine.record(step["drill"]["id"], list(result.get("met") or []), seconds=seconds)
        store.append_jsonl(_explanations_path(), [{"at": row["at"], "pattern": row["topic"], "drill": row["item"], "text": answer}])
        message, outcome = " ".join(engine.feedback(row)), row["rating"]
    elif kind == "approve":
        a = approvals.decide(step["approval"]["id"], result["decision"], result.get("note", ""))
        message, outcome = f"Recorded: {a['status']}. The agent will see it.", a["status"]
    elif kind == "mistake":
        s["last_alarm"] = step["mistake"]["at"]
        message = f"Good. Remember: {step['mistake']['tip']}"
    elif kind == "card":
        r = cards.review(step["card"]["id"], result["rating"], seconds=seconds)
        outcome = result["rating"]
        message = "Leech: rewrite this card smaller." if r["leech"] else ("Keep going." if result["rating"] in ("good", "easy") else "It will come back soon. Read the explanation once more.")
    elif kind == "lesson":
        if result.get("confirmed"):
            s["confirmed_patterns"] = sorted({*s.get("confirmed_patterns", []), step["pattern"]})
            text = " ".join(str(result.get("explanation") or "").split())[:4000]
            if text:  # the "explain it back" answer is kept, so a judge or the owner can check it later (issue #858)
                store.append_jsonl(_explanations_path(), [{"at": calendar.now_utc().isoformat(timespec="seconds"), "pattern": step["pattern"], "text": text}])
            message, outcome = "Confirmed." + (" Your explanation is saved." if text else "") + " Now try it on a real problem.", "confirmed"
        else:
            mistakes.record(f"lesson:{step['pattern']}", step["pattern"], "concept", "not yet confident after the lesson")
            message, outcome = "That is fine. Read it once more, then explain it in your own words; it will come back tomorrow.", "not-yet"
    elif kind == "exercise":
        if step.get("retry") and step["exercise"]["id"] in s.get("retry_later", []):  # back in the curriculum; three more fails send it again
            s.setdefault("retry_since", {})[step["exercise"]["id"]] = calendar.now_utc().isoformat(timespec="seconds")
            s["retry_later"] = [i for i in s["retry_later"] if i != step["exercise"]["id"]]
        r = exercises.submit(step["exercise"]["id"], result["code"], seconds=seconds, hints_used=len(step["exercise"].get("hints", [])))
        g = r["grade"]
        outcome = "pass" if g["correct"] else "fail"
        since = str(state().get("retry_since", {}).get(step["exercise"]["id"], ""))  # fails since it came back (issue #185)
        fails = len([a for a in exercises.attempts(step["exercise"]["id"]) if not a["correct"] and str(a.get("at", "")) > since])
        if g["correct"]:
            cx = g["complexity"]
            message = (
                "All tests pass. Now say in one sentence why it is correct and what its complexity is."
                + (f" Complexity {cx['expected']}: ok." if cx and cx["ok"] else " It works but grows too fast: aim for " + cx["expected"] + "." if cx else "")
                + (" Clean code." if not g["style"] else " Tidy: " + ", ".join(g["style"]) + ".")
            )
        elif fails >= HINTS_BEFORE_SOLUTION:
            message = "Three tries: here is the reference solution. Read it line by line; this exercise comes back in a few days."
            r["solution"] = exercises.get(step["exercise"]["id"])["solution"]
            if step["exercise"]["id"] not in s.setdefault("retry_later", []):
                s["retry_later"].append(step["exercise"]["id"])
        else:
            m = r["mistakes"][0] if r["mistakes"] else None
            message = (f"{'Again: ' if m and m['repeat'] else ''}{m['tip']}" if m else "Not yet.") + " A new hint is unlocked."
        _save_state(s)
        _record(kind, outcome, seconds, step)
        return for_machine({"message": message, "result": r, "next": next_step()})
    elif kind == "validate":
        decision = result.get("decision", "keep")
        if decision == "fix" and result.get("answer"):
            cards.update(step["card"]["id"], result["answer"])
        s["validated_cards"] = sorted({*s.get("validated_cards", []), step["card"]["id"]})
        message, outcome = {"keep": "Validated.", "fix": "Fixed and validated.", "drop": "Dropped from your review."}.get(decision, "Validated."), decision
        if decision == "drop":
            s.setdefault("dropped_cards", []).append(step["card"]["id"])
            try:
                cards.suspend(step["card"]["id"])  # out of review too, not only out of the check (issue #185)
            except KeyError:
                pass  # the card left its deck meanwhile: nothing to suspend
    elif kind == "resume":
        from .jobs import strategy

        if result.get("sent"):
            strategy.log_application(step["job"]["company"], step.get("tier", ""), "applied")
            message, outcome = f"Logged: applied to {step['job']['company']}. Good luck.", "sent"
        else:
            s["skipped_jobs"] = sorted({*s.get("skipped_jobs", []), step["job"]["posting_id"]})
            message, outcome = "Skipped for now.", "skipped"
    _save_state(s)
    _record(kind, outcome, seconds, step)
    return for_machine({"message": message, "next": next_step()})


FLAGS = {"confirm": "--confirm", "rating": "--rating", "code": "--code-file", "answer": "--answer-file", "met": "--met", "explain": "--explain-file"}
TAKES = {"lesson": ("confirm", "explain"), "card": ("rating",), "exercise": ("code",), "drill": ("answer", "met"), "validate": ("confirm", "answer"), "resume": ("confirm",), "mistake": (), "approve": ()}


def _result_for(step: dict[str, Any], given: dict[str, Any], skip: bool) -> dict[str, Any]:
    """The web app's `result` for a finish command, refusing a flag this kind of step does not take."""
    kind = step["kind"]
    if kind not in TAKES:
        raise ValueError(f"this step has nothing to finish: {step['title']}")
    takes = () if skip else TAKES[kind]
    if wrong := [FLAGS[k] for k in FLAGS if k in given and k not in takes]:
        right = "--skip alone" if skip else " and ".join(FLAGS[k] for k in takes) or "no answer flag"
        raise ValueError(f"a {kind} step takes {right}, not {', '.join(wrong)}")
    if skip:
        return {"skip": True}
    if kind == "approve":
        raise ValueError(f"only you approve: run `careerbrew approvals decide {step['approval']['id']} approved|rejected` in a terminal")
    need = {"lesson": ("confirm",), "card": ("rating",), "exercise": ("code",), "drill": ("answer", "met"), "resume": ("confirm",)}.get(kind, ())
    if missing := [FLAGS[k] for k in need if k not in given]:
        raise ValueError(f"a {kind} step needs {' and '.join(missing)}")
    yes = given.get("confirm") == "yes"
    if kind == "lesson":
        return {"confirmed": yes, "explanation": given.get("explain", "")}
    if kind == "resume":
        return {"sent": yes}
    if kind == "validate":
        if not (given.get("answer") or yes):
            raise ValueError("a validate step needs --confirm yes, or the fix in --answer-file, or --skip")
        return {"decision": "fix", "answer": given["answer"]} if given.get("answer") else {"decision": "keep"}
    return {k: given[k] for k in takes}


def _started(seconds: int) -> tuple[datetime, int]:
    """The start that recognises a step (no earlier than the last saved one), and the seconds to credit (also today, two hours at most)."""
    now = calendar.now_utc()
    midnight = now.astimezone(calendar.local_tz()).replace(hour=0, minute=0, second=0, microsecond=0)
    last = datetime.fromisoformat(log()[-1]["at"]) if log() else now - timedelta(days=1)
    began = min(now, max(now - timedelta(seconds=seconds), last))
    paid = max(began, midnight, now - timedelta(hours=2))
    return began.astimezone(calendar.local_tz()), int((now - paid).total_seconds())


def finish(sid: str, given: dict[str, Any], seconds: int, skip: bool = False, files: dict[str, str] | None = None) -> dict[str, Any]:
    """`teach complete`: finish the current step, only when `sid` still names it. Writes no record when it refuses."""
    if not 0 <= seconds <= 86_400:
        raise ValueError("--seconds must be from 0 to 86400")
    files = files or {}
    with (paths.data_root() / ".teach-complete.lock").open("a") as lock:  # one write at a time per home; Rust locks the same file
        for locked in (False, True):  # check and read the input without the lock; then lock, and check again before writing
            if locked:
                fcntl.flock(lock, fcntl.LOCK_EX)
            began, paid = _started(seconds)
            step = next_step()
            current = step_id(step)
            if sid != current:
                with calendar.as_of(began):  # a card can fall due while the learner works: the step at the start still counts
                    step = next_step()
            if sid != step_id(step):
                raise ValueError(f"{sid} is not the current step; it is {current}. Run `careerbrew teach next --json`.")
            _result_for(step, given | files, skip)  # wrong flag names are refused before any file is read
            if not locked:
                given, files = given | {k: sys.stdin.read() if f == "-" else Path(f).read_text(encoding="utf-8") for k, f in files.items()}, {}
        done = complete(step, _result_for(step, given, skip), paid)
    done["next"]["id"] = step_id(done["next"])
    return done


def _record(kind: str, outcome: str, seconds: int, step: dict[str, Any]) -> None:
    ref = _ref(step)
    new = {"new": True} if (step.get("card") or {}).get("mode") == "new" else {}
    store.append_jsonl(_log_path(), [{"at": calendar.now_utc().isoformat(timespec="seconds"), "kind": kind, "outcome": outcome, "seconds": seconds, "ref": ref, "rules": rules_version(), **new}])
    events.emit("teach.step", status=outcome, seconds=seconds)


def summary() -> dict[str, Any]:
    rows = _today_rows()
    return {"steps": len(rows), "minutes": sum(int(r["seconds"]) for r in rows) // 60, "by_kind": {k: sum(1 for r in rows if r["kind"] == k) for k in {r["kind"] for r in rows}}, "mistake_repeat_rate": mistakes.repeat_rate()}


def _feedback_path() -> Path:
    return paths.data_root() / "teach" / "feedback.jsonl"  # reading creates no folder


def feedback(text: str, step_kind: str = "", rating: int | None = None) -> dict[str, Any]:
    row = {"at": calendar.now_utc().isoformat(timespec="seconds"), "text": " ".join(text.split())[:2000], "step": step_kind[:30], "rating": rating}
    store.append_jsonl(_feedback_path(), [row])
    events.emit("teach.feedback", status="written")
    return row


def improvements() -> list[dict[str, Any]]:
    """Predicted feedback: what the owner would probably complain about, with a proposed fix."""
    rows = log()
    out: list[dict[str, Any]] = []
    by_kind: dict[str, list[int]] = {}
    for r in rows:
        by_kind.setdefault(r["kind"], []).append(int(r["seconds"]))
    for r in rows[-50:]:
        med = statistics.median(by_kind[r["kind"]]) if len(by_kind[r["kind"]]) >= 5 else None
        if med and r["seconds"] > 3 * med and r["seconds"] > 120:
            out.append({"signal": "slow-step", "ref": r["ref"], "proposal": f"{r['kind']} step on {r['ref'] or 'this item'} took {r['seconds'] // 60} min (median {int(med) // 60} min): split it or add a lesson before it."})
    stuck: dict[str, int] = {}
    for a in exercises.attempts():
        stuck[a["exercise"]] = 0 if a["correct"] else stuck.get(a["exercise"], 0) + 1
    out += [{"signal": "stuck-exercise", "ref": k, "proposal": f"{k}: {n} failed attempts. Add an easier warm-up exercise in its pattern, or a worked example in its lesson."} for k, n in stuck.items() if n >= 3]
    reps: dict[str, int] = {}
    for m in mistakes.load():
        if m["repeat"]:
            reps[f"{m['pattern']}: {m['kind']}"] = reps.get(f"{m['pattern']}: {m['kind']}", 0) + 1
    out += [{"signal": "repeat-mistake", "ref": k, "proposal": f"{k} repeated {n} times. Add a pitfall tip for this kind to the pattern's exercises and a focused card."} for k, n in reps.items() if n >= 2]
    kinds = [r["kind"] for r in rows[-6:] if r["outcome"] == "skipped"]
    if len(kinds) >= 2 and len(set(kinds)) == 1:
        out.append({"signal": "skipped", "ref": kinds[0], "proposal": f"{kinds[0]} steps were skipped twice in a row: move them later in the order, or ask why."})
    nots = [r for r in rows if r["kind"] == "lesson" and r["outcome"] == "not-yet"]
    out += [{"signal": "low-confirm", "ref": r["ref"], "proposal": f"The lesson for {r['ref']} did not land: rewrite it with an analogy and a tiny example."} for r in nots[-3:]]
    out += [{"signal": "card-leech", "ref": c, "proposal": f"Card {c} is a leech: rewrite it smaller, or report it for a better explanation."} for c in cards.stats()["suspended"]]
    written = store.read_jsonl(_feedback_path())
    out += [{"signal": "written", "ref": f.get("step") or "", "proposal": f"You wrote: {f['text']}"} for f in written[-10:]]
    for o in out:
        o["auto"] = AUTO.get(o["signal"], "")
    return out
