"""US-116: the job-search plan and measure (careerbrew.jobs.search). Synthetic data only."""

import json
from datetime import date
from pathlib import Path

import pytest

from careerbrew import config, events, runs, store, telemetry
from careerbrew.jobs import search, strategy

START = "2026-11-30"


def _apps(*rows: tuple[str, str, str]) -> None:
    store.append_jsonl(strategy.applications_path(), [{"company": c, "tier": "practice", "stage": s, "at": at, "origin": "user"} for c, s, at in rows])


def test_the_plan_is_13_dated_weeks_under_the_cap_and_3x_faster():
    plan = search.build_plan(START)
    assert [w["week"] for w in plan["weeks"]] == list(range(1, 14))
    assert plan["weeks"][0]["from"] == START and plan["weeks"][-1]["to"] == "2027-02-28"
    assert plan["max_week_hours"] <= search.CAP_HOURS_WEEK
    assert plan["total_hours"] <= search.BASELINE_HOURS / search.TARGET_FACTOR
    assert {w["phase"] for w in plan["weeks"]} == {"positioning", "target list", "applications and referrals", "interview loops", "negotiation"}
    assert all(w["outcome"] and all(s["command"].startswith("careerbrew ") for s in w["steps"]) for w in plan["weeks"])
    assert search.plan() == plan, "the plan is saved in the private data folder"


@pytest.mark.parametrize("area", config.JOB_DRILL_AREAS)
def test_first_drill_and_recruiter_practice_fit_every_original_week(area):
    original = search.build_plan(START)
    config.set_value("jobs_weakest_first", area)
    config.set_value("jobs_last_funnel", "40,20,2,1")
    plan = search.build_plan()
    for week, old in zip(plan["weeks"], original["weeks"], strict=True):
        first, stage = week["steps"][:2]
        assert first["do"].startswith(area + " drill") and first["hours"] > 0
        assert stage["do"] == "screen-to-onsite: rehearse a recruiter call" and stage["hours"] > 0
        assert sum(step["hours"] for step in week["steps"]) == old["hours"] == week["hours"]
    assert runs.search_plan(plan).next[0].label.startswith(area + " drill")


@pytest.mark.parametrize(("counts", "stage"), [("20,2,1,1", "applied-to-screen"), ("20,10,8,1", "onsite-to-offer"), ("4,2,1,1", "applied-to-screen"), ("4,0,0,0", "applied-to-screen"), ("0,0,0,0", None), ("4,4,4,4", None)])
def test_funnel_only_targets_one_measured_loss(counts, stage):
    config.set_value("jobs_last_funnel", counts)
    steps = search.build_plan(START)["weeks"][0]["steps"]
    practices = [step for step in steps if ": rehearse" in step["do"]]
    assert [step["do"].split(":")[0] for step in practices] == ([stage] if stage else [])


@pytest.mark.parametrize(("key", "bad"), [("jobs_weakest_first", "coding,coding"), ("jobs_weakest_first", "unknown"), ("jobs_last_funnel", "1,2,0,0"), ("jobs_last_funnel", "1,0,-1,0"), ("jobs_last_funnel", "1,0")])
def test_invalid_practice_settings_do_not_change_the_plan(key, bad):
    with pytest.raises(ValueError):
        config.set_value(key, bad)
    assert config.get(key) == []


def test_comparison_distinguishes_zero_passes_from_no_entries():
    search.start(START)
    config.set_value("jobs_last_funnel", "40,20,2,1")
    _apps(("sample", "screen", "2026-12-01T10:00:00+00:00"))
    comparison = search.funnel_comparison()
    assert comparison["baseline_rates"]["screen-to-onsite"] == 0.1
    assert comparison["current_rates"] == {"applied-to-screen": 1.0, "screen-to-onsite": 0, "onsite-to-offer": None}


def test_hours_add_the_owners_log_and_careerbrews_clocks():
    search.start(START)
    search.log_hours(2, "apply", "2026-12-01")
    search.log_hours(1, "research", "2026-11-29")  # before the start: not this search
    store.append_jsonl(search.tutor._attempts_path(), [{"item": "x", "score": 0.5, "seconds": 1800, "at": "2026-12-02T15:00:00+00:00"}])
    got = search.compute(date(2026, 12, 3))
    assert got["values"]["hours-total"] == 2.5
    assert got["sources"] == {"log": 2.0, "cards": 0.0, "drills": 0.5, "exercises": 0.0, "lessons": 0.0}
    assert got["values"]["drill-score"] == 0.5


@pytest.mark.parametrize(("hours", "kind", "day", "why"), [(0, "apply", None, "between"), (17, "apply", None, "between"), ("nan", "apply", None, "between"), (1, "lunch", None, "kind"), (1, "apply", "2026-02-30", "date")])
def test_a_bad_entry_is_refused_and_records_nothing(hours, kind, day, why):
    with pytest.raises(search.SearchError, match=why):
        search.log_hours(hours, kind, day)
    assert store.read_jsonl(search._hours_path()) == []


def test_the_funnel_counts_companies_and_a_later_stage_counts_the_earlier_ones():
    search.start(START)
    _apps(("a", "applied", "2026-12-01T10:00:00+00:00"), ("a", "onsite", "2026-12-10T10:00:00+00:00"), ("b", "applied", "2026-12-02T10:00:00+00:00"), ("old", "offer", "2026-01-05T10:00:00+00:00"))
    got = search.compute(date(2026, 12, 20))
    assert got["funnel"] == {"applied": 2, "screen": 1, "onsite": 1, "offer": 0}
    assert got["baseline_funnel"]["offer"] == 1, "rows before the start are the last search"
    assert got["values"]["applied-to-screen"] == 0.5 and got["values"]["screen-to-onsite"] == 1.0


