"""US-133: a `grow` goal, the words that mark AI engineering work, and the growth report."""

from __future__ import annotations

import json
from datetime import date

import pytest

from careerbrew import cli, goals
from careerbrew.work import growth, priorities

DAY = date(2026, 11, 2)
JOB_WORDS = ("interview", "recruiter", "hiring", "résumé", "job search", "job hunt", "job offer", "linkedin", "applicant")

# Made-up titles of ordinary engineering work. Several use a word an AI title uses (agent, model, context,
# safety, evaluation, search) on its own.
ORDINARY = (
    "Fix the user agent header in the crawler",
    "Upgrade the build agent image",
    "Restart the monitoring agent on the old hosts",
    "Rename the data model for invoices",
    "Add a model field to the orders table",
    "Refactor the domain model layer",
    "Pass the request context to the logger",
    "Remove the deprecated context provider",
    "Fix a context deadline in the worker",
    "Run the food safety check form",
    "Improve type safety in the payments module",
    "Thread safety review of the cache",
    "Write the performance evaluation for the team",
    "Vendor evaluation for the new queue",
    "Lazy evaluation in the query builder",
    "Fix the search box focus",
    "Add search filters to the admin page",
    "Speed up the product search index",
    "Binary search bug in pagination",
    "Fix the login redirect",
    "Upgrade Node to the next major version",
    "Add retries to the payment webhook",
    "Set a timeout on the database call",
    "Write the onboarding guide",
    "Migrate the cron jobs to the new scheduler",
    "Reduce cost of the storage buckets",
    "Cut latency of the checkout page",
    "Add tracing to the order service",
    "Dashboard for error rates",
    "Compare two database drivers",
    "Benchmark the JSON parser",
    "Design doc for the export feature",
    "Prompt the user before deleting a project",
    "Fix the shell prompt in the dev container",
    "Rotate the access tokens",
    "Token bucket rate limiter for the API",
    "Fine tune the thread pool size",
    "Evaluate feature flags before render",
    "Label the metrics with the region",
    "Answer the support queue backlog",
    "Tool upgrade: new linter",
    "Embedded video player crashes on resize",
    "Embed the chart in the report email",
    "Store vectors of the map tiles",
    "Loop over the retries with backoff",
)

AI = (
    ("Write an eval script for the summary feature", "python"),
    ("LLM test cases in Python for the router", "python"),
    ("Add LLM timeouts and retries", "model-calls"),
    ("Return structured output from the classifier", "model-calls"),
    ("Cap each LLM call at ten seconds", "model-calls"),
    ("Move the system prompt into the repo", "context"),
    ("Version the prompt templates", "context"),
    ("Trim the context window for long threads", "context"),
    ("Try prompt caching on the docs bot", "context"),
    ("Build a RAG pipeline for the help center", "retrieval"),
    ("Add vector search to the docs", "retrieval"),
    ("Pick an embedding model for tickets", "retrieval"),
    ("Add a reranker to search", "retrieval"),
    ("Semantic search over release notes", "retrieval"),
    ("Grow the eval set to fifty rows", "evals"),
    ("Try LLM-as-judge on refunds", "evals"),
    ("Measure hallucinations in answers", "evals"),
    ("Write golden answers for the bot", "evals"),
    ("Give the triage task to an AI agent", "agents"),
    ("Ship an MCP server for the runbooks", "agents"),
    ("Add a step limit to the agent loop", "agents"),
    ("Tool calling for the deploy assistant", "agents"),
    ("Test prompt injection on the support bot", "safety"),
    ("Add LLM guardrails to replies", "safety"),
    ("Put LLM costs on a dashboard", "production"),
    ("Cut token cost of the summarizer", "production"),
    ("Set up LLM tracing", "production"),
    ("Compare LLMs on the triage cases", "models"),
    ("Try a local LLM for tagging", "models"),
    ("Fine-tune the model on our labels", "models"),
    ("AI system design for the inbox", "system-design"),
    ("Write the AI design doc for drafts", "system-design"),
)


def _owner(monkeypatch, *args):
    monkeypatch.setenv("CAREERBREW_TEST_OWNER", "1")
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00")
    assert cli.main(list(args)) == 0


def _grow(monkeypatch):
    _owner(monkeypatch, "goals", "set", "Grow into AI engineering", "--kind", "grow", "--topics", "ai engineering", "--minutes", "30")


def test_ordinary_engineering_titles_are_not_ai_work():
    assert len(ORDINARY) >= 40
    assert {t: a for t in ORDINARY if (a := growth.area_of({"title": t}))} == {}


def test_ai_engineering_titles_name_their_area():
    assert len(AI) >= 30
    assert {t: growth.area_of({"title": t}) for t, a in AI if growth.area_of({"title": t}) != a} == {}


def test_an_ai_tag_wins_over_the_title():
    assert growth.area_of({"title": "Add vector search", "competencies": ["ai-evals"]}) == "evals"
    assert growth.area_of({"title": "Rename a table", "competencies": ["ai-nothing"]}) is None


def test_the_work_areas_are_the_taught_areas():
    work, areas = growth.curriculum("work.yaml"), growth.curriculum("areas.yaml")
    assert [a["id"] for a in work["areas"]] == [a["id"] for a in areas["areas"]]


def test_without_a_grow_goal_the_report_only_says_how_to_set_one(home):
    assert growth.report(DAY) == {"goal": None, "suggest": growth.SUGGEST, "lane": None}


def test_only_the_owner_sets_a_grow_goal(home, monkeypatch, capsys):
    monkeypatch.delenv("CAREERBREW_TEST_OWNER", raising=False)
    assert cli.main(["goals", "set", "Grow", "--kind", "grow"]) != 0
    assert "only you set goals" in "".join(capsys.readouterr())
    assert goals.load()["queue"] == []


