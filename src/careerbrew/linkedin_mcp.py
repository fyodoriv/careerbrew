"""Read-only LinkedIn for agents: a filtering MCP proxy (US-128, issue #554, docs/decisions/0011).

careerbrew runs one pinned release of the upstream server (stickerdaniel/linkedin-mcp-server,
Apache-2.0) on a browser profile of its own, and passes through only read tools. Deny by default:
a tool that is not on `ALLOWED_TOOLS` is hidden from the tool list and refused when called, and a
JSON-RPC method that is not on `ALLOWED_METHODS` is refused. careerbrew drafts; the owner sends.

The upstream always gets `--no-auto-import` (it never copies a cookie out of the owner's normal
browser) and `--no-daemon` (the browser lives only while the agent session runs it). Tool calls
are spaced at least `min_gap()` seconds apart (human pace). Its remote tool catalog and update
check are always off (`OPT_OUT_ENV`), so it talks only to LinkedIn. The event log gets the tool name and
the verdict only, never arguments or results (docs/observability.md).

Usage (the Agentfile MCP entry starts `serve`; the owner runs `login` once):
  python -m careerbrew.linkedin_mcp serve    the stdio MCP server agents talk to
  python -m careerbrew.linkedin_mcp login    sign in once, in the dedicated browser profile
  python -m careerbrew.linkedin_mcp status   is the dedicated profile signed in
  python -m careerbrew.linkedin_mcp tools    the allow and block lists
"""

from __future__ import annotations

import json
import os
import shlex
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Callable
from pathlib import Path
from typing import IO, Any

from . import __version__, events, machine

# The pinned upstream release (PyPI `mcp-server-linkedin`). Moving the pin is a careerbrew PR that
# re-checks the tool names below against that release's source.
UPSTREAM_PACKAGE = "mcp-server-linkedin"
UPSTREAM_VERSION = "4.31.0"

# Read tools of the pinned release. Everything else is hidden and refused. Each one (bar the two
# session tools) carries `readOnlyHint: True` upstream; `tests/fixtures/linkedin/tools-list-<pin>.json`
# records those annotations, and a test re-checks this list against it when the pin moves (#679).
SESSION_TOOLS = frozenset({"get_session_status", "close_session"})
ALLOWED_TOOLS = frozenset(
    {
        "search_jobs",
        "get_job_details",
        "get_saved_jobs",
        "get_job_apply_url",
        "get_company_profile",
        "search_companies",
        "get_person_profile",
        "get_my_profile",
        "search_people",
        *SESSION_TOOLS,
    }
)
# Tools that write, act for the owner, step into an application, or mark messages as read. Not
# needed for the filter (deny by default covers them); named so tests and docs can prove each one
# is refused. The three conversation readers click-visit inbox rows, and LinkedIn marks a visited
# row as read (upstream messaging.py; `get_inbox` too, though upstream calls it read-only), so a
# read would clear the owner's unread markers and could send read receipts (#679).
BLOCKED_TOOLS = frozenset(
    {
        "send_message",
        "reply_to_conversation",
        "connect_with_person",
        "submit_easy_apply",
        "save_job",
        "dismiss_job",
        "archive_conversation",
        "get_easy_apply_form",
        "get_inbox",
        "get_conversation",
        "search_conversations",
    }
)
# JSON-RPC methods a client may send. Responses (no method) to the server's own requests pass.
ALLOWED_METHODS = frozenset({"initialize", "ping", "tools/list", "tools/call"})
# Environment the upstream reads that could undo a fixed flag (cookie import, profile, daemon).
SCRUBBED_ENV = ("IMPORT_FROM_BROWSER", "AUTO_IMPORT_FROM_BROWSER", "USER_DATA_DIR", "DAEMON_ENABLED", "TRANSPORT")
FIXED_FLAGS = ("--no-auto-import", "--no-daemon")
# The upstream's own network calls besides LinkedIn, turned off on every launch (issue #680): the
# remote tool catalog (a GET to a third-party host whose User-Agent names the OS, CPU and Python,
# and whose signed text would reach the agent) and the PyPI update check. Set after the caller's
# environment, so a caller's `on` cannot undo them. Checked against `remote_catalog.opted_out` in
# OPT_OUT_CHECKED_FOR; moving UPSTREAM_VERSION re-checks these names, then moves that pin too.
OPT_OUT_ENV = {"LINKEDIN_MCP_REMOTE_TOOLS": "off", "LINKEDIN_MCP_CHECK_FOR_UPDATES": "off"}
OPT_OUT_CHECKED_FOR = "4.31.0"
DEFAULT_MIN_GAP = 3.0  # seconds between two tool calls
# Shutdown: how long the upstream gets to exit after its stdin closes, then after SIGTERM.
CLOSE_WAIT_SECONDS = 30.0
TERM_WAIT_SECONDS = 10.0

