"""Record what the pinned Python `day/log.py` returns for synthetic inputs.

Run from the repository root:

    uv run python tests/oracles/record_day_log.py

It writes `log_parts.json`, `log_detail.json` and `pm_report.json` to
`crates/day/tests/fixtures/`, and `day_log.json` to `crates/cbcli/tests/fixtures/`
(`careerbrew day log` from a later pin, replayed by `crates/cbcli/tests/day_log.rs`, #1368). `crates/day/tests/log_parts.rs`, `log_detail.rs`
and `pm_report.rs` replay them against the Rust port (#1073).
`scripts/step-oracle.sh` records command runs only, so library functions
have this recorder. The pin is the same frozen tree.
"""

import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
from datetime import date
from pathlib import Path
from zoneinfo import ZoneInfo

PIN = "75c94762b77ba1e2d16a9cf10c5387bf71d2f06c"
ROOT = Path(__file__).resolve().parents[2]
DAY_LOG_PIN = "b7ae17b20b8c2bf04fd59fd70c0e352587a02b17"
FIXTURES = ROOT / "crates/day/tests/fixtures"


def answer(call, *args):
    """The returned value, or the name of the error Python raises."""
    try:
        return {"want": call(*args)}
    except Exception as error:  # noqa: BLE001 (the error is the recorded answer)
        return {"error": type(error).__name__}


def cases(call, inputs):
    return [{"input": value, **answer(call, *value)} for value in inputs]


def row(noun, title="", **more):
    return {"noun": noun, "title": title, "repo": "", "reviews": 0, **more}


def without(item, key):
    return {name: value for name, value in item.items() if name != key}


def meeting(ident, title="Design", **more):
    return {"id": ident, "kind": "meeting", "led": True, "title": title, **more}


def notes(ident, thread, **more):
    return {"id": ident, "kind": "meeting-notes", "thread": thread, **more}


