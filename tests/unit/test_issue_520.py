"""Issue #520: explicit active/inactive project status, archive compatibility, and session admission."""

import json
import urllib.request
from datetime import date

import pytest

from careerbrew import actions, cli, events, server, store
from careerbrew.work import projects, promises, sessions


@pytest.fixture
def clock(home, monkeypatch):
    def at(iso):
        monkeypatch.setenv("CAREERBREW_NOW", iso)

    at("2026-12-10T09:00+00:00")
    return at


def _cli_json(capsys, *argv):
    assert cli.main(list(argv)) == 0
    return json.loads(capsys.readouterr().out)


@pytest.mark.parametrize("already_open", [False, True])
def test_archived_project_refuses_session_until_reactivated(home, already_open):
    projects.add("sample")
    if already_open:
        sessions.open_session("sample", "sample-session")
    before = sessions.listing()
    projects.archive("sample")
    with pytest.raises(sessions.SessionError, match="work project unarchive"):
        sessions.open_session("sample", "sample-session")
    assert sessions.listing() == before
    projects.archive("sample", on=False)
    resumed = sessions.open_session("sample", "sample-session")
    assert resumed["id"] == "sample-session"
    assert resumed["reused"] is already_open


def test_deactivate_requires_a_one_line_reason_and_activate_restores_sessions(clock, capsys):
    projects.add("sample")
    for bad in ("", "   ", "two\nlines", "x" * 501):
        with pytest.raises(projects.ProjectError, match="one-line reason of 1 to 500"):
            projects.archive("sample", on=True, reason=bad, project_only=True)
    assert projects.list_rows()[0]["status"] == "active"

    assert cli.main(["work", "project", "deactivate", "sample", "--reason", "paused for the quarter"]) == 0
    assert "sample is now inactive" in capsys.readouterr().out
    (row,) = projects.list_rows(business=True)
    assert row["status"] == "inactive"
    assert row["status_reason"] == "paused for the quarter"
    assert row["status_since"] == "2026-12-10"
    assert row["archived"] is True
    with pytest.raises(sessions.SessionError, match="work project activate"):
        sessions.open_session("sample", "sample-session")

    clock("2026-12-11T09:00+00:00")
    assert cli.main(["work", "project", "activate", "sample"]) == 0
    assert "sample is now active" in capsys.readouterr().out
    (row,) = projects.list_rows(business=True)
    assert (row["status"], row["status_reason"], row["status_since"], row["archived"]) == ("active", "", "2026-12-11", False)
    assert sessions.open_session("sample", "sample-session")["reused"] is False

    clock("2026-12-12T09:00+00:00")
    projects.archive("sample", on=True, reason="paused again", project_only=True)
    projects.archive("sample", on=True, reason="still paused", project_only=True)
    assert projects.list_rows()[0]["status_since"] == "2026-12-12"


def test_legacy_archived_and_active_records_project_status_and_yaml_dates(clock, capsys):
    store.write_yaml(
        projects.path(),
        {
            "projects": {
                "old-archived": {
                    "created_at": "2026-10-01T09:00:00+00:00",
                    "archived_at": "2026-11-03T14:30:00+00:00",
                    "memory": "",
                    "stale_after_days": 7,
                    "sources": [],
                    "tasks": [],
                },
                "old-active": {
                    "created_at": "2026-10-02T09:00:00+00:00",
                    "memory": "",
                    "stale_after_days": 7,
                    "sources": [],
                    "tasks": [],
                },
                "hand-edited": {
                    "created_at": "2026-10-02T09:00:00+00:00",
                    "status": "inactive",
                    "status_reason": "waiting on legal",
                    "status_since": date(2026, 11, 5),
                    "memory": "",
                    "stale_after_days": 7,
                    "sources": [],
                    "tasks": [],
                },
            }
        },
    )
    rows = {r["name"]: r for r in projects.list_rows(business=True)}
    assert (rows["old-archived"]["status"], rows["old-archived"]["status_reason"], rows["old-archived"]["status_since"]) == ("inactive", "archived", "2026-11-03")
    assert (rows["old-active"]["status"], rows["old-active"]["status_reason"], rows["old-active"]["status_since"]) == ("active", "", "2026-10-02")
    assert (rows["hand-edited"]["status"], rows["hand-edited"]["status_since"]) == ("inactive", "2026-11-05")

    inactive = _cli_json(capsys, "work", "project", "list", "--status", "inactive", "--json")
    assert [(p["name"], p["status_since"]) for p in inactive] == [("hand-edited", "2026-11-05"), ("old-archived", "2026-11-03")]
    json.dumps(inactive)
    with pytest.raises(sessions.SessionError, match="work project activate"):
        sessions.open_session("old-archived", "old-session")

    projects.archive("old-archived", on=False)
    assert projects.status_fields(projects.records()["old-archived"]) == {"status": "active", "status_reason": "", "status_since": "2026-12-10"}


