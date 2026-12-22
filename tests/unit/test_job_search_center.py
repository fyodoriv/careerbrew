"""US-117: the job-search command center (careerbrew.jobs.center, `/api/jobs/search`). Synthetic data only."""

import os
from datetime import date, datetime, time, timedelta

import pytest

from careerbrew import calendar, goals, machine, paths, server, store
from careerbrew.jobs import career_ops, center, search, strategy

TODAY = date(2026, 12, 7)


def _report(num: int, company: str, score: str, role: str = "Staff Engineer") -> None:
    """One career-ops evaluation report in the data folder (docs/career-ops.md)."""
    folder = paths.data_root() / "career-ops" / "reports"
    folder.mkdir(parents=True, exist_ok=True)
    text = f"# Evaluation: {company} — {role}\n\n**URL:** https://jobs.example.com/{num}\n**Score:** {score}\n"
    (folder / f"{num:03d}-{company.lower()}.md").write_text(text, encoding="utf-8")


def _goal(day: str) -> None:
    goals.set_queue([{"title": "Staff engineer, remote", "kind": "job-search", "date": day}])


def _news(day: str, body: str) -> None:
    folder = paths.data_root() / "out" / "reports"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / f"job-trends-{day}.html").write_text(body, encoding="utf-8")


def test_an_empty_data_folder_still_answers_and_asks_for_the_target_first():
    got = center.build(TODAY)
    assert got["target"]["start"] is None and got["target"]["milestones"] == []
    assert got["openings"]["total"] == 0 and got["news"] is None
    assert [a["id"] for a in got["next"]] == ["target", "start", "scan"]
    assert got["next"][0]["command"].startswith("careerbrew goals set")
    assert got["hours"]["income_per_hour"]["value"] is None


def test_the_timeline_plans_back_from_the_start_day_with_the_target_settings():
    _goal("2027-04-05")
    store.write_yaml(paths.sub("jobs", "target.yaml"), {"notice_weeks": 4, "max_gap_weeks": 2, "loop_weeks": "soon"})
    got = center.build(TODAY)["target"]
    assert got["role"] == "Staff engineer, remote" and got["start"] == "2027-04-05"
    ms = {m["id"]: m["date"] for m in got["milestones"]}
    assert ms["offer"] == "2027-03-08", "4 weeks of notice before the start"
    assert ms["onsite"] == "2027-03-01" and ms["screen"] == "2027-02-08", "a bad loop_weeks falls back to 3 weeks"
    assert ms["leave"] == "2027-03-22", "the longest gap is 2 weeks"
    assert [m["state"] for m in got["milestones"]][0] == "next"
    assert got["problems"] == ["loop_weeks must be a number of weeks from 1 to 12"], "a bad key is named, never its value"


def test_a_past_goal_is_not_the_target():
    _goal("2026-11-01")
    assert center.build(TODAY)["target"]["start"] is None


def test_openings_are_career_ops_reports_best_score_first():
    _report(1, "Northwind", "4.2/5")
    _report(2, "Contoso", "4.8/5")
    _report(3, "Fabrikam", "N/A")  # a report with no score is not ranked
    report = paths.data_root() / "career-ops" / "reports" / "001-northwind.md"
    with report.open("a", encoding="utf-8") as out:
        out.write('\n## Machine Summary\n\n```yaml\nposting_location: "Halifax, NS"\nadvertised_comp: "80–90k CAD/year"\n```\n')
    strategy.log_application("Contoso", "practice", "screen")
    strategy.log_application("Contoso", "practice", "rejected")
    got = center.build(TODAY)["openings"]
    assert got["total"] == 2 and got["by_source"] == {"career-ops": 2}
    assert [r["company"] for r in got["rows"]] == ["Northwind", "Contoso"], "a company already spent this season goes last"
    assert got["rows"][0]["want"] == 84.0 and got["rows"][0]["id"] == "1"
    assert got["rows"][0]["where"] == "Halifax, NS" and got["rows"][0]["advertised_comp"] == "80–90k CAD/year"
    assert got["rows"][1]["where"] == "" and got["rows"][1]["advertised_comp"] is None
    assert got["rows"][1]["spent"] is True and got["scanned"] is not None


def _scan(day: date, inbox: str | None) -> None:
    """A career-ops scan on `day` (issue #716): it appends to `data/scan-history.tsv` and the inbox `data/pipeline.md`."""
    folder = paths.data_root() / "career-ops" / "data"
    folder.mkdir(parents=True, exist_ok=True)
    files = [folder / "scan-history.tsv"]
    files[0].write_text("url\tfirst_seen\tportal\ttitle\tcompany\tstatus\n", encoding="utf-8")
    if inbox is not None:
        files.append(folder / "pipeline.md")
        files[1].write_text(inbox, encoding="utf-8")
    stamp = datetime.combine(day, time(12), tzinfo=calendar.local_tz()).timestamp()
    for f in files:
        os.utime(f, (stamp, stamp))


