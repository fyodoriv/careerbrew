"""US-115: the main session's day page. Synthetic sessions, PRs and asks only."""

from __future__ import annotations

import io
import json

import pytest

from careerbrew import cli, report, runs
from careerbrew.work import daypage, sessions

CANARY = "zq-daypage-canary-7"


def _host(**extra):
    doc = {
        "sessions": [
            {"id": "h-run", "title": "alpha", "cwd": "/w/alpha", "branch": "feat/a", "pr": "https://github.com/example/alpha/pull/3", "ci": "pending", "running": True, "last": f"building {CANARY}", "waits": "CI", "deadline": "14:00"},
            {"id": "h-idle", "title": "beta"},
        ],
        "merged": [{"repo": "alpha", "number": 2, "url": "https://github.com/example/alpha/pull/2", "kind": "feat"}],
        "decisions": [f"keep the {CANARY} plan"],
    }
    doc.update(extra)
    return doc


def _row(ident, project, attention, questions=0):
    return {"id": ident, "project": project, "attention": attention, "questions": questions, "handoff": "", "handoff_link": "", "activity": {"status": "none", "at": "", "events": 0, "title": ""}}


@pytest.mark.parametrize(
    ("doc", "says"),
    [
        ("not json", "not valid JSON"),
        ("[]", "input: must be an object"),
        ({"merged": []}, "missing 'sessions'"),
        ({"sessions": [], "extra": 1}, "unknown key"),
        ({"sessions": [{"id": "a", "title": "t", "color": "red"}]}, "sessions[0]: unknown key"),
        ({"sessions": [{"id": "a"}]}, "missing 'title'"),
        ({"sessions": [{"id": "a", "title": 3}]}, "sessions[0].title: must be a string"),
        ({"sessions": [{"id": "a", "title": "t", "running": "yes"}]}, "running: must be true or false"),
        ({"sessions": [{"id": "a", "title": "x" * 121}]}, "longer than 120"),
        ({"sessions": [{"id": "a", "title": "two\nlines"}]}, "one line"),
        ({"sessions": [{"id": "a b", "title": "t"}]}, "sessions[0].id"),
        ({"sessions": [{"id": "a", "title": "t"}, {"id": "a", "title": "u"}]}, "listed twice"),
        ({"sessions": [{"id": "a", "title": "t", "ci": "green"}]}, "sessions[0].ci"),
        ({"sessions": [{"id": "a", "title": "t", "pr": "javascript:alert(1)"}]}, "https:// link"),
        ({"sessions": [], "merged": [{"repo": "r", "number": "2", "url": "https://x.example/2", "kind": "feat"}]}, "positive whole number"),
        ({"sessions": [], "merged": [{"repo": "r", "number": 2, "url": "https://x.example/2", "kind": "docs"}]}, "merged[0].kind"),
        ({"sessions": [], "decisions": [5]}, "decisions[0]: must be a string"),
        ({"sessions": [{"id": f"s{n}", "title": "t"} for n in range(201)]}, "more than 200"),
    ],
)
def test_the_host_document_is_checked_strictly(doc, says):
    with pytest.raises(daypage.PageInputError, match=None) as e:
        daypage.parse(doc if isinstance(doc, str) else json.dumps(doc))
    assert says in str(e.value)


def test_an_error_never_echoes_the_bad_value():
    with pytest.raises(daypage.PageInputError) as e:
        daypage.parse(json.dumps({"sessions": [{"id": "a", "title": CANARY * 20}]}))
    assert CANARY not in str(e.value)


