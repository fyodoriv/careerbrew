"""A paste-ready LinkedIn Experience block from your work results.

The block is PUBLIC text, so it gets the strictest scrub in careerbrew:
- picks results with impact first (notes with `impact`, then impact, design,
  leadership, and ownership evidence), one bullet each, best first;
- removes ticket keys (PROJ-123), URLs, conventional-commit prefixes, and
  repo names; replaces every sensitive term with a neutral phrase;
- keeps numbers ("cut p99 latency 40%") unless a plugin policy sets
  `public_metrics: false`, which removes every digit and number word: a
  number after a preposition goes with the rest of its clause ("revenue to
  1.2 million dollars" becomes "revenue"), any later clause that holds a
  number is dropped whole, and other numbers go with their units;
- fits LinkedIn's Experience description limit (2,000 characters);
- a final leak check refuses the output if anything sensitive survives.

careerbrew never posts. You paste the block into LinkedIn yourself.
"""

from __future__ import annotations

import re
from pathlib import Path
from typing import Any

from .. import calendar, events, models, paths, plugins, privacy, store
from . import evidence

LIMIT = 2000
TAG_RANK = {"impact": 5, "design": 4, "leadership": 4, "ownership": 3, "delivery": 2, "quality": 2, "collaboration": 1, "communication": 1, "tooling": 1}
VERBS = {"feat": "Shipped", "perf": "Improved", "fix": "Fixed", "refactor": "Reworked", "docs": "Documented", "test": "Hardened", "ci": "Automated"}
PAST = {
    "add": "Added",
    "build": "Built",
    "create": "Created",
    "cut": "Cut",
    "design": "Designed",
    "fix": "Fixed",
    "implement": "Implemented",
    "improve": "Improved",
    "launch": "Launched",
    "lead": "Led",
    "migrate": "Migrated",
    "move": "Moved",
    "reduce": "Reduced",
    "refactor": "Refactored",
    "remove": "Removed",
    "ship": "Shipped",
    "speed": "Sped",
    "support": "Supported",
    "write": "Wrote",
    "automate": "Automated",
    "replace": "Replaced",
}
_TICKET = re.compile(r"\b[A-Z][A-Z0-9]{1,9}-\d+\b:?\s*")
_URL = re.compile(r"https?://\S+")
_PREFIX = re.compile(r"^(feat|fix|perf|refactor|docs|test|ci|chore|style)(\([^)]*\))?!?:\s*", re.IGNORECASE)
_NUM = re.compile(r"(\$\s?\d[\d,.]*\s?[kmb]?(?!\w)|\d[\d,.]*\s?(%|x|ms|s|hours?|minutes?|days?|weeks?|k|m)(?!\w))", re.IGNORECASE)
# `public_metrics: false` (#787): every digit run and number word, not only a number with a unit.
_WORDS = (
    "zero|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|thirteen|fourteen|fifteen|sixteen|seventeen|eighteen|nineteen"
    "|twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety|hundreds?|thousands?|millions?|billions?|trillions?|dozens?|half"
)
_ANY = rf"\$?[\w.,%+-]*\d[\w.,%+-]*|(?<!no )\b(?:{_WORDS})\b(?!-)"
_ANY_NUM = re.compile(_ANY, re.IGNORECASE)
_UNITS = r"percent|pct|x|times|ms|s|secs?|seconds?|mins?|minutes?|hrs?|hours?|(?:days?|weeks?|months?|years?)(?!\s+over\b)|k|m|bn|dollars?|euros?|pounds?|usd|eur|gbp"
_NUM_RUN = re.compile(
    rf"(?:\b(?:a|an|about|around|nearly|almost|roughly|over|under|some|just)\s+)?(?:{_ANY})(?:\s*%|\s+(?:{_ANY})|\s+(?:{_UNITS})\b)*(?:\s+of\b)?",
    re.IGNORECASE,
)
_PREPS = "to|from|by|at|in|into|over|under|across|of|with|within|between|than|per|around|about|for|after|before|on"
_LEAD = re.compile(rf"^([\s\S]*\S)\s+(?:{_PREPS})\s+(?:(?:a|an|the|about|around|nearly|almost|roughly|over|under|just|some)\s+)*$", re.IGNORECASE)
_DANGLING = re.compile(rf"(?:\s+(?:{_PREPS}|up|and|or|the|a|an))+\s*$", re.IGNORECASE)
_CLAUSE = re.compile(r"(\s*[.;:]\s+|,\s+|\s+[-–—]\s+)")


def _cut_numbers(clause: str) -> str:
    """One clause with no digit or number word: cut at a preposition right before a number, else remove the number and its unit.

    `_LEAD` is greedy (the Rust matcher has no lazy repeat): a cut that ends on a preposition loses it to `_DANGLING`.
    """
    for _ in range(64):
        found = _ANY_NUM.search(clause)
        if not found:
            break
        lead = _LEAD.match(clause[: found.start()])
        cut = lead.group(1) if lead else _NUM_RUN.sub(" ", clause)
        clause = cut if cut != clause else _ANY_NUM.sub(" ", clause)
    clause = re.sub(r"\s+", " ", _ANY_NUM.sub(" ", clause))
    return _DANGLING.sub("", clause).strip()


def _no_numbers(text: str) -> str:
    """`text` with every number gone (`public_metrics: false`): the first clause is cut, a later clause that holds a number is dropped whole."""
    parts = _CLAUSE.split(text)
    out = ""
    for i in range(0, len(parts), 2):
        clause = parts[i]
        if i and _ANY_NUM.search(clause):
            continue
        clause = _cut_numbers(clause)
        if clause:
            out += (parts[i - 1] if out else "") + clause
    return out


