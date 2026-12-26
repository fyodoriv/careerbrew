"""rust-25: the native web front answers like the Python server."""

from __future__ import annotations

import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import time
from collections.abc import Iterator
from contextlib import suppress
from datetime import datetime
from pathlib import Path
from typing import Any, cast

import pytest

ROOT = Path(__file__).resolve().parents[2]
ORACLE = ROOT / "tests" / "oracles" / "rust25.py"
FIXTURE = json.loads((ROOT / "tests" / "fixtures" / "web" / "rust25-cases.json").read_text())
NATIVE = {c["id"] for c in FIXTURE["cases"] if c["owner"] == "native"}
# Answered natively, but never recorded: the body depends on the warmer.
LIVE = {c["id"] for c in FIXTURE["cases"] if c["owner"] == "native-live"}
FORWARDED = {c["id"] for c in FIXTURE["cases"] if c["owner"] == "python"}


@pytest.fixture(scope="module")
def candidate() -> Path:
    if shutil.which("cargo") is None:
        pytest.skip("cargo is not installed: the component checks need the Rust toolchain")
    subprocess.run(["cargo", "build", "--locked", "--offline", "-p", "careerbrew-web", "--bin", "web-component"], cwd=ROOT, check=True, capture_output=True)
    # The Actions view runs an action in the native CLI next to the front (rust-29m).
    subprocess.run(["cargo", "build", "--locked", "--offline", "-p", "careerbrew-cli", "--bin", "careerbrew-native"], cwd=ROOT, check=True, capture_output=True)
    return ROOT / "target" / "debug" / "web-component"


def synthetic_env(root: Path) -> dict[str, str]:
    for folder in ("data", "home", "keys", "tmp"):
        (root / folder).mkdir(parents=True, exist_ok=True)
    return {
        "HOME": str(root / "home"),
        "CAREERBREW_HOME": str(root / "data"),
        "TMPDIR": str(root / "tmp"),
        "CAREERBREW_KEY_FILE": str(root / "keys" / "backup.key"),
        "CAREERBREW_EVENTS": "off",
        "CAREERBREW_LLM": "off",
        "CAREERBREW_NOTIFY": "off",
        "CAREERBREW_POSTHOG_KEY": "",
        "CAREERBREW_NATIVE": "off",
        "CAREERBREW_NOW": "2026-11-20T10:00:00+00:00",
        "PYTHONHASHSEED": "0",
        "TZ": os.environ.get("CAREERBREW_TEST_ZONE", "UTC"),
        "LC_ALL": "C",
        "PATH": "/usr/bin:/bin",
    }


def run(args: list[str], env: dict[str, str]) -> str:
    if args[-1] == "--all":
        env = {**env, "PATH": str(Path(env["HOME"]) / "no-tools")}
    done = subprocess.run(args, cwd=ROOT, env=env, capture_output=True, text=True, timeout=240, check=False)
    assert done.returncode == 0, done.stderr[-2000:]
    return done.stdout


def test_forwarded_routes_reach_the_python_handler_unchanged(candidate: Path, tmp_path: Path) -> None:
    env = synthetic_env(tmp_path)
    rows = [json.loads(line) for line in run([sys.executable, "-I", "-B", str(ORACLE), "--forward", str(candidate)], env).splitlines()]
    assert {r["case"] for r in rows} == NATIVE | LIVE | FORWARDED
    for row in rows:
        if row["case"] == "live-ping":  # the warmer's progress is a race between two servers, not the front
            for side in ("python", "native"):
                row[side]["body"].pop("warm", None)
                row[side]["headers"] = [h for h in row[side]["headers"] if h[0] != "content-length"]
        if row["case"] in {"feed-asks-empty", "feed-asks-limit"}:
            # The two processes warm independently. The cache has its own lifecycle test below.
            for side in ("python", "native"):
                assert dict(row[side]["headers"]).get("x-careerbrew-cache") in {"hit", "miss"}, (side, row[side])
                row[side]["headers"] = [h for h in row[side]["headers"] if h[0] != "x-careerbrew-cache"]
        assert row["python"] == row["native"], row["case"]
    prep = next(row for row in rows if row["case"] == "work-projects-prep")
    assert prep["native"]["body"]["projects"][0]["prep"]["total"] == 4
    statuses = {r["case"]: r["native"]["status"] for r in rows}
    assert statuses["config-get"] == 200
    assert statuses["config-post-ok"] == 200
    assert statuses["config-post-unknown-key"] == 400
    assert statuses["forward-post-not-object"] == 400
    assert "short-body-forward" in FORWARDED
    assert statuses["short-body-forward"] == 400
    assert statuses["forward-put"] == 501
    # #1073: Rust passes a PM draft on when Python would read it differently.
    assert statuses["pm-draft-line-separator"] == 400
    assert statuses["pm-draft-other-digits"] == 400
    assert statuses["pm-draft-ranked"] == 200


