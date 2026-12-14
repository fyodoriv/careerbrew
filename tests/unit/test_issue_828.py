"""Issue #828: `goals set` must never drop a nearer goal, such as next week's onsite."""

from careerbrew import cli, goals


def _queue():
    return [(g["title"], g["kind"], g.get("date")) for g in goals.load()["queue"]]


def test_a_later_job_search_target_queues_behind_next_weeks_onsite(home, monkeypatch, capsys):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00")
    monkeypatch.setenv("CAREERBREW_TEST_OWNER", "1")
    assert cli.main(["goals", "set", "Onsite", "--kind", "interview", "--date", "2026-12-14"]) == 0
    capsys.readouterr()
    # careerbrew-switch-strategy step 7
    assert cli.main(["goals", "set", "Staff engineer", "--kind", "job-search", "--date", "2027-06-01"]) == 0
    out = capsys.readouterr().out
    assert _queue() == [("Onsite", "interview", "2026-12-14"), ("Staff engineer", "job-search", "2027-06-01")]
    assert goals.load()["upcoming"]["title"] == "Onsite", "the interview stays current"
    assert goals.load()["history"] == [], "nothing was replaced"
    assert "Staff engineer" in out and "Onsite stays current until 2026-12-14" in out


def test_an_undated_goal_never_drops_a_dated_one(home, monkeypatch, capsys):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00")
    goals.set_upcoming({"kind": "interview", "title": "Onsite", "date": "2026-12-14"})
    r = goals.set_or_queue({"kind": "learn", "title": "Learn graphs"})
    assert r["kept"]["title"] == "Onsite" and r["replaced"] is None
    assert [g["title"] for g in r["queue"]] == ["Onsite", "Learn graphs"]


def test_a_nearer_goal_still_replaces_the_current_one_and_says_so(home, monkeypatch, capsys):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00")
    monkeypatch.setenv("CAREERBREW_TEST_OWNER", "1")
    assert cli.main(["goals", "set", "Staff engineer", "--kind", "job-search", "--date", "2027-06-01"]) == 0
    capsys.readouterr()
    assert cli.main(["goals", "set", "Onsite", "--kind", "interview", "--date", "2026-12-14"]) == 0
    out = capsys.readouterr().out
    assert _queue() == [("Onsite", "interview", "2026-12-14")]
    assert [h["title"] for h in goals.load()["history"]] == ["Staff engineer"], "the replaced goal is kept in history"
    assert "upcoming goal set: Onsite" in out and "replaced: Staff engineer" in out


def test_setting_the_current_goal_again_edits_it(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00")
    goals.set_upcoming({"kind": "job-search", "title": "Staff engineer", "date": "2027-06-01"})
    r = goals.set_or_queue({"kind": "job-search", "title": "Staff engineer", "date": "2027-07-01"})
    assert [(g["title"], g["date"]) for g in r["queue"]] == [("Staff engineer", "2027-07-01")]
    assert r["kept"] is None and r["replaced"] is None, "a new date for the same goal is an edit"


def test_a_queued_goal_with_the_same_title_is_updated_not_doubled(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00")
    goals.set_queue([{"kind": "interview", "title": "Onsite", "date": "2026-12-14"}, {"kind": "job-search", "title": "Staff engineer", "date": "2027-06-01"}])
    r = goals.set_or_queue({"kind": "job-search", "title": "Staff engineer", "date": "2027-08-01"})
    assert [(g["title"], g["date"]) for g in r["queue"]] == [("Onsite", "2026-12-14"), ("Staff engineer", "2027-08-01")]
    assert r["upcoming"]["title"] == "Onsite"


def test_a_queued_goal_moved_before_the_current_one_replaces_it_once(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-07T09:00")
    goals.set_queue([{"kind": "interview", "title": "Onsite", "date": "2026-12-14"}, {"kind": "job-search", "title": "Staff engineer", "date": "2027-06-01"}])
    r = goals.set_or_queue({"kind": "job-search", "title": "Staff engineer", "date": "2026-12-10"})
    assert [(g["title"], g["date"]) for g in r["queue"]] == [("Staff engineer", "2026-12-10")]
    assert r["replaced"]["title"] == "Onsite"
