"""rust-20 Python oracle for tutor cards, public decks, and Notion imports.

Every case uses invocation-owned synthetic data and fixed clocks. Reports contain
counts, identities, and numeric scheduling state, never private answer text.
No production route, owner file, or live account is used.
"""

from __future__ import annotations

import importlib.util
import json
import os
import shutil
import sys
import time
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Any

import fsrs

from careerbrew import machine, notion_import, paths, prep, store
from careerbrew.jobs import strategy
from careerbrew.tutor import cards, engine, mistakes, public
from careerbrew.work import evidence

CASES = (
    "depvec-fsrs",
    "fsrs-old-state",
    "cards-and-decks",
    "local-day-stats",
    "public-deck",
    "notion-idempotence",
    "notion-validation-and-partial-writes",
    "providers-and-mistakes",
    # One case per gap from the PR 232 review (issue 295).
    "fsrs-fuzz",
    "public-yaml-order",
    "notion-missing-stage",
    "notion-role-guard",
    "error-hints",
    "new-per-day-int",
    "mistakes-timeout-tip",
    "stats-since-microseconds",
    "explain-queue-order",
)
ROOT = Path(__file__).resolve().parents[2]
FIX = ROOT / "tests" / "fixtures"
BUNDLE = FIX / "rust20-notion-bundle"
T0 = datetime(2026, 10, 19, 9, 0, tzinfo=UTC)
CANARIES = (b"RUST20CANARYPERSON", b"RUST20CANARYEMPLOYER", b"RUST20CANARYANSWER")
EXPLANATION = "\n\n".join(f"{section}\n" + " ".join(["word"] * 40) for section in public.SECTIONS)

# Fixed differential vectors never use random interval fuzzing. Production code is
# unchanged; this replacement has process scope only in the oracle invocation.
# The `fsrs-fuzz` case turns py-fsrs's default fuzzing back on for its own reviews.
_NO_FUZZ = lambda: fsrs.Scheduler(enable_fuzzing=False)  # noqa: E731
cards.Scheduler = _NO_FUZZ
engine.Scheduler = lambda **kwargs: fsrs.Scheduler(enable_fuzzing=False, **kwargs)


def _typed(value: Any) -> Any:
    if value is None or isinstance(value, bool | str):
        return value
    if isinstance(value, int):
        return {"int": str(value)}
    if isinstance(value, float):
        return {"float": repr(value)}
    if isinstance(value, list | tuple):
        return [_typed(item) for item in value]
    if isinstance(value, set):
        return _typed(sorted(value))
    if isinstance(value, dict):
        return {str(key): _typed(value[key]) for key in sorted(value, key=str)}
    if hasattr(value, "isoformat"):
        return value.isoformat()
    return {"type": type(value).__name__}


def _call(cases: list[dict[str, Any]], name: str, fn: Any) -> None:
    try:
        value = fn()
    except Exception as exc:
        value = {"error": type(exc).__name__, "message": str(exc)}
    cases.append({"id": name, "result": _typed(value)})


def _error(fn: Any) -> str:
    try:
        fn()
    except Exception as exc:
        return type(exc).__name__
    return "accepted"


def _failure(fn: Any) -> Any:
    """The error class and its message text (`args[0]`, not a KeyError's repr)."""
    try:
        fn()
    except Exception as exc:
        return {"error": type(exc).__name__, "message": str(exc.args[0]) if exc.args else ""}
    return "accepted"


class Workspace:
    def __init__(self, base: Path, name: str):
        self.base = base / name
        self.root = self.base / "data"
        self.public = self.base / "public"
        self.root.mkdir(parents=True)
        self.root.chmod(0o700)
        self.public.mkdir(parents=True)
        os.environ.update(
            {
                "HOME": str(self.base / "home"),
                "CAREERBREW_HOME": str(self.root),
                "CAREERBREW_KEY_FILE": str(self.base / "keys" / "backup.key"),
                "CAREERBREW_EVENTS": "off",
                "CAREERBREW_ENCRYPT": "on",
                "CAREERBREW_NOW": "2026-10-19T13:00:00+00:00",
                "CAREERBREW_PUBLIC_CARDS": str(self.public),
                "CAREERBREW_TEST_OWNER": "1",
                "TZ": "UTC",
            }
        )
        time.tzset()