def test_with_no_offer_the_primary_numbers_are_lower_bounds_with_no_percent_change():
    search.start(START)
    search.log_hours(3, "apply", "2026-12-01")
    got = search.compute(date(2026, 12, 13))
    assert got["values"]["hours-per-offer"] == 3 and got["values"]["weeks-to-offer"] == 2.0
    assert got["change_pct"]["hours-per-offer"] is None and got["change_pct"]["weeks-to-offer"] is None
    assert got["used_pct"] == {"hours": round(3 / 234 * 100, 1), "weeks": round(2 / 39 * 100, 1)}


def test_an_offer_turns_the_primary_numbers_into_a_percent_change():
    search.start(START)
    search.log_hours(10, "apply", "2026-12-01")
    _apps(("a", "offer", "2026-12-13T10:00:00+00:00"))
    got = search.compute(date(2026, 12, 20))
    assert got["values"]["hours-per-offer"] == 10 and got["values"]["weeks-to-offer"] == 2.0
    assert got["change_pct"]["hours-per-offer"] == round((10 - 234) / 234 * 100, 1)
    assert got["status"] == "offer"


def test_pivot_lines_cross_on_their_preregistered_rules():
    search.start(START)
    search.log_hours(9, "apply", "2026-12-01")
    search.log_hours(9, "apply", "2026-12-08")
    _apps(*[(f"c{i}", "applied", "2026-12-02T10:00:00+00:00") for i in range(10)])
    lines = {x["id"]: x["tripped"] for x in search.compute(date(2027, 4, 20))["lines"]}
    assert lines == {
        "over-cap": True,
        "few-screens": True,
        "no-onsite": True,
        "past-target": True,
        "past-pivot": True,
        "past-target-hours": False,
        "past-pivot-hours": False,
        "low-screen-to-onsite": False,
        "low-onsite-to-offer": False,
        "low-drill-score": False,
        "low-card-retention": False,
    }
    early = {x["id"]: x["tripped"] for x in search.compute(date(2026, 12, 9))["lines"]}
    assert early["over-cap"] is False, "the running week is not a whole week yet"
    assert not any(early.values())


def test_hours_over_the_target_and_the_pivot_trip_their_own_lines():
    """Issue 399: 126.4 h with no offer said "watch", because only weeks were checked."""
    search.start("2026-09-07")
    for i in range(16):
        search.log_hours(7.9, "prep", date.fromordinal(date(2026, 9, 7).toordinal() + 7 * i).isoformat())
    got = search.compute(date(2026, 12, 27))
    lines = {x["id"]: x["tripped"] for x in got["lines"]}
    assert got["values"]["hours-total"] == pytest.approx(126.4)
    assert lines["past-pivot-hours"] is True and lines["past-target-hours"] is True and lines["past-pivot"] is False
    assert got["status"] == "pivot"
    assert any(i.label == "Pivot line crossed: past-pivot-hours" for i in runs_blockers(got))


def test_hours_over_the_target_alone_is_a_watch_not_a_pivot():
    search.start("2026-09-07")
    for i in range(12):
        search.log_hours(7.9, "prep", date.fromordinal(date(2026, 9, 7).toordinal() + 7 * i).isoformat())
    got = search.compute(date(2026, 11, 29))
    lines = {x["id"]: x["tripped"] for x in got["lines"]}
    assert lines["past-target-hours"] is True and lines["past-pivot-hours"] is False
    assert got["status"] == "watch"


def test_an_offer_clears_the_hours_lines():
    search.start("2026-09-07")
    for i in range(10):  # one entry is at most 16 h
        search.log_hours(13, "prep", f"2026-09-{8 + i:02d}")
    _apps(("a", "offer", "2026-09-20T10:00:00+00:00"))
    lines = {x["id"]: x["tripped"] for x in search.compute(date(2026, 9, 27))["lines"]}
    assert lines["past-target-hours"] is False and lines["past-pivot-hours"] is False


def runs_blockers(data):
    from careerbrew import runs

    return runs.search_week(data).blockers


def test_metric_names_are_the_cli_choices_and_unknown_is_refused():
    from careerbrew import actions

    (row,) = [r for r in actions.catalog() if r["name"] == "jobs.metric"]
    assert next(x["choices"] for x in row["args"] if x["name"] == "name") == [*search.METRICS, "funnel"]
    with pytest.raises(search.SearchError):
        search.metric("salary")


def test_the_week_event_leaves_only_counts(monkeypatch, home):
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    search.start(START)
    search.log_hours(1, "apply", "2026-12-01")
    rows = [json.loads(line) for line in events.log_path().read_text().splitlines()]
    sent = [telemetry.to_event(r, "id") for r in rows]
    assert [e["event"] for e in sent if e] == ["search.start", "search.hours"]
    for e in filter(None, sent):
        assert all(isinstance(v, int | float | bool) or k in {"action", "app_version", "os", "arch", "runtime"} for k, v in e["properties"].items())


def test_hours_logged_before_the_search_start_is_set_still_count():
    # Review of #367: with no start set, the search starts at the first logged hour, not today.
    search.log_hours(2, "apply", "2026-11-20")
    got = search.compute(date(2026, 11, 25))
    assert got["started"] == "2026-11-20" and got["set"] is False
    assert got["values"]["hours-total"] == 2.0


@pytest.mark.parametrize("raw", [["not", "a", "dict"], {"baseline_hours": "abc", "cap_hours_week": "nan", "started": 5}, {"started": "not-a-date"}])
def test_an_odd_settings_file_falls_back_to_the_defaults(raw):
    store.write_json(search._settings_path(), raw)
    s = search.settings()
    assert s["started"] is None
    assert (s["baseline_hours"], s["cap_hours_week"]) == (search.BASELINE_HOURS, search.CAP_HOURS_WEEK)


def test_the_weekly_page_shows_the_owners_own_pace_and_cap():
    from careerbrew import runs

    search.start(START, hours_per_week=5)
    page = runs.search_week(search.compute(date(2026, 12, 3)))
    [pace] = [i for i in page.done if i.id == "pace"]
    assert "(plan 5, cap 8)" in pace.label


