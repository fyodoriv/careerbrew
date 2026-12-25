"""Record what the current Python `/api/jobs/search` answers for synthetic homes (#1356).

Run from the repository root:

    uv run python tests/oracles/record_jobs_search.py

It writes `crates/web/tests/fixtures/jobs_search.json`: each home's files and
the body Python answers. `crates/web/tests/jobs_search.rs` replays them against
the native route. This recorder runs the tree it sits in, not the step pin:
the pinned `jobs/search.py` is older than this view.
"""

import json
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
from pathlib import Path
from urllib.parse import urlsplit
from careerbrew import server, vault
if sys.argv[1] == "sealed":
    vault.encrypt_all()
data = Path(os.environ["CAREERBREW_HOME"])
inputs = json.load(sys.stdin)
for name, mtime in inputs["mtimes"].items():
    path = data / name
    if path.exists():
        os.utime(path, (mtime, mtime))
cache = server.ResponseCache()
url = urlsplit("/api/jobs/search")
first, second = server.respond(cache, url), server.respond(cache, url)
assert [first[1], second[1]] == ["miss", "hit"] and first[0] == second[0]
answer = {"body": first[0].decode()}
if change := inputs["change"]:
    path = data / change["path"]
    path.write_text(change["text"], encoding="utf-8")
    os.utime(path, (change["mtime"], change["mtime"]))
    third, fourth = server.respond(cache, url), server.respond(cache, url)
    assert [third[1], fourth[1]] == ["miss", "hit"] and third[0] == fourth[0] != first[0]
    answer["changed_body"] = third[0].decode()
print(json.dumps(answer))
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
MTIMES = {"career-ops/data/pipeline.md": 1794700000, "career-ops/data/scan-history.tsv": 1794000000, "jobs/strategy.json": 1795000000, "career-ops/data/liveness-checks.tsv": 1794000000}


def variant(changes):
    """The filled home with these files changed; None removes one."""
    return {name: text for name, text in {**FILLED, **changes}.items() if text is not None}


def prefs(text):
    return variant({"jobs/preferences-2027.yaml": text})


def busy(hours):
    """A home where the plan step is one of the 3 actions, with these hours this week of a 10 h plan capped at 8."""
    return variant(
        {
            "jobs/applications.jsonl": None,
            "career-ops/data/pipeline.md": "# Inbox\n- [x] https://example.com/done\n",
            "jobs/search-hours.jsonl": lines({"day": "2026-11-17", "hours": hours}),
        }
    )


def company(name):
    return variant({"jobs/strategy.json": json.dumps({"tiers": {"dream": [{"company": name, "want": 90.0}]}})})


PLUGIN = {
    "plugins.lock.json": json.dumps({"plugins": {"demo": {"version": "1"}}}),
    "plugins/demo/careerbrew-plugin.yaml": "name: demo\nversion: '1'\n",
}

REPORTS = {
    "career-ops/reports/001-quibble.md": "# Evaluation: Quibblefrost Inc. — Staff Engineer\n**Score:** 4.2/5\n**URL:** https://example.com/1\n\n## Machine Summary\n\n```yaml\nposting_location: Halifax\nadvertised_comp: '80–90k CAD/year'\n```\n",
    "career-ops/reports/002-zorblatt.md": "# Evaluation: Zorblatt Labs — Engineer\n**Score:** 4.9/5\n**URL:** https://example.com/2\n",
    "career-ops/reports/007-fizz.md": "# Evaluation: Fizz Corp — Lead\n**Score:** 4.6/5\n**URL:** https://example.com/7\n",
    "career-ops/reports/008-no-score.md": "# Evaluation: Example Org — Engineer\n**Score:** pending\n",
}
MTIMES.update(dict.fromkeys([*REPORTS, "career-ops/reports"], 1794500000))
TRACKER = {
    "career-ops/data/applications.md": "| # | Date | Company | Status | Report |\n|---|---|---|---|---|\n| 1 | 2026-11-11 | Alias Co | Applied | [001](reports/001-quibble.md) |\n| 7 | 2026-11-10 | Fizz Corp | Interview | [007](reports/007-fizz.md) |\n",
    "career-ops/data/status-log.tsv": "7\t2026-11-15\tApplied\tInterview\tset-status\n",
}
LIVENESS = {
    "career-ops/data/liveness-checks.tsv": "url\tchecked_at\tresult\nhttps://example.com/1\t2026-11-10T08:00:00-05:00\tactive\nhttp://example.com/1/\t2026-11-10T14:00:00+00:00\texpired\n",
}

