"""`python -m careerbrew.checkup_runs last|record ...`: the command a plugin's checkup runs (issue #1957).

The Rust `checkup-runs` program owns the history. This only starts it from any folder.
Temporary: issue #1986 gives plugins a native command before the Python package goes away.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

from .paths import REPO_ROOT

# How many words come before the repo folders.
_BEFORE_REPOS = {"last": 2, "record": 3}


def main(argv: list[str]) -> int:
    start = _BEFORE_REPOS.get(argv[0] if argv else "")
    if start and len(argv) >= start:
        # Cargo runs in careerbrew's checkout, so the caller's folders (default: this one) go as full paths.
        argv = argv[:start] + [os.path.abspath(repo) for repo in argv[start:] or ["."]]
    cargo = shutil.which("cargo") or str(Path.home() / ".cargo" / "bin" / "cargo")
    run = [cargo, "run", "--locked", "--release", "-p", "careerbrew-cli", "--bin", "checkup-runs", "--"]
    try:
        return subprocess.run(run + argv, cwd=REPO_ROOT, check=False).returncode  # rustup reads the toolchain pin from here
    except OSError:
        print("checkup_runs needs cargo (Rust): run scripts/setup.sh in the careerbrew checkout", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
