"""Independent mode (US-112): each personal repo is an income bet.

`/work indie` runs the personal work day across the owner's own repos. This module holds what `/work` has no
need for: the income goal, one bet per repo (hypothesis, metric, success, pivot), the ranking that gives
agent sessions to the bets that pay back, the outcome record, and the weekly review.

Data lives encrypted under `<data root>/indie/`. Printed output holds ids, counts and percentages only:
never an income amount, never a hypothesis (the owner reads those with `careerbrew data show`).
"""

from __future__ import annotations

import fcntl
import json
import math
import os
import random
import re
import shlex
import subprocess
import sys
from datetime import date, datetime, timedelta
from pathlib import Path
from typing import Any

from . import calendar, config, connectors, events, paths, store

STORY = "US-112"
KINDS = ("product", "sponsors", "audience", "consulting", "enabler")
STATES = ("proposed", "active", "paused", "pivot", "killed")
DECISIONS = {"activate": "active", "persevere": "active", "pause": "paused", "pivot": "pivot", "kill": "killed"}
OUTCOME = re.compile(r"^(feat|fix|perf)(\([^)]*\))?!?:")  # a merged change users can notice; docs, chore, test and refactor are upkeep
EXPLORE = 0.3  # UCB exploration constant; in 200 seeded 8-week runs it cut agent-hours per outcome by 38% on average against round-robin (`simulation_gain`)
ENABLER_SLOTS = 1  # tools that serve the other bets get at most one session a day: they earn nothing by themselves
MAX_SESSION_HOURS = 12.0
_ID = re.compile(r"[^a-z0-9]+")
_TASK = re.compile(r"^- \[ \] (?P<title>.+)$")
_PRIORITY = re.compile(r"^## (P[0-9])\b")


class IndieError(ValueError):
    pass


def _file(name: str) -> Path:
    return paths.sub("indie", name)


def _stamp(at: datetime | None = None) -> str:
    return (at or calendar.now()).isoformat(timespec="seconds")


def _local(value: str) -> datetime:
    return datetime.fromisoformat(value).astimezone(calendar.local_tz())


# ---------- goal and income ----------
def goal() -> dict[str, Any]:
    return store.read_yaml(_file("goal.yaml"), {}) or {}


def set_goal(monthly: float, by: str = "") -> dict[str, Any]:
    if not math.isfinite(monthly) or monthly <= 0:
        raise IndieError("the monthly income target is a number above 0")
    if by:
        try:
            date.fromisoformat(by)
        except ValueError:
            raise IndieError("--by is a date like 2027-12-31") from None
    g = {"monthly": monthly, "by": by, "set_at": _stamp()}
    store.write_yaml(_file("goal.yaml"), g)
    return g


def add_income(month: str, amount: float, bet: str = "") -> None:
    if not re.fullmatch(r"\d{4}-(0[1-9]|1[0-2])", month):
        raise IndieError("the month looks like 2026-11")
    if not math.isfinite(amount) or amount < 0:
        raise IndieError("the amount is a number, 0 or more")
    if bet and bet not in bets():
        raise IndieError(f"no bet {bet} (careerbrew indie bets)")
    store.append_jsonl(_file("income.jsonl"), [{"month": month, "amount": amount, "bet": bet, "at": _stamp()}])


def progress(at: datetime | None = None) -> dict[str, Any]:
    """Independent income against the target, as percentages only (the last full month and the month before)."""
    at = at or calendar.now()
    g = goal()
    first = at.date().replace(day=1)
    last = (first - timedelta(days=1)).strftime("%Y-%m")
    prev = ((first - timedelta(days=1)).replace(day=1) - timedelta(days=1)).strftime("%Y-%m")
    rows = store.read_jsonl(_file("income.jsonl"))
    by_month: dict[str, float] = {}
    for r in rows:
        by_month[r["month"]] = by_month.get(r["month"], 0.0) + float(r["amount"])
    target = float(g.get("monthly") or 0)

    def pct(month: str) -> float | None:
        return round(100 * by_month[month] / target, 1) if target and month in by_month else None

    return {"set": bool(target), "by": g.get("by", ""), "month": last, "percent": pct(last), "previous_percent": pct(prev), "months_recorded": len(by_month)}


# ---------- bets ----------
def bets() -> dict[str, dict[str, Any]]:
    return (store.read_yaml(_file("bets.yaml"), {}) or {}).get("bets", {})


def _save(all_bets: dict[str, dict[str, Any]]) -> None:
    store.write_yaml(_file("bets.yaml"), {"bets": all_bets})


def git_out(path: Path | str, *args: str) -> str:
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}  # a hook's GIT_DIR must not redirect the read
    try:
        r = subprocess.run(["git", "-C", str(path), *args], capture_output=True, text=True, timeout=30, check=False, env=env)
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return r.stdout.strip() if r.returncode == 0 else ""


def bet_id(name: str) -> str:
    return _ID.sub("-", name.lower()).strip("-")[:40]


