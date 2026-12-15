"""Season strategy: learn → practice → target → dream.

The constraint: each company gives you one real interview loop per season
(typical cooldown 6–12 months). So the order of applications matters more
than their count. The model:

1. Tier the career-ops evaluation reports by their 1-5 score (careerbrew
   does not score jobs; career-ops does, docs/career-ops.md). One company
   sits in exactly one tier: its best report. `want` is the score x 20.
   - dream: top 20% by score (at least 1)
   - target: next 40%
   - practice: the rest — real loops at companies you would accept but do
     not dream of.
2. Skill gaps come from career-ops's upskill mode (careerbrew-study-plan
   turns them into cards); the strategy keeps an empty `skill_gaps` list.
3. Gates (pre-registered, checked by `careerbrew review`):
   - start practice applications when readiness >= 0.5 on the target topics;
   - move to target companies after >= 3 practice loops with a pass rate
     >= 0.5 and readiness >= 0.7;
   - apply to dream companies only when readiness >= 0.8 and the target
     pass rate >= 0.5. Below that, keep practicing: a dream loop spent
     early is gone for the season.
4. Expected value per company = P(offer) x Want, with P(offer) from the
   tier base rate scaled by readiness. This ranks applications inside a tier.
"""

from __future__ import annotations

import re
import shlex
from collections import defaultdict
from collections.abc import Sequence
from datetime import UTC, date, datetime, time, timedelta
from typing import Any

from .. import calendar, events, paths, store
from ..tutor import engine as tutor
from . import career_ops

CORE_TOPICS = tutor.CORE_TOPICS
GATES = {"practice": 0.5, "target": 0.7, "dream": 0.8, "pass_rate": 0.5, "min_practice_loops": 3}
BASE_P_OFFER = {"practice": 0.35, "target": 0.25, "dream": 0.15}
STAGES = ["applied", "screen", "onsite", "offer", "rejected", "withdrawn"]


def applications_path():
    return paths.sub("jobs", "applications.jsonl")


def _stage_at(day: str | None) -> str:
    """The stage's stamp: now, or local noon of a past `YYYY-MM-DD` day, so the funnel counts it in the week it happened."""
    now = calendar.now_utc()
    if not day:
        return now.isoformat(timespec="seconds")
    try:
        when = date.fromisoformat(day)
    except (TypeError, ValueError):
        raise ValueError(f"not a date: use YYYY-MM-DD (got {day!r})") from None
    today = calendar.now().date()
    if when > today:
        raise ValueError(f"{day} is in the future: log a stage on the day it happened or later")
    if when == today:
        return now.isoformat(timespec="seconds")
    noon = datetime.combine(when, time(12), tzinfo=calendar.local_tz())
    return noon.astimezone(UTC).isoformat(timespec="seconds")


def log_application(company: str, tier: str, stage: str, day: str | None = None) -> None:
    """Log one application stage; `day` (YYYY-MM-DD, today or earlier) backdates a stage logged late."""
    if tier not in TIERS:
        raise ValueError(f"tier must be one of {', '.join(TIERS)}")
    if stage not in STAGES:
        raise ValueError(f"stage must be one of {STAGES}")
    at = _stage_at(day)
    store.append_jsonl(applications_path(), [{"company": company, "tier": tier, "stage": stage, "at": at, "origin": "user"}])
    events.emit("jobs.application", tier=tier, status=stage)


COOLDOWN_DAYS = 365  # reapply cooldowns are 6-12 months (rule one-loop-per-season); use the long end
INTERVIEW_STAGES = ("screen", "onsite", "offer")  # a company uses its loop when it reaches one of these (issue 835)


_LEGAL = re.compile(r"[\s,]+(?:inc|incorporated|llc|ltd|limited|corp|corporation|co|company|gmbh|ag|sa|plc|bv|oy|ab|pty)\.?$")


def company_key(name: str) -> str:
    """One company under every spelling: casefolded, spaces folded, a trailing legal form dropped ("Acme Inc." is "acme")."""
    key = " ".join(str(name).casefold().split()).rstrip(".")
    while (short := _LEGAL.sub("", key).rstrip(" ,.")) and short != key:
        key = short
    return key


def application_rows() -> list[dict[str, Any]]:
    """Every application stage row (issue 715): career-ops's tracker, the source of truth, and `jobs log`
    (history, and companies with no career-ops report). A tracker row with a report takes the report's
    company name, so it joins the openings by report number; other rows join by `company_key`."""
    rows = list(store.read_jsonl(applications_path()))  # as logged: each reader checks its own fields
    tracked = career_ops.applications()
    if tracked:
        names = {r["id"]: r["company"] for r in career_ops.reports()}
        picks = chosen()
        for r in tracked:
            rows.append({"company": names.get(r["report"]) or r["company"], "tier": picks.get(r["report"]), "stage": r["stage"], "at": r["at"], "origin": "career-ops", "report": r["report"]})
    return rows


