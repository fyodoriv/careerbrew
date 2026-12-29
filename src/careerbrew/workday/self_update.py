"""Refresh work-day inputs before reading a plan (#330).

Lifecycle: the data root holds one encrypted success stamp for 30 minutes.
A failed repair keeps a short, scrubbed output tail (see `failure_detail`); a passing one keeps none,
because plugin installs can name private paths.
"""

from __future__ import annotations

import fcntl
import os
import re
import shutil
import subprocess
import sys
import unicodedata
from pathlib import Path
from typing import Any

from .. import calendar, paths, store, vault
from ..agent_workflows import primary_agent_roots
from . import start


def declared_steps() -> list[dict[str, Any]]:
    from . import steps

    return [{**s, **steps.resolve(s["step"], origin=s["from"])} for s in steps.declared()]


_TAIL_BYTES = 64 * 1024
_TAIL_LINES = 3
_LINE_CHARS = 200
_ANSI = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b.?")


def failure_detail(code: int | str, output: bytes) -> str:
    """Exit code plus the last 3 non-empty output lines, for a failed repair (#1137).

    Output can name private paths, so keep only the last 64 KiB, strip escape and control characters,
    cut each line to 200 characters and show the home folder as `~`. The caller redacts checkout paths.
    """
    text = output[-_TAIL_BYTES:].decode("utf-8", errors="replace")
    home = str(Path.home())
    lines = []
    for raw in re.split(r"[\r\n]+", _ANSI.sub("", text)):
        line = "".join(c for c in raw.replace("\t", " ") if unicodedata.category(c) != "Cc").strip()
        if home not in ("", "/"):
            line = line.replace(home, "~")
        if line:
            lines.append(line[:_LINE_CHARS])
    return "\n".join([f"exit code {code}", *lines[-_TAIL_LINES:]])


def repair_detail(argv: list[str], cwd: Path) -> tuple[bool, str]:
    """Run one repair; return (ok, detail). The detail is empty when it passed."""
    env = None
    limit = 1800 if argv[-1] in ("scripts/build-native.sh", "scripts/native-program.sh") else 300  # a first release build takes minutes
    if argv[1:] == ["sync"] and Path(argv[0]).name == "agentbrew":
        # Agentbrew's LaunchAgent checks expect a shell outside the active venv.
        env = os.environ.copy()
        venv = env.pop("VIRTUAL_ENV", None)
        if venv and "PATH" in env:
            venv_bin = os.path.realpath(Path(venv) / "bin")
            env["PATH"] = os.pathsep.join(entry for entry in env["PATH"].split(os.pathsep) if os.path.realpath(entry) != venv_bin)
    try:
        done = subprocess.run(argv, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, timeout=limit, check=False)  # noqa: S603
    except subprocess.TimeoutExpired:
        return False, f"timed out after {limit} seconds"
    except OSError:
        return False, "could not start"
    if done.returncode == 0:
        return True, ""
    return False, failure_detail(done.returncode, done.stdout)


def repair(argv: list[str], cwd: Path) -> bool:
    return repair_detail(argv, cwd)[0]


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
    # Not the data folder itself: the plugin repair's child process locks that (#1949).
    lock = os.open(root / ".update.lock", os.O_RDWR | os.O_CREAT, 0o600)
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
    pages = root / "scripts" / "build-web.sh"  # a success is not reused while the web pages are gone or cut
    whole = force or not pages.is_file() or subprocess.run(["bash", "scripts/build-web.sh", "--check"], cwd=root, capture_output=True, check=False).returncode == 0  # noqa: S603, S607
    age = _recent_success(stamp, own, clients, found) if discovery_ok and not force and whole else None
    if age is not None:
        return {"ok": True, "updated": False, "changed_files": [], "refresh": [], "repairs": [], "skipped_minutes_ago": age}
    stamp.unlink(missing_ok=True)
    refresh, changed = [], []
    for checkout in found:
        result = start.refresh_one(checkout["top"])
        refresh.append({**result, "for": checkout["for"]})
        if start.moved(result["status"]):
            rc, names = start._git(checkout["top"], "diff", "--name-only", result["before"], result["after"])
            if rc == 0:
                changed.extend(start.shown(Path(checkout["top"]) / name) for name in names.splitlines() if name.endswith(".md"))
    refused = any(r["status"] in start.NOT_TOUCHED for r in refresh)
    out: dict[str, Any] = {"ok": not refused, "updated": any(start.moved(r["status"]) for r in refresh), "changed_files": changed, "refresh": refresh, "repairs": []}
    if refused:
        return out
    # The pull can remove this very package. Use the program we install below.
    python_project = (root / "pyproject.toml").is_file()
    program = ["uv", "run", "careerbrew"] if python_project else ["target/release/careerbrew-native"]
    commands = [("launcher", ["bash", "scripts/install-launcher.sh"]), ("plugins", [*program, "plugin", "refresh"])]
    for name, script in (("web pages", "scripts/build-web.sh"), ("native program", "scripts/native-program.sh" if (root / "scripts/native-program.sh").is_file() else "scripts/build-native.sh")):
        if (root / script).is_file():
            commands.insert(0, (name, ["bash", script]))
    if python_project:
        commands.insert(0, ("dependencies", ["uv", "sync"]))
    agentbrew = shutil.which("agentbrew")
    if clients and (root / "Agentfile.yaml").is_file():
        if not agentbrew:
            out["ok"] = False
            out["repairs"].append({"check": "agent commands: install agentbrew", "ok": False})
            return out
        commands.append(("agent commands", [str(Path(agentbrew).absolute()), "sync"]))
    for name, argv in commands:
        if name in ("web pages", "native program") and subprocess.run([*argv, "--check"], cwd=root, capture_output=True, check=False).returncode:  # noqa: S603
            print(f"{name}: building; this can take several minutes", file=sys.stderr, flush=True)
        ok, detail = repair_detail(argv, root)
        if ok and name == "launcher" and not launcher_ready():  # the installer preserves foreign commands and skips linked worktrees
            ok, detail = False, "exit code 0\nlauncher not ready"
        out["repairs"].append({"check": name, "ok": ok, **({"detail": detail} if detail else {})})
        if not ok and name not in ("web pages", "native program"):  # the day runs without them
            out["ok"] = False
            break
    if all(r["ok"] for r in out["repairs"]) and discovery_ok and all(r.get("after") for r in refresh):  # a failed build tries again
        heads = _clean_heads(found)
        if heads and all(any(row.startswith("# branch.oid " + r["after"]) for row in heads[c["top"]].splitlines()) for c, r in zip(found, refresh, strict=True)):
            store.write_json(stamp, {"at": int(calendar.now_utc().timestamp()), "root": own, "heads": heads, "clients": clients})
    return out
