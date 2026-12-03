"""The study coach (US-125): one study session on every `/work` run, proven by its own numbers.

Each turn: `next` picks one item, records a pre-registered predicted recall probability, and returns
a short lesson and one question; the owner answers in chat; `answer` records the outcome, schedules
the next review with FSRS, updates the learner model and rewrites the teaching plan. `stats` reads
the log: calibration (Brier, log loss, a table), the model against FSRS alone, retention at review,
reviews per week, minutes per work day, and the theories the data tests.

Why this design (sources in docs/practice.md, "Study coach"):
- FSRS (py-fsrs) schedules every item. Card items go through `cards.review`, so a card keeps one
  FSRS state and `jobs metric card-retention` counts study answers too.
- The learner model is a per-owner online logistic regression on top of FSRS recall, in the spirit
  of half-life regression (Settles and Meeder 2016). It starts at "trust FSRS" and learns from each
  outcome how much a run of correct answers or a past lapse should move the prediction.
- Retrieval before the answer, interleaved groups, and a mix that leans on weak groups.

Storage under the data root (all through `store`, so encrypted at rest):
- tutor/study-log.jsonl    one `ask` row per question (prediction first) and one `answer` row;
- tutor/study-model.json   the learner model's weights;
- tutor/study-state.json   FSRS state of the recruiter-screen items;
- tutor/study-plan.json    the teaching plan, rewritten after each answer.
"""

from __future__ import annotations

import math
from datetime import date, datetime, timedelta
from functools import lru_cache
from pathlib import Path
from typing import Any, cast

import yaml
from fsrs import Card, Rating, Scheduler

from .. import calendar, events, paths, store
from . import cards

STORY = "US-125"
SCREEN_FILE = paths.REPO_ROOT / "knowledge" / "study" / "screen.yaml"
GROUPS = ("screen", "behavioral", "design", "coding")
# Card topics per group; a topic not listed counts as coding (the broad technical pool).
CARD_GROUPS = {
    "behavioural": "behavioral",
    "behavioral": "behavioral",
    "leadership": "behavioral",
    "lead": "behavioral",
    "design": "design",
    "system design": "design",
}
# The target mix per phase. The HR screen leaked hardest in the last search, so it comes first.
MIX = {
    "screen-first": {"screen": 0.6, "behavioral": 0.2, "design": 0.1, "coding": 0.1},
    "applying": {"screen": 0.3, "behavioral": 0.2, "design": 0.3, "coding": 0.2},
    "loops": {"screen": 0.15, "behavioral": 0.2, "design": 0.35, "coding": 0.3},
}
APPLY_DAY = 15  # days after the search start when applications begin
LOOPS_DAY = 50  # days after the search start when the top picks' loops begin
LR = 0.05  # the learner model's learning rate
W0 = [0.0, 1.0, 0.0, 0.0]  # bias, logit(FSRS recall), streak (0 to 1), lapse flag: starts at p = FSRS recall
STREAK_CAP = 3
CADENCE_MINUTES = 30
CONFIDENCE = (1, 2, 3, 4)  # 1 guess, 2 unsure, 3 sure, 4 certain


class StudyError(ValueError):
    pass


def _sub(name: str):
    return paths.sub("tutor", name)


def now() -> datetime:
    return calendar.now_utc()


@lru_cache(maxsize=2)
def _screen(path: str, _mtime: int) -> tuple[dict[str, Any], ...]:
    """Parsed once per file version; a public repo file, never encrypted."""
    rows = (yaml.load(Path(path).read_text(encoding="utf-8"), Loader=store._SAFE_LOADER) or {}).get("items", [])  # noqa: S506 (a safe loader)
    return tuple({**r, "group": "screen", "source": "screen"} for r in rows if isinstance(r, dict) and r.get("id"))


def screen_items() -> list[dict[str, Any]]:
    if not SCREEN_FILE.is_file():
        return []
    return [dict(r) for r in _screen(str(SCREEN_FILE), SCREEN_FILE.stat().st_mtime_ns)]


def group_of(topic: str) -> str:
    return CARD_GROUPS.get(str(topic).casefold(), "coding")