def public_metrics() -> bool:
    """False when any installed plugin's policy sets `public_metrics: false`."""
    return plugins.effective_policy().get("public_metrics", True) is not False


def _clean(title: str, repos: set[str], terms: list[str], public_metrics: bool) -> str:
    text = _TICKET.sub("", title)
    head = _PREFIX.match(text)
    verb = VERBS.get(head.group(1).lower(), "") if head else ""
    text = _PREFIX.sub("", text)
    for repo in sorted(repos, key=len, reverse=True):
        if len(repo) >= 3:
            text = re.sub(rf"(?:\b(?:the|a|an)\s+)?\b{re.escape(repo)}\b", "an internal service", text, flags=re.IGNORECASE)
    text = privacy.scrub_public(text, terms)
    if not public_metrics:
        text = _no_numbers(text)
    text = re.sub(r"\s+", " ", text).strip(" .-:")
    if not text:
        return ""
    first, _, rest = text.partition(" ")
    low = first.lower()
    if low in PAST:
        text = f"{PAST[low]} {rest}".strip()
    elif verb and not low.endswith("ed") and low not in {p.lower() for p in PAST.values()}:
        text = f"{verb} {text[0].lower()}{text[1:]}"
    text = text[0].upper() + text[1:]
    return text + "."


def _said(base: str, public_metrics: bool) -> str:
    """The text a bullet is measured against: a bullet that keeps under half of it was gutted by the scrub."""
    said = _PREFIX.sub("", _TICKET.sub("", base))
    return said if public_metrics else _no_numbers(said)


def _rank(item: dict[str, Any]) -> tuple[int, int, str]:
    score = max((TAG_RANK.get(t, 0) for t in item.get("tags", [])), default=0)
    has_number = 1 if _NUM.search(item.get("impact", "") + " " + item.get("title", "")) else 0
    return (-(score + 3 * bool(item.get("impact")) + 2 * has_number), 0, item.get("at", ""))


def _ranked(items: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Best score first; equal scores keep the newest evidence first (the date sort runs first because sort is stable).

    `_rank` keeps its `(score, 0, at)` shape for the rust-18 oracle, so ties sort on its score part only.
    """
    return sorted(sorted(items, key=lambda e: str(e.get("at") or ""), reverse=True), key=lambda e: _rank(e)[:2])


def _role(text: str, terms: list[str], metrics: bool) -> str:
    """The role line keeps the owner's words: scrubbed as public text, never put in past tense."""
    clean = privacy.scrub_public(text.strip(), terms) if text.strip() else ""
    if clean and not metrics:
        clean = _no_numbers(clean)
    return re.sub(r"\s+", " ", clean).strip(" .-:")


def build(role: str = "", max_bullets: int = 6, since: str | None = None) -> dict[str, Any]:
    terms = privacy.sensitive_terms()
    metrics = public_metrics()
    items = [e for e in evidence.load() if not since or (e.get("at") or "") >= since]
    repos = {e.get("repo", "").split("/")[-1] for e in items if e.get("repo")}
    picked: list[str] = []
    seen: set[str] = set()
    for it in _ranked(items):
        if it.get("kind") in ("slack", "zoom"):
            continue  # signals, not results
        base = it.get("title", "")
        if it.get("impact"):
            base = f"{base}: {it['impact']}"
        line = _clean(base, repos, terms, metrics)
        key = line.lower()[:60]
        if len(line) < 12 or key in seen:
            continue
        # A bullet the scrub gutted (mostly links, hosts, ids) reads badly: skip it.
        if len(line) < 0.5 * len(_said(base, metrics)):
            continue
        seen.add(key)
        picked.append(line)
        if len(picked) >= max_bullets:
            break
    tags = sorted({t for e in items for t in e.get("tags", [])}, key=lambda t: -TAG_RANK.get(t, 0))
    focus = ", ".join(t for t in tags[:3]) or "delivery"
    lead = _role(role, terms, metrics)
    focus_line = f"Focused on {focus}."
    polished, route = models.complete(
        "Rewrite as one plain sentence for a LinkedIn Experience section. No names, no codenames, no numbers that are not given: " + focus_line,
        privacy.BUSINESS,
        lambda: focus_line,
    )
    focus_line = _clean(polished, repos, terms, metrics) or focus_line
    intro = f"{lead + '. ' if lead else ''}{focus_line}"
    text = intro + "\n\n" + "\n".join(f"• {b}" for b in picked)
    while len(text) > LIMIT and picked:
        picked.pop()
        text = intro + "\n\n" + "\n".join(f"• {b}" for b in picked)
    public_leaks = [p.pattern[:12] for p in privacy.PUBLIC_PATTERNS[:4] if p.search(text)]
    leaks = privacy.find_leaks(text, terms) + (["ticket-key"] if _TICKET.search(text) else []) + public_leaks
    if leaks:
        raise privacy.PrivacyError(f"LinkedIn block blocked: {len(leaks)} item(s) would be published ({', '.join(leaks)})")
    out = paths.sub("out", "linkedin.md")
    out.write_text(text + "\n", encoding="utf-8")
    events.emit("work.linkedin", status="ok", bullets=len(picked), route=route)
    store.append_jsonl(paths.sub("metrics.jsonl"), [{"metric": "linkedin_bullets", "value": len(picked), "at": calendar.now_utc().isoformat(timespec="seconds")}])
    return {"path": out, "text": text, "bullets": len(picked), "chars": len(text), "public_metrics": metrics, "suspects": privacy.public_suspects(text)}


def path() -> Path:
    return paths.sub("out", "linkedin.md")
