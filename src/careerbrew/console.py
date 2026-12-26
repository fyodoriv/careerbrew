"""The `careerbrew` console script: answer `--version`, `where` and natively routed commands before the CLI loads.

`careerbrew.cli` imports every command module. That takes hundreds of milliseconds warm, and seconds after a
`git pull` makes Python compile the changed modules again. `--version` and `where` need only the package version and
the checkout path (issue #938). A command `config/native-routes.txt` routes to `careerbrew-native` needs only the route
file, the env and the binary (rust-26). Every other argv, and every native refusal (exit 64), runs `cli.main`.
`python -m careerbrew` runs this too.
"""

from __future__ import annotations

import os
import re
import sys
from collections.abc import Callable
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    import subprocess


def main() -> int:
    rest = sys.argv[1:]
    if rest == ["--version"]:  # the same line argparse prints for `careerbrew --version`
        from . import __version__

        print(f"careerbrew {__version__}")
        return 0
    if rest == ["where"]:  # the shell launcher's checkout lookup (scripts/install-launcher.sh)
        from .paths import REPO_ROOT

        print(REPO_ROOT)
        return 0
    if (native_rc := _native_route(rest or ["start"])) is not None:
        return native_rc
    from .cli import main as cli_main

    return cli_main(rest)  # an argv skips the route prelude in `cli.main`: it already ran above


# Env vars an agent host sets in the shells it runs: Claude Code sets CLAUDECODE, the Codex CLI sandbox CODEX_SANDBOX.
AGENT_ENV = ("CLAUDECODE", "CODEX_SANDBOX")


def _ran_via() -> str:
    """`cli.ran_via` outside a web run: `agent` in an agent's shell, else `cli`."""
    return "agent" if any(os.environ.get(k) for k in AGENT_ENV) else "cli"


def run_backup(command: list[str], env: dict[str, str]) -> subprocess.CompletedProcess[bytes]:
    """Run a native backup and wait for it. Pass Ctrl-C and SIGTERM on, so it removes its private stage.

    `subprocess.run` would kill the binary 0.25 s after Ctrl-C, before restic releases its lock.
    """
    import signal
    import subprocess
    import threading

    child = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)  # noqa: S603 (configured native binary)
    previous = {}
    if threading.current_thread() is threading.main_thread():  # only that thread may set a handler
        previous = {number: signal.signal(number, lambda received, _frame: child.send_signal(received)) for number in (signal.SIGINT, signal.SIGTERM)}
    try:
        out, err = child.communicate()
    finally:
        for number, handler in previous.items():
            signal.signal(number, handler)
    return subprocess.CompletedProcess(command, child.returncode, out, err)


# rust-03 per-action native route (docs/rust-migration.md, rust-03). The console script, `python -m careerbrew` and
# `python -m careerbrew.cli` reach `_native_route`; `actions.run` (the web app) passes argv and always stays in-process.
# It lives here, not in `cli`, so a command the binary serves never imports `cli` (rust-26, "Native route before the
# CLI import").
NATIVE_ROUTES = Path(__file__).resolve().parents[2] / "config" / "native-routes.txt"
NATIVE_BIN = Path(__file__).resolve().parents[2] / "target" / "release" / "careerbrew-native"
NATIVE_UNSUPPORTED = 64  # careerbrew-native's exit code for argv outside its pilot surface
# Routes careerbrew-native hands over to Python (`exec`): long or live runs, so they share this process's streams.
NATIVE_HANDOFF = frozenset({"start", "checkup", "serve", "ops.run", "ops.install"})
# Hand-over routes the console script `exec`s in place (rust-28a3): `server.start_background` records the pid of the
# `careerbrew serve` it starts, so that pid must stay the one that listens (console script, binary, then Python).
NATIVE_EXEC = frozenset({"serve"})
NATIVE_STDIN = {
    "work.feed.add": (3, {"--plugin", "--source"}, None, 0),
    "work.feed.research": (3, set(), None, 1),
    "work.feed.analyze": (3, {"--json"}, "--json", None),
    "work.live.start": (3, {"--sources"}, "--sources", None),
    "work.review-ask": (2, {"--check", "--reviewer"}, "--check", None),
}


