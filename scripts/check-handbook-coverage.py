#!/usr/bin/env python3
"""Gate step `handbook`: the Tech Interview Handbook coverage file matches its source manifest.

Checks (exit 1 on any failure, one line per problem with the fix):
- the coverage file and the manifest pin the same 40-character revision;
- every manifest id appears exactly once in the coverage file, and no other id does;
- every item has url, section, access, decision and reason; the url is the
  manifest's site URL (published pages) or its GitHub URL at the revision;
- access agrees with the manifest: public, unlisted or repo-only;
- an included item names >= 1 consumer skill that exists in skills/, a card
  boundary (public needs a deck in knowledge/cards/, private and none take no
  deck), and a coverage level; covered and partial need evidence: a repo path
  and a regex that matches a line there (a page title is never evidence);
- a reason stays short (<= 160 characters), so no handbook text is pasted in;
- the follow-up import task is named: `follow_up_task` (its id) and
  `follow_up_issue` (its GitHub issue number; tasks live in GitHub issues).

Run with `uv run python scripts/check-handbook-coverage.py`. The check reads the
local manifest and coverage file without re-fetching the upstream revision.
`--gaps` prints the included items that are not covered yet.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
COVERAGE = "knowledge/research/tech-interview-handbook-coverage.yaml"
MANIFEST = "knowledge/research/tech-interview-handbook-manifest.json"
REQUIRED = ("id", "url", "section", "access", "decision", "reason")
ACCESS = {"public", "unlisted", "repo-only"}
CARDS = {"public", "private", "none"}
COVERAGE_LEVELS = {"covered", "partial", "gap"}
MAX_REASON = 160


def expected_access(m: dict) -> str:
    if not m.get("site_url"):
        return "repo-only"
    if m["kind"] == "guide" and not m.get("in_sidebar"):
        return "unlisted"
    return "public"


def evidence_ok(root: Path, path: str, pattern: str) -> bool:
    target = (root / path).resolve()
    if not target.is_relative_to(root.resolve()) or not target.exists() or path.startswith("private"):
        return False
    rx = re.compile(pattern, re.M)
    files = [target] if target.is_file() else sorted(p for p in target.rglob("*") if p.is_file())
    return any(rx.search(f.read_text(encoding="utf-8", errors="replace")) for f in files)


def check(root: Path = ROOT) -> tuple[list[str], dict]:
    problems: list[str] = []
    cov_path, man_path = root / COVERAGE, root / MANIFEST
    for p, fix in ((cov_path, "write it"), (man_path, "run scripts/gen-handbook-manifest.py")):
        if not p.exists():
            problems.append(f"{p.relative_to(root)}: missing (fix: {fix})")
    if problems:
        return problems, {}
    cov = yaml.safe_load(cov_path.read_text(encoding="utf-8")) or {}
    man = json.loads(man_path.read_text(encoding="utf-8"))
    rev = str((cov.get("source") or {}).get("revision", ""))
    if not re.fullmatch(r"[0-9a-f]{40}", rev):
        problems.append(f"{COVERAGE}: source.revision must be a full commit id")
    if rev != man.get("revision"):
        problems.append(f"{COVERAGE}: revision {rev[:12]} differs from the manifest's {str(man.get('revision'))[:12]} (fix: regenerate the manifest at the coverage revision, or update the coverage file)")
    by_id = {m["id"]: m for m in man.get("items") or []}
    if man.get("count") != len(by_id):
        problems.append(f"{MANIFEST}: count {man.get('count')} but {len(by_id)} unique items (fix: rerun scripts/gen-handbook-manifest.py)")
    items = cov.get("items") or []
    seen: dict[str, int] = {}
    for n, it in enumerate(items, 1):
        it = it if isinstance(it, dict) else {}
        iid = str(it.get("id") or f"<item {n}>")
        seen[iid] = seen.get(iid, 0) + 1
        where = f"{COVERAGE} {iid}"
        for key in REQUIRED:
            if not str(it.get(key) or "").strip():
                problems.append(f"{where}: no {key}")
        m = by_id.get(iid)
        if m is None:
            problems.append(f"{where}: not in the manifest (fix: use a manifest id, or regenerate the manifest)")
            continue
        if it.get("url") and it["url"] not in {m.get("site_url"), m.get("github_url")}:
            problems.append(f"{where}: url is not the manifest's site_url or github_url")
        if it.get("access") not in ACCESS:
            problems.append(f"{where}: access must be one of {sorted(ACCESS)}")
        elif it["access"] != expected_access(m):
            problems.append(f"{where}: access {it['access']} but the manifest says {expected_access(m)}")
        if len(str(it.get("reason") or "")) > MAX_REASON:
            problems.append(f"{where}: reason is over {MAX_REASON} characters (fix: summarize in your own words; never paste handbook text)")
        decision = it.get("decision")
        if decision == "exclude":
            continue
        if decision != "include":
            problems.append(f"{where}: decision must be include or exclude")
            continue
        consumers = it.get("consumers") or []
        if not consumers:
            problems.append(f"{where}: an included item needs >= 1 consumer skill")
        for c in consumers:
            if not (root / "skills" / str(c) / "SKILL.md").is_file():
                problems.append(f"{where}: unknown consumer skill {c!r} (fix: name a folder in skills/)")
        cards = it.get("cards")
        if cards not in CARDS:
            problems.append(f"{where}: cards must be one of {sorted(CARDS)}")
        elif cards == "public":
            if not (root / "knowledge" / "cards" / f"{it.get('deck')}.yaml").is_file():
                problems.append(f"{where}: public cards need a deck in knowledge/cards/ (got {it.get('deck')!r})")
        elif it.get("deck"):
            problems.append(f"{where}: {cards} cards take no public deck (private answers stay in private/)")
        level = it.get("coverage")
        if level not in COVERAGE_LEVELS:
            problems.append(f"{where}: coverage must be one of {sorted(COVERAGE_LEVELS)}")
        evidence = it.get("evidence") or []
        if level in {"covered", "partial"} and not evidence:
            problems.append(f"{where}: {level} needs evidence (a repo path and a regex that matches there)")
        if level == "gap" and evidence:
            problems.append(f"{where}: a gap has no evidence (fix: mark it partial, or drop the evidence)")
        for e in evidence:
            e = e if isinstance(e, dict) else {}
            path, pattern = str(e.get("path") or ""), str(e.get("match") or "")
            if pattern in {r"\S", ".", ".*"}:
                problems.append(f"{where}: trivial evidence pattern {pattern!r} (fix: match a specific criterion in {path!r})")
                continue
            try:
                ok = bool(path and pattern) and evidence_ok(root, path, pattern)
            except re.error:
                ok = False
            if not ok:
                problems.append(f"{where}: evidence {path!r} has no line matching {pattern!r}")
    for iid, count in seen.items():
        if count > 1:
            problems.append(f"{COVERAGE} {iid}: listed {count} times (fix: keep one entry)")
    for iid in sorted(set(by_id) - set(seen)):
        problems.append(f"{COVERAGE}: manifest item {iid} has no entry (fix: add it with a decision and a reason)")
    if not re.fullmatch(r"[a-z0-9-]+", str(cov.get("follow_up_task") or "")):
        problems.append(f"{COVERAGE}: follow_up_task must name the import task id (fix: add the task)")
    issue = cov.get("follow_up_issue")
    if not isinstance(issue, int) or isinstance(issue, bool) or issue < 1:
        problems.append(f"{COVERAGE}: follow_up_issue must be the import task's issue number (fix: gh issue create, then write its number)")
    return problems, {"cov": items, "man": by_id}


def main(argv: list[str]) -> int:
    problems, data = check()
    if "--gaps" in argv and data:
        for it in data["cov"]:
            if it.get("decision") == "include" and it.get("coverage") != "covered":
                print(f"{it.get('coverage'):8} {it['id']}  {it.get('url')}")
    for p in problems:
        print(f"FAIL  {p}")
    items = data.get("cov") or []
    inc = [i for i in items if isinstance(i, dict) and i.get("decision") == "include"]
    levels = {lv: sum(1 for i in inc if i.get("coverage") == lv) for lv in ("covered", "partial", "gap")}
    print(f"check-handbook-coverage: {len(data.get('man') or {})} manifest items, {len(items)} entries, {len(inc)} included ({levels['covered']} covered, {levels['partial']} partial, {levels['gap']} gap), {len(problems)} problem(s)")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