# ---------- income-per-hour: yearly pay / (hours a week x working weeks) ----------


def _prefs(raw) -> None:
    store.write_yaml(search._preferences_path(), raw)


def test_income_per_hour_divides_yearly_pay_by_yearly_hours():
    _prefs({"current_pay_cad_year": 96000, "current_hours_week": 40})
    value, data = search.metric("income-per-hour")
    assert value == 50.0, "96000 / (40 h x 48 weeks)"
    assert data["change_pct"] == {} and data["baseline"] is None


def test_income_metric_reports_the_configured_bets_activation_and_lines(capsys, monkeypatch):
    from careerbrew import cli, indie

    _prefs({"current_pay_cad_year": 48, "current_hours_week": 1})
    indie._save({"careerbrew": {"state": "active", "measure": "uv run careerbrew jobs metric income-per-hour", "success": 1.05, "pivot": 1.0}})
    indie.measure("careerbrew", 0.8, baseline=True)
    started = indie.readings("careerbrew")[0]["at"][:10]
    indie.measure("careerbrew", 0.95)

    assert cli.main(["jobs", "metric", "income-per-hour", "--json"]) == 0
    result = json.loads(capsys.readouterr().out)
    assert (result["baseline"], result["target"], result["pivot"]) == (0.8, 1.05, 1.0)
    assert (result["started"], result["change_pct"]) == (started, 25.0)

    monkeypatch.setattr(cli, "may_show_business", lambda: False)
    assert cli.main(["indie", "bet", "careerbrew"]) == 0
    assert "success: 1.05, pivot: 1.0" in capsys.readouterr().out

    indie.set_bet("careerbrew", measure="careerbrew jobs metric hours-total")
    assert cli.main(["jobs", "metric", "income-per-hour", "--json"]) == 0
    result = json.loads(capsys.readouterr().out)
    assert all(result[field] is None for field in ("target", "pivot", "baseline", "started", "change_pct"))


def test_income_per_hour_takes_the_midpoint_of_a_pay_pair_and_the_owners_weeks():
    _prefs({"current_pay_cad_year": [80000, 120000], "current_hours_week": 50, "working_weeks_year": 50})
    assert search.metric("income-per-hour")[0] == 40.0, "100000 / (50 h x 50 weeks)"


def test_income_per_hour_with_no_preferences_file_is_a_clear_error():
    with pytest.raises(search.SearchError, match="no jobs/preferences-2027.yaml"):
        search.metric("income-per-hour")


@pytest.mark.parametrize(
    ("raw", "why"),
    [
        ({"current_pay_cad_year": "lots", "current_hours_week": 40}, "current_pay_cad_year must be a number"),
        ({"current_pay_cad_year": [1, 2, 3], "current_hours_week": 40}, r"a number or a \[low, high\] pair"),
        ({"current_pay_cad_year": [120000, 80000], "current_hours_week": 40}, "low end is above"),
        ({"current_pay_cad_year": True, "current_hours_week": 40}, "current_pay_cad_year must be a number"),
        ({"current_pay_cad_year": 90000, "current_hours_week": "nan"}, "current_hours_week must be between"),
        ({"current_pay_cad_year": 90000}, "current_hours_week is missing"),
        (["not", "a", "mapping"], "must hold keys and values"),
    ],
)
def test_income_per_hour_refuses_a_malformed_value_and_never_echoes_it(raw, why):
    _prefs(raw)
    with pytest.raises(search.SearchError, match=why) as err:
        search.metric("income-per-hour")
    assert "90000" not in str(err.value) and "120000" not in str(err.value)


@pytest.mark.parametrize("hours", [0, 0.5, 0.99])
def test_income_per_hour_with_under_one_hour_a_week_is_refused(hours):
    _prefs({"current_pay_cad_year": 90000, "current_hours_week": hours})
    with pytest.raises(search.SearchError, match="current_hours_week is below 1"):
        search.metric("income-per-hour")


def test_income_per_hour_at_exactly_one_hour_a_week_is_a_number():
    _prefs({"current_pay_cad_year": 48000, "current_hours_week": 1})
    assert search.metric("income-per-hour")[0] == 1000.0, "48000 / (1 h x 48 weeks)"


@pytest.mark.parametrize("pay", [0, [0, 0]])
def test_income_per_hour_with_zero_pay_is_refused(pay):
    _prefs({"current_pay_cad_year": pay, "current_hours_week": 40})
    with pytest.raises(search.SearchError, match="current_pay_cad_year is 0"):
        search.metric("income-per-hour")


def test_income_per_hour_with_a_negative_pay_is_refused():
    _prefs({"current_pay_cad_year": -1, "current_hours_week": 40})
    with pytest.raises(search.SearchError, match="current_pay_cad_year must be between"):
        search.metric("income-per-hour")


def test_income_per_hour_with_an_empty_preferences_file_says_it_is_empty():
    store.write_text(search._preferences_path(), "")
    with pytest.raises(search.SearchError, match="preferences-2027.yaml is empty"):
        search.metric("income-per-hour")


def test_income_per_hour_from_the_cli_ends_with_the_number(capsys):
    from careerbrew import cli

    _prefs({"current_pay_cad_year": [90000, 110000], "current_hours_week": 40})
    assert cli.main(["jobs", "metric", "income-per-hour"]) == 0
    assert capsys.readouterr().out.strip().splitlines()[-1] == "52.08", "100000 / 1920 h, rounded to cents"


@pytest.mark.parametrize(("ratio", "expected"), [(12345.67, "12345.67"), (5_000_000, "5000000.00")])
def test_income_per_hour_cli_preserves_cents(ratio, expected, capsys):
    from careerbrew import cli

    _prefs({"current_pay_cad_year": ratio, "current_hours_week": 1, "working_weeks_year": 1})
    assert cli.main(["jobs", "metric", "income-per-hour"]) == 0
    assert capsys.readouterr().out.splitlines()[-1] == expected