INBOX = """# Pipeline

## Pending
- [ ] https://jobs.example.com/101 | Northwind | Staff Engineer | Remote
- [ ] https://jobs.example.com/102 | Contoso | Principal Engineer
- [ ] ~~https://jobs.example.com/103 | Fabrikam | SRE~~
not a posting - [ ] https://jobs.example.com/104

## Processed
- [x] #001 | https://jobs.example.com/100 | Tailspin | Staff Engineer | 4.1/5 | PDF ✅
- [!] https://jobs.example.com/105 | could not fetch
"""


def test_a_fresh_scan_with_postings_in_its_inbox_asks_to_evaluate_them_not_to_scan_again():
    _goal("2027-04-05")
    search.start(TODAY.isoformat())
    _scan(TODAY, INBOX)
    got = center.build(TODAY)
    assert got["openings"]["scan"] == {"date": TODAY.isoformat(), "days_old": 0, "pending": 2}
    assert got["openings"]["scanned"] is None, "a scan writes no report"
    ids = [a["id"] for a in got["next"]]
    assert "scan" not in ids and ids.count("evaluate") == 1
    evaluate = next(a for a in got["next"] if a["id"] == "evaluate")
    assert evaluate["do"] == "Evaluate 2 new postings from the last scan"
    assert evaluate["command"] == "careerbrew ops mode pipeline"


def test_an_old_scan_with_an_empty_inbox_asks_for_a_scan_even_after_a_new_report():
    _scan(TODAY - timedelta(days=10), "## Pending\n\n## Processed\n- [x] #001 | https://jobs.example.com/100 | Tailspin | SRE | 4.1/5\n")
    _report(1, "Tailspin", "4.1/5")  # evaluated today, from the old scan's inbox
    got = center.build(TODAY)
    assert got["openings"]["scan"] == {"date": (TODAY - timedelta(days=10)).isoformat(), "days_old": 10, "pending": 0}
    scan = next(a for a in got["next"] if a["id"] == "scan")
    assert scan["why"] == "the last career-ops scan is 10 days old" and scan["command"] == "careerbrew ops run scan"
    assert "evaluate" not in [a["id"] for a in got["next"]]


def test_with_no_scan_files_the_newest_report_dates_the_last_scan():
    _report(1, "Tailspin", "4.1/5")
    got = center.build(TODAY)["openings"]
    assert got["scan"]["pending"] == 0 and got["scan"]["date"] == got["scanned"] is not None


def test_pending_postings_counts_only_open_unexpired_inbox_lines():
    assert career_ops.pending_postings(INBOX) == 2
    assert career_ops.pending_postings("") == 0
    assert career_ops.pending_postings("  - [ ] https://jobs.example.com/1\n- [ ]https://jobs.example.com/2\n") == 0


def test_the_news_block_reads_the_newest_trends_page_as_plain_text():
    _news("2026-11-23", "<html><title>Old week</title><h2>Changes this week</h2><ul><li>old</li></ul></html>")
    _news(
        "2026-11-30",
        "<html><head><title>Job trends: Mon Nov 30</title><script>var x='CANARYSCRIPT'</script></head><body><h2>Changes this week</h2><ul><li>Remote staff roles up</li><li>b</li><li>c</li><li>d</li></ul><h2>Companies to watch</h2><p>Northwind</p></body></html>",
    )
    got = center.build(TODAY)["news"]
    assert got["date"] == "2026-11-30" and got["days_old"] == 7 and got["title"] == "Job trends: Mon Nov 30"
    assert got["sections"][0] == {"heading": "Changes this week", "items": ["Remote staff roles up", "b", "c"]}
    assert "CANARYSCRIPT" not in str(got)


def test_a_quiet_live_application_gets_a_follow_up():
    _goal("2027-04-05")
    search.start("2026-11-30")
    store.append_jsonl(strategy.applications_path(), [{"company": "Northwind", "tier": "target", "stage": "applied", "at": "2026-11-28T15:00:00+00:00", "origin": "user"}])
    got = center.build(TODAY)
    live = got["pipeline"]["live"]
    assert live[0]["company"] == "Northwind" and live[0]["quiet_days"] == 9 and live[0]["follow_up"]
    assert "follow-up-northwind" in [a["id"] for a in got["next"]]
    assert len(got["next"]) <= 3


def _stage(company: str, stage: str, at: str) -> None:
    store.append_jsonl(strategy.applications_path(), [{"company": company, "tier": "target", "stage": stage, "at": at, "origin": "user"}])


def test_a_logged_onsite_puts_a_prep_action_first():
    """Issue #720: a live screen or onsite starts interview prep; the onsite comes before the screen."""
    _goal("2027-04-05")
    search.start("2026-11-30")
    _stage("Northwind", "applied", "2026-11-20T15:00:00+00:00")
    _stage("Northwind", "screen", "2026-12-03T15:00:00+00:00")
    _stage("Contoso", "onsite", "2026-12-05T15:00:00+00:00")
    got = center.build(TODAY)["next"]
    assert got[0]["id"] == "prep-contoso" and got[0]["do"] == "Prep for Contoso onsite"
    assert got[0]["command"] == "careerbrew ops mode interview-prep" and got[0]["skill"] == "careerbrew-interview-drill"
    assert "prep-northwind" not in [a["id"] for a in got], "one prep action at a time keeps room for the rest"
    assert len(got) <= 3


