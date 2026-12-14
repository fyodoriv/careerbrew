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
