"""Refresh work-day inputs before reading a plan (#330).

Lifecycle: the data root holds one encrypted success stamp for 30 minutes.
Child output is discarded because plugin installs can name private paths.
"""

from __future__ import annotations

import fcntl
import os
import shutil
import subprocess
from pathlib import Path
from typing import Any

from .. import calendar, paths, store, vault
from ..agent_workflows import primary_agent_roots
from . import start


def declared_steps() -> list[dict[str, Any]]:
    from . import steps

    return [{**s, **steps.resolve(s["step"], origin=s["from"])} for s in steps.declared()]


def repair(argv: list[str], cwd: Path) -> bool:
    env = None
    if argv[1:] == ["sync"] and Path(argv[0]).name == "agentbrew":
        # Agentbrew's LaunchAgent checks expect a shell outside the active venv.
        env = os.environ.copy()
        venv = env.pop("VIRTUAL_ENV", None)
        if venv and "PATH" in env:
            venv_bin = os.path.realpath(Path(venv) / "bin")
            env["PATH"] = os.pathsep.join(entry for entry in env["PATH"].split(os.pathsep) if os.path.realpath(entry) != venv_bin)
    try:
        done = subprocess.run(argv, cwd=cwd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL, timeout=300, check=False)  # noqa: S603
    except (OSError, subprocess.TimeoutExpired):
        return False
    return done.returncode == 0


def launcher_ready() -> bool:
    launcher = Path(os.environ.get("CAREERBREW_BIN_DIR", str(Path.home() / ".local/bin"))) / "careerbrew"
    try:
        with launcher.open("rb") as stream:
            return os.access(launcher, os.X_OK) and b"# careerbrew launcher, written by scripts/install-launcher.sh" in stream.read(4096)
    except OSError:
        return False


FRESH_SECONDS = 30 * 60


def _clean_heads(found: list[dict[str, Any]]) -> dict[str, str]:
    """Capture local HEAD, branch and upstream only for clean, tracking checkouts."""
    heads = {}
    for checkout in found:
        top = checkout["top"]
        rc, status = start._git(top, "status", "--porcelain=v2", "--branch", "--untracked-files=no", seconds=10)
        rows = status.splitlines()
        if rc or any(not row.startswith("# branch.") for row in rows) or "# branch.ab +0 -0" not in rows:
            return {}
        heads[top] = status
    return heads


def _recent_success(stamp: Path, own: str, clients: dict[str, str], found: list[dict[str, Any]]) -> int | None:
    try:
        saved = store.read_json(stamp, create_key=False)
    except (OSError, ValueError, vault.VaultError):
        return None
    if not isinstance(saved, dict) or saved.get("root") != own or saved.get("clients") != clients:
        return None
    at = saved.get("at")
    now = calendar.now_utc().timestamp()
    if type(at) is not int or not now - FRESH_SECONDS < at <= now:
        return None
    if saved.get("heads") and launcher_ready() and _clean_heads(found) == saved["heads"]:
        return int((now - at) // 60)
    return None


def run(*, force: bool = False) -> dict[str, Any]:
    root = paths.data_root()
    lock = os.open(root, os.O_RDONLY)
    try:
        fcntl.flock(lock, fcntl.LOCK_EX)
        return _run(root / "work" / "update-success.json", force)
    finally:
        os.close(lock)


def _run(stamp: Path, force: bool) -> dict[str, Any]:
    from .steps import StepError

    root = paths.REPO_ROOT
    discovery_ok = True
    try:
        declared = declared_steps()
    except StepError:
        discovery_ok = False
        declared = []  # stale declarations must not prevent refreshing their owning sources
    lookup: start.CheckoutLookup = {}
    found = start.checkouts(declared, lookup=lookup)
    own = start.toplevel(root, lookup=lookup) or str(root)
    del lookup  # Discovery only; refresh must observe current Git state.
    if not any(c["top"] == own for c in found):
        found.insert(0, {"top": own, "for": ["careerbrew"], "duplicate_of": ""})
    clients = {name: str(folder) for name, folder in primary_agent_roots().items()}
    age = _recent_success(stamp, own, clients, found) if discovery_ok and not force else None
    if age is not None:
        return {"ok": True, "updated": False, "changed_files": [], "refresh": [], "repairs": [], "skipped_minutes_ago": age}
    stamp.unlink(missing_ok=True)
    refresh, changed = [], []
    for checkout in found:
        result = start.refresh_one(checkout["top"])
        refresh.append({**result, "for": checkout["for"]})
        if result["status"] == "fast-forwarded":
            rc, names = start._git(checkout["top"], "diff", "--name-only", result["before"], result["after"])
            if rc == 0:
                changed.extend(start.shown(Path(checkout["top"]) / name) for name in names.splitlines() if name.endswith(".md"))
    refused = any(r["status"] in start.NOT_TOUCHED for r in refresh)
    out: dict[str, Any] = {"ok": not refused, "updated": any(r["status"] == "fast-forwarded" for r in refresh), "changed_files": changed, "refresh": refresh, "repairs": []}
    if refused:
        return out
    commands = [
        ("dependencies", ["uv", "sync"]),
        ("launcher", ["bash", "scripts/install-launcher.sh"]),
        ("plugins", ["uv", "run", "careerbrew", "plugin", "refresh"]),
    ]
    agentbrew = shutil.which("agentbrew")
    if clients and (root / "Agentfile.yaml").is_file():
        if not agentbrew:
            out["ok"] = False
            out["repairs"].append({"check": "agent commands: install agentbrew", "ok": False})
            return out
        commands.append(("agent commands", [str(Path(agentbrew).absolute()), "sync"]))
    for name, argv in commands:
        ok = repair(argv, root)
        if ok and name == "launcher":
            ok = launcher_ready()  # the installer preserves foreign commands and skips linked worktrees
        out["repairs"].append({"check": name, "ok": ok})
        if not ok:
            out["ok"] = False
            break
    if out["ok"] and discovery_ok and all(r.get("after") for r in refresh):
        heads = _clean_heads(found)
        if heads and all(any(row.startswith("# branch.oid " + r["after"]) for row in heads[c["top"]].splitlines()) for c, r in zip(found, refresh, strict=True)):
            store.write_json(stamp, {"at": int(calendar.now_utc().timestamp()), "root": own, "heads": heads, "clients": clients})
    return out
