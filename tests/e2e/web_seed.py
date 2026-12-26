"""The two Python servers of the browser suite, and the `cb` they call.

The data itself is seeded by `xtask/src/bin/web-seed.rs` (#2246).
Usage: web_seed.py --serve-native <port> | --next-step
"""

from __future__ import annotations

import contextlib
import io
import json
import os
import selectors
import signal
import subprocess
import sys
import tempfile
import time
from datetime import date
from pathlib import Path


def cb(*argv: str, stdin: str = "", **env: str) -> None:
    """One CLI call, as `cb` in the shell seed: output dropped, a nonzero exit stops the seed."""
    from careerbrew import cli

    saved = {k: os.environ.get(k) for k in env}
    os.environ.update(env)
    sys.stdin = io.StringIO(stdin)
    try:
        with contextlib.redirect_stdout(io.StringIO()):
            rc = cli.main(list(argv))
    finally:
        sys.stdin = sys.__stdin__
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    if rc:
        raise SystemExit(f"web seed: `careerbrew {' '.join(argv)}` exited {rc}")


def require_test_home() -> None:
    from careerbrew import cli

    os.environ["CAREERBREW_TEST_OWNER"] = "1"
    if not cli._test_owner():
        print("web seed requires a test home", file=sys.stderr)
        raise SystemExit(2)


def serve_seeded_native(port: int) -> int:
    """Announce readiness only after this front binds and its handler answers."""
    require_test_home()
    from careerbrew import server

    token = os.environ.get("CAREERBREW_SERVE_TOKEN")
    if not token:
        raise SystemExit("the native browser fixture requires its synthetic token")
    cb("config", "set", "web_server", "native")
    command, extra = server.serve_command(port)
    env = {**os.environ, **extra, "CAREERBREW_NATIVE": "off"}
    address = f"http://127.0.0.1:{port}/"

    def stop(signum: int, _frame: object) -> None:
        raise SystemExit(128 + signum)

    handlers = {sig: signal.signal(sig, stop) for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)}
    try:
        with subprocess.Popen(command, env=env, stdout=subprocess.PIPE, text=True) as front:
            try:
                assert front.stdout is not None
                with selectors.DefaultSelector() as selector:
                    selector.register(front.stdout, selectors.EVENT_READ)
                    if not selector.select(timeout=45) or not front.stdout.readline().startswith(f"careerbrew web app (native): {address}"):
                        raise SystemExit("the native browser fixture did not announce its own port")
                deadline = time.monotonic() + 60
                while time.monotonic() < deadline and front.poll() is None:
                    if server._ping(port, token):
                        print(f"careerbrew web app: {address}", flush=True)
                        return front.wait()
                    time.sleep(0.1)
                raise SystemExit("the native browser fixture's Python handler did not answer")
            finally:
                if front.poll() is None:
                    front.terminate()
                    try:
                        front.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        front.kill()
                        front.wait()
    finally:
        for sig, handler in handlers.items():
            signal.signal(sig, handler)


def serve_next_step(fix: Path, day: date) -> None:
    """Own one minimal synthetic world for the Next step case."""
    if os.environ.get("CAREERBREW_HOME"):
        require_test_home()
    with tempfile.TemporaryDirectory(prefix="careerbrew-next-step-") as folder:
        root = Path(folder)
        home = root / "home"
        home.mkdir()
        os.environ.update(
            HOME=str(home),
            XDG_CONFIG_HOME=str(home / "config"),
            XDG_CACHE_HOME=str(home / "cache"),
            XDG_STATE_HOME=str(home / "state"),
            CAREERBREW_HOME=str(root / "data"),
            CAREERBREW_KEY_FILE=str(root / "key"),
            CAREERBREW_PAIR_KEY_FILE=str(root / "pair"),
            CAREERBREW_BACKUP_DIRS=str(root / "backups"),
            CAREERBREW_COMMANDS_DIR=str(root / "commands"),
            CAREERBREW_PUBLIC_CARDS=str(root / "cards"),
            CAREERBREW_CLAUDE_CONFIG=str(home / "claude.json"),
            CAREERBREW_CODEX_CONFIG=str(home / "codex.toml"),
            CAREERBREW_NOW=f"{day}T17:16:00",
            CAREERBREW_EVENTS="off",
            CAREERBREW_LLM="off",
            CAREERBREW_NOTIFY="off",
            CAREERBREW_POSTHOG_KEY="",
            CAREERBREW_TELEMETRY_URL="http://127.0.0.1:9",
            UV_OFFLINE="1",
            UV_NO_SYNC="1",
            UV_PYTHON_DOWNLOADS="never",
        )
        from careerbrew import server
        from careerbrew.work import feed, priorities

        cb("config", "set", "work_end", "17:30")
        row = json.loads((fix / "feed" / "next-step-ask.jsonl").read_text(encoding="utf-8"))
        row["at"] = f"{day}T16:00:00"
        cb("work", "feed", "add", "-", stdin=json.dumps(row) + "\n")
        if priorities.load() or [ask["id"] for ask in feed.open_asks()] != [row["id"]]:
            raise SystemExit("Next step fixture requires exactly one open ask and no tasks")
        # Playwright owns the process. Bind before announcing the OS-selected
        # port. Use the real request handler and built app without a warmer.
        with server.make_server(0, "e2e-token-not-secret") as http:
            print(f"careerbrew next-step fixture: http://127.0.0.1:{http.server_address[1]}/", flush=True)
            try:
                http.serve_forever()
            except KeyboardInterrupt:
                pass


if __name__ == "__main__":
    if sys.argv[1:] == ["--next-step"]:
        serve_next_step(Path(__file__).resolve().parents[1] / "fixtures", date.fromisoformat(os.environ["CAREERBREW_NEXT_STEP_DAY"]))
    elif len(sys.argv) == 3 and sys.argv[1] == "--serve-native":
        raise SystemExit(serve_seeded_native(int(sys.argv[2])))
    else:
        raise SystemExit("expected --serve-native <port> or --next-step")
