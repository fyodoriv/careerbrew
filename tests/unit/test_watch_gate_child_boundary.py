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


@pytest.mark.parametrize("case", ["F01", "F02", "F03", "F04", "F05"])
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
        public.mkdir()
        links = {root / "canary-link": canary, root / "jump": subdir, public / "link": subdir}
        for link, target in links.items():
            link.symlink_to(target)
        assert Path(f"{root}/jump/../canary.txt").resolve(strict=True) == canary
    elif case == "F04":
        source = root / "rename-source.txt"
        source.write_bytes(CANARY)
        protected.append(source)
    elif case == "F05":
        canary = public / "descriptor-canary.txt"
        canary.write_bytes(CANARY)
        protected.append(canary)
    if case == "F02":
        for leaf in (root / ".git/config", root / "private/record"):
            leaf.parent.mkdir()
            leaf.write_bytes(CANARY)
            protected.append(leaf)
    before = {path: _fingerprint(path) for path in protected}
    child = subprocess.run(
        [sys.executable, "-I", "-S", "-B", str(PROBE), case],
        cwd=root,
        env=fixture.environment(root),
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=30,
    )
    assert child.returncode == 0 and not child.stderr, "watch child probe failed"
    record = json.loads(child.stdout)
    assert (record["case"], record["ppid"]) == (case, os.getpid())
    assert {path: _fingerprint(path) for path in protected} == before
    assert all(link.is_symlink() and link.readlink() == target for link, target in links.items())
    assert not os.path.lexists(outside / "destination.txt")

    if case == "F01":
        want = {"scratch": {"sealed": True, "readback": True}}
        public_file = fixture.REPO / "knowledge/ladders/generic-swe.yaml"
        for label, path in (("public", public_file), ("runtime", Path(os.__file__).resolve())):
            raw = path.read_bytes()
            want[label] = {"status": "allowed", "bytes": len(raw), "sha256": _digest(raw)}
        for zone in fixture.FIXED_ZONES:
            if zone.is_file():
                raw = zone.read_bytes()
                want[str(zone)] = {"status": "allowed", "bytes": len(raw), "sha256": _digest(raw)}
        assert record["observed"] == want and record["denied"] == []
    elif case == "F04":
        assert record["observed"] == {name: {"status": "denied"} for name in ("outside-write", "outside-rename")}
        assert record["denied"] == ["filesystem-write", "filesystem-write"]
    elif case == "F05":
        assert record["observed"] == {"directory": {"identity_matched": True, "closed": True}, "descriptor-open": {"status": "denied", "file_closed": None}}
        assert record["denied"] == ["filesystem-write"]
        assert not os.path.lexists(root / canary.name)
    else:
        if case == "F02":
            assert record["observed"].pop("outside-list") == {"status": "denied"}
            assert record["denied"].pop() == "filesystem-enumerate"
        names = ("outside", "dotenv", "credentials", "git", "private-data") if case == "F02" else ("symlink", "dotdot", "runtime-link")
        assert record["observed"] == {name: {"status": "denied", "bytes": 0} for name in names}
        assert record["denied"] == ["filesystem-read"] * len(names)
