"""Fixed synthetic child for the watch-cycle resource test."""

from __future__ import annotations

import json
import os
import posix
import resource
import stat
import sys
from pathlib import Path
from zoneinfo import ZoneInfo

REPO = Path(__file__).resolve().parents[2]
MARKER = "owned watch-cycle fixture v1\n"
PRESSURE_MIB = 144
ZONE_ROOT = Path("/usr/share/zoneinfo")
FIXED_ZONES = (ZONE_ROOT / "UTC", ZONE_ROOT / "Etc/GMT+4")


def environment(root: Path) -> dict[str, str]:
    values = {
        "HOME": "home",
        "TMPDIR": "tmp",
        "XDG_CONFIG_HOME": "config",
        "XDG_CACHE_HOME": "cache",
        "XDG_STATE_HOME": "state",
        "CAREERBREW_HOME": "data",
        "CAREERBREW_KEY_FILE": "key",
        "CAREERBREW_PAIR_KEY_FILE": "pair",
        "CAREERBREW_COMMANDS_DIR": "commands",
        "CAREERBREW_CLAUDE_CONFIG": "claude.json",
        "CAREERBREW_CODEX_CONFIG": "codex.toml",
        "CAREERBREW_BACKUP_DIRS": "backups",
        "CAREERBREW_PUBLIC_CARDS": "cards",
    }
    return {
        **{name: str(root / path) for name, path in values.items()},
        "PATH": os.defpath,
        "LC_CTYPE": "C.UTF-8",
        "TZ": "Etc/GMT+4",
        "CAREERBREW_NOW": "2026-11-02T09:00:00-04:00",
        "CAREERBREW_POSTHOG_KEY": "",
        "CAREERBREW_NOTIFY": "off",
        "CAREERBREW_LLM": "off",
        "CAREERBREW_EVENTS": "off",
        "CAREERBREW_ENCRYPT": "on",
        "DO_NOT_TRACK": "1",
    }


def command(pressure: int) -> list[str]:
    version = f"python{sys.version_info.major}.{sys.version_info.minor}"
    site = Path(sys.executable).parent.parent / "lib" / version / "site-packages"
    return [sys.executable, "-I", "-S", "-B", __file__, str(site), str(pressure)]


def rss_mib() -> float:
    return resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / (1024 * 1024 if sys.platform == "darwin" else 1024)


def validate_environment(root: Path) -> None:
    if sys.platform == "darwin":
        os.environ.pop("__CF_USER_TEXT_ENCODING", None)
    if dict(os.environ) != environment(root):
        raise SystemExit("watch fixture environment refused")


def import_roots(site: Path) -> tuple[Path, ...]:
    return (REPO / "src", site, Path(os.__file__).resolve().parent)


def configure_import_path(site: Path) -> None:
    source, packages, stdlib = import_roots(site)
    sys.path[:] = [str(stdlib), str(stdlib / "lib-dynload"), str(packages), str(source)]


def public_reads() -> dict[str, Path]:
    reads = {
        str(REPO / "knowledge/ladders/generic-swe.yaml"): REPO / "knowledge/ladders/generic-swe.yaml",
        "/dev/null": Path("/dev/null"),
    }
    # Each watcher cycle hashes the public company loops to notice a changed one.
    for path in sorted((REPO / "knowledge/companies").glob("*.yaml")):
        reads[str(path)] = path
    for path in FIXED_ZONES:
        target = path.resolve()
        if target.is_relative_to(ZONE_ROOT.resolve()) and target.is_file():
            reads[str(path)] = target
    if sys.platform == "darwin":
        path = Path("/System/Library/CoreServices/SystemVersion.plist")
        reads[str(path)] = path
    return reads


class BoundaryError(PermissionError):
    """A fixed test-child audit refusal."""


