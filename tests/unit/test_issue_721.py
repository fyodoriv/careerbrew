"""Issue #721: the Job hunt choose list and the Command center ranking follow the career-ops reports as they
stand now, and a posting career-ops's liveness check found closed is marked. Synthetic data only."""

import os
from datetime import date

from careerbrew import paths, server, store
from careerbrew.jobs import career_ops, center, strategy

TODAY = date(2026, 12, 7)
OLD, NEW = 1_700_000_000, 1_700_000_600  # two file times ten minutes apart


def _report(home, num: int, company: str, score: str, when: int) -> None:
    f = home / "career-ops" / "reports" / f"{num:03d}-{company.lower().replace(' ', '-')}.md"
    f.write_text(f"# Evaluation: {company} — Staff Engineer\n\n**URL:** https://jobs.example.com/{num}\n**Score:** {score}\n", encoding="utf-8")
    os.utime(f, (when, when))


def _saved_strategy(when: int) -> None:
    strategy.build()
    f = paths.sub("jobs", "strategy.json")
    os.utime(f, (when, when))
    folder = paths.sub("career-ops", "reports")
    for g in [folder, *folder.glob("*.md")]:
        os.utime(g, (OLD - 60, OLD - 60))


def _suggested_ids(plan: dict) -> set[str]:
    return {r["posting_id"] for rows in plan["suggested"].values() for r in rows}


def _liveness(home, rows: list[tuple[str, str, str]]) -> None:
    f = home / "career-ops" / "data" / "liveness-checks.tsv"
    f.parent.mkdir(parents=True, exist_ok=True)
    f.write_text("url\tchecked_at\tresult\n" + "".join(f"{u}\t{t}\t{r}\n" for u, t, r in rows), encoding="utf-8")


def test_a_report_newer_than_the_saved_strategy_is_suggested_with_no_cli_call(job_home):
    _saved_strategy(OLD)
    assert "4" not in _suggested_ids(server.jobs()["strategy"])
    _report(job_home, 4, "Northwind Example", "4.9/5", NEW)
    got = server.jobs()["strategy"]
    assert "4" in _suggested_ids(got), "the new report is choosable from Job hunt the day it is scored"
    assert got["suggested"]["dream"][0]["company"] == "Northwind Example"
    assert "Northwind Example" in [c["company"] for c in center.build(TODAY)["companies"]], "the Command center ranks it too"


def test_a_fresh_saved_strategy_is_read_as_saved(job_home):
    _saved_strategy(NEW)
    saved = store.read_json(paths.sub("jobs", "strategy.json"), {})
    store.write_json(paths.sub("jobs", "strategy.json"), {**saved, "phase": "saved-marker"})
    os.utime(paths.sub("jobs", "strategy.json"), (NEW, NEW))
    assert strategy.current()["phase"] == "saved-marker"


def test_no_saved_strategy_and_no_report_is_no_strategy(home):
    assert strategy.current() == {}
    assert server.jobs()["strategy"] == {}


def test_reading_a_stale_strategy_writes_nothing(job_home):
    _saved_strategy(OLD)
    _report(job_home, 4, "Northwind Example", "4.9/5", NEW)
    before = server.files_version()
    strategy.current()
    server.jobs()
    center.build(TODAY)
    assert server.files_version() == before
    assert os.stat(paths.sub("jobs", "strategy.json")).st_mtime == OLD


def test_an_expired_posting_is_marked_and_never_suggested(job_home):
    strategy.choose("2", "target")
    _saved_strategy(OLD)
    _liveness(
        job_home,
        [
            ("http://JOBS.example.com/example-shop/staff-engineer/?utm_source=x#apply", "2026-12-01T10:00:00+00:00", "expired"),
            ("https://jobs.example.com/synthetic-labs/senior-backend", "2026-12-02T10:00:00+00:00", "expired"),
            ("https://jobs.example.com/acme-example/platform", "2026-12-02T10:00:00+00:00", "active"),
        ],
    )
    plan = server.jobs()["strategy"]
    assert "1" not in _suggested_ids(plan) and "3" in _suggested_ids(plan), "a closed posting loses its rank"
    assert plan["tiers"]["target"][0]["posting_id"] == "2" and plan["tiers"]["target"][0]["expired"] is True, "a chosen closed posting stays, marked"
    rows = center.build(TODAY)["openings"]["rows"]
    assert [(r["id"], r["expired"]) for r in rows] == [("3", False), ("1", True), ("2", True)], "closed postings go last, best score first"
    assert center.build(TODAY)["companies"][0]["expired"] is True
    assert "Synthetic Labs (posting closed)" in strategy.render(plan)


def test_the_newest_liveness_verdict_wins_in_any_order():
    text = "\n".join(
        [
            "url\tchecked_at\tresult",
            "https://jobs.example.com/a\t2026-12-02T10:00:00+00:00\tactive",
            "https://jobs.example.com/a/\t2026-12-01T10:00:00+00:00\texpired",
            "https://jobs.example.com/b\t2026-12-01\texpired",
            "https://jobs.example.com/b?gh_src=1\t2026-12-03T09:00:00\tactive",
            "https://jobs.example.com/c\tnot-a-date\texpired",
            "https://jobs.example.com/d\t2026-12-01\tuncertain",
            "local:jds/e\t2026-12-01\texpired",
            "https://jobs.example.com/f",
        ]
    )
    got = career_ops.parse_liveness(text)
    assert {k: v["result"] for k, v in got.items()} == {"https://jobs.example.com/a": "active", "https://jobs.example.com/b": "active"}


def test_url_key_folds_only_what_never_names_another_posting():
    assert career_ops.url_key("HTTP://Jobs.Example.com./x/?utm_source=a&b=2&a=1#top") == "https://jobs.example.com/x?a=1&b=2"
    assert career_ops.url_key("https://jobs.example.com/x?id=1") != career_ops.url_key("https://jobs.example.com/x?id=2")
    assert career_ops.url_key("N/A") == "" and career_ops.url_key("ftp://jobs.example.com/x") == ""