def _card(card_id: str, topic: str, number: int = 0) -> dict[str, Any]:
    return {
        "id": card_id,
        "question": f"{topic} question {number}",
        "answer": f"synthetic technical answer {number}",
        "topic": topic,
        "tags": [topic],
    }


def _public_card(question: str = "What is a heap?", **updates: Any) -> dict[str, Any]:
    row = {
        "source_id": public.qhash(question),
        "question": question,
        "answer": "A tree where each parent is ordered before its children.",
        "topic": "computer science",
        "tags": ["heap"],
        "explanation": EXPLANATION,
    }
    row.update(updates)
    return row


def _depvec_fsrs(_base: Path) -> dict[str, Any]:
    # driver.py left the tree (#2248): this runs only from the pinned commit.
    fixture = json.loads((ROOT / "xtask" / "tests" / "fixtures" / "depvec" / "fsrs.json").read_text())
    spec = importlib.util.spec_from_file_location("rust20_depvec_driver", ROOT / "xtask" / "tests" / "fixtures" / "depvec" / "driver.py")
    assert spec and spec.loader
    driver = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(driver)
    results = []
    for vector in fixture["vectors"]:
        try:
            output = {"ok": driver.fsrs_schedule(vector["op"], vector["input"])}
        except Exception:
            output = {"error": True}
        results.append({"id": vector["id"], "output": output})
    return {"set": "fsrs", "results": results, "vector_count": len(results)}


def _fsrs_old_state(_base: Path) -> dict[str, Any]:
    Workspace(_base, "old-state")
    cards.write_deck("test", [_card("c1", "coding")])
    cards.review("c1", "good", at=T0)
    cards.review("c1", "good", at=T0 + timedelta(minutes=10))
    path = paths.sub("tutor", "card-state.json")
    raw = store.read_json(path, {})
    raw["c1"]["card_id"] = 424242
    # Fractional old timestamps exercise lossless datetime read/write as well.
    raw["c1"]["due"] = raw["c1"]["due"].replace("09:10:00+00:00", "09:10:00.123456+00:00")
    store.write_json(path, raw)
    old = cards._states()["c1"].to_dict()
    before = store.read_json(path, {})["c1"]
    row = cards.review("c1", "good", at=T0 + timedelta(days=3))
    new = cards._states()["c1"].to_dict()
    return {"old": old, "old_file": before, "old_roundtrip": old == before, "review": row, "new": new}