REPORT = "career-ops/reports/001-quibble.md"
REPORT_EDIT = {"path": REPORT, "text": REPORTS[REPORT].replace("4.2/5", "3.25/5"), "mtime": 1794600000}
SPACE_AFTER_FENCE = REPORTS[REPORT].removesuffix("```\n") + "``` \n"
CASE_MTIMES = {"career-ops refreshes a stale strategy": {"jobs/strategy.json": 1794400000}}


# A UTC stamp on 20 November that is still the 19th in Toronto.
NIGHT = lines(app("Zorblatt Labs", "screen", "2026-11-20T04:30:00+00:00"))

CASES = {
    "new": (BASE, False),
    "filled": (FILLED, False),
    "encrypted": (FILLED, True),
    "plugin": ({**FILLED, **PLUGIN}, False),
    "career-ops reports": (variant({**REPORTS, **LIVENESS}), False),
    "career-ops encrypted tracker": (variant({**REPORTS, **TRACKER}), True),
    "career-ops summary with a space after the closing fence": (variant({**REPORTS, REPORT: SPACE_AFTER_FENCE}), False),
    "career-ops posting URL with a query": (
        variant({**REPORTS, **LIVENESS, REPORT: REPORTS[REPORT].replace("https://example.com/1", "https://example.com/1?utm_source=board")}),
        False,
    ),
    "career-ops refreshes a stale strategy": (variant({**REPORTS, "jobs/applications.jsonl": None}), True),
    "career-ops with a plugin": (variant({**REPORTS, **PLUGIN}), False),
    "career-ops rebuilds the strategy": (variant({**REPORTS, "jobs/strategy.json": None, "jobs/applications.jsonl": None}), False),
    "career-ops report dates the scan": (variant({**REPORTS, "career-ops/data/pipeline.md": None, "career-ops/data/scan-history.tsv": None}), False),
    "fresh job news": (
        variant(
            {
                "out/reports/job-trends-2026-11-19.html": "<!doctype html><html><title>News &amp; jobs</title><h2>Changes</h2><p>Remote <em>roles</em> rose</p><p> B </p><p>C</p><p>D</p></html>",
                "out/reports/job-trends-2026-11-31.html": "<title>Bad day</title>",
            }
        ),
        True,
    ),
    "stale job news": (busy(9) | {"out/reports/job-trends-2026-11-10.html": "<h1>Old week</h1><h2>Scope</h2><ul><li> A&nbsp;B </li></ul>"}, False),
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
    "planned hours left under the cap": (busy(7.5), False),
    "planned hours done at the cap": (busy(9), False),
    "liveness older than the strategy": (variant({"career-ops/data/liveness-checks.tsv": "url\tverdict\tchecked\nhttps://example.com/h\texpired\t2026-11-10\n"}), False),
    "no timezone": (variant({"settings.yaml": "{}\n", "jobs/applications.jsonl": NIGHT}), False),
    "just after midnight": (variant({"jobs/applications.jsonl": NIGHT}), False),
    "baseline funnel": (variant({"jobs/search.json": json.dumps({"started": "2026-10-05", "baseline_funnel": {"applied": 40, "screen": 10, "onsite": 4, "offer": 1}})}), False),
    "accented company in the strategy": (company("Z\u00f6rblatt Labs"), False),
    "accented company applied": (variant({"jobs/applications.jsonl": lines(app("Z\u00f6rblatt Labs", "applied", "2026-11-10"))}), False),
}

