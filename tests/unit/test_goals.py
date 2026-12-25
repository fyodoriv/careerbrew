from datetime import date

import pytest

from careerbrew import cli, goals, machine, paths, store


def _today_tasks(plan):
    return [s["task"] for s in plan["schedule"]]


def test_cli_saves_past_goal(home, monkeypatch, capsys):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-02T09:00")
    monkeypatch.setenv("CAREERBREW_TEST_OWNER", "1")

    assert cli.main(["goals", "set", "Old", "--kind", "job-search", "--date", "2026-11-01"]) == 0
    assert "no upcoming goal" in capsys.readouterr().out
    saved = goals.load()
    assert [(g["title"], g["date"]) for g in saved["queue"]] == [("Old", "2026-11-01")]
    assert saved["upcoming"] is None


def test_setting_the_upcoming_goal_replans_today_with_study_first(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-19T09:00")
    r = goals.set_upcoming({"kind": "learn", "title": "Learn hashing", "topics": ["arrays and hashing"], "date": "2026-11-01", "minutes_per_day": 60})
    tasks = _today_tasks(r["plan"])
    assert tasks and all(t.startswith("goal:") for t in tasks[:2]), "study blocks come first"
    assert "goal:exercise" in tasks
    assert r["upcoming"]["minutes_per_day"] == 60


def test_changing_the_goal_changes_the_schedule_at_once(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-19T09:00")
    goals.set_upcoming({"kind": "learn", "title": "Learn hashing", "topics": ["arrays and hashing"]})
    r = goals.set_upcoming({"kind": "promotion", "title": "Promotion case", "topics": []})
    tasks = _today_tasks(r["plan"])
    assert "goal:promotion" in tasks and "goal:exercise" not in tasks
    assert [h["title"] for h in r["history"]] == ["Learn hashing"], "the old goal is kept in history"


def test_bad_goals_are_refused_with_a_clear_reason(home):
    with pytest.raises(goals.GoalError, match="kind"):
        goals.set_upcoming({"kind": "vacation", "title": "x"})
    with pytest.raises(goals.GoalError, match="title"):
        goals.set_upcoming({"kind": "learn", "title": " "})
    with pytest.raises(goals.GoalError, match="date"):
        goals.set_upcoming({"kind": "learn", "title": "x", "date": "next week"})
    with pytest.raises(goals.GoalError, match="minutes_per_day"):
        goals.set_upcoming({"kind": "learn", "title": "x", "minutes_per_day": 2000})


def test_long_term_goals_are_the_owners_list(home):
    d = goals.set_long_term([{"text": "Staff engineer by 2027", "by": "2027-06-30"}, {"text": "  "}])
    assert [g["text"] for g in d["long_term"]] == ["Staff engineer by 2027"]


def test_goal_day_is_light_review_and_corporate_machines_get_no_job_hunt_study(home, monkeypatch):
    goals.set_upcoming({"kind": "interview", "title": "Onsite", "company": "Datadog", "date": "2026-10-19"})
    [b] = goals.study_blocks(date(2026, 10, 19))
    assert b["id"] == "goal:review"
    monkeypatch.setattr(machine, "role", lambda: "corporate")
    assert goals.study_blocks(date(2026, 10, 10)) == []


def test_interview_goal_focus_follows_the_company_loop(home):
    goals.set_upcoming({"kind": "interview", "title": "Onsite", "company": "Datadog"})
    f = goals.focus()
    assert "exercise" in f["activities"] and "system-design" in f["activities"]
    assert "system design" in f["card_topics"]


def test_any_upcoming_goal_can_change_and_the_nearest_drives_the_plan(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-10-19T09:00")
    queue = [
        {"kind": "promotion", "title": "Promotion packet", "date": "2026-12-01"},
        {"kind": "learn", "title": "Learn hashing", "topics": ["arrays and hashing"], "date": "2026-10-25"},
        {"kind": "custom", "title": "Someday"},
    ]
    r = goals.set_queue(queue)
    assert r["upcoming"]["title"] == "Learn hashing", "the nearest dated goal drives the schedule"
    assert "goal:exercise" in [s["task"] for s in r["plan"]["schedule"]]
    edited = [{**g, "date": "2026-10-20"} if g["title"] == "Promotion packet" else g for g in r["queue"]]
    r = goals.set_queue(edited)
    assert r["upcoming"]["title"] == "Promotion packet", "moving a goal earlier makes it current"
    assert "goal:promotion" in [s["task"] for s in r["plan"]["schedule"]]
    assert [h["title"] for h in r["history"]] == ["Learn hashing"]
    assert goals._current(r["queue"], date(2026, 10, 22))["title"] == "Learn hashing", "when a goal's date passes, the next one takes over"
    assert goals._current(r["queue"], date(2026, 12, 2))["title"] == "Someday", "after every date passes, the undated goal is next"
    r = goals.remove(r["upcoming"]["id"])
    assert r["upcoming"]["title"] == "Learn hashing"
    with pytest.raises(goals.GoalError, match="same title"):
        goals.set_queue([{"kind": "learn", "title": "A"}, {"kind": "learn", "title": "A"}])


@pytest.mark.parametrize(
    "args,code,reason",
    [
        (["goals", "set", "Synthetic", "--kind", "learn"], 1, "only you set goals"),
        (["goals", "add-long-term", "Synthetic", "--by", "2028-10-01"], 1, "only you set goals"),
        (["approvals", "decide", "aaaa0001", "approved"], 1, "only you set goals"),
        (["work", "task", "Synthetic", "--source", "user"], 3, "only you add tasks directly"),
        (["connect", "outlook", "--client-id", "synthetic"], 3, "Outlook sign-in shows a one-time code"),
    ],
)
def test_piped_owner_switch_cannot_authorize_an_unmarked_home(home, monkeypatch, capsys, args, code, reason):
    from careerbrew import msauth

    root = home.with_name("ordinary")
    root.mkdir()
    monkeypatch.setenv("CAREERBREW_HOME", str(root))
    monkeypatch.setenv("CAREERBREW_TEST_OWNER", "1")
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-20T09:00:00")
    monkeypatch.setattr(msauth, "start", lambda *_: pytest.fail("unexpected device sign-in"))
    (root / ".plaintext").touch()
    (root / "goals.yaml").write_text("long_term: []\n")
    (root / "approvals.json").write_text('[{"id":"aaaa0001","status":"pending","title":"Synthetic"}]')

    def records():
        return {p: p.read_bytes() for p in root.rglob("*") if p.is_file()}

    before = records()
    assert cli.main(args) == code
    out = capsys.readouterr().out
    assert reason in out and "TEST_OWNER" not in out and "test-owner" not in out
    assert records() == before
    assert not root.with_name(".ordinary.careerbrew-test-owner").exists()


def test_owner_fixture_requires_both_switch_and_regular_marker(home, monkeypatch):
    marker = home.with_name(".data.careerbrew-test-owner")
    monkeypatch.delenv("CAREERBREW_TEST_OWNER", raising=False)
    assert not cli._test_owner()
    monkeypatch.setenv("CAREERBREW_TEST_OWNER", "1")
    assert cli._test_owner()
    marker.write_text("unrelated")
    assert not cli._test_owner()
    marker.unlink()
    empty = home.with_name("empty")
    empty.touch()
    marker.symlink_to(empty)
    assert not cli._test_owner()
    marker.unlink()
    marker.touch()
    home.symlink_to(home.parent, target_is_directory=True)
    assert not cli._test_owner()


def test_the_day_studies_first_until_the_plans_first_application_week(home):
    goals.set_upcoming({"kind": "job-search", "title": "New job", "date": "2027-06-01"})
    applies = ["goal:applications", "goal:exercise", "goal:cards"]
    assert [b["id"] for b in goals.study_blocks(date(2027, 1, 5))] == applies, "no saved plan"
    weeks = [{"week": 1, "date": "2027-01-04", "stage": "Study", "hours": 5}, {"week": 2, "date": "2027-01-18", "stage": "Warm-up", "hours": 5}]
    store.write_json(paths.sub("out", "reports", "job-switch-2026-12-01.json"), {"version": 1, "weeks": weeks})
    for day, blocks in ((date(2027, 1, 5), applies[1:]), (date(2027, 1, 18), applies), (date(2027, 1, 26), applies)):
        assert [b["id"] for b in goals.study_blocks(day)] == blocks, day