def test_every_changes_case_is_asked_again_when_the_two_reads_race() -> None:
    oracle = _oracle_module()
    changes = [c for c in FIXTURE["cases"] if c["path"].startswith("/api/changes")]
    assert {c["id"] for c in changes} >= {"changes-ok", "changes-localhost-host", "changes-bad-days-setting"}
    assert all(oracle.is_racy(c) for c in changes)
    assert not any(oracle.is_racy(c) for c in FIXTURE["cases"] if not c["path"].startswith("/api/changes"))


def _built_app(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    """A built web app, without which the wanted server is python."""
    from careerbrew import server

    dist = tmp_path / "dist"
    dist.mkdir()
    (dist / "index.html").write_text("<!doctype html>")
    monkeypatch.setattr(server, "DIST", dist)


def test_the_rust_server_is_the_default_and_the_only_choice(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    from careerbrew import config, paths, server

    _built_app(monkeypatch, tmp_path)
    default, check, _help = config.DEFAULTS["web_server"]
    assert default == "native"
    with pytest.raises(ValueError):
        check("python")
    monkeypatch.delenv("CAREERBREW_WEB_BIN", raising=False)
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(tmp_path / "unbuilt"))
    command, extra = server.serve_command(8999)
    assert command[1:] == ["-m", "careerbrew", "serve", "--port", "8999"]
    assert extra == {}
    fake = tmp_path / "careerbrew-native"
    fake.write_text("#!/bin/sh\nexit 0\n")
    fake.chmod(0o755)
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(fake))
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path / "data"))
    command, extra = server.serve_command(8999)
    assert command == [str(fake), "serve", "--port", "8999"]
    assert extra == {"CAREERBREW_HOME": str(tmp_path / "data"), "CAREERBREW_NATIVE_PYTHON": sys.executable, "CAREERBREW_NATIVE_REPO": str(paths.REPO_ROOT)}
    monkeypatch.setenv("CAREERBREW_WEB_BIN", str(tmp_path / "missing"))
    with pytest.raises(RuntimeError, match="CAREERBREW_WEB_BIN"):
        server.serve_command(8999)
    monkeypatch.setenv("CAREERBREW_WEB_BIN", str(fake))
    command, _extra = server.serve_command(8999)
    assert command[command.index("--python") + 1] == sys.executable


def test_a_tracked_restart_recognizes_the_native_server_and_nothing_else() -> None:
    from careerbrew import server

    assert server._SERVE_CMD.search("/repo/target/release/web-component serve --port 8765 --python /v/bin/python")
    assert server._SERVE_CMD.search("/v/bin/python -m careerbrew serve --port 8765")
    assert server._SERVE_CMD.search("/repo/target/release/careerbrew-native serve --port 8765")
    assert not server._SERVE_CMD.search("/repo/target/release/careerbrew-native open")
    assert not server._SERVE_CMD.search("/repo/target/release/careerbrew-nativex serve")
    assert not server._SERVE_CMD.search("/repo/target/release/web-component --all")
    assert not server._SERVE_CMD.search("node web-server serve")


def _command_of(pid: int) -> str:
    """The command line of a process, from /proc or `ps`."""
    proc = Path(f"/proc/{pid}/cmdline")
    if proc.exists():
        return proc.read_bytes().replace(b"\0", b" ").decode().strip()
    return subprocess.run(["ps", "-o", "command=", "-p", str(pid)], capture_output=True, text=True, check=True).stdout.strip()


@pytest.fixture
def started() -> Iterator[list[tuple[int, int]]]:
    """(pid, port) of each server a test started; only one that still listens there is killed."""
    from careerbrew import server

    servers: list[tuple[int, int]] = []
    yield servers
    for pid, port in servers:
        if pid in server.listening_pids(port):
            os.kill(pid, signal.SIGKILL)


