"""US-133: a `grow` goal, the words that mark AI engineering work, and the ranking bonus. The report is Rust."""

from __future__ import annotations

from datetime import date

import pytest
import yaml

from careerbrew import cli, goals, paths
from careerbrew.day import planner
from careerbrew.work import focus, growth, priorities

DAY = date(2026, 11, 2)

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
    "Add structured output to the backup CLI",
    "Fix the CLI prompt template",
    "Label answers in the survey export",
    "Add token cost to the payment gateway report",
    "Fix type inference in the compiler",
    "Resize the context window of the desktop app",
    "Save the agent state in the monitoring daemon",
)

AI = (
    ("Write an eval script for the summary feature", "python"),
    ("LLM test cases in Python for the router", "python"),
    ("Add LLM timeouts and retries", "model-calls"),
    ("Return structured output from the LLM classifier", "model-calls"),
    ("Cap each LLM call at ten seconds", "model-calls"),
    ("Move the system prompt into the repo", "context"),
    ("Version the LLM prompt templates", "context"),
    ("Trim the LLM context window for long threads", "context"),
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
    ("Cut the LLM token cost of the summarizer", "production"),
    ("Set up LLM tracing", "production"),
    ("Compare LLMs on the triage cases", "models"),
    ("Try a local LLM for tagging", "models"),
    ("Fine-tune the model on our labels", "models"),
    ("AI system design for the inbox", "system-design"),
    ("Write the AI design doc for drafts", "system-design"),
    ("Integrate OpenAI chat completions", "model-calls"),
    ("Build a chat assistant with GPT", "model-calls"),
    ("Move the summary job to Claude", "model-calls"),
    ("Try Gemini for the ticket digest", "model-calls"),
    ("Put an LLM gateway in front of the services", "model-calls"),
    ("Keep LLM agent state across restarts", "context"),
)

# Titles a reviewer wrote to test the words, as written: at most 1 false match and at least 13 found.
REVIEW_ORDINARY = (
    "Fix GPT partition detection in the disk formatter",
    "Renew TLS for the Bedrock Minecraft server",
    "Add cost per answer to the paid survey dashboard",
    "Rerank catalog categories by gross margin",
    "Fix embeddings of SVGs in the PDF export",
    "Improve model calls in the ORM serializer",
    "Add fallback DNS resolver",
    "Repair upload progress labels",
    "Rotate the runner certificates",
    "Improve keyboard navigation in the calendar",
    "Stop the build agent after logout",
    "Trim request context before audit logging",
    "Check cache eviction metrics",
    "Write migration notes for the invoicing schema",
    "Update the Java runtime on workers",
    "Add a snapshot test to the date picker",
    "Throttle alert notifications by region",
    "Refactor the policy rules table",
    "Fix webhook signature verification for payments",
    "Move images to cold storage",
    "Document the GraphQL pagination limits",
    "Reduce startup time for the worker",
    "Retry failed receipts after a timeout",
    "Improve error messages in the installer",
    "Pin the package manager in the build image",
)

REVIEW_AI = (
    ("Add streaming to Azure AI Foundry responses", "model-calls"),
    ("Wire Cohere into the summarizer", "model-calls"),
    ("Move completion requests to Amazon Nova", "model-calls"),
    ("Enable function calling in the support bot", "agents"),
    ("Evaluate LangGraph for ticket triage", "agents"),
    ("Connect OpenAI to the triage service", "model-calls"),
    ("Run GPT against draft summaries", "model-calls"),
    ("Set up a Claude fallback for the inbox", "model-calls"),
    ("Track Gemini timeouts", "model-calls"),
    ("Ship an MCP server for deployment notes", "agents"),
    ("Benchmark a local LLM for transcript tagging", "models"),
    ("Add vector search for internal docs", "retrieval"),
    ("Record LLM tracing for the categorizer", "production"),
    ("Limit the system prompt for long sessions", "context"),
    ("Keep AI agent memory isolated by user", "context"),
)


def _owner(monkeypatch, *args):
    monkeypatch.setenv("CAREERBREW_TEST_OWNER", "1")
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00")
    assert cli.main(list(args)) == 0


