"""Record what the current Python `/api/jobs/search` answers for synthetic homes (#1356).

Run from the repository root:

    uv run python tests/oracles/record_jobs_search.py

It writes `crates/web/tests/fixtures/jobs_search.json`: each home's files and
the body Python answers. `crates/web/tests/jobs_search.rs` replays them against
the native route. This recorder runs the tree it sits in, not the step pin:
the pinned `jobs/search.py` is older than this view.
"""

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "crates/web/tests/fixtures/jobs_search.json"
NOW = "2026-11-20T10:00:00"
ZONE = "America/Toronto"
ASK = """\
import json, os, sys
from urllib.parse import urlsplit
from careerbrew import server, vault
if sys.argv[1] == "sealed":
    vault.encrypt_all()
cache = server.ResponseCache()
url = urlsplit("/api/jobs/search")
first, second = server.respond(cache, url), server.respond(cache, url)
print(json.dumps({"body": first[0].decode(), "cache": [first[1], second[1]], "same": first[0] == second[0]}))
"""


def lines(*rows):
    return "".join(json.dumps(row) + "\n" for row in rows)


def app(company, stage, at, **more):
    return {"company": company, "stage": stage, "at": at, **more}


BASE = {"machine.yaml": "role: personal\n", "settings.yaml": f"timezone: {ZONE}\n"}

GOALS = """\
queue:
- {id: learn, title: Learn Rust, kind: learn, date: '2026-12-01'}
- {id: later, title: Later role, kind: job-search, date: '2027-09-01'}
- {id: next, title: "Staff Quibblefrost Engineer", kind: job-search, date: '2027-03-01'}
"""

PLAN = {
    "weeks": [
        {"week": 1, "from": "2026-11-09", "to": "2026-11-15", "phase": "starter", "steps": [{"do": "Old step"}]},
        {"week": 2, "from": "2026-11-16", "to": "2026-11-22", "phase": "starter", "steps": [{"do": "Send two applications", "command": "careerbrew jobs log", "minutes": 30}]},
        {"week": 3, "from": "2027-02-15", "to": "2027-02-21", "phase": "negotiation", "steps": []},
    ]
}

STRATEGY = {
    "phase": "practice",
    "suggested": {"target": [{"company": "Hidden Co", "title": "Engineer", "want": 90.0, "ev": 30.5, "url": "https://example.com/h", "expired": False}]},
    "tiers": {
        "dream": [{"company": "Zorblatt Labs Inc.", "title": "Engineer", "want": 92.0, "ev": 12.4, "url": "https://example.com/z", "expired": True}],
        "target": [
            {"company": "zorblatt labs", "title": "Lead", "want": 70.0, "ev": 20.0},
            {"company": "Example Org", "title": "Developer", "want": 80, "url": None},
        ],
        "practice": [{"company": "Acme Widgets", "want": 40.0, "ev": True and 0}, {"company": ""}],
    },
}

FILLED = {
    **BASE,
    "goals.yaml": GOALS,
    "jobs/target.yaml": "notice_weeks: 4\nloop_weeks: 99\nnegotiate_weeks: true\nmax_gap_weeks: 2.5\nresponse_weeks:\n",
    "jobs/search.json": json.dumps({"started": "2026-10-05", "hours_per_week": 10, "cap_hours_week": 8}),
    "jobs/search-hours.jsonl": lines(
        {"day": "2026-10-06", "hours": 9, "kind": "apply"},
        {"day": "2026-10-14", "hours": 9.5, "kind": "prep"},
        {"day": "2026-11-19", "hours": 1.25, "kind": "research"},
        {"day": "2026-13-01", "hours": 3},
        {"day": "2026-11-18", "hours": 40},
    ),
    "jobs/applications.jsonl": lines(
        app("Zorblatt Labs", "applied", "2026-10-06T12:00:00+00:00", tier="dream"),
        app("Zorblatt Labs Inc.", "screen", "2026-11-15T12:00:00Z"),
        app("O'Quib Labs", "applied", "2026-10-20T12:00:00+00:00", tier="practice"),
        app("Acme Widgets", "applied", "2026-11-01", origin="notion"),
        app("Gone Co", "rejected", "2026-10-20"),
        app("No Day Co", "applied", None),
        app("Odd Stage Co", "maybe", "2026-10-20"),
    ),
    "jobs/search-plan.json": json.dumps(PLAN),
    "jobs/strategy.json": json.dumps(STRATEGY),
    "jobs/chosen.json": json.dumps({"1": "dream", "7": "target"}),
    "jobs/preferences-2027.yaml": "current_pay_cad_year: [100000, 130000]\ncurrent_hours_week: 41.5\n",
    "career-ops/data/pipeline.md": "# Inbox\n- [ ] https://example.com/a\n- [ ] ~~https://example.com/gone~~\n- [x] https://example.com/done\n- [ ]  ~~kept by the pattern\n- [ ] https://example.com/b\n",
    "career-ops/data/scan-history.tsv": "url\tseen\n",
}

