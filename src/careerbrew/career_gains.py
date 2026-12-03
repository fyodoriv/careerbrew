"""Career gain ledger and attribution judges (US-120).

The owner's four tools (careerbrew, agentbrew, dotfiles, tasks-md) are career enablers: each `/work indie` bet counts
the career gains (a reply, a screen, a passed round, an offer, staff-level evidence) that blind judges confirm the
tool caused. A gain is one row in `<data root>/career/gains.jsonl`, encrypted at rest.

Privacy: the owner's `--how` text stays in the ledger. Judges see only the content-free record (stage, tool, day,
the evidence pointer and its content-free facts) and the tool's public one-line role. Printed output holds ids,
stages, tools, counts and verdicts; telemetry holds counts only.

Judging: three judges, each one model call with a fresh prompt (no other judge's answer, no earlier round), answer
one counterfactual question: would this gain have happened in the same time without this tool? A gain is confirmed
when 2 of 3 say caused or helped and cite the gain's evidence pointer. Before any model call, the budget check
rejects a gain whose job-search hours that week passed the baseline pace, or whose month's tool spend passed
$100. At most 2 rounds; after a second unconfirmed round the gain stays unconfirmed and a task is proposed.
"""

from __future__ import annotations

import json
import os
import re
import urllib.parse
from collections.abc import Callable
from datetime import date
from pathlib import Path
from typing import Any

from . import calendar, events, models, paths, privacy, store

STORY = "US-120"
STAGES = ("reply", "screen", "round-passed", "offer", "staff-evidence")
TOOLS = {
    "careerbrew": "a local career assistant: job-search plan and measure, interview drills, flashcards, work evidence and promotion docs",
    "agentbrew": "a manager for AI coding agents' skills, rules, commands and hooks across hosts",
    "dotfiles": "the owner's machine setup: shell, git and agent hooks, installed the same way on every machine",
    "tasks-md": "a plain-text task format with a linter, so agents and people share one task queue",
}
VERDICTS = ("caused", "helped", "no")
STATES = ("pending", "confirmed", "unconfirmed", "rejected")
CONFIRM_VOTES = 2  # of 3 judges
JUDGES = 3
MAX_ROUNDS = 2
SPEND_CAP_USD = 100.0  # the owner's fixed monthly tool budget (2026-11-30)
MAX_HOW = 400
LENSES = (
    ("skeptic", "Assume the gain would have happened anyway. Say caused or helped only if the evidence shows a step of this tool that the gain needed."),
    ("timeline", "Check the order in time: the evidence must come at or before the gain's day, and close enough to lead to it."),
    ("mechanism", "Check the path: could this kind of tool, through this kind of evidence, plausibly move this stage of a job search or a staff-level career?"),
)
_URL = re.compile(r"^https://[a-z0-9.-]+/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/(pull/\d+|commit/[0-9a-f]{7,40})/?$")
_EVENT = re.compile(r"^event:(?P<name>[a-z0-9_.]+)@(?P<ts>\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ)$")
_DRILL = re.compile(r"^drill:(?P<item>[A-Za-z0-9_.-]+)@(?P<at>\d{4}-\d\d-\d\dT[0-9:+.-]+)$")
_LINE = re.compile(r"^\s*(VERDICT|CITE|REASON)\s*:\s*(.*)$", re.I)


class GainError(ValueError):
    pass


def _path() -> Path:
    return paths.sub("career", "gains.jsonl")


def gains() -> list[dict[str, Any]]:
    return store.read_jsonl(_path())


def _save(rows: list[dict[str, Any]]) -> None:
    store.write_jsonl(_path(), rows)


def _today() -> date:
    return calendar.now().date()


def _day(text: str | None) -> date:
    if not text:
        return _today()
    try:
        return date.fromisoformat(text)
    except ValueError:
        raise GainError(f"a day looks like 2026-12-01, not {text!r}") from None


