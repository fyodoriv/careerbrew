"""The AI engineering exercises and the script that fetches the reading course."""

import importlib.util
import os
import re
import subprocess

import pytest
import yaml

from careerbrew import paths, teacher
from careerbrew.tutor import exercises

START = paths.REPO_ROOT / "knowledge" / "curricula" / "ai-engineering" / "start.sh"


@pytest.fixture(autouse=True)
def shipped_exercises(monkeypatch):
    """These tests check the shipped files, not the small fixture set the other unit tests use."""
    monkeypatch.delenv("CAREERBREW_EXERCISES")


def _ai_exercises():
    return [e for e in exercises.load() if 201 <= e["order"] <= 251]


def test_every_ai_exercise_passes_the_content_check():
    rows = _ai_exercises()
    assert len(rows) == 51
    assert [f"{e['id']}: {p}" for e in rows for p in exercises.validate(e)] == []


def test_exercise_ids_and_orders_are_unique():
    rows = exercises.load()
    assert len({e["id"] for e in rows}) == len(rows)
    assert len({e["order"] for e in rows}) == len(rows)


def test_a_guide_address_must_be_https():
    bad = {**_ai_exercises()[0], "guides": [{"title": "Synthetic", "url": "javascript:alert(1)"}]}
    assert any("https://" in p for p in exercises.validate(bad))


def _git(folder, *args):
    return subprocess.run(["git", "-C", str(folder), *args], capture_output=True, text=True, check=False).stdout.strip()


def test_the_course_script_never_changes_a_folder_it_did_not_make(tmp_path):
    course = tmp_path / "course"
    mine = course / "agents-course"  # the first guide's name, on the reader's own repository
    mine.mkdir(parents=True)
    _git(mine, "init", "-q")
    _git(mine, "remote", "add", "origin", "https://example.com/mine.git")
    env = {**os.environ, "GIT_ALLOW_PROTOCOL": "file"}  # no network in a test
    done = subprocess.run(["bash", str(START), str(course)], capture_output=True, text=True, env=env, check=False)
    assert done.returncode != 0
    assert str(mine) in done.stderr
    assert _git(mine, "config", "remote.origin.url") == "https://example.com/mine.git"
    assert sorted(p.name for p in course.iterdir()) == ["agents-course"]


def _mutation_script():
    path = paths.REPO_ROOT / "scripts" / "mutate-exercises.py"
    spec = importlib.util.spec_from_file_location("mutate_exercises", path)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.mark.parametrize("order", range(201, 252))
def test_the_tests_of_an_ai_exercise_refuse_a_nearly_right_answer(order, monkeypatch):
    script = _mutation_script()
    monkeypatch.setattr(exercises, "CPU_SECONDS", 2)  # a mutant that loops for ever counts as caught
    ex = next(e for e in exercises.load() if e["order"] == order)
    listed = yaml.safe_load(script.EQUIVALENT.read_text(encoding="utf-8"))
    _, _, survivors, stale = script.measure(ex, listed.get(ex["id"], []))
    assert stale == []
    assert survivors == []  # add a test, or list the change in the file of equivalent mutants


# The course is also read at work, so its text does not talk about interviews or a job hunt.
JOB_HUNT = re.compile(r"\b(interview(?:ed|ing|ers?)?s?|recruiters?|hiring|résumés?|job\s+(?:search|hunt|offer)s?|linkedin|applicants?)\b", re.IGNORECASE)
SOURCE_FIELDS = {"url", "cites", "repo", "source"}
SHARED_HEADING = re.compile(r"^## In the interview[ \t]*$", re.MULTILINE)  # every card explanation has it


def _words(value, cards=False, field=None):
    if isinstance(value, dict):
        for key, child in value.items():
            if key not in SOURCE_FIELDS:
                yield from _words(child, cards, key)
    elif isinstance(value, list):
        for child in value:
            yield from _words(child, cards, field)
    elif isinstance(value, str):
        yield from JOB_HUNT.findall(SHARED_HEADING.sub("", value) if cards and field == "explanation" else value)


def _course_texts():
    knowledge = paths.REPO_ROOT / "knowledge"

    def read(*parts):
        return yaml.safe_load(knowledge.joinpath(*parts).read_text(encoding="utf-8"))

    yield "cards", read("cards", "ai-engineering.yaml")
    yield "concepts", read("curricula", "ai-engineering", "concepts.yaml")
    drills = [item for item in read("topics.yaml")["items"] if item["id"].startswith(("ai-sd-", "ai-debug-", "ai-deep-"))]
    assert drills
    yield "drills", drills
    for rubric in sorted({item["rubric"] for item in drills if item.get("rubric")}):
        yield rubric, read("rubrics", f"{rubric}.yaml")
    for exercise in _ai_exercises():
        yield exercise["id"], exercise


def test_the_ai_course_does_not_talk_about_a_job_hunt():
    assert JOB_HUNT.findall("Interviewers ask in an interview about a job search on LinkedIn.") and not JOB_HUNT.findall("Resume the run for each candidate.")
    assert list(_words("Plan your job\nhunt")) == ["job\nhunt"]
    assert list(_words({"explanation": "Ask about ## In the interview today."}, cards=True)) == ["interview"]
    assert list(_words({"answer": "## In the interview"}, cards=True)) == ["interview"]
    assert list(_words({"rubric": {"explanation": "## In the interview"}})) == ["interview"]
    assert list(_words({"explanation": "Text.\n## In the interview\nMore."}, cards=True)) == []
    assert {name: found for name, text in _course_texts() if (found := list(_words(text, cards=name == "cards")))} == {}


@pytest.mark.parametrize(
    "areas",
    [
        None,
        "",
        "areas: null",
        "areas: [{pattern: python for ai work}]",
        "areas: [{pattern: python for ai work, title: null}]",
        "areas: [{pattern: python for ai work, title: 3}]",
        "areas: [{pattern: python for ai work, title: ''}]",
        "areas: [{pattern: python for ai work, title: ' '}]",
        "areas: [null]",
        "areas: {pattern: python for ai work}",
    ],
)
def test_a_lesson_without_a_usable_course_title_keeps_the_pattern_name(areas, tmp_path, monkeypatch):
    if areas is not None:
        course = tmp_path / "knowledge" / "curricula" / "ai-engineering"
        course.mkdir(parents=True)
        (course / "areas.yaml").write_text(areas, encoding="utf-8")
    monkeypatch.setattr(paths, "REPO_ROOT", tmp_path)
    assert teacher._lesson_name("python for ai work") == "python for ai work"


@pytest.mark.parametrize("topic", ["mcp server", "agent memory", "llm gateway", "cloud ai"])
def test_each_agent_platform_topic_has_a_concept_with_a_source_from_the_library(topic):
    course = paths.REPO_ROOT / "knowledge" / "curricula" / "ai-engineering"
    concepts = yaml.safe_load((course / "concepts.yaml").read_text(encoding="utf-8"))["concepts"]
    guides = {g["name"] for g in yaml.safe_load((course / "guides.yaml").read_text(encoding="utf-8"))["guides"]}
    found = [c for c in concepts if topic in " ".join([c["title"], *(q["prompt"] + " " + q["answer"] for q in c["questions"])]).lower()]
    assert found
    for concept in found:
        assert concept["cites"]
        assert all(cite.startswith("repo:") and cite.split(":")[1].split("/")[0] in guides for cite in concept["cites"])
