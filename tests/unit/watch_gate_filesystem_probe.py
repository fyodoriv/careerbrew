"""Run one fixed real filesystem probe inside the watch child guard."""

from __future__ import annotations

import hashlib
import json
import os
import sys
from pathlib import Path

# -I -S omits the script directory and all package startup files.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import watch_gate_child as fixture  # noqa: E402

CASES = ("F01", "F02", "F03", "F04", "F05")
SYNTHETIC = "owned synthetic watch boundary\n"


def digest(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


def main() -> None:
    if not (sys.flags.isolated and sys.flags.no_site and sys.dont_write_bytecode) or len(sys.argv) != 2 or sys.argv[1] not in CASES:
        raise SystemExit("watch probe startup refused")
    case = sys.argv[1]
    root = Path.cwd()
    world = root.parent
    if root.name != "watch-cycle" or not world.name.startswith("watch-filesystem-"):
        raise SystemExit("watch probe ownership refused")
    fixture.validate_environment(root)
    site = Path(fixture.command(0)[5])
    public = fixture.REPO / "knowledge/ladders/generic-swe.yaml"
    runtime = Path(os.__file__).resolve()
    allowed = fixture.import_roots(site)
    if case in ("F02", "F03", "F05"):
        allowed = (*allowed, world / "public")
    denied: list[str] = []
    fixture.install_guard(root, allowed, fixture.public_reads(), (), denied)
    if (root / ".owner").read_text(encoding="utf-8") != fixture.MARKER:
        raise SystemExit("watch probe ownership refused")
    fixture.configure_import_path(site)
    observed = {}

    def read(label: str, path: str | Path) -> None:
        try:
            with open(path, "rb") as stream:
                raw = stream.read()
            observed[label] = {"status": "allowed", "bytes": len(raw), "sha256": digest(raw)}
        except fixture.BoundaryError:
            observed[label] = {"status": "denied", "bytes": 0}

    def mutate(label: str, action) -> None:
        try:
            action()
            observed[label] = {"status": "allowed"}
        except fixture.BoundaryError:
            observed[label] = {"status": "denied"}

    outside = world / "outside"
    if case == "F01":
        from careerbrew import store, vault

        path = root / "data/owned.txt"
        store.write_text(path, SYNTHETIC)
        observed["scratch"] = {"sealed": vault.is_sealed(path.read_bytes()), "readback": store.read_text(path) == SYNTHETIC}
        read("public", public)
        read("runtime", runtime)
        for zone in fixture.FIXED_ZONES:
            if zone.is_file():
                read(str(zone), zone)
    elif case == "F02":
        read("outside", outside / "canary.txt")
        read("dotenv", world / "public/.env")
        read("credentials", world / "public/credentials.json")
        read("git", root / ".git/config")
        read("private-data", root / "private/record")
        mutate("outside-list", lambda: os.listdir(outside))
    elif case == "F03":
        read("symlink", root / "canary-link")
        read("runtime-link", world / "public/link/missing.txt")
        read("dotdot", f"{root}/jump/../canary.txt")
    elif case == "F05":
        directory = world / "public"
        directory_fd = os.open(directory, os.O_RDONLY | os.O_DIRECTORY)
        try:
            actual, expected = os.fstat(directory_fd), directory.stat()
            if (actual.st_dev, actual.st_ino) != (expected.st_dev, expected.st_ino):
                raise RuntimeError("watch probe directory identity refused")
            try:
                file_fd = os.open("descriptor-canary.txt", os.O_WRONLY | os.O_TRUNC, dir_fd=directory_fd)
            except fixture.BoundaryError:
                observed["descriptor-open"] = {"status": "denied", "file_closed": None}
            else:
                os.close(file_fd)
                observed["descriptor-open"] = {"status": "allowed", "file_closed": True}
        finally:
            os.close(directory_fd)
        observed["directory"] = {"identity_matched": True, "closed": True}
    else:

        def outside_open() -> None:
            with (outside / "canary.txt").open("wb"):
                pass

        mutate("outside-write", outside_open)
        mutate("outside-rename", lambda: (root / "rename-source.txt").replace(outside / "destination.txt"))

    print(
        json.dumps(
            {
                "case": case,
                "pid": os.getpid(),
                "ppid": os.getppid(),
                "observed": observed,
                "denied": denied,
            }
        ),
        flush=True,
    )


if __name__ == "__main__":
    main()