def _roots() -> list[Path]:
    return [Path(p.strip()).expanduser() for p in str(config.get("indie_roots")).split(",") if p.strip()]


def found_repos() -> list[dict[str, str]]:
    """Each repo under `indie_roots` (two levels; linked worktrees have no `.git` folder and are skipped), one per origin."""
    want = {bet_id(n) for n in str(config.get("indie_repos")).split(",") if n.strip()}
    out: dict[str, dict[str, str]] = {}
    seen: set[str] = set()
    for root in _roots():
        if not root.is_dir():
            continue
        level1 = sorted(d for d in root.iterdir() if d.is_dir() and not d.name.startswith("."))
        level2 = sorted(e for d in level1 if not (d / ".git").exists() and not d.name.endswith(".noindex") for e in d.iterdir() if e.is_dir() and not e.name.startswith("."))
        for d in [*level1, *level2]:
            ident = bet_id(d.name)
            if not (d / ".git").is_dir() or not ident or (want and ident not in want) or ident in out:
                continue
            origin = git_out(d, "remote", "get-url", "origin")
            if origin and origin in seen:
                continue
            seen.add(origin)
            out[ident] = {"id": ident, "path": str(d), "origin": origin}
    return list(out.values())


def scan() -> dict[str, list[str]]:
    """Add a `proposed` bet for each new repo; keep every existing bet as it is."""
    all_bets = dict(bets())
    added = []
    found = found_repos()
    for r in found:
        if r["id"] not in all_bets:
            all_bets[r["id"]] = {"path": r["path"], "origin": r["origin"], "kind": "", "hypothesis": "", "metric": "", "success": None, "pivot": None, "higher_is_better": True, "measure": "", "state": "proposed", "decided_at": ""}
            added.append(r["id"])
        elif all_bets[r["id"]].get("path") != r["path"]:
            all_bets[r["id"]] = {**all_bets[r["id"]], "path": r["path"]}
    if added or all_bets != bets():
        _save(all_bets)
    missing = sorted(i for i, b in all_bets.items() if not Path(b["path"]).is_dir())
    events.emit("indie.scan", found=len(found), added=len(added), missing=len(missing))
    return {"added": added, "missing": missing, "bets": sorted(all_bets)}


def bet(ident: str) -> dict[str, Any]:
    b = bets().get(ident)
    if b is None:
        raise IndieError(f"no bet {ident} (careerbrew indie bets; careerbrew indie scan finds new repos)")
    return b


def income_bet_lines(ident: str, b: dict[str, Any]) -> dict[str, float | None] | None:
    """Recognize the careerbrew bet's hourly ratio without executing its command."""
    if ident != "careerbrew" or not isinstance(b.get("measure"), str):
        return None
    try:
        args = shlex.split(b["measure"])
    except ValueError:
        return None
    if len(args) >= 2 and Path(args[0]).name == "uv" and args[1] == "run":
        args = args[2:]
    if len(args) != 4 or Path(args[0]).name != "careerbrew" or args[1:] != ["jobs", "metric", "income-per-hour"]:
        return None

    def line(key: str) -> float | None:
        value = b.get(key)
        return value if (type(value) is float or type(value) is int) and math.isfinite(value) else None

    return {"target": line("success"), "pivot": line("pivot")}


def ready(b: dict[str, Any]) -> list[str]:
    """What a bet still lacks before it may be activated. The measure command comes first (owner, 2026-11-29): no bet without a stable way to read it."""
    return [f for f in ("kind", "hypothesis", "metric") if not b.get(f)] + [f for f in ("success", "pivot") if b.get(f) is None] + ([] if b.get("measure") else ["measure"])


def _check_measure_syntax(command: str, argv: list[str]) -> None:
    """Report unsupported shell syntax without echoing the owner's command."""
    if argv and argv[0] == "cd":
        raise IndieError("the measure command runs with no shell: remove cd and run the executable directly in the bet's repo")
    # Mask literal text before looking for operators, including ones joined to a word.
    unquoted = re.sub(r"""(?:\\.|'[^']*'|"(?:\\.|[^"\\])*")""", "x", command)
    if re.search(r"(?<!\S)~", unquoted):
        raise IndieError("the measure command runs with no shell: replace ~ with an absolute or repo-relative path")
    operator = re.search(r"&&|\||;", unquoted)
    if operator:
        raise IndieError(f"the measure command runs with no shell: put the {operator[0]} operation in an executable script")