def test_the_report_counts_the_ai_share_and_offers_new_moves(home, monkeypatch):
    _grow(monkeypatch)
    done = priorities.add("Add LLM timeouts and retries", 3, 3, 1.0, [])
    priorities.done(done["id"], 1.0)
    other = priorities.add("Fix the login redirect", 3, 3, 3.0, [])
    priorities.done(other["id"], 3.0)
    ai = priorities.add("Add vector search to the docs", 3, 3, 2.0, [])
    priorities.add("Rename a table", 3, 3, 2.0, [])

    r = growth.report(DAY)

    assert r["share"] == {"now": 25, "now_why": None, "open": 50, "open_why": None, "target": 10}
    assert [(t["id"], t["area"]) for t in r["tasks"]] == [(ai["id"], "retrieval")]
    assert len(r["areas"]) == 10
    assert next(a for a in r["areas"] if a["id"] == "model-calls")["done_tasks"] == 1
    assert [m["area"] for m in r["moves"]] == ["python", "model-calls", "context"]
    priorities.add(r["moves"][0]["move"], 3, 3, 2.0, [])
    assert [m["area"] for m in growth.report(DAY)["moves"]] == ["model-calls", "context", "retrieval"]
    assert "title" not in growth.public(r)["tasks"][0]
    shown = json.dumps(r).lower() + growth.text(r).lower()
    assert [w for w in JOB_WORDS if w in shown] == []
    assert len(growth.text(r).splitlines()) <= 30


def test_the_target_grows_each_full_month_up_to_the_ceiling():
    ramp = growth.curriculum("work.yaml")["ramp"]
    goal = {"set_at": "2026-01-15T09:00:00+00:00"}
    days = (date(2026, 1, 15), date(2026, 2, 14), date(2026, 2, 15), date(2027, 1, 15))
    assert [growth.target(goal, d, ramp) for d in days] == [10, 10, 20, 50]


@pytest.mark.parametrize(("role", "driver"), [("corporate", "grow"), ("personal", "promotion")])
def test_a_grow_goal_drives_study_over_promotion_only_on_a_corporate_machine(home, monkeypatch, role, driver):
    home.mkdir(parents=True, exist_ok=True)
    (home / "machine.yaml").write_text(f"role: {role}\n")
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00")
    goals.set_upcoming({"kind": "promotion", "title": "Promotion case", "topics": []})
    _owner(monkeypatch, "goals", "set", "Grow", "--kind", "grow", "--topics", "ai engineering", "--date", "2027-06-01")
    assert goals.load()["upcoming"]["kind"] == "promotion"
    assert (goals.study_goal(DAY) or {})["kind"] == driver


def test_a_grow_goal_teaches_the_ai_track():
    from careerbrew.tutor import exercises

    focus = goals.focus({"kind": "grow", "topics": ["ai engineering"]})
    assert focus["patterns"] == list(exercises.AI_PATTERNS)
    assert focus["activities"] == ["exercise", "lesson", "cards"]
    assert focus["why"] == "growing at your current job"


def test_an_ai_task_ranks_up_only_with_a_goal_and_never_past_a_due_task(home, monkeypatch):
    from datetime import timedelta

    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00")
    plain = priorities.add("Rename a table", 3, 3, 2.0, [])
    ai = priorities.add("Add vector search to the docs", 3, 3, 2.0, [])
    before = {t["id"]: (t["score"], t["parts"]) for t in priorities.rank({}, today=DAY)}
    _grow(monkeypatch)
    after = {t["id"]: t for t in priorities.rank({}, today=DAY)}
    assert after[plain["id"]]["score"] == before[plain["id"]][0]
    assert after[plain["id"]]["parts"] == before[plain["id"]][1]
    assert after[ai["id"]]["score"] > before[ai["id"]][0]
    assert after[ai["id"]]["parts"]["growth_area"] == "retrieval"
    due = priorities.add("Fix the login redirect", 3, 3, 2.0, [], due=(DAY + timedelta(days=1)).isoformat())
    assert priorities.rank({}, today=DAY)[0]["id"] == due["id"]


def test_one_idea_a_day_waits_in_the_inbox_until_accepted(home, monkeypatch):
    _grow(monkeypatch)
    task = growth.propose(DAY)
    assert task and task["status"] == "proposed" and task["competencies"] == ["ai-python"]
    assert growth.propose(DAY) is None
    assert not priorities.is_open(task)


def test_the_evening_counts_hold_no_titles_and_show_as_four_weeks(home, monkeypatch):
    _grow(monkeypatch)
    done = priorities.add("Add LLM timeouts and retries", 3, 3, 1.0, [])
    priorities.done(done["id"], 1.0)
    growth.record_day(DAY)
    growth.record_day(DAY)
    assert growth.weeks(DAY) == [{"ai_h": 0.0, "hours": 0.0}] * 3 + [{"ai_h": 1.0, "hours": 1.0}]
    from careerbrew import paths, store

    assert store.read_jsonl(paths.sub("growth", "days.jsonl")) == [{"day": "2026-11-02", "ai_h": 1.0, "hours": 1.0, "target": 10}]


def test_the_lane_follows_the_goal(home, monkeypatch):
    _grow(monkeypatch)
    lane = growth.report(DAY)["lane"]
    assert (lane["id"], lane["minutes"], lane["minutes_left"], lane["state"]) == ("ai-lessons", 30, 30, "open")
    goals.set_queue([])
    assert growth.report(DAY)["lane"] is None
