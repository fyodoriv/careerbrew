"""Indie dashboard (US-119): every personal project of this user on one page, one row per project.

The projects are the user's own indie bets (`indie_roots`, `careerbrew indie scan`); nothing about any one person's
repos lives in code. Each fact carries its `source` and, when it is unknown, a `why` that names the fix.

Costly reads (one GitHub GraphQL call per repo through `gh`, the user and MRR commands, the Stripe read) are cached by
a hash of their inputs for `CACHE_HOURS` (`store.cached`); `refresh` reads them again. Local reads (the bet, the task
file, git, the license file) are cheap and always fresh.

Privacy: user counts, revenue and MRR stay on this machine. They are stored encrypted (`indie/facts.jsonl`, the
cache), shown to the owner (terminal, web app), and never written to the event log, a run page, or an agent's JSON:
`redact` keeps only a presence flag, the source and the % change.
"""

from __future__ import annotations

import json
import math
import re
import shlex
import shutil
import subprocess
from datetime import date, datetime, timedelta
from pathlib import Path
from typing import Any

import yaml

from . import calendar, events, indie, machine, store

STORY = "US-119"
CACHE_HOURS = 6.0
WINDOW_DAYS = 28
MONEY = ("users", "mrr", "revenue")  # the owner's numbers: never in an agent's JSON, an event, or a run page
TEXT = ("hypothesis", "metric", "goal")  # the owner's words: shown to the owner only
BACKENDS = ("tasks-md", "github-issues", "jira")
ATTENTION = {"now": "needs you now", "soon": "look soon", "ok": "fine"}
_GITHUB = re.compile(r"github\.com[:/](?P<owner>[A-Za-z0-9_.-]+)/(?P<name>[A-Za-z0-9_.-]+?)(?:\.git)?/?$")
_TASK = re.compile(r"^\s*- \[ \] ", re.M)
_NUMBER = re.compile(r"^-?\d+(\.\d+)?$")
QUERY = """query($owner:String!,$name:String!){repository(owner:$owner,name:$name){visibility isArchived stargazerCount
owner{login} licenseInfo{spdxId} defaultBranchRef{name target{... on Commit{statusCheckRollup{state}}}}
languages(first:20,orderBy:{field:SIZE,direction:DESC}){totalSize edges{size node{name}}}
latestRelease{tagName publishedAt} pullRequests(states:OPEN){totalCount}
issues(states:OPEN,first:50,orderBy:{field:CREATED_AT,direction:DESC}){totalCount nodes{author{login}}}
taskIssues:issues(states:OPEN,labels:["tasks.md"]){totalCount}
workflows:object(expression:"HEAD:.github/workflows"){... on Tree{entries{name}}}}}"""
STRIPE_API = "https://api.stripe.com/v1/subscriptions"
STRIPE_PAGES = 20
_PER_MONTH = {"day": 365 / 12, "week": 52 / 12, "month": 1.0, "year": 1 / 12}


class DashboardError(ValueError):
    pass


def fact(value: Any = None, source: str = "", why: str = "", **extra: Any) -> dict[str, Any]:
    """One cell: a value with its source, or `None` with why it is unknown and how to fix it."""
    return {"value": value, "source": source if value is not None else "", "why": "" if value is not None else why, **extra}


def change_pct(new: float | None, old: float | None) -> float | None:
    if new is None or old is None or not old:
        return None
    return round(100 * (new - old) / abs(old), 1)


# ---------- costly reads (cached) ----------
def slug(origin: str) -> tuple[str, str] | None:
    m = _GITHUB.search(origin or "")
    return (m.group("owner"), m.group("name")) if m else None


def _gh() -> str:
    return shutil.which("gh") or ""


def github(origin: str) -> dict[str, Any] | None:
    """The repo's public facts in one GraphQL call, or None when gh is missing, signed out, or the repo is unknown."""
    s, gh = slug(origin), _gh()
    if not s or not gh:
        return None
    try:
        r = subprocess.run([gh, "api", "graphql", "-F", f"owner={s[0]}", "-F", f"name={s[1]}", "-f", f"query={QUERY}"], capture_output=True, text=True, timeout=60, check=False)
        repo = json.loads(r.stdout)["data"]["repository"] if r.returncode == 0 else None
    except (OSError, subprocess.TimeoutExpired, ValueError, KeyError, TypeError):
        return None
    return repo if isinstance(repo, dict) else None