def set_bet(ident: str, **fields: Any) -> dict[str, Any]:
    all_bets = dict(bets())
    b = dict(bet(ident))
    for k, v in fields.items():
        if v is None:
            continue
        if k == "kind" and v not in KINDS:
            raise IndieError(f"a bet's kind is one of: {', '.join(KINDS)}")
        if k in ("success", "pivot") and not math.isfinite(float(v)):
            raise IndieError(f"{k} is a number")
        if k in ("hypothesis", "metric", "measure", "goal", "users_command", "mrr_command"):
            v = " ".join(str(v).split())
            if len(v) > 400:
                raise IndieError(f"keep the {k} under 400 characters")
        if k == "first_reading" and v:
            try:
                v = date.fromisoformat(v).isoformat()
            except ValueError:
                raise IndieError("--first-reading is a date like 2027-03-31") from None
        if k == "deadline" and v:
            try:
                date.fromisoformat(v)
            except ValueError:
                raise IndieError("--deadline is a date like 2027-03-31") from None
        if k == "mrr_stripe" and v and not str(v).startswith(("keychain:", "op://", "env:")):
            raise IndieError("--mrr-stripe takes a secret reference (keychain:<item>, op://vault/item/field, or env:NAME), never the key itself")
        b[k] = v
    for k in ("measure", "users_command", "mrr_command"):
        if b.get(k):
            try:
                argv = shlex.split(b[k])
            except ValueError:
                raise IndieError(f"the {k.replace('_', ' ')} has an unbalanced quote") from None
            if k == "measure" and fields.get(k) is not None:
                _check_measure_syntax(b[k], argv)
    all_bets[ident] = b
    _save(all_bets)
    return b


def owner_changes(ident: str, fields: dict[str, Any]) -> list[str]:
    """The flags of this edit that would change a measure command or line the bet already has: the owner's call, so that
    an agent cannot swap in `echo N` and read `indie measure` to learn a line (issue #1230)."""
    b = bet(ident)
    new = fields.get("measure")
    out = ["--measure"] if b.get("measure") and new is not None and " ".join(new.split()) != b["measure"] else []
    return out + [f"--{k}" for k in ("success", "pivot") if b.get(k) is not None and fields.get(k) is not None and fields[k] != b[k]]


def decide(ident: str, decision: str) -> dict[str, Any]:
    """The owner's call on a bet. `activate` needs the full hypothesis and a measure command that runs: its first
    reading is the baseline, taken before the bet starts and never counted toward a pivot hold. Any decision clears a hold."""
    if decision not in DECISIONS:
        raise IndieError(f"decide one of: {', '.join(DECISIONS)}")
    b = bet(ident)
    if DECISIONS[decision] == "active":
        if lack := ready(b):
            raise IndieError(f"bet {ident} cannot be active yet: it lacks {', '.join(lack)} (careerbrew indie bet {ident} --kind ... --hypothesis ... --metric ... --success N --pivot N --measure '<command>')")
        if b["state"] != "active":
            try:
                measure(ident, baseline=True)
            except IndieError as e:
                raise IndieError(f"bet {ident} cannot be active yet: its baseline reading failed: {e}") from None
    all_bets = dict(bets())
    all_bets[ident] = {**b, "state": DECISIONS[decision], "decided_at": _stamp(), "decided_readings": max((r["position"] for r in readings(ident)), default=0)}
    _save(all_bets)
    events.emit("indie.decide", active=int(DECISIONS[decision] == "active"), bets=len(all_bets))
    return all_bets[ident]


# ---------- the bet's own metric ----------
def sponsors_count_command() -> int:
    """Numeric input for a sponsors bet's measure command."""
    from . import connectors, machine

    try:
        machine.guard("indie")
        count = connectors.github_sponsors_count()
    except machine.RoleError:
        print("Sponsors measurement requires a personal machine.", file=sys.stderr)
        return 1
    except (OSError, ValueError, connectors.ConnectorError):
        print("Sponsors count unavailable. Check gh auth status for github.com.", file=sys.stderr)
        return 1
    print(count)
    return 0


def status(value: float | None, b: dict[str, Any]) -> str:
    if value is None or b.get("success") is None or b.get("pivot") is None:
        return "no-data"
    hib = b.get("higher_is_better", True)
    ok = value >= b["success"] if hib else value <= b["success"]
    bad = value < b["pivot"] if hib else value > b["pivot"]
    return "KEEP" if ok else "PIVOT" if bad else "WATCH"


def readings(ident: str = "") -> list[dict[str, Any]]:
    positions: dict[str, int] = {}
    out = []
    for row in store.read_jsonl(_file("measures.jsonl")):
        name = row["bet"]
        if ident and name != ident:
            continue
        positions[name] = positions.get(name, 0) + 1
        if not row.get("removed"):
            out.append({**row, "position": positions[name]})
    return out