def _interviewed(row: dict[str, Any]) -> bool:
    """True when the row shows an interview: a screen or a later stage. A `rejected` row from the Notion import
    counts too: its stage map sends a resume rejection to `applied`, so its `rejected` always follows an interview."""
    return row["stage"] in INTERVIEW_STAGES or (row["stage"] == "rejected" and row.get("origin") == "notion")


def used_companies(at: datetime | None = None, rows: list[dict[str, Any]] | None = None) -> set[str]:
    """Companies (by `company_key`) whose loop is spent: an interview stage, or the rejection or withdrawal that
    ends an interview loop, within the cooldown. A rejection or withdrawal with no interview stage before it in
    the same application closes an application, not a loop (issue 835)."""
    at = at or calendar.now_utc()
    since = (at - timedelta(days=COOLDOWN_DAYS)).isoformat()
    out: set[str] = set()
    in_loop: set[str] = set()
    for row in sorted(application_rows() if rows is None else rows, key=lambda r: str(r.get("at") or "")):
        key = company_key(row["company"])
        spends = _interviewed(row) or (row["stage"] != "applied" and key in in_loop)
        if row["stage"] in INTERVIEW_STAGES:
            in_loop.add(key)
        else:
            in_loop.discard(key)  # `applied` starts a new application; a rejection or withdrawal ends the loop
        when = str(row.get("at") or "")
        if spends and when and when >= since[: len(when)]:  # no date: never block forever
            out.add(key)
    return out


def _sets_tier(row: dict[str, Any], held: dict[str, Any]) -> bool:
    """True when a newer row sets its company's tier: it has a tier, and a Notion import's `history` row never
    replaces a tier the owner chose (issue 838). A tracker row with no chosen tier keeps the logged tier."""
    return bool(row.get("tier")) and (row["tier"] != "history" or held.get("tier") in (None, "", "history"))


def pass_rates(rows: list[dict[str, Any]] | None = None) -> dict[str, dict[str, float]]:
    """Per tier: loops (companies that reached an interview stage) and pass rate (reached onsite or offer).
    A company rejected or withdrawn before any interview is no loop (issue 835). Rows count in date order, not
    file order, so a re-import that writes older rows last never changes the tier (issue 838)."""
    latest: dict[str, dict[str, Any]] = {}
    reached: dict[str, set[str]] = defaultdict(set)
    looped: set[str] = set()
    for row in sorted(application_rows() if rows is None else rows, key=lambda r: str(r.get("at") or "")):
        key = company_key(row["company"])
        if key not in latest or _sets_tier(row, latest[key]):
            latest[key] = row
        reached[key].add(row["stage"])
        if _interviewed(row):
            looped.add(key)
    out: dict[str, dict[str, float]] = {}
    for tier in BASE_P_OFFER:
        comps = [c for c, r in latest.items() if r["tier"] == tier and c in looped]
        passed = [c for c in comps if reached[c] & {"onsite", "offer"}]
        out[tier] = {"loops": len(comps), "pass_rate": round(len(passed) / len(comps), 3) if comps else 0.0}
    return out


TIERS = ("dream", "target", "practice")


def _chosen_path():
    return paths.sub("jobs", "chosen.json")


def chosen() -> dict[str, str]:
    """Postings the owner chose, with the tier they chose. Only the owner fills this (CLI or web)."""
    return store.read_json(_chosen_path(), {}) or {}


def choose(posting_id: str, tier: str) -> dict[str, str]:
    """Choose a career-ops report (its number, padding ignored) as a dream, target or practice job.

    Refused (ValueError, with the reason) when the pick could never show in a tier or could name another job:
    a number two reports share (issue 836), a report with no score, or a company spent this season (issue 837).
    """
    if tier not in TIERS:
        raise ValueError(f"tier must be one of {', '.join(TIERS)}")
    rid = career_ops.report_id(posting_id)
    found = [r for r in career_ops.reports() if r["id"] == rid]
    if not found:
        raise KeyError(f"unknown career-ops report {posting_id} (evaluate the job first: `careerbrew ops mode oferta`)")
    if shared := career_ops.duplicate_reports().get(rid):
        raise ValueError(f"reports {', '.join(shared)} share number {rid}, so it cannot name one job; give one of them a free number, then choose again")
    if found[0]["score"] is None:
        raise ValueError(f"report {rid} has no score yet, so it would never show in a tier; finish its evaluation first (`careerbrew ops mode oferta`)")
    if company_key(found[0]["company"]) in used_companies():
        raise ValueError(f"report {rid}: its company used its interview loop this season (a screen or later in the last {COOLDOWN_DAYS} days), so it would never show in a tier")
    data = {**chosen(), rid: tier}
    store.write_json(_chosen_path(), data)
    events.emit("jobs.choose", tier=tier, status="ok")
    return data