def items() -> dict[str, dict[str, Any]]:
    """Every study item by id: the recruiter-screen prompts and every flashcard (read only)."""
    out = {f"screen:{r['id']}": {**r, "key": f"screen:{r['id']}"} for r in screen_items()}
    for cid, c in cards.all_cards().items():
        out[f"card:{cid}"] = {**c, "key": f"card:{cid}", "source": "card", "group": group_of(c.get("topic", ""))}
    return out


# ---------- the FSRS adapter ----------

RATINGS = {"again": Rating.Again, "hard": Rating.Hard, "good": Rating.Good, "easy": Rating.Easy}


def rating(correct: bool, confidence: int) -> str:
    """An answer becomes an FSRS grade: wrong is again; right is hard, good or easy by how sure the owner was."""
    if not correct:
        return "again"
    return "hard" if confidence <= 2 else "good" if confidence == 3 else "easy"


def _card(state: dict[str, Any]) -> Card:
    """py-fsrs types its state as a TypedDict; careerbrew stores it as plain JSON."""
    return Card.from_dict(cast(Any, state))


def _plain(card: Card) -> dict[str, Any]:
    return cast(dict[str, Any], card.to_dict())


def fsrs_review(state: dict[str, Any] | None, grade: str, at: datetime) -> dict[str, Any]:
    card, _ = Scheduler().review_card(_card(state) if state else Card(), RATINGS[grade], review_datetime=at)
    return _plain(card)


def fsrs_recall(state: dict[str, Any] | None, at: datetime) -> float | None:
    """FSRS's probability that the owner recalls the item now; None for an item never reviewed."""
    if not state:
        return None
    card = _card(state)
    if card.stability is None:
        return None
    return float(Scheduler().get_card_retrievability(card, current_datetime=at))


def _screen_states() -> dict[str, dict[str, Any]]:
    data = store.read_json(_sub("study-state.json"), {}) or {}
    return data if isinstance(data, dict) else {}


def _state(key: str, card_states: dict[str, Card], screen_states: dict[str, dict[str, Any]]) -> dict[str, Any] | None:
    source, _, ident = key.partition(":")
    if source == "card":
        c = card_states.get(ident)
        return _plain(c) if c else None
    return screen_states.get(ident)


# ---------- the learner model ----------


def _clip(p: float, lo: float = 0.02, hi: float = 0.98) -> float:
    return min(hi, max(lo, p))


def _logit(p: float) -> float:
    p = _clip(p)
    return math.log(p / (1 - p))


def _sigmoid(z: float) -> float:
    return 1 / (1 + math.exp(-max(-30.0, min(30.0, z))))


def model() -> dict[str, Any]:
    data = store.read_json(_sub("study-model.json"), {}) or {}
    w = data.get("w") if isinstance(data, dict) else None
    if isinstance(w, list) and len(w) == len(W0) and all(isinstance(x, int | float) and math.isfinite(x) for x in w):
        return {"w": [float(x) for x in w], "n": int(data.get("n") or 0)}
    return {"w": list(W0), "n": 0}  # a missing or hand-broken file starts again at "trust FSRS"


def features(base: float, streak: int, lapsed: bool) -> list[float]:
    return [1.0, _logit(base), min(streak, STREAK_CAP) / STREAK_CAP, 1.0 if lapsed else 0.0]


def predict(w: list[float], x: list[float]) -> float:
    return _clip(_sigmoid(sum(a * b for a, b in zip(w, x, strict=True))), 0.01, 0.99)


def learn(w: list[float], x: list[float], y: bool) -> list[float]:
    """One SGD step of logistic regression on one outcome."""
    err = (1.0 if y else 0.0) - predict(w, x)
    return [round(a + LR * err * b, 6) for a, b in zip(w, x, strict=True)]


# ---------- the log ----------


def log() -> list[dict[str, Any]]:
    return store.read_jsonl(_sub("study-log.jsonl"))


def pairs(rows: list[dict[str, Any]] | None = None) -> list[dict[str, Any]]:
    """Each answered ask: the ask row with its outcome fields merged in, in ask order."""
    rows = log() if rows is None else rows
    answers = {r["id"]: r for r in rows if r.get("kind") == "answer"}
    return [{**r, **{k: v for k, v in answers[r["id"]].items() if k not in ("kind", "at")}, "answered_at": answers[r["id"]]["at"]} for r in rows if r.get("kind") == "ask" and r["id"] in answers]