def log_parts(log, project_priority):
    ticket = project_priority.ticket_pattern([], [])

    text = [[value] for value in [None, False, True, 0, 0.0, -0.0, 1.5, 7, "", "x", [], {}, [None, True, "a'b"], {"a": [1]}]]
    refs = [["PROJ-12 and #3, proj-1", "see #3, OPS-7 é#4 #5a"], ["", "#1 #1"]]
    links = [
        [[{"id": "a", "url": "u"}, {"id": "b", "url": ""}]],
        [[{"id": "a", "url": "u"}, {"url": "w"}]],
        [[{"id": None, "url": "u"}, {"id": 4, "url": 0}]],
    ]
    plain = [
        [title, 30]
        for title in [
            "fix(cache): Speed up the index for PROJ-12",
            "Add UTF-8 names (#4, PR #5) in",
            "ÉCOLE guide t0001",
            "École guide",
            "E\u0301cole guide with cafe\u0301",
            "Write a very long guide about the cache and its index layout",
            "",
        ]
    ]
    states = [
        [value]
        for value in [
            {"isDraft": True},
            {"kind": "pr", "state": "OPEN"},
            {"kind": "github", "state": "closed"},
            {"kind": "pr", "state": "closed", "merged_at": "x"},
            {"kind": "pr", "state": None, "title": None},
            {"kind": "pr", "state": 0},
            {"title": "[draft] x"},
            {},
        ]
    ]
    labels = [
        [{"url": "https://github.com/org/u/pull/1"}, ""],
        [{}, "OPS-7 x"],
        [{"priority": "p", "project": "q"}, ""],
        [{"priority": 0, "project": True, "repo": None}, ""],
        [{"repo": 0, "url": None}, "no key"],
    ]
    few = [[["a", "b", "c", "d"]], [["a", "b"]], [[]]]
    every = [[["a", "b", "c"]], [[str(i) for i in range(10)]], [[]]]

    pr = row("PR", "feat: Add search", repo="org/a")
    check = row("check-in", "infra", url="")
    launch = row("launch", "team", url="https://example.com/l")
    mixed = [
        row("PR", "chore: bump lint", repo="org/b"),
        {**pr, "promise_done": True},
        row("commit", "Fix index", repo="app"),
        row("led meeting", "Design review", meeting_summary="goal: pick"),
        launch,
        row("meeting", "Sync"),
        check,
        row("review", "r", reviews=2),
    ]
    done = [
        [mixed, "app"],
        [[{**pr, "repo": None}], "app"],
        [[{**pr, "repo": True}], "app"],
        [[{**pr, "repo": 0}], "app"],
        [[{**pr, "repo": ["org/a"]}], "app"],
        [[without(pr, "repo")], "app"],
        [[without(pr, "title")], "app"],
        [[{**pr, "title": None}], "app"],
        [[{**pr, "title": "E\u0301tude: École cafe\u0301 ci\u0301"}], "app"],
        [[without(pr, "reviews")], "app"],
        [[{**pr, "reviews": None}], "app"],
        [[{**pr, "reviews": True}], "app"],
        [[without(pr, "noun")], "app"],
        [[{**pr, "noun": None}], "app"],
        [[{**launch, "title": None}], "app"],
        [[{**launch, "url": None}], "app"],
        [[without(launch, "url")], "app"],
        [[{**check, "title": 0, "url": "https://example.com/c"}], "app"],
        [[without(check, "title")], "app"],
        [[row("led meeting", "Plan", meeting_summary=0)], "app"],
        [[row("led meeting", "Plan", meeting_summary=True)], "app"],
        [[row("led meeting", None)], "app"],
        [[row("meeting", None)], "app"],
        [[], "app"],
    ]

    events = [notes("e1", "m1"), notes("e2", "m2")]
    originals = {
        "e1": {"original": {"goal": "  pick\n a  cache ", "outcome": "done"}},
        "e2": {"original": {"goal": "x", "outcome": None}},
    }
    one = meeting("m1")
    meetings = [
        [[one, meeting("m2", "Daily stand-up")], events, originals],
        [[{**one, "title": None}], events, originals],
        [[without(one, "title")], events, originals],
        [[{**one, "title": ["standup"]}], events, originals],
        [[{**one, "ref": None}], events, originals],
        [[{**one, "ref": 0}], events, originals],
        [[{**one, "ref": "m2"}], events, originals],
        [[without(one, "id")], events, originals],
        [[{**without(one, "id"), "led": False}], events, originals],
        [[one], [without(events[0], "id")], originals],
        [[one], [{**events[0], "personal": 0}], originals],
        [[one], [events[0]], {}],
        [[one], [events[0]], {"e1": {"original": None}}],
    ]

    def run_meetings(rows, feed_rows, texts):
        log.feed.load = lambda: feed_rows
        log.feed.originals = lambda: texts
        return log._meeting_notes(rows)

    def links_of(rows):
        from careerbrew.work import evidence

        evidence.load = lambda: rows
        return log._evidence_links()

    checks_day = {
        "done": {"Shipped": ["docs: Guide"]},
        "details": {"done": {"Shipped": [{"title": "Draft PR: Cache index", "repo": "org/app"}]}},
    }
    checks_text = "app: cache index, next: Guide and tests; overdue: x\u2028app: cache index in draft.\nStatus: no action needed.\nETA 2 days left, 3x faster"

    return {
        "text": cases(lambda value: str(value or ""), text),
        "refs": cases(lambda *texts: log._refs(*texts), refs),
        "links": cases(links_of, links),
        "plain": cases(lambda title, limit: log._plain(title, limit, ticket), plain),
        "state_note": cases(log._state_note, states),
        "label": cases(lambda x, title: log._label(x, title, ticket), labels),
        "few": cases(log._few, few),
        "all": cases(log._all, every),
        "done_phrase": cases(lambda items, label: log._done_phrase(items, label, ticket), done),
        "meeting_notes": cases(run_meetings, meetings),
        "ladder": cases(log._ladder, [["Led the design review\n\nfixed an incident"]]),
        "content_checks": [{"input": [checks_text], "want": log.content_checks(checks_text, checks_day)}],
    }


def written_at(log, scratch):
    path = scratch / "stamp"
    path.touch()
    seconds, nanos = 1_800_000_059, 999_999_999
    os.utime(path, ns=(seconds * 10**9 + nanos,) * 2)
    log.calendar.local_tz = lambda: ZoneInfo("America/Toronto")
    return [
        {"input": [seconds, nanos], "want": log._written_at(path)},
        {"input": None, "want": log._written_at(scratch / "missing")},
    ]