def unchoose(posting_id: str) -> dict[str, str]:
    rid = career_ops.report_id(posting_id)
    data = {k: v for k, v in chosen().items() if k != rid}
    store.write_json(_chosen_path(), data)
    return data


def report_rows() -> list[dict[str, Any]]:
    """Scored career-ops reports as strategy rows; `posting_id` is the report number.

    `expired` is true when career-ops's newest liveness verdict for the posting URL is expired.
    """
    checks = career_ops.liveness()
    return [
        {"company": r["company"], "posting_id": r["id"], "title": r["role"], "want": round(r["score"] * 20.0, 1), "skills": [], "url": r["url"], "expired": career_ops.expired(r["url"], checks)}
        for r in career_ops.reports()
        if r["score"] is not None
    ]


def _inputs_newer_than(saved: float) -> bool:
    """True when a career-ops report, the reports folder (a report removed) or the liveness record changed after `saved`."""
    root = career_ops.data_root()
    folder = root / "reports"
    files = [folder, *folder.glob("*.md")] if folder.is_dir() else []
    files.append(career_ops.liveness_path(root))
    return any(f.stat().st_mtime > saved for f in files if f.exists())


def current() -> dict[str, Any]:
    """The season strategy as the reports stand now, for readers (the web views); writes nothing.

    The saved `jobs/strategy.json` when no report or liveness verdict is newer; otherwise the strategy
    computed again in memory, so a report scored today is choosable today without `jobs strategy`.
    With no saved strategy and no report, an empty dict.
    """
    f = paths.sub("jobs", "strategy.json")
    saved = f.stat().st_mtime if f.is_file() else None
    if saved is not None and not _inputs_newer_than(saved):
        return store.read_json(f, {}) or {}
    if saved is None and not any((career_ops.data_root() / "reports").glob("*.md")):
        return {}
    return build(save=False)


def build(save: bool = True) -> dict[str, Any]:
    apps = application_rows()
    used = used_companies(rows=apps)
    best: dict[str, dict[str, Any]] = {}
    by_id: dict[str, dict[str, Any]] = {}
    used_names: set[str] = set()
    for row in report_rows():
        by_id[row["posting_id"]] = row
        key = company_key(row["company"])
        if key in used:
            used_names.add(row["company"])
            continue
        if row["expired"]:  # a closed posting is never suggested; a chosen one stays, marked
            continue
        if key not in best or row["want"] > best[key]["want"]:
            best[key] = row
    ranked = sorted(best.values(), key=lambda r: -r["want"])
    n = len(ranked)
    n_dream = max(1, round(n * 0.2)) if n else 0
    n_target = round(n * 0.4)
    # careerbrew only suggests; a report enters a tier when the owner chooses it.
    picks = chosen()
    suggested: dict[str, list[dict[str, Any]]] = {t: [] for t in TIERS}
    tiers: dict[str, list[dict[str, Any]]] = {t: [] for t in TIERS}
    for i, row in enumerate(ranked):
        tier = "dream" if i < n_dream else "target" if i < n_dream + n_target else "practice"
        suggested[tier].append(dict(row))
    for pid, tier in picks.items():
        if pid in by_id and company_key(by_id[pid]["company"]) not in used:
            tiers[tier].append({**by_id[pid], "chosen": True})
    gaps: list[tuple[str, float]] = []
    ready = tutor.readiness(tutor.target_topics())
    rates = pass_rates(apps)
    for group in (tiers, suggested):
        for tier, rows in group.items():
            p_base = BASE_P_OFFER[tier]
            for row in rows:
                row["p_offer"] = round(p_base * (0.5 + ready), 3)
                row["ev"] = round(row["p_offer"] * row["want"], 1)
    if rates["target"]["loops"] and rates["target"]["pass_rate"] >= GATES["pass_rate"] and ready >= GATES["dream"]:
        phase = "dream"
    elif rates["practice"]["loops"] >= GATES["min_practice_loops"] and rates["practice"]["pass_rate"] >= GATES["pass_rate"] and ready >= GATES["target"]:
        phase = "target"
    elif ready >= GATES["practice"]:
        phase = "practice"
    else:
        phase = "learn"
    stale_ids = sorted(picks.keys() - by_id.keys())
    steps = _steps(phase, ready, gaps, tiers)
    if stale_ids:
        commands = ", ".join(f"`careerbrew jobs unchoose {shlex.quote(pid)}`" for pid in stale_ids)
        steps.append(f"Saved choices without a scored report: {len(stale_ids)}. To remove them, run {commands}.")
    for rid, files in career_ops.duplicate_reports().items():
        steps.append(f"{len(files)} reports share number {rid}: `careerbrew jobs choose {rid}` refuses it until one of them has a free number.")
    plan = {
        "generated_at": calendar.now_utc().isoformat(timespec="seconds"),
        "phase": phase,
        "readiness": ready,
        "gates": GATES,
        "pass_rates": rates,
        "tiers": tiers,
        "suggested": suggested,
        "chosen": sum(len(rows) for rows in tiers.values()),  # picks that show in a tier (issue 837)
        "stale": len(stale_ids),
        "skill_gaps": gaps,
        "used_this_season": sorted(used_names),
        "steps": steps,
    }
    if save:
        store.write_json(paths.sub("jobs", "strategy.json"), plan)
        paths.sub("out", "strategy.md").write_text(render(plan), encoding="utf-8")
        events.emit("jobs.strategy", tier=phase, status="ok")
    return plan