def _start(port: int, started: list[tuple[int, int]]) -> dict[str, Any]:
    from careerbrew import server, store

    server.start_background(port)
    state = store.read_json(server.web_state_path(), {})
    started.append((int(state["pid"]), int(state["port"])))
    return state


needs_lsof = pytest.mark.skipif(not shutil.which("lsof"), reason="needs lsof to prove which server answers")


@needs_lsof
@pytest.mark.parametrize("name", ["web-component", "my-front"])
def test_a_start_replaces_a_python_server_with_the_built_one(candidate: Path, home: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, started: list[tuple[int, int]], capsys: pytest.CaptureFixture[str], name: str) -> None:
    """Real processes: an unbuilt checkout's Python server, then the built one, then a kind never saved (#1499, #1952)."""
    from careerbrew import server, store

    _built_app(monkeypatch, tmp_path)
    front = tmp_path / name
    shutil.copy2(candidate, front)
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(tmp_path / "unbuilt"))
    port = _oracle_module()._free_port()
    pids: list[int] = []

    def now_serves(kind: str) -> None:
        state = _start(port, started)
        pid = int(state["pid"])
        assert state["kind"] == kind and pid not in pids
        assert server.listening_pids(port, local=True) == [pid]
        command = _command_of(pid)
        assert (str(front) if kind == "native" else "-m careerbrew serve") in command, command
        pids.append(pid)

    monkeypatch.delenv("CAREERBREW_WEB_BIN", raising=False)
    now_serves("python")
    monkeypatch.setenv("CAREERBREW_WEB_BIN", str(front))
    now_serves("native")
    assert "fix: unset CAREERBREW_WEB_BIN" in capsys.readouterr().err
    store.write_json(server.web_state_path(), {"pid": pids[-1], "port": port})  # as the version before wrote it
    now_serves("native")
    # With the build gone, a start keeps the Rust server that still answers.
    monkeypatch.delenv("CAREERBREW_WEB_BIN")
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(tmp_path / "unbuilt"))
    assert int(_start(port, started)["pid"]) == pids[-1]


@needs_lsof
def test_a_failed_switch_leaves_the_old_server_running(home: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, started: list[tuple[int, int]]) -> None:
    from careerbrew import server

    _built_app(monkeypatch, tmp_path)
    oracle = _oracle_module()
    port = oracle._free_port()
    monkeypatch.delenv("CAREERBREW_WEB_BIN", raising=False)
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(tmp_path / "unbuilt"))
    old = int(_start(port, started)["pid"])
    token = server.web_token()
    front = tmp_path / "web-component"
    monkeypatch.setenv("CAREERBREW_WEB_BIN", str(front))

    def old_still_serves() -> None:
        assert server.listening_pids(port, local=True) == [old]
        assert server._ping(port, token, timeout=10)

    with pytest.raises(RuntimeError, match="CAREERBREW_WEB_BIN"):  # the front is not built
        server.start_background(port)
    old_still_serves()
    front.write_text("#!/bin/sh\nexit 1\n")
    front.chmod(0o755)
    with pytest.raises(RuntimeError, match="does not start"):
        server.start_background(port)
    old_still_serves()
    with socket.socket(socket.AF_INET6) as other:  # an IPv6-only listener on the same port blocks the switch too
        other.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
        other.bind(("::1", port))
        other.listen()
        with pytest.raises(RuntimeError, match="is taken"):
            server.start_background(port)
    old_still_serves()
    with socket.socket() as taken:
        taken.bind(("127.0.0.1", 0))
        taken.listen()
        with pytest.raises(RuntimeError, match="is taken"):
            server.start_background(taken.getsockname()[1])
    old_still_serves()