# ---------- evidence ----------
def evidence_kind(pointer: str) -> str:
    """`url` (a public PR or commit), `event` (a careerbrew event row), or `drill` (a drill score)."""
    if _URL.match(pointer):
        return "url"
    if _EVENT.match(pointer):
        return "event"
    if _DRILL.match(pointer):
        return "drill"
    raise GainError("the evidence is a public PR or commit URL (https://github.com/<owner>/<repo>/pull/N), an event id (event:<name>@<ts>, from logs/events.jsonl), or a drill score id (drill:<item>@<at>)")


def _event_row(pointer: str) -> dict[str, Any] | None:
    m = _EVENT.match(pointer)
    if not m:
        return None
    log = events.log_path()
    if not log.exists():
        return None
    for line in log.read_text(encoding="utf-8").splitlines():
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if row.get("event") == m["name"] and row.get("ts") == m["ts"]:
            return row
    return None


def _drill_row(pointer: str) -> dict[str, Any] | None:
    m = _DRILL.match(pointer)
    if not m:
        return None
    from .tutor import engine

    return next((a for a in engine.attempts() if a.get("item") == m["item"] and a.get("at") == m["at"]), None)


def facts(pointer: str) -> dict[str, Any]:
    """The content-free facts a judge sees for one pointer. Event rows are content-free by design (events.clean);
    a drill shows its catalog item, round and score; a URL shows its host and path."""
    kind = evidence_kind(pointer)
    if kind == "url":
        u = urllib.parse.urlsplit(pointer)
        return {"kind": kind, "host": u.hostname or "", "path": u.path}
    if kind == "event":
        row = _event_row(pointer)
        return {"kind": kind, "found": row is not None, **({k: v for k, v in row.items() if isinstance(v, int | float | bool) or k in ("event", "ts", "command", "status", "action")} if row else {})}
    row = _drill_row(pointer)
    return {"kind": kind, "found": row is not None, **({k: row.get(k) for k in ("item", "round", "score", "at")} if row else {})}


# ---------- the ledger ----------
def add(stage: str, tool: str, how: str, evidence: str, spend_usd: float, day: str | None = None) -> dict[str, Any]:
    if stage not in STAGES:
        raise GainError(f"a stage is one of: {', '.join(STAGES)}")
    if tool not in TOOLS:
        raise GainError(f"a tool is one of: {', '.join(TOOLS)}")
    how = " ".join(str(how).split())
    if not how:
        raise GainError("--how says how the tool led to the gain (it stays in your private data)")
    if len(how) > MAX_HOW:
        raise GainError(f"keep --how under {MAX_HOW} characters")
    evidence = evidence.strip()
    kind = evidence_kind(evidence)
    if kind == "url" and privacy.find_leaks(evidence):
        raise GainError("the evidence URL names a private term: judges see only public evidence, so point at a public PR or commit")
    if kind == "event" and _event_row(evidence) is None:
        raise GainError("no such event in logs/events.jsonl (an event id is event:<name>@<ts>)")
    if kind == "drill" and _drill_row(evidence) is None:
        raise GainError("no such drill score (a drill score id is drill:<item>@<at>)")
    try:
        spend = float(spend_usd)
    except (TypeError, ValueError):
        raise GainError("--spend-usd is the month's tool spend in USD, a number") from None
    if not 0 <= spend < 100000:
        raise GainError("--spend-usd is the month's tool spend in USD, 0 or more")
    gday = _day(day)
    if gday > _today():
        raise GainError("a gain's day cannot be in the future")
    rows = gains()
    row = {
        "id": f"g{len(rows) + 1:03d}",
        "stage": stage,
        "tool": tool,
        "how": how,
        "evidence": evidence,
        "evidence_kind": kind,
        "day": gday.isoformat(),
        "spend_usd": spend,
        "added_at": calendar.now().isoformat(timespec="seconds"),
        "state": "pending",
        "rounds": [],
    }
    _save([*rows, row])
    events.emit("career.gain", gains=len(rows) + 1, stage_index=STAGES.index(stage), tool_index=list(TOOLS).index(tool))
    return row


