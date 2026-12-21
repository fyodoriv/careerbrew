"""Parallel task writers must keep each returned ID attached to its title (#810)."""

import fcntl
import multiprocessing
from concurrent.futures import ProcessPoolExecutor

import pytest

from careerbrew.day import inbox
from careerbrew.work import priorities


def _add_batch(prefix):
    return [priorities.add(f"{prefix}-{i}", 3, 3, 1, [])["id"] for i in range(15)]


def test_concurrent_adds_keep_each_returned_id(home):
    # Reuse two workers, but start each round with an empty task file.
    with ProcessPoolExecutor(2, mp_context=multiprocessing.get_context("spawn")) as pool:
        for _ in range(10):
            priorities.save([])
            batches = list(pool.map(_add_batch, ("a", "b")))
            stored = priorities.load()
            assert len(stored) == 30
            assert len({t["id"] for t in stored}) == 30
            assert {t["title"]: t["id"] for t in stored} == {f"{prefix}-{i}": tid for prefix, batch in zip(("a", "b"), batches, strict=True) for i, tid in enumerate(batch)}


def test_new_id_follows_highest_numeric_suffix(home):
    priorities.save([{"id": "t1000"}, {"id": "t003"}, {"id": "legacy"}])
    assert priorities.add("next", 3, 3, 1, [])["id"] == "t1001"


def test_task_writers_hold_the_same_lock_from_load_to_save(home, monkeypatch):
    original_load, original_save = priorities.load, priorities.save

    def check_lock():
        with priorities.tasks_path().with_name(".tasks.yaml.lock").open("a") as other, pytest.raises(BlockingIOError):
            fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)

    def load():
        check_lock()
        return original_load()

    def save(tasks):
        check_lock()
        original_save(tasks)

    monkeypatch.setattr(priorities, "load", load)
    monkeypatch.setattr(priorities, "save", save)
    task = priorities.add("proposal", 3, 3, 1, [], source="agent", why="review")
    tid = task["id"]
    inbox._set_task_status(tid, "open")
    inbox._save([{"id": "q1", "type": "question", "kind": "competency", "status": "open", "data": {"task": tid}}])
    monkeypatch.setattr(inbox, "_competency_ids", lambda: {"design"})
    inbox.answer("q1", "design")
    priorities.regrade(tid, impact=5)
    priorities.record_impact(tid, expected="less waiting")
    priorities.done(tid, None)
    stored = original_load()[0]
    assert stored["status"] == "done" and "actual_h" not in stored
    assert stored["competencies"] == ["design"] and stored["impact"] == 5


def test_late_inbox_decision_cannot_reopen_a_completed_task(home):
    tid = priorities.add("proposal", 3, 3, 1, [], source="agent", why="review")["id"]
    priorities.done(tid, 1)
    inbox._set_task_status(tid, "open")
    assert priorities.load()[0]["status"] == "done"


def test_only_the_empty_task_lock_is_invisible_to_web_changes(home):
    from careerbrew import server

    lock = priorities.tasks_path().with_name(".tasks.yaml.lock")
    before = server.files_version()
    lock.touch()
    assert server.files_version() == before
    priorities.add("synthetic edit", 3, 3, 1, [])
    after = server.files_version()
    assert after != before
    lock.write_text("unexpected content")
    assert server.files_version() != after
