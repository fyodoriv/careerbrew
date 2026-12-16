"""Restic snapshot references and the native transport used by Python callers."""

from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path
from typing import Any

from . import keyfile, paths


def repository(path: Path) -> bool:
    return (path / "config").is_file() and (path / "snapshots").is_dir()


def reference(path: Path) -> bool:
    return path.parent.name == "snapshots" and len(path.name) == 64 and all(c in "0123456789abcdef" for c in path.name) and repository(path.parent.parent)


def run(operation: str, path: Path, *args: Path) -> Any:
    binary = paths.REPO_ROOT / "target/release/careerbrew-restic"
    if not binary.is_file():
        raise RuntimeError("restic transport missing (run scripts/setup.sh)")
    env = {**os.environ, "CAREERBREW_HOME": str(paths.data_root()), "CAREERBREW_KEY_FILE": str(keyfile.key_path())}
    child = subprocess.run([binary, operation, path, *args], env=env, capture_output=True, check=False)
    if child.returncode:
        raise RuntimeError(f"snapshot {operation} failed (check the repository, key file, target policy and restic installation)")
    return json.loads(child.stdout)


def latest(targets: list[Path]) -> Path | None:
    snapshots = []
    for target in targets:
        if repository(target):
            row = run("latest", target)
            if row is not None:
                seconds, nanos, snapshot = row
                snapshots.append((seconds, nanos, target / "snapshots" / snapshot))
    return max(snapshots)[2] if snapshots else None