def test_free_text_reason_requires_business_access_and_stays_out_of_events(clock, capsys, monkeypatch):
    emitted = []
    monkeypatch.setattr(events, "emit", lambda name, **fields: emitted.append((name, fields)))
    projects.add("sample")
    projects.archive("sample", on=True, reason="secret pause reason", project_only=True)
    projects.add("plain-archived")
    projects.archive("plain-archived")

    for row in projects.list_rows(business=False):
        assert row["status"] == "inactive"
    by_name = {r["name"]: r for r in projects.list_rows(business=False)}
    assert by_name["sample"]["status_reason"] == ""
    assert by_name["plain-archived"]["status_reason"] == "archived"
    watched = {r["name"]: r for r in projects.watch_list(active=False, business=False)}
    assert watched["sample"]["status_reason"] == ""

    listed = _cli_json(capsys, "work", "project", "list", "--status", "inactive", "--json")
    assert {r["name"]: r["status_reason"] for r in listed} == {"plain-archived": "archived", "sample": ""}
    cli.main(["work", "project", "list", "--status", "inactive"])
    assert "secret pause reason" not in capsys.readouterr().out

    owner = actions.run("work.project.list", {"status": "inactive", "json": True})
    assert owner["exit"] == 0
    assert "secret pause reason" in owner["output"]
    assert "secret pause reason" not in json.dumps(emitted)


def test_promise_closure_keeps_its_own_meaning(clock, capsys):
    name = promises.add("Send the synthetic rollout notes", to="Sam", due="2026-12-11")
    promises.close(name, "dropped")
    with pytest.raises(projects.ProjectError, match="use the promise commands"):
        projects.archive(name, on=True, reason="pause", project_only=True)
    with pytest.raises(projects.ProjectError, match="use the promise commands"):
        projects.archive(name, on=False, project_only=True)

    projects.archive(name)
    assert projects.records()[name]["promise"]["closed"] == "dropped"
    assert "status" not in projects.records()[name]

    projects.archive(name, on=False)
    assert "closed" not in projects.records()[name]["promise"]
    projects.archive(name)
    assert projects.records()[name]["promise"]["closed"] == "done"

    projects.add("rollout-helper")
    projects.archive("rollout-helper", on=True, reason="paused", project_only=True)
    assert projects.overlaps_inactive("rollout-notes", "") is True
    promises.add("Look into the rollout notes")
    only_promise = promises.add("Check the billing dashboards")
    projects.archive(only_promise)
    assert projects.overlaps_inactive("billing-dashboards", "") is False


def test_prep_project_deactivate_waits_for_gates_unless_forced(clock):
    projects.add("event-prep", kind="prep", event_on="2026-12-15")
    with pytest.raises(projects.ProjectError, match="gate\\(s\\) open"):
        projects.archive("event-prep", on=True, reason="paused", project_only=True)
    assert projects.status_fields(projects.records()["event-prep"])["status"] == "active"
    projects.archive("event-prep", on=True, force=True, reason="event cancelled", project_only=True)
    assert projects.status_fields(projects.records()["event-prep"])["status"] == "inactive"
    projects.archive("event-prep", on=False, project_only=True)
    assert projects.status_fields(projects.records()["event-prep"])["status"] == "active"


def test_project_add_warns_when_name_or_parent_overlaps_an_inactive_project(clock, capsys):
    projects.add("payments", group="q4")
    projects.add("payments-api", parent="payments")
    projects.archive("payments-api", on=True, reason="paused", project_only=True)
    projects.add("active-search")

    assert cli.main(["work", "project", "add", "payments-ui"]) == 0
    assert "overlaps an inactive project" in capsys.readouterr().out

    assert cli.main(["work", "project", "add", "fresh-child", "--parent", "payments-api"]) == 0
    assert "overlaps an inactive project" in capsys.readouterr().out

    assert cli.main(["work", "project", "add", "sibling", "--parent", "payments"]) == 0
    assert "overlaps an inactive project" in capsys.readouterr().out

    assert cli.main(["work", "project", "add", "active-search-v2"]) == 0
    assert "overlaps" not in capsys.readouterr().out

    assert cli.main(["work", "project", "add", "unrelated", "--parent", "none"]) == 0
    assert "overlaps" not in capsys.readouterr().out