SWITCH = "out/reports/job-switch-2026-11-10.json"
OLDER = "out/reports/job-switch-2026-11-03.json"
FIT = {"pay": 2, "ai": 1, "dev": 1, "world": 0, "remote": 2}
ROLE = {"company": "Quibblefrost", "fit": FIT, "canada": "yes", "canada_url": "https://example.com/q", "pay_known": True, "ask_by": "2026-11-12"}
WEEK = {"week": 1, "date": "2026-11-16", "stage": "Prepare", "main": "Drill design", "check": "Draw it", "hours": 6}
STUDY = {"version": 1, "companies": [ROLE], "weeks": [WEEK], "loop_coverage": {"system_design": [1], "behavioral": [1], "deep_dive": [1]}, "learning_rules": [{"rule": "Recall", "source": "https://example.com/r"}]}
BAD_COMPANIES = [
    7,
    {"fit": FIT},
    {"company": "No Fit"},
    {**ROLE, "company": "Text Points", "fit": {**FIT, "pay": "2"}},
    {**ROLE, "company": "Three Points", "fit": {**FIT, "ai": 3}},
    {**ROLE, "company": "No Country", "canada": None},
    {**ROLE, "company": "List Country", "canada": ["yes"]},
    {**ROLE, "company": "No Proof", "canada_url": "http://example.com/n", "misses": None},
    {**ROLE, "company": "Odd Misses", "misses": ["post", "other"], "post_date": 0, "ask_by": "soon", "checked": True},
    {**ROLE, "company": "Float Name", "role": 2.5e16, "fit_note": 1e-7, "post_date": "2026-13-01", "ask_by": ["2026-11-01"], "checked": "2026-11-19T10:00:00"},
    ROLE,
    {**ROLE, "company": "QUIBBLEFROST"},
]
BAD_WEEKS = [
    "week one",
    {**WEEK, "week": "1"},
    {**WEEK, "week": True},
    {**WEEK, "date": None},
    {**WEEK, "date": "later"},
    {**WEEK, "date": "2026-02-30"},
    WEEK,
    {**WEEK, "main": "Twice"},
    {**WEEK, "week": 2, "date": "2026-11-23", "hours": None},
    {**WEEK, "week": 3, "date": "2026-11-30", "hours": "6"},
    {**WEEK, "week": 4, "date": "2026-12-07", "hours": 0},
    {**WEEK, "week": 5, "date": "2026-12-14", "hours": True},
    {**WEEK, "week": 6, "date": "2026-12-21", "hours": 40.5},
    {k: v for k, v in {**WEEK, "week": 7, "date": "2026-12-28"}.items() if k != "hours"},
]
BAD_COVERAGE = {"system_design": [1, "2", True, 1.5, 9, 1], "behavioral": "1", "deep_dive": []}


def switched(newest, older=None, **more):
    """The filled home with this newest job-switch file (text, or a value as JSON)."""
    files = {SWITCH: newest if isinstance(newest, str) else json.dumps(newest), **more}
    if older is not None:
        files[OLDER] = older if isinstance(older, str) else json.dumps(older)
    return variant(files)


def noticed(text):
    return variant({"jobs/target.yaml": text})


CASES |= {
    "switch with good files": (switched(STUDY), False),
    "switch encrypted": (switched(STUDY), True),
    "switch broken JSON": (switched("{"), False),
    "switch empty file": (switched(""), False),
    "switch null": (switched("null"), False),
    "switch list": (switched("[1]"), False),
    "switch other version": (switched({**STUDY, "version": 2}), False),
    "switch text version": (switched({**STUDY, "version": "1"}), False),
    "switch no version": (switched({"companies": [ROLE]}), False),
    "switch float version": (switched({**STUDY, "version": 1.0}), False),
    "switch true version": (switched({**STUDY, "version": True}), False),
    "switch with broken companies": (switched({**STUDY, "companies": BAD_COMPANIES}), False),
    "switch with companies as a map": (switched({**STUDY, "companies": {"a": 1}}), False),
    "switch with broken weeks": (switched({**STUDY, "weeks": BAD_WEEKS, "loop_coverage": BAD_COVERAGE}), False),
    "switch with only broken weeks": (switched({**STUDY, "weeks": [{"week": 1}]}), False),
    "switch with an hourless week": (switched({**STUDY, "weeks": [{**WEEK, "hours": "six"}]}), False),
    "switch with coverage as a list": (switched({**STUDY, "loop_coverage": [1], "open_questions": [1, {"question": "Visa?", "by": "soon"}], "resources": [1]}), False),
    "switch borrows past a broken file": (switched({"version": 1, "companies": [ROLE]}, older="{", **{"out/reports/job-switch-2026-10-27.json": json.dumps(STUDY)}), False),
    "switch name with no real day": (switched(STUDY, **{"out/reports/job-switch-2026-13-01.json": "{}"}), False),
    "switch names with no real day only": (variant({"out/reports/job-switch-2026-11-31.json": json.dumps(STUDY)}), False),
    "switch nested too deep for the native reader": (switched('{"version": 1, "notes": ' + "[" * 150 + "]" * 150 + "}"), False),
    "target weeks in good text": (noticed("notice_weeks: '4'\nmax_gap_weeks: ' 2.5 '\nnegotiate_weeks: '1_0e-1'\nloop_weeks: '+3'\nresponse_weeks: .5\n"), False),
    "target weeks in bad text": (noticed("notice_weeks: soon\nmax_gap_weeks: ''\nnegotiate_weeks: '1__0'\nloop_weeks: inf\nresponse_weeks: nan\n"), False),
    "target weeks in other types": (noticed("notice_weeks: [2]\nmax_gap_weeks: {a: 1}\nnegotiate_weeks: 2026-01-01\nloop_weeks: false\nresponse_weeks: '999'\n"), False),
    "switch dates in types that are no date": (
        switched({**STUDY, "companies": [{**ROLE, "ask_by": True, "post_date": [20261116], "checked": {"a": 1}}], "open_questions": [{"question": "q", "by": False}, {"question": "r", "by": [2026]}, {"question": "s", "by": ""}]}),
        False,
    ),
    "target weeks with odd spaces": (noticed('notice_weeks: "\\x1C4"\nmax_gap_weeks: "4\\x1F"\nnegotiate_weeks: "\\x1D2"\nloop_weeks: "\\t3\\n"\nresponse_weeks: "\\xA02"\n'), False),
}
# A byte-order mark at the start of a saved file (#2094).
MARK = "\ufeff"
_WEEKS = "notice_weeks: '4'\nloop_weeks: '3'\n"
CASES |= {
    "target text weeks after a byte-order mark": (noticed(MARK + _WEEKS), False),
    "target number weeks after a byte-order mark": (noticed(MARK + "notice_weeks: 4\nloop_weeks: 3\n"), False),
    "goals after a byte-order mark": (variant({"goals.yaml": MARK + GOALS}), False),
    "preferences after a byte-order mark": (prefs(MARK + FILLED["jobs/preferences-2027.yaml"]), False),
    "switch after a byte-order mark": (switched(MARK + json.dumps(STUDY)), False),
}