def test_income_per_hour_refuses_invalid_preferences_yaml():
    store.write_text(search._preferences_path(), "synthetic-marker: [")
    with pytest.raises(search.SearchError) as err:
        search.income_per_hour()
    assert str(err.value) == "income-per-hour: jobs/preferences-2027.yaml is not valid YAML"


# ---------- issue 534: the hours and weeks target comes from the saved job-switch plan ----------


def _switch_plan(weeks: int, hours: object, day: str = "2026-11-30") -> None:
    from careerbrew import paths

    folder = paths.data_root() / "out" / "reports"
    folder.mkdir(parents=True, exist_ok=True)
    rows = [{"week": n, "date": date.fromordinal(date.fromisoformat(START).toordinal() + 7 * (n - 1)).isoformat(), "stage": "Study", "hours": hours} for n in range(1, weeks + 1)]
    (folder / f"job-switch-{day}.json").write_text(json.dumps({"version": 1, "companies": [], "weeks": rows}), encoding="utf-8")


def test_a_saved_plan_of_24_weeks_at_5_hours_sets_the_target_in_the_metric_json(capsys):
    from careerbrew import cli

    search.start(START)
    _switch_plan(24, 5)
    assert cli.main(["jobs", "metric", "hours-per-offer", "--json"]) == 0
    got = json.loads(capsys.readouterr().out)["baseline"]
    assert (got["target_hours"], got["target_weeks"], got["target_source"]) == (120, 24, "plan")
    assert (got["pivot_hours"], got["pivot_weeks"]) == (120, 24), "the pivot never sits before the saved plan's target (issue 763)"


def test_exercises_and_lessons_count_as_hours_once():
    from careerbrew import teacher
    from careerbrew.tutor import exercises

    search.start(START)
    at = "2026-12-02T15:00:00+00:00"
    store.append_jsonl(exercises._attempts_path(), [{"exercise": "x", "at": at, "seconds": 3600, "correct": True}])
    # The teach log repeats the exercise and the card. Only its lesson is new time.
    store.append_jsonl(teacher._log_path(), [{"at": at, "kind": k, "outcome": "done", "seconds": s, "ref": "x"} for k, s in (("lesson", 1800), ("exercise", 3600), ("card", 60), ("approve", 900))])
    got = search.compute(date(2026, 12, 3))
    assert got["sources"] == {"log": 0, "cards": 0, "drills": 0, "exercises": 1.0, "lessons": 0.5}
    assert got["values"]["hours-week"] == got["values"]["hours-total"] == 1.5


def test_the_weekly_target_is_the_saved_plans_hours_for_that_week():
    """A plan that grows from 5 to 8 hours: the target follows it, and the weekly limit stays the owner's."""
    from careerbrew import paths
    from careerbrew.jobs import center

    search.start(START, hours_per_week=8)
    _switch_plan(4, 5)
    page = paths.data_root() / "out" / "reports" / "job-switch-2026-11-30.json"
    saved = json.loads(page.read_text(encoding="utf-8"))
    for week in saved["weeks"][2:]:
        week["hours"] = 8
    page.write_text(json.dumps(saved), encoding="utf-8")
    first = date.fromisoformat(START)
    for days, hours in ((-3, 5), (0, 5), (13, 5), (14, 8), (60, 8)):
        got = search.compute(date.fromordinal(first.toordinal() + days))
        assert (got["comparisons"]["hours-week"]["target"], got["pace"]["plan"]) == (hours, hours), f"day {days}"
        assert got["comparisons"]["hours-week"]["pivot"] == 8
    assert [p for p in center.build(first)["switch"]["plan_problems"] if "over your limit" in p] == []
    saved["weeks"][0]["hours"] = 10
    page.write_text(json.dumps(saved), encoding="utf-8")
    assert search.compute(first)["comparisons"]["hours-week"]["target"] == 8, "a target never passes the weekly limit"
    assert [p for p in center.build(first)["switch"]["plan_problems"] if "over your limit" in p], "Command center names the week instead"


def test_with_no_saved_plan_the_target_stays_3x_the_baseline(capsys):
    from careerbrew import cli

    search.start(START)
    assert cli.main(["jobs", "metric", "hours-per-offer", "--json"]) == 0
    got = json.loads(capsys.readouterr().out)["baseline"]
    assert (got["target_hours"], got["target_weeks"], got["target_source"]) == (78, 13, "factor")


def test_a_plan_week_with_no_hours_keeps_the_3x_target():
    search.start(START)
    _switch_plan(24, None)
    b = search.compute(date(2026, 12, 3))["baseline"]
    assert (b["target_hours"], b["target_weeks"], b["target_source"]) == (78, 13, "factor")


def test_the_week_page_and_the_target_lines_use_the_saved_plans_target():
    from careerbrew import runs

    search.start(START)
    _switch_plan(24, 5)
    search.log_hours(16, "prep", "2026-12-01")
    got = search.compute(date(2027, 3, 8))  # week 15: past the 3x week 13, inside the plan's 24 weeks
    lines = {x["id"]: x for x in got["lines"]}
    assert lines["past-target"]["tripped"] is False and lines["past-target"]["from_week"] == 25
    assert lines["past-target"]["rule"] == "past week 24 with no offer: the saved plan's target is missed"
    assert lines["past-target-hours"]["rule"] == "over 120 h with no offer: the saved plan's hours target is missed"
    page = runs.search_week(got)
    [hours] = [i for i in page.done if i.id == "hours"]
    [weeks] = [i for i in page.done if i.id == "weeks"]
    assert "target 120 from the saved plan" in hours.label and "target 24 from the saved plan" in weeks.label
    assert center_target_total() == 120, "the command center shows the same target"


