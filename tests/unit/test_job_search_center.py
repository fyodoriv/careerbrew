"""US-117: the job-search command center (careerbrew.jobs.center, `/api/jobs/search`). Synthetic data only."""

from datetime import date

from careerbrew import goals, machine, paths, server, store
from careerbrew.jobs import center, search, sources, strategy

TODAY = date(2026, 12, 7)


def _posting(pid: str, company: str, title: str = "Staff Engineer", source: str = "Greenhouse", **kw) -> sources.Posting:
    return sources.Posting(id=pid, company=company, title=title, location="Remote", remote=True, url=f"https://jobs.example.com/{pid}", description="remote role", source_name=source, **kw)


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


def test_openings_pass_the_criteria_best_want_first_with_counts_by_source():
    sources.save(
        [
            _posting("gh:a:1", "Northwind"),
            _posting("hn:1", "Contoso", source="Hacker News"),
            _posting("gh:b:2", "Fabrikam", title="Engineering Manager"),  # a title the default criteria leave out
        ]
    )
    strategy.log_application("Contoso", "practice", "rejected")
    got = center.build(TODAY)["openings"]
    assert got["total"] == 2 and got["by_source"] == {"Greenhouse": 1, "Hacker News": 1}
    assert [r["company"] for r in got["rows"]] == ["Northwind", "Contoso"], "a company already spent this season goes last"
    assert got["rows"][1]["spent"] is True and got["scanned"] is not None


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