RANKED = [
    {"name": "atlas", "match": ["acme/atlas", "DEMO-*"], "rank": 1},
    {"name": "ledger", "match": ["ledger"], "rank": 2},
]


def promise(name, title, digest, extra="", tail=""):
    """A promise record in the YAML that the Python writer stores."""
    head = f"  {name}:\n    kind: promise\n    title: {title}\n    promise:\n      source: pm-update\n      pm_day: '2026-11-04'\n"
    return f"{head}      identity_digest: {digest}\n      due: '2026-11-05'\n      weight: 100\n{extra}{tail}"


def view_inputs():
    zebra = "Zebra https://github.com/acme/atlas/pull/3"

    def projects(parent):
        return "".join(
            [
                "projects:\n",
                promise("promise-4e9db2f4", zebra, "3058071290bdc0156fa4259c"),
                promise("promise-265c5130", "Finish atlas export", "921d8289c9429bdaf7a71e81", "      pm_removed: true\n", f"    parent: {parent}\n"),
                promise("promise-1b698db0", "Old task", "42f620eda01e15c6233bb042", "      closed: done\n", "    archived_at: closed\n"),
                "  atlas:\n    sources: []\n",
            ]
        )

    def numbered(parent):
        return "projects:\n" + promise("promise-4e9db2f4", zebra, "3058071290bdc0156fa4259c", "", f"    parent: {parent}\n")

    sent = f"Tomorrow:\n- {zebra}\n- Finish atlas export\n- Old task\n"
    one = f"Tomorrow:\n- {zebra}\n"
    return [
        [projects("atlas"), sent, ["atlas"]],
        [projects("atlas"), None, ["atlas"]],
        [numbered(7), one, ["7", "promise-4e9db2f4"]],
        [numbered(0), one, ["promise-4e9db2f4"]],
        [numbered("false"), None, []],
    ]


def record_views(home):
    from careerbrew.day import pm_promises
    from careerbrew.work import sessions

    day = date(2026, 11, 5)
    out = []
    for projects, sent, live in view_inputs():
        (home / "work").mkdir(parents=True, exist_ok=True)
        (home / "day").mkdir(parents=True, exist_ok=True)
        (home / "work/projects.yaml").write_text(projects)
        path = home / "day/pm-sent-2026-11-04.md"
        path.unlink(missing_ok=True)
        if sent is not None:
            path.write_text(sent)
        sessions.listing = lambda live=live: [{"project": name, "state": "live", "day": day.isoformat()} for name in live]
        seen = pm_promises.view(day)
        out.append({"input": [projects, sent, live], "want": seen, "public": pm_promises.public(seen), "report_lines": pm_promises.report_lines(day)})
    return out