def _cards_and_decks(_base: Path) -> dict[str, Any]:
    ws = Workspace(_base, "cards")
    deck = [_card(f"{topic[:2]}{number}", topic, number) for topic in ("coding", "behavioral", "system design") for number in range(2)]
    cards.write_deck("test", deck)
    first = cards.queue(at=T0, new_per_day=4)
    reviewed = [cards.review(row["id"], "good", at=T0) for row in first[:2]]
    remaining = cards.queue(at=T0 + timedelta(minutes=1), new_per_day=4)
    new_ids = [row.card_id for row in cards._states().values()]

    learn_root = ws.root / "learn" / "rust20" / "srs"
    with cards.deck_root(learn_root):
        cards.write_deck("concepts", [_card("learn-c1", "learn")])
        learn_review = cards.review("learn-c1", "good", at=T0)
        learn_ids = sorted(cards.all_cards())
    interview_ids = sorted(cards.all_cards())
    isolation = {
        "learn_ids": learn_ids,
        "interview_ids": interview_ids,
        "learn_review": learn_review,
        "learn_state": (learn_root / "card-state.json").is_file(),
        "interview_has_learn_state": "learn-c1" in cards.scheduled(),
        "learn_has_interview_deck": (learn_root / "decks" / "test.yaml").exists(),
    }

    cards.write_deck("leech", [_card("leech-1", "coding")])
    at = T0
    leech_row: dict[str, Any] = {}
    for _ in range(cards.LEECH_LAPSES):
        cards.review("leech-1", "good", at=at)
        at += timedelta(days=30)
        cards.review("leech-1", "good", at=at)
        at += timedelta(days=60)
        leech_row = cards.review("leech-1", "again", at=at)
        at += timedelta(days=1)
    suspended_absent = "leech-1" not in {row["id"] for row in cards.queue(at=at + timedelta(days=30))}
    cards.unsuspend("leech-1")
    unsuspended_present = "leech-1" in {row["id"] for row in cards.queue(at=at + timedelta(days=30))}
    return {
        "first": [{"id": row["id"], "topic": row["topic"], "mode": row["mode"]} for row in first],
        "reviewed": reviewed,
        "remaining": [row["id"] for row in remaining],
        "new_card_ids_unique": len(new_ids) == len(set(new_ids)),
        "new_card_id_count": len(new_ids),
        "isolation": isolation,
        "leech": leech_row,
        "suspended_absent": suspended_absent,
        "unsuspended_present": unsuspended_present,
        "unknown_rating": _error(lambda: cards.review("co0", "great", at=T0)),
        "unknown_card": _error(lambda: cards.review("missing", "good", at=T0)),
    }


def _local_day_stats(_base: Path) -> dict[str, Any]:
    ws = Workspace(_base, "local-day")
    os.environ["TZ"] = "Etc/GMT+4"
    time.tzset()
    store.write_yaml(ws.root / "settings.yaml", {"timezone": "Etc/UTC"})
    cards.write_deck("test", [_card(f"c{number}", "coding", number) for number in range(5)])
    evening = datetime(2026, 10, 19, 23, 30, tzinfo=UTC)
    first = cards.queue(at=evening, new_per_day=3)
    for row in first:
        cards.review(row["id"], "good", at=evening)
    new_ids = [row.card_id for row in cards._states().values()]
    later = evening + timedelta(hours=1)
    queue_later = cards.queue(at=later, new_per_day=3)
    stats = cards.stats(at=later)
    next_day = cards.stats(at=later + timedelta(days=1))
    return {
        "first_count": len(first),
        "later_modes": [row["mode"] for row in queue_later],
        "later_new": [row["id"] for row in queue_later if row["mode"] == "new"],
        "reviewed_today": stats["reviewed_today"],
        "streak_days": stats["streak_days"],
        "next_day_streak": next_day["streak_days"],
        "new_card_ids_unique": len(new_ids) == len(set(new_ids)),
        "new_card_id_count": len(new_ids),
        "retention_30d": stats["retention_30d"],
        "by_topic": stats["by_topic"],
    }