def run_number(command: str, cwd: str) -> float | None:
    """The number a command prints on its last line (run in the repo, no shell), or None."""
    try:
        r = subprocess.run(shlex.split(command), cwd=cwd, capture_output=True, text=True, timeout=120, check=False)
        lines = [x.strip() for x in r.stdout.splitlines() if x.strip()]
        value = float(lines[-1]) if r.returncode == 0 and lines and _NUMBER.match(lines[-1]) else None
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return None
    return value if value is not None and math.isfinite(value) else None


def stripe_mrr(secret_ref: str) -> float | None:
    """Monthly recurring revenue from Stripe's active subscriptions, read with a restricted read-only key.
    Amounts are in the account's main currency unit (cents / 100); a year plan counts 1/12 a month."""
    from . import connectors, secrets

    try:
        key = secrets.resolve(secret_ref)
        total, after = 0.0, ""
        for _ in range(STRIPE_PAGES):
            page = connectors.http_json(f"{STRIPE_API}?status=active&limit=100" + (f"&starting_after={after}" if after else ""), {"Authorization": f"Bearer {key}"})
            subs = page.get("data") or []
            for sub in subs:
                for item in (sub.get("items") or {}).get("data") or []:
                    price = item.get("price") or {}
                    rec = price.get("recurring") or {}
                    per = _PER_MONTH.get(rec.get("interval", ""), 0.0) / max(1, int(rec.get("interval_count") or 1))
                    total += float(price.get("unit_amount") or 0) * int(item.get("quantity") or 1) * per / 100
            if not page.get("has_more") or not subs:
                return round(total, 2)
            after = str(subs[-1].get("id", ""))
    except Exception:  # noqa: BLE001 (a failed read is an unknown cell, never a crash and never a guess)
        return None
    return None  # more pages than STRIPE_PAGES: no undercount


def _read_at() -> str:
    return calendar.now_utc().isoformat(timespec="seconds")


def remote(ident: str, b: dict[str, Any], head: str, refresh: bool) -> tuple[dict[str, Any], bool]:
    """The cached costly reads of one project. The key holds every input, so a changed command or a new commit reads again."""
    keys = ["indie-dashboard", 1, ident, b.get("origin", ""), b.get("path", ""), head, b.get("users_command", ""), b.get("mrr_command", ""), b.get("mrr_stripe", ""), bool(_gh())]

    def compute() -> dict[str, Any]:
        users = run_number(b["users_command"], b["path"]) if b.get("users_command") else None
        mrr = stripe_mrr(b["mrr_stripe"]) if b.get("mrr_stripe") else run_number(b["mrr_command"], b["path"]) if b.get("mrr_command") else None
        return {"github": github(b.get("origin", "")), "users": users, "mrr": mrr, "read_at": _read_at()}

    value, hit = store.cached(keys, compute, 0 if refresh else CACHE_HOURS * 3600)
    if not hit:
        rows = [{"bet": ident, "field": f, "value": value[f], "source": "command" if f == "users" or not b.get("mrr_stripe") else "stripe", "at": value["read_at"]} for f in ("users", "mrr") if value[f] is not None]
        if rows:
            store.append_jsonl(indie._file("facts.jsonl"), rows)
    return value, hit


# ---------- local reads (cheap) ----------
def task_backend(path: Path) -> dict[str, Any]:
    """The agentbrew task backend contract order: Agentfile.yaml, .agents/tasks.config.yaml, .tasksmd.json, TASKS.md."""
    for name in ("Agentfile.yaml", ".agents/tasks.config.yaml"):
        try:
            data = yaml.safe_load((path / name).read_text(encoding="utf-8")) or {}  # the repo's own tracked config, not a careerbrew record
        except (OSError, yaml.YAMLError):
            continue
        value = data.get("task_backend") if isinstance(data, dict) else None
        if value in BACKENDS:
            return {"backend": value, "declared_in": name, "repo": data.get("repo", "") if isinstance(data.get("repo"), str) else ""}
    try:
        data = json.loads((path / ".tasksmd.json").read_text(encoding="utf-8"))
        value = data.get("task_backend") or data.get("backend") if isinstance(data, dict) else None
        if value in BACKENDS:
            return {"backend": value, "declared_in": ".tasksmd.json", "repo": ""}
    except (OSError, ValueError):
        pass
    return {"backend": "tasks-md", "declared_in": "TASKS.md" if (path / "TASKS.md").is_file() else "default", "repo": ""}