def log_detail(log, project_priority, priorities, home):
    ticket = project_priority.ticket_pattern([], [])
    pr = "pr:acme/atlas#3"
    url = "https://github.com/acme/atlas/pull/3"
    combining = "Cafe\u0301 DEMO-7 e\u0301tude #8"
    done = [
        [{"id": pr, "kind": "pr", "source": "github", "origin": "agent", "at": "morning", "isDraft": True, "state": "open", "led": "", "recurring": 1}, "DEMO-12 guide #4", {pr: url}],
        [{}, "note", {}],
        [{"id": None, "kind": None, "source": None, "origin": None, "at": None, "state": None, "merged_at": None}, combining, {}],
        [{"id": 0, "kind": False, "source": 0, "origin": False, "at": 0, "draft": 0, "led": 0, "recurring": False}, "", {"0": url}],
    ]
    web = [
        [{"links": [value]}]
        for value in [
            "https://[::1]/x",
            "https://a]b",
            "https://@/x",
            "ftp://x.test",
            "https:/one.test",
            {"url": 0},
            {"url": None},
            {"url": False},
            {},
        ]
    ]
    task = {
        "id": "t001",
        "title": "Write DEMO-5 guide",
        "source": "coach",
        "why": "see #9",
        "links": ["Pad=HTTPS://Pad.test/a", "https://", {"url": url}, {"url": "  "}],
        "added_at": "monday",
        "due": "friday",
        "done_at": "",
    }
    of = {"t001": "ledger", "": "atlas", "1": "ledger"}
    plans = [
        [task, of, "By score."],
        [{"title": "no id"}, of, "By score."],
        [{"id": "t002", "title": None, "source": None, "why": "x", "added_at": 0, "due": False, "done_at": None, "links": None}, of, ""],
        [{"id": "t003", "title": 0, "source": False, "why": 0, "links": [{"url": 0}]}, of, ""],
        [{"id": "t004", "title": combining, "links": [{"url": 0}, {"url": url}]}, of, "Why."],
        [{"id": "t005", "title": 7}, of, ""],
        [{"id": "t006", "why": True}, of, ""],
    ]
    plans_python_only = [[{"id": 1, "title": "number"}, of, ""], [{"id": None}, of, ""]]

    a = {"id": "t1", "expected_impact": {"who": "users", "hypothesis": "fewer steps. ", "metric": "p95"}}
    b = {"id": "t2", "expected_impact": {"who": "the team", "metric": "count"}, "measured_impact": {"result": "\u01c6 faster.", "evidence": ["x", "y"]}}
    unsure = {"id": "t3", "measured_impact": {"result": "Not sure: x", "evidence": ["a"]}}
    empty = {"id": "t4", "expected_impact": {"who": 0, "hypothesis": None, "metric": False}, "measured_impact": None}
    marks = {"id": "t5", "measured_impact": {"result": "e\u0301 done", "evidence": "abc"}}
    rank = {"atlas": 1, "ledger": 2}
    whys = [["x", [], rank], ["atlas", [a, None], rank], ["atlas", [a, b], rank], ["atlas", [unsure], rank], ["atlas", [empty, 0, False], rank], ["x", [marks], rank], ["x", [{"title": "no id"}], rank]]
    whys_python_only = [["x", [{**a, "id": 1}, {**b, "id": "1"}], rank], ["x", [{**a, "id": None}], rank]]

    def item(title, note):
        return {"title": title, "noun": "PR", "repo": "", "reviews": 0, "state_note": note}

    group = {
        "done": [item("fix the guide", "In draft"), item("export", "Open PR")],
        "next": ["review PRs", "ship it", "Review: notes"],
        "late": ["report (due friday)"],
        "impact": ["9 fewer", "faster"],
    }
    nothing = {"done": [], "next": [], "late": [], "impact": []}
    lines = [["atlas", group], ["", nothing], ["", {**nothing, "next": ["e\u0301tude"]}]]

    def as_tasks(label, tasks, ranks):
        return log._why(label, tasks, ranks)

    def plan(value, linked, reason):
        return log._plan_detail(value, linked, reason, RANKED)

    return {
        "ranked": RANKED,
        "done_detail": cases(lambda row, title, links: log._done_detail(row, title, links, RANKED), done),
        "web_url": cases(priorities.web_url, web),
        "plan_detail": cases(plan, plans),
        "plan_detail_python_only": cases(plan, plans_python_only),
        "why": cases(as_tasks, whys),
        "why_python_only": cases(as_tasks, whys_python_only),
        "line": cases(lambda label, value: log._line(label, value, ticket), lines),
        "view": record_views(home),
    }


def pm_case(log, home, files, d, ranked=RANKED, mtimes=None, via="slack", slack=True):
    """`pm_report(d)` in a fresh home that holds `files`, with the shown draft it keeps."""
    shutil.rmtree(home, ignore_errors=True)
    to = "#team" if via == "slack" else "pm@example.com"
    settings = {"timezone": "America/Toronto", "pm_report_title": "Daily update", "pm_send_via": via, "pm_slack" if via == "slack" else "pm_email": to}
    files = {"settings.yaml": json.dumps(settings), **files}
    for name, body in files.items():
        (home / name).parent.mkdir(parents=True, exist_ok=True)
        (home / name).write_text(body)
    for name, seconds in (mtimes or {}).items():
        os.utime(home / name, (seconds, seconds))
    log.project_priority.entries = lambda: ranked
    log._slack_source = lambda: {} if slack else None
    case = {"files": files, "mtimes": mtimes or {}, "d": d, "ranked": ranked, "slack": slack, "settings": {"title": "Daily update", "via": via, "to": to}}
    case.update(answer(log.pm_report, d))
    if "want" in case:
        case["lines"] = log.pm_lines(d, learn=False)
        case["shown"] = json.loads((home / f"day/pm-shown-{d['day']}.json").read_text())
    return case


