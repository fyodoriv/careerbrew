"""Wait for apt's package-list update. The workflow bounds the wait with timeout."""

import fcntl
from pathlib import Path


def wait_for_apt(lock_path: Path) -> None:
    try:
        lock_file = lock_path.open("rb")
    except FileNotFoundError:
        return
    with lock_file:
        # apt uses a POSIX record lock. Closing our descriptor releases the shared lock.
        fcntl.lockf(lock_file, fcntl.LOCK_SH)


if __name__ == "__main__":
    wait_for_apt(Path("/var/lib/apt/lists/lock"))