def _steps(phase: str, ready: float, gaps: Sequence[tuple[str, float]], tiers: dict[str, list[dict[str, Any]]]) -> list[str]:
    gap_names = ", ".join(s for s, _ in gaps[:4]) or "the core topics; career-ops upskill names role gaps"
    steps = [
        f"Learn: close the top skill gaps ({gap_names}) with `careerbrew drill` daily until readiness >= {GATES['practice']:.0%} (now {ready:.0%}).",
        f"Practice: apply to {min(5, len(tiers['practice']))} practice companies; track each one in career-ops (its tracker; `careerbrew jobs log` only for a company with no career-ops report).",
        f"Target: after >= {GATES['min_practice_loops']} practice loops with pass rate >= {GATES['pass_rate']:.0%} and readiness >= {GATES['target']:.0%}, apply to target companies by expected value.",
        f"Dream: only when readiness >= {GATES['dream']:.0%} and target pass rate >= {GATES['pass_rate']:.0%}. One loop per company per season; do not spend it early.",
    ]
    order = ["learn", "practice", "target", "dream"]
    out = [("NOW → " if order[i] == phase else "") + s for i, s in enumerate(steps)]
    if not any(tiers.values()):
        out.insert(0, "First: choose the jobs you want. careerbrew only suggests: `careerbrew jobs choose <report number> dream|target|practice` (or Job hunt in the web app).")
    return out


def render(plan: dict[str, Any]) -> str:
    lines = [
        "# Job-search strategy",
        "",
        f"Phase now: **{plan['phase']}** · readiness {plan['readiness']:.0%} · generated {plan['generated_at']}",
        "",
        "## Steps",
        *[f"{i + 1}. {s}" for i, s in enumerate(plan["steps"])],
        "",
        "## Skill gaps",
        *([f"- {s} ({v})" for s, v in plan["skill_gaps"]] or ["- none"]),
    ]
    for tier in ("dream", "target", "practice"):
        lines += ["", f"## {tier.title()} companies (your choice)", "", "| Company | Role | Score x 20 | P(offer) | EV |", "|---|---|---|---|---|"]
        for r in sorted(plan["tiers"][tier], key=lambda r: -r["ev"]):
            closed = " (posting closed)" if r.get("expired") else ""
            lines.append(f"| {r['company']}{closed} | {r['title']} | {r['want']} | {r['p_offer']:.0%} | {r['ev']} |")
        if not plan["tiers"][tier]:
            lines.append("| none chosen | | | | |")
    lines += ["", "## Suggestions (not chosen: choose with `careerbrew jobs choose <report number> <tier>`)", "", "| Suggested tier | Company | Role | Report | Score x 20 |", "|---|---|---|---|---|"]
    for tier in ("dream", "target", "practice"):
        for r in plan.get("suggested", {}).get(tier, []):
            lines.append(f"| {tier} | {r['company']} | {r['title']} | `{r['posting_id']}` | {r['want']} |")
    return "\n".join(lines) + "\n"