def pm_inputs():
    day = "2026-11-05"
    url = "https://github.com/acme/atlas/pull/3"
    groups = {
        "Shipped": [
            {"title": "feat: Add atlas export (#3)", "kind": "pr", "url": url, "repo": "acme/atlas", "state": "open"},
            {"title": "chore: bump lint", "kind": "commit", "repo": "acme/ledger"},
            {"title": "Reviewed 2 pull requests", "kind": "github"},
            {"title": "DEMO-4 cache guide", "kind": "jira", "project": "atlas", "isDraft": True},
            {"title": "Status: no action needed.", "kind": "jira"},
        ],
        "Meetings": [
            {"title": "Hosted: Design review", "kind": "meeting", "led": True, "meeting_summary": "goal: pick a cache", "priority": "atlas"},
            {"title": "Daily stand-up", "kind": "meeting", "led": True},
            {"title": "Planning", "kind": "zoom"},
            {"title": "Weekly sync", "kind": "outlook", "led": True, "recurring": True},
        ],
        "Notes": [{"title": "a private note", "kind": "note"}],
        "Other work": [{"title": "Shout-out for the release", "kind": "slack"}, {"title": "Draft: Ledger notes", "kind": "gdocs", "project": "ledger"}],
    }
    task = {"id": "t001", "title": "Write the export guide", "status": "open", "expected_impact": {"who": "users", "metric": "p95"}}
    measured = {"id": "t002", "title": "Speed up ledger", "status": "done", "project": "ledger", "measured_impact": {"at": f"{day}T10:00:00-05:00", "result": "2x faster", "evidence": ["x"]}}
    d = {
        "day": day,
        "tomorrow": "2026-11-06",
        "done": {name: [x["title"] for x in rows] for name, rows in groups.items()},
        "planned": [],
        "blockers": [],
        "details": {
            "done": groups,
            "planned": [{"task": "t001", "title": "Write the export guide", "priority": "atlas"}, {"task": "t009", "title": "review PRs", "priority": "atlas"}],
            "later_today": [{"task": "t003", "title": "Ship DEMO-9 ledger fix", "project": "ledger", "url": "https://tracker.example.com/browse/OPS-1"}],
            "blockers": [{"task": "t004", "title": "Publish the report", "due": "2026-11-01", "project": "", "priority": ""}],
            "signals": [
                {"signal": "launch", "channel": "launches", "url": "https://example.com/l", "project": "atlas"},
                {"signal": "check-in", "channel": "infra", "url": "", "project": ""},
            ],
        },
    }
    promises = {
        "promise-done": {"kind": "promise", "title": "Atlas export", "archived_at": "2026-11-04", "sources": [{"kind": "url", "ref": url}], "promise": {"closed": "done"}},
        "promise-open": {"kind": "promise", "title": "Finish atlas export", "sources": [], "promise": {"source": "pm-update", "pm_day": "2026-11-04", "identity_digest": "921d8289c9429bdaf7a71e81", "due": day, "weight": 100}},
    }
    shown = "atlas: launched; next: write.\nledger: chore."
    edit = {"raw": shown, "draft": shown, "shown": shown, "body": "Atlas work: launched; next: write."}
    history = "".join(json.dumps({"day": f"2026-11-0{n}", "saved": f"2026-11-0{n}T17:00:00-05:00", **edit}) + "\n" for n in (2, 3))
    files = {"work/tasks.yaml": json.dumps({"tasks": [task, measured]}), "work/projects.yaml": json.dumps({"projects": promises})}
    taught = {**files, "day/pm-edits.jsonl": history, "day/pm-sent-2026-11-04.md": "Tomorrow:\n- Finish atlas export\n"}
    saved = "**Today**\n- atlas: my own words, ETA 2 days, 3x faster\n\n## Tomorrow:\n- export guide in draft\n"
    bare = {
        "day": day,
        "done": {"Shipped": ["fix: Tidy OPS-7 parser"], "Meetings": ["Led planning"]},
        "planned": ["t001 Write the export guide (added by coach: gap)", "t002 Read (project next step)"],
        "blockers": ["t004 Publish is overdue (due 2026-11-01)", "not one"],
    }
    edit_path, log_path = f"day/pm-{day}.md", f"day/log-{day}.md"
    return [
        ((files, d), {}),
        ((taught, d), {}),
        (({**taught, edit_path: saved}, d), {"mtimes": {edit_path: 1_793_900_000}, "via": "email"}),
        (({**files, log_path: "# log\n"}, bare), {"mtimes": {log_path: 1_793_900_059}, "ranked": [], "slack": False}),
        (({}, {"day": day, "done": {}}), {}),
        (({}, {**bare, "details": {"signals": [{"signal": "launch", "channel": "x"}]}}), {}),
        (({}, {**bare, "details": {"planned": [{"task": "t1"}]}}), {}),
    ]


