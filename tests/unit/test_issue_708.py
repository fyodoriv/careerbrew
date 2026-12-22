"""Issue 708: the job-switch file check names every shape it refuses. A ranked row needs an https proof
page, each loop week entry must be a whole number, and a measure's command is checked apart from its
pivot against careerbrew's own parser. Synthetic data only."""

import json
from datetime import date

from careerbrew import paths
from careerbrew.jobs import center

TODAY = date(2026, 12, 7)
FIT = {"pay": 2, "ai": 2, "dev": 1, "world": 1, "remote": 2}
CLEAN = {
    "version": 1,
    "companies": [
        {"company": "Fabrikam", "fit": FIT, "canada": "yes", "canada_url": "https://jobs.example.com/f"},
        {"company": "Contoso", "fit": FIT, "canada": "region", "canada_url": "https://jobs.example.com/c"},
        {"company": "Litware", "fit": FIT, "canada": "ask"},
        {"company": "Proseware", "fit": FIT, "canada": "no"},
    ],
    "weeks": [{"week": 1, "date": "2026-12-07", "hours": 5}, {"week": 2, "date": "2026-12-14", "hours": 5}],
    "measures": [
        {"metric": "Study hours per week", "baseline": "0 h", "target": "5 h", "pivot": "under 3 h", "command": "careerbrew jobs metric hours-week"},
        {"metric": "Weekly page", "baseline": "none", "target": "read weekly", "pivot": "missed 2 weeks", "command": "careerbrew jobs week --json"},
    ],
    "loop_coverage": {"system_design": [1], "behavioral": [2], "deep_dive": [1, 2]},
    "learning_rules": [{"rule": "Space each topic", "cite": "a cited study", "source": "https://rules.example.com/spacing"}],
}


def _check(body: dict) -> dict:
    folder = paths.data_root() / "out" / "reports"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "job-switch-2026-12-02.json").write_text(json.dumps(body), encoding="utf-8")
    return center.build(TODAY)["switch"]


def test_a_file_in_the_documented_shape_has_no_problem():
    got = _check(CLEAN)
    assert got["problems"] == [] and got["plan_problems"] == []
    assert [c["company"] for c in got["ranked"]] == ["Contoso", "Fabrikam"]


def test_a_ranked_row_without_an_https_proof_page_is_named_by_place():
    rows = [
        {"company": "Fabrikam", "fit": FIT, "canada": "yes", "canada_url": "http://jobs.example.com/CANARYPROOF"},
        {"company": "Contoso", "fit": FIT, "canada": "region"},
        {"company": "Northwind", "fit": FIT, "canada": "yes", "canada_url": "javascript:alert(1)"},
        {"company": "Litware", "fit": FIT, "canada": "ask"},
    ]
    got = _check({**CLEAN, "companies": rows})
    assert got["problems"] == [f"companies[{i}]: canada_url is missing or not an https link" for i in (0, 1, 2)]
    assert "CANARYPROOF" not in json.dumps(got["problems"]), "a problem names the place, never the value"
    assert len(got["ranked"]) == 3, "the row still shows, next to its problem"


def test_a_week_entry_that_is_not_a_whole_number_is_named():
    got = _check({**CLEAN, "loop_coverage": {"system_design": [1, "2"], "behavioral": ["1", "2"], "deep_dive": [1.5, True, 2]}})
    assert got["plan_problems"] == [
        "loop_coverage.system_design: entry 1 is not a whole week number",
        "loop_coverage.behavioral: entry 0 is not a whole week number",
        "loop_coverage.behavioral: entry 1 is not a whole week number",
        "loop_coverage.deep_dive: entry 0 is not a whole week number",
        "loop_coverage.deep_dive: entry 1 is not a whole week number",
    ], "no misleading 'no week drills' line when entries exist but are wrong"
    assert [c["weeks"] for c in got["loop_coverage"]] == [[1], [], [2]]


def test_a_bad_command_is_named_even_when_the_pivot_is_bad_too():
    bad = {"metric": "Mocks passed", "baseline": "0", "target": "3", "pivot": "change the drill", "command": "rm -rf ~"}
    got = _check({**CLEAN, "measures": [bad]})
    assert got["plan_problems"] == ["measures[0]: the pivot has no number", "measures[0]: the command is not a careerbrew command"]


def test_a_command_careerbrew_cannot_parse_is_named_without_its_text():
    def measure(command: str) -> dict:
        return {"metric": "m", "baseline": "0", "target": "3", "pivot": "under 2", "command": command}

    commands = [
        "careerbrew jobs metric not-a-metric",
        "careerbrew jobs metric hours-week; rm -rf ~",
        "careerbrew jobs not-a-command",
        "careerbrew jobs",
        "careerbrew jobs metric --help",
        "careerbrew 'unclosed",
        "careerbrewx jobs metric hours-week",
    ]
    got = _check({**CLEAN, "measures": [measure(c) for c in commands]})
    unknown = "careerbrew does not know this command or one of its arguments"
    not_ours = "the command is not a careerbrew command"
    want = [unknown] * 5 + [not_ours] * 2
    assert got["plan_problems"] == [f"measures[{i}]: {w}" for i, w in enumerate(want)]
    assert "not-a-metric" not in json.dumps(got["plan_problems"])
    assert len(got["measures"]) == len(commands), "each measure still shows, next to its problem"


def test_invented_study_metrics_are_flagged_but_a_real_metric_with_json_passes():
    measure = CLEAN["measures"][0]
    commands = [
        "careerbrew jobs metric mock-score",
        "careerbrew jobs metric design-docs --json",
        "careerbrew jobs metric drill-score --json",
    ]
    got = _check({**CLEAN, "measures": [{**measure, "baseline": "0.5 on 2026-12-01", "command": command} for command in commands]})
    assert got["plan_problems"] == [
        "measures[0]: careerbrew does not know this command or one of its arguments",
        "measures[1]: careerbrew does not know this command or one of its arguments",
    ]
    assert [row["command"] for row in got["measures"]] == commands
