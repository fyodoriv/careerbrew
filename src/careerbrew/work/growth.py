"""The growth bonus of a `grow` goal: AI engineering tasks rank higher (US-133).

Day ranking runs in Python on a home with a company plugin, so only what `priorities.rank` needs is
here. The report, the ideas and the evening counts are Rust (`crates/projects/src/growth.rs`).
"""

from __future__ import annotations

import json
import math
import os
import re
import subprocess
import sys
from datetime import date, datetime, timedelta
from pathlib import Path
from typing import Any

import yaml

from .. import calendar, config, console, goals, paths
from . import priorities

SUGGEST = 'careerbrew goals set "Grow into AI engineering" --kind grow --topics "ai engineering" --minutes 30'
NO_NATIVE = "The growth report needs careerbrew-native, which is missing or failed: run `cargo build --release -p careerbrew-cli`."
_WORD = re.compile(r"[^\W_]+")


def work_file() -> dict[str, Any]:
    return yaml.safe_load((paths.REPO_ROOT / "knowledge" / "curricula" / "ai-engineering" / "work.yaml").read_text(encoding="utf-8"))


def _words(text: str) -> str:
    return f" {' '.join(_WORD.findall(str(text).lower()))} "


def area_of(task: dict[str, Any], work: dict[str, Any] | None = None) -> str | None:
    """The AI engineering area a task is work in: its `ai-<area>` tag, else the longest phrase in its title (whole words)."""
    work = work or work_file()
    areas = work["areas"]
    ids = {a["id"] for a in areas}
    for tag in task.get("competencies") or []:
        if str(tag).startswith("ai-") and str(tag)[3:] in ids:
            return str(tag)[3:]
    title, best, size = _words(task.get("title", "")), None, 0
    only, never = work.get("only_with") or {}, work.get("never_with") or {}
    for a in areas:
        for phrase in a["words"]:
            blocked = (phrase in only and not any(_words(w) in title for w in only[phrase])) or any(_words(w) in title for w in never.get(phrase, []))
            if len(phrase) > size and _words(phrase) in title and not blocked:
                best, size = a["id"], len(phrase)
    return best


def grow_goal() -> dict[str, Any] | None:
    return next((g for g in goals.load()["queue"] if g.get("kind") == "grow"), None)


def target(goal: dict[str, Any], day: date, ramp: dict[str, int], tasks: list[dict[str, Any]] | None = None, work: dict[str, Any] | None = None) -> int:
    """The share to reach: one step above the share before the goal was set, then up each full month."""
    try:
        start = date.fromisoformat(str(goal.get("set_at", ""))[:10])
    except ValueError:
        start = day
    months = max(0, (day.year - start.year) * 12 + day.month - start.month - (day.day < start.day))
    top = config.get("growth_share_max")
    return min(top if type(top) is int and top in range(10, 101) else ramp["max"], max(ramp["start"], _had(goal, tasks or [], work or {}) + ramp["step"]) + ramp["step"] * months)


def _had(goal: dict[str, Any], tasks: list[dict[str, Any]], work: dict[str, Any]) -> int:
    """The AI share up to the local day before the goal was set; 0 when fewer than 5 finished tasks say too little."""
    try:
        day = date.fromisoformat(_local_day(str(goal.get("set_at", "")))) - timedelta(days=1)
    except ValueError:
        return 0
    first = (day - timedelta(days=27)).isoformat()
    known = [t for t in tasks if t.get("status") == "done" and first <= _done_day(t) <= day.isoformat()]
    return (share_now(day, known, work) or 0) if len(known) >= 5 else 0


def _hours(task: dict[str, Any]) -> float:
    try:
        return priorities.hours(task["actual_h"])
    except (KeyError, TypeError, ValueError):
        return priorities.estimate(task)


def _done_day(task: dict[str, Any]) -> str:
    return _local_day(str(task.get("done_at", "")))


def _local_day(stamp: str) -> str:
    """The day of a stamp in the configured time zone; a stamp without an offset is local."""
    try:
        at = datetime.fromisoformat(stamp)
    except ValueError:
        return stamp[:10]
    return (at.astimezone(calendar.local_tz()) if at.tzinfo else at).date().isoformat()


def share_now(day: date, tasks: list[dict[str, Any]], work: dict[str, Any]) -> int | None:
    """The AI share, in percent, of the hours finished in the last 28 days."""
    first = (day - timedelta(days=27)).isoformat()
    rows = [(area_of(t, work), _hours(t)) for t in tasks if t.get("status") == "done" and first <= _done_day(t) <= day.isoformat()]
    total = sum(h for _, h in rows)
    return round(100 * sum(h for a, h in rows if a) / total) if total else None