def test_list_status_filters_and_empty_inactive_listing(clock, capsys):
    assert cli.main(["work", "project", "list", "--status", "inactive"]) == 0
    assert capsys.readouterr().out.strip() == "no inactive projects"
    assert _cli_json(capsys, "work", "project", "list", "--status", "inactive", "--json") == []

    projects.add("one")
    projects.add("two")
    projects.archive("two", on=True, reason="paused", project_only=True)
    assert [r["name"] for r in _cli_json(capsys, "work", "project", "list", "--json")] == ["one"]
    assert [r["name"] for r in _cli_json(capsys, "work", "project", "list", "--status", "active", "--json")] == ["one"]
    assert [r["name"] for r in _cli_json(capsys, "work", "project", "list", "--status", "inactive", "--json")] == ["two"]
    assert [r["name"] for r in _cli_json(capsys, "work", "project", "list", "--status", "all", "--json")] == ["one", "two"]
    assert [r["name"] for r in _cli_json(capsys, "work", "project", "list", "--all", "--json")] == ["one", "two"]

    for flag in ("--all", "--active"):
        with pytest.raises(SystemExit) as exc:
            cli.main(["work", "project", "list", "--status", "active", flag])
        assert exc.value.code == 2
        capsys.readouterr()


def test_work_projects_api_lists_each_project_once_and_refreshes_after_actions(clock):
    projects.add("active-one", title="Active title", group="q4")
    projects.record_update("active-one", "team", "Saw a change")
    projects.add("paused-one")
    projects.archive("paused-one", on=True, reason="waiting on legal", project_only=True)
    legacy = projects.new_record()
    legacy["archived_at"] = "2026-11-03T10:00:00+00:00"
    for key in ("status", "status_reason", "status_since"):
        legacy.pop(key, None)
    every = projects.records()
    every["legacy-archived"] = legacy
    store.write_yaml(projects.path(), {"projects": every})
    promises.add("Send the synthetic notes")

    srv, _t = server.serve_in_thread(0, "tok")
    port = srv.server_address[1]

    def get(path):
        req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers={"X-Careerbrew-Token": "tok", "Host": f"127.0.0.1:{port}"})
        with urllib.request.urlopen(req, timeout=30) as r:
            return json.loads(r.read()), r.headers.get("X-Careerbrew-Cache")

    try:
        first, cache = get("/api/work/projects")
        assert cache == "miss"
        again, cache = get("/api/work/projects")
        assert cache == "hit" and again == first
        rows = {p["name"]: p for p in first["projects"]}
        assert list(rows) == ["active-one", "legacy-archived", "paused-one"]
        assert (rows["active-one"]["status"], rows["active-one"]["title"], rows["active-one"]["group"]) == ("active", "Active title", "q4")
        assert rows["active-one"]["last_update"] == "2026-12-10T09:00:00+00:00"
        assert (rows["paused-one"]["status"], rows["paused-one"]["status_reason"], rows["paused-one"]["status_since"]) == ("inactive", "waiting on legal", "2026-12-10")
        assert (rows["legacy-archived"]["status"], rows["legacy-archived"]["status_reason"], rows["legacy-archived"]["status_since"]) == ("inactive", "archived", "2026-11-03")

        assert actions.run("work.project.activate", {"name": "paused-one"})["exit"] == 0
        refreshed, cache = get("/api/work/projects")
        assert cache == "miss"
        by_name = {p["name"]: p for p in refreshed["projects"]}
        assert by_name["paused-one"]["status"] == "active"
        assert by_name["paused-one"]["status_reason"] == ""

        assert actions.run("work.project.deactivate", {"name": "active-one", "reason": "paused from the page"})["exit"] == 0
        after, _ = get("/api/work/projects")
        by_name = {p["name"]: p for p in after["projects"]}
        assert (by_name["active-one"]["status"], by_name["active-one"]["status_reason"]) == ("inactive", "paused from the page")
    finally:
        srv.shutdown()
        srv.server_close()