def _history(done: list[dict[str, Any]], key: str) -> tuple[int, bool, int]:
    """The item's run of correct answers, whether it was ever wrong after a first right answer, and its answer count."""
    mine = [p["correct"] for p in done if p["item"] == key]
    streak = 0
    for c in reversed(mine):
        if not c:
            break
        streak += 1
    lapsed = any(not c for i, c in enumerate(mine) if any(mine[:i]))
    return streak, lapsed, len(mine)


def _group_rate(done: list[dict[str, Any]], group: str, at: datetime) -> float:
    """Beta(1, 1) mean of the group's outcomes in the last 30 days: the starting guess for a new item."""
    since = (at - timedelta(days=30)).isoformat()
    rows = [p["correct"] for p in done if p["group"] == group and p["at"] >= since]
    return (1 + sum(rows)) / (2 + len(rows))


# ---------- the teaching plan ----------


def phase(today: date | None = None) -> str:
    from ..jobs import search

    started = search.settings()["started"]
    if not started:
        return "screen-first"
    days = ((today or calendar.now().date()) - date.fromisoformat(started)).days
    return "screen-first" if days < APPLY_DAY else "applying" if days < LOOPS_DAY else "loops"


def plan(at: datetime | None = None, rows: list[dict[str, Any]] | None = None) -> dict[str, Any]:
    """The teaching plan: the phase's mix, each group's weight after its error rate, this week's share, weak topics."""
    at = at or now()
    done = pairs(rows)
    ph = phase(at.astimezone().date())
    available = {g for g in (i["group"] for i in items().values())}
    week = [p for p in done if p["at"] >= (at - timedelta(days=7)).isoformat()]
    weights = {g: MIX[ph][g] * (2 - _group_rate(done, g, at)) for g in GROUPS if g in available}
    total = sum(weights.values()) or 1.0
    target = {g: round(v / total, 3) for g, v in weights.items()}
    share = {g: round(sum(p["group"] == g for p in week) / len(week), 3) if week else 0.0 for g in target}
    topics: dict[str, list[bool]] = {}
    for p in done:
        if p["at"] >= (at - timedelta(days=30)).isoformat():
            topics.setdefault(p["topic"], []).append(p["correct"])
    weak = sorted((round(sum(v) / len(v), 3), t) for t, v in topics.items() if len(v) >= 2 and sum(v) / len(v) < 0.8)
    return {
        "phase": ph,
        "mix": MIX[ph],
        "target": target,
        "share_week": share,
        "next_group": max(target, key=lambda g: (target[g] - share[g], -GROUPS.index(g))) if target else None,
        "weak_topics": [{"topic": t, "accuracy": a} for a, t in weak[:5]],
        "cadence_minutes": CADENCE_MINUTES,
        "updated": at.isoformat(timespec="seconds"),
    }


# ---------- one turn ----------


def _open_ask(rows: list[dict[str, Any]]) -> dict[str, Any] | None:
    answered = {r["id"] for r in rows if r.get("kind") == "answer"}
    asks = [r for r in rows if r.get("kind") == "ask" and r["id"] not in answered]
    return asks[-1] if asks else None


def _pick(group: str, pool: dict[str, dict[str, Any]], card_states: dict[str, Card], screen_states: dict[str, dict[str, Any]], at: datetime, suspended: set[str]) -> str | None:
    keys = [k for k, i in pool.items() if i["group"] == group and not (i["source"] == "card" and k.partition(":")[2] in suspended)]
    due, fresh, rest = [], [], []
    for k in keys:  # file order: the pitch comes first
        st = _state(k, card_states, screen_states)
        if not st:
            fresh.append(k)
            continue
        d = _card(st).due
        (due if d <= at else rest).append((d, k))
    if due:
        return min(due)[1]
    if fresh:
        return fresh[0]
    if rest:
        return min(rest, key=lambda dk: fsrs_recall(_state(dk[1], card_states, screen_states), at) or 0.0)[1]
    return None


def _show(item: dict[str, Any]) -> dict[str, Any]:
    if item["source"] == "screen":
        return {"explain": item.get("explain", ""), "question": item["question"], "rubric": list(item.get("rubric") or []), "answer": ""}
    return {"explain": item.get("explanation", ""), "question": item["question"], "rubric": [], "answer": item.get("answer", "")}


