"""A control signals only the live watcher loop, never a pid that only `watch.json` remembers (#1498)."""

from __future__ import annotations

import contextlib
import fcntl
import os
import subprocess
import sys
from collections.abc import Iterator
from pathlib import Path

import pytest

from careerbrew.day import watch

# A child that locks the files it is given, writes its pid into them and names each signal; a line on stdin ends it.
_CHILD = """
import fcntl, os, signal, sys
held = []
for path in sys.argv[1:]:
    held.append(open(path, "w"))
    fcntl.flock(held[-1], fcntl.LOCK_EX)
    held[-1].write(str(os.getpid()))
    held[-1].flush()
for number in (signal.SIGUSR1, signal.SIGUSR2, signal.SIGTERM):
    signal.signal(number, lambda n, _frame: print(signal.Signals(n).name, flush=True))
print("ready", flush=True)
sys.stdin.readline()
print("end", flush=True)
"""


@contextlib.contextmanager
def _child(*locks: Path) -> Iterator[subprocess.Popen[str]]:
    proc = subprocess.Popen([sys.executable, "-c", _CHILD, *map(str, locks)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)  # noqa: S603
    try:
        assert proc.stdout and proc.stdout.readline() == "ready\n"
        yield proc
    finally:
        proc.kill()
        proc.wait()


def _heard(proc: subprocess.Popen[str]) -> set[str]:
    """Every signal sent before this call: it reaches the child before the line that ends it."""
    words = proc.communicate("\n", timeout=10)[0].split()
    assert words.pop() == "end"
    return set(words)


def test_only_the_live_loop_gets_a_control(home):
    with _child(watch.lock_path(), watch.loop_lock_path()) as live, _child() as other:
        watch.write_state(state="on", pid=other.pid)
        for control in (watch.pause, watch.resume, watch.reload):
            control()
        assert _heard(live) == {"SIGUSR1", "SIGUSR2"}
        assert _heard(other) == set()


@pytest.mark.parametrize("left_over", [False, True])
def test_without_a_held_loop_file_no_pid_gets_a_signal(home, left_over):
    """An older watcher has no loop file; after a killed loop its turn still holds `watch.lock`."""
    with _child() as other:
        watch.write_state(state="on", pid=other.pid)
        if left_over:
            watch.loop_lock_path().write_text(str(other.pid))
        with watch.lock_path().open("a+") as held:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            for control in (watch.pause, watch.resume, watch.reload):
                control()
        assert _heard(other) == set()


def test_a_folder_as_the_loop_file_refuses_before_any_write(home):
    watch.write_state(state="on")
    watch.loop_lock_path().mkdir()
    before = watch.state_path().read_bytes()
    for control in (watch.start, watch.reload, watch.pause, watch.resume, watch.stop):
        with pytest.raises(RuntimeError, match="is a folder"):
            control()
    assert watch.state_path().read_bytes() == before


def test_the_loop_announces_one_file_with_its_pid(home):
    announced = watch._announce()
    try:
        assert watch.loop_lock_path().read_text() == str(os.getpid())
        assert [p.name for p in watch.loop_lock_path().parent.glob("watch.loop.*")] == ["watch.loop.lock"]
    finally:
        announced.close()