# A date as a number or in a compact or week form: only Python reads it.
ONLY_PYTHON_DATES = {}
for _label, _date in (("number", 20261116.0), ("whole number", 20261116), ("compact", "20261116"), ("week", "2026-W47-1")):
    ONLY_PYTHON_DATES.update(
        {
            f"switch week date as a {_label}": switched({**STUDY, "weeks": [{**WEEK, "date": _date}]}),
            f"switch ask_by as a {_label}": switched({**STUDY, "companies": [{**ROLE, "ask_by": _date}]}),
            f"switch post_date as a {_label}": switched({**STUDY, "companies": [{**ROLE, "post_date": _date}]}),
            f"switch checked as a {_label}": switched({**STUDY, "companies": [{**ROLE, "checked": _date}]}),
            f"switch question by as a {_label}": switched({**STUDY, "open_questions": [{"question": "q", "by": _date}]}),
        }
    )
CASES.update({name: (files, False) for name, files in ONLY_PYTHON_DATES.items()})

# The native front must forward these; Python's answer is recorded all the same.
FORWARDED = {"switch nested too deep for the native reader", *ONLY_PYTHON_DATES}
# Cases that ask at another time than NOW.
NOWS = {"just after midnight": "2026-11-20T00:00:30"}


def record(files, sealed, now, scratch, *, mtimes, change):
    home, data = scratch / "home", scratch / "data"
    home.mkdir()
    files = dict(files)
    if not sealed:
        files[".plaintext"] = ""
    for name, text in files.items():
        path = data / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    env = {
        "PATH": "/usr/bin:/bin",
        "PYTHONPATH": str(ROOT / "src"),
        "HOME": str(home),
        "CAREERBREW_HOME": str(data),
        "CAREERBREW_KEY_FILE": str(scratch / "key"),
        "CAREERBREW_NOW": now,
        "CAREERBREW_NATIVE": "off",
        "DO_NOT_TRACK": "1",
        "TZ": ZONE,
    }
    run = subprocess.run([sys.executable, "-c", ASK, "sealed" if sealed else "plain"], env=env, input=json.dumps({"mtimes": mtimes, "change": change}), capture_output=True, text=True, check=False, cwd=home)
    if run.returncode:
        raise SystemExit(run.stderr)
    return json.loads(run.stdout)


def main():
    cases = []
    for name, (files, sealed) in CASES.items():
        now = NOWS.get(name, NOW)
        overrides = CASE_MTIMES.get(name, {})
        change = REPORT_EDIT if name == "career-ops reports" else None
        with tempfile.TemporaryDirectory() as scratch:
            answer = record(files, sealed, now, Path(scratch), mtimes=MTIMES | overrides, change=change)
        case = {"name": name, "sealed": sealed, "native": name not in FORWARDED, "now": now, "files": files, "want": answer["body"]}
        if overrides:
            case["mtimes"] = overrides
        if change:
            case["change"] = {**change, "want": answer["changed_body"]}
        cases.append(case)
    FIXTURE.parent.mkdir(parents=True, exist_ok=True)
    FIXTURE.write_text(json.dumps({"zone": ZONE, "mtimes": MTIMES, "cases": cases}, indent=1) + "\n", encoding="utf-8")
    print(f"{len(cases)} cases")


if __name__ == "__main__":
    main()
