"""A control signals only the live watcher loop, never a pid that only `watch.json` remembers (#1498)."""

from __future__ import annotations

import fcntl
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
