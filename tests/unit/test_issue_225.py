"""Issue #225: a dirty checkout still fetches, reports its real `behind`, and fast-forwards when git allows it.

Every checkout here is a temp git repo with a temp bare remote (synthetic files only).
"""

from __future__ import annotations

from pathlib import Path

import pytest

from careerbrew import config, paths, plugins
from careerbrew.workday import self_update, start
from tests.unit.test_issue_260 import git, push_new_commit, remote_with_clone


@pytest.fixture(autouse=True)
def pinned(monkeypatch):
    monkeypatch.setenv("GIT_CONFIG_GLOBAL", "/dev/null")  # never the owner's hooks or settings
    monkeypatch.setenv("GIT_CONFIG_NOSYSTEM", "1")
    for k in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"):
        monkeypatch.delenv(k, raising=False)


def test_dirty_checkout_reports_its_real_behind_count(tmp_path):
    """Before the fix the dirty check returned before `git fetch`, so a checkout 4 commits behind said `behind: 0`."""
    bare, dirty = remote_with_clone(tmp_path, "dirty")
    push_new_commit(tmp_path, bare, n=4, touch="README.md")
    (dirty / "README.md").write_text("my unsaved edit\n")
    head = git(dirty, "rev-parse", "HEAD")
    got = start.refresh_one(str(dirty))
    assert got["status"] == "local changes" and got["behind"] == 4
    assert (dirty / "README.md").read_text() == "my unsaved edit\n" and git(dirty, "rev-parse", "HEAD") == head


def test_dirty_checkout_fast_forwards_when_upstream_misses_the_edited_files(tmp_path):
    bare, dirty = remote_with_clone(tmp_path, "dirty")
    remote_head = push_new_commit(tmp_path, bare, n=2)  # new files only
    (dirty / "README.md").write_text("my unsaved edit\n")
    before = git(dirty, "rev-parse", "--short=12", "HEAD")
    got = start.refresh_one(str(dirty))
    assert got["status"] == start.FF_KEPT == "fast-forwarded (local changes kept)"
    assert got["behind"] == 2 and got["before"] == before and got["after"] == git(dirty, "rev-parse", "--short=12", "HEAD")
    assert git(dirty, "rev-parse", "HEAD") == remote_head
    assert (dirty / "README.md").read_text() == "my unsaved edit\n"  # the edit stays
    assert start.moved(got["status"]) and got["status"] not in start.NOT_TOUCHED


def test_staged_edit_is_kept_too(tmp_path):
    bare, dirty = remote_with_clone(tmp_path, "dirty")
    push_new_commit(tmp_path, bare)
    (dirty / "README.md").write_text("staged edit\n")
    git(dirty, "add", "README.md")
    assert start.refresh_one(str(dirty))["status"] == start.FF_KEPT
    assert git(dirty, "diff", "--cached", "--name-only") == "README.md"


def test_dirty_current_checkout_is_not_a_fast_forward(tmp_path):
    _bare, dirty = remote_with_clone(tmp_path, "dirty")
    (dirty / "README.md").write_text("my unsaved edit\n")
    got = start.refresh_one(str(dirty))
    assert got["status"] == "local changes" and got["behind"] == 0


def test_dirty_checkout_with_local_commits_is_left_alone(tmp_path):
    bare, dirty = remote_with_clone(tmp_path, "dirty")
    push_new_commit(tmp_path, bare)
    (dirty / "mine.txt").write_text("local\n")
    git(dirty, "add", "mine.txt")
    git(dirty, "commit", "--quiet", "-m", "local work")
    (dirty / "README.md").write_text("my unsaved edit\n")
    head = git(dirty, "rev-parse", "HEAD")
    got = start.refresh_one(str(dirty))
    assert got["status"] == "local changes" and got["behind"] == 1
    assert git(dirty, "rev-parse", "HEAD") == head


def test_clean_checkout_still_reads_fast_forwarded(tmp_path):
    bare, clean = remote_with_clone(tmp_path, "clean")
    push_new_commit(tmp_path, bare)
    assert start.refresh_one(str(clean))["status"] == "fast-forwarded"


def test_self_update_counts_a_kept_fast_forward_as_updated(tmp_path, monkeypatch):
    bare, checkout = remote_with_clone(tmp_path, "source")
    push_new_commit(tmp_path, bare)
    (checkout / "README.md").write_text("my unsaved edit\n")
    monkeypatch.setattr(paths, "REPO_ROOT", checkout)
    monkeypatch.setattr(config, "get", lambda key: ["careerbrew"] if key == "work_checkouts" else None)
    monkeypatch.setattr(plugins, "installed", lambda: [])
    monkeypatch.setattr(self_update, "declared_steps", lambda: [])
    monkeypatch.setattr(self_update, "launcher_ready", lambda: True)
    monkeypatch.setattr(self_update, "primary_agent_roots", lambda: {})
    monkeypatch.setattr(self_update, "repair_detail", lambda argv, cwd: (True, ""))
    got = self_update.run(force=True)
    assert got["ok"] and got["updated"]
    assert [r["status"] for r in got["refresh"]] == [start.FF_KEPT]


def test_work_day_skill_keeps_lessons_off_a_pull_only_checkout():
    """The skill rule and its regression eval stay together (AGENTS.md rules 13 and 14)."""
    root = Path(__file__).resolve().parents[2]
    skill = (root / "skills" / "careerbrew-work-day" / "SKILL.md").read_text(encoding="utf-8")
    assert "On a pull-only checkout" in skill and "never append to the tracked `LESSONS.md`" in skill
    assert "careerbrew plugin refresh" in skill and "careerbrew privacy scan --file" in skill
    assert "id: work-day-lesson-on-pull-only-checkout" in (root / "evals" / "cases" / "024-work-day.yaml").read_text(encoding="utf-8")