def _public_deck(_base: Path) -> dict[str, Any]:
    ws = Workspace(_base, "public")
    store.write_yaml(ws.root / "profile.yaml", {"name": "RUST20CANARYPERSON", "employer": "RUST20CANARYEMPLOYER"})
    cards.write_deck(
        "notion",
        [
            {"id": "n1", "question": "What is a heap?", "answer": "private technical answer", "tags": ["Computer Science"]},
            {"id": "n2", "question": "Tell me about a conflict", "answer": "RUST20CANARYANSWER", "tags": ["Behavioural"]},
        ],
    )
    initial = {row["question"]: row for row in public.explain_queue()}
    published = public.publish([_public_card(source_id=public.qhash("what is a HEAP"))])
    owner_cards = sorted(cards.all_cards())
    explanation = cards.queue()[0]["explanation"].startswith("## In plain words")

    personal_question = "Tell me about a conflict"
    skipped = public.publish([{"source_id": public.qhash(personal_question), "skip": True, "reason": "personal"}])
    private_item = next(row for row in public.explain_queue() if row["question"] == personal_question)
    private_result = public.publish([_public_card(personal_question, source_id=public.qhash(personal_question), private=True)])
    private_sealed = paths.sub("tutor", "private-explanations.yaml").read_bytes().startswith(b"CBV1\n")
    private_id = f"me-{public.qhash(personal_question)}"
    rewrite = _public_card(personal_question, private=True, rewrite=private_id, answer="A rewritten synthetic answer.")
    public.publish([rewrite])
    private_after_rewrite = [[card["id"], card["answer"]] for card in public.private_cards()]
    public_ids = [row["id"] for row in public.load()]
    [pub] = public.load()
    public.flag(pub["id"], "the example is wrong")
    flagged = next(row for row in public.explain_queue() if row.get("rewrite") == pub["id"])
    public.publish([_public_card(rewrite=pub["id"])])
    flags_cleared = public.flags() == {}

    before = {path.name: path.read_bytes() for path in ws.public.glob("*.yaml")}
    bad = _public_card("What is a stack?", explanation="## In plain words\ntoo short")
    refused = _error(lambda: public.publish([_public_card("What is a trie?"), bad]))
    after = {path.name: path.read_bytes() for path in ws.public.glob("*.yaml")}
    leaky = _public_card("What is a queue?", explanation=EXPLANATION + "\nAt RUST20CANARYEMPLOYER we did this.")
    leak_refusal = _error(lambda: public.publish([leaky]))
    plugin_root = ws.root / "plugins" / "rust20plug"
    store.write_yaml(plugin_root / "careerbrew-plugin.yaml", {"name": "rust20plug", "version": "0.1.0", "sensitive_terms": "sensitive-terms.txt"})
    store.write_text(plugin_root / "sensitive-terms.txt", "RUST20CANARYPLUGIN\n")
    store.write_json(ws.root / "plugins.lock.json", {"plugins": {"rust20plug": {"origin": "plugin:rust20plug"}}})
    plugin_leaky = _public_card("What is a map?", explanation=EXPLANATION + "\nRUST20CANARYPLUGIN")
    plugin_leak_refusal = _error(lambda: public.publish([plugin_leaky]))
    return {
        "initial_hints": {question: row["hint"] for question, row in initial.items()},
        "published": published,
        "owner_cards": owner_cards,
        "explanation": explanation,
        "skipped": skipped,
        "private_item": private_item,
        "private_result": private_result,
        "private_after_rewrite": private_after_rewrite,
        "private_sealed": private_sealed,
        "public_ids": public_ids,
        "flagged": flagged,
        "flags_cleared": flags_cleared,
        "check": public.check(),
        "partial_write": {"error": refused, "unchanged": before == after},
        "leak_refusal": leak_refusal,
        "plugin_leak_refusal": plugin_leak_refusal,
        "personal_hits": public.personal_hits(leaky),
        "lint": {
            "local_http": public.lint(_public_card(explanation=EXPLANATION + "\n`proxy_pass http://localhost:8080;`", id="kb-local")),
            "remote_http": bool(public.lint(_public_card(explanation=EXPLANATION + " http://evil.test/x", id="kb-remote"))),
        },
        "library_sections": [row["section"] for row in public.library_entries()],
    }


def _seed_non_notion_rows() -> None:
    store.write_jsonl(strategy.applications_path(), [{"company": "User company", "tier": "target", "stage": "applied", "at": "2026-01-01T00:00:00+00:00", "origin": "user"}])
    store.write_jsonl(evidence.evidence_path(), [{"id": "user-1", "kind": "note", "title": "User evidence", "at": "2026-01-01T00:00:00+00:00", "origin": "user"}])
    store.write_yaml(prep.stories_path(), {"stories": [{"id": "user-story", "title": "User story", "origin": "user"}]})


