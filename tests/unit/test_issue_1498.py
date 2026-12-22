"""A control signals only the live watcher loop, never a pid that only `watch.json` remembers (#1498)."""

from __future__ import annotations

import fcntl
import os
import subprocess
import time

from careerbrew.day import watch


def test_no_signal_reaches_a_stranger_while_a_child_holds_the_lock(home):
    """After a killed loop its Python turn still holds `watch.lock`, and the system may reuse the loop's pid."""
    stranger = subprocess.Popen(["sleep", "30"])
    try:
        watch.write_state(state="on", pid=stranger.pid)
        watch.loop_lock_path().write_text(str(stranger.pid))
        with watch.lock_path().open("a+") as held:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            for control in (watch.pause, watch.resume, watch.reload):
                control()
            time.sleep(0.2)
            assert stranger.poll() is None
    finally:
        stranger.kill()
        stranger.wait()


def test_the_live_loop_is_the_target_whatever_the_state_file_says(home):
    watch.write_state(state="on", pid=999_999_999)
    announced = watch._announce()
    try:
        assert watch._signal_target() == os.getpid()
        assert [p.name for p in watch.loop_lock_path().parent.glob("watch.loop.*")] == ["watch.loop.lock"]
    finally:
        announced.close()
    assert watch._signal_target() is None