def get(ident: str) -> dict[str, Any]:
    row = next((g for g in gains() if g["id"] == ident), None)
    if row is None:
        raise GainError(f"no gain {ident} (careerbrew career gains)")
    return row


def public(g: dict[str, Any]) -> dict[str, Any]:
    """A gain as agents and stdout see it: ids, stage, tool, day, state and verdict counts; never `how`."""
    last = g["rounds"][-1] if g.get("rounds") else {}
    return {
        "id": g["id"],
        "stage": g["stage"],
        "tool": g["tool"],
        "day": g["day"],
        "evidence_kind": g["evidence_kind"],
        "state": g["state"],
        "rounds": len(g.get("rounds", [])),
        "votes": last.get("votes", {}),
        "task": g.get("task", ""),
    }


def count(tool: str = "", confirmed: bool = False, since: str | None = None) -> int:
    lo = _day(since) if since else None
    if tool and tool not in TOOLS:
        raise GainError(f"a tool is one of: {', '.join(TOOLS)}")
    return sum(1 for g in gains() if (not tool or g["tool"] == tool) and (not confirmed or g["state"] == "confirmed") and (lo is None or date.fromisoformat(g["day"]) >= lo))


# ---------- the budget check ----------
def budget(g: dict[str, Any]) -> dict[str, Any]:
    """Hours: the job-search hours in the 7 days to the gain's day must stay at or under the baseline pace (the last
    search's hours per week). Spend: the month's tool spend must stay at or under $100. A gain that needed more is
    not a gain of the tool."""
    from .jobs import search

    s = search.settings()
    limit = round(float(s["baseline_hours"]) / float(s["baseline_weeks"]), 2)
    week = float(search.compute(date.fromisoformat(g["day"]))["values"]["hours-week"])
    return {"hours_week": week, "hours_limit": limit, "hours_ok": week <= limit, "spend_ok": float(g.get("spend_usd", 0)) <= SPEND_CAP_USD}


# ---------- the judges ----------
def packet(g: dict[str, Any]) -> dict[str, Any]:
    """Everything a judge sees: no `how`, no spend amount, no other judge's answer."""
    return {"gain": g["id"], "stage": g["stage"], "day": g["day"], "tool": g["tool"], "tool_role": TOOLS[g["tool"]], "evidence": g["evidence"], "evidence_facts": facts(g["evidence"])}


def prompt(g: dict[str, Any], lens: tuple[str, str]) -> str:
    return (
        "You are one of three blind judges. You see one career gain record and nothing else.\n"
        f"Your lens: {lens[1]}\n"
        "Question: would this gain have happened in the same time without this tool?\n"
        "Answer caused (no: the gain needed the tool), helped (it would have happened, but later or weaker), or no (it would have happened anyway, or the evidence does not show the tool's part).\n"
        "Cite the evidence pointer you relied on exactly as given, or none.\n"
        "Reply with exactly three lines:\nVERDICT: caused|helped|no\nCITE: <evidence pointer or none>\nREASON: <one sentence>\n\n"
        f"Record:\n{json.dumps(packet(g), indent=1, sort_keys=True)}\n"
    )


def parse(text: str) -> dict[str, str]:
    """One judge's answer. An answer that does not parse is a `no` with no citation."""
    got: dict[str, str] = {}
    for line in re.sub(r"<think>.*?</think>", "", text, flags=re.S).splitlines():
        m = _LINE.match(line)
        if m and m[1].upper() not in got:
            got[m[1].upper()] = m[2].strip()
    verdict = got.get("VERDICT", "").lower().strip(" .*`")
    return {"verdict": verdict if verdict in VERDICTS else "no", "cite": got.get("CITE", "").strip(" `"), "reason": got.get("REASON", "")[:300]}