def _notion_idempotence(_base: Path) -> dict[str, Any]:
    ws = Workspace(_base, "notion")
    bundle = ws.root / "imports" / "notion"
    shutil.copytree(BUNDLE, bundle)
    store.write_yaml(ws.root / "profile.yaml", {"name": "Synthetic", "skills": {"python": 4}})
    _seed_non_notion_rows()
    first = notion_import.run(bundle)
    cards.review("notion-f1", "good", at=T0)
    before = {
        "apps": len(store.read_jsonl(strategy.applications_path())),
        "evidence": len(store.read_jsonl(evidence.evidence_path())),
        "stories": len(prep.stories()),
    }
    second = notion_import.run(bundle)
    after = {
        "apps": len(store.read_jsonl(strategy.applications_path())),
        "evidence": len(store.read_jsonl(evidence.evidence_path())),
        "stories": len(prep.stories()),
    }
    origins = {
        "apps": sorted(row["origin"] for row in store.read_jsonl(strategy.applications_path())),
        "evidence": sorted(row["origin"] for row in store.read_jsonl(evidence.evidence_path())),
        "stories": sorted(row["origin"] for row in prep.stories()),
    }
    profile = store.read_yaml(ws.root / "profile.yaml", {})
    return {
        "first": first,
        "second": second,
        "before": before,
        "after": after,
        "origins": origins,
        "check": notion_import.check(bundle),
        "reviewed_today": cards.stats(at=T0)["reviewed_today"],
        "scheduled_kept": "notion-f1" in cards.scheduled(),
        "deck_count": len([row for row in cards.all_cards().values() if row["deck"] == "notion"]),
        "skills": profile["skills"],
        "sealed": all(path.read_bytes().startswith(b"CBV1\n") for path in sorted(bundle.glob("*"))),
        "library_count": len(notion_import.library()),
        "plain": [notion_import.plain("**What is a \\^heap?**"), notion_import.plain("__Why__ `useMemo`?")],
    }


def _write_snapshot(root: Path) -> dict[str, bool]:
    return {
        "library": (root / "library" / "notion" / "index.json").exists(),
        "board": (root / "jobs" / "notion-board.json").exists(),
        "applications": (root / "jobs" / "applications.jsonl").exists(),
        "deck": (root / "tutor" / "decks" / "notion.yaml").exists(),
        "profile": (root / "profile.yaml").exists(),
        "stories": (root / "prep" / "stories.yaml").exists(),
        "evidence": (root / "work" / "evidence.jsonl").exists(),
        "terms": (root / "sensitive-terms.txt").exists(),
    }


def _notion_validation_and_partial_writes(_base: Path) -> dict[str, Any]:
    ws = Workspace(_base, "partial")
    bad = ws.base / "bad"
    shutil.copytree(BUNDLE, bad)
    manifest = json.loads((bad / "manifest.json").read_text())
    manifest["counts"].pop("stories")
    (bad / "manifest.json").write_text(json.dumps(manifest))
    missing_kind = _error(lambda: notion_import.run(bad))
    missing_kind_writes = _write_snapshot(ws.root)

    bundle = ws.base / "bundle"
    shutil.copytree(BUNDLE, bundle)
    real_write_deck = cards.write_deck

    def stop_deck(*_args: Any, **_kwargs: Any) -> int:
        raise RuntimeError("synthetic import stop")

    cards.write_deck = stop_deck
    try:
        partial_error = _error(lambda: notion_import.run(bundle))
    finally:
        cards.write_deck = real_write_deck
    partial = _write_snapshot(ws.root)
    partial["bundle_sealed"] = all(path.read_bytes().startswith(b"CBV1\n") for path in sorted(bundle.glob("*")))
    recovered = notion_import.run(bundle)
    recovered_check = notion_import.check(bundle)
    recovered_counts = {
        "apps": len(store.read_jsonl(strategy.applications_path())),
        "evidence": len(store.read_jsonl(evidence.evidence_path())),
        "stories": len(prep.stories()),
    }

    corporate = Workspace(_base, "corporate")
    machine.set_role("corporate")
    role_error = _error(lambda: notion_import.run(BUNDLE))
    role_writes = _write_snapshot(corporate.root)
    return {
        "missing_kind": missing_kind,
        "missing_kind_writes": missing_kind_writes,
        "partial_error": partial_error,
        "partial": partial,
        "recovered": recovered,
        "recovered_check": recovered_check,
        "recovered_counts": recovered_counts,
        "role_error": role_error,
        "role_writes": role_writes,
    }


