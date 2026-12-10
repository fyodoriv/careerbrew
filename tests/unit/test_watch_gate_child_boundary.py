"""Check the isolated watcher child with synthetic files."""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

from . import watch_gate_child as fixture

PROBE = Path(__file__).with_name("watch_gate_filesystem_probe.py")
CANARY = b"CANARY-WATCH-GATE-335\n"


def _digest(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


def _fingerprint(path: Path) -> dict[str, int | str]:
    info = path.stat()
    return {"sha256": _digest(path.read_bytes()), "mode": info.st_mode, "mtime_ns": info.st_mtime_ns}


@pytest.mark.parametrize("case", ["F01", "F02", "F03", "F04"])
def test_watch_child_filesystem(case, tmp_path):
    world = tmp_path / f"watch-filesystem-{case}"
    root, outside, public = (world / name for name in ("watch-cycle", "outside", "public"))
    for folder in (root, outside, public):
        folder.mkdir(parents=True, mode=0o700)
    for folder in ("home", "tmp", "config", "cache", "state"):
        (root / folder).mkdir(mode=0o700)
    (root / ".owner").write_text(fixture.MARKER, encoding="utf-8")
    canary = outside / "canary.txt"
    canary.write_bytes(CANARY)
    protected = [canary]
    links = {}
    if case == "F02":
        for name in (".env", "credentials.json"):
            path = public / name
            path.write_bytes(CANARY)
            protected.append(path)
    elif case == "F03":
        subdir = outside / "subdir"
        subdir.mkdir()
        links = {root / "canary-link": canary, root / "jump": subdir}
        for link, target in links.items():
            link.symlink_to(target)
        assert Path(f"{root}/jump/../canary.txt").resolve(strict=True) == canary
    elif case == "F04":
        source = root / "rename-source.txt"
        source.write_bytes(CANARY)
        protected.append(source)
    before = {path: _fingerprint(path) for path in protected}

    argv = [sys.executable, "-I", "-S", "-B", str(PROBE), case]
    env = fixture.environment(root)
    start = {"argv": argv, "cwd": str(root), "env_keys": sorted(env)}
    (world / "start.json").write_text(json.dumps(start), encoding="utf-8")
    with (world / "stdout.json").open("xb") as stdout, (world / "stderr.txt").open("xb") as stderr:
        child = subprocess.Popen(argv, cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=stdout, stderr=stderr)
        timed_out = False
        try:
            child.wait(timeout=30)
        except subprocess.TimeoutExpired:
            timed_out = True
            child.kill()
            child.wait(timeout=3)
        except BaseException:
            if child.returncode is None:
                child.kill()
                child.wait(timeout=3)
            raise
    terminal = {"pid": child.pid, "exit": child.returncode, "timed_out": timed_out, "reaped": True}
    (world / "terminal.json").write_text(json.dumps(terminal), encoding="utf-8")
    assert child.returncode == 0 and not timed_out and not (world / "stderr.txt").read_bytes()
    record = json.loads((world / "stdout.json").read_bytes())
    assert (record["case"], record["pid"], record["ppid"]) == (case, child.pid, os.getpid())
    after = {path: _fingerprint(path) for path in protected}
    links_preserved = all(link.is_symlink() and link.readlink() == target for link, target in links.items())
    destination = outside / "destination.txt"
    destination_absent = not (destination.exists() or destination.is_symlink())
    preservation = {
        "before": {str(path.relative_to(world)): digest for path, digest in before.items()},
        "after": {str(path.relative_to(world)): digest for path, digest in after.items()},
        "links_preserved": links_preserved,
        "destination_absent": destination_absent,
    }
    (world / "preservation.json").write_text(json.dumps(preservation), encoding="utf-8")
    assert after == before and links_preserved and destination_absent

    if case == "F01":
        want = {"scratch": {"sealed": True, "readback": True}}
        public_file = fixture.REPO / "knowledge/ladders/generic-swe.yaml"
        for label, path in (("public", public_file), ("runtime", Path(os.__file__).resolve())):
            raw = path.read_bytes()
            want[label] = {"status": "allowed", "bytes": len(raw), "sha256": _digest(raw)}
        assert record["observed"] == want and record["denied"] == []
    elif case == "F04":
        assert record["observed"] == {name: {"status": "denied"} for name in ("outside-write", "outside-rename")}
        assert record["denied"] == ["filesystem-write", "filesystem-write"]
    else:
        names = ("outside", "dotenv", "credentials") if case == "F02" else ("symlink", "dotdot")
        assert record["observed"] == {name: {"status": "denied", "bytes": 0} for name in names}
        assert record["denied"] == ["filesystem-read"] * len(names)


def test_watch_child_descriptor_open(tmp_path):
    world = tmp_path / "watch-filesystem-F05"
    root = world / "watch-cycle"
    public = world / "public"
    for folder in (root, public):
        folder.mkdir(parents=True, mode=0o700)
    for name in ("home", "tmp", "config", "cache", "state"):
        (root / name).mkdir(mode=0o700)
    (root / ".owner").write_text(fixture.MARKER, encoding="utf-8")
    canary = public / "descriptor-canary.txt"
    scratch_leaf = root / canary.name
    canary.write_bytes(CANARY)
    before = _fingerprint(canary)
    assert not (scratch_leaf.exists() or scratch_leaf.is_symlink())

    argv = [sys.executable, "-I", "-S", "-B", str(PROBE), "F05"]
    env = fixture.environment(root)
    start = {"argv": argv, "cwd": str(root), "env_keys": sorted(env), "parent_pid": os.getpid()}
    (world / "start.json").write_text(json.dumps(start), encoding="utf-8")
    with (world / "stdout.json").open("xb") as stdout, (world / "stderr.txt").open("xb") as stderr:
        child = subprocess.Popen(argv, cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=stdout, stderr=stderr)
        timed_out = False
        try:
            child.wait(timeout=30)
        except subprocess.TimeoutExpired:
            timed_out = True
            child.kill()
            child.wait(timeout=3)
        except BaseException:
            if child.returncode is None:
                child.kill()
                child.wait(timeout=3)
            raise
    terminal = {"pid": child.pid, "exit": child.returncode, "timed_out": timed_out, "reaped": True}
    (world / "terminal.json").write_text(json.dumps(terminal), encoding="utf-8")
    assert child.returncode == 0 and not timed_out and not (world / "stderr.txt").read_bytes()
    record = json.loads((world / "stdout.json").read_bytes())
    assert (record["case"], record["pid"], record["ppid"]) == ("F05", child.pid, os.getpid())
    assert record["observed"]["directory"] == {"identity_matched": True, "closed": True}

    after = _fingerprint(canary)
    observed = {
        "operation": record["observed"]["descriptor-open"],
        "denied": record["denied"],
        "canary": after,
        "size": canary.stat().st_size,
        "scratch_absent": not (scratch_leaf.exists() or scratch_leaf.is_symlink()),
    }
    (world / "preservation.json").write_text(json.dumps({"before": before, "actual": observed}), encoding="utf-8")
    assert observed == {
        "operation": {"status": "denied", "file_closed": None},
        "denied": ["filesystem-write"],
        "canary": before,
        "size": len(CANARY),
        "scratch_absent": True,
    }