def center_target_total():
    from careerbrew.jobs import center

    return center.build(date(2027, 3, 8))["hours"]["target_total"]


def test_a_saved_plan_longer_than_the_pivot_never_reports_pivot_before_its_target():
    """Issue 763: at week 22 of a 24-week plan with no offer, the candidate is still on the plan."""
    search.start(START)
    _switch_plan(24, 5)
    search.log_hours(4, "prep", "2026-12-01")
    got = search.compute(date(2027, 4, 26))  # week 22: past the 19.5-week 2x pivot, inside the 24-week plan
    assert (got["baseline"]["target_weeks"], got["baseline"]["pivot_weeks"]) == (24.0, 24.0)
    assert (got["baseline"]["target_hours"], got["baseline"]["pivot_hours"]) == (120, 120)
    assert got["comparisons"]["weeks-to-offer"]["pivot"] == 24.0
    assert got["comparisons"]["hours-per-offer"]["pivot"] == 120
    lines = {x["id"]: x for x in got["lines"]}
    assert lines["past-pivot"]["tripped"] is False and lines["past-target"]["tripped"] is False
    assert lines["past-pivot-hours"]["tripped"] is False
    assert got["status"] != "pivot"
    page = runs.search_week(got)
    [weeks] = [i for i in page.done if i.id == "weeks"]
    assert "target 24 from the saved plan, pivot over 24" in weeks.label

    past = search.compute(date(2027, 5, 17))  # the day after the plan's 24th week
    past_lines = {x["id"]: x for x in past["lines"]}
    assert past_lines["past-pivot"]["tripped"] is True and past_lines["past-target"]["tripped"] is True
    assert past_lines["past-pivot"]["rule"] == "past week 24 with no offer: past the saved plan's pivot, pivot the approach"
    assert past["status"] == "pivot"


def test_a_34_week_study_first_plan_at_3_hours_moves_only_the_week_pivot():
    """Issue 763 evidence: 34 x 3 h from 2026-07-20 at 2026-12-13 (week 21)."""
    search.start("2026-07-20")
    _switch_plan(34, 3, day="2026-07-20")
    got = search.compute(date(2026, 12, 13))
    assert got["weeks_elapsed"] > 19.5
    assert (got["baseline"]["target_weeks"], got["baseline"]["pivot_weeks"]) == (34.0, 34.0)
    assert (got["baseline"]["target_hours"], got["baseline"]["pivot_hours"]) == (102, 117)
    lines = {x["id"]: x for x in got["lines"]}
    assert lines["past-pivot"]["tripped"] is False and got["status"] != "pivot"

    for i in range(8):
        search.log_hours(15, "prep", date.fromordinal(date(2026, 12, 13).toordinal() + i).isoformat())
    over = search.compute(date(2026, 12, 21))
    assert over["values"]["hours-total"] == 120 and over["values"]["weeks-to-offer"] < 34
    assert {x["id"]: x["tripped"] for x in over["lines"]}["past-pivot-hours"] is True
    assert over["status"] == "pivot"


def test_a_short_plan_keeps_the_2x_baseline_pivot():
    search.start(START)
    _switch_plan(12, 5)
    got = search.compute(date(2027, 4, 26))  # week 22: past the 12-week plan and the 19.5-week pivot
    assert (got["baseline"]["target_weeks"], got["baseline"]["pivot_weeks"]) == (12.0, 19.5)
    assert (got["baseline"]["target_hours"], got["baseline"]["pivot_hours"]) == (60, 117)
    lines = {x["id"]: x for x in got["lines"]}
    assert lines["past-pivot"]["from_week"] == 20
    assert lines["past-pivot"]["rule"] == "past week 19.5 with no offer: under 2x better, pivot the approach"
    assert lines["past-pivot"]["tripped"] is True and got["status"] == "pivot"


def test_a_plan_pivot_counts_from_the_plans_first_week_when_it_starts_later():
    """Issue 763 + 765: a 20-week plan starting 3 weeks after the search start pivots when the plan ends, not at search week 21."""
    search.start("2026-12-14")
    _switch_plan(20, 6, day="2026-12-20")
    from careerbrew import paths

    page = paths.data_root() / "out" / "reports" / "job-switch-2026-12-20.json"
    body = json.loads(page.read_text(encoding="utf-8"))
    for i, w in enumerate(body["weeks"]):
        w["date"] = date.fromordinal(date(2027, 1, 4).toordinal() + 7 * i).isoformat()
    page.write_text(json.dumps(body), encoding="utf-8")
    got = search.compute(date(2027, 5, 3))  # search week 21, plan week 18
    line = {x["id"]: x for x in got["lines"]}["past-pivot"]
    assert got["baseline"]["pivot_weeks"] == 20.0
    assert line["tripped"] is False and got["status"] != "pivot"
    assert line["from_week"] == 24
    ended = search.compute(date(2027, 5, 24))
    assert {x["id"]: x["tripped"] for x in ended["lines"]}["past-pivot"] is True and ended["status"] == "pivot"


def test_weekly_hours_wait_for_seven_search_days():
    search.start(START)
    search.log_hours(6, "prep", START)
    assert search.compute(date(2026, 12, 1))["change_pct"]["hours-week"] is None
    assert search.compute(date(2026, 12, 6))["change_pct"]["hours-week"] == 0.0


def test_week_one_command_serves_the_staff_worked_example(capsys):
    import shlex

    from careerbrew import cli

    steps = search.build_plan(START)["weeks"][0]["steps"]
    command = next(s["command"] for s in steps if "worked example" in s["do"])
    assert cli.main(shlex.split(command)[1:]) == 0
    output = capsys.readouterr().out
    assert "sd-staff-feed-1-worked" in output and "Lesson: Worked example" in output