def pm_raises(log, home):
    """Days Python raises on, or half raises on: the report's and the lines' answer to each."""
    (files, d), _ = pm_inputs()[0]
    changes = [
        ("done", "Shipped", None),
        ("done", "Shipped", 0),
        ("done", "Notes", None),
        ("done", "Notes", False),
        ("details", "done", {"Shipped": None}),
        ("details", "done", {"Shipped": 0}),
        ("details", "done", {"Notes": False}),
    ]
    days = []
    for outer, key, value in changes:
        day = json.loads(json.dumps(d))
        day[outer][key] = value
        days.append(day)
    days.append({key: value for key, value in d.items() if key != "done"})
    days.append({**d, "details": [1]})
    days.append({**d, "blockers": None, "details": {**d["details"], "blockers": []}})
    out = []
    for day in days:
        case = pm_case(log, home, files, day)
        case["plain"] = answer(log.pm_lines, day, False)
        out.append(case)
    return out


def pm_alike(log, home):
    """Two labels the owner renamed to one text: Python answers, so the error comes from the port alone."""
    (files, d), _ = pm_inputs()[0]
    shown = "atlas: shipped the export guide.\nledger: fixed the monthly totals."
    body = "Core: shipped the export guide.\nCore: fixed the monthly totals."
    edit = {"raw": shown, "draft": shown, "shown": shown, "body": body}
    history = "".join(json.dumps({"day": f"2026-11-0{n}", "saved": f"2026-11-0{n}T17:00:00-05:00", **edit}) + "\n" for n in (2, 3))
    case = pm_case(log, home, {**files, "day/pm-edits.jsonl": history}, d)
    assert case["want"]["draft"].count("Core:") >= 1, case["want"]["draft"]
    return case


def pm_report(log, home):
    cases = [pm_case(log, home, *args, **more) for args, more in pm_inputs()]
    return {"cases": cases, "raises": pm_raises(log, home), "alike": pm_alike(log, home)}


def write(name, record, folder=FIXTURES, pin=PIN):
    folder.mkdir(parents=True, exist_ok=True)
    out = folder / name
    out.write_text(json.dumps({"pin": pin, **record}, indent=1, sort_keys=True) + "\n")
    print(out.relative_to(ROOT))


def export(pin, scratch):
    """The frozen tree of `pin`, without private data."""
    excluded = [":!private/**", ":!data/**", ":!**/private/**", ":!**/data/**"]
    archive = subprocess.run(["git", "archive", pin, "--", ".", *excluded], cwd=ROOT, check=True, capture_output=True).stdout
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        tar.extractall(scratch, filter="data")


def lines_of(rows):
    return "".join(json.dumps(row) + "\n" for row in rows)


