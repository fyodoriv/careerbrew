"""The growth bonus of a `grow` goal: AI engineering tasks rank higher (US-133).

Day ranking runs in Python on a home with a company plugin, so only what `priorities.rank` needs is
here. The report, the ideas and the evening counts are Rust (`crates/projects/src/growth.rs`).
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
from datetime import date, timedelta
from pathlib import Path
from typing import Any

import yaml

from .. import config, console, goals, paths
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
    areas = (work or work_file())["areas"]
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


def target(goal: dict[str, Any], day: date, ramp: dict[str, int]) -> int:
    """The share to reach: it grows each full month from the day the goal was set."""
    try:
        start = date.fromisoformat(str(goal.get("set_at", ""))[:10])
    except ValueError:
        start = day
    months = max(0, (day.year - start.year) * 12 + day.month - start.month - (day.day < start.day))
    return min(config.get("growth_share_max"), ramp["start"] + ramp["step"] * months)


def _hours(task: dict[str, Any]) -> float:
    try:
        return priorities.hours(task["actual_h"])
    except (KeyError, TypeError, ValueError):
        return priorities.estimate(task)


def share_now(day: date, tasks: list[dict[str, Any]], work: dict[str, Any]) -> int | None:
    """The AI share, in percent, of the hours finished in the last 28 days."""
    first = (day - timedelta(days=27)).isoformat()
    rows = [(area_of(t, work), _hours(t)) for t in tasks if t.get("status") == "done" and first <= str(t.get("done_at", ""))[:10] <= day.isoformat()]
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
    return bonus(share_now(day, tasks, work), target(goal, day, work["ramp"])), work


def native(*flags: str, show: bool = False) -> str:
    """What `careerbrew-native work growth` prints; RuntimeError when it is missing or fails.

    `show` says whether task titles may be printed. The report alone logs no event.
    """
    binary = Path(os.environ.get("CAREERBREW_NATIVE_BIN") or console.NATIVE_BIN)
    env = {**os.environ, "CAREERBREW_HOME": str(paths.data_root()), "CAREERBREW_NATIVE_REPO": str(paths.REPO_ROOT), "CAREERBREW_NATIVE_STDOUT_TTY": "1" if show else "0"}
    if flags == ("--json",):
        env["CAREERBREW_EVENTS"] = "off"
    try:
        return subprocess.run([str(binary), "work", "growth", *flags], capture_output=True, text=True, check=True, timeout=60, env=env).stdout
    except (OSError, subprocess.SubprocessError) as e:
        raise RuntimeError(NO_NATIVE) from e


def summary(show: bool) -> dict[str, Any]:
    """The `growth` key of `day run --json` and of the web app: it never stops the day."""
    if not grow_goal():
        return {"goal": None, "suggest": SUGGEST, "lane": None}
    try:
        return json.loads(native("--json", show=show))
    except (RuntimeError, ValueError):
        return {"error": NO_NATIVE}


def keep(flag: str) -> None:
    """Day start proposes one idea (`--propose`), day end saves the counts (`--record-day`)."""
    if grow_goal():
        try:
            native(flag)
        except RuntimeError as e:
            print(e, file=sys.stderr)
