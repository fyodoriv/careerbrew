"""Record the Python watcher loop's answers for `crates/cbcli/tests/watch_loop.rs` (#1421).

Run: `uv run python tests/oracles/day_watch_loop.py`. It writes synthetic data only: the work-hours answers
(`watch._in_work_hours`), the waits of `watch.loop` for a series of turns, two turns in a fresh home, and two turns
in a home with planned tasks, a goal, results of today, both tasks and results, an empty goal (#1665), a proposed task, a recorded
impact and a passed goal (#1835).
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


# What makes a home a work home: each line runs in Python, which writes the input as careerbrew does.
TASKS = (
    "from careerbrew import store, paths; store.write_yaml(paths.sub('work', 'tasks.yaml'), {'tasks': ["
    "{'id': 't1', 'title': 'Ship the parser cleanup', 'status': 'open', 'impact': 4, 'est': 2, 'source': 'user'}, "
    "{'id': 't2', 'title': 'Write the rollout notes', 'status': 'open', 'impact': 2, 'est': 1, 'competencies': ['execution'], 'source': 'user'}]})"
)
GOALS = (
    "from careerbrew import store, paths; store.write_yaml(paths.sub('goals.yaml'), {'long_term': [], 'queue': ["
    "{'id': 'graphs', 'kind': 'learn', 'title': 'Learn graph search', 'date': '2027-03-01', 'topics': ['graphs'], "
    "'minutes_per_day': 30, 'set_at': '2026-12-01T09:00:00+00:00'}], 'history': []})"
)
RESULTS = (
    "from careerbrew.day import results; results.append(["
    "{'id': 'pr:example/app#7', 'at': '2026-12-03T09:10:00', 'kind': 'pr', 'title': 'Ship the parser cleanup', 'source': 'evidence', 'origin': 'user'}, "
    "{'id': 'commit:abc123', 'at': '2026-12-03T09:20:00', 'kind': 'commit', 'title': 'Tidy the build script', 'source': 'evidence', 'origin': 'user'}])"
)
# Results of the day before, which no turn of today reads.
EARLIER = RESULTS.replace("2026-12-03T", "2026-12-02T").replace("])", "], __import__('datetime').date(2026, 12, 2))")
# The append that wrote the input also left its lock. No turn makes it.
EARLIER += "; from careerbrew import paths; paths.sub('day', '.2026-12-02.jsonl.lock').unlink()"
# A file from before the goal queue, whose `upcoming` goal is empty: Python reads no goal.
EMPTY_GOAL = "from careerbrew import store, paths; store.write_yaml(paths.sub('goals.yaml'), {'long_term': [], 'upcoming': {}})"
# A task an agent proposed: the turn asks the owner to plan it.
PROPOSED = (
    "from careerbrew import store, paths; store.write_yaml(paths.sub('work', 'tasks.yaml'), {'tasks': ["
    "{'id': 't1', 'title': 'Ship the parser cleanup', 'status': 'open', 'impact': 4, 'est': 2, 'source': 'user'}, "
    "{'id': 't3', 'title': 'Trace the slow start', 'status': 'proposed', 'source': 'agent', 'why': 'seen twice in the logs'}]})"
)
# A done task whose impact is recorded: its merged pull request is not asked about again.
RECORDED = (
    "from careerbrew import store, paths; store.write_yaml(paths.sub('work', 'tasks.yaml'), {'tasks': ["
    "{'id': 't1', 'title': 'Ship the parser cleanup', 'status': 'done', 'source': 'user', "
    "'measured_impact': {'result': 'two hours saved a week', 'evidence': ['https://github.com/example/app/pull/8']}}]}); "
    "from careerbrew.day import results; results.append(["
    "{'id': 'pr:example/app#7', 'at': '2026-12-03T09:10:00', 'kind': 'pr', 'title': 'Ship the parser cleanup', 'source': 'evidence', 'origin': 'user'}, "
    "{'id': 'pr:example/app#8', 'at': '2026-12-03T09:20:00', 'kind': 'pr', 'title': 'Cache the build', 'url': 'https://github.com/example/app/pull/8', 'source': 'evidence', 'origin': 'user'}, "
    "{'id': 'pr:example/app#9', 'at': '2026-12-03T09:30:00', 'kind': 'pr', 'title': 'Trim the image', 'source': 'evidence', 'origin': 'user'}])"
)
# Every saved goal date has passed: the turn proposes a new goal.
PASSED_GOAL = "from careerbrew import store, paths; store.write_yaml(paths.sub('goals.yaml'), {'long_term': [], 'queue': [{'id': 'graphs', 'kind': 'learn', 'title': 'Learn graph search', 'date': '2026-01-05'}], 'history': []})"
# Two tasks an agent proposed at once.
TWO_PROPOSED = (
    "from careerbrew import store, paths; store.write_yaml(paths.sub('work', 'tasks.yaml'), {'tasks': ["
    "{'id': 't3', 'title': 'Trace the slow start', 'status': 'proposed', 'source': 'agent', 'why': 'seen twice in the logs'}, "
    "{'id': 't4', 'title': 'Cache the parser', 'status': 'proposed', 'source': 'agent', 'why': 'it runs on each start'}]})"
)
# The owner accepted one proposal: its task is open, and the next one waits.
DECIDED = (
    "from careerbrew import store, paths; store.write_yaml(paths.sub('work', 'tasks.yaml'), {'tasks': ["
    "{'id': 't3', 'title': 'Trace the slow start', 'status': 'open', 'source': 'agent', 'why': 'seen twice in the logs'}, "
    "{'id': 't4', 'title': 'Cache the parser', 'status': 'proposed', 'source': 'agent', 'why': 'it runs on each start'}]}); "
    "store.write_json(paths.sub('day', 'inbox.json'), {'items': [{'id': 'agent-task-91bd8eea', 'type': 'proposal', 'kind': 'agent-task', "
    "'status': 'accepted', 'data': {'source': 'agent', 'task': 't3'}, 'created_at': '2026-12-02T09:00:00-05:00', "
    "'decided_at': '2026-12-02T10:00:00-05:00'}]})"
)
TWO_PASSED = (
    "from careerbrew import store, paths; store.write_yaml(paths.sub('goals.yaml'), {'long_term': [], 'queue': ["
    "{'id': 'graphs', 'kind': 'learn', 'title': 'Learn graph search', 'date': '2026-01-05'}, "
    "{'id': 'trees', 'kind': 'learn', 'title': 'Learn tree search', 'date': '2026-03-09'}], 'history': []})"
)
WORK = {
    "tasks": (("work/tasks.yaml",), TASKS),
    "goals": (("goals.yaml",), GOALS),
    "results": (("day/2026-12-03.jsonl",), RESULTS),
    # Planned tasks and a result that matches one: Python proposes it as done.
    "shipped": (("work/tasks.yaml", "day/2026-12-03.jsonl"), f"{TASKS}; {RESULTS}"),
    "empty_goal": (("goals.yaml",), EMPTY_GOAL),
    "proposed": (("work/tasks.yaml",), PROPOSED),
    "recorded": (("work/tasks.yaml", "day/2026-12-03.jsonl"), RECORDED),
    "passed_goal": (("goals.yaml",), PASSED_GOAL),
    "two_proposed": (("work/tasks.yaml",), TWO_PROPOSED),
    "decided_proposal": (("work/tasks.yaml", "day/inbox.json"), DECIDED),
    "two_passed_goals": (("goals.yaml",), TWO_PASSED),
    "earlier_results": (("day/2026-12-02.jsonl",), EARLIER),
    "earlier_shipped": (("work/tasks.yaml", "day/2026-12-02.jsonl"), f"{TASKS}; {EARLIER}"),
}
# The files a turn writes whose content the Rust turn must repeat.
SAVED = ("day/inbox.json", "day/log-2026-12-03.md", "day/plan-2026-12-03.json", "day/suggestions.jsonl")


def scripted_turns(rels: tuple[str, ...] = (), setup: str = "") -> dict[str, object]:
    with tempfile.TemporaryDirectory() as tmp:
        data = Path(tmp) / "data"
        data.mkdir()
        (data / ".plaintext").touch()
        env = {**os.environ, "CAREERBREW_HOME": str(data), "CAREERBREW_NOTIFY": "off", "CAREERBREW_NOW": NOW, "TZ": ZONE}

        def py(*args: str) -> None:
            subprocess.run([sys.executable, *args], env=env, cwd=ROOT, check=True, capture_output=True)

        py("-m", "careerbrew", "init")
        if setup:
            py("-c", setup)
        given = [{"path": rel, "text": (data / rel).read_text()} for rel in rels]
        (data / "day" / "watch.lock").touch()
        py("-c", "from careerbrew.day import watch; watch.write_state(state='on')")
        log = data / "logs" / "events.jsonl"
        log.write_text("")
        for _ in range(2):
            py("-m", "careerbrew.day.watch", "--turn", "--interval=1")
        events = [{k: v for k, v in json.loads(line).items() if k not in ("ts", "v", "cpu_ms", "rss_mb", "ms", "via")} for line in log.read_text().splitlines()]
        state = json.loads((data / "day" / "watch.json").read_text())
        files = sorted(re.sub(r"\d{8}-\d{6}", "STAMP", str(p.relative_to(data))) for p in data.rglob("*") if p.is_file())
        out: dict[str, object] = {
            "events": events,
            "state": {"last_plan_day": state.get("last_plan_day"), "last_inbox": state.get("last_inbox"), "added": state["last_cycle"]["added"]},
            "files": files,
        }
        if rels:
            out["state"] = {**out["state"], "last_suggestion": state.get("last_suggestion")}  # type: ignore[dict-item]
            out["inputs"] = given
            out["saved"] = {name: (data / name).read_text() for name in SAVED if (data / name).exists()}
        return out


def main() -> None:
    turns = scripted_turns()
    work = {name: scripted_turns(rels, setup) for name, (rels, setup) in WORK.items()}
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
            "work_turns": work,
        }
    OUT.write_text(json.dumps(record, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    print(f"wrote {OUT.relative_to(ROOT)}: {len(record['work_hours'])} work-hours answers, {len(added)} waits")


if __name__ == "__main__":
    main()