def test_a_start_stops_only_the_process_that_holds_the_answering_address(home: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    """A stale pid that now listens on the port over IPv6 is another program: the ping proves nothing about it."""
    from careerbrew import server, store

    store.write_json(server.web_state_path(), {"pid": 4242, "port": 50321, "kind": "native"})
    monkeypatch.setattr(server, "_ping", lambda port, token, timeout=2: True)
    monkeypatch.setattr(server, "listening_pids", lambda port, local=False: [] if local else [4242])
    monkeypatch.setattr(server, "_stop", lambda pids, port: pytest.fail(f"stopped {pids}"))
    monkeypatch.setattr(server.subprocess, "Popen", lambda *a, **k: pytest.fail("started a server"))
    assert server.start_background(50321) == f"http://127.0.0.1:50321/#token={server.web_token()}"


def test_a_process_that_lost_the_address_during_the_trial_is_not_signalled(home: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    from careerbrew import server, store

    class Started(Exception):
        pass

    def popen(*args: object, **kwargs: object) -> None:
        raise Started

    port = _oracle_module()._free_port()
    holders = [4242]
    store.write_json(server.web_state_path(), {"pid": 4242, "port": port})  # an older start saved no kind
    monkeypatch.setattr(server, "_ping", lambda port, token, timeout=2: True)
    monkeypatch.setattr(server, "listening_pids", lambda port, local=False: list(holders))
    monkeypatch.setattr(server, "_starts", lambda command, env, token: holders.clear() or True)  # the old server ends during the trial
    monkeypatch.setattr(server, "stop_untracked", lambda *a, **k: 0)
    monkeypatch.setattr(server, "_stop", lambda pids, port: pytest.fail(f"stopped {pids}"))
    monkeypatch.setattr(server.subprocess, "Popen", popen)
    with pytest.raises(Started):
        server.start_background(port)


def test_the_native_server_never_prints_the_token(candidate: Path, tmp_path: Path) -> None:
    env = synthetic_env(tmp_path) | {"CAREERBREW_SERVE_TOKEN": "synthetic-pinned-token-never-printed"}
    proc = subprocess.Popen([str(candidate), "serve", "--port", "0", "--dist", str(tmp_path / "dist")], cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)  # noqa: S603
    try:
        line = proc.stdout.readline() if proc.stdout else ""
    finally:
        proc.terminate()
        out, err = proc.communicate(timeout=10)
    assert "careerbrew web app (native): http://127.0.0.1:" in line
    assert "synthetic-pinned-token" not in line + out + err


@pytest.mark.parametrize("stop_signal", [signal.SIGKILL, signal.SIGTERM])
def test_front_shutdown_stops_python_handler(candidate: Path, tmp_path: Path, stop_signal: signal.Signals) -> None:
    oracle = _oracle_module()
    port = oracle._free_port()
    token = "synthetic-handler-lifetime-token"
    env = synthetic_env(tmp_path) | {"CAREERBREW_SERVE_TOKEN": token}
    proc = subprocess.Popen(  # noqa: S603
        [str(candidate), "serve", "--port", str(port), "--python", sys.executable],
        cwd=ROOT,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        start_new_session=True,
    )
    try:
        oracle._wait(port, token, proc)
        # The front answers ping itself: a forwarded request proves the handler is up.
        case = {"method": "POST", "path": "/api/no-such-control", "headers": [["Host", "127.0.0.1:{port}"], ["X-Careerbrew-Token", "{token}"]], "body": "{}"}
        assert oracle.send_raw(port, oracle.request_bytes(case, port, token)).split()[1] == b"404"
        # Signal only the front. Python inherits stderr, so EOF also requires
        # the handler to release its copy. Waiting on the front alone can pass.
        proc.send_signal(stop_signal)
        proc.communicate(timeout=5)
    except BaseException:
        # Clean up the synthetic process group even if the handler is orphaned.
        with suppress(ProcessLookupError):
            os.killpg(proc.pid, signal.SIGKILL)
        proc.communicate(timeout=5)
        raise
    assert proc.returncode == (-signal.SIGKILL if stop_signal == signal.SIGKILL else 0)


def test_native_cache_warms_and_checks_inputs_and_auth(candidate: Path, tmp_path: Path) -> None:
    oracle = _oracle_module()
    token = "synthetic-cache-token"
    env = synthetic_env(tmp_path) | {"CAREERBREW_SERVE_TOKEN": token}
    port = oracle._free_port()
    with subprocess.Popen([str(candidate), "serve", "--port", str(port)], cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:  # noqa: S603
        try:
            assert proc.stdout and b"(native)" in proc.stdout.readline()

            def ask(path: str, *, cache_token: str = token, body: str | None = None) -> tuple[int, str | None]:
                case = {
                    "method": "GET" if body is None else "POST",
                    "path": path,
                    "body": body or "",
                    "headers": [["Host", "127.0.0.1:{port}"], ["X-Careerbrew-Token", "{token}"]],
                }
                raw = oracle.send_raw(port, oracle.request_bytes(case, port, cache_token))
                row = oracle.normalize("asks-cache", raw, port)
                return row["status"], dict(row["headers"]).get("x-careerbrew-cache")

            # Only the warmer requests the unqualified path before this call.
            # A query is a separate response cache entry.
            marker = tmp_path / "data" / "work" / "feed"
            deadline = time.monotonic() + 5
            while not marker.exists() and time.monotonic() < deadline:
                time.sleep(0.02)
            assert marker.exists(), "the native warmer did not visit open asks"
            # A concurrent GET waits for the warmer's first build to finish.
            assert ask("/api/feed/asks") == (200, "hit")
            view = "/api/feed/asks?limit=5"
            assert ask(view) == (200, "miss")
            assert ask(view, cache_token="wrong-token") == (401, None)
            assert ask(view) == (200, "hit")
            assert ask("/api/work/projects") == (200, "miss")
            assert ask("/api/work/projects") == (200, "hit")
            config_body = '{"key":"no_such_setting","value":"1"}'
            assert ask("/api/config", cache_token="wrong-token", body=config_body) == (401, None)
            assert ask("/api/timing", body='{"saves":"pm_update","step":"copy","seconds":2}') == (200, None)
            assert ask(view) == (200, "hit")
            assert ask("/api/config", body=config_body) == (400, None)
            assert ask("/api/work/projects") == (200, "miss")
            assert ask("/api/work/projects") == (200, "hit")
            assert ask(view) == (200, "miss")
            assert ask(view) == (200, "hit")
            (tmp_path / "data" / "synthetic-cache-input.txt").write_text("changed", encoding="utf-8")
            assert ask(view) == (200, "miss")
            assert ask(view) == (200, "hit")
            assert ask("/api/config", body='{"key":"web_cache_seconds","value":"0"}') == (200, None)
            assert ask(view) == (200, "miss")
            assert ask(view) == (200, "miss")
        finally:
            proc.terminate()
            proc.communicate(timeout=10)


def test_a_good_review_of_a_learned_card_gets_an_interval_python_gives(candidate: Path, tmp_path: Path) -> None:
    """#1073: a Review interval is fuzzed at random, so the native one must be one of the intervals py-fsrs gives."""
    from fsrs import Card, Rating, Scheduler

    oracle = _oracle_module()
    token = "synthetic-interval-token"
    env = synthetic_env(tmp_path) | {"CAREERBREW_SERVE_TOKEN": token}
    tutor = tmp_path / "data" / "tutor"
    (tutor / "decks").mkdir(parents=True)
    (tutor / "decks" / "mine.yaml").write_text("cards:\n- id: c1\n  question: Why add jitter?\n  answer: Spread out.\n  topic: systems\n", encoding="utf-8")
    learned = {"card_id": 1, "state": 2, "step": None, "stability": 12.0, "difficulty": 5.0, "due": "2026-11-20T09:00:00+00:00", "last_review": "2026-11-08T09:00:00+00:00"}
    (tutor / "card-state.json").write_text(json.dumps({"c1": learned}), encoding="utf-8")
    at = datetime.fromisoformat(env["CAREERBREW_NOW"])
    python_due = {Scheduler().review_card(Card.from_dict(cast("Any", learned)), Rating.Good, review_datetime=at)[0].due.isoformat(timespec="seconds") for _ in range(300)}
    port = oracle._free_port()
    with subprocess.Popen([str(candidate), "serve", "--port", str(port)], cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:  # noqa: S603
        try:
            assert proc.stdout and b"(native)" in proc.stdout.readline()
            case = {"method": "POST", "path": "/api/cards/c1/review", "body": '{"rating":"good"}', "headers": [["Host", "127.0.0.1:{port}"], ["X-Careerbrew-Token", "{token}"]]}
            answer = oracle.normalize("interval", oracle.send_raw(port, oracle.request_bytes(case, port, token)), port)
        finally:
            proc.terminate()
            proc.communicate(timeout=10)
    assert answer["status"] == 200
    body = answer["body"] if isinstance(answer["body"], dict) else json.loads(answer["body"])
    assert len(python_due) > 1
    assert body["review"]["due"] in python_due


def _oracle_module():
    import importlib.util

    spec = importlib.util.spec_from_file_location("rust25_oracle", ORACLE)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_a_change_version_that_moves_between_the_two_reads_is_asked_again(monkeypatch: pytest.MonkeyPatch) -> None:
    # Main run 46069583483 (macos-15): the warmer moved the version between the two reads.
    oracle = _oracle_module()
    versions = iter(["1c289a00699ac47e", "a9e03c8d06456a02", "a9e03c8d06456a02", "a9e03c8d06456a02"])
    monkeypatch.setattr(oracle, "send_case", lambda case, port, token: b"")
    monkeypatch.setattr(oracle, "normalize", lambda case_id, raw, port: {"body": {"version": next(versions)}})
    monkeypatch.setattr(oracle.time, "sleep", lambda seconds: None)
    answers = oracle._ask_both({"id": "changes-ok", "path": "/api/changes"}, "t", 1, 2)
    assert answers["python"] == answers["native"] == {"body": {"version": "a9e03c8d06456a02"}}


def test_a_stable_case_is_asked_once_so_a_real_difference_still_fails(monkeypatch: pytest.MonkeyPatch) -> None:
    oracle = _oracle_module()
    calls = []
    monkeypatch.setattr(oracle, "send_case", lambda case, port, token: b"")
    monkeypatch.setattr(oracle, "normalize", lambda case_id, raw, port: calls.append(port) or {"port": port})
    answers = oracle._ask_both({"id": "today-ok", "path": "/api/today"}, "t", 1, 2)
    assert calls == [1, 2]
    assert answers["python"] != answers["native"]


def test_no_cache_warmer_writes_the_shown_draft_between_the_two_saves(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    """#1777: a warmer rebuilt the PM view and replaced the shown draft after one server saved and before the other did."""
    from careerbrew import server, store

    oracle = _oracle_module()
    env = synthetic_env(tmp_path)
    for name, value in env.items():
        monkeypatch.setenv(name, value)
    root = tmp_path / "data"
    oracle.seed(root)
    case = next(c for c in FIXTURE["cases"] if c["id"] == "pm-draft-save")
    token = FIXTURE["seed"]["token"]["token"]
    ports = [oracle._free_port(), oracle._free_port()]
    # The two Python processes of a forward run: the Python server, and the child of the native front.
    commands = [
        [sys.executable, "-I", "-B", str(ORACLE), "--serve-python", str(ports[0])],
        [str(oracle.python_handler(root)), "-m", "careerbrew", "serve", "--port", str(ports[1])],
    ]
    procs = [subprocess.Popen(c, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) for c in commands]
    try:
        for port, proc in zip(ports, procs, strict=True):
            oracle._wait(port, token, proc)
        oracle.apply_setup(root, case["setup"])
        shown = root / "day" / "pm-shown-2026-11-20.json"
        set_up = store.read_text(shown)
        time.sleep(3 * server.WARM_POLL_SECONDS)  # a warmer writes within one poll of the setup
        assert store.read_text(shown) == set_up
        oracle.clear_setup(root, case["setup"])
        ping = {"method": "GET", "path": "/api/ping", "headers": [["Host", "127.0.0.1:{port}"], ["X-Careerbrew-Token", "{token}"]]}
        for port in ports:
            assert oracle.normalize("ping", oracle.send_case(ping, port, token), port)["body"]["warm"] == "off"
        answers = oracle._ask_each(root, case, token, ports[0], ports[1])
        assert answers["python"] == answers["native"]
        assert answers["python"]["body"] == {"saved": True, "edited": True}
        # A page the front wrongly forwards comes from the handler: it must fail the comparison.
        for path in ("/", "/assets/app.js"):
            page = oracle._ask_both({"id": "page", "method": "GET", "path": path, "headers": [["Host", "127.0.0.1:{port}"]]}, token, ports[0], ports[1])
            assert page["python"]["status"] == page["native"]["status"] == 200, path
            assert page["native"]["body"]["text"] == "handler: " + page["python"]["body"]["text"], path
    finally:
        for proc in procs:
            proc.terminate()
            proc.communicate(timeout=10)