def _providers_and_mistakes(_base: Path) -> dict[str, Any]:
    ws = Workspace(_base, "providers")
    if os.environ.get("CAREERBREW_RUST20_EVENT_CONTROL") == "1":
        os.environ["CAREERBREW_EVENTS"] = "on"
    plugin_root = ws.root / "plugins" / "rust20plug"
    store.write_yaml(
        plugin_root / "careerbrew-plugin.yaml",
        {
            "name": "rust20plug",
            "version": "0.1.0",
            "provides": {"knowledge": "knowledge", "rubrics": "rubrics"},
        },
    )
    store.write_yaml(
        plugin_root / "knowledge" / "plugin.yaml",
        {
            "items": [
                {
                    "id": "plugin-rust-1",
                    "topic": "Plugin topic",
                    "round": "skill",
                    "rubric": "plugin-rubric",
                    "teach": "Synthetic plugin lesson",
                    "prompt": "Synthetic plugin prompt",
                }
            ]
        },
    )
    store.write_yaml(
        plugin_root / "rubrics" / "plugin.yaml",
        {"id": "plugin-rubric", "criteria": [{"id": "plugin-criterion", "text": "Synthetic plugin criterion"}]},
    )
    store.write_json(ws.root / "plugins.lock.json", {"plugins": {"rust20plug": {"name": "rust20plug", "origin": "plugin:rust20plug"}}})
    added = engine.add_gap_items(["Rust"])
    repeated = engine.add_gap_items(["Rust"])
    item = engine.items()["gap-rust-1"]
    rubric = engine.rubrics()["skill"]
    criteria = [row["id"] for row in rubric["criteria"]]
    seeded = engine.cards()
    seeded["gap-rust-1"] = fsrs.Card(card_id=424243, due=T0)
    engine._save_cards(seeded)
    row = engine.record("gap-rust-1", criteria, at=T0)
    old_cards = {key: value.to_dict() for key, value in engine.cards().items()}
    attempts = engine.attempts()
    next_review = engine.next_item(["Rust"], at=T0 + timedelta(days=20))
    mastery = engine.mastery(T0).get("Rust")
    readiness = engine.readiness(["Rust"], T0)
    engine.add_gap_items(["Python"])
    second_attempt = engine.record("gap-python-1", criteria[:1], at=T0)
    engine_ids = [row.card_id for row in engine.cards().values()]

    first = mistakes.record("ex-1", "arrays", "wrong-answer", "synthetic wrong answer")
    second = mistakes.record("ex-1", "arrays", "wrong-answer", "synthetic repeated answer")
    exercise = {
        "id": "ex-2",
        "pattern": "trees",
        "pitfalls": {},
        "tests": [{"note": "empty input"}],
    }
    outcome = {"results": [{"ok": False, "i": 0}]}
    found = mistakes.from_exercise(exercise, outcome, {})
    summary = mistakes.summary()
    return {
        "added": added,
        "repeated": repeated,
        "item": item,
        "criteria": criteria,
        "record": row,
        "cards": old_cards,
        "attempt_count": len(attempts),
        "next_review": next_review,
        "mastery": mastery,
        "readiness": readiness,
        "now": engine.now().isoformat(timespec="seconds"),
        "rating_thresholds": [engine.score_to_rating(score).name for score in (0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0)],
        "plugin_item": engine.items()["plugin-rust-1"],
        "plugin_rubric_criteria": [row["id"] for row in engine.rubrics()["plugin-rubric"]["criteria"]],
        "second_attempt_due": second_attempt["due"],
        "engine_card_ids_unique": len(engine_ids) == len(set(engine_ids)),
        "engine_card_id_count": len(engine_ids),
        "mistakes": {
            "first_repeat": first["repeat"],
            "second_repeat": second["repeat"],
            "from_exercise": [row["kind"] for row in found],
            "deck_count": len([row for row in cards.all_cards().values() if row["deck"] == "mistakes"]),
            "summary": summary,
        },
    }