# Files whose modification time the view reads, as seconds since 1970.
MTIMES = {"career-ops/data/pipeline.md": 1794700000, "career-ops/data/scan-history.tsv": 1794000000, "jobs/strategy.json": 1795000000}


def variant(changes):
    """The filled home with these files changed; None removes one."""
    return {name: text for name, text in {**FILLED, **changes}.items() if text is not None}


def prefs(text):
    return variant({"jobs/preferences-2027.yaml": text})


PLUGIN = {
    "plugins.lock.json": json.dumps({"plugins": {"demo": {"version": "1"}}}),
    "plugins/demo/careerbrew-plugin.yaml": "name: demo\nversion: '1'\n",
}

CASES = {
    "new": (BASE, False),
    "filled": (FILLED, False),
    "encrypted": (FILLED, True),
    "plugin": ({**FILLED, **PLUGIN}, False),
    "suggestions": (
        variant(
            {
                "goals.yaml": None,
                "jobs/target.yaml": None,
                "jobs/search-plan.json": None,
                "jobs/chosen.json": None,
                "career-ops/data/pipeline.md": None,
                "jobs/strategy.json": json.dumps({"suggested": STRATEGY["suggested"], "tiers": {"dream": []}}),
            }
        ),
        False,
    ),
    "milestone": (variant({"goals.yaml": "upcoming: {title: Next role, kind: job-search, date: '2027-01-08'}\n", "jobs/chosen.json": "{}", "jobs/applications.jsonl": None}), False),
    "undated goal": (variant({"goals.yaml": "queue: [{title: Someday, kind: job-search}]\n", "jobs/target.yaml": "[1]\n"}), False),
    "offer": (variant({"jobs/applications.jsonl": lines(app("Zorblatt Labs", "offer", "2026-11-10"), app("Example Org", "onsite", "2026-11-18"))}), False),
    "no preferences": (variant({"jobs/preferences-2027.yaml": None}), False),
    "empty preferences": (prefs(""), False),
    "preferences list": (prefs("- 1\n"), False),
    "preferences no hours": (prefs("current_pay_cad_year: 1\n"), False),
    "preferences triple": (prefs("current_pay_cad_year: [1, 2, 3]\ncurrent_hours_week: 40\n"), False),
    "preferences backwards": (prefs("current_pay_cad_year: [2, 1]\ncurrent_hours_week: 40\n"), False),
    "preferences range": (prefs("current_pay_cad_year: 200000000\ncurrent_hours_week: 40\n"), False),
    "preferences bool": (prefs("current_pay_cad_year: 5\ncurrent_hours_week: true\n"), False),
    "preferences idle": (prefs("current_pay_cad_year: 5\ncurrent_hours_week: 0\n"), False),
    "preferences unpaid": (prefs("current_pay_cad_year: 0\ncurrent_hours_week: 40\n"), False),
    "preferences weeks": (prefs("current_pay_cad_year: 90000\ncurrent_hours_week: 40\nworking_weeks_year: 60\n"), False),
}


def record(files, sealed, scratch):
    home, data = scratch / "home", scratch / "data"
    home.mkdir()
    files = dict(files)
    if not sealed:
        files[".plaintext"] = ""
    for name, text in files.items():
        path = data / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        if name in MTIMES:
            os.utime(path, (MTIMES[name], MTIMES[name]))
    env = {
        "PATH": "/usr/bin:/bin",
        "HOME": str(home),
        "CAREERBREW_HOME": str(data),
        "CAREERBREW_KEY_FILE": str(scratch / "key"),
        "CAREERBREW_NOW": NOW,
        "CAREERBREW_NATIVE": "off",
        "DO_NOT_TRACK": "1",
        "TZ": ZONE,
    }
    run = subprocess.run([sys.executable, "-c", ASK, "sealed" if sealed else "plain"], env=env, capture_output=True, text=True, check=False, cwd=home)
    if run.returncode:
        raise SystemExit(run.stderr)
    answer = json.loads(run.stdout)
    assert answer["same"] and answer["cache"] == ["miss", "hit"], answer["cache"]
    return answer["body"]


def main():
    cases = []
    for name, (files, sealed) in CASES.items():
        with tempfile.TemporaryDirectory() as scratch:
            body = record(files, sealed, Path(scratch))
        cases.append({"name": name, "sealed": sealed, "files": files, "want": body})
    FIXTURE.parent.mkdir(parents=True, exist_ok=True)
    FIXTURE.write_text(json.dumps({"now": NOW, "zone": ZONE, "mtimes": MTIMES, "cases": cases}, indent=1) + "\n", encoding="utf-8")
    print(f"{len(cases)} cases")


if __name__ == "__main__":
    main()