def day_log_inputs():
    """Synthetic homes for `day log`: one per group, one with all of them, and the clock edges."""
    day = "2026-11-05"
    url = "https://github.com/acme/atlas/pull/3"
    settings = "timezone: America/New_York\n"

    def row(ident, kind, title, hour=10, **more):
        return {"id": ident, "kind": kind, "title": title, "at": f"{day}T{hour:02}:00:00-05:00", "source": "github", "origin": "user", **more}

    shipped = [row("pr:acme/atlas#3", "pr", "feat: Add atlas export", 11, state="open"), row("git:atlas:abc123", "commit", "feat: Add atlas export (#3)"), row("j1", "jira", "DEMO-4 cache guide", 9, draft=True)]
    meetings = [row("m1", "meeting", "Design review", led=True, ref="slack:C1:1.5")]
    notes = [row("n1", "note", "Wrote down the export plan")]
    other = [row("d1", "gdocs", "Ledger notes"), row("s1", "slack", "Shout-out for the release", origin="agent"), row("x1", "interview", "Interview mail")]
    feed = [
        {"id": "e1", "kind": "meeting-notes", "thread": "slack:C1:1.5", "at": f"{day}T12:00:00-05:00", "title": "notes"},
        {"id": "slack:C1:2.5", "personal": True, "at": f"{day}T12:00:00-05:00", "title": "private"},
        {"id": "e2", "signal": "launch", "actor": "me", "channel": "launches", "url": "https://example.com/l", "project": "atlas", "at": f"{day}T13:00:00Z"},
        {"id": "e3", "signal": "check-in", "actor": "me", "channel": "infra", "thread": "e4", "at": f"{day}T14:00:00-05:00"},
        {"id": "e4", "to_me": True, "at": f"{day}T08:00:00-05:00"},
        {"id": "e5", "signal": "check-in", "actor": "me", "channel": "old", "at": "2026-11-04T23:30:00-05:00"},
    ]
    originals = [{"id": "e1", "original": {"goal": "pick a  cache", "outcome": "use the small one"}}]
    hidden = row("slack:2.5", "slack", "A private shout-out")
    tasks = {
        "tasks": [
            {"id": "t001", "title": "Write the export guide", "due": "2026-11-01", "links": [url]},
            {"id": "t002", "title": "Speed up the ledger", "due": "2026-11-06", "estimate_h": 2},
            {"id": "t003", "title": "Read the cache paper", "estimate_h": 6, "source": "agent", "why": "see #9"},
            {"id": "t004", "title": "Plan the next release", "estimate_h": 7},
        ]
    }
    inbox = {"items": [{"id": "q1", "type": "question", "kind": "question", "status": "open", "text": "Is the page up?", "created": day, "data": {}}]}
    calendars = "calendars:\n- kind: ics\n  path: ~/cal.ics\n"

    def ics(start, end):
        return "\r\n".join(["BEGIN:VCALENDAR", "VERSION:2.0", "BEGIN:VEVENT", "UID:one", f"DTSTART:{start}", f"DTEND:{end}", "SUMMARY:Planning", "END:VEVENT", "END:VCALENDAR", ""])

    def home(rows=(), when=day, **files):
        out = {"settings.yaml": settings, "work/tasks.yaml": json.dumps(tasks), **files}
        if rows:
            out[f"day/{when}.jsonl"] = lines_of(rows)
        return out

    def everything():
        return home(
            [*shipped, *meetings, *notes, *other, hidden],
            **{
                "work/feed/events.jsonl": lines_of(feed),
                "work/feed/originals.jsonl": lines_of(originals),
                "work/evidence.jsonl": lines_of([{"id": "j1", "url": "https://tracker.example.com/browse/DEMO-4", "kind": "jira", "title": "DEMO-4 cache guide", "at": f"{day}T09:00:00-05:00"}]),
                "day/inbox.json": json.dumps(inbox),
                "day/calendars.yaml": calendars,
            },
        )

    morning = f"{day}T09:30:00"
    change = settings + "work_days: [0, 1, 2, 3, 4, 5, 6]\n"
    return [
        {"name": "new", "now": morning, "files": {}},
        {"name": "tasks", "now": morning, "files": home()},
        {"name": "shipped", "now": morning, "files": home(shipped)},
        {"name": "meetings", "now": morning, "files": home(meetings, **{"work/feed/events.jsonl": lines_of(feed[:1]), "work/feed/originals.jsonl": lines_of(originals)})},
        {"name": "notes", "now": morning, "files": home(notes)},
        {"name": "other", "now": morning, "files": home(other)},
        {"name": "all", "now": morning, "files": everything(), "ics": ics("20261105T150000Z", "20261105T160000Z")},
        {"name": "encrypted", "now": morning, "files": everything(), "ics": ics("20261105T150000Z", "20261105T160000Z"), "sealed": True},
        {"name": "clock-change", "now": "2026-11-01T09:30:00", "files": home(when="2026-11-01", **{"settings.yaml": change, "day/calendars.yaml": calendars}), "ics": ics("20261101T130000Z", "20261101T150000Z")},
        {"name": "midnight", "now": morning, "files": home(**{"day/calendars.yaml": calendars}), "ics": ics("20261106T040000Z", "20261106T150000Z")},
        {"name": "friday", "now": "2026-11-06T16:00:00", "files": home()},
        {"name": "no-calendar-file", "now": morning, "files": home(**{"day/calendars.yaml": calendars})},
        {"name": "no-calendar-file-friday", "now": "2026-11-06T16:00:00", "files": home(**{"day/calendars.yaml": calendars})},
        {"name": "spring-forward", "now": "2027-03-14T09:30:00", "files": home(when="2027-03-14", **{"settings.yaml": change, "day/calendars.yaml": calendars}), "ics": ics("20270314T130000Z", "20270314T150000Z")},
    ]