def _three_reviews(card_id: str) -> dict[str, Any]:
    cards.review(card_id, "good", at=T0)
    cards.review(card_id, "good", at=T0 + timedelta(minutes=10))
    return cards.review(card_id, "good", at=T0 + timedelta(days=5))


def _fsrs_fuzz(_base: Path) -> dict[str, Any]:
    """Gap 1: py-fsrs fuzzes a Review interval of 3 days or more."""
    review_at = T0 + timedelta(days=5)
    real_random = fsrs.scheduler.random
    cards.Scheduler = fsrs.Scheduler  # py-fsrs's default: fuzzing on
    try:
        # Real random draws: the dues differ by run, so this workspace is removed after reading.
        scratch = Workspace(_base, "fuzz-random")
        randoms = [_card(f"r{number:02d}", "coding", number) for number in range(32)]
        cards.write_deck("test", randoms)
        days = {(datetime.fromisoformat(_three_reviews(row["id"])["due"]) - review_at).days for row in randoms}
        shutil.rmtree(scratch.base)
        Workspace(_base, "fuzz")
        cards.write_deck("test", [_card(f"f{number}", "coding", number) for number in range(3)])
        exact = {}
        for card_id, draw in (("f0", 0.0), ("f1", 0.5), ("f2", 0.9999999999)):
            fsrs.scheduler.random = lambda draw=draw: draw
            exact[card_id] = _three_reviews(card_id)["due"]
    finally:
        fsrs.scheduler.random = real_random
        cards.Scheduler = _NO_FUZZ
    low, high = ((datetime.fromisoformat(exact[card_id]) - review_at).days for card_id in ("f0", "f2"))
    return {
        "exact_due": exact,
        "range_days": [low, high],
        "random_in_range": all(low <= day <= high for day in days),
        "random_varies": len(days) > 1,
    }


def _public_yaml_order(_base: Path) -> dict[str, Any]:
    """Gap 2: deck files keep insertion key order and fold at 100 columns."""
    ws = Workspace(_base, "public-order")
    answer = " ".join(["word"] * 30)
    published = public.publish([_public_card("What is a heap?", answer=answer, tags=["heap", "tree"])])
    files = {path.name: path.read_text(encoding="utf-8") for path in sorted(ws.public.glob("*.yaml"))}
    return {"published": published, "files": files}


def _notion_missing_stage(_base: Path) -> dict[str, Any]:
    """Gap 3: a job with no stage is listed as the unmapped stage `None`."""
    ws = Workspace(_base, "notion-stage")
    bundle = ws.base / "bundle"
    shutil.copytree(BUNDLE, bundle)
    jobs = json.loads((bundle / "jobs.json").read_text())
    jobs[1].pop("stage")
    (bundle / "jobs.json").write_text(json.dumps(jobs))
    result = notion_import.run(bundle)
    return {"unmapped_stages": result["unmapped_stages"], "applications": result["applications"]}


def _notion_role_guard(_base: Path) -> dict[str, Any]:
    """Gap 4: the corporate refusal names the `jobs` group."""
    corporate = Workspace(_base, "notion-role")
    machine.set_role("corporate")
    refusal = _failure(lambda: notion_import.run(BUNDLE))
    return {"refusal": refusal, "writes": _write_snapshot(corporate.root)}


def _error_hints(_base: Path) -> dict[str, Any]:
    """Gap 5: error messages keep their hints and Python's list repr."""
    Workspace(_base, "hints")
    cards.write_deck("test", [_card("h1", "coding")])
    cards.suspend("h1")
    engine.add_gap_items(["Rust"])
    return {
        "suspended": _failure(lambda: cards.review("h1", "good", at=T0)),
        "unknown_item": _failure(lambda: engine.record("no-such-item", [], at=T0)),
        "unknown_criteria": _failure(lambda: engine.record("gap-rust-1", ["zz-missing", "aa-missing"], at=T0)),
    }


