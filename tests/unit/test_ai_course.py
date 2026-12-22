"""The AI engineering exercises and the script that fetches the reading course."""

import os
import subprocess

import pytest

from careerbrew import paths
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