def day_home(tree, scratch, case):
    """A fresh home for `case`; returns it and the environment that serves it."""
    shutil.rmtree(scratch, ignore_errors=True)
    home = scratch / "data"
    home.mkdir(parents=True)
    for name, body in case["files"].items():
        (home / name).parent.mkdir(parents=True, exist_ok=True)
        (home / name).write_text(body)
    if "ics" in case:
        (scratch / "cal.ics").write_bytes(case["ics"].encode())
    env = {
        "PATH": "/usr/bin:/bin",
        "HOME": str(scratch),
        "CAREERBREW_HOME": str(home),
        "CAREERBREW_KEY_FILE": str(scratch / "backup.key"),
        "CAREERBREW_NOW": case["now"],
        "CAREERBREW_ENCRYPT": "off",
        "CAREERBREW_NATIVE": "off",
        "DO_NOT_TRACK": "1",
        "PYTHONPATH": str(tree / "src"),
    }
    return home, env


def day_log_view(tree, scratch, case):
    """The bytes `GET /api/daylog` of `tree` answers for one home."""
    _, env = day_home(tree, scratch, case)
    code = "import sys; from careerbrew import server; sys.stdout.buffer.write(server._encode(server.daylog_view()))"
    done = subprocess.run([sys.executable, "-c", code], cwd=tree, env=env, capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"{case['name']}: {done.stderr[-3000:]}")
    return done.stdout


def day_log_answer(tree, scratch, case):
    """What `careerbrew day log` of `tree` prints, writes and logs for one home."""
    view = day_log_view(tree, scratch, case)
    home, env = day_home(tree, scratch, case)
    done = subprocess.run([sys.executable, "-m", "careerbrew", "day", "log"], cwd=tree, env=env, capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"{case['name']}: {done.stdout}{done.stderr[-3000:]}")
    today = case["now"][:10]
    plan = home / f"day/plan-{today}.json"
    events = []
    for path in sorted(home.glob("logs/*.jsonl")):
        for line in path.read_text().splitlines():
            row = json.loads(line)
            if row["event"] in ("day.log", "day.plan", "calendar.error"):
                events.append({key: row[key] for key in ("event", "status", "items", "tasks", "meetings") if key in row})
    return {**case, "stdout": done.stdout, "log": (home / f"day/log-{today}.md").read_text(), "plan": json.loads(plan.read_text()) if plan.exists() else None, "events": events, "view": view}


def day_log():
    with tempfile.TemporaryDirectory() as temp:
        scratch = Path(temp).resolve()
        tree = scratch / "tree"
        export(DAY_LOG_PIN, tree)
        cases = [day_log_answer(tree, scratch / "home", case) for case in day_log_inputs()]
    write("day_log.json", {"cases": cases}, ROOT / "crates/cbcli/tests/fixtures", DAY_LOG_PIN)


def main():
    day_log()
    with tempfile.TemporaryDirectory() as temp:
        scratch = Path(temp).resolve()
        export(PIN, scratch)
        home = scratch / "home"
        os.environ.update(CAREERBREW_HOME=str(home), CAREERBREW_KEY_FILE=str(scratch / "backup.key"), CAREERBREW_EVENTS="off", CAREERBREW_ENCRYPT="off")
        sys.path.insert(0, str(scratch / "src"))

        from careerbrew.day import log
        from careerbrew.work import ladder_grade, priorities, project_priority

        if not Path(log.__file__).is_relative_to(scratch):
            raise SystemExit("the pinned tree was not imported")
        ladder_grade.target = lambda: ("generic-swe", "senior")
        project_priority.entries = lambda: []

        parts = {**log_parts(log, project_priority), "written_at": written_at(log, scratch)}
        write("log_parts.json", parts)
        write("log_detail.json", log_detail(log, project_priority, priorities, home))
        write("pm_report.json", pm_report(log, home))


if __name__ == "__main__":
    main()