def license_file(path: Path) -> str | None:
    """An SPDX id guessed from the repo's license file: the common licenses only, else `other`."""
    for name in ("LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING", "LICENCE"):
        try:
            text = (path / name).read_text(encoding="utf-8", errors="replace")[:4000]
        except OSError:
            continue
        for needle, spdx in (
            ("MIT License", "MIT"),
            ("Apache License", "Apache-2.0"),
            ("GNU AFFERO GENERAL PUBLIC LICENSE", "AGPL-3.0"),
            ("GNU LESSER GENERAL PUBLIC LICENSE", "LGPL-3.0"),
            ("GNU GENERAL PUBLIC LICENSE", "GPL-3.0"),
            ("Mozilla Public License", "MPL-2.0"),
            ("BSD 3-Clause", "BSD-3-Clause"),
            ("BSD 2-Clause", "BSD-2-Clause"),
            ("ISC License", "ISC"),
            ("The Unlicense", "Unlicense"),
        ):
            if needle.lower() in text.lower():
                return spdx
        return "other"
    return None


def vision_goal(path: Path) -> tuple[str, str] | None:
    """The first goal line of the repo's VISION.md or ROADMAP.md: under a goal-like heading if there is one."""
    for name in ("VISION.md", "docs/VISION.md", "ROADMAP.md", "docs/ROADMAP.md"):
        try:
            lines = (path / name).read_text(encoding="utf-8").splitlines()
        except OSError:
            continue
        body = [line.strip() for line in lines]
        start = next((n for n, line in enumerate(body) if line.startswith("#") and re.search(r"goal|north star|next|mission|vision", line, re.I) and n), 0)
        for line in body[start:]:
            if line and not line.startswith(("#", "<!--", "---", "|", "```")):
                return re.sub(r"^[-*>\d.)\s]+", "", line)[:200], name
    return None


def _last_commit(path: str) -> str:
    return indie.git_out(path, "log", "-1", "--format=%cI", indie._ref(path))


def _rows(ident: str, field: str) -> list[dict[str, Any]]:
    return [r for r in store.read_jsonl(indie._file("facts.jsonl")) if r.get("bet") == ident and r.get("field") == field]


def _latest_with_change(rows: list[dict[str, Any]]) -> tuple[dict[str, Any] | None, float | None]:
    """The newest reading and its % change against the newest reading of an earlier day."""
    if not rows:
        return None, None
    last = rows[-1]
    earlier = [r for r in rows if str(r["at"])[:10] < str(last["at"])[:10]]
    return last, change_pct(float(last["value"]), float(earlier[-1]["value"]) if earlier else None)


def _number(ident: str, field: str, b: dict[str, Any], hint: str) -> dict[str, Any]:
    rows = _rows(ident, field)
    configured = b.get(f"{field}_command") or (field == "mrr" and b.get("mrr_stripe"))
    live = [r for r in rows if r.get("source") in ("command", "stripe")] if configured else []
    typed = [r for r in rows if r.get("source") == "typed"]
    for picked in (live, typed):
        last, pct = _latest_with_change(picked)
        if last:
            return fact(float(last["value"]), last["source"], at=last["at"], change_pct=pct)
    if configured:
        return fact(why=f"its {field} command or connector gave no number: run it in the repo, then careerbrew indie dashboard --refresh")
    return fact(why=hint)


def _revenue(ident: str, at: datetime) -> dict[str, Any]:
    first = at.date().replace(day=1)
    last_month = (first - timedelta(days=1)).strftime("%Y-%m")
    prev_month = ((first - timedelta(days=1)).replace(day=1) - timedelta(days=1)).strftime("%Y-%m")
    by_month: dict[str, float] = {}
    for r in store.read_jsonl(indie._file("income.jsonl")):
        if r.get("bet") == ident:
            by_month[r["month"]] = by_month.get(r["month"], 0.0) + float(r["amount"])
    if last_month not in by_month:
        return fact(why=f"no income recorded for {last_month}: careerbrew indie income --yes --month {last_month} --amount N --bet {ident}", month=last_month)
    return fact(round(by_month[last_month], 2), "indie income", month=last_month, change_pct=change_pct(by_month[last_month], by_month.get(prev_month)))