READ_ONLY = "careerbrew blocks this LinkedIn tool: careerbrew is read-only on LinkedIn. It drafts; you send from LinkedIn yourself."
HIDDEN = "careerbrew does not offer this LinkedIn tool: only the read tools on its allowlist pass."
STOPPED = "the LinkedIn server stopped before it answered: start a new agent session to reconnect."
STUCK = "the LinkedIn server did not stop when asked, so careerbrew ended it and its browser."
CORPORATE = "LinkedIn search is personal-only and this machine's role is corporate. Run it on your personal machine (job-hunt data never goes on employer hardware)."


def profile_dir() -> Path:
    """The dedicated browser profile: outside the data root, so no backup, sync or encryption pass touches its session."""
    env = os.environ.get("CAREERBREW_LINKEDIN_PROFILE_DIR")
    if env:
        return Path(env).expanduser()
    base = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local" / "share")
    return base / "careerbrew" / "linkedin-browser" / "profile"


def min_gap() -> float:
    raw = os.environ.get("CAREERBREW_LINKEDIN_MIN_GAP", "")
    try:
        value = float(raw) if raw else DEFAULT_MIN_GAP
    except ValueError:
        return DEFAULT_MIN_GAP
    return value if 0 <= value <= 60 else DEFAULT_MIN_GAP


def launcher() -> list[str]:
    """How to start the upstream. Tests point CAREERBREW_LINKEDIN_UPSTREAM at a fake server; the fixed flags still follow."""
    override = os.environ.get("CAREERBREW_LINKEDIN_UPSTREAM", "").strip()
    return shlex.split(override) if override else ["uvx", f"{UPSTREAM_PACKAGE}@{UPSTREAM_VERSION}"]


def upstream_argv(mode: str = "serve") -> list[str]:
    """The upstream command line: the fixed flags always, then the mode's own."""
    argv = [*launcher(), *FIXED_FLAGS, "--user-data-dir", str(profile_dir())]
    if mode == "login":
        return [*argv, "--login"]
    if mode == "status":
        return [*argv, "--status"]
    return [*argv, "--transport", "stdio", "--browser-idle-timeout", "300", "--tool-timeout", "120"]


def upstream_env(base: dict[str, str] | None = None) -> dict[str, str]:
    env = dict(os.environ if base is None else base)
    for key in SCRUBBED_ENV:
        env.pop(key, None)
    env.update(OPT_OUT_ENV)
    return env


def tool_verdict(name: object) -> str:
    """`allowed` for a tool on the allowlist, `blocked` for a known write tool, else `hidden`."""
    if isinstance(name, str) and name in ALLOWED_TOOLS:
        return "allowed"
    if isinstance(name, str) and name in BLOCKED_TOOLS:
        return "blocked"
    return "hidden"


def filter_tools(result: Any) -> tuple[Any, int, int]:
    """Keep only allowlisted tools in a tools/list result. Returns (result, shown, hidden)."""
    if not isinstance(result, dict) or not isinstance(result.get("tools"), list):
        return {"tools": []}, 0, 0
    kept = [t for t in result["tools"] if isinstance(t, dict) and tool_verdict(t.get("name")) == "allowed"]
    return {**result, "tools": kept}, len(kept), len(result["tools"]) - len(kept)


def _error(msg_id: Any, code: int, message: str) -> dict[str, Any]:
    return {"jsonrpc": "2.0", "id": msg_id, "error": {"code": code, "message": message}}


def _key(msg_id: Any) -> str:
    return json.dumps(msg_id, sort_keys=True)


