"""Record the Python watcher loop's answers for `crates/cbcli/tests/watch_loop.rs` (#1421).

Run: `uv run python tests/oracles/day_watch_loop.py`. It writes synthetic data only: the work-hours answers
(`watch._in_work_hours`), the waits of `watch.loop` for a series of turns, and two turns in a fresh home.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import tempfile
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "crates" / "cbcli" / "tests" / "fixtures" / "watch_loop.json"
NOW = "2026-12-03T10:00:00"
ZONE = "America/New_York"


def work_hours() -> list[dict[str, object]]:
    from careerbrew.day import planner, watch

    rows = []
    for start, end, weekends in (("09:00", "17:30", False), ("09:00", "17:30", True), ("13:15", "21:00", False)):
        planner.settings = lambda s=start, e=end, w=weekends: {"work_start": s, "work_end": e, "watch_weekends": w}
        for day in ("2026-12-03", "2026-12-05", "2026-12-06", "2026-12-07"):
            for clock in ("08:29:59", "08:30:00", "12:45:00", "18:00:00", "18:00:01", "21:30:00"):
                now = datetime.fromisoformat(f"{day}T{clock}").astimezone()
                rows.append({"now": f"{day}T{clock}", "start": start, "end": end, "weekends": weekends, "work": watch._in_work_hours(now)})
    return rows


def waits(base: int, added: list[int]) -> list[int]:
    """The seconds `watch.loop` sleeps after each turn, on a fake monotonic clock."""
    from careerbrew.day import watch

    seen: list[float] = []
    now = [0.0]
    turns = iter(added)
    done: list[bool] = []
    real_time = watch.time

    class Clock:
        @staticmethod
        def monotonic() -> float:
            return now[0]

        @staticmethod
        def sleep(seconds: float) -> None:
            now[0] += seconds
            if not done:  # the sleep after the last call belongs to no turn
                seen[-1] += seconds

    def turn(interval: int | None = None) -> dict[str, int] | None:
        n = next(turns, None)
        if n is None:
            done.append(True)
            watch.write_state(state="off")
            return None
        seen.append(0)
        return {"added": n}

    watch.time, watch.turn = Clock, turn
    try:
        watch.write_state(state="on")
        watch.loop(interval=base)
    finally:
        watch.time = real_time
    return [int(s) for s in seen]


def quiet_turns() -> dict[str, object]:
    with tempfile.TemporaryDirectory() as tmp:
        data = Path(tmp) / "data"
        data.mkdir()
        (data / ".plaintext").touch()
        env = {**os.environ, "CAREERBREW_HOME": str(data), "CAREERBREW_NOTIFY": "off", "CAREERBREW_NOW": NOW, "TZ": ZONE}

        def py(*args: str) -> None:
            subprocess.run([sys.executable, *args], env=env, cwd=ROOT, check=True, capture_output=True)

        py("-m", "careerbrew", "init")
        (data / "day" / "watch.lock").touch()
        py("-c", "from careerbrew.day import watch; watch.write_state(state='on')")
        log = data / "logs" / "events.jsonl"
        log.write_text("")
        for _ in range(2):
            py("-m", "careerbrew.day.watch", "--turn", "--interval=1")
        events = [{k: v for k, v in json.loads(line).items() if k not in ("ts", "v", "cpu_ms", "rss_mb", "ms", "via")} for line in log.read_text().splitlines()]
        state = json.loads((data / "day" / "watch.json").read_text())
        files = sorted(re.sub(r"\d{8}-\d{6}", "STAMP", str(p.relative_to(data))) for p in data.rglob("*") if p.is_file())
        return {
            "events": events,
            "state": {"last_plan_day": state.get("last_plan_day"), "last_inbox": state.get("last_inbox"), "added": state["last_cycle"]["added"]},
            "files": files,
        }


TASKS = "tasks:\n  - {id: T1, title: Write the synthetic note, estimate_hours: 1}\n"


def busy_turn() -> dict[str, object]:
    """A turn after the day's first one, with a task and a saved plan and log."""
    with tempfile.TemporaryDirectory() as tmp:
        data = Path(tmp) / "data"
        data.mkdir()
        (data / ".plaintext").touch()
        env = {**os.environ, "CAREERBREW_HOME": str(data), "CAREERBREW_NOTIFY": "off", "CAREERBREW_NOW": NOW, "TZ": ZONE}

        def py(*args: str) -> None:
            subprocess.run([sys.executable, *args], env=env, cwd=ROOT, check=True, capture_output=True)

        def turn() -> None:
            py("-m", "careerbrew.day.watch", "--turn", "--interval=1")

        py("-m", "careerbrew", "init")
        py("-c", "from careerbrew.day import watch; watch.write_state(state='on')")
        turn()
        (data / "work" / "tasks.yaml").write_text(TASKS, encoding="utf-8")
        log = data / "logs" / "events.jsonl"
        log.write_text("")
        turn()
        events = [{k: v for k, v in json.loads(line).items() if k not in ("ts", "v", "cpu_ms", "rss_mb", "ms", "via")} for line in log.read_text().splitlines()]
        state = json.loads((data / "day" / "watch.json").read_text())
        rows = [json.loads(line) for line in (data / "day" / "suggestions.jsonl").read_text().splitlines()]
        return {"tasks": TASKS, "events": events, "suggestion": state.get("last_suggestion"), "suggestions": rows}


def main() -> None:
    turns = quiet_turns()
    busy = busy_turn()
    with tempfile.TemporaryDirectory() as tmp:
        os.environ.update({"CAREERBREW_HOME": tmp, "CAREERBREW_NOTIFY": "off", "TZ": ZONE, "CAREERBREW_EVENTS": "off"})
        sys.path.insert(0, str(ROOT / "src"))
        added = [0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 1]
        record = {
            "now": NOW,
            "zone": ZONE,
            "work_hours": work_hours(),
            "waits": {"base": 300, "added": added, "seconds": waits(300, added)},
            "quiet_turns": turns,
            "busy_turn": busy,
        }
    OUT.write_text(json.dumps(record, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    print(f"wrote {OUT.relative_to(ROOT)}: {len(record['work_hours'])} work-hours answers, {len(added)} waits")


if __name__ == "__main__":
    main()