def next_item(at: datetime | None = None) -> dict[str, Any]:
    """The next question, with its prediction recorded before the owner sees it. An unanswered ask is returned again."""
    at = at or now()
    rows = log()
    pool = items()
    open_ask = _open_ask(rows)
    if open_ask and open_ask["item"] in pool:
        return {**open_ask, **_show(pool[open_ask["item"]]), "repeat": True}
    card_states, screen_states = cards._states(), _screen_states()
    suspended = cards._suspended()
    pl = plan(at, rows)
    order = sorted(pl["target"], key=lambda g: (-(pl["target"][g] - pl["share_week"][g]), GROUPS.index(g)))
    key = None
    for g in order:
        key = _pick(g, pool, card_states, screen_states, at, suspended)
        if key:
            break
    if key is None:
        raise StudyError("no study items: add cards (`careerbrew cards add`) or restore knowledge/study/screen.yaml")
    item = pool[key]
    done = pairs(rows)
    streak, lapsed, n = _history(done, key)
    r = fsrs_recall(_state(key, card_states, screen_states), at)
    base = r if r is not None else _group_rate(done, item["group"], at)
    x = features(base, streak, lapsed)
    m = model()
    ask = {
        "kind": "ask",
        "id": f"s{sum(1 for row in rows if row.get('kind') == 'ask') + 1}",
        "item": key,
        "source": item["source"],
        "group": item["group"],
        "topic": str(item.get("topic") or ""),
        "phase": pl["phase"],
        "p": round(predict(m["w"], x), 4),
        "p_fsrs": round(_clip(base, 0.01, 0.99), 4),
        "fsrs_known": r is not None,
        "x": [round(v, 4) for v in x],
        "w": m["w"],
        "streak": streak,
        "answers_before": n,
        "at": at.isoformat(timespec="seconds"),
    }
    store.append_jsonl(_sub("study-log.jsonl"), [ask])
    events.emit("study.ask", status="ok")
    return {**ask, **_show(item), "repeat": False, "why": f"group {item['group']} is furthest under its {pl['phase']} target this week"}


def answer(ask_id: str, correct: bool, confidence: int, seconds: int | None = None, at: datetime | None = None) -> dict[str, Any]:
    """Record the outcome of one ask: grade, FSRS schedule, learner model, teaching plan."""
    at = at or now()
    if confidence not in CONFIDENCE:
        raise StudyError("confidence must be 1 (guess), 2 (unsure), 3 (sure) or 4 (certain)")
    if seconds is not None and not 0 < seconds <= 4 * 3600:
        raise StudyError("seconds must be between 1 and 14400")
    rows = log()
    ask = next((r for r in rows if r.get("kind") == "ask" and r["id"] == ask_id), None)
    if ask is None:
        raise StudyError(f"unknown ask {ask_id}: run `careerbrew study next` first")
    if any(r.get("kind") == "answer" and r["id"] == ask_id for r in rows):
        raise StudyError(f"ask {ask_id} is already answered")
    grade = rating(correct, confidence)
    source, _, ident = ask["item"].partition(":")
    if source == "card":
        due = cards.review(ident, grade, at=at, seconds=seconds)["due"]
    else:
        states = _screen_states()
        states[ident] = fsrs_review(states.get(ident), grade, at)
        store.write_json(_sub("study-state.json"), states)
        due = str(states[ident]["due"])
    m = model()
    w = learn(m["w"], ask["x"], correct)
    store.write_json(_sub("study-model.json"), {"w": w, "n": m["n"] + 1, "updated": at.isoformat(timespec="seconds")})
    row = {"kind": "answer", "id": ask_id, "correct": bool(correct), "confidence": confidence, "seconds": seconds, "rating": grade, "due": due, "at": at.isoformat(timespec="seconds")}
    store.append_jsonl(_sub("study-log.jsonl"), [row])
    pl = plan(at)
    store.write_json(_sub("study-plan.json"), pl)
    events.emit("study.answer", status="pass" if correct else "fail")
    return {**row, "item": ask["item"], "p": ask["p"], "surprise": round(abs((1.0 if correct else 0.0) - ask["p"]), 4), "w": w, "plan": pl}


# ---------- the numbers ----------