def project(ident: str, b: dict[str, Any], at: datetime, refresh: bool = False, readings: list[dict[str, Any]] | None = None, days: list[dict[str, Any]] | None = None) -> tuple[dict[str, Any], bool]:
    """Every fact of one project, and whether its costly reads came from the cache."""
    path = Path(b.get("path", ""))
    exists = path.is_dir()
    head = indie.git_out(path, "rev-parse", "HEAD") if exists else ""
    rem, hit = remote(ident, b, head, refresh) if exists else ({"github": None, "users": None, "mrr": None, "read_at": ""}, True)
    gh = rem.get("github")
    no_gh = "gh is missing or signed out (gh auth login), or origin is not a GitHub repo: careerbrew indie dashboard --refresh after" if slug(b.get("origin", "")) else "origin is not a GitHub repo"
    out: dict[str, Any] = {"id": ident, "path_exists": exists, "read_at": rem.get("read_at", ""), "cached": hit}

    out["users"] = _number(ident, "users", b, f"no source: careerbrew indie bet {ident} --users-command '<command that prints the count>' (PostHog, D1, a script) or --users N")
    out["mrr"] = _number(ident, "mrr", b, f"no source: careerbrew indie bet {ident} --mrr-stripe keychain:<item> (read-only key), --mrr-command '<command>', or --mrr N")
    out["revenue"] = _revenue(ident, at)

    if gh:
        out["open_source"] = fact(gh.get("visibility") == "PUBLIC", "gh", visibility=str(gh.get("visibility", "")).lower())
        spdx = (gh.get("licenseInfo") or {}).get("spdxId")
        out["license"] = fact(spdx, "gh") if spdx and spdx != "NOASSERTION" else fact(license_file(path), "LICENSE file", why="no license file: the code is all rights reserved")
        workflows = len(((gh.get("workflows") or {}).get("entries")) or [])
        state = (((gh.get("defaultBranchRef") or {}).get("target") or {}).get("statusCheckRollup") or {}).get("state")
        status = {"SUCCESS": "green", "FAILURE": "red", "ERROR": "red", "PENDING": "running", "EXPECTED": "running"}.get(state or "", "no checks")
        free = "free (public repo)" if gh.get("visibility") == "PUBLIC" else "plan minutes (private repo)"
        out["ci"] = fact(free if workflows else "none", "gh", status=status if workflows else "no checks", workflows=workflows, branch=(gh.get("defaultBranchRef") or {}).get("name", ""))
        langs = gh.get("languages") or {}
        rust = sum(e["size"] for e in langs.get("edges") or [] if (e.get("node") or {}).get("name") == "Rust")
        total = langs.get("totalSize") or 0
        out["rust"] = fact(rust > 0, "gh", share_pct=round(100 * rust / total, 1) if total else None)
        owner = (gh.get("owner") or {}).get("login", "")
        out["stars"] = fact(gh.get("stargazerCount"), "gh")
        out["open_prs"] = fact((gh.get("pullRequests") or {}).get("totalCount"), "gh")
        out["outside_authors"] = fact(len({(n.get("author") or {}).get("login") for n in (gh.get("issues") or {}).get("nodes") or [] if (n.get("author") or {}).get("login") not in ("", None, owner)}), "gh", why="", of_recent=50)
        rel = gh.get("latestRelease") or {}
        out["release"] = fact(rel.get("tagName"), "gh", at=rel.get("publishedAt", ""), why="no release yet")
        task_issues = (gh.get("taskIssues") or {}).get("totalCount")
    else:
        out["open_source"] = fact(why=no_gh)
        out["license"] = fact(license_file(path) if exists else None, "LICENSE file", why="no license file, and gh could not read the repo")
        has_wf = exists and (path / ".github" / "workflows").is_dir()
        out["ci"] = fact("GitHub Actions" if has_wf else None, ".github/workflows", status="unknown", why="no workflow folder, and gh could not read the repo")
        cargo = exists and (path / "Cargo.toml").is_file()
        out["rust"] = fact(True if cargo else None, "Cargo.toml", share_pct=None, why="no Cargo.toml, and gh could not read the language stats")
        for k in ("stars", "open_prs", "outside_authors", "release"):
            out[k] = fact(why=no_gh)
        task_issues = None

    tb = task_backend(path) if exists else {"backend": "", "declared_in": "", "repo": ""}
    if tb["backend"] == "github-issues":
        count = (
            fact(task_issues, "gh (tasks.md label)", why=no_gh)
            if not tb["repo"] or tb["repo"] == "/".join(slug(b.get("origin", "")) or ())
            else fact(why=f"tasks live in {tb['repo']}: open it with gh issue list -R {tb['repo']} --label tasks.md")
        )
    elif tb["backend"] == "jira":
        count = fact(why="Jira tasks are not counted here")
    else:
        try:
            count = fact(len(_TASK.findall((path / "TASKS.md").read_text(encoding="utf-8"))), "TASKS.md")
        except OSError:
            count = fact(why="no TASKS.md: add the first task")
    out["tasks"] = fact(tb["backend"] or None, tb["declared_in"], why="the folder is gone", open=count)

    rows = [r for r in (readings if readings is not None else indie.readings()) if r.get("bet") == ident]
    last = rows[-1] if rows else None
    out["bet"] = fact(
        b.get("state", "proposed"),
        "indie bets",
        kind=b.get("kind", ""),
        hypothesis=b.get("hypothesis", ""),
        metric=b.get("metric", ""),
        success=b.get("success"),
        pivot=b.get("pivot"),
        lacks=indie.ready(b),
        held=indie.held(ident, b, readings),
        reading=last["status"] if last else "no-data",
        reading_at=last["at"] if last else "",
        reading_change_pct=change_pct(rows[-1]["value"], rows[-2]["value"]) if len(rows) >= 2 else None,
        deadline=b.get("deadline", ""),
        days_left=(date.fromisoformat(b["deadline"]) - at.date()).days if b.get("deadline") else None,
    )
    vision = vision_goal(path) if exists else None
    out["goal"] = fact(b["goal"], "indie bet") if b.get("goal") else fact(vision[0], vision[1]) if vision else fact(why=f"no goal: careerbrew indie bet {ident} --goal '<next goal>', or a VISION.md")
    out["next"] = (
        indie.next_action(b, ident if b.get("state") == "active" else "")
        if exists and tb["backend"] == "tasks-md"
        else {"kind": "task", "do": f"the top open issue with the tasks.md label ({tb['backend']})"}
        if exists
        else {"kind": "decide", "do": "restore the folder or kill the bet"}
    )

    since = at - timedelta(days=WINDOW_DAYS)
    commit = _last_commit(str(path)) if exists else ""
    out["last_commit"] = fact(commit or None, "git", days=(at - datetime.fromisoformat(commit)).days if commit else None, why="no commits")
    out["outcomes"] = fact(len(indie.outcome_times(b, since)) if exists else None, "git (feat, fix, perf)", days=WINDOW_DAYS, why="the folder is gone")
    mine = [r for r in (days if days is not None else indie.day_rows()) if r.get("bet") == ident and r.get("day", "") > since.date().isoformat()]
    hours = round(sum(r["hours"] for r in mine), 2)
    out["agent_hours"] = fact(hours if mine else None, "indie end", days=WINDOW_DAYS, per_outcome=round(hours / out["outcomes"]["value"], 2) if mine and out["outcomes"]["value"] else None, why="no session recorded in 28 days")
    out["attention"] = attention(out)
    return out, hit