def _uses_native_stdin(name: str, rest: list[str]) -> bool:
    if name == "day.sessions-page":
        return not any(arg.startswith("--s") for arg in rest)
    if name == "work.proofs.save":  # kept here, so a hand-over still gives Python the proof list
        pairs = [*(arg.split("=", 1) for arg in rest if "=" in arg), *zip(rest, rest[1:], strict=False)]
        return any(len(flag) > 2 and "--file".startswith(flag) and value == "-" for flag, value in pairs)
    if name not in NATIVE_STDIN:
        return False
    depth, flags, stdin_flag, position = NATIVE_STDIN[name]
    args = iter(rest[depth:])
    positional = []
    value = None
    for arg in args:
        if arg == "--":
            positional.extend(args)
            break
        if arg.startswith("--"):
            option, equals, inline = arg.partition("=")
            match = [flag for flag in flags if flag.startswith(option)]
            if len(match) != 1:
                return False
            supplied = inline if equals else next(args, None)
            if supplied is None or (not equals and supplied.startswith("--")):
                return False
            if match[0] == stdin_flag:
                value = supplied
        else:
            positional.append(arg)
    return value == "-" if position is None else positional[position:] == ["-"]


def _native_routes() -> dict[str, str]:
    """`<action> <python|native>` lines of config/native-routes.txt; a missing file (an installed wheel) routes nothing."""
    try:
        text = NATIVE_ROUTES.read_text(encoding="utf-8")
    except OSError:
        return {}
    routes: dict[str, str] = {}
    for line in text.splitlines():
        parts = line.split()
        if len(parts) == 2 and not line.startswith("#"):
            routes[parts[0]] = parts[1]
    return routes


def _native_action(rest: list[str], routes: dict[str, str]) -> str | None:
    """The action an argv names, as a route-table key (`work.priority.set`, `config.show`, `actions`), or None.

    The longest key wins, as the native binary reads it (`crates/cbcli/src/steps/mod.rs`, `command_of`).
    """
    if len(rest) > 2 and f"{rest[0]}.{rest[1]}.{rest[2]}" in routes:
        return f"{rest[0]}.{rest[1]}.{rest[2]}"
    if len(rest) > 1 and f"{rest[0]}.{rest[1]}" in routes:
        return f"{rest[0]}.{rest[1]}"
    return rest[0] if rest[0] in routes else None