def bonus(now: int | None, goal_target: int) -> float:
    """The ranking bonus of an open AI task: 1.5 to 2.5, more while the share is further below the target."""
    gap = 1.0 if now is None else min(1.0, max(0.0, (goal_target - now) / goal_target))
    return round(1.5 + gap, 2)


def push(day: date, tasks: list[dict[str, Any]]) -> tuple[float, dict[str, Any]] | None:
    """(bonus, work.yaml) while a grow goal exists, else None: ranking is unchanged."""
    goal = grow_goal()
    if not goal:
        return None
    work = work_file()
    return bonus(share_now(day, tasks, work), target(goal, day, work["ramp"], tasks, work)), work


def cap(rows: list[tuple[float, dict[str, Any]]]) -> None:
    """A task due in 2 days or less stays above an AI task it ranked above with the goal off. `rows`: (goal-off score, ranked row)."""
    ceiling = math.inf
    for ref, t in sorted(rows, key=lambda r: (-r[0], r[1]["id"])):
        score = new = t["score"]
        due = t["parts"]["due_days"] is not None and t["parts"]["due_days"] <= 2
        if score > ref and ceiling < math.inf:
            new = max(ref, min(score, round(ceiling - 0.01, 2)))
        if due:  # it never drops below its goal-off score, even when the goal takes its ai-* tag
            new = max(new, ref)
            ceiling = min(ceiling, new)
        if new != score:
            parts = t["parts"]
            t["score"], parts["growth_bonus"] = new, round(parts.get("growth_bonus", 0.0) + (new - score) * math.sqrt(parts["size_h"]), 2)


def native(*flags: str, show: bool = False, ranked: list[str] | None = None, command: tuple[str, str] = ("work", "growth"), raw: bool = False, on: str = "") -> str:
    """What `careerbrew-native work growth` prints; RuntimeError when it is missing or fails.

    `show`: task titles may be printed. `raw`: no term is hidden (a web view, or a caller that redacts). `on`: the day to take as today. `ranked`: the planner's order ([] is no open task, None lets the program rank). The report alone logs no event.
    """
    binary = Path(os.environ.get("CAREERBREW_NATIVE_BIN") or console.NATIVE_BIN)
    env = {**os.environ, "CAREERBREW_HOME": str(paths.data_root()), "CAREERBREW_NATIVE_REPO": str(paths.REPO_ROOT), "CAREERBREW_NATIVE_STDOUT_TTY": "1" if show else "0"}
    env.pop("CAREERBREW_GROWTH_RANKED", None)
    env |= {"CAREERBREW_NATIVE_RAW": "1" if raw else "0"} | ({"CAREERBREW_NOW": f"{on}T12:00"} if on else {})
    if ranked is not None:
        env["CAREERBREW_GROWTH_RANKED"] = json.dumps(ranked)
    if flags[-1:] == ("--json",):  # a read for a view logs no event
        env["CAREERBREW_EVENTS"] = "off"
    try:
        return subprocess.run([str(binary), *command, *flags], capture_output=True, text=True, check=True, timeout=60, env=env).stdout
    except (OSError, subprocess.SubprocessError) as e:
        raise RuntimeError(NO_NATIVE) from e


def due_checks(day: date) -> list[dict[str, Any]]:
    """The checks that wait (US-138), for the plan and the log that Python still builds when the native ones refuse."""
    if not any((paths.data_root() / name).exists() for name in ("work/checks.yaml", "plugins.lock.json")):
        return []
    try:
        return json.loads(native("list", "--due", "--json", command=("work", "check"), raw=True, on=day.isoformat()))["checks"]
    except (RuntimeError, ValueError):
        return []


def summary(show: bool) -> dict[str, Any]:
    """The `growth` key of `day run --json` and of the web app: it never stops the day."""
    if not grow_goal():
        return {"goal": None, "suggest": SUGGEST, "lane": None}
    from ..day import planner  # local: the planner imports priorities, which imports this module

    try:
        ranked, _ = planner.day_order(planner._gap_priorities(), calendar.now().date())
        report = json.loads(native("--json", show=show, ranked=[t["id"] for t in ranked]))
    except (RuntimeError, ValueError):
        report = None
    return report if isinstance(report, dict) else {"error": NO_NATIVE}


def keep(flag: str) -> None:
    """Day start proposes one idea (`--propose`), day end saves the counts (`--record-day`)."""
    if grow_goal():
        try:
            native(flag)
        except RuntimeError as e:
            print(e, file=sys.stderr)