class Proxy:
    """Pass newline-delimited JSON-RPC between an agent (client) and the upstream, filtering both ways."""

    def __init__(self, client_out: IO[str], upstream_in: IO[str], *, gap: float = 0.0, clock: Callable[[], float] = time.monotonic, sleep: Callable[[float], None] = time.sleep) -> None:
        self.client_out = client_out
        self.upstream_in = upstream_in
        self.gap = gap
        self.clock = clock
        self.sleep = sleep
        self.lock = threading.Lock()
        self.lists: set[str] = set()
        self.last_call: float | None = None
        # Request ids sent upstream and not answered yet; answered with STOPPED if the upstream ends.
        self.pending: dict[str, Any] = {}
        self.pending_lock = threading.Lock()
        self.gone = False

    def _to_client(self, message: dict[str, Any]) -> None:
        with self.lock:
            self.client_out.write(json.dumps(message, separators=(",", ":")) + "\n")
            self.client_out.flush()

    def _to_upstream(self, message: dict[str, Any]) -> None:
        self.upstream_in.write(json.dumps(message, separators=(",", ":")) + "\n")
        self.upstream_in.flush()

    def from_client(self, line: str) -> None:
        """One line from the agent: forward it, or answer it with a refusal."""
        if not line.strip():
            return
        try:
            message = json.loads(line)
        except ValueError:
            self._to_client(_error(None, -32700, "parse error"))
            return
        if not isinstance(message, dict):  # a batch could hide a call from the filter: refused whole
            self._to_client(_error(None, -32600, "careerbrew accepts one JSON-RPC message per line, not a batch"))
            return
        method = message.get("method")
        msg_id = message.get("id")
        if method is None:  # a response to the upstream's own request
            self._to_upstream(message)
            return
        if not isinstance(method, str) or not (method in ALLOWED_METHODS or method.startswith("notifications/")):
            if msg_id is not None:
                self._to_client(_error(msg_id, -32601, f"careerbrew does not pass this method to LinkedIn: {method if isinstance(method, str) else ''}"[:200]))
            return
        if method == "tools/list" and msg_id is not None:
            self.lists.add(_key(msg_id))
        if method == "tools/call":
            params = message.get("params")
            name = params.get("name") if isinstance(params, dict) else None
            verdict = tool_verdict(name)
            if verdict != "allowed":
                events.emit("linkedin.tool", command=name if isinstance(name, str) else "", status="refused")
                if msg_id is not None:
                    self._to_client(_error(msg_id, -32602, READ_ONLY if verdict == "blocked" else HIDDEN))
                return
            events.emit("linkedin.tool", command=name, status="allowed")
            self._pace()
        if msg_id is not None:
            with self.pending_lock:
                if not self.gone:
                    self.pending[_key(msg_id)] = msg_id
            if self.gone:
                self._to_client(_error(msg_id, -32603, STOPPED))
                return
        try:
            self._to_upstream(message)
        except (OSError, ValueError):  # the upstream closed its stdin: it is gone
            self.upstream_gone()

    def upstream_gone(self) -> None:
        """The upstream ended: answer every request it still owed, and every later one, with STOPPED."""
        with self.pending_lock:
            self.gone = True
            owed = list(self.pending.values())
            self.pending.clear()
        for msg_id in owed:
            try:
                self._to_client(_error(msg_id, -32603, STOPPED))
            except (OSError, ValueError):  # the agent closed its side too
                return

    def _pace(self) -> None:
        if self.gap > 0 and self.last_call is not None:
            wait = self.last_call + self.gap - self.clock()
            if wait > 0:
                self.sleep(wait)
        self.last_call = self.clock()

    def from_upstream(self, line: str) -> None:
        """One line from the upstream: filter a tools/list answer, pass the rest."""
        if not line.strip():
            return
        try:
            message = json.loads(line)
        except ValueError:
            return  # not protocol: never forward unparsed bytes to the agent
        if not isinstance(message, dict):
            return
        msg_id = message.get("id")
        if "method" not in message and msg_id is not None:
            with self.pending_lock:
                self.pending.pop(_key(msg_id), None)
        if "method" not in message and msg_id is not None and _key(msg_id) in self.lists:
            self.lists.discard(_key(msg_id))
            if "result" in message:
                result, shown, hidden = filter_tools(message["result"])
                message = {**message, "result": result}
                events.emit("linkedin.list", shown=shown, hidden=hidden)
        self._to_client(message)


def _refuse_on_corporate() -> bool:
    if machine.role() == "corporate":
        events.emit("linkedin.start", status="refused")
        print(CORPORATE, file=sys.stderr)
        return True
    return False


def _corporate_reply(line: str) -> dict[str, Any] | None:
    try:
        message = json.loads(line)
    except ValueError:
        return _error(None, -32700, "parse error")
    if not isinstance(message, dict) or message.get("jsonrpc") != "2.0":
        return _error(None, -32600, "invalid request")
    method = message.get("method")
    if method is None or "id" not in message:
        return None
    msg_id = message["id"]
    result: dict[str, Any]
    if method == "initialize":
        result = {"protocolVersion": "2025-06-18", "serverInfo": {"name": "careerbrew-linkedin", "version": __version__}, "capabilities": {"tools": {}}, "instructions": CORPORATE}
    elif method == "tools/list":
        result = {"tools": []}
    elif method == "ping":
        result = {}
    elif method == "tools/call":
        return _error(msg_id, -32602, CORPORATE)
    else:
        return _error(msg_id, -32601, "method not found")
    return {"jsonrpc": "2.0", "id": msg_id, "result": result}


