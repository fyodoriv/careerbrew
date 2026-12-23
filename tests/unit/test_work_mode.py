"""US-124: `/work` is the one main command; `day run --json` names the tracks it runs from the machine and settings.

Synthetic data only: the conftest gives every test its own data folder.
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from careerbrew import cli, goals, machine, plugins
from careerbrew.workday import mode
from careerbrew.workday import plan as workday_plan

ROOT = Path(__file__).resolve().parents[2]


def ids(result: dict) -> list[str]:
    return [t["id"] for t in result["tracks"]]


# 1. The decision table: facts in, tracks out (pure, no reads).


@pytest.mark.parametrize(
    ("facts", "want"),
    [
        ({"role": "corporate", "plugins": 0, "plugin_problem": False, "job_search": False}, ["corporate-setup", "work-day"]),
        ({"role": "corporate", "plugins": 1, "plugin_problem": False, "job_search": False}, ["work-day"]),
        ({"role": "corporate", "plugins": 1, "plugin_problem": True, "job_search": False}, ["corporate-setup", "work-day"]),
        ({"role": "corporate", "plugins": 1, "plugin_problem": False, "job_search": True}, ["work-day"]),
        ({"role": "personal", "plugins": 0, "plugin_problem": False, "job_search": False}, ["indie"]),
        ({"role": "personal", "plugins": 0, "plugin_problem": False, "job_search": True}, ["job-switch", "indie"]),
        ({"role": "personal", "plugins": 2, "plugin_problem": False, "job_search": False}, ["indie"]),
    ],
    ids=["corporate-no-plugin", "corporate-plugin", "corporate-refused-plugin", "corporate-never-job-switch", "personal", "personal-searching", "personal-ignores-plugins"],
)
def test_the_machine_and_settings_pick_the_tracks_in_order(facts, want):
    got = mode.decide(**facts)
    assert ids(got) == want
    every = set(mode.TRACKS) - (set(mode.PERSONAL_ONLY) if facts["role"] == "corporate" else set())
    assert set(ids(got)) | {s["track"] for s in got["skipped"]} == every, "each track is either run or skipped with a reason"
    assert all(s["why"] for s in got["skipped"]) and all(t["why"] for t in got["tracks"])


def test_a_corporate_machine_names_no_personal_only_track():
    got = mode.decide(role="corporate", plugins=1, plugin_problem=False, job_search=True)
    assert not {s["track"] for s in got["skipped"]} & set(mode.PERSONAL_ONLY)
    assert not set(got["arguments"].values()) & set(mode.PERSONAL_ONLY)
    for word in ("job", "interview", "indie"):
        assert word not in json.dumps(got), word
    assert "interview" in mode.decide(role="personal", plugins=0, plugin_problem=False, job_search=False)["arguments"]


@pytest.mark.parametrize(
    ("role", "argument", "want"),
    [
        ("personal", "indie", ["indie"]),
        ("personal", "learn the payments repo", ["learn"]),
        ("personal", "STUDY", ["job-switch"]),
        ("corporate", "setup", ["corporate-setup"]),
        ("corporate", "learn onboarding", ["learn"]),
        ("personal", "end of day", ["indie"]),
        ("personal", "plan the revamp", ["plan"]),
    ],
)
def test_an_argument_that_names_a_track_runs_it_alone(role, argument, want):
    got = mode.decide(role=role, plugins=1, plugin_problem=False, job_search=False, argument=argument)
    assert ids(got) == want
    assert got["argument"] == argument
    assert got["refused"] == ""


@pytest.mark.parametrize("argument", ["indie", "job", "interview prep", "plan"])
def test_a_corporate_machine_refuses_a_personal_only_track_and_keeps_its_plan(argument):
    got = mode.decide(role="corporate", plugins=1, plugin_problem=False, job_search=False, argument=argument)
    assert ids(got) == ["work-day"], "the refused argument does not replace the corporate plan"
    assert "personal-only" in got["refused"]


def test_every_track_names_its_skills_start_command_and_done_line():
    for tid, track in mode.TRACKS.items():
        assert track["skills"] and all(s.endswith("/SKILL.md") for s in track["skills"]), tid
        for s in track["skills"]:
            assert (ROOT / s.replace("$(careerbrew where)/", "")).is_file(), f"{tid}: {s} is missing"
        assert track["start"].startswith("careerbrew "), tid
        assert track["done_when"], tid
    assert set(mode.ARGUMENTS.values()) == set(mode.TRACKS), "every track can be asked for by name"


# 2. The facts come from this machine's data (current) and reach `day run --json`.


@pytest.fixture
def home(home, monkeypatch):
    # Extends the conftest `home` (scratch data folder); a plain override would drop it and use the repo's private/.
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-02T10:00+00:00")
    cli.main(["init"])
    return home


def test_a_new_personal_machine_runs_indie_only(home):
    assert ids(mode.current()) == ["indie"]


def test_a_job_search_goal_ahead_adds_the_study_session_first(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_TEST_OWNER", "1")
    assert cli.main(["goals", "set", "Staff engineer", "--kind", "job-search", "--date", "2027-03-01"]) == 0
    assert ids(mode.current()) == ["job-switch", "indie"]


def test_a_past_job_search_goal_does_not_count(home):
    goals.set_queue([{"title": "Old search", "kind": "job-search", "date": "2026-11-01"}])
    assert [g["kind"] for g in goals.load()["queue"]] == ["job-search"], "the past goal is saved"
    assert ids(mode.current()) == ["indie"]


def test_search_start_alone_turns_the_study_session_on(home):
    assert cli.main(["jobs", "search-start"]) == 0
    assert ids(mode.current()) == ["job-switch", "indie"]


def test_corporate_machine_with_and_without_a_plugin(home, monkeypatch):
    assert cli.main(["machine", "set", "corporate", "--label", "synthetic"]) == 0
    assert machine.role() == "corporate"
    assert ids(mode.current()) == ["corporate-setup", "work-day"]
    monkeypatch.setattr(plugins, "installed", lambda **_: [{"name": "synthetic"}])
    assert ids(mode.current()) == ["work-day"]

    def refused(**_):
        raise plugins.PluginError("synthetic refusal")

    monkeypatch.setattr(plugins, "installed", refused)
    got = mode.current()
    assert ids(got) == ["corporate-setup", "work-day"]
    assert "refused" in got["tracks"][0]["why"]


def test_day_run_json_carries_the_mode(home, capsys):
    assert workday_plan.build()["mode"]["tracks"][0]["id"] == "indie"
    assert cli.main(["day", "run", "--json"]) == 0
    out = json.loads(capsys.readouterr().out)
    assert [t["id"] for t in out["mode"]["tracks"]] == ["indie"]
    assert out["mode"]["arguments"]["learn"] == "learn"


# 3. One command: `/work` is the only career-work entry and routes by the mode.


def test_work_is_the_one_career_command_and_routes_by_mode():
    names = {p.name for p in (ROOT / "commands").glob("*.md")}
    assert "work.md" in names
    assert not names & {"indie.md", "careerbrew-corporate.md", "careerbrew-learn.md"}, "the old entry commands are tracks of /work now"
    text = (ROOT / "commands" / "work.md").read_text()
    assert "careerbrew day run --json" in text and "`mode`" in text
    for track, info in mode.TRACKS.items():
        assert f"`{track}`" in text, f"/work names the {track} track"
        for skill in info["skills"]:
            assert skill.rsplit("/skills/", 1)[1] in text, f"/work loads {skill} for {track}"


def test_each_track_has_its_section_and_work_keeps_command_headroom():
    tracks = (ROOT / "skills" / "careerbrew-work-day" / "tracks.md").read_text()
    for track in mode.TRACKS:
        assert f"## `{track}`" in tracks, f"tracks.md explains the {track} track"
    work = (ROOT / "commands" / "work.md").read_bytes()
    assert len(work) <= 7000, f"/work uses {len(work)} bytes of its 7,000-byte budget. Move track details into tracks.md."
    assert "skills/careerbrew-work-day/tracks.md" in work.decode()


# 4. `/work <words>` reaches careerbrew through CAREERBREW_WORK_ARGS, so the refusal is careerbrew's, not the agent's.


def test_work_args_reach_day_run_and_a_corporate_machine_refuses_indie(home, monkeypatch, capsys):
    assert cli.main(["machine", "set", "corporate", "--label", "synthetic"]) == 0
    capsys.readouterr()  # drop the "role set" line so only the plan's JSON is read
    monkeypatch.setenv(mode.ARGS_ENV, "indie my-bet")
    assert cli.main(["day", "run", "--json"]) == 0
    got = json.loads(capsys.readouterr().out)["mode"]
    assert got["argument"] == "", "a refused word is in `refused` only"
    assert "`indie`" in got["refused"] and "personal-only" in got["refused"]
    assert [t["id"] for t in got["tracks"]] == ["corporate-setup", "work-day"]


def test_work_args_pick_one_track_on_a_personal_machine(home, monkeypatch):
    monkeypatch.setenv(mode.ARGS_ENV, "learn the payments repo")
    got = mode.current()
    assert ids(got) == ["learn"] and got["refused"] == ""


def test_a_corporate_machine_never_reads_job_search_state(home, monkeypatch):
    assert cli.main(["machine", "set", "corporate", "--label", "synthetic"]) == 0

    def forbidden():
        raise AssertionError("a corporate machine read job-search state")

    monkeypatch.setattr(mode, "job_search_active", forbidden)
    assert ids(mode.current()) == ["corporate-setup", "work-day"]


def test_a_malformed_goal_row_never_breaks_the_plan(home, monkeypatch):
    monkeypatch.setattr(goals, "load", lambda: {"queue": ["not a goal", {"kind": "job-search"}]})
    assert ids(mode.current()) == ["job-switch", "indie"], "the undated job-search goal still counts; the bad row is skipped"


# 5. Boundaries: today's date, the interview kind, empty and unknown words, and corporate tracks asked for on a personal machine.


def test_a_job_search_goal_dated_today_still_counts(home):
    goals.set_queue([{"title": "Today", "kind": "job-search", "date": "2026-12-02"}])
    assert ids(mode.current()) == ["job-switch", "indie"]


def test_a_job_search_goal_dated_yesterday_does_not_count(home):
    goals.set_queue([{"title": "Yesterday", "kind": "job-search", "date": "2026-12-01"}])
    assert ids(mode.current()) == ["indie"]


def test_an_interview_goal_ahead_turns_the_study_session_on(home):
    goals.set_queue([{"title": "Onsite", "kind": "interview", "date": "2026-12-20"}])
    assert ids(mode.current()) == ["job-switch", "indie"]


def test_a_goal_of_another_kind_does_not_turn_the_study_session_on(home):
    goals.set_queue([{"title": "Ship it", "kind": "promotion", "date": "2026-12-20"}])
    assert ids(mode.current()) == ["indie"]


@pytest.mark.parametrize("argument", ["", "   ", "foo bar", "review", "end of day"])
def test_empty_unknown_and_pass_through_words_keep_the_default_plan(argument):
    got = mode.decide(role="personal", plugins=0, plugin_problem=False, job_search=True, argument=argument)
    assert ids(got) == ["job-switch", "indie"]
    assert got["refused"] == ""
    assert got["argument"] == argument.strip()


@pytest.mark.parametrize(("argument", "want"), [("setup", ["corporate-setup"]), ("work", ["work-day"]), ("day", ["work-day"])])
def test_a_personal_machine_may_ask_for_a_corporate_track_by_name(argument, want):
    """A rehearsal on a personal machine (US-40) asks for the corporate tracks by name; only personal tracks are refused on a corporate machine."""
    got = mode.decide(role="personal", plugins=0, plugin_problem=False, job_search=False, argument=argument)
    assert ids(got) == want and got["refused"] == ""


@pytest.mark.parametrize("argument", ["study", "indie", "job", "interview prep", "plan"])
def test_every_personal_word_is_refused_on_a_corporate_machine_and_each_track_is_run_or_skipped(argument):
    got = mode.decide(role="corporate", plugins=0, plugin_problem=False, job_search=False, argument=argument)
    assert ids(got) == ["corporate-setup", "work-day"] and "personal-only" in got["refused"]
    assert got["argument"] == "", "a refused word is in `refused` only"
    named = set(ids(got)) | {s["track"] for s in got["skipped"]}
    assert not named & {"indie", "job-switch", "plan"} and named == set(mode.TRACKS) - set(mode.PERSONAL_ONLY)


@pytest.mark.parametrize("argument", ["indie.", "Indie,", "job!"])
def test_punctuation_after_the_first_word_still_names_the_track(argument):
    got = mode.decide(role="corporate", plugins=1, plugin_problem=False, job_search=False, argument=argument)
    assert "personal-only" in got["refused"] and ids(got) == ["work-day"]


def test_corporate_with_a_refused_plugin_and_a_job_goal_still_never_runs_job_switch():
    got = mode.decide(role="corporate", plugins=1, plugin_problem=True, job_search=True)
    assert ids(got) == ["corporate-setup", "work-day"]


def test_work_tells_the_agent_to_quote_its_words_before_the_shell_sees_them():
    text = (ROOT / "commands" / "work.md").read_text()
    assert "CAREERBREW_WORK_ARGS=" in text and "single quotes" in text, "/work words go to the shell quoted, never raw"