def test_sessions_sort_now_soon_working_done_and_merge_by_id():
    host = daypage.parse(json.dumps(_host()))
    rows = [_row("h-idle", "beta", "done"), _row("cb-only", "gamma", "soon"), _row("h-run", "alpha", "now", questions=1)]
    asks = [{"id": "q1", "step": sessions.step_of("h-run"), "text": "approve the plan?"}]
    model = daypage.build(host, rows, asks)
    got = [(s["id"], s["attention"], s["source"]) for s in model["sessions"]]
    # careerbrew's attention wins; running does not lift past an open ask; a careerbrew-only session is listed too
    assert got == [("h-run", "now", "both"), ("cb-only", "soon", "careerbrew"), ("h-idle", "done", "both")]
    assert model["sessions"][0]["ask"] == "approve the plan?"
    assert model["counts"] == {"now": 1, "soon": 1, "working": 0, "done": 1}


def test_a_running_host_session_lifts_careerbrews_state_to_working_unless_an_ask_is_open():
    host = daypage.parse(json.dumps(_host()))
    model = daypage.build(host, [_row("h-run", "alpha", "soon")], [])
    by = {s["id"]: s["attention"] for s in model["sessions"]}
    assert by == {"h-run": "working", "h-idle": "soon"}  # host-only and not running: soon


def test_a_host_only_session_is_working_when_running_else_soon():
    model = daypage.build(daypage.parse(json.dumps(_host())), [], [])
    assert [(s["id"], s["attention"]) for s in model["sessions"]] == [("h-idle", "soon"), ("h-run", "working")]


def test_the_page_escapes_every_cell_and_the_summary_holds_no_business_text():
    host = _host(sessions=[{"id": "x", "title": f"<script>{CANARY}</script>", "pr": "https://github.com/example/a/pull/9", "running": True}])
    model = daypage.build(daypage.parse(json.dumps(host)), [], [{"id": "q2", "step": "session:x", "text": f"<img src=x> {CANARY}"}])
    r = runs.day_sessions(model, "2026-11-29")
    page = report.render(r)
    assert "<script>" not in page and "<img" not in page
    assert "&lt;script&gt;" in page
    assert 'href="https://github.com/example/a/pull/9" target="_blank" rel="noopener"' in page
    assert CANARY not in json.dumps(report.summary(r))
    assert [h["label"] for h in report.summary(r)["done"]] == []


def test_a_table_link_keeps_only_an_http_href():
    t = report.Table("T", ["a"], [[("click", "javascript:alert(1)")]])
    page = report.render(report.Run("t-run", "T", tables=[t]))
    assert "javascript:" not in page and "<td>click</td>" in page


def test_a_page_without_tables_keeps_its_three_sections():
    page = report.render(report.Run("t-run", "T"))
    assert 'href="#h-blockers">Blockers (0)' in page and "No blockers." in page


def test_merged_change_is_shown_only_with_a_before_number():
    model = daypage.build(daypage.parse(json.dumps(_host())), [], [])
    assert "merged_change_pct" not in runs.day_sessions(model, "2026-11-29").counts
    assert runs.day_sessions(model, "2026-11-29", before_merged=2).counts["merged_change_pct"] == -50


def test_the_cli_writes_one_page_and_refuses_bad_input(monkeypatch, capsys):
    monkeypatch.setattr("sys.stdin", io.StringIO(json.dumps(_host())))
    assert cli.main(["day", "sessions-page"]) == 0
    out = capsys.readouterr().out
    assert "page: " in out and "day-sessions: ok" in out and CANARY not in out
    monkeypatch.setattr("sys.stdin", io.StringIO(json.dumps({"sessions": [], "bad": CANARY})))
    assert cli.main(["day", "sessions-page"]) == 2
    assert "unknown key" in capsys.readouterr().out


def test_the_days_artifact_link_is_saved_and_read_back(capsys):
    assert cli.main(["day", "sessions-page", "--show-url"]) == 1
    assert cli.main(["day", "sessions-page", "--save-url", "https://claude.ai/artifact/example-1"]) == 0
    capsys.readouterr()
    assert cli.main(["day", "sessions-page", "--show-url"]) == 0
    assert capsys.readouterr().out.strip() == "https://claude.ai/artifact/example-1"
    assert cli.main(["day", "sessions-page", "--save-url", "http://not-https.example"]) == 2