def _brier(rows: list[dict[str, Any]], key: str) -> float | None:
    return round(sum((r[key] - r["correct"]) ** 2 for r in rows) / len(rows), 4) if rows else None


def _log_loss(rows: list[dict[str, Any]], key: str) -> float | None:
    if not rows:
        return None
    return round(-sum(math.log(_clip(r[key], 0.01, 0.99)) if r["correct"] else math.log(1 - _clip(r[key], 0.01, 0.99)) for r in rows) / len(rows), 4)


def calibration(rows: list[dict[str, Any]], bins: int = 5) -> list[dict[str, Any]]:
    out = []
    for i in range(bins):
        lo, hi = i / bins, (i + 1) / bins
        inside = [r for r in rows if lo <= r["p"] < hi or (i == bins - 1 and r["p"] == 1.0)]
        out.append(
            {
                "bin": f"{lo:.1f}-{hi:.1f}",
                "n": len(inside),
                "predicted": round(sum(r["p"] for r in inside) / len(inside), 3) if inside else None,
                "observed": round(sum(r["correct"] for r in inside) / len(inside), 3) if inside else None,
            }
        )
    return out


def _rate(rows: list[dict[str, Any]]) -> dict[str, Any]:
    return {"n": len(rows), "predicted": round(sum(r["p"] for r in rows) / len(rows), 3) if rows else None, "observed": round(sum(r["correct"] for r in rows) / len(rows), 3) if rows else None}


def theories(done: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Claims the log tests: each with what the model predicted and what happened."""
    after_streak = [p for p in done if p.get("streak", 0) >= STREAK_CAP]
    after_lapse = [p for p in done if p["x"][3] > 0]
    nxt: dict[str, list[dict[str, Any]]] = {"low": [], "high": []}
    seen: dict[str, dict[str, Any]] = {}
    for p in done:
        prev = seen.get(p["item"])
        if prev and prev["correct"]:
            nxt["low" if prev["confidence"] <= 2 else "high"].append(p)
        seen[p["item"]] = p
    return [
        {"id": "streak", "claim": f"after {STREAK_CAP} right answers in a row, the next one is right", **_rate(after_streak)},
        {"id": "lapse", "claim": "an item missed after it was once right is recalled less than FSRS alone predicts", **_rate(after_lapse)},
        {"id": "unsure-right", "claim": "a right answer given while unsure (confidence 1 or 2) is recalled less often next time than a sure one", "unsure": _rate(nxt["low"]), "sure": _rate(nxt["high"])},
    ]


def stats(at: datetime | None = None) -> dict[str, Any]:
    at = at or now()
    rows = log()
    done = pairs(rows)
    brier, brier_fsrs = _brier(done, "p"), _brier(done, "p_fsrs")
    reviews = [p for p in done if p.get("answers_before", 0) > 0]
    today = at.astimezone().date()
    weeks = []
    for i in range(4):
        hi = at - timedelta(days=7 * i)
        lo = hi - timedelta(days=7)
        weeks.append({"week_ending": hi.astimezone().date().isoformat(), "answers": sum(lo.isoformat() < p["answered_at"] <= hi.isoformat() for p in done)})
    workdays = [today - timedelta(days=d) for d in range(14) if (today - timedelta(days=d)).weekday() < 5]
    seconds = sum(p.get("seconds") or 0 for p in done if cards._day(p["answered_at"]) in workdays)
    return {
        "answered": len(done),
        "open": 1 if _open_ask(rows) else 0,
        "brier": brier,
        "brier_fsrs": brier_fsrs,
        "skill": round(1 - brier / brier_fsrs, 4) if brier is not None and brier_fsrs else None,
        "log_loss": _log_loss(done, "p"),
        "log_loss_fsrs": _log_loss(done, "p_fsrs"),
        "calibration": calibration(done),
        "retention_at_review": round(sum(p["correct"] for p in reviews) / len(reviews), 3) if reviews else None,
        "reviews": len(reviews),
        "reviews_week": weeks[0]["answers"],
        "weeks": weeks,
        "minutes_per_workday": round(seconds / 60 / len(workdays), 1) if workdays else 0.0,
        "minutes_today": round(sum(p.get("seconds") or 0 for p in done if cards._day(p["answered_at"]) == today) / 60, 1),
        "model": model(),
        "theories": theories(done),
        "plan": plan(at, rows),
    }
