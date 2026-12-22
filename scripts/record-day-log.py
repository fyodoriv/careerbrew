"""Record what the pinned Python `day/log.py` returns for synthetic inputs.

Run from the repository root:

    uv run python scripts/record-day-log.py

It writes `crates/day/tests/fixtures/log_parts.json`, which
`crates/day/tests/log_parts.rs` replays against the Rust port (#1073).
`scripts/step-oracle.sh` records command runs only, so library functions
have this recorder. The pin is the same frozen tree.
"""

import io
import json
import os
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path
from zoneinfo import ZoneInfo

PIN = "75c94762b77ba1e2d16a9cf10c5387bf71d2f06c"
ROOT = Path(__file__).resolve().parents[1]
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


def main():
    with tempfile.TemporaryDirectory() as temp:
        scratch = Path(temp).resolve()
        excluded = [":!private/**", ":!data/**", ":!**/private/**", ":!**/data/**"]
        archive = subprocess.run(["git", "archive", PIN, "--", ".", *excluded], cwd=ROOT, check=True, capture_output=True).stdout
        with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
            tar.extractall(scratch, filter="data")
        os.environ["CAREERBREW_HOME"] = str(scratch / "home")
        sys.path.insert(0, str(scratch / "src"))

        from careerbrew.day import log
        from careerbrew.work import ladder_grade, project_priority

        if not Path(log.__file__).is_relative_to(scratch):
            raise SystemExit("the pinned tree was not imported")
        ladder_grade.target = lambda: ("generic-swe", "senior")
        project_priority.entries = lambda: []

        record = {"pin": PIN, **log_parts(log, project_priority), "written_at": written_at(log, scratch)}

    FIXTURES.mkdir(parents=True, exist_ok=True)
    out = FIXTURES / "log_parts.json"
    out.write_text(json.dumps(record, indent=1, sort_keys=True) + "\n")
    print(out.relative_to(ROOT))


if __name__ == "__main__":
    main()