def serve(stdin: IO[str] | None = None, stdout: IO[str] | None = None) -> int:
    """Run the upstream and proxy stdio until the agent closes its side."""
    client_in = stdin or sys.stdin
    client_out = stdout or sys.stdout
    if _refuse_on_corporate():
        for line in client_in:
            if line.strip() and (reply := _corporate_reply(line)) is not None:
                print(json.dumps(reply, separators=(",", ":")), file=client_out, flush=True)
        return 0
    profile = profile_dir()
    profile.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    try:
        # Its own process group, so a stuck shutdown can end the browser it drives as well.
        child = subprocess.Popen(upstream_argv("serve"), stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=upstream_env(), text=True, encoding="utf-8", bufsize=1, start_new_session=True)
    except OSError as exc:
        events.emit("linkedin.start", status="failed", error=type(exc).__name__)
        print(f"could not start the LinkedIn server ({type(exc).__name__}); is uv installed? (`uvx` runs {UPSTREAM_PACKAGE})", file=sys.stderr)
        return 2
    events.emit("linkedin.start", status="ok")
    assert child.stdin is not None and child.stdout is not None
    proxy = Proxy(client_out, child.stdin, gap=min_gap())
    upstream_stdout = child.stdout
    client_done = threading.Event()
    upstream_done = threading.Event()
    session_over = threading.Event()

    def pump_upstream() -> None:
        try:
            for line in upstream_stdout:
                proxy.from_upstream(line)
        except (OSError, ValueError):
            pass
        finally:
            upstream_done.set()
            proxy.upstream_gone()
            session_over.set()

    def pump_client() -> None:
        try:
            for line in client_in:
                proxy.from_client(line)
        except (OSError, ValueError):  # BrokenPipeError included: the agent went away
            pass
        finally:
            client_done.set()
            session_over.set()

    # Both sides read in daemon threads, so the end of either one ends the session: a crashed
    # upstream must not leave the agent waiting on a request, or the proxy reading stdin forever.
    reader = threading.Thread(target=pump_upstream, daemon=True)
    reader.start()
    threading.Thread(target=pump_client, daemon=True).start()
    try:
        session_over.wait()
    except KeyboardInterrupt:
        pass
    upstream_first = upstream_done.is_set() and not client_done.is_set()
    try:
        child.stdin.close()
    except OSError:
        pass
    code = _stop(child)
    reader.join(timeout=10)
    if upstream_first:
        events.emit("linkedin.start", status="failed", error="upstream_exit")
        print(STOPPED, file=sys.stderr)
        return 1
    return 0 if code in (0, None) else 1


def _signal_group(child: subprocess.Popen[str], sig: int) -> None:
    """Signal the upstream's whole process group: `uvx`, the server, and the browser it drives."""
    try:
        os.killpg(child.pid, sig)
    except ProcessLookupError:
        return
    except PermissionError:
        # macOS refuses a group signal while the leader is an unreaped zombie: reap it, then retry.
        child.kill()
        child.wait()
        try:
            os.killpg(child.pid, sig)
        except (ProcessLookupError, PermissionError):
            pass


def _stop(child: subprocess.Popen[str]) -> int | None:
    """Wait for the upstream to exit; SIGTERM its group if it lingers, SIGKILL it if that is ignored."""
    try:
        return child.wait(timeout=CLOSE_WAIT_SECONDS)
    except subprocess.TimeoutExpired:
        _signal_group(child, signal.SIGTERM)
    try:
        return child.wait(timeout=TERM_WAIT_SECONDS)
    except subprocess.TimeoutExpired:
        pass  # never let the traceback print: it holds the full command line and the profile path
    _signal_group(child, signal.SIGKILL)
    events.emit("linkedin.start", status="failed", error="upstream_stuck")
    print(STUCK, file=sys.stderr)
    return child.wait()


def run_mode(mode: str) -> int:
    """`login` or `status`: the upstream in the terminal, on the dedicated profile."""
    if _refuse_on_corporate():
        return 3
    profile_dir().parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    try:
        code = subprocess.call(upstream_argv(mode), env=upstream_env())
    except OSError as exc:
        events.emit("linkedin.start", status="failed", error=type(exc).__name__)
        print(f"could not start the LinkedIn server ({type(exc).__name__}); is uv installed?", file=sys.stderr)
        return 2
    events.emit("linkedin.start", status=mode if code == 0 else "failed")
    return code


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    mode = args[0] if args else "serve"
    if mode == "serve":
        return serve()
    if mode in ("login", "status"):
        return run_mode(mode)
    if mode == "tools":
        print(f"upstream: {UPSTREAM_PACKAGE}=={UPSTREAM_VERSION}")
        print("allowed: " + " ".join(sorted(ALLOWED_TOOLS)))
        print("blocked: " + " ".join(sorted(BLOCKED_TOOLS)))
        print("every other tool: hidden and refused")
        print(f"profile: {profile_dir()}")
        return 0
    print("usage: python -m careerbrew.linkedin_mcp [serve|login|status|tools]", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