def _native_route(argv: list[str], via: Callable[[], str] | None = None) -> int | None:
    """Run a natively routed action in careerbrew-native and return its exit code; None means run it in Python.

    Order: the kill switch `CAREERBREW_NATIVE=off`, then the action (only startup flags imply `start`; root and group help use the catalog route), then
    `CAREERBREW_ROUTE_<ACTION>=native|python` (wins, for rollback) or the route file, then the binary
    (`CAREERBREW_NATIVE_BIN` or `target/release/careerbrew-native`). A missing binary logs `cli.native_fallback`;
    exit 64 (outside the pilot) logs `cli.native_unsupported`; both then run in Python. Reads env and one plaintext
    repo file only: no settings, no vault. `via` names the run for those events (`cli.ran_via`); the console script
    runs in a fresh process, where no web run is active, so it reads the agent env only (`_ran_via`).
    """
    from . import events, paths

    source = via or _ran_via

    def count(event: str, command: str, reason: str) -> None:
        # Observing a transfer must never prevent Python from taking over.
        try:
            events.emit(event, command=command, reason=reason, via=source())
        except (OSError, RuntimeError, ValueError):
            pass

    if os.environ.get("CAREERBREW_NATIVE", "").strip().lower() == "off":
        delegated = os.environ.pop("CAREERBREW_PYTHON_HANDOFF", None)
        if delegated in NATIVE_HANDOFF and argv and delegated == argv[0]:
            count("cli.native_unsupported", delegated, "delegate")
        return None
    rest = list(argv)
    if rest and all(word in ("--no-watch", "--no-web", "--no-refresh") for word in rest):
        rest.insert(0, "start")  # Select the route only. The binary gets the original flags.
    if not rest:
        return None
    help_flags = ("-h", "--help", "--he", "--hel")
    if rest[0].startswith("-") and not (len(rest) == 1 and rest[0] in help_flags):
        return None
    if any(word in help_flags for word in rest) and os.environ.get("COLUMNS") != "80":
        return None  # the native help is stored at 80 columns only
    routes = _native_routes()
    name = _native_action(rest, routes)
    if name is None:
        # Root and group help have no action of their own. Use the catalog's
        # rollback setting only for a known path of separate command words.
        if rest[-1] not in help_flags or "actions" not in routes or any(not word or "." in word for word in rest[:-1]):
            return None
        prefix = ".".join(rest[:-1])
        if prefix and not any(key.startswith(prefix + ".") for key in routes):
            return None
        name = "actions"
    if name == "day.start" and ("--update-only" in rest or "--force" in rest):
        return None  # All launcher invocations share the Python refresh stamp and lock.
    override = os.environ.get("CAREERBREW_ROUTE_" + re.sub(r"[^A-Z0-9]", "_", name.upper()), "").strip().lower()
    if (override if override in ("native", "python") else routes[name]) != "native":
        return None
    binary = Path(os.environ.get("CAREERBREW_NATIVE_BIN") or NATIVE_BIN)
    if not (binary.is_file() and os.access(binary, os.X_OK)):
        count("cli.native_fallback", name, "binary")
        return None
    import subprocess

    sys.stdout.flush()
    # The binary cannot find this package's repo, so it gets it here for the default `private/` data root.
    child_env = {**os.environ, "CAREERBREW_NATIVE_REPO": str(paths.REPO_ROOT), "CAREERBREW_NATIVE_REASON": "1"}
    # Its output is captured below, so it cannot see a terminal itself (`may_show_business`, rust-28p).
    child_env["CAREERBREW_NATIVE_STDOUT_TTY"] = "1" if sys.stdout.isatty() else "0"
    # Keep real terminal streams for confirmation and keep pairing keys out of captured output.
    confirm_promise = name == "work.promise.accept" and "--yes" in rest and sys.stdin is not None and sys.stdin.isatty() and sys.stdout.isatty()
    connect_terminal = name == "connect" and ((sys.stdin is not None and sys.stdin.isatty()) or (rest[1:2] == ["outlook"] and sys.stdout.isatty()))
    if name in NATIVE_HANDOFF or confirm_promise or connect_terminal or (name == "pair.init" and sys.stdout.isatty()) or (name == "prep.check" and sys.stdin is not None and sys.stdin.isatty()):
        child_env |= {"CAREERBREW_NATIVE_HANDOFF": "1", "CAREERBREW_NATIVE_PYTHON": sys.executable}
        if name in NATIVE_EXEC:
            # No way back after exec, so only the argv the binary always hands over: `serve [--port N]`.
            if not (rest == ["serve"] or (len(rest) == 3 and rest[1] == "--port" and rest[2].isdigit())):
                return None
            sys.stderr.flush()
            try:
                os.execve(str(binary), [str(binary), *argv], child_env)  # noqa: S606 -- same pid: the binary execs Python in turn
            except OSError:
                count("cli.native_fallback", name, "binary")
                return None
        try:
            rc = subprocess.run([str(binary), *argv], check=False, env=child_env).returncode
        except KeyboardInterrupt:
            return 130
        except OSError:
            count("cli.native_fallback", name, "binary")
            return None
        if rc == NATIVE_UNSUPPORTED:  # it refuses before printing anything
            count("cli.native_unsupported", name, "stream")
            return None
        return 128 - rc if rc < 0 else rc
    # An action that reads a piped stdin gets it read here first: a refusal (exit 64) then hands the same text to Python.
    # A flag form (--save-url, --show-url) and a terminal never read stdin, so a pipe that stays open cannot hang them.
    piped = None
    if _uses_native_stdin(name, rest) and sys.stdin is not None and not sys.stdin.isatty():
        if getattr(sys.stdin, "buffer", None) is None:
            return None  # a text-only stdin has no bytes to hand over
        if name in NATIVE_STDIN and (sys.stdin.encoding or "").lower().replace("_", "-") not in {"utf-8", "utf8"}:
            return None
        piped = sys.stdin.buffer.read()
        child_env["CAREERBREW_NATIVE_STDIN_BUFFERED"] = "1"
    try:  # careerbrew-native buffers its whole output until exit, so capturing both streams delays nothing
        if name.startswith("backup."):
            done = run_backup([str(binary), *argv], child_env)
        elif piped is None:
            done = subprocess.run([str(binary), *argv], capture_output=True, check=False, env=child_env)
        else:
            done = subprocess.run([str(binary), *argv], input=piped, capture_output=True, check=False, env=child_env)
    except KeyboardInterrupt:
        return 130  # Ctrl-C reached the child too; exit as a shell would, with no traceback
    except OSError:  # present and executable, but it cannot start (wrong architecture, bad interpreter)
        done = None
    if done is None or done.returncode == NATIVE_UNSUPPORTED:
        if done is None:
            count("cli.native_fallback", name, "binary")
        else:
            reason = next((word for word in events.HANDOVER_REASONS if done.stderr == word.encode()), "legacy")
            count("cli.native_unsupported", name, reason)
        if piped is not None:
            import io

            old = sys.stdin
            sys.stdin = io.TextIOWrapper(io.BytesIO(piped), encoding=getattr(old, "encoding", None), errors=getattr(old, "errors", None))
        return None
    sys.stdout.buffer.write(done.stdout)
    sys.stdout.flush()
    sys.stderr.buffer.write(done.stderr)
    sys.stderr.flush()
    return 128 - done.returncode if done.returncode < 0 else done.returncode  # a signal: 128 + N, as a shell reports it