def attention(p: dict[str, Any]) -> dict[str, Any]:
    """How much the project needs the owner, and why: `now` first, then `soon`, then `ok`."""
    now, soon = [], []
    bet = p["bet"]
    if not p["path_exists"]:
        now.append("its folder is gone")
    if bet["held"]:
        now.append("its metric was under the pivot line twice: decide")
    if bet["days_left"] is not None and bet["days_left"] < 0 and bet["value"] == "active":
        now.append(f"its bet deadline passed {-bet['days_left']} day(s) ago")
    if p["ci"].get("status") == "red":
        now.append("CI is red on the default branch")
    if bet["value"] == "proposed":
        soon.append("no bet yet: say how it leads to income")
    elif bet["value"] == "active" and bet["lacks"]:
        soon.append(f"the bet lacks {', '.join(bet['lacks'])}")
    if bet["days_left"] is not None and 0 <= bet["days_left"] <= 7 and bet["value"] == "active":
        soon.append(f"its bet deadline is in {bet['days_left']} day(s)")
    if bet["value"] == "active" and p["users"]["value"] is None and p["mrr"]["value"] is None and p["revenue"]["value"] is None:
        soon.append("no users or revenue source")
    level = "now" if now else "soon" if soon else "ok"
    return {"level": level, "label": ATTENTION[level], "reasons": now + soon}