def test_an_old_screen_or_an_applied_row_gets_no_prep_action():
    _goal("2027-04-05")
    search.start("2026-11-30")
    _stage("Northwind", "screen", "2026-11-10T15:00:00+00:00")  # 27 days ago: past PREP_DAYS
    _stage("Contoso", "applied", "2026-12-06T15:00:00+00:00")
    _stage("Fabrikam", "rejected", "2026-12-06T15:00:00+00:00")
    assert not [a for a in center.build(TODAY)["next"] if a["id"].startswith("prep-")]


def test_chosen_companies_rank_by_expected_value():
    store.write_json(
        paths.sub("jobs", "strategy.json"),
        {"tiers": {"dream": [{"company": "A", "ev": 4.0}], "target": [{"company": "B", "ev": 9.0}], "practice": []}, "phase": "target list"},
    )
    got = center.build(TODAY)
    assert [c["company"] for c in got["companies"]] == ["B", "A"] and got["companies_chosen"] and got["phase"] == "target list"


def test_reading_the_center_writes_nothing():
    _goal("2027-04-05")
    _news("2026-11-30", "<h2>x</h2><p>y</p>")
    before = server.files_version()
    center.build(TODAY)
    center.build(TODAY)
    assert server.files_version() == before


def test_the_endpoint_answers_and_a_corporate_machine_refuses_it(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00")
    srv, _t = server.serve_in_thread(0, "tok")
    port = srv.server_address[1]
    import json
    import urllib.error
    import urllib.request

    def get(path: str) -> int:
        req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers={"X-Careerbrew-Token": "tok", "Host": f"127.0.0.1:{port}"})
        try:
            with urllib.request.urlopen(req, timeout=10) as r:
                assert "next" in json.loads(r.read())
                return r.status
        except urllib.error.HTTPError as e:
            return e.code

    try:
        assert get("/api/jobs/search") == 200
        machine.set_role("corporate")
        assert get("/api/jobs/search") == 403
    finally:
        srv.shutdown()
        srv.server_close()


# ---------- the job-switch block: ranked shortlist and study plan (synthetic companies) ----------


def _fit(pay: int, ai: int, dev: int = 1, world: int = 1, remote: int = 2) -> dict[str, int]:
    return {"pay": pay, "ai": ai, "dev": dev, "world": world, "remote": remote}


def _switch(day: str, body: object) -> None:
    import json

    folder = paths.data_root() / "out" / "reports"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / f"job-switch-{day}.json").write_text(body if isinstance(body, str) else json.dumps(body), encoding="utf-8")


SWITCH = {
    "version": 1,
    "companies": [
        {"company": "Fabrikam", "fit": _fit(2, 1), "pay_known": True, "canada": "region", "role": "Staff Engineer", "canada_url": "https://jobs.example.com/f", "post_date": "2026-11-01"},
        {"company": "Northwind", "fit": _fit(2, 2), "pay_known": True, "canada": "yes", "role": "Staff Engineer", "canada_url": "javascript:alert(1)"},
        {"company": "Contoso", "fit": _fit(2, 1), "pay_known": True, "canada": "yes", "role": "Senior Engineer", "canada_url": "https://jobs.example.com/c"},
        {"company": "Adatum", "fit": _fit(0, 2, 2, 2, 2), "canada": "yes", "canada_url": "https://jobs.example.com/a"},
        {"company": "Litware", "fit": _fit(2, 2), "canada": "ask", "ask_by": "2027-03-22"},
        {"company": "Proseware", "fit": _fit(2, 2), "canada": "no", "evidence": "0 of 12 open posts name Canada"},
        {"company": "Broken", "fit": {"pay": 3}, "canada": "yes"},
    ],
    "weeks": [{"week": w, "date": d, "stage": "Foundations", "main": f"main {w}", "hours": 5} for w, d in ((2, "2026-12-14"), (1, "2026-12-07"), (3, "2026-12-21"))],
    "phases": [{"weeks": "1-3", "dates": "Mon Dec 7 - Sun Dec 27", "stage": "Foundations", "do": "Basics", "check": "8 stories"}],
    "measures": [{"metric": "Study hours per week", "baseline": "0 h", "target": "5 h", "pivot": "under 3 h", "command": "careerbrew jobs metric hours-week"}],
    "before_start": "Day 1: run `careerbrew teach next` (30 min).",
    "loop_coverage": {"system_design": [1, 3], "behavioral": [2], "deep_dive": [3]},
    "learning_rules": [{"rule": "Space each topic over several weeks", "cite": "Cepeda et al. 2006", "source": "https://rules.example.com/spacing"}],
}


def test_no_job_switch_file_means_no_switch_block():
    assert center.build(TODAY)["switch"] is None


