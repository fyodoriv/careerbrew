"""Pin the safety and honesty rules of the job-switch skills."""

from pathlib import Path

import pytest

SKILLS = Path(__file__).resolve().parents[2] / "skills"

RULES = [
    ("careerbrew-company-shortlist", "Unverified"),
    ("careerbrew-company-shortlist", "the date you checked"),
    ("careerbrew-switch-strategy", "Never apply or message anyone"),
    ("careerbrew-switch-strategy", "Never claim ML research skill"),
    ("careerbrew-switch-strategy", "Open questions"),
    ("careerbrew-company-shortlist", "At least 12 sourced companies"),
    ("careerbrew-company-shortlist", "Keep only companies with proof"),
    ("careerbrew-study-plan", "Never claim a skill is ready"),
    ("careerbrew-study-plan", "Cepeda et al. 2006"),
    ("careerbrew-switch-strategy", "every ranked company exactly once on the stage board"),
    ("careerbrew-study-plan", "a different interview round type in the side block"),
]


@pytest.mark.parametrize(("skill", "rule"), RULES)
def test_job_switch_skill_keeps_its_rule(skill, rule):
    assert rule in (SKILLS / skill / "SKILL.md").read_text()


@pytest.mark.parametrize(
    ("skill", "rules"),
    [
        pytest.param(
            "careerbrew-company-shortlist",
            ("In each pay and remote cell", "verbatim quote of 15 words or fewer"),
            id="pay-and-remote-quotes",
        ),
        pytest.param(
            "careerbrew-company-shortlist",
            ("**Sources read** list for every company researched", "For each source you tried", "Keep failed reads in the list"),
            id="company-source-log",
        ),
        pytest.param(
            "careerbrew-study-plan",
            ("Open each resource in this session", "**Date checked** (YYYY-MM-DD) next to the link"),
            id="study-resource-date",
        ),
    ],
)
def test_job_switch_skill_keeps_provenance_rules(skill, rules):
    text = (SKILLS / skill / "SKILL.md").read_text()
    for rule in rules:
        assert rule in text


@pytest.mark.parametrize("sibling", ["careerbrew-job-hunt", "careerbrew-company-research"])
def test_sibling_skills_route_to_the_job_switch_skills(sibling):
    assert "careerbrew-switch-strategy" in (SKILLS / sibling / "SKILL.md").read_text()


# Issue #738: every command the study-plan skill names must parse, and skill gaps come from profile.yaml and the loops.
def test_study_plan_commands_parse_and_match_their_claims():
    import re
    import shlex

    from careerbrew import cli

    text = (SKILLS / "careerbrew-study-plan" / "SKILL.md").read_text(encoding="utf-8").split("<!-- careerbrew:dual-host-shared-memory -->", 1)[0]
    commands = [shlex.split(m.group(1))[1:] for m in re.finditer(r"`(careerbrew [^`]+)`", text)]
    assert commands, "the skill names CLI commands"
    parser = cli.build_parser()
    for argv in commands:
        filled = [{"<h>": "1.5", "<name>": "hours-week"}.get(arg, arg) for arg in argv]
        try:
            parsed = parser.parse_args(filled)
        except SystemExit as exc:
            if argv[-1] == "--help" and exc.code == 0:
                continue
            raise AssertionError(f"skill names a command that does not parse: careerbrew {' '.join(argv)}") from exc
        assert parsed.fn is not None, argv
        if argv[:2] == ["jobs", "interview-gaps"]:
            assert "without a sourced" in text or "lack a sourced" in text, "interview-gaps finds companies to research, not skill gaps"

    frontmatter = text.split("---", 2)[1]
    step1 = next(line for line in text.splitlines() if line.startswith("1. **Find the gaps.**"))
    for gap_source in (frontmatter, step1):
        assert "profile.yaml" in gap_source and "careerbrew interview" in gap_source
        assert "interview-gaps" not in gap_source or "research" in gap_source


def test_study_plan_evals_expect_profile_and_loop_gaps():
    import json

    import yaml

    root = SKILLS.parent
    case = next(c for c in yaml.safe_load_all((root / "evals" / "cases" / "032-job-switch.yaml").read_text(encoding="utf-8")) if c and c.get("id") == "study-plan-fits-hours")
    mirror = next(e for e in json.loads((SKILLS / "careerbrew-study-plan" / "evals" / "evals.json").read_text(encoding="utf-8"))["evals"] if e["name"] == "study-plan-fits-hours")
    expected = " ".join([*case["expect"], mirror["expected_output"], *mirror["expectations"]])
    assert "shortlist" in expected and "profile.yaml" in expected
    assert "profile.yaml and `careerbrew jobs interview-gaps`" not in expected