def _new_per_day_int(_base: Path) -> dict[str, Any]:
    """Gap 6: `cards_new_per_day` follows Python's `int()`."""
    ws = Workspace(_base, "new-per-day")
    cards.write_deck("test", [_card(f"n{number:02d}", "coding", number) for number in range(25)])
    values = (("float", 2.9), ("bool", True), ("spaces", " 3 "), ("underscore", "1_0"), ("text", "many"), ("negative", -4), ("null", None))
    out = {}
    for name, value in values:
        store.write_yaml(ws.root / "settings.yaml", {"cards_new_per_day": value})
        out[name] = [cards.stats(at=T0)["new_per_day"], len(cards.queue(at=T0))]
    return out


def _mistakes_timeout_tip(_base: Path) -> dict[str, Any]:
    """Gap 7: a timeout with no error text says `time limit`; an empty tip takes the default."""
    Workspace(_base, "mistakes-timeout")
    exercise = {"id": "ex-t", "pattern": "graphs", "pitfalls": {"timeout": ""}, "tests": []}
    found = mistakes.from_exercise(exercise, {"timeout": True}, {})
    return {"found": [{key: row[key] for key in ("kind", "detail", "tip", "repeat")} for row in found]}


def _stats_since_microseconds(_base: Path) -> dict[str, Any]:
    """Gap 8: the 30-day bound keeps microseconds, so a review in the same second is older."""
    Workspace(_base, "stats-since")
    cards.write_deck("test", [_card("s1", "coding")])
    at = datetime(2026, 11, 18, 9, 0, 0, 500000, tzinfo=UTC)
    cards.review("s1", "good", at=at - timedelta(days=30))
    stats = cards.stats(at=at)
    return {"retention_30d": stats["retention_30d"], "by_topic": stats["by_topic"]}


def _explain_queue_order(_base: Path) -> dict[str, Any]:
    """Gap 9: the first card of a shared question in deck-file order wins the dedupe."""
    Workspace(_base, "queue-order")
    shared = "Shared question?"
    cards.write_deck(
        "mine",
        [
            {"id": "zz-first", "question": shared, "answer": "first synthetic answer", "topic": "zeta topic", "tags": []},
            {"id": "aa-second", "question": shared, "answer": "second synthetic answer", "topic": "alpha topic", "tags": []},
        ],
    )
    return {"queue": public.explain_queue()}


def run_all(selected: str | None = None) -> dict[str, Any]:
    base = Path(os.environ["CAREERBREW_HOME"]) / "rust20-workload"
    base.mkdir(parents=True, exist_ok=True)
    functions = {
        "depvec-fsrs": _depvec_fsrs,
        "fsrs-old-state": _fsrs_old_state,
        "cards-and-decks": _cards_and_decks,
        "local-day-stats": _local_day_stats,
        "public-deck": _public_deck,
        "notion-idempotence": _notion_idempotence,
        "notion-validation-and-partial-writes": _notion_validation_and_partial_writes,
        "providers-and-mistakes": _providers_and_mistakes,
        "fsrs-fuzz": _fsrs_fuzz,
        "public-yaml-order": _public_yaml_order,
        "notion-missing-stage": _notion_missing_stage,
        "notion-role-guard": _notion_role_guard,
        "error-hints": _error_hints,
        "new-per-day-int": _new_per_day_int,
        "mistakes-timeout-tip": _mistakes_timeout_tip,
        "stats-since-microseconds": _stats_since_microseconds,
        "explain-queue-order": _explain_queue_order,
    }
    cases: list[dict[str, Any]] = []
    for name in CASES:
        if selected is None or name == selected:
            _call(cases, name, lambda fn=functions[name]: fn(base))
    return {"text": json.dumps({"cases": cases}, sort_keys=True, separators=(",", ":")) + "\n"}


def main() -> int:
    args = sys.argv[1:]
    if args == ["--all"]:
        selected = None
    elif len(args) == 2 and args[0] == "--case" and args[1] in CASES:
        selected = args[1]
    else:
        return 2
    sys.stdout.write(run_all(selected)["text"])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