def test_the_switch_block_ranks_confirmed_companies_in_code_and_keeps_ask_and_no_apart():
    _switch("2026-11-30", {"version": 1, "companies": [{"company": "Old", "fit": _fit(2, 2), "canada": "yes"}]})
    _switch("2026-12-02", SWITCH)
    got = center.build(TODAY)["switch"]
    assert got["date"] == "2026-12-02" and got["days_old"] == 5, "the newest file wins"
    assert [c["company"] for c in got["ranked"]] == ["Northwind", "Adatum", "Contoso", "Fabrikam"], "fit, then pay, then AI, then name"
    assert [c["rank"] for c in got["ranked"]] == [1, 2, 3, 4] and got["ranked"][0]["score"] == 8
    assert [c["company"] for c in got["ask"]] == ["Litware"] and got["ask"][0]["ask_by"] == "2027-03-22"
    assert [c["company"] for c in got["excluded"]] == ["Proseware"]
    assert got["counts"] == {"yes": 3, "region": 1, "ask": 1, "no": 1}
    assert got["problems"] == ["companies[1]: canada_url is missing or not an https link", "companies[6]: fit is missing or wrong"], "a bad row is named by place and field, never by value"
    by = {c["company"]: c for c in got["ranked"]}
    assert by["Fabrikam"]["canada_url"] == "https://jobs.example.com/f" and by["Fabrikam"]["post_date"] == "2026-11-01"
    assert by["Northwind"]["canada_url"] is None, "only https links reach the page"


def test_unposted_pay_cannot_improve_a_job_switch_rank():
    rows = [
        {"company": "Row A", "fit": _fit(2, 1), "canada": "yes", "pay_known": False},
        {"company": "Row B", "fit": _fit(1, 1), "canada": "yes", "pay_known": True},
        {"company": "Row C", "fit": _fit(2, 1), "canada": "yes"},
    ]
    _switch("2026-12-02", {"version": 1, "companies": rows})
    ranked = center.build(TODAY)["switch"]["ranked"]
    assert [(row["company"], row["fit"]["pay"], row["score"]) for row in ranked] == [
        ("Row B", 1, 6),
        ("Row A", 0, 5),
        ("Row C", 0, 5),
    ]


def test_a_company_that_misses_a_must_have_stays_listed_but_ranks_below_the_rest():
    rows = [
        {"company": "Underpaid", "fit": _fit(2, 2, 2, 2, 2), "canada": "yes", "canada_url": "https://jobs.example.com/c", "misses": ["pay"]},
        {"company": "Closed", "fit": _fit(2, 2, 2, 2), "canada": "yes", "canada_url": "https://jobs.example.com/c", "misses": ["post"]},
        {"company": "Both", "fit": _fit(2, 2, 2, 2, 2), "canada": "yes", "canada_url": "https://jobs.example.com/c", "misses": ["pay", "post"]},
        {"company": "Plain", "fit": _fit(0, 1), "canada": "region", "canada_url": "https://jobs.example.com/c"},
        {"company": "Fine", "fit": _fit(1, 1), "canada": "yes", "canada_url": "https://jobs.example.com/c", "misses": []},
        {"company": "Odd", "fit": _fit(2, 2), "canada": "yes", "canada_url": "https://jobs.example.com/c", "misses": ["salary"]},
    ]
    _switch("2026-12-02", {**SWITCH, "companies": rows})
    got = center.build(TODAY)["switch"]
    assert [c["company"] for c in got["ranked"]] == ["Odd", "Fine", "Plain", "Closed", "Underpaid", "Both"], "all must-haves first, then no post, then pay under the floor last"
    assert got["problems"] == ["companies[5]: misses is wrong"], "an unknown miss is named by place and the row still shows"
    assert {c["company"]: c["misses"] for c in got["ranked"]}["Both"] == ["post", "pay"]
    assert "ranks last" in got["rule"]


def test_the_study_plan_marks_this_week_in_date_order():
    _switch("2026-12-02", SWITCH)
    got = center.build(TODAY)["switch"]
    assert [w["week"] for w in got["weeks"]] == [1, 2, 3]
    assert [w["now"] for w in got["weeks"]] == [True, False, False] and got["this_week"] == 1 and got["starts"] == "2026-12-07"
    assert got["measures"][0]["command"] == "careerbrew jobs metric hours-week" and got["phases"][0]["stage"] == "Foundations"
    assert center.build(date(2026, 12, 1))["switch"]["this_week"] is None, "before the first week no week is marked"


def test_a_broken_job_switch_file_says_so_and_shows_nothing_else():
    _switch("2026-12-02", "{not json CANARYBROKEN")
    got = center.build(TODAY)["switch"]
    assert got["problems"] == ["the file is not a version 1 job-switch object"]
    assert got["ranked"] == [] and got["weeks"] == [] and "CANARYBROKEN" not in str(got)
    _switch("2026-12-02", {"version": 2, "companies": SWITCH["companies"]})
    assert center.build(TODAY)["switch"]["ranked"] == [], "an unknown version is refused, not guessed"


def test_a_job_switch_file_puts_this_study_week_in_the_next_actions_instead_of_choose():
    _switch("2026-12-02", SWITCH)
    ids = [a["id"] for a in center.build(TODAY)["next"]]
    assert "choose" not in ids, "the ranked shortlist is the choice"
    week = next(a for a in center.build(TODAY)["next"] if a["id"] == "study-week")
    assert week["do"] == "Study week 1: main 1" and "5 h planned" in week["why"]
    early = center.next_actions({**center.build(date(2026, 12, 1)), "target": {"start": "2027-04-05", "milestones": []}, "hours": {"set": True, "week": 0, "plan": 0}}, date(2026, 12, 1))
    assert early[0]["id"] == "study-start" and early[0]["date"] == "2026-12-07" and early[0]["why"] == "Block 5 hours a week."