def _grow(monkeypatch):
    _owner(monkeypatch, "goals", "set", "Grow into AI engineering", "--kind", "grow", "--topics", "ai engineering", "--minutes", "30")


# Written without looking at the word lists.
HELD_OUT_ORDINARY = (
    "Migrate the settings page to the new design system",
    "Fix flaky checkout test on Safari",
    "Add retry to the webhook sender",
    "Upgrade React Router to version 7",
    "Split the monolith's billing module",
    "Fix the memory leak in the event listener",
    "Add rate limits to the public API gateway",
    "Write a runbook for the database failover",
    "Tune the search box debounce",
    "Improve prompt text in the delete dialog",
    "Agents page: fix sorting of support agents",
    "Evaluate a new date picker library",
    "Train new hires on the release process",
    "Fix token refresh in the login flow",
    "Add an index to speed up order search",
    "Log latency percentiles for the checkout API",
    "Reduce bundle size of the dashboard",
    "Update the model layer after the schema change",
    "Fix context menu position on small screens",
    "Add tracing to the payments service",
    "Clean up unused feature flags",
    "Move the MCP folder to the archive drive",
    "Set up a sandbox account for the tax form",
    "Review the accessibility audit",
    "Fix the claude-monet theme colours",
)
HELD_OUT_AI = (
    "Build a RAG prototype over the help articles",
    "Write evals for the summary feature",
    "Add an LLM judge to the nightly test run",
    "Reduce hallucinations in the help assistant",
    "Ship an AI assistant for form filling",
    "Add guardrails against prompt injection",
    "Fine-tune a small model for ticket labels",
    "Expose our API through an MCP server",
    "Compare Claude and Gemini for extraction",
    "Cache LLM answers to cut token cost",
    "Add semantic search to the docs site",
    "Build a multi-agent workflow for refunds",
    "Stream chatbot replies in the web app",
    "Create a golden dataset for the classifier prompts",
    "Add tool calling to the copilot",
)


def test_ordinary_engineering_titles_are_not_ai_work():
    assert len(ORDINARY) >= 40
    assert {t: a for t in ORDINARY if (a := growth.area_of({"title": t}))} == {}


def test_ai_engineering_titles_name_their_area():
    assert len(AI) >= 30
    assert {t: growth.area_of({"title": t}) for t, a in AI if growth.area_of({"title": t}) != a} == {}


def test_a_reviewers_titles_are_told_apart():
    assert [t for t in REVIEW_ORDINARY if growth.area_of({"title": t})] == []
    assert {t: got for t, a in REVIEW_AI if (got := growth.area_of({"title": t})) != a} == {}


def test_titles_nobody_tuned_the_words_for_stay_apart():
    assert sum(growth.area_of({"title": t}) is not None for t in HELD_OUT_ORDINARY) <= 1
    assert sum(growth.area_of({"title": t}) is not None for t in HELD_OUT_AI) >= 13


def test_an_ai_tag_wins_over_the_title():
    assert growth.area_of({"title": "Add vector search", "competencies": ["ai-evals"]}) == "evals"
    assert growth.area_of({"title": "Rename a table", "competencies": ["ai-nothing"]}) is None


def test_the_work_areas_are_the_taught_areas():
    work = growth.work_file()
    areas = yaml.safe_load((paths.REPO_ROOT / "knowledge/curricula/ai-engineering/areas.yaml").read_text(encoding="utf-8"))
    assert [a["id"] for a in work["areas"]] == [a["id"] for a in areas["areas"]]


def test_without_a_grow_goal_the_key_only_says_how_to_set_one(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(home / "no-such-program"))  # not run without a goal
    assert growth.summary(show=False) == {"goal": None, "suggest": growth.SUGGEST, "lane": None}


def test_a_missing_native_program_is_said_and_the_day_goes_on(home, monkeypatch, capsys):
    _grow(monkeypatch)
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(home / "no-such-program"))
    assert growth.summary(show=False) == {"error": growth.NO_NATIVE}
    growth.keep("--record-day")
    assert growth.NO_NATIVE in capsys.readouterr().err