def remove_last_reading(ident: str) -> None:
    bet(ident)
    path = _file("measures.jsonl")
    with path.with_name(f".{path.name}.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        rows = store.read_jsonl(path)
        for index in reversed(range(len(rows))):
            if rows[index].get("bet") == ident and not rows[index].get("removed"):
                # Preserve the position used by the owner's last decision. Erase the reading itself.
                rows[index] = {"bet": ident, "removed": True}
                store.write_jsonl(path, rows)
                return
    raise IndieError(f"bet {ident} has no reading to remove")


def reading_due(b: dict[str, Any], day: date) -> bool:
    return not b.get("first_reading") or day.isoformat() >= b["first_reading"]


def bet_row(ident: str, b: dict[str, Any], rows: list[dict[str, Any]], latest: dict[str, Any]) -> dict[str, Any]:
    """Show the latest reading day and status without exposing the measured value."""
    day = str(latest.get("at", ""))[:10]
    return {
        "bet": ident,
        "state": b["state"],
        "kind": b.get("kind", ""),
        "lacks": ready(b),
        "held": held(ident, b, rows),
        "early_readings": sum(1 for r in rows if r["bet"] == ident and not r.get("baseline") and r["at"][:10] < b.get("first_reading", "")),
        "metric_status": latest.get("status", "no-data"),
        "last_read_day": day if re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", day) else None,
    }


def measure(ident: str, value: float | None = None, baseline: bool = False) -> dict[str, Any]:
    """Record one reading of the bet's metric: the given value, or the last line its `measure` command prints (run in the repo, no shell).
    A `baseline` reading is the one `decide activate` takes before the bet starts."""
    b = bet(ident)
    if not baseline and not reading_due(b, calendar.now().date()):
        raise IndieError(f"bet {ident}: first reading is due {b['first_reading']}")
    if value is None:
        if not b.get("measure"):
            raise IndieError(f"bet {ident} has no measure command: pass --value with --yes, or set one with careerbrew indie bet {ident} --measure '<command>'")
        try:
            r = subprocess.run(shlex.split(b["measure"]), cwd=b["path"], capture_output=True, text=True, timeout=120, check=False)
        except (OSError, subprocess.TimeoutExpired) as e:
            raise IndieError(f"the measure command of {ident} did not run ({type(e).__name__})") from None
        if r.returncode != 0:
            raise IndieError(f"the measure command of {ident} failed (exit {r.returncode}): no reading recorded")
        lines = [x for x in r.stdout.strip().splitlines() if x.strip()]
        try:
            value = float(lines[-1].strip())
        except (IndexError, ValueError):
            raise IndieError(f"the measure command of {ident} must print a number on its last line (exit {r.returncode})") from None
    if not math.isfinite(value):
        raise IndieError("a reading is a finite number")
    row = {"bet": ident, "at": _stamp(), "value": value, "status": status(value, b)} | ({"baseline": True} if baseline else {})
    store.append_jsonl(_file("measures.jsonl"), [row])
    events.emit("indie.measure", keep=int(row["status"] == "KEEP"), pivot=int(row["status"] == "PIVOT"))
    return row


def held(ident: str, b: dict[str, Any], rows: list[dict[str, Any]] | None = None) -> bool:
    """Two PIVOT readings in a row since the owner's last decision: the bet gets no session until the owner decides."""
    boundary = int(b.get("decided_readings") or 0)
    mine = [r for r in (rows if rows is not None else readings()) if r.get("bet") == ident and r["position"] > boundary]
    return len(mine) >= 2 and all(r["status"] == "PIVOT" for r in mine[-2:])


# ---------- outcomes, hours, asks ----------
def _ref(path: str) -> str:
    return git_out(path, "symbolic-ref", "--short", "refs/remotes/origin/HEAD") or "HEAD"


def outcome_times(b: dict[str, Any], since: datetime) -> list[datetime]:
    """When each noticed change (feat, fix, perf) reached the repo's default branch since `since`."""
    out = git_out(b["path"], "log", "--first-parent", _ref(b["path"]), f"--since={since.isoformat()}", "--format=%cI%x09%s")
    return [_local(line.split("\t", 1)[0]) for line in out.splitlines() if "\t" in line and OUTCOME.match(line.split("\t", 1)[1])]


def day_rows() -> list[dict[str, Any]]:
    return store.read_jsonl(_file("days.jsonl"))


def log_day(ident: str, hours: float, asks: int = 0, day: str = "", session: str = "") -> dict[str, Any]:
    bet(ident)
    if not math.isfinite(hours) or not 0 <= hours <= 24:
        raise IndieError("hours is a number from 0 to 24")
    day = day or calendar.now().date().isoformat()
    row = {"id": f"{day}:{ident}", "day": day, "bet": ident, "hours": round(hours, 2), "asks": int(asks), "session": session}
    store.upsert_jsonl(_file("days.jsonl"), [row], ["hours", "asks", "session"])
    return row


def _adapter_hours(ident: str, days: int) -> float | None:
    """Agent tool time of one repo over the last `days` days, from the owner's `indie_agent_time_command` (JSON with `toolMs`)."""
    cmd = str(config.get("indie_agent_time_command") or "")
    if not cmd or days <= 0:
        return 0.0 if cmd else None
    try:
        argv = [a.replace("{project}", ident).replace("{days}", str(days)) for a in shlex.split(cmd)]
        r = subprocess.run(argv, capture_output=True, text=True, timeout=60, check=False)
        return float(json.loads(r.stdout)["toolMs"]) / 3_600_000
    except (OSError, subprocess.TimeoutExpired, ValueError, KeyError, TypeError):
        return None


def _ratio(a: float | None, b: float) -> float | None:
    return round(a / b, 2) if a is not None and b else None


def review(weeks: int = 4, at: datetime | None = None) -> dict[str, Any]:
    """Per week, oldest first: outcomes, agent-hours, owner asks, and the two cost ratios. Missing hours are `None`, never 0."""
    at = at or calendar.now()
    active = {i: b for i, b in bets().items() if b["state"] != "killed" and Path(b["path"]).is_dir()}
    since = at - timedelta(days=7 * weeks)
    times = {i: outcome_times(b, since) for i, b in active.items()}
    logged = [r for r in day_rows() if r["bet"] in active]
    use_adapter = bool(config.get("indie_agent_time_command"))
    cum = {i: [_adapter_hours(i, 7 * k) for k in range(weeks + 1)] for i in active} if use_adapter else {}
    out_weeks = []
    weeks_with_day_rows = set()
    for k in range(weeks - 1, -1, -1):
        start, end = at - timedelta(days=7 * (k + 1)), at - timedelta(days=7 * k)
        n = sum(1 for ts in times.values() for t in ts if start < t <= end)
        mine = [r for r in logged if start.date() < date.fromisoformat(r["day"]) <= end.date()]
        hours: float | None
        if use_adapter:
            parts = [cum[i][k + 1] - cum[i][k] if cum[i][k + 1] is not None and cum[i][k] is not None else None for i in active]  # type: ignore[operator]
            hours = round(max(0.0, sum(p for p in parts if p is not None)), 2) if parts and None not in parts else None  # one failed read: no-data, never an undercount
        else:
            hours = round(sum(r["hours"] for r in mine), 2) if mine else None
        asks = sum(r.get("asks", 0) for r in mine)
        week_ending = end.date().isoformat()
        if mine:
            weeks_with_day_rows.add(week_ending)
        out_weeks.append({"week_ending": week_ending, "outcomes": n, "agent_hours": hours, "asks": asks, "hours_per_outcome": _ratio(hours, n), "asks_per_outcome": _ratio(float(asks), n) if mine else None})
    rows = readings()
    per_bet = []
    for i, b in sorted(active.items()):
        last = [r for r in rows if r["bet"] == i][-1:]
        per_bet.append({"bet": i, "state": b["state"], "kind": b.get("kind", ""), "outcomes": len(times[i]), "metric_status": last[0]["status"] if last else "no-data", "held": held(i, b, rows)})
    half = max(1, weeks // 2)
    old, new = out_weeks[:half], out_weeks[-half:]

    def mean(rows_: list[dict[str, Any]], key: str) -> float | None:
        vals = [r[key] for r in rows_ if r[key] is not None]
        return round(sum(vals) / len(vals), 2) if vals else None

    def cost(rows_: list[dict[str, Any]], key: str) -> float | None:
        """Total cost over total outcomes for the weeks that have the cost: a week with hours and no outcome still counts."""
        if key == "asks":
            have = [r for r in rows_ if r["week_ending"] in weeks_with_day_rows]
        else:
            have = [r for r in rows_ if r[key] is not None]
        return _ratio(float(sum(r[key] for r in have)), sum(r["outcomes"] for r in have)) if have else None

    trend = {
        "outcomes": {"earlier": mean(old, "outcomes"), "recent": mean(new, "outcomes")},
        "hours_per_outcome": {"earlier": cost(old, "agent_hours"), "recent": cost(new, "agent_hours")},
        "asks_per_outcome": {"earlier": cost(old, "asks"), "recent": cost(new, "asks")},
    }
    events.emit("indie.review", weeks=weeks, outcomes=sum(w["outcomes"] for w in out_weeks), bets=len(active))
    return {"weeks": out_weeks, "bets": per_bet, "trend": trend, "goal": progress(at), "hours_source": "adapter" if use_adapter else "sessions"}


# ---------- ranking ----------
def ucb(outcomes: float, hours: float, plays: int, total_plays: int, explore: float = EXPLORE) -> float:
    """Upper confidence bound of a bet's payback: outcomes per agent-hour squashed to 0..1, plus a bonus for few tries."""
    y = outcomes / hours if hours > 0 else 0.0
    return y / (y + 1) + explore * math.sqrt(math.log(total_plays + 1) / plays)


def _issue_action(repo: str, ident: str) -> dict[str, Any]:
    unavailable = {"kind": "plan", "do": "check the GitHub task queue for this bet"}
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo):
        return unavailable
    try:
        result = subprocess.run(
            ["gh", "api", "--hostname", "github.com", "--paginate", "--slurp", f"repos/{repo}/issues?state=open&labels=tasks.md&per_page=100"],
            capture_output=True,
            text=True,
            timeout=30,
            check=True,
        )
        pages = json.loads(result.stdout)
    except (OSError, subprocess.SubprocessError, ValueError):
        return unavailable
    choices = []
    for page in pages:
        for issue in page:
            labels = {label["name"] for label in issue["labels"]}
            body = issue["body"] or ""
            if "pull_request" in issue or "blocked" in labels or re.search(r"^- \*\*Blocked(?: by)?\*\*:", body, re.M):
                continue
            task = re.search(r"^- \*\*ID\*\*: ([a-zA-Z0-9_-]+)\s*$", body, re.M)
            tag = re.search(r"^- \*\*Bet\*\*: (\S+)\s*$", body, re.M)
            priority = next((f"P{i}" for i in range(4) if f"priority/P{i}" in labels), "")
            number = issue["number"]
            choices.append((not (tag and tag[1] == ident), priority or "Z", number, task[1] if task else str(number)))
    if not choices:
        return {"kind": "plan", "do": "no open unblocked issue: add the next task for this bet, or pause the bet"}
    _, priority, number, task_id = min(choices)
    return {"kind": "task", "id": task_id, "priority": "" if priority == "Z" else priority, "do": f"deliver task {task_id} in issue #{number}"}


def next_action(b: dict[str, Any], ident: str) -> dict[str, Any]:
    """Pick an owned red PR when enabled, then the first unblocked task tagged for the bet, then the first unblocked project task."""
    if config.get("indie_red_first") is True:
        origin = git_out(b["path"], "remote", "get-url", "origin")
        if number := connectors.github_red_pr(origin):
            return {"kind": "red_pr", "number": number, "do": f"fix failing checks on PR #{number}"}
    from .indie_dashboard import slug, task_backend

    backend = task_backend(Path(b["path"]))
    if backend["backend"] == "github-issues":
        repo = backend["repo"] or "/".join(slug(b.get("origin", "")) or ())
        return _issue_action(repo, ident)
    path = Path(b["path"]) / "TASKS.md"
    try:
        lines = path.read_text(encoding="utf-8").splitlines()  # a repo's own tracked task list, not a careerbrew data record
    except OSError:
        return {"kind": "plan", "do": "no TASKS.md: add the first task for this bet, with its hypothesis and measurement"}
    fallback = None
    priority, task = "", None
    for n, line in enumerate([*lines, "- [ ] end"], 1):
        if m := _PRIORITY.match(line):
            priority = m.group(1)
        if line.startswith("- ") or line.startswith("#"):
            if task and not task["blocked"]:
                action = {"kind": "task", "id": task["id"], "priority": task["priority"], "line": task["line"], "do": f"deliver task {task['id'] or 'at line ' + str(task['line'])} in TASKS.md"}
                if task["bet"] == ident:
                    return action
                if fallback is None:
                    fallback = action
            task = {"id": "", "priority": priority, "line": n, "blocked": False, "bet": None} if _TASK.match(line) else None
        elif task and line.startswith("  "):
            if m := re.match(r"\s+- \*\*ID\*\*: (\S+)", line):
                task["id"] = m.group(1)
            if m := re.fullmatch(r"\s+- \*\*Bet\*\*:\s+(\S+)\s*", line):
                task["bet"] = m.group(1)
            if re.match(r"\s+- \*\*Blocked( by)?\*\*:", line):
                task["blocked"] = True
    return fallback or {"kind": "plan", "do": "no open unblocked task: add the next task for this bet, or pause the bet"}


def rank(at: datetime | None = None) -> list[dict[str, Any]]:
    """Every bet in the order it should get agent time today, with the reason and its next action."""
    at = at or calendar.now()
    all_bets = bets()
    logged = day_rows()
    rows = readings()
    cap = int(config.get("work_session_cap"))
    total = len(logged)
    scored = []
    for ident, b in all_bets.items():
        mine = [r for r in logged if r["bet"] == ident]
        row: dict[str, Any] = {"bet": ident, "state": b["state"], "kind": b.get("kind", ""), "path": b["path"], "plays": len(mine), "slot": False, "score": None}
        if not Path(b["path"]).is_dir():
            row |= {"order": 5, "reason": "its folder is gone", "next": {"kind": "decide", "do": f"careerbrew indie decide {ident} kill --yes, or restore the folder"}}
        elif b["state"] == "proposed":
            row |= {
                "order": 3,
                "reason": "no income hypothesis yet: it gets no agent time",
                "next": {"kind": "question", "do": f"owner: say how {ident} leads to income (careerbrew indie bet {ident} ..., then careerbrew indie decide {ident} activate --yes)"},
            }
        elif b["state"] == "active" and ready(b) == ["measure"]:
            row |= {
                "order": 1,
                "recent": len(outcome_times(b, at - timedelta(days=28))),
                "reason": "it has no measure command yet: measurement comes first",
                "next": {
                    "kind": "measure",
                    "do": f"build a command that prints the metric on its last line, then careerbrew indie bet {ident} --measure '<command>'" + (f" and careerbrew indie measure {ident}" if reading_due(b, at.date()) else ""),
                },
            }
        elif b["state"] == "active" and (lack := ready(b)):
            row |= {"order": 3, "reason": f"it lacks {', '.join(lack)}: it gets no agent time", "next": {"kind": "question", "do": f"owner: complete the bet (careerbrew indie bet {ident} ...)"}}
        elif b["state"] != "active":
            row |= {"order": 4, "reason": f"{b['state']} by the owner", "next": {"kind": "none", "do": f"nothing until the owner decides again (careerbrew indie decide {ident} persevere --yes)"}}
        elif held(ident, b, rows):
            row |= {"order": 2, "reason": "its metric was under the pivot line twice in a row: held", "next": {"kind": "decide", "do": f"owner: careerbrew indie decide {ident} persevere|pivot|kill --yes"}}
        else:
            recent = len(outcome_times(b, at - timedelta(days=28)))
            if mine:
                first = datetime.combine(date.fromisoformat(min(r["day"] for r in mine)), datetime.min.time(), tzinfo=calendar.local_tz())
                got = len(outcome_times(b, first))
                hours = sum(r["hours"] for r in mine)
                row["score"] = round(ucb(got, hours, len(mine), total), 4)
                row["reason"] = f"{got} outcome(s) in {round(hours, 1)} agent-hour(s) over {len(mine)} session(s)"
            else:
                row["reason"] = f"not tried yet ({recent} outcome(s) in the last 28 days)"
            row |= {"order": 1, "recent": recent, "next": next_action(b, ident)}
        scored.append(row)
    scored.sort(key=lambda r: (r["order"], r["score"] is not None, -(r["score"] or 0.0), -r.get("recent", 0), r["bet"]))
    slots = enablers = 0
    for n, r in enumerate(scored, 1):
        r["rank"] = n
        if r["order"] != 1 or slots >= cap:
            continue
        if r["kind"] == "enabler":
            if enablers >= ENABLER_SLOTS:
                r["reason"] += f"; no slot: at most {ENABLER_SLOTS} tool bet a day"
                continue
            enablers += 1
        r["slot"] = True
        slots += 1
    return [{k: v for k, v in r.items() if k not in ("order", "recent")} for r in scored]


def _contract() -> str:
    from .work import sessions

    return sessions.SHARED_CONTRACT + "You are the session for one bet. Work only in its repo and deliver its next action. An outcome is a merged feat, fix or perf change; a plan is not an outcome."


CONTRACT = _contract()


def session_start() -> dict[str, str]:
    """The model and effort every bet session starts with, from `indie_session_model` and `indie_session_effort`.

    `config set` checks both, but settings.yaml can be edited by hand and an alias can leave config/models.yaml
    later. A value that is no longer valid falls back to its default, and `warning` names the setting to fix,
    so a session never starts with an empty model id or an unknown effort.
    """
    from . import models

    known = models.session_models()
    alias, effort = str(config.get("indie_session_model")), str(config.get("indie_session_effort"))
    warnings: list[str] = []
    if alias not in known:
        default = str(config.DEFAULTS["indie_session_model"][0])
        if default not in known:
            raise IndieError(f"config/models.yaml has no session_models alias {default!r}; add `{default}: <model id>` under session_models")
        warnings.append(f"indie_session_model {alias!r} is not in session_models in config/models.yaml; using {default} (fix: careerbrew config set indie_session_model <alias>)")
        alias = default
    if effort not in config.SESSION_EFFORTS:
        default = str(config.DEFAULTS["indie_session_effort"][0])
        warnings.append(f"indie_session_effort {effort!r} is not one of {', '.join(config.SESSION_EFFORTS)}; using {default} (fix: careerbrew config set indie_session_effort <level>)")
        effort = default
    out = {"model": alias, "model_id": known[alias], "effort": effort}
    if warnings:
        out["warning"] = "; ".join(warnings)
    return out


def plan(at: datetime | None = None) -> dict[str, Any]:
    """The indie day: scan, rank, and say who gets a session. Read-only except for new `proposed` bets."""
    from .work import sessions

    at = at or calendar.now()
    found = scan()
    ranked = rank(at)
    measure_bets = sorted(i for i, b in bets().items() if b.get("measure") and reading_due(b, at.date()))
    with_next = sum(1 for r in ranked if r["next"]["kind"] != "none")
    with_task = sum(1 for r in ranked if r["next"]["kind"] == "task")
    out = {
        "day": at.date().isoformat(),
        "goal": progress(at),
        "cap": int(config.get("work_session_cap")),
        "bets": ranked,
        "measure_bets": measure_bets,
        "sessions": [r["bet"] for r in ranked if r["slot"]],
        "attention": sessions.ATTENTION,
        "questions": [r["bet"] for r in ranked if r["next"]["kind"] in ("question", "decide")],
        "coverage": {"repos": len(ranked), "with_next_action": with_next, "with_task": with_task},
        "added": found["added"],
        "contract": CONTRACT,
        "session_start": session_start(),
        "flow": [
            "careerbrew peer status --for indie --json: review what /work learned before you start",
            "ask the owner every item in `questions` in one batched ask; a bet with no hypothesis gets no agent time",
            "for each bet in `sessions`: start its agent session with `session_start` (model and effort), careerbrew work session open <bet> --id <id>, title the agent session with its `attention` emoji and the bet (re-title on each state change), then deliver its `next` action in its repo",
            *(["careerbrew indie measure <bet> for each bet in measure_bets"] if measure_bets else []),
            "careerbrew indie end: record hours and asks, then read careerbrew indie review --json",
        ],
    }
    events.emit("indie.run", bets=len(ranked), sessions=len(out["sessions"]), questions=len(out["questions"]), added=len(found["added"]))
    return out


def end(hours: dict[str, float] | None = None, at: datetime | None = None) -> list[dict[str, Any]]:
    """Record today's agent time and owner asks per bet from the day's project sessions (`--hours bet=H` overrides the clock)."""
    from .work import sessions
    from .workday import questions

    at = at or calendar.now()
    today = at.date().isoformat()
    mine = bets()
    asked = [q.get("step") for q in questions.records(at.date())]  # every ask of the day, answered or open
    out = []
    seen: dict[str, dict[str, Any]] = {}
    for s in sessions.listing(include_ended=True):
        if s["project"] not in mine or s["day"] != today:
            continue
        stop = datetime.fromisoformat(s["ended"]) if s["ended"] else at
        took = min(MAX_SESSION_HOURS, max(0.0, (stop - datetime.fromisoformat(s["started"])).total_seconds() / 3600))
        tot = seen.setdefault(s["project"], {"hours": 0.0, "asks": 0, "session": s["id"]})  # a bet's second session of the day adds to its first
        tot["hours"] += took
        tot["asks"] += asked.count(sessions.step_of(s["id"]))
    for ident, tot in seen.items():
        out.append(log_day(ident, (hours or {}).get(ident, min(MAX_SESSION_HOURS, tot["hours"])), tot["asks"], today, tot["session"]))
    for ident, h in (hours or {}).items():
        if ident not in seen:
            out.append(log_day(ident, h, 0, today))
    events.emit("indie.end", bets=len(out), hours=round(sum(r["hours"] for r in out), 2), asks=sum(r["asks"] for r in out))
    return out


# ---------- the proof: a seeded simulation against round-robin ----------
def simulate(policy: str, seed: int, yields: tuple[float, ...] = (0.1, 0.2, 0.3, 0.5, 0.7, 0.9, 1.2), weeks: int = 8, days: int = 5, cap: int = 3, session_hours: float = 2.0) -> list[dict[str, float]]:
    """Per week: outcomes and agent-hours per outcome when `cap` of the bets get a session each day.

    `yields` is each bet's true outcomes per agent-hour (unknown to the policy). `ucb` uses the same score as
    `rank`; `round-robin` gives every bet the same share."""
    if policy not in ("ucb", "round-robin"):
        raise IndieError("policy is ucb or round-robin")
    rng = random.Random(seed)  # noqa: S311 (a seeded simulation, not a secret)
    n = len(yields)
    plays, got, hours = [0] * n, [0] * n, [0.0] * n
    out = []
    turn = 0
    for _week in range(weeks):
        week_outcomes = 0
        for _day in range(days):
            if policy == "round-robin":
                pick = [(turn + j) % n for j in range(cap)]
                turn += cap
            else:
                total = sum(plays)
                pick = sorted(range(n), key=lambda i: (plays[i] > 0, -(ucb(got[i], hours[i], plays[i], total) if plays[i] else 0.0), i))[:cap]
            for i in pick:
                trials = int(session_hours * 4)  # quarter-hour steps
                made = sum(rng.random() < yields[i] / 4 for _ in range(trials))
                plays[i] += 1
                got[i] += made
                hours[i] += session_hours
                week_outcomes += made
        spent = days * cap * session_hours
        out.append({"outcomes": week_outcomes, "hours_per_outcome": round(spent / week_outcomes, 3) if week_outcomes else spent})
    return out


def simulation_gain(first_seed: int = 100, seeds: int = 200) -> dict[str, float]:
    """How much cheaper an outcome is under `ucb` than round-robin in weeks 7 and 8, over `seeds` seeded runs: mean, 10th percentile, worst."""
    gains = []
    for seed in range(first_seed, first_seed + seeds):
        a, b = simulate("ucb", seed), simulate("round-robin", seed)
        mine, base = sum(w["hours_per_outcome"] for w in a[-2:]) / 2, sum(w["hours_per_outcome"] for w in b[-2:]) / 2
        gains.append(1 - mine / base)
    gains.sort()
    return {"mean": round(sum(gains) / len(gains), 3), "p10": round(gains[len(gains) // 10], 3), "worst": round(gains[0], 3), "seeds": seeds}