@pytest.mark.parametrize(
    ("name", "expected_line"),
    [
        ("hours-total", "past-pivot-hours"),
        ("hours-per-offer", "past-pivot-hours"),
        ("weeks-to-offer", "past-pivot"),
        ("hours-week", "over-cap"),
        ("applied-to-screen", "few-screens"),
        ("screen-to-onsite", "low-screen-to-onsite"),
        ("onsite-to-offer", "low-onsite-to-offer"),
        ("drill-score", "low-drill-score"),
        ("card-retention", "low-card-retention"),
    ],
)
def test_week_six_reports_each_comparison_and_its_crossed_line(name, expected_line, monkeypatch, capsys):
    from careerbrew import cli

    monkeypatch.setenv("CAREERBREW_NOW", "2027-01-08T12:00:00+00:00")
    assert cli.main(["jobs", "search-start", "--date", START, "--baseline-hours", "24", "--baseline-weeks", "10", "--baseline-funnel", "40,20,8,2"]) == 0
    capsys.readouterr()
    for day in ("2026-12-01", "2026-12-08", "2027-01-08"):
        search.log_hours(9, "prep", day)
    _apps(*[(f"c{i}", "onsite" if i == 0 else "screen" if i < 5 else "applied", "2026-12-10T12:00:00Z") for i in range(30)])
    card = search.cards.add("Synthetic question", "Synthetic answer", ["practice"])["id"]
    for day, score, rating in [("2026-11-28", 0.75, "good"), ("2027-01-07", 0.0, "again")]:
        store.append_jsonl(search.tutor._attempts_path(), [{"at": f"{day}T12:00:00Z", "score": score}])
        store.append_jsonl(search.cards._reviews_path(), [{"at": f"{day}T12:00:00Z", "card": card, "rating": rating}])
    assert cli.main(["jobs", "week", "--json"]) == 0
    got = json.loads(capsys.readouterr().out)
    assert len(got["weeks"]) == 6 and set(got["comparisons"]) == set(got["values"])
    comparison = got["comparisons"][name]
    assert comparison["line"] == expected_line
    assert expected_line in {row["id"] for row in got["lines"] if row["tripped"]}
    assert all(isinstance(comparison[field], int | float) for field in ("baseline", "target", "pivot"))
    baselines = {"applied-to-screen": 0.5, "screen-to-onsite": 0.4, "onsite-to-offer": 0.25, "drill-score": 0.75, "card-retention": 1.0}
    if name in baselines:
        assert comparison["baseline"] == baselines[name]


@pytest.mark.parametrize("bad", ["2,3,1,0", "3,2,1,-1", "3,2", "4,x,1,0", ""])
def test_invalid_aggregate_funnel_leaves_the_saved_search_intact(bad):
    search.start(START, baseline_funnel="4,2,1,0")
    assert search.start(baseline_funnel="4,2,1,0")["started"] == START
    original = search.settings()
    # A past date, so #563's future-start refusal does not answer first.
    with pytest.raises(search.SearchError, match="baseline funnel"):
        search.start("2026-12-01", baseline_funnel=bad)
    assert search.settings() == original
    assert search.start(START)["baseline_funnel"] == original["baseline_funnel"]


def test_missing_ratio_observations_never_trip_a_line():
    search.start(START, baseline_funnel="0,0,0,0")
    got = search.compute(date(2027, 1, 8))
    crossed = {line["id"] for line in got["lines"] if line["tripped"]}
    for name in search.RATIO_LIMITS:
        assert got["comparisons"][name]["baseline"] is None
        assert got["comparisons"][name]["line"] not in crossed


def test_a_stage_logged_late_counts_in_the_week_it_happened(monkeypatch):
    """Issue 722: a Thursday screen logged the next Monday stays in its own week, so `few-screens` sees it."""
    from zoneinfo import ZoneInfo

    from careerbrew import calendar

    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00:00+14:00")  # Monday of week 2
    monkeypatch.setattr(calendar, "local_tz", lambda: ZoneInfo("Pacific/Kiritimati"))  # a far zone: the day must survive UTC
    search.start(START)
    strategy.log_application("a", "practice", "applied", "2026-12-01")
    strategy.log_application("a", "practice", "screen", "2026-12-03")  # 4 days ago
    strategy.log_application("b", "practice", "applied")  # no date: today
    got = search.compute(date(2026, 12, 7))
    assert [(w["applied"], w["screen"]) for w in got["weeks"]] == [(1, 1), (1, 0)]
    rows = store.read_jsonl(strategy.applications_path())
    assert rows[1]["at"] == "2026-12-02T22:00:00+00:00", "local noon of the day, stored in UTC"
    assert rows[2]["at"] == "2026-12-06T19:00:00+00:00", "no date keeps the current stamp"