def install_guard(
    root: Path,
    readonly_roots: tuple[Path, ...],
    exact_reads: dict[str, Path],
    exact_directories: tuple[Path, ...],
    denied: list[str],
    refused: list[str] | None = None,
) -> None:
    if Path.cwd() != root or any(path.resolve(strict=True) != path or not path.is_dir() for path in (root, *readonly_roots, *exact_directories)):
        raise RuntimeError("watch fixture path binding refused")
    sensitive_names = {".git", "private", ".ssh", ".aws", ".netrc", "credentials.json", "credentials.yaml", "credentials.yml", "credentials.toml"}
    mutation_fds = {
        "os.mkdir": 2,
        "os.remove": 1,
        "os.rmdir": 1,
        "os.chmod": 2,
        "os.chown": 3,
        "os.utime": 3,
    }

    def refuse(kind: str, where: object = None) -> None:
        denied.append(kind)
        if refused is not None:
            refused.append(f"{kind} {where}")
        raise BoundaryError(kind)

    # Imports repeatedly visit the same immutable runtime directories. Cache
    # those prefixes only for this child. Scratch paths always resolve afresh.
    runtime_dirs = {str(base) for base in readonly_roots}
    runtime_prefixes = tuple(base + "/" for base in runtime_dirs)

    def runtime_read(spelling: str, operation: str) -> None:
        parent, leaf = os.path.split(spelling)
        name = leaf.casefold()
        if name in sensitive_names or name == ".env" or name.startswith(".env."):
            refuse(operation, spelling)
        if parent not in runtime_dirs:
            runtime_read(parent, operation)
        try:
            mode = os.lstat(spelling).st_mode
        except (FileNotFoundError, NotADirectoryError):
            return
        if stat.S_ISLNK(mode):
            refuse(operation, spelling)
        if stat.S_ISDIR(mode):
            runtime_dirs.add(spelling)

    def check(value, operation: str) -> None:
        if isinstance(value, int):
            refuse(operation, f"descriptor {value}")
        spelling = os.fsdecode(value)
        if operation in {"filesystem-read", "filesystem-enumerate"} and spelling.startswith(runtime_prefixes) and os.path.normpath(spelling) == spelling:
            runtime_read(spelling, operation)
            return
        raw = Path(spelling)
        if ".." in raw.parts:
            refuse(operation, spelling)
        path = raw if raw.is_absolute() else root / raw
        try:
            resolved = path.resolve()
        except (OSError, RuntimeError):
            refuse(operation, spelling)
            return
        if operation == "filesystem-read" and path in FIXED_ZONES and not path.exists():
            # A missing system zone lets Python try the installed tzdata package.
            raise FileNotFoundError(spelling)
        if operation == "filesystem-read" and exact_reads.get(spelling) == resolved:
            if spelling == "/dev/null":
                return
            info = resolved.lstat()
            if stat.S_ISREG(info.st_mode) and (path in FIXED_ZONES or resolved.is_relative_to(REPO) or (info.st_uid == 0 and not info.st_mode & 0o022)):
                return
        if resolved != path:
            refuse(operation, spelling)
        for base in (root, *readonly_roots):
            if path.is_relative_to(base):
                names = {part.casefold() for part in path.relative_to(base).parts}
                if names & sensitive_names or any(name == ".env" or name.startswith(".env.") for name in names):
                    refuse(operation, spelling)
                if base == root or operation in {"filesystem-read", "filesystem-enumerate"}:
                    return
        if operation == "filesystem-enumerate" and path in exact_directories and spelling == str(path):
            return
        refuse(operation, spelling)

    def open_operation(flags: int) -> str:
        writing = flags & (os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_TRUNC | os.O_APPEND)
        return "filesystem-write" if writing else "filesystem-read"

    # os.fdopen reuses an already checked descriptor when the store creates its key.
    opened_files: dict[int, tuple[int, int]] = {}
    primitive_open = os.open

    def guarded_open(path, flags, mode=0o777, *, dir_fd=None):
        if dir_fd is not None:
            refuse(open_operation(flags), f"{os.fsdecode(path)} relative to a descriptor")
        fd = primitive_open(path, flags, mode)
        info = os.fstat(fd)
        opened_files[fd] = (info.st_dev, info.st_ino)
        return fd

    def audit(event, args):
        if event.startswith("socket.") or event in {"subprocess.Popen", "os.system", "os.posix_spawn", "os.exec", "os.fork", "os.forkpty", "pty.spawn"}:
            refuse("process-or-network")
        if event == "open":
            path, _, flags = args
            operation = open_operation(flags)
            if isinstance(path, int):
                info = os.fstat(path)
                if opened_files.get(path) != (info.st_dev, info.st_ino):
                    refuse(operation, f"descriptor {path}")
            else:
                check(path, operation)
        elif event in {"os.listdir", "os.scandir"}:
            check(root if args[0] is None else args[0], "filesystem-enumerate")
        elif event == "os.rename":
            if any(fd not in (None, -1) for fd in args[2:4]):
                refuse("filesystem-write")
            check(args[0], "filesystem-write")
            check(args[1], "filesystem-write")
        elif event in mutation_fds:
            if args[mutation_fds[event]] not in (None, -1):
                refuse("filesystem-write")
            check(args[0], "filesystem-write")
        elif event == "os.truncate":
            check(args[0], "filesystem-write")
        elif event in {"os.chdir", "os.link", "os.symlink"}:
            refuse("filesystem-write")

    sys.addaudithook(audit)
    os.open = posix.open = guarded_open