def test_only_the_owner_sets_a_grow_goal(home, monkeypatch, capsys):
    monkeypatch.delenv("CAREERBREW_TEST_OWNER", raising=False)
    assert cli.main(["goals", "set", "Grow", "--kind", "grow"]) != 0
    assert "only you set goals" in "".join(capsys.readouterr())
    assert goals.load()["queue"] == []


def test_the_owner_removes_a_goal_by_title_or_id(home, monkeypatch, capsys):
    """The native command is the same: `only_the_owner_removes_a_goal` in crates/cbcli/tests/ai_track.rs."""
    monkeypatch.setattr(cli, "_owner_terminal", lambda: True)
    grow = {"kind": "grow", "title": "Grow at work", "topics": ["ai engineering"]}
    goals.set_queue([grow, {"kind": "custom", "title": "Ship it"}])
    assert cli.main(["goals", "remove", "Unknown"]) == 1
    assert "Your goals: Grow at work; Ship it" in capsys.readouterr().out
    assert cli.main(["goals", "remove", "grow AT work"]) == 0
    assert cli.main(["goals", "remove", goals.load()["queue"][0]["id"]]) == 0
    assert "There is no upcoming goal." in capsys.readouterr().out
    assert goals.load()["queue"] == []


def test_the_target_grows_each_full_month_up_to_the_ceiling():
    ramp = growth.work_file()["ramp"]
    goal = {"set_at": "2026-01-15T09:00:00+00:00"}
    days = (date(2026, 1, 15), date(2026, 2, 14), date(2026, 2, 15), date(2027, 1, 15))
    assert [growth.target(goal, d, ramp) for d in days] == [10, 10, 20, 50]


@pytest.mark.parametrize(("share", "first"), [(0, 10), (17, 27), (25, 35), (45, 50)])
def test_the_target_starts_above_the_share_you_had(home, share, first):
    """The native report uses the same rule: `the_target_starts_above_the_share_you_had` in growth.rs."""
    work = growth.work_file()
    goal = {"set_at": "2026-12-23T18:00:00+00:00"}
    done = {"title": "Synthetic", "status": "done", "done_at": "2026-12-20T12:00:00+00:00"}
    tasks = [{**done, "actual_h": (100 - share) / 5} for _ in range(5)]
    tasks += [{**done, "actual_h": share, "competencies": ["ai-evals"]}] if share else []
    day = date(2026, 12, 23)
    assert growth.target(goal, day, work["ramp"], tasks, work) == first
    assert growth.target(goal, day, work["ramp"], tasks[:4], work) == 10
    assert growth.target({}, day, work["ramp"], tasks, work) == 10


@pytest.mark.parametrize(("role", "driver"), [("corporate", "grow"), ("personal", "promotion")])
def test_a_grow_goal_drives_study_over_promotion_only_on_a_corporate_machine(home, monkeypatch, role, driver):
    home.mkdir(parents=True, exist_ok=True)
    (home / "machine.yaml").write_text(f"role: {role}\n")
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00")
    goals.set_queue([{"kind": "promotion", "title": "Promotion case", "topics": []}, {"kind": "grow", "title": "Grow", "topics": ["ai engineering"]}])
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