def _fixture_transport(payload: dict[str, Any], url: str) -> str:
    """Tests and e2e runs: `CAREERBREW_HTTP_FIXTURES=<dir>` answers from `<dir>/<host:port>/<path>.json`, like connectors."""
    u = urllib.parse.urlsplit(url)
    key = re.sub(r"[^A-Za-z0-9_.-]+", "_", u.path.strip("/")) or "root"
    body = json.loads((Path(os.environ["CAREERBREW_HTTP_FIXTURES"]) / u.netloc / f"{key}.json").read_text(encoding="utf-8"))
    return body["choices"][0]["message"]["content"]


def _transport() -> models.Transport | None:
    return _fixture_transport if os.environ.get("CAREERBREW_HTTP_FIXTURES") else None


def judge(ident: str, transport: models.Transport | None = None, file_task: Callable[[dict[str, Any]], str] | None = None) -> dict[str, Any]:
    """One round for one pending gain. Returns {gain, result, ...}; result is confirmed, rejected, unconfirmed,
    pending (another round may run), or no-model (no judge answered: the round does not count)."""
    rows = gains()
    g = next((x for x in rows if x["id"] == ident), None)
    if g is None:
        raise GainError(f"no gain {ident} (careerbrew career gains)")
    if g["state"] != "pending":
        return {"gain": ident, "result": g["state"], "final": True, "rounds": len(g["rounds"])}
    if len(g["rounds"]) >= MAX_ROUNDS:
        raise GainError(f"gain {ident} already had {MAX_ROUNDS} judge rounds")
    check = budget(g)
    at = calendar.now().isoformat(timespec="seconds")
    rnd: dict[str, Any] = {"at": at, **check, "judges": []}
    if not (check["hours_ok"] and check["spend_ok"]):
        rnd["result"] = "rejected"
        g["state"] = "rejected"
    else:
        transport = transport or _transport()
        for lens in LENSES[:JUDGES]:
            text, route = models.complete(prompt(g, lens), privacy.PERSONAL, fallback=lambda: "", transport=transport)
            if route == "fallback" or not text.strip():
                events.emit("career.judge", answered=0, rounds=len(g["rounds"]))
                return {"gain": ident, "result": "no-model", "final": False, "rounds": len(g["rounds"]), **check}
            rnd["judges"].append({"lens": lens[0], "route": route, **parse(text)})
        votes = {v: sum(1 for j in rnd["judges"] if j["verdict"] == v) for v in VERDICTS}
        cited = sum(1 for j in rnd["judges"] if j["verdict"] in ("caused", "helped") and j["cite"] == g["evidence"])
        rnd["votes"], rnd["cited"] = votes, cited
        if cited >= CONFIRM_VOTES:
            rnd["result"] = g["state"] = "confirmed"
        elif len(g["rounds"]) + 1 >= MAX_ROUNDS:
            rnd["result"] = g["state"] = "unconfirmed"
        else:
            rnd["result"] = "pending"
    g["rounds"].append(rnd)
    if g["state"] == "unconfirmed":
        g["task"] = (file_task or _file_task)(g)
    _save(rows)
    events.emit("career.judge", answered=len(rnd["judges"]), confirmed=int(g["state"] == "confirmed"), rejected=int(g["state"] == "rejected"), rounds=len(g["rounds"]))
    return {"gain": ident, "result": rnd["result"], "final": g["state"] != "pending", "rounds": len(g["rounds"]), "votes": rnd.get("votes", {}), "cited": rnd.get("cited", 0), **check}


def _file_task(g: dict[str, Any]) -> str:
    """After two unconfirmed rounds: propose a task in the owner's inbox (accept with `careerbrew work task`)."""
    from .work import priorities

    t = priorities.add(
        f"Career gain {g['id']} ({g['tool']}, {g['stage']}): {MAX_ROUNDS} judge rounds left it unconfirmed; add stronger public evidence as a new gain or drop it",
        impact=2,
        urgency=2,
        estimate_h=0.25,
        competencies=[],
        source="agent",
        why=f"careerbrew career gain judge: {MAX_ROUNDS} rounds, under {CONFIRM_VOTES} of {JUDGES} cited caused or helped",
    )
    return str(t["id"])


def pending() -> list[str]:
    return [g["id"] for g in gains() if g["state"] == "pending"]