def board(refresh: bool = False, at: datetime | None = None) -> dict[str, Any]:
    """Every project of this user, attention first, with a totals row."""
    if machine.role() == "corporate":
        raise DashboardError(f"the indie dashboard is personal-only and this machine's role is corporate (breaks {STORY})")
    at = at or calendar.now()
    readings, days = indie.readings(), indie.day_rows()
    rows, cached = [], 0
    for ident, b in sorted(indie.bets().items()):
        if b.get("state") == "killed":
            continue
        p, hit = project(ident, b, at, refresh, readings, days)
        rows.append(p)
        cached += int(hit)
    order = {"now": 0, "soon": 1, "ok": 2}
    rows.sort(key=lambda p: (order[p["attention"]["level"]], -(p["outcomes"]["value"] or 0), p["id"]))

    def total(field: str) -> float | None:
        vals = [p[field]["value"] for p in rows if p[field]["value"] is not None]
        return round(sum(vals), 2) if vals else None

    totals = {
        "projects": len(rows),
        "users": total("users"),
        "mrr": total("mrr"),
        "revenue": total("revenue"),
        "open_source": sum(1 for p in rows if p["open_source"]["value"] is True),
        "ci_green": sum(1 for p in rows if p["ci"].get("status") == "green"),
        "rust": sum(1 for p in rows if p["rust"]["value"] is True),
        "open_tasks": sum(p["tasks"]["open"]["value"] or 0 for p in rows),
        "outcomes": sum(p["outcomes"]["value"] or 0 for p in rows),
        "agent_hours": total("agent_hours"),
        "needs_you": sum(1 for p in rows if p["attention"]["level"] == "now"),
    }
    unknown = sum(1 for p in rows for f in ("users", "mrr", "revenue", "open_source", "license", "ci", "rust", "tasks", "bet", "goal") if p[f]["value"] is None)
    events.emit("indie.dashboard", projects=len(rows), cached=cached, unknown=unknown, refresh=int(refresh))
    return {"generated_at": at.isoformat(timespec="seconds"), "projects": rows, "totals": totals, "cache_hours": CACHE_HOURS, "goal": indie.progress(at)}


def redact(data: dict[str, Any]) -> dict[str, Any]:
    """What an agent may read: no user count, no money, none of the owner's words; presence, source and % change stay."""
    out = json.loads(json.dumps(data))
    for p in out["projects"]:
        for f in MONEY:
            p[f] = {"known": p[f]["value"] is not None, "source": p[f]["source"], "why": p[f]["why"], "change_pct": p[f].get("change_pct")}
        for k in ("hypothesis", "metric", "success", "pivot"):
            p["bet"].pop(k, None)
        if p["goal"]["source"] == "indie bet":
            p["goal"] = {"known": True, "source": "indie bet", "why": ""}
    for f in MONEY:
        out["totals"][f] = out["totals"][f] is not None
    return out


def type_number(ident: str, field: str, value: float) -> None:
    """An owner-typed user count or MRR, kept encrypted with its date; a command or connector reading wins over it."""
    if field not in ("users", "mrr") or not math.isfinite(value) or value < 0:
        raise DashboardError(f"--{field} is a number, 0 or more")
    indie.bet(ident)
    store.append_jsonl(indie._file("facts.jsonl"), [{"bet": ident, "field": field, "value": value, "source": "typed", "at": _read_at()}])