def test_ties_on_score_and_pay_fall_to_ai_and_ask_rows_without_a_date_go_last():
    _switch(
        "2026-12-02",
        {
            "version": 1,
            "companies": [
                {"company": "Alpha", "fit": _fit(2, 0, 2, 2, 2), "canada": "yes"},
                {"company": "Zeta", "fit": _fit(2, 2, 2, 1, 1), "canada": "yes"},
                {"company": "Bravo", "fit": _fit(1, 1), "canada": "ask"},
                {"company": "Echo", "fit": _fit(1, 1), "canada": "ask", "ask_by": "2027-01-04"},
            ],
        },
    )
    got = center.build(TODAY)["switch"]
    assert [c["company"] for c in got["ranked"]] == ["Zeta", "Alpha"], "same score and pay: more AI points first, before the name"
    assert [c["company"] for c in got["ask"]] == ["Echo", "Bravo"], "an ask date first; no date last"


def test_bad_rows_are_named_never_dropped_silently():
    body = {
        "version": 1,
        "companies": [
            "not a row",
            {"company": "", "fit": _fit(1, 1), "canada": "yes"},
            {"company": "Tailspin", "fit": _fit(1, 1), "canada": "maybe"},
            {"company": "Wingtip", "fit": _fit(1, 1), "canada": "yes", "canada_url": "http://jobs.example.com/w", "loop_source": "https://loops.example.com/w"},
            {"company": "wingtip", "fit": _fit(1, 1), "canada": "yes"},
        ],
        "weeks": [{"week": True, "date": "2026-12-07"}, {"week": 1, "date": "not a day"}, {"week": 1, "date": "2026-12-07", "hours": 5}, {"week": 1, "date": "2026-12-14"}],
        "phases": ["not a phase"],
        "measures": [
            "not a measure",
            {"metric": "Mocks passed", "baseline": "0", "target": "3", "pivot": "", "command": "careerbrew jobs metric mocks"},
            {"metric": "Mocks passed", "baseline": "0", "target": "3", "pivot": "change the drill", "command": "careerbrew jobs metric mocks"},
        ],
        "open_questions": [{"next": "no question"}],
        "resources": [{"gap": "System design"}],
    }
    _switch("2026-12-02", body)
    got = center.build(TODAY)["switch"]
    assert got["problems"] == [
        "companies[0]: company is missing or wrong",
        "companies[1]: company is missing or wrong",
        "companies[2]: canada is missing or wrong",
        "companies[3]: canada_url is missing or not an https link",
        "companies[4]: canada_url is missing or not an https link",
        "companies: wingtip is listed twice",
    ]
    assert got["plan_problems"] == [
        "weeks[0]: week or date is missing or wrong",
        "weeks[1]: week or date is missing or wrong",
        "weeks[3]: week 1 is listed twice",
        "phases[0]: not a phase",
        "measures[0]: not a measure",
        "measures[1]: pivot missing",
        "measures[1]: careerbrew does not know this command or one of its arguments",
        "measures[2]: the pivot has no number",
        "measures[2]: careerbrew does not know this command or one of its arguments",
        "open_questions[0]: question is missing",
        "resources[0]: gap or resource is missing",
        center.COVERAGE_MISSING,
        center.RULES_MISSING,
    ]
    assert [c["company"] for c in got["ranked"]] == ["Wingtip"] and got["counts"]["yes"] == 1, "a repeat is named, never shown or counted twice"
    wingtip = got["ranked"][0]
    assert wingtip["canada_url"] is None and wingtip["loop_source"] == "https://loops.example.com/w", "http is refused, https passes, for both links"
    assert len(got["measures"]) == 2, "a measure with a gap still shows, next to its problem"


@pytest.mark.parametrize(
    ("pace", "hours", "flagged"),
    [(None, [6, 7], [2]), (5, [4, 5, 6, 7.5], [3, 4]), (10, [10], [])],
)
def test_study_plan_flags_exactly_the_weeks_over_the_saved_pace(pace, hours, flagged):
    if pace is not None:
        search.start(day=TODAY.isoformat(), hours_per_week=pace)
    weeks = [{"week": i + 1, "date": (TODAY + timedelta(weeks=i)).isoformat(), "hours": hours_this_week} for i, hours_this_week in enumerate(hours)]
    _switch("2026-12-02", {**SWITCH, "weeks": weeks, "loop_coverage": dict.fromkeys(center.LOOP_PARTS, [1])})
    expected = [f"week {i}: {hours[i - 1]:g} h is over your limit of {pace or 6:g} h a week" for i in flagged]
    assert center.switch(TODAY)["plan_problems"] == expected
    assert center.build(TODAY)["switch"]["plan_problems"] == expected
    if pace == 10:
        assert search.build_plan()["max_week_hours"] == 10