def test_a_task_due_soon_stays_above_an_ai_task_of_another_size(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00")
    due = priorities.add("Fix the login redirect", 3, 3, 1.2, [], due="2026-11-03")
    ai = priorities.add("Add vector search to the docs", 3, 3, 1.0, [])
    _grow(monkeypatch)
    ranked = priorities.rank({}, today=DAY)
    assert [(t["id"], t["score"]) for t in ranked] == [(due["id"], 8.22), (ai["id"], 8.21)]
    assert ranked[1]["parts"]["growth_bonus"] == 2.21, "the shown bonus is the one applied"
    why = focus._task_why(ranked[1], {ai["id"]: 2}, 2)
    named = why.split("= (")[1].split(") / sqrt")[0]
    shown = sum(float(word) for word in named.split() if word[0].isdigit())
    assert shown == pytest.approx(ranked[1]["score"]), why


def test_a_due_task_stays_above_when_the_goal_takes_its_ai_tag(home, monkeypatch):
    """Goal off the tagged task scores 7.5 and the other 6; the goal takes the tag, so the tagged one alone would fall to 7.19, under 8.5."""
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00")
    due = priorities.add("Fix the login redirect", 3, 3, 2.56, ["ai-evals"], due="2026-11-03")
    ai = priorities.add("Add vector search to the docs", 3, 3, 1.0, [])
    assert [t["id"] for t in priorities.rank({"ai-evals": 1.0}, today=DAY)] == [due["id"], ai["id"]]
    _grow(monkeypatch)
    assert [(t["id"], t["score"]) for t in priorities.rank({"ai-evals": 1.0}, today=DAY)] == [(due["id"], 7.5), (ai["id"], 7.49)]


def test_the_report_gets_the_planners_order_with_carry_over_first(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00")
    first = priorities.add("Add vector search to the docs", 3, 3, 1.0, [])
    carried = priorities.add("Rename a table", 1, 1, 1.0, [])
    _grow(monkeypatch)
    monkeypatch.setattr(planner, "_carry", lambda _day: {carried["id"]})
    seen: list[list[str]] = []
    monkeypatch.setattr(growth, "native", lambda *_a, **k: seen.append(k["ranked"]) or "{}")
    growth.summary(show=False)
    assert seen == [[carried["id"], first["id"]]]


def test_without_a_goal_an_ai_tag_stays_a_ladder_dimension(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00")
    priorities.add("Rename a table", 3, 3, 1.0, ["ai-evals"])
    assert priorities.rank({"ai-evals": 1.0}, today=DAY)[0]["parts"]["ladder_dims"] == ["ai-evals"]
    _grow(monkeypatch)
    assert "ai-evals" not in priorities.rank({"ai-evals": 1.0}, today=DAY)[0]["parts"]["ladder_dims"]


@pytest.mark.parametrize("stored", [0, 101, "a lot", 20.0])
def test_a_stored_ceiling_out_of_range_is_the_default(home, stored):
    home.mkdir(parents=True, exist_ok=True)
    (home / "settings.yaml").write_text(yaml.safe_dump({"growth_share_max": stored}))
    ramp = growth.work_file()["ramp"]
    assert growth.target({"set_at": "2026-01-15"}, date(2027, 1, 15), ramp) == ramp["max"]


def test_an_evening_task_counts_on_the_local_day(home):
    home.mkdir(parents=True, exist_ok=True)
    (home / "settings.yaml").write_text("timezone: America/Toronto\n")
    done = {"title": "Add vector search", "status": "done", "actual_h": 1.0, "done_at": "2026-11-03T00:30:00+00:00"}
    assert growth.share_now(DAY, [done], growth.work_file()) == 100


@pytest.mark.parametrize("by", ["clock", "owner"])
def test_every_end_of_day_saves_the_counts(home, monkeypatch, by):
    from datetime import datetime

    from careerbrew.workday import end

    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T23:00")
    _grow_queue = [{"kind": "grow", "title": "Grow", "topics": ["ai engineering"]}]
    goals.set_queue(_grow_queue)
    saved: list[str] = []
    monkeypatch.setattr(growth, "keep", saved.append)
    at = datetime.fromisoformat("2026-11-02T23:00").astimezone()
    end.finish(by=by, at=at)
    end.finish(by=by, at=at)  # a second end refreshes the row
    assert saved == ["--record-day", "--record-day"]


def test_editing_the_minutes_keeps_the_day_the_goal_was_set(home, monkeypatch):
    _grow(monkeypatch)
    first = goals.load()["queue"][0]["set_at"]
    monkeypatch.setenv("CAREERBREW_NOW", "2027-01-05T09:00")
    assert cli.main(["goals", "set", "Grow into AI engineering", "--kind", "grow", "--minutes", "45"]) == 0
    assert goals.load()["queue"][0]["set_at"] == first
    goals.set_queue([{"kind": "grow", "title": "Grow into AI engineering", "minutes_per_day": 60}])
    assert goals.load()["queue"][0]["set_at"] == first


@pytest.mark.parametrize("answer", ["null", "[1]", "not json"])
def test_an_answer_that_is_not_a_report_is_an_error(home, monkeypatch, answer):
    _grow(monkeypatch)
    monkeypatch.setattr(growth, "native", lambda *_a, **_k: answer)
    assert growth.summary(show=False) == {"error": growth.NO_NATIVE}