def test_a_stage_logged_with_todays_date_keeps_the_current_stamp(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:30:00+00:00")
    strategy.log_application("a", "practice", "applied", "2026-12-07")
    assert store.read_jsonl(strategy.applications_path())[0]["at"] == "2026-12-07T09:30:00+00:00"


@pytest.mark.parametrize(("day", "why"), [("2026-12-08", "in the future"), ("2026-02-30", "not a date"), ("next week", "not a date")])
def test_a_future_or_bad_stage_date_is_refused_and_records_nothing(monkeypatch, day, why):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00:00+00:00")
    with pytest.raises(ValueError, match=why):
        strategy.log_application("a", "practice", "screen", day)
    assert store.read_jsonl(strategy.applications_path()) == []


def test_jobs_plan_uses_the_saved_strategy_schedule(capsys):
    from datetime import timedelta

    from careerbrew import cli, paths

    search.start(START)
    first = date(2027, 1, 4)
    weeks = [{"week": i + 1, "date": (first + timedelta(weeks=i)).isoformat(), "hours": 4 if i < 8 else 3, "stage": "private-stage-canary"} for i in range(34)]
    weeks[0]["stage"] = "Foundations"
    weeks[13]["stage"] = "Applications"
    store.write_json(paths.sub("out", "reports", "job-switch-2026-12-01.json"), {"version": 1, "companies": [], "weeks": weeks})
    assert cli.main(["jobs", "plan", "--json"]) == 0
    out = capsys.readouterr().out
    got = json.loads(out)
    assert (len(got["weeks"]), got["total_hours"]) == (34, 110)
    assert [(w["from"], w["hours"]) for w in got["weeks"]] == [(w["date"], w["hours"]) for w in weeks]
    assert "private-stage-canary" not in out
    assert got["weeks"][0]["phase"] == "foundations"
    [wave] = [w for w in got["weeks"] if w["phase"] == "applications"]
    assert wave["from"] == "2027-04-05"
    assert all(not w["steps"] for w in got["weeks"])


def test_unlogged_weeks_are_never_reported_as_done():
    from careerbrew import runs

    page = runs.search_plan(search.build_plan(START))
    assert not any(item.id.startswith("week-") for item in page.done)
    [schedule] = page.tables
    assert len(schedule.rows) == 13


def test_week_report_distinguishes_recorded_activity_from_completion():
    from careerbrew import runs

    search.start(START)
    search.log_hours(1.5, "prep", "2026-12-07")
    page = runs.search_week(search.compute(date(2026, 12, 13)))
    assert not any(item.id.startswith("week-") for item in page.done)
    [activity] = page.tables
    assert [float(row[2]) for row in activity.rows] == [0, 1.5]


@pytest.mark.parametrize("prefs", [{}, {"current_pay_cad_year": [90000, 110000], "current_hours_week": 40}, {"notice_weeks": 3}])
def test_preferences_without_a_strategy_explain_how_to_create_a_plan(prefs):
    _prefs(prefs)
    with pytest.raises(search.SearchError) as error:
        search.build_plan()
    message = str(error.value)
    assert "jobs/preferences-2027.yaml" in message
    assert "starter plan" in message and "dated weeks" in message
    assert "careerbrew-switch-strategy" in message and "careerbrew jobs plan" in message
    assert search.settings()["started"] is None
    assert search.plan() is None

    _switch_plan(2, 5)
    plan = search.build_plan()
    assert (len(plan["weeks"]), plan["total_hours"]) == (2, 10)
    assert store.read_yaml(search._preferences_path()) == prefs


def test_an_unusable_strategy_leaves_the_clock_and_previous_plan_alone():
    previous = search.build_plan(START)
    _switch_plan(2, None)
    with pytest.raises(search.SearchError, match="strategy"):
        search.build_plan("2027-01-04")
    assert search.plan() == previous
    assert search.settings()["started"] == START


def test_future_start_cannot_replace_the_current_search(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-02T02:00:00+00:00")
    saved = search.start("2026-12-01")
    with pytest.raises(search.SearchError, match="future"):
        search.start("2026-12-02")
    assert search.settings() == saved


def test_every_interview_week_budgets_attendance():
    weeks = search.build_plan(START)["weeks"]
    for week in weeks[5:10]:
        [attendance] = [step for step in week["steps"] if "--kind interview" in step["command"]]
        assert attendance["hours"] >= 1
        assert week["hours"] == sum(step["hours"] for step in week["steps"])


def test_first_design_step_opens_the_worked_lesson(capsys):
    from careerbrew import cli

    [step] = [s for s in search.build_plan(START)["weeks"][0]["steps"] if "system design" in s["do"]]
    assert cli.main(step["command"].split()[1:]) == 0
    output = capsys.readouterr().out
    assert "sd-staff-feed-1-worked" in output and "Lesson: Worked example" in output
    assert search.tutor.attempts() == []


def test_report_stops_at_the_end_of_the_requested_local_day():
    search.start(START)
    _apps(("a", "screen", "2026-12-03T03:59:00+00:00"), ("a", "offer", "2026-12-03T04:00:00+00:00"))
    snapshot = search.compute(date(2026, 12, 2))
    assert snapshot["funnel"] == {"applied": 1, "screen": 1, "onsite": 0, "offer": 0}
    assert snapshot["weeks"][-1]["offer"] == 0 and snapshot["status"] == "on-track"
    assert snapshot["change_pct"]["weeks-to-offer"] is None
    assert search.compute(date(2026, 12, 3))["offers"] == 1


def test_hour_log_read_bounds_and_an_untimed_card_review():
    search.start(START)
    store.append_jsonl(search._hours_path(), [{"day": START, "hours": h} for h in (0.01, 0.05, 16, 17, True)])
    store.append_jsonl(search.cards._reviews_path(), [{"at": START, "card": "synthetic"}, {"at": "2026-12-01T12:00:00Z", "seconds": 600}])
    rows = search.hour_rows(date.fromisoformat(START), date.fromisoformat(START))
    assert [(row["source"], row["hours"]) for row in rows] == [("log", 0.05), ("log", 16.0)]


def test_catalog_successor_adds_only_the_funnel_choice():
    # The live catalog is checked against the newest successor (step_registry.rs).
    fixtures = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
    old = json.loads((fixtures / "actions-reference-ops-install-v16.json").read_text())
    metric = next(action for action in old if action["name"] == "jobs.metric")
    next(arg for arg in metric["args"] if arg["name"] == "name")["choices"].append("funnel")
    new = json.loads((fixtures / "actions-reference-job-plan-v17.json").read_text())
    assert new == old
    http = json.loads((fixtures / "http-reference-ops-install-v16.json").read_text())
    for index in (0, 4):
        row = http[index]
        row["body"]["actions"] = new
        row["headers"]["content-length"] = str(len(json.dumps(row["body"]).encode()))
    assert http == json.loads((fixtures / "http-reference-job-plan-v17.json").read_text())


def test_changing_the_baseline_keeps_the_search_start_and_its_hours(capsys):
    """Issue 827: `search-start --baseline-hours` alone never moves week 1."""
    from careerbrew import cli

    search.start(START)
    search.log_hours(2, "apply", "2026-12-01")
    before = search.compute(date(2026, 12, 14))["values"]["hours-total"]
    assert cli.main(["jobs", "search-start", "--baseline-hours", "300"]) == 0
    out = capsys.readouterr().out
    assert f"search start kept {START}" in out and "--date" in out
    assert search.settings()["started"] == START
    assert search.settings()["baseline_hours"] == 300
    assert search.compute(date(2026, 12, 14))["values"]["hours-total"] == before == 2
    assert cli.main(["jobs", "search-start", "--date", "2026-12-07"]) == 0
    assert "search started 2026-12-07" in capsys.readouterr().out
    assert search.settings()["started"] == "2026-12-07"
    assert search.settings()["baseline_hours"] == 300, "a new start keeps the baseline"


def test_reading_the_plan_before_a_start_changes_no_file(capsys):
    """Issue 764: `jobs plan` with no start and no --start is a preview; it never starts the clock."""
    from careerbrew import cli

    assert cli.main(["jobs", "plan", "--json"]) == 0
    plan = json.loads(capsys.readouterr().out)
    assert plan["preview"] is True and len(plan["weeks"]) == 13
    assert not search._settings_path().exists()
    assert not search._plan_path().exists()
    assert search.compute()["set"] is False
    assert cli.main(["jobs", "plan", "--json", "--start", START]) == 0
    saved = json.loads(capsys.readouterr().out)
    assert "preview" not in saved and saved["started"] == START
    assert search.settings()["started"] == START and search.plan() == saved


def test_hours_logged_before_the_search_start_say_they_do_not_count(capsys):
    """Issue 767: an hour before the start is kept, but the owner is told it does not count and how to move the start."""
    from careerbrew import cli

    search.start(START)
    assert cli.main(["jobs", "hours", "2", "--kind", "prep", "--date", "2026-11-20"]) == 0
    out = capsys.readouterr().out
    assert "logged 2 h prep on 2026-11-20" in out
    assert f"before the search start {START}" in out
    assert "careerbrew jobs search-start --date 2026-11-20" in out
    assert search.compute(date(2026, 12, 3))["values"]["hours-total"] == 0
    assert cli.main(["jobs", "hours", "1", "--date", START]) == 0
    assert "before the search start" not in capsys.readouterr().out


def test_the_job_switch_track_logs_only_untimed_work():
    """Issue 824: a drill or card review times itself, so the track never asks to log its time again."""
    from pathlib import Path

    from careerbrew.workday import mode

    done = mode.TRACKS["job-switch"]["done_when"]
    assert "times itself" in done and "only untimed work" in done
    track = (Path(__file__).resolve().parents[2] / "skills/careerbrew-work-day/tracks.md").read_text()
    assert "Log the time with `careerbrew jobs hours <h>`" not in track
    assert "log only untimed work" in track
    search.start(START)
    store.append_jsonl(search.tutor._attempts_path(), [{"item": "x", "score": 1, "seconds": 1800, "at": "2026-12-01T15:00:00+00:00"}])
    assert search.compute(date(2026, 12, 2))["values"]["hours-total"] == 0.5, "the drill's own clock is the whole total"


# ---------- issues 765 and 830: the plan target's start, and the weekly funnel rows ----------


def test_the_saved_plans_week_target_counts_from_the_plans_first_week():
    """Issue 765: the search clock started 3 weeks before a 12-week plan; plan week 11 is not past the target."""
    search.start("2026-12-14")
    _switch_plan(12, 5, day="2026-12-20")  # rows start at START, so move them: week 1 is 2027-01-04
    from careerbrew import paths

    page = paths.data_root() / "out" / "reports" / "job-switch-2026-12-20.json"
    body = json.loads(page.read_text(encoding="utf-8"))
    for i, w in enumerate(body["weeks"]):
        w["date"] = date.fromordinal(date(2027, 1, 4).toordinal() + 7 * i).isoformat()
    page.write_text(json.dumps(body), encoding="utf-8")
    got = search.compute(date(2027, 3, 15))  # search week 14, plan week 11
    line = {x["id"]: x for x in got["lines"]}["past-target"]
    assert len(got["weeks"]) == 14 and line["tripped"] is False, "plan week 11 of 12: the target is not missed"
    assert line["from_week"] == 16, "the plan ends on Sunday 2027-03-28, the end of search week 15"
    assert {x["id"]: x for x in search.compute(date(2027, 3, 29))["lines"]}["past-target"]["tripped"] is True, "the day after the plan's last week"


def test_a_week_row_counts_each_stage_in_the_week_a_company_first_reached_it():
    """Issue 830: applied in week 1, screen in week 3, rejected in week 4 is one application, applied in week 1 only.
    A tracker keeps one row per application (issue 715): an onsite-only row in week 2 is applied, screen and onsite
    in week 2. The week rows add up to the search's funnel."""
    search.start(START)
    _apps(("a", "applied", "2026-12-01T10:00:00+00:00"), ("a", "screen", "2026-12-15T10:00:00+00:00"), ("a", "rejected", "2026-12-22T10:00:00+00:00"))
    _apps(("b", "onsite", "2026-12-08T10:00:00+00:00"))
    got = search.compute(date(2026, 12, 27))
    assert [w["applied"] for w in got["weeks"]] == [1, 1, 0, 0]
    assert [w["screen"] for w in got["weeks"]] == [0, 1, 1, 0]
    assert [w["onsite"] for w in got["weeks"]] == [0, 1, 0, 0]
    assert got["funnel"] == {"applied": 2, "screen": 2, "onsite": 1, "offer": 0}
    assert all(sum(w[s] for w in got["weeks"]) == got["funnel"][s] for s in got["funnel"]), "the week rows add up to the funnel"