def test_hours_that_are_not_a_finite_number_are_left_out():
    _switch("2026-12-02", '{"version": 1, "weeks": [{"week": 1, "date": "2026-11-30", "hours": NaN}, {"week": 2, "date": "2026-12-07", "hours": Infinity}]}')
    got = center.switch(TODAY, 8.0)
    assert got is not None and [w["hours"] for w in got["weeks"]] == [None, None]
    assert got["plan_problems"] == ["weeks[0].hours: not a number of hours above 0", "weeks[1].hours: not a number of hours above 0", center.COVERAGE_MISSING, center.RULES_MISSING]
    assert not any("nan" in (a.get("why") or "") for a in center.build(TODAY)["next"])


def _log(total: int, start: str = "2026-11-30") -> None:
    """Log whole hours from the search start, 13 h a day (one row holds 16 h at most)."""
    search.start(start)
    for i in range(0, total, 13):
        search.log_hours(min(13, total - i), "apply", date.fromordinal(date.fromisoformat(start).toordinal() + i // 13).isoformat())


def test_the_used_share_is_a_share_of_the_target_beside_it():
    _log(39)
    got = center.build(TODAY)["hours"]
    assert (got["total"], got["target_total"]) == (39.0, 78.0)
    assert got["used_pct"] == 50.0, "39 h of a 78 h target is half, not 16.7% (the share of the last search's 234 h; issue 826)"


def test_the_used_share_follows_the_saved_plans_target():
    _switch("2026-12-02", {"version": 1, "weeks": [{"week": 1, "date": "2026-12-07", "hours": 12}, {"week": 2, "date": "2026-12-14", "hours": 8}]})
    _log(5)
    got = center.build(TODAY)["hours"]
    assert (got["total"], got["target_total"], got["used_pct"]) == (5.0, 20.0, 25.0), "the page shows the plan's 20 h target, so the share is of 20 h"


def test_a_plan_week_of_zero_hours_never_makes_a_target_of_zero_hours():
    """Issues 826 and 829: a 0 h week is a plan problem, so the share uses the default target, never a share of 0 h."""
    _switch("2026-12-02", {"version": 1, "weeks": [{"week": 1, "date": "2026-12-07", "hours": 0}]})
    _log(5)
    got = center.build(TODAY)
    base = search.compute(TODAY)["baseline"]
    assert "weeks[0].hours: not a number of hours above 0" in got["switch"]["plan_problems"]
    assert base["target_source"] == "factor" and base["target_hours"] > 0
    assert got["hours"]["target_total"] == base["target_hours"]
    assert got["hours"]["used_pct"] == round(5 / base["target_hours"] * 100, 1)


def _plan_on(day: date) -> dict:
    got = center.switch(day)
    assert got is not None
    return got


def test_the_week_edges_and_the_end_of_the_plan():
    _switch("2026-12-02", SWITCH)  # weeks start Dec 7, 14 and 21
    assert _plan_on(date(2026, 12, 13))["this_week"] == 1, "the 7th day still belongs to its week"
    assert _plan_on(date(2026, 12, 14))["this_week"] == 2, "the next Monday starts the next week"
    last = _plan_on(date(2026, 12, 27))
    assert last["this_week"] == 3 and last["ended"] is None
    over = _plan_on(date(2026, 12, 28))
    assert over["this_week"] is None and over["ended"] == "2026-12-28" and len(over["weeks"]) == 3, "the day after the last week the plan has ended"
    assert not any(a["id"] in ("study-week", "study-start") for a in center.build(date(2026, 12, 28))["next"]), "an ended plan asks for no study"


def test_open_questions_and_study_resources_reach_the_page():
    _switch(
        "2026-12-02",
        {
            **SWITCH,
            "open_questions": [{"question": "Does Litware hire remote in Canada?", "next": "Ask the recruiter", "by": "2027-03-22"}],
            "resources": [{"gap": "System design", "resource": "A design primer", "cost": "free", "hours": "20", "link": "https://learn.example.com/design"}, {"gap": "Behavioral", "resource": "Story bank", "link": "ftp://x"}],
        },
    )
    got = center.build(TODAY)["switch"]
    assert got["open_questions"] == [{"question": "Does Litware hire remote in Canada?", "next": "Ask the recruiter", "by": "2027-03-22", "overdue": False}]
    assert [r["link"] for r in got["resources"]] == ["https://learn.example.com/design", None] and got["plan_problems"] == []


def test_a_deeply_nested_file_is_a_broken_file_not_a_server_error():
    _switch("2026-12-02", "[" * 200000)
    assert center.build(TODAY)["switch"]["problems"] == ["the file is not a version 1 job-switch object"]


def test_a_file_name_with_an_impossible_date_is_named_not_skipped():
    _switch("2026-13-45", SWITCH)
    got = center.build(TODAY)["switch"]
    assert got is not None, "a bad file name is a problem to show, not no file"
    assert got["problems"] == ["job-switch-2026-13-45.json: the date in its name is not a real day, so it is not read"]
    assert got["ranked"] == [] and got["weeks"] == [] and got["date"] is None
    _switch("2026-12-02", SWITCH)
    got = center.build(TODAY)["switch"]
    assert got["date"] == "2026-12-02" and len(got["ranked"]) == 4, "a good file next to it is still read"
    assert got["problems"][0].startswith("job-switch-2026-13-45.json:")


def test_a_measure_command_must_be_a_careerbrew_command():
    bad = {"metric": "Mocks passed", "baseline": "0", "target": "3", "pivot": "under 2", "command": "rm -rf ~"}
    _switch("2026-12-02", {**SWITCH, "measures": [*SWITCH["measures"], bad]})
    got = center.build(TODAY)["switch"]
    assert got["plan_problems"] == ["measures[1]: the command is not a careerbrew command"]
    assert len(got["measures"]) == 2, "the measure still shows, next to its problem"


def test_long_remote_and_when_text_keeps_15_words_in_the_table_cell():
    long = " ".join(f"word{i}" for i in range(40))
    row = {"company": "Wingtip", "fit": _fit(1, 1), "canada": "yes", "where_remote": long, "when": "Apply in week 3"}
    _switch("2026-12-02", {"version": 1, "companies": [row]})
    c = center.build(TODAY)["switch"]["ranked"][0]
    assert c["where_remote_cell"] == " ".join(f"word{i}" for i in range(15)) + " …"
    assert c["where_remote"] == long, "the card keeps the whole text"
    assert c["when_cell"] == c["when"] == "Apply in week 3", "short text is not cut"


FIFTEEN_WORDS = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen"


@pytest.mark.parametrize(
    ("text", "expected"),
    [(FIFTEEN_WORDS, FIFTEEN_WORDS), (FIFTEEN_WORDS + " sixteen", FIFTEEN_WORDS + " …")],
    ids=["exactly-15", "exactly-16"],
)
def test_command_center_cell_word_limit(text, expected):
    row = {"company": "Example", "fit": _fit(1, 1), "canada": "yes", "where_remote": text, "when": text}
    _switch("2026-12-02", {"version": 1, "companies": [row]})
    ranked = center.build(TODAY)["switch"]["ranked"][0]
    assert ranked["where_remote_cell"] == expected
    assert ranked["when_cell"] == expected


def test_short_cell_preserves_mixed_whitespace():
    text = "one\ttwo  three four five six seven eight nine ten"
    assert center._cell(text) == text


def test_loop_coverage_and_cited_learning_rules():
    _switch("2026-12-02", SWITCH)
    sw = center.build(TODAY)["switch"]
    assert sw["plan_problems"] == []
    assert [(c["part"], c["weeks"]) for c in sw["loop_coverage"]] == [("system_design", [1, 3]), ("behavioral", [2]), ("deep_dive", [3])]
    assert sw["learning_rules"] == [{"rule": "Space each topic over several weeks", "cite": "Cepeda et al. 2006", "source": "https://rules.example.com/spacing"}]
    _switch(
        "2026-12-02",
        {
            **SWITCH,
            "loop_coverage": {"system_design": [1, 9], "behavioral": []},
            "learning_rules": [{"rule": "Retrieve, do not reread", "source": "http://rules.example.com/x"}, {"source": "https://rules.example.com/y"}],
        },
    )
    sw = center.build(TODAY)["switch"]
    assert sw["plan_problems"] == [
        "loop_coverage.system_design: week 9 is not in the plan",
        "loop_coverage: no week drills behavioral (scope and influence)",
        "loop_coverage: no week drills technical deep dive",
        "learning_rules[0]: source is missing or not an https link",
        "learning_rules[1]: rule is missing",
    ]
    assert sw["loop_coverage"][0]["weeks"] == [1] and sw["learning_rules"][0]["source"] is None
    _switch("2026-12-02", {"version": 1, "companies": SWITCH["companies"]})
    assert center.build(TODAY)["switch"]["plan_problems"] == [], "a file with no weeks yet asks for no coverage"


def test_a_newer_companies_only_file_keeps_the_older_plan_and_target_and_says_so():
    """Issue 823: a shortlist re-run writes a newer file with companies only; the study plan, measures and target stay."""
    _switch("2026-12-02", SWITCH)
    plan_only = {k: v for k, v in SWITCH.items() if k != "companies"}
    before = center.build(TODAY)["switch"]
    target = search.plan_target(TODAY)
    assert target == {"hours": 15.0, "weeks": 3.0, "source": "plan", "from": "2026-12-07", "pace": 5.0}
    _switch("2026-12-05", {"version": 1, "companies": [{"company": "Tailspin", "fit": _fit(2, 2), "canada": "yes", "canada_url": "https://jobs.example.com/t"}]})
    got = center.build(TODAY)["switch"]
    assert got["date"] == "2026-12-05" and [c["company"] for c in got["ranked"]] == ["Tailspin"], "the newest companies win"
    for key in ("weeks", "phases", "measures", "loop_coverage", "learning_rules", "before_start", "this_week"):
        assert got[key] == before[key], key
    assert search.plan_target(TODAY) == target, "the target does not fall back to 3x"
    assert got["plan_problems"] == ["it has no study plan, so the plan comes from job-switch-2026-12-02.json: copy that plan into this file"]
    assert got["problems"] == []
    # The other way round: a newer plan-only file keeps the older companies, named too.
    _switch("2026-12-06", plan_only)
    got = center.build(TODAY)["switch"]
    assert [c["company"] for c in got["ranked"]] == ["Tailspin"] and got["weeks"] == before["weeks"]
    assert got["problems"] == ["it has no companies, so they come from job-switch-2026-12-05.json: copy them into this file"]
    assert got["plan_problems"] == []


def test_an_older_file_that_is_broken_or_has_no_plan_lends_nothing():
    _switch("2026-11-01", "{broken")
    _switch("2026-11-02", {"version": 1, "companies": [{"company": "Old", "fit": _fit(2, 2), "canada": "yes", "canada_url": "https://jobs.example.com/o"}]})
    _switch("2026-12-05", {"version": 1, "companies": [{"company": "Tailspin", "fit": _fit(2, 2), "canada": "yes", "canada_url": "https://jobs.example.com/t"}]})
    got = center.build(TODAY)["switch"]
    assert got["weeks"] == [] and got["plan_problems"] == [] and got["problems"] == []
    assert search.plan_target(TODAY) is None


# ---------- issues 825, 829, 831: the late check, week hours, and stale shortlist dates ----------


def _weeks(n: int, first: str, hours: object = 5) -> list[dict]:
    start = date.fromisoformat(first)
    return [{"week": i + 1, "date": (start + timedelta(days=7 * i)).isoformat(), "stage": "Study", "main": f"main {i + 1}", "hours": hours} for i in range(n)]


def test_the_late_check_and_the_plan_step_follow_the_job_switch_plan_not_the_generic_one():
    """Issue 825: the owner follows the job-switch file's weeks; the generic 13-week plan ends long before them."""
    _goal("2027-04-05")
    search.build_plan("2026-11-30")
    got = center.build(TODAY)["target"]
    assert got["plan_end"] == "2027-02-28" and got["plan_late_days"] == 0, "with no job-switch file the generic plan counts"
    assert center._plan_step(TODAY) is not None
    _switch("2026-12-02", {**SWITCH, "weeks": _weeks(20, "2026-12-07")})  # weeks 1 to 20: Dec 7 to Apr 25
    got = center.build(TODAY)
    offer = next(m["date"] for m in got["target"]["milestones"] if m["id"] == "offer")
    assert got["target"]["plan_end"] == "2027-04-25", "the study plan ends on its last week's Sunday"
    assert got["target"]["plan_late_days"] == (date(2027, 4, 25) - date.fromisoformat(offer)).days > 0
    assert center._plan_step(TODAY, got["switch"]) is None and "plan-step" not in [a["id"] for a in got["next"]], "no generic step beside Study week N"


@pytest.mark.parametrize(("hours", "problem"), [("5", "not a number of hours above 0"), (-40, "not a number of hours above 0"), (0, "not a number of hours above 0"), (None, "missing")], ids=["text", "negative", "zero", "missing"])
def test_a_bad_week_hours_value_is_a_named_plan_problem_and_no_target(hours, problem):
    """Issue 829: a bad week's hours used to drop the plan's target with no problem shown."""
    weeks = _weeks(20, "2026-12-07")
    weeks[3]["hours"] = hours
    if hours is None:
        del weeks[3]["hours"]
    _switch("2026-12-02", {**SWITCH, "weeks": weeks})
    got = center.build(TODAY)["switch"]
    assert [p for p in got["plan_problems"] if p.startswith("weeks[")] == [f"weeks[3].hours: {problem}"]
    assert "-40" not in str(got["plan_problems"]), "the value is never echoed"
    assert got["weeks"][3]["hours"] is None and search.plan_target(TODAY) is None


def test_a_stale_shortlist_or_a_passed_date_asks_for_a_re_check():
    """Issue 831: a 60-day-old file whose ask-by and open-question dates passed gives a re-check action."""
    old = {**SWITCH, "weeks": _weeks(3, "2026-12-07"), "open_questions": [{"question": "Remote in Canada?", "next": "Ask", "by": "2026-12-01"}, {"question": "Pay?", "next": "Ask", "by": "2027-01-04"}]}
    old["companies"] = [*SWITCH["companies"][:4], {"company": "Litware", "fit": _fit(2, 2), "canada": "ask", "ask_by": "2026-11-20"}]
    _switch("2026-10-08", old)
    built = center.build(TODAY)
    sw = built["switch"]
    assert sw["days_old"] == 60 and [c["overdue"] for c in sw["ask"]] == [True] and [q["overdue"] for q in sw["open_questions"]] == [True, False]
    acts = center.next_actions({**built, "target": {"start": "2027-04-05", "milestones": []}, "hours": {"set": True, "week": 0, "plan": 0}}, TODAY)
    recheck = next(a for a in acts if a["id"] == "recheck")
    assert recheck["why"] == "2 ask-by or open-question dates passed; the shortlist is 60 days old"
    assert recheck["skill"] == "careerbrew-company-shortlist"
    _switch("2026-12-05", {**SWITCH, "weeks": _weeks(3, "2026-12-07")})  # a fresh file, every date ahead
    assert "recheck" not in [a["id"] for a in center.build(TODAY)["next"]]