def main() -> None:
    if not (sys.flags.isolated and sys.flags.no_site and sys.dont_write_bytecode) or len(sys.argv) != 3:
        raise SystemExit("watch fixture startup refused")
    site, pressure = Path(sys.argv[1]), sys.argv[2]
    root = Path.cwd()
    if pressure not in ("0", str(PRESSURE_MIB)) or str(site) != command(0)[5] or not site.is_dir() or root.name != "watch-cycle":
        raise SystemExit("watch fixture input refused")
    validate_environment(root)
    # ZoneInfo keeps a loaded zone in its class cache while a reference lives, so the
    # watcher's later lookups of the fixed zone read no zoneinfo file under the guard.
    zones = (ZoneInfo(os.environ["TZ"]), ZoneInfo("UTC"))
    denied: list[str] = []
    refused: list[str] = []
    install_guard(root, import_roots(site), public_reads(), (REPO / "knowledge/ladders", REPO / "knowledge/companies"), denied, refused)
    if (root / ".owner").read_text(encoding="utf-8") != MARKER:
        raise SystemExit("watch fixture ownership refused")
    startup = rss_mib()
    configure_import_path(site)
    from careerbrew import store
    from careerbrew.day import watch
    from careerbrew.work import evidence

    allocation = None
    if pressure != "0":
        allocation = bytearray(PRESSURE_MIB * 1024 * 1024)
        for offset in range(0, len(allocation), os.sysconf("SC_PAGE_SIZE")):
            allocation[offset] = 1
    try:
        evidence.note("feat: shipped search", ["delivery"])
        before_cycle = rss_mib()
        first = watch.run_cycle()
        second = watch.run_cycle()
        cursors = store.read_json(watch.cursors_path())
        record = {
            "pid": os.getpid(),
            "ppid": os.getppid(),
            "pgid": os.getpgrp(),
            "sid": os.getsid(0),
            "startup_rss_mib": startup,
            "before_cycle_rss_mib": before_cycle,
            "pressure_mib": int(pressure),
            "cycles": [{key: cycle[key] for key in ("added", "cpu_ms", "rss_mb")} for cycle in (first, second)],
            "cursors": {name: cursors[name]["ok"] for name in ("evidence", "calendar")},
            "denied": denied,
            "refused": refused,
        }
    finally:
        del allocation, zones
    print(json.dumps(record), flush=True)


if __name__ == "__main__":
    main()
