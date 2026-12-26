"""rust-25: the native web front answers like the Python server."""

from __future__ import annotations

import hashlib
import json
import os
import re
import select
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
import yaml

from careerbrew import __version__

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


def by_case(text: str) -> dict[str, str]:
    return {json.loads(line)["case"]: line for line in text.splitlines()}


def recorded_answers(env: dict[str, str]) -> dict[str, str]:
    record = json.loads((ROOT / "xtask/tests/fixtures/oracle/web.json").read_text())
    mode = "naive" if env["CAREERBREW_NOW"] == "2026-11-20T10:00" else env["CAREERBREW_EVENTS"]
    assert set(record["cases"]) == NATIVE, "refresh the native cases with scripts/web-oracle.sh record"
    assert record["version"] == __version__
    return {name: row[mode] for name, row in record["cases"].items() if mode in row}


def digest(line: str, root: Path) -> str:
    portable = line.replace(str(root.resolve()), "<root>").replace(str(root), "<root>")
    row = json.loads(line)
    # The body can hold the root path, and the length of that path differs per host.
    body = json.dumps(row["body"], ensure_ascii=False, separators=(",", ":"))
    extra = len(body) - len(body.replace(str(root.resolve()), "<root>").replace(str(root), "<root>"))
    if extra:
        length = next(value for name, value in row["headers"] if name == "content-length")
        assert portable.count(f'["content-length","{length}"]') == 1
        portable = portable.replace(f'["content-length","{length}"]', f'["content-length","{int(length) - extra}"]')
    if row["case"] in ("changes-ok", "changes-localhost-host", "changes-bad-days-setting"):
        version = row["body"]["version"]
        assert len(version) == 16 and all(c in "0123456789abcdef" for c in version)
        assert portable.count(version) == 1
        portable = portable.replace(version, "<version>")
    return hashlib.sha256(portable.encode()).hexdigest()


def test_every_native_case_answers_byte_for_byte_like_the_python_server(candidate: Path, tmp_path: Path) -> None:
    env = synthetic_env(tmp_path)
    expected = recorded_answers(env)
    actual = by_case(run([str(candidate), "--all"], env))
    assert set(expected) == NATIVE
    assert set(actual) == NATIVE
    differing = sorted(case for case in NATIVE if expected[case] != digest(actual[case], tmp_path))
    assert differing == []
    assert json.loads(actual["short-body-config"])["status"] == 400
    for suffix in ("1c", "1d", "1e", "1f"):
        row = json.loads(actual[f"length-separator-{suffix}"])
        assert row["status"] == 400
        assert "opened" not in row
    # The checks are real: a sign-in sets the cookie, a wrong token and a bad host are refused.
    assert json.loads(actual["session-set-ok"])["status"] == 200
    assert any(h[0] == "set-cookie" and "HttpOnly; SameSite=Strict" in h[1] for h in json.loads(actual["session-set-ok"])["headers"])
    assert json.loads(actual["changes-wrong-token"])["status"] == 401
    assert json.loads(actual["changes-bad-host"])["status"] == 403
    assert json.loads(actual["changes-expired"])["status"] == 401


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


PORTED_VIEWS = (
    "agents-empty",
    "agents-empty-stored",
    "agents-runs",
    "feed-health-no-sources",
    "feed-health-direct-gap",
    "feed-health-direct-ok",
    "feed-health-direct-failed",
    "notifications-empty",
    "notifications-empty-stored",
    "notifications-stored",
)


def test_ported_views_answer_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """rust-10 and rust-14 views: the native front answers them with no Python handler and no Python on hand."""
    env = synthetic_env(tmp_path)
    expected = recorded_answers(env)
    native_env = {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}
    actual = by_case(run([str(candidate), "--all"], native_env))
    for case in PORTED_VIEWS:
        assert expected[case] == digest(actual[case], tmp_path), case
        assert json.loads(actual[case])["status"] == 200, case
    agents = json.loads(actual["agents-empty-stored"])["body"]
    assert agents == {"counts": {"running": 0, "quiet": 0, "done": 0, "failed": 0}, "quiet_minutes": 15, "groups": []}
    runs = json.loads(actual["agents-runs"])["body"]
    assert runs["counts"] == {"running": 2, "quiet": 1, "done": 0, "failed": 1}
    assert [g["project"] for g in runs["groups"]] == ["docs", "", "shop"]
    assert [(r["agent"], r["events"]) for r in runs["groups"][1]["runs"]] == [("review-bot", 1)]
    direct = {case: json.loads(actual[case])["body"] for case in ("feed-health-direct-gap", "feed-health-direct-ok", "feed-health-direct-failed")}
    assert [(b["status"], b["reason"], b["mode"]) for b in direct.values()] == [("unknown", "direct-gap", "none"), ("healthy", "current", "direct"), ("error", "direct-gap", "direct")]
    assert direct["feed-health-direct-ok"]["next_expiry"] == "2026-11-20T10:05:31.500000+00:00"
    health = json.loads(actual["feed-health-no-sources"])["body"]
    assert (health["status"], health["as_of"]) == ("missing", "2026-11-20T10:00:00+00:00")
    stored = json.loads(actual["notifications-stored"])["body"]
    assert [(r["id"], r["status"]) for r in stored["items"]] == [("n4", "done"), ("n2", "dismissed"), ("n1", "done"), ("n3", "done")]
    assert {k: stored["status"][k] for k in ("sent_today", "open", "unread")} == {"sent_today": 2, "open": 2, "unread": 1}
    status = json.loads(actual["notifications-empty-stored"])["body"]["status"]
    assert (status["quiet_now"], status["daily_cap"], status["backend_kind"]) == (True, 3, "none")


# rust-28i: the data-changing controls the native front answers itself (crates/web/src/acts.rs).
PORTED_ACTS = {
    "timing-ok": 200,
    "timing-bad-step": 400,
    "timing-bad-seconds": 400,
    "tasks-add-ok": 200,
    "tasks-add-defaults": 200,
    "tasks-add-yes-title": 200,
    "tasks-done-ok": 200,
    "tasks-done-whole-hours": 200,
    "tasks-done-again": 400,
    "tasks-done-unknown": 404,
    "approvals-decide-ok": 200,
    "approvals-decide-reject-no-note": 200,
    "approvals-decide-already": 400,
    "approvals-decide-bad-decision": 400,
    "approvals-decide-unknown": 404,
    "teach-draft-ok": 200,
    "teach-draft-new": 200,
    "teach-draft-no-id": 400,
    "teach-feedback-ok": 200,
    "teach-feedback-no-rating": 200,
}


def test_ported_acts_answer_and_write_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """rust-28i: each served control answers and writes its files like Python, with no Python handler on hand."""
    assert set(PORTED_ACTS) <= NATIVE
    env = synthetic_env(tmp_path)
    expected = recorded_answers(env)
    native_env = {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}
    actual = by_case(run([str(candidate), "--all"], native_env))
    for case, status in PORTED_ACTS.items():
        assert expected[case] == digest(actual[case], tmp_path), case
        assert json.loads(actual[case])["status"] == status, case
    added = json.loads(actual["tasks-add-ok"])
    assert added["body"]["task"]["id"] == "t003"
    assert "- id: t003\n  title: write the doc\n" in added["files"]["work/tasks.yaml"]
    done = json.loads(actual["tasks-done-ok"])["files"]
    assert json.loads(done["metrics.jsonl"]) == {"at": "2026-11-20T10:00:00+00:00", "metric": "estimate_ratio", "source": "agent", "task": "t002", "value": 1.5}
    unknown = json.loads(actual["tasks-done-unknown"])
    assert unknown["body"] == {"error": "unknown task t999 (see `careerbrew work plan`)"}
    assert unknown["files"]["metrics.jsonl"] is None
    decided = json.loads(actual["approvals-decide-ok"])["body"]["approval"]
    assert (decided["status"], decided["note"], decided["decided_at"]) == ("approved", "ship it", "2026-11-20T10:00:00+00:00")
    feedback = json.loads(actual["teach-feedback-ok"])["body"]["feedback"]
    assert feedback == {"at": "2026-11-20T10:00:00+00:00", "text": "too long a hint", "step": "exercise", "rating": 4}


# rust-28i: the event rows each served control writes (`events`, without `ts`, `v` and `ms`), plumbing rows left out.
PLUMBING_EVENTS = {"web.api", "web.session", "web.token", "web.view"}
ACT_EVENTS = {
    "timing-ok": [{"event": "web.timing", "saves": "pm_update", "step": "copy", "seconds": 12.3}],
    "timing-bad-step": [],
    "tasks-add-ok": [
        {"event": "work.task", "status": "open", "source_kind": "user", "links": 0, "web_links": 0, "story": "us-70"},
        {"event": "web.act", "route": "tasks", "status": "ok"},
    ],
    "tasks-done-ok": [{"event": "web.act", "route": "tasks.done", "status": "ok"}],
    "tasks-done-again": [{"event": "web.act", "route": "tasks.done", "status": "refused"}],
    "approvals-decide-ok": [
        {"event": "approvals.decide", "status": "approved"},
        {"event": "web.act", "route": "approvals.decide", "status": "ok"},
    ],
    "teach-feedback-ok": [
        {"event": "teach.feedback", "status": "written"},
        {"event": "web.act", "route": "teach.feedback", "status": "ok"},
    ],
    "explanations-flag-ok": [{"event": "web.act", "route": "explanations.flag", "status": "ok"}],
    "explanations-flag-unknown": [{"event": "web.act", "route": "explanations.flag", "status": "refused"}],
}


def test_the_pm_draft_saves_and_resets_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """#1073: `POST /api/pm/draft` keeps or drops the PM update, learns from the edit and logs like Python."""
    env = {**synthetic_env(tmp_path), "CAREERBREW_EVENTS": "on"}
    expected = recorded_answers(env)
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    for case in ("pm-draft-save", "pm-draft-reset"):
        assert expected[case] == digest(actual[case], tmp_path), case
        assert json.loads(actual[case])["status"] == 200, case
    saved = json.loads(actual["pm-draft-save"])
    assert saved["body"] == {"saved": True, "edited": True}
    assert "synthetic guide" in saved["files"]["day/pm-edits.jsonl"]
    reset = json.loads(actual["pm-draft-reset"])
    assert (reset["body"]["edited"], reset["files"]["day/pm-2026-11-20.md"]) == (False, None)
    for case in ("pm-draft-save", "pm-draft-reset"):
        # The full response digest above includes the ordered Python events.
        rows = [e for e in json.loads(actual[case])["events"] if e["event"] not in PLUMBING_EVENTS]
        assert [e["event"] for e in rows] == ["day.pm.learned", "day.pm.draft", "web.act"], case


def test_ported_acts_leave_the_event_rows_python_leaves(candidate: Path, tmp_path: Path) -> None:
    """rust-28i: each served control writes Python's event rows; the timing beacon leaves no `web.act` row."""
    env = {**synthetic_env(tmp_path), "CAREERBREW_EVENTS": "on"}
    expected = recorded_answers(env)
    log = tmp_path / "data" / "logs" / "events.jsonl"
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    rows_on_disk = log.read_text().splitlines()
    assert {json.loads(row)["v"] for row in rows_on_disk} == {__version__}
    for case, rows in ACT_EVENTS.items():
        assert expected[case] == digest(actual[case], tmp_path), case
        events = json.loads(actual[case])["events"]
        assert [e for e in events if e["event"] not in PLUMBING_EVENTS] == rows, case


READ_VIEWS = (
    "actions-catalog",
    "reports-empty",
    "reports-stored",
    "report-page-latest",
    "report-page-id",
    "report-page-run-no-html",
    "report-page-missing-run",
    "report-page-bad-ref",
)


def test_read_only_views_answer_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """rust-28i: the actions catalog and the run pages answer natively with no Python handler and no Python on hand."""
    env = synthetic_env(tmp_path)
    expected = recorded_answers(env)
    native_env = {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}
    actual = by_case(run([str(candidate), "--all"], native_env))
    for case in READ_VIEWS:
        assert expected[case] == digest(actual[case], tmp_path), case
    status = {case: json.loads(actual[case])["status"] for case in READ_VIEWS}
    assert status == {**dict.fromkeys(READ_VIEWS, 200), "report-page-run-no-html": 404, "report-page-missing-run": 404, "report-page-bad-ref": 404}
    actions = json.loads(actual["actions-catalog"])
    assert ["x-careerbrew-cache", "miss"] in actions["headers"]
    registry = json.loads((ROOT / "crates" / "cbcli" / "registry" / "registry.json").read_text())
    assert len(actions["body"]["actions"]) == len(registry["rows"])
    assert json.loads(actual["reports-empty"])["body"] == {"reports": []}
    stored = json.loads(actual["reports-stored"])["body"]["reports"]
    assert [(r["id"], r["seq"]) for r in stored] == [("checkup-20261120-090000", 2), ("day-20261120-080000", 1)]
    assert stored[1]["counts"] == {"seconds": 0.0001, "big": 1e16, "neg": 0}
    latest = json.loads(actual["report-page-latest"])["body"]
    assert latest["summary"]["id"] == "checkup-20261120-090000"
    assert latest["html"] == "<!doctype html>\n<title>synthetic</title>\n<p>synthetic page</p>\n"
    assert json.loads(actual["report-page-missing-run"])["body"]["error"].startswith("no run page nothing (run ")


JOB_VIEWS = ("jobs-empty", "jobs-postings", "interviews-list", "interview-known", "interview-by-name", "interview-unknown", "interview-blank")


def test_job_hunt_views_answer_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """rust-29i: the Job hunt strategy and board and the interview loops answer natively with no Python handler and no Python on hand."""
    env = synthetic_env(tmp_path)
    expected = recorded_answers(env)
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    for case in JOB_VIEWS:
        assert expected[case] == digest(actual[case], tmp_path), case
    status = {case: json.loads(actual[case])["status"] for case in JOB_VIEWS}
    assert status == {**dict.fromkeys(JOB_VIEWS, 200), "interview-blank": 400}
    jobs = json.loads(actual["jobs-postings"])
    assert ["x-careerbrew-cache", "miss"] in jobs["headers"]
    body = jobs["body"]
    assert set(body) == {"strategy", "board"}
    assert body["strategy"] == {"tier": "stretch", "chosen": ["p1"], "score": 0.5, "built": "2026-11-20"}
    assert body["board"][1] == dict.fromkeys(("id", "company", "role", "stage", "want", "salary", "location", "remote", "url", "reason_no", "last_their_contact", "created")) | {"id": "b2", "company": "Example Data"}
    assert json.loads(actual["jobs-empty"])["body"] == {"strategy": {}, "board": []}
    listing = json.loads(actual["interviews-list"])["body"]
    assert {c["id"]: c["prep_score"] for c in listing["companies"]}["stripe"] == 0.8
    known = json.loads(actual["interview-known"])["body"]
    assert isinstance(known["uncovered"], list)
    assert (known["company"], known["known"], known["stale"]) == ("Stripe", True, {"reason": "synthetic", "at": "2026-11-19"})
    assert json.loads(actual["interview-by-name"])["body"]["company"] == "GitLab"
    unknown = json.loads(actual["interview-unknown"])["body"]
    assert unknown["checked"] is None
    assert (unknown["company"], unknown["known"], unknown["stale"], unknown["loop"][-1]["id"]) == ("Example Co", False, None, "offer-negotiation")
    assert json.loads(actual["interview-blank"])["body"] == {"error": "bad request: name a company, e.g. careerbrew interview Stripe"}


# rust-29d: the Work and Dashboard views the native front answers itself (crates/web/src/work_views.rs).
def test_native_work_projects_keeps_project_status_and_source_counts(candidate: Path, tmp_path: Path) -> None:
    env = synthetic_env(tmp_path)
    actual = by_case(run([str(candidate), "--all"], env))
    assert json.loads(actual["work-projects-empty"])["body"] == {"projects": []}
    assert json.loads(actual["work-projects-no-token"])["status"] == 401
    rows = json.loads(actual["work-projects-stored"])["body"]["projects"]
    assert [(r["name"], r["status"], r["sources"], r["stale"]) for r in rows] == [
        ("active-project", "active", 3, 1),
        ("archived-project", "inactive", 1, 0),
        ("inactive-project", "inactive", 0, 0),
    ]
    assert rows[0]["last_update"] == "2026-11-19T08:00:00+00:00"
    assert (rows[1]["status_reason"], rows[1]["status_since"]) == ("archived", "2026-11-12")
    assert (rows[2]["parent"], rows[2]["status_reason"], rows[2]["last_update"]) == ("active-project", "Synthetic pause", "2026-11-17T08:00:00+00:00")


WORK_VIEWS = {
    "priority-empty": 200,
    "priority-ranked": 200,
    "priority-active": 200,
    "promises-empty": 200,
    "promises-stored": 200,
    "checklist-empty": 200,
    "checklist-done": 200,
    "checklist-hidden": 200,
    "checklist-connected": 200,
    "checklist-legacy-goal": 200,
    "time-saved-empty": 200,
    "time-saved-runs": 200,
}


def test_work_views_answer_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """rust-29d: each served view answers like Python, with no Python handler and no Python on hand."""
    assert set(WORK_VIEWS) <= NATIVE
    env = synthetic_env(tmp_path)
    expected = recorded_answers(env)
    native_env = {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}
    actual = by_case(run([str(candidate), "--all"], native_env))
    for case, status in WORK_VIEWS.items():
        assert expected[case] == digest(actual[case], tmp_path), case
        assert json.loads(actual[case])["status"] == status, case
    answer = {case: json.loads(actual[case]) for case in WORK_VIEWS}
    assert ["x-careerbrew-cache", "miss"] in answer["priority-ranked"]["headers"]
    ranked = answer["priority-ranked"]["body"]["projects"]
    assert [(p["name"], p["rank"], p["open_tasks"], p["today"]) for p in ranked] == [("docs", 1, 2, 0), ("shop", 2, 0, 0)]
    # A home in use: a projects file that links a task, links and ticket keys in titles, and work rows today.
    # (The seed's own evidence file stays: a case that replaced it would remove it and move /api/changes.)
    active = answer["priority-active"]["body"]["projects"]
    assert [(p["name"], p["open_tasks"], p["today"]) for p in active] == [("docs", 1, 1), ("shop", 1, 1), ("PROJ-*", 1, 1), ("infra", 1, 0), ("cafe", 1, 0)]
    promises = answer["promises-stored"]["body"]["promises"]
    assert [(p["name"], p["overdue"], p["next"]) for p in promises] == [("zeta", True, "research"), ("alpha", True, "draft"), ("gamma", False, "status"), ("beta", False, "research")]
    assert [p["url"] for p in promises] == ["", "https://chat.example.com/t/1", "", ""]
    done = answer["checklist-done"]["body"]
    assert ([s["done"] for s in done["steps"]], done["done"], done["show"]) == ([False, True, True, False, True, True], 4, True)
    assert (answer["checklist-hidden"]["body"]["hidden"], answer["checklist-hidden"]["body"]["show"]) == (True, False)
    # A home that did the goal and connect steps (and a legacy one-goal file) is served natively too.
    connected = answer["checklist-connected"]["body"]
    assert ([s["done"] for s in connected["steps"]], connected["done"]) == ([True, False, False, True, False, False], 2)
    legacy = answer["checklist-legacy-goal"]["body"]
    assert ([s["done"] for s in legacy["steps"]], legacy["done"]) == ([False, False, False, True, False, False], 1)
    runs = answer["time-saved-runs"]["body"]
    assert (runs["runs_total"], runs["minutes_saved_total"], runs["measured_baselines"]) == (3, 43.0, 2)
    assert [w["week"] for w in runs["weeks"]] == ["2026-W46", "2026-W47"]
    assert answer["time-saved-empty"]["body"]["weeks"] == []


# rust-29j: more Work and Dashboard routes the native front answers itself (crates/web/src/work_rest.rs).
WORK_REST = {
    "feed-asks-empty": 200,
    "feed-asks-limit": 200,
    "indie-empty": 200,
    "indie-killed-bets": 200,
    "promises-close-done": 200,
    "promises-close-dropped": 200,
    "promises-close-no-block": 200,
    "promises-close-unknown": 400,
    "promises-close-not-promise": 400,
    "notifications-act-read": 200,
    "notifications-act-snooze": 200,
    "notifications-act-dismiss": 200,
    "notifications-act-read-closed": 200,
    "notifications-act-accept-dm": 400,
    "notifications-act-already": 400,
    "notifications-act-unknown": 400,
}


def test_work_rest_answers_and_writes_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """rust-29j: each served route answers, writes its files and leaves its event rows like Python, with no Python on hand."""
    assert set(WORK_REST) <= NATIVE
    env = {**synthetic_env(tmp_path), "CAREERBREW_EVENTS": "on"}
    expected = recorded_answers(env)
    native_env = {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}
    actual = by_case(run([str(candidate), "--all"], native_env))
    for case, status in WORK_REST.items():
        assert expected[case] == digest(actual[case], tmp_path), case
        assert json.loads(actual[case])["status"] == status, case
    answer = {case: json.loads(actual[case]) for case in WORK_REST}
    names = {case: [e["event"] for e in a["events"] if e["event"] not in PLUMBING_EVENTS] for case, a in answer.items()}
    assert ["x-careerbrew-cache", "miss"] in answer["feed-asks-limit"]["headers"]
    assert answer["feed-asks-limit"]["body"] == {"asks": [], "total": 0, "limit": 1000, "events": 0, "overdue_hours": 12, "closed_today": 0}
    indie = answer["indie-killed-bets"]["body"]
    assert (indie["projects"], indie["generated_at"], indie["goal"]["month"], indie["goal"]["months_recorded"]) == ([], "2026-11-20T10:00:00+00:00", "2026-10", 2)
    assert names["indie-empty"] == ["indie.dashboard"]
    done = answer["promises-close-done"]
    assert [p["name"] for p in done["body"]["promises"]] == ["gamma", "beta"]
    assert "    promise:\n      due: '2026-11-18'\n" in done["files"]["work/projects.yaml"]
    assert "pm_removed" not in done["files"]["work/projects.yaml"]
    assert "closed: done\n    title: send the numbers\n    archived_at: '2026-11-20T10:00:00+00:00'\n" in done["files"]["work/projects.yaml"]
    assert names["promises-close-done"] == ["work.promise", "web.act"]
    assert answer["promises-close-unknown"]["body"] == {"error": "no promise nobody (see: careerbrew work promise list)"}
    assert names["promises-close-unknown"] == ["web.act"]
    snoozed = json.loads(answer["notifications-act-snooze"]["files"]["day/notifications.json"])["items"][2]
    assert (snoozed["status"], snoozed["snooze_until"], snoozed["snoozes"]) == ("snoozed", "2026-11-20T11:00:00+00:00", ["2026-11-19T10:00:00+00:00", "2026-11-20T10:00:00+00:00"])
    assert names["notifications-act-snooze"] == ["notify.act", "web.act"]
    assert answer["notifications-act-already"]["body"] == {"error": "n2 is already dismissed"}
    assert answer["notifications-act-unknown"]["body"] == {"error": "no notification n9 (see: careerbrew notify list)"}


def test_every_native_case_writes_the_events_python_writes(candidate: Path, tmp_path: Path) -> None:
    """rust-28i: with the event log on, each case writes the same content-free rows (`web.api`, `web.view`, ...)."""
    env = {**synthetic_env(tmp_path), "CAREERBREW_EVENTS": "on"}
    expected = recorded_answers(env)
    log = tmp_path / "data" / "logs" / "events.jsonl"
    native_env = {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent", "CAREERBREW_VERSION": "98.76.54"}
    actual = by_case(run([str(candidate), "--all"], native_env))
    native_rows = log.read_bytes()
    assert {json.loads(row)["v"] for row in native_rows.splitlines()} == {__version__}
    assert set(actual) == NATIVE
    differing = sorted(case for case in NATIVE if expected[case] != digest(actual[case], tmp_path))
    assert differing == []
    views = {case: [e for e in json.loads(actual[case])["events"] if e["event"] == "web.view"] for case in NATIVE}
    # Once per view per local day in one server: the first answer of each view only.
    assert {case: rows for case, rows in views.items() if rows} == {
        case: [{"event": "web.view", "route": route, "story": "us-89"}]
        for case, route in (
            ("agents-empty", "agents"),
            ("actions-catalog", "actions"),
            ("reports-empty", "reports"),
            ("report-page-latest", "reports.page"),
            ("jobs-empty", "jobs"),
            ("interviews-list", "interviews"),
            ("interview-known", "interviews.company"),
            ("overview-fresh", "overview"),
            ("daylog-day-kept", "daylog.day"),
            ("mistakes-empty", "mistakes"),
            ("goals-empty", "goals"),
            ("teach-no-goal", "teach"),
            ("exercises-catalog", "exercises"),
            ("library-list", "library"),
            ("library-page-public", "library.page"),
            ("cards-public", "cards"),
            ("work-projects-empty", "work.projects"),
            ("priority-empty", "priority"),
            ("promises-empty", "promises"),
            ("checklist-empty", "checklist"),
            ("feed-asks-empty", "feed.asks"),
            ("indie-empty", "indie"),
            ("inbox-empty", "inbox"),
            ("drill-new", "drill"),
            ("standup-empty", "standup"),
        )
    }
    assert json.loads(actual["actions-catalog"])["events"][0] == {"cached": False, "event": "web.api", "route": "actions", "status": "ok"}
    assert json.loads(actual["report-page-missing-run"])["events"] == []


def test_the_inbox_reads_a_clock_with_no_offset_like_python(candidate: Path, tmp_path: Path) -> None:
    """#1255: `CAREERBREW_NOW=2026-11-20T10:00` is in the settings zone on both sides."""
    env = {**synthetic_env(tmp_path), "CAREERBREW_NOW": "2026-11-20T10:00"}
    expected = recorded_answers(env)
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    for case in ("inbox-empty", "inbox-every-type", "inbox-signals", "inbox-expired-many"):
        assert expected[case] == digest(actual[case], tmp_path), case
        assert json.loads(actual[case])["status"] == 200, case


# rust-29c: the day views the native front answers itself (crates/web/src/day_views.rs).
DAY_VIEWS = {
    "overview-fresh": 200,
    "overview-state": 200,
    "overview-old-state": 200,
    "daylog-day-kept": 200,
    "daylog-day-missing": 404,
    "daylog-day-bad": 400,
    "daylog-day-bad-date": 400,
    "inbox-empty": 200,
    "inbox-every-type": 200,
    "inbox-signals": 200,
    "inbox-expired-many": 200,
}
DAY_EVENTS = {
    "overview-fresh": [{"cached": False, "event": "web.api", "route": "overview", "status": "ok"}, {"event": "web.view", "route": "overview", "story": "us-89"}],
    "daylog-day-missing": [],
}


def test_day_views_answer_and_lock_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """rust-29c: the day views answer, create their lock and log like Python, with no Python on hand."""
    assert set(DAY_VIEWS) <= NATIVE
    env = {**synthetic_env(tmp_path), "CAREERBREW_EVENTS": "on"}
    expected = recorded_answers(env)
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    for case, status in DAY_VIEWS.items():
        assert expected[case] == digest(actual[case], tmp_path), case
        assert json.loads(actual[case])["status"] == status, case
    for case, rows in DAY_EVENTS.items():
        assert json.loads(actual[case])["events"] == rows, case
    body = {case: json.loads(actual[case])["body"] for case in DAY_VIEWS}
    assert body["overview-fresh"] == {"role": "personal", "plugins": [], "watcher": {"state": "off", "running": False, "reloads": 0, "today": {}}}
    assert body["overview-state"]["role"] == "corporate"
    assert body["overview-state"]["watcher"] == {"state": "running", "running": False, "reloads": 3, "today": {"commit": 2, "pr": 1, "other": 1}}
    assert body["overview-old-state"]["watcher"]["state"] == "paused"
    assert json.loads(actual["overview-fresh"])["files"] == {"day/watch.lock": ""}
    assert body["inbox-empty"] == {"inbox": [], "groups": [], "expired": []}
    assert [group["count"] for group in body["inbox-every-type"]["groups"]] == [3]
    assert len(body["inbox-every-type"]["expired"]) == 1
    # Best first: the old and the reset dismissals do not count, the plugin's two do.
    assert [row["id"] for row in body["inbox-signals"]["inbox"]] == ["source-1", "new-1", "plugin-1"]
    assert len(body["inbox-expired-many"]["expired"]) == 100
    assert body["daylog-day-kept"] == {"day": "2026-11-18", "markdown": "# synthetic earlier day\n\n- shipped the synthetic doc\n"}
    assert body["daylog-day-missing"] == {"error": "no log kept for 2026-11-17"}
    assert body["daylog-day-bad"] == body["daylog-day-bad-date"] == {"error": "use a date like 2026-10-20"}


# rust-29e: the tutor views and the explanation flag the native front answers itself (crates/web/src/tutor_views.rs).
TUTOR_CASES = {
    "mistakes-empty": 200,
    "mistakes-stored": 200,
    "goals-empty": 200,
    "goals-stored": 200,
    "goals-undated-custom": 200,
    "goals-legacy-promotion": 200,
    "goals-interview-no-company": 200,
    "exercises-catalog": 200,
    "library-list": 200,
    "library-page-public": 200,
    "library-page-private": 200,
    "library-page-notion": 200,
    "library-page-missing": 404,
    "teach-improvements-empty": 200,
    "teach-improvements-stored": 200,
    "cards-public": 200,
    "cards-stored": 200,
    "explanations-flag-ok": 200,
    "explanations-flag-private-no-note": 200,
    "explanations-flag-unknown": 404,
    "cards-review-new": 200,
    "cards-review-leech": 200,
    "cards-review-bad-rating": 400,
    "cards-review-bad-seconds": 400,
    "cards-review-unknown": 404,
    "cards-review-suspended": 400,
    "cards-review-negative-base": 200,
}


def test_tutor_views_answer_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """rust-29e: each tutor view, the explanation flag and the card review answer and write like Python, with no Python on hand."""
    assert set(TUTOR_CASES) <= NATIVE
    env = synthetic_env(tmp_path)
    expected = recorded_answers(env)
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    for case, status in TUTOR_CASES.items():
        assert expected[case] == digest(actual[case], tmp_path), case
        assert json.loads(actual[case])["status"] == status, case
    body = {case: json.loads(actual[case])["body"] for case in TUTOR_CASES}
    assert body["mistakes-empty"] == {"total": 0, "repeat_rate": None, "top": [], "recent": []}
    assert body["mistakes-stored"]["top"] == [["two pointers: off-by-one", 3], ["trees: null-check", 1]]
    assert body["mistakes-stored"]["repeat_rate"] == 0.5
    goals = body["goals-stored"]
    assert (goals["upcoming"]["id"], goals["days_left"], goals["focus"]["patterns"], goals["focus"]["card_topics"]) == ("learn-graphs", 11, ["graphs"], ["caching"])
    assert body["goals-legacy-promotion"]["days_left"] == 0
    assert body["goals-interview-no-company"]["focus"]["why"] == "the interview loop"
    rows = {row["id"]: row for row in body["exercises-catalog"]["exercises"]}
    kept = ("attempts", "solved", "best", "best_seconds", "synced")
    assert {k: rows["contains-duplicate"][k] for k in kept} == {"attempts": 3, "solved": True, "best": 1.0, "best_seconds": 200, "synced": True}
    assert rows["valid-anagram"]["synced"] is True and rows["valid-anagram"]["attempts"] == 0
    assert body["library-page-notion"]["markdown"] == "# Synthetic notes\n\nA made-up page.\n"
    assert body["library-page-missing"] == {"error": "no such library page"}
    signals = [row["signal"] for row in body["teach-improvements-stored"]["improvements"]]
    assert signals == ["slow-step", "stuck-exercise", "repeat-mistake", "skipped", "low-confirm", "card-leech", "written", "written"]
    stats = body["cards-stored"]["stats"]
    assert (stats["reviewed_today"], stats["streak_days"], stats["suspended"], stats["new_per_day"]) == (1, 2, ["mine-ccc"], 3)
    assert [row["mode"] for row in body["cards-stored"]["queue"]] == ["review", "new", "new"]
    assert body["explanations-flag-ok"]["flag"] == {"note": "the example is wrong", "at": "2026-11-20T10:00:00+00:00"}
    flags = json.loads(json.loads(actual["explanations-flag-ok"])["files"]["tutor/explanation-flags.json"])
    assert set(flags) == {"kb-older", "kb-b34d21ae5816"}
    assert body["explanations-flag-private-no-note"]["flag"]["note"] == "unclear or wrong"
    assert body["explanations-flag-unknown"] == {"error": "unknown explanation no-such-card"}
    assert (body["cards-review-new"]["review"]["first"], body["cards-review-new"]["review"]["seconds"]) == (True, 12)
    assert (body["cards-review-leech"]["review"]["lapses"], body["cards-review-leech"]["review"]["leech"]) == (8, True)
    assert body["cards-review-bad-rating"] == {"error": "bad request: rating must be one of ['again', 'hard', 'good', 'easy'], not 'great'"}
    assert body["cards-review-unknown"] == {"error": "unknown card no-such-card"}
    assert (body["cards-review-negative-base"]["review"]["lapses"], body["cards-review-negative-base"]["review"]["leech"]) == (3, True)


# The voice drill routes the native front answers itself (crates/web/src/drill_views.rs, #1280).
DRILL_CASES = {
    "drill-new": 200,
    "drill-review": 200,
    "drill-staff": 200,
    "drill-voice-typed": 200,
    "drill-voice-no-answer": 400,
    "drill-voice-unknown-item": 404,
    "drill-voice-bad-audio-no-engine": 400,
    "drill-voice-met-not-a-list": 400,
    "drill-voice-bad-seconds": 400,
    "drill-voice-bad-source": 400,
    "drill-voice-unknown-criterion": 400,
    "drill-voice-confirm": 200,
    "drill-voice-bad-transcript": 400,
    "drill-voice-confirm-unknown-item": 404,
    "drill-corporate": 403,
    "drill-staff-tab": 200,
}


def test_drill_routes_answer_and_record_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """#1280: the drill view and the voice grade answer, write and log like Python, with no Python on hand."""
    assert set(DRILL_CASES) <= NATIVE
    env = {**synthetic_env(tmp_path), "CAREERBREW_EVENTS": "on"}
    expected = by_case(run([sys.executable, "-I", "-B", str(ORACLE), "--all"], env))
    (tmp_path / "data" / "logs" / "events.jsonl").unlink()
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    for case, status in DRILL_CASES.items():
        assert expected[case] == actual[case], case
        assert json.loads(actual[case])["status"] == status, case
    body = {case: json.loads(actual[case])["body"] for case in DRILL_CASES}
    assert (body["drill-new"]["item"]["mode"], body["drill-review"]["item"]["mode"], body["drill-new"]["stt"]) == ("learn", "review", False)
    assert body["drill-voice-typed"]["recorded"] is False and body["drill-voice-typed"]["met"]
    assert body["drill-voice-confirm"]["row"]["graded_by"] == "voice-typed"
    assert body["drill-voice-bad-transcript"]["error"].startswith("bad request: 'utf-8' codec can't decode byte 0xff")
    assert body["drill-staff-tab"] == body["drill-staff"]


def test_drill_answers_send_a_planted_term_as_python_does(candidate: Path, tmp_path: Path) -> None:
    """#1280: Python does not redact the drill routes, so the native bytes are Python's, a private term included."""
    env = synthetic_env(tmp_path)
    _standup_setup(tmp_path, env, "drill-new")
    (tmp_path / "data" / "sensitive-terms.txt").write_text("sorted\npointers\n")
    typed = {"item": "arrays-two-pointers-1", "text": "I assume the array is sorted. Two pointers beat brute force."}
    for method, path, body, call in (
        ("GET", "/api/drill", "", "server.drill_view()"),
        ("POST", "/api/drill/voice", json.dumps(typed), f"server._drill_voice({typed!r})"),
    ):
        python = run([sys.executable, "-B", "-c", f"from careerbrew import server; print(server._encode({call}).decode())"], env)
        status, native = _native_answer(candidate, env, {"method": method, "path": path, "body": body}, "/nonexistent")
        assert (status, native) == (200, python.rstrip("\n")), path
        assert "sorted" in native, path


STANDUP_CASES = ("standup-empty", "standup-rows", "standup-notes", "standup-proofs", "standup-old-notes", "standup-cleared", "standup-new-york", "standup-kolkata", "standup-bad-query")


def test_the_standup_view_answers_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """#1280: `GET /api/standup` builds the same report natively, and the row review reads the saved rows."""
    env = synthetic_env(tmp_path)
    expected = by_case(run([sys.executable, "-I", "-B", str(ORACLE), "--all"], env))
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    for case in (*STANDUP_CASES, "feed-health-row-review"):
        assert expected[case] == actual[case], case
        assert json.loads(actual[case])["status"] == 200, case
    body = {case: json.loads(actual[case])["body"] for case in STANDUP_CASES}
    assert [r["title"] for r in body["standup-rows"]["rows"]] == ["Faster search", "Billing cleanup"]
    assert [g["label"] for g in body["standup-rows"]["groups"]] == ["Reviews", "Upkeep", "Other work"]
    assert body["standup-notes"]["counts"]["talked"] == 1 and body["standup-notes"]["counts"]["extra"] == 2
    assert (body["standup-proofs"]["counts"]["passed"], body["standup-proofs"]["counts"]["failed"]) == (2, 2)
    assert "failed" not in body["standup-proofs"] and body["standup-cleared"]["cleared"] is True
    assert body["standup-rows"]["feed_health"]["row_review"]["status"] == "current"
    new_york, kolkata = (json.loads(actual[c])["body"] for c in ("standup-new-york", "standup-kolkata"))
    assert (new_york["window"]["tz"], new_york["counts"]["talked"]) == ("America/New_York", 1)
    assert (kolkata["window"]["tz"], kolkata["counts"]["passed"], kolkata["counts"]["failed"]) == ("Asia/Kolkata", 2, 2)


def _standup_setup(root: Path, env: dict[str, str], case_id: str, plugin: Path | None = None) -> None:
    """Write one standup case into the data home, as the parity harness does, and add a company plugin if given."""
    code = (
        "import importlib.util, sys; from pathlib import Path\n"
        "spec = importlib.util.spec_from_file_location('o', sys.argv[1]); o = importlib.util.module_from_spec(spec); spec.loader.exec_module(o)\n"
        "root = Path(sys.argv[2]); o.seed(root)\n"
        "o.apply_setup(root, next(c for c in o.fixture()['cases'] if c['id'] == sys.argv[3]).get('setup'))\n"
        "if sys.argv[4]:\n"
        "    from careerbrew import plugins; plugins.add(sys.argv[4])\n"
    )
    run([sys.executable, "-B", "-c", code, str(ORACLE), str(root / "data"), case_id, str(plugin or "")], env)


def _standup_python(env: dict[str, str]) -> Any:
    code = "from careerbrew import server; print(server._encode(server.standup_view()).decode())"
    return json.loads(run([sys.executable, "-B", "-c", code], env), object_pairs_hook=list)


def _standup_native(candidate: Path, env: dict[str, str], python: str = sys.executable) -> tuple[int, str]:
    return _native_answer(candidate, env, {"method": "GET", "path": "/api/standup"}, python)


def _native_answer(candidate: Path, env: dict[str, str], request: dict[str, str], python: str) -> tuple[int, str]:
    """The status and raw body of one request to a native server."""
    oracle = _oracle_module()
    token = "synthetic-standup-token"
    port = oracle._free_port()
    env = env | {"CAREERBREW_SERVE_TOKEN": token}
    with subprocess.Popen([str(candidate), "serve", "--port", str(port), "--python", python], cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True) as proc:  # noqa: S603
        try:
            assert proc.stdout and select.select([proc.stdout], [], [], 30)[0], "the native server printed nothing in 30 s"
            assert b"(native)" in proc.stdout.readline()
            if python != "/nonexistent":
                oracle._wait(port, token, proc)  # the front is up; a forwarded request waits for its Python child
            case = {**request, "headers": [["Host", "127.0.0.1:{port}"], ["X-Careerbrew-Token", "{token}"]]}
            raw = oracle.send_raw(port, oracle.request_bytes(case, port, token))
        finally:
            os.killpg(proc.pid, signal.SIGTERM)  # the front and the Python child it started
            proc.communicate(timeout=10)
    head, _, body = raw.partition(b"\r\n\r\n")
    return int(head.split()[1]), body.decode()


@pytest.mark.parametrize("case_id", ["standup-notes", "standup-proofs"])
def test_the_standup_view_keeps_the_key_order_and_text_of_python(candidate: Path, tmp_path: Path, case_id: str) -> None:
    """#1280: the raw answers hold the same keys in the same order, and a private term shows as Python shows it."""
    env = synthetic_env(tmp_path)
    _standup_setup(tmp_path, env, case_id)
    (tmp_path / "data" / "sensitive-terms.txt").write_text("search\n")
    status, body = _standup_native(candidate, env, "/nonexistent")
    assert status == 200
    assert json.loads(body, object_pairs_hook=list) == _standup_python(env)
    assert "Faster search" in body


def test_the_standup_view_with_a_company_plugin_shows_a_private_term_like_python(candidate: Path, tmp_path: Path) -> None:
    """#1280, #1831: Rust answers a home with a plugin lock itself, and the answer is Python's."""
    env = synthetic_env(tmp_path)
    plugin = tmp_path / "demo-plugin"
    plugin.mkdir()
    (plugin / "careerbrew-plugin.yaml").write_text("name: demo-co\nversion: 1.0.0\nprovides: {}\nsensitive_terms: terms.txt\n")
    (plugin / "terms.txt").write_text("billing\n")
    _standup_setup(tmp_path, env, "standup-rows", plugin)
    status, body = _standup_native(candidate, env, "/nonexistent")
    assert status == 200, "Rust answers a home with a company plugin"
    assert json.loads(body, object_pairs_hook=list) == _standup_python(env)
    assert "Billing cleanup" in body


@pytest.mark.parametrize(
    ("now", "zone", "updated"),
    [
        ("2026-11-20T10:00:00.123456+00:00", "UTC", "updated 02:00"),
        ("2026-11-20T10:00:00.000000+00:00", "UTC", "updated 02:00"),
        # 02:30 UTC on 11-20 is 21:30 on 11-19 in New York.
        ("2026-11-20T02:30:00+00:00", "America/New_York", "updated 21:00"),
    ],
)
def test_the_standup_view_sends_the_bytes_python_sends(candidate: Path, tmp_path: Path, now: str, zone: str, updated: str) -> None:
    """#1280: the raw body, with a fraction in the clock, an action at the window's end and a local date."""
    env = synthetic_env(tmp_path) | {"CAREERBREW_NOW": now}
    _standup_setup(tmp_path, env, "standup-rows")
    code = (
        "import json, sys; from careerbrew import paths, store\n"
        "now, zone = sys.argv[1], sys.argv[2]\n"
        "store.write_yaml(paths.data_root() / 'settings.yaml', {'timezone': zone})\n"
        "path = paths.data_root() / 'work' / 'standup.json'\n"
        "data = json.loads(store.read_text(path)); data['saved_at'] = '2026-11-20T02:00:00+00:00'\n"
        "store.write_text(path, json.dumps(data))\n"
        "row = {'id': 'at-the-end', 'kind': 'commit', 'title': 'SRCH-12 rank results', 'at': now, 'url': '', 'repo': 'acme/search'}\n"
        "store.write_text(paths.data_root() / 'work' / 'evidence.jsonl', json.dumps(row) + chr(10))\n"
    )
    run([sys.executable, "-B", "-c", code, now, zone], env)
    status, body = _standup_native(candidate, env, "/nonexistent")
    assert status == 200
    python = "import sys; from careerbrew import server; sys.stdout.write(server._encode(server.standup_view()).decode())"
    assert body == run([sys.executable, "-B", "-c", python], env)
    answer = json.loads(body)
    assert answer["updated"] == updated
    assert "SRCH-12 rank results" in body, "an action at the end of the window counts"


def test_a_clock_change_on_the_start_day_reads_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """#1280: America/New_York leaves daylight time on 2026-11-01, the start day here."""
    env = synthetic_env(tmp_path) | {"CAREERBREW_NOW": "2026-11-02T18:00:00+00:00", "CAREERBREW_EVENTS": "on"}
    _standup_setup(tmp_path, env, "standup-rows")
    data = tmp_path / "data"
    run([sys.executable, "-B", "-c", "from careerbrew import store, paths; store.write_yaml(paths.data_root() / 'settings.yaml', {'timezone': 'America/New_York', 'standup_days': [6]})"], env)

    def files() -> dict[str, bytes]:
        return {str(p.relative_to(data)): p.read_bytes() for p in (data / "work").rglob("*") if p.is_file()}

    before = files()
    status, body = _standup_native(candidate, env, "/nonexistent")
    assert status == 200
    assert files() == before
    assert json.loads(body, object_pairs_hook=list) == _standup_python(env)


TEACH_CASES = ("teach-no-goal", "teach-interview-sourced-loop", "teach-interview-unknown-company", "teach-approval-waits", "teach-exercise", "teach-done-new-york")


def test_the_teach_view_answers_like_python_with_no_python_at_all(candidate: Path, tmp_path: Path) -> None:
    """#1280: `GET /api/teach` takes the same step natively, with the interview loop from the knowledge files."""
    env = synthetic_env(tmp_path)
    expected = by_case(run([sys.executable, "-I", "-B", str(ORACLE), "--all"], env))
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    for case in TEACH_CASES:
        assert expected[case] == actual[case], case
        assert json.loads(actual[case])["status"] == 200, case
    body = {case: json.loads(actual[case])["body"] for case in TEACH_CASES}
    kinds = {case: body[case]["step"]["kind"] for case in TEACH_CASES}
    assert kinds["teach-no-goal"] == "goal"
    assert kinds["teach-approval-waits"] == "approve"
    assert kinds["teach-exercise"] == "exercise"
    assert (kinds["teach-done-new-york"], body["teach-done-new-york"]["summary"]["steps"]) == ("done", 1)


def _teach_setup(env: dict[str, str], case_id: str) -> None:
    """Write one case's files into the data home, as the parity harness does."""
    code = (
        "import importlib.util, sys; from pathlib import Path\n"
        "spec = importlib.util.spec_from_file_location('o', sys.argv[1]); o = importlib.util.module_from_spec(spec); spec.loader.exec_module(o)\n"
        "root = Path(sys.argv[2]); o.seed(root)\n"
        "o.apply_setup(root, next(c for c in o.fixture()['cases'] if c['id'] == sys.argv[3]).get('setup'))\n"
    )
    run([sys.executable, "-B", "-c", code, str(ORACLE), env["CAREERBREW_HOME"], case_id], env)


def _teach_native(candidate: Path, env: dict[str, str], status: bool = False, sent: str | None = None, path: str = "/api/teach/complete", view: str = "/api/teach") -> str:
    """A native server with no Python to forward to: the raw body (or status) of the teach view, or of a POST of `sent` to `path`."""
    oracle = _oracle_module()
    token = "synthetic-teach-token"
    port = oracle._free_port()
    env = env | {"CAREERBREW_SERVE_TOKEN": token}
    with subprocess.Popen([str(candidate), "serve", "--port", str(port), "--python", "/nonexistent"], cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:  # noqa: S603
        try:
            assert proc.stdout and select.select([proc.stdout], [], [], 30)[0], "the native server printed nothing in 30 s"
            assert b"(native)" in proc.stdout.readline()
            case = {"method": "GET", "path": view, "headers": [["Host", "127.0.0.1:{port}"], ["X-Careerbrew-Token", "{token}"]]}
            if sent is not None:
                case = {**case, "method": "POST", "path": path, "body": sent}
            raw = oracle.send_raw(port, oracle.request_bytes(case, port, token))
        finally:
            proc.terminate()
            sys.stderr.write(proc.communicate(timeout=10)[1].decode(errors="replace"))
    head, _, body = raw.partition(b"\r\n\r\n")
    if status:
        return head.split()[1].decode()
    assert head.split()[1] == b"200", raw[:300]
    return body.decode()


def test_the_teach_view_keeps_the_key_order_of_python(candidate: Path, tmp_path: Path) -> None:
    """#1280: the raw answer lists the step's keys as Python builds them."""
    env = synthetic_env(tmp_path)
    _teach_setup(env, "teach-exercise")
    raw = _teach_native(candidate, env)
    code = "from careerbrew import server; print(server._encode(server.teach_view()).decode())"
    python, native = (dict(json.loads(text, object_pairs_hook=list)) for text in (run([sys.executable, "-B", "-c", code], env), raw))
    assert [k for k, _ in native["step"]] == [k for k, _ in python["step"]]
    assert [k for k, _ in native["summary"]] == [k for k, _ in python["summary"]]
    assert [k for k, _ in dict(native["step"])["exercise"]] == [k for k, _ in dict(python["step"])["exercise"]]
    assert list(native) == list(python)


def _teach_files(env: dict[str, str], files: dict[str, str]) -> None:
    """Write these data files through the store, over the seeded home."""
    code = "import json, sys; from careerbrew import paths, store\nfor name, text in json.loads(sys.argv[1]).items():\n    path = paths.data_root() / name; path.parent.mkdir(parents=True, exist_ok=True); store.write_text(path, text)\n"
    run([sys.executable, "-B", "-c", code, json.dumps(files)], env)


_TEACH_GOAL = "queue:\n- id: loop\n  kind: interview\n  title: Practice the loop\n  date: '2026-11-30'\n  company: {company}\n  topics: []\n  minutes_per_day: 30\n"
_TEACH_RECORDS = {
    "approve": {"approvals.json": json.dumps([{"id": "ap1", "title": "Send the draft", "detail": "", "by": "agent", "at": "2026-11-20T08:00:00+00:00", "status": "pending", "note": ""}])},
    "card": {
        "tutor/decks/mine.yaml": "cards:\n- id: c1\n  question: Why add jitter?\n  answer: Spread out.\n  topic: systems\n  weight: 1.0e-05\n  scale: 1.0e+16\n  source: {title: Notes, at: today}\n",
        "tutor/card-state.json": json.dumps({"c1": {"card_id": 1, "state": 2, "step": None, "stability": 12.0, "difficulty": 5.0, "due": "2026-11-20T09:00:00+00:00", "last_review": "2026-11-08T09:00:00+00:00"}}),
    },
    "resume": {
        "jobs/strategy.json": json.dumps({"tiers": {"practice": [{"posting_id": "100", "company": "Example Widgets", "role": "Engineer", "url": "https://jobs.example.com/100", "fit": 1e-05}]}}),
    },
}


@pytest.mark.parametrize("kind", sorted(_TEACH_RECORDS))
def test_the_teach_view_sends_the_bytes_python_sends(candidate: Path, tmp_path: Path, kind: str) -> None:
    """#1280: a stored record keeps its key order, and a float keeps Python's text."""
    env = synthetic_env(tmp_path)
    if kind == "resume":  # nothing to study, so the next step is the chosen job
        for name in ("exercises", "public"):
            (tmp_path / name).mkdir()
        env |= {"CAREERBREW_EXERCISES": str(tmp_path / "exercises"), "CAREERBREW_PUBLIC_CARDS": str(tmp_path / "public")}
    _teach_setup(env, "teach-no-goal")
    _teach_files(env, {"goals.yaml": _TEACH_GOAL.format(company="null"), **_TEACH_RECORDS[kind]})
    code = "import sys; from careerbrew import server; sys.stdout.write(server._encode(server.teach_view()).decode())"
    python, native = (re.sub(r'"started": "[^"]*"', '"started": "<started>"', body) for body in (run([sys.executable, "-B", "-c", code], env), _teach_native(candidate, env)))
    assert json.loads(python)["step"]["kind"] == kind
    assert native == python


@pytest.mark.parametrize("company", ["'  '", "7"])
def test_a_goal_with_no_company_name_goes_to_python(candidate: Path, tmp_path: Path, company: str) -> None:
    """#1280: Python fails on a blank or numeric company, so Rust does not answer for it."""
    env = synthetic_env(tmp_path)
    _teach_setup(env, "teach-no-goal")
    _teach_files(env, {"goals.yaml": _TEACH_GOAL.format(company=company)})
    assert _teach_native(candidate, env, status=True) != "200"


@pytest.mark.parametrize(
    ("name", "text"),
    [("interview/steps.yaml", "steps: [unclosed\n"), ("interview/steps.yaml", "steps:\n  recruiter-screen: not a map\n"), ("companies/gitlab.yaml", "id: gitlab\nname: GitLab\nloop:\n- not a map\n")],
)
def test_step_data_rust_does_not_read_goes_to_python(candidate: Path, tmp_path: Path, name: str, text: str) -> None:
    """#1280: the knowledge files of a copied checkout, one of them broken."""
    repo = tmp_path / "repo"
    shutil.copytree(ROOT / "knowledge", repo / "knowledge")
    env = synthetic_env(tmp_path) | {"CAREERBREW_NATIVE_REPO": str(repo)}
    _teach_setup(env, "teach-no-goal")
    _teach_files(env, {"goals.yaml": _TEACH_GOAL.format(company="gitlab")})
    assert _teach_native(candidate, env, status=True) == "200"
    (repo / "knowledge" / name).write_text(text)
    assert _teach_native(candidate, env, status=True) != "200"


_DECIDED = json.dumps([{"id": "ap1", "title": "Send the draft", "detail": "", "by": "agent", "at": "2026-11-20T08:00:00+00:00", "status": "approved", "note": "", "decided_at": "2026-11-20T09:00:00+00:00"}])
_REFUSED = {
    "drill-blank": ({"kind": "drill", "drill": {"id": "any", "criteria": []}}, {"answer": "   ", "met": []}, {}),
    "approve-decided": ({"kind": "approve", "approval": {"id": "ap1"}}, {"decision": "approved"}, {"approvals.json": _DECIDED}),
}


@pytest.mark.parametrize("name", sorted(_REFUSED))
def test_teach_complete_refuses_as_python_does_and_writes_nothing(candidate: Path, tmp_path: Path, name: str) -> None:
    """#1836: a blank drill answer and an approval decided in another tab never reach Python."""
    step, result, files = _REFUSED[name]
    body = json.dumps({"step": step, "result": result})
    env = synthetic_env(tmp_path)
    _teach_setup(env, "teach-no-goal")
    _teach_files(env, files)
    before = _done_files(env)
    code = "import json, sys; from careerbrew import server\ntry:\n    server.post('/api/teach/complete', json.loads(sys.argv[1]))\nexcept ValueError:\n    print('refused')"
    assert run([sys.executable, "-B", "-c", code, body], env).strip() == "refused"
    assert _teach_native(candidate, env, status=True, sent=body) == "400"
    assert _done_files(env) == before


@pytest.mark.parametrize("case", ["goals-grow", "goals-interview-known-company", "goals-interview-unknown-company"])
def test_grow_and_company_goals_are_served_with_no_python(candidate: Path, tmp_path: Path, case: str) -> None:
    """#1836: the forwarded-routes test compares these answers with Python; this one shows that no Python gives them."""
    env = synthetic_env(tmp_path)
    _teach_setup(env, case)
    assert _teach_native(candidate, env, status=True, view="/api/goals") == "200"


_DONE_FILES = ("approvals.json", "teach/steps.jsonl", "teach/state.json", "teach/explanations.jsonl", "tutor/decks/mine.yaml", "tutor/decks/mistakes.yaml", "tutor/mistakes.jsonl", "tutor/exercise-attempts.jsonl", "jobs/applications.jsonl")
_DUPLICATE = "def contains_duplicate(nums):\n    return {answer}\n"
_EXERCISE = {"kind": "exercise", "exercise": {"id": "contains-duplicate", "hints": []}}
_FAILED_TWICE = {"tutor/exercise-attempts.jsonl": "".join(json.dumps({"exercise": "contains-duplicate", "at": f"2026-11-19T0{hour}:00:00+00:00", "correct": False, "score": 0.0, "seconds": 60}) + "\n" for hour in (7, 8))}
_DONE = {
    "card": ({"kind": "card", "card": {"id": "c1"}}, {"rating": "good"}, _TEACH_RECORDS["card"]),
    "validate-drop": ({"kind": "validate", "card": {"id": "c1"}}, {"decision": "drop"}, _TEACH_RECORDS["card"]),
    "validate-fix": ({"kind": "validate", "card": {"id": "c1"}}, {"decision": "fix", "answer": "Spread the load."}, _TEACH_RECORDS["card"]),
    "resume-skip": ({"kind": "resume", "tier": "practice", "job": {"company": "Example Widgets", "posting_id": "100"}}, {"sent": False}, _TEACH_RECORDS["resume"]),
    "goal": ({"kind": "goal"}, {}, {}),
    "done": ({"kind": "done"}, {}, {}),
    "lesson-separators": ({"kind": "lesson", "pattern": "hashing"}, {"confirmed": True, "explanation": "one\x1ctwo\x1f three"}, {}),
    "exercise-raises": (_EXERCISE, {"code": "def contains_duplicate(nums):\n    raise RuntimeError('no')\n"}, {}),
    "exercise-third-fail": (_EXERCISE, {"code": _DUPLICATE.format(answer="False")}, _FAILED_TWICE),
    "mistake": ({"kind": "mistake", "mistake": {"at": "2026-11-19T08:00:00+00:00", "tip": "Check the empty list."}}, {}, {}),
    "lesson": ({"kind": "lesson", "pattern": "hashing"}, {"confirmed": True, "explanation": "  A set   answers membership fast.  "}, {}),
    "lesson-not-yet": ({"kind": "lesson", "pattern": "hashing"}, {"confirmed": False}, {}),
    "approve": ({"kind": "approve", "approval": {"id": "ap1"}}, {"decision": "approved", "note": " Go. "}, _TEACH_RECORDS["approve"]),
    "validate": ({"kind": "validate", "card": {"id": "c1", "mode": "new"}}, {"decision": "keep"}, _TEACH_RECORDS["card"]),
    "resume": ({"kind": "resume", "tier": "practice", "job": {"company": "Example Widgets", "posting_id": "100"}}, {"sent": True}, _TEACH_RECORDS["resume"]),
    "exercise-fail": (_EXERCISE, {"code": _DUPLICATE.format(answer="False")}, {}),
    "exercise-pass": (_EXERCISE, {"code": _DUPLICATE.format(answer="len(set(nums)) != len(nums)")}, {}),
}


def _done_files(env: dict[str, str]) -> str:
    code = "import json, sys; from careerbrew import paths, store\nroot = paths.data_root()\nprint(json.dumps({n: store.read_text(root / n) for n in sys.argv[1:] if (root / n).exists()}, sort_keys=True))"
    return run([sys.executable, "-B", "-c", code, *_DONE_FILES], env)


def _done_events(env: dict[str, str], web: bool) -> list[dict[str, object]]:
    """The event rows without their clock fields: the `web.*` rows, or the others."""
    log = Path(env["CAREERBREW_HOME"]) / "logs" / "events.jsonl"
    rows = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
    return [{key: value for key, value in row.items() if key not in ("ts", "ms")} for row in rows if row["event"].startswith("web.") == web]


@pytest.mark.parametrize("name", sorted(_DONE))
def test_teach_complete_answers_and_writes_as_python_does(candidate: Path, tmp_path: Path, name: str) -> None:
    """#1280: one step finished in two equal homes, one by Python and one by Rust."""
    step, result, files = _DONE[name]
    body = json.dumps({"step": step, "result": result})
    answer = "import json, sys; from careerbrew import server; sys.stdout.write(server._encode(server.post('/api/teach/complete', json.loads(sys.argv[1]))).decode())"
    homes = [synthetic_env(tmp_path / side) for side in ("python", "rust")]
    for env in homes:
        _teach_setup(env, "teach-no-goal")
        _teach_files(env, {"goals.yaml": _TEACH_GOAL.format(company="null"), **files})
        env["CAREERBREW_EVENTS"] = "on"
        (Path(env["CAREERBREW_HOME"]) / "logs" / "events.jsonl").unlink(missing_ok=True)
    raw = (run([sys.executable, "-B", "-c", answer, body], homes[0]), _teach_native(candidate, homes[1], sent=body))
    # The step timer runs on the wall clock, and a test run takes its own time.
    python, native = (re.sub(r'"(ms|slope)": -?[0-9][0-9.e+-]*', r'"\1": 0', re.sub(r'"started": "[^"]*"', '"started": "<started>"', text)) for text in raw)
    assert native == python
    assert _done_files(homes[1]) == _done_files(homes[0])
    # `server.post` is below the handler that writes the `web.*` rows.
    assert _done_events(homes[1], web=False) == _done_events(homes[0], web=False)
    assert [row["status"] for row in _done_events(homes[1], web=True)] == ["ok"]


@pytest.mark.parametrize(
    "body",
    [
        {"step": {"kind": "approve", "approval": {"id": "nobody"}}, "result": {"decision": "approved"}},
        {"step": {"kind": "card", "card": {"id": "nobody"}}, "result": {"rating": "good"}},
        {"step": {"kind": "lesson", "pattern": "hashing"}, "result": {"explanation": 7}},
        {"step": {"kind": "mistake", "mistake": {}}, "result": {}},
        {"step": {"kind": "mistake"}, "result": "text"},
        {"step": {"kind": "exercise", "exercise": {"id": "contains-duplicate", "hints": None}}, "result": {"code": ""}},
        {"step": {"kind": "goal", "started": "2026-11-20T08:00:60Z"}, "result": {}},
        {"step": {"kind": "goal", "started": "2026-11-20T08:00:00z"}, "result": {}},
    ],
)
def test_a_step_rust_is_not_sure_of_goes_to_python_unwritten(candidate: Path, tmp_path: Path, body: dict[str, object]) -> None:
    """#1280: the request is forwarded (here it fails: there is no Python) and nothing is written."""
    env = synthetic_env(tmp_path)
    _teach_setup(env, "teach-no-goal")
    before = _done_files(env)
    assert _teach_native(candidate, env, status=True, sent=json.dumps(body)) != "200"
    assert _done_files(env) == before


# A stand-in for the day watcher: it holds the watcher's lock and names each signal it gets.
_WATCHER = """
import fcntl, os, signal, sys, time
lock = open(sys.argv[1], "a+")
fcntl.flock(lock, fcntl.LOCK_EX)
if sys.argv[1].endswith("watch.lock"):  # a watcher also announces its pid (#1498)
    loop = open(sys.argv[1].replace("watch.lock", "watch.loop.lock"), "w")
    fcntl.flock(loop, fcntl.LOCK_EX)
    loop.write(str(os.getpid()))
    loop.flush()
def got(number, frame):
    print(signal.Signals(number).name, flush=True)
    if number == signal.SIGTERM:
        sys.exit(0)
for number in (signal.SIGUSR1, signal.SIGUSR2, signal.SIGTERM):
    signal.signal(number, got)
print("ready", flush=True)
while True:
    time.sleep(1)
"""


def _watch_state(env: dict[str, str], state: dict[str, object] | None = None) -> str:
    """Write `day/watch.json`, or return the stored text."""
    code = "import json, sys; from careerbrew import paths, store\npath = paths.data_root() / 'day' / 'watch.json'\nif len(sys.argv) > 1: store.write_json(path, json.loads(sys.argv[1]))\nelse: print(store.read_text(path))"
    return run([sys.executable, "-B", "-c", code, *([] if state is None else [json.dumps(state)])], env)


@pytest.mark.parametrize(
    ("action", "running", "signals"),
    [
        ("on", True, ["SIGUSR1"]),
        ("off", True, ["SIGTERM"]),
        ("off", False, []),
        ("pause", True, ["SIGUSR1"]),
        ("pause", False, []),
        ("resume", True, ["SIGUSR1"]),
        ("reload", True, ["SIGUSR2"]),
        ("reload", False, []),
    ],
)
def test_a_watch_control_answers_writes_and_signals_as_python_does(candidate: Path, tmp_path: Path, action: str, running: bool, signals: list[str]) -> None:
    """#1280: one control in two equal homes, one by Python and one by Rust."""
    answer = "import sys; from careerbrew import server; sys.stdout.write(server._encode(server.post(sys.argv[1], {})).decode())"
    seen = []
    for side in ("python", "rust"):
        env = synthetic_env(tmp_path / side)
        day = Path(env["CAREERBREW_HOME"]) / "day"
        day.mkdir(parents=True, exist_ok=True)
        watcher = subprocess.Popen([sys.executable, "-B", "-c", _WATCHER, str(day / "watch.lock")], stdout=subprocess.PIPE, text=True) if running else None  # noqa: S603
        # With a watcher, `watch.json` names another live process: only the loop file names the watcher (#1498).
        stranger = subprocess.Popen([sys.executable, "-B", "-c", _WATCHER, str(tmp_path / side / "other.lock")], stdout=subprocess.PIPE, text=True) if running else None  # noqa: S603
        try:
            if watcher and stranger:
                assert watcher.stdout and watcher.stdout.readline() == "ready\n"
                assert stranger.stdout and stranger.stdout.readline() == "ready\n"
            state: dict[str, object] = {"state": "paused", "reloads": 3, "cpu_history": [5], "last_cycle": {"rss_mb": 41.5, "added": 0}, "version": 2}
            # With no watcher the file still names a pid, as after a hard kill (#1498).
            _watch_state(env, state | {"pid": stranger.pid if stranger else 999_999_999})
            path = f"/api/watch/{action}"
            body = run([sys.executable, "-B", "-c", answer, path], env) if side == "python" else _teach_native(candidate, env, sent="{}", path=path)
            stored = _watch_state(env)
        finally:
            got = []
            if watcher:
                if action != "off":
                    time.sleep(0.5)  # the signal is on its way
                    watcher.kill()
                try:
                    got = watcher.communicate(timeout=10)[0].split()
                except subprocess.TimeoutExpired:  # no signal came: stop it, then let the assert say so
                    watcher.kill()
                    got = watcher.communicate()[0].split()
            if stranger:
                stranger.kill()
                assert stranger.communicate(timeout=10)[0].split() == [], side
        if stranger:
            stored = stored.replace(f'"pid": {stranger.pid}', '"pid": 0')
        seen.append((body, re.sub(r'"paused_at": "[^"]*"', '"paused_at": "<now>"', stored), got))
    assert seen[1] == seen[0]
    assert seen[1][2] == signals


def test_starting_a_stopped_watcher_uses_the_native_loop(candidate: Path, tmp_path: Path) -> None:
    env = synthetic_env(tmp_path) | {"CAREERBREW_NATIVE_PYTHON": "none"}
    day = Path(env["CAREERBREW_HOME"]) / "day"
    day.mkdir()
    _watch_state(env, {"state": "off", "version": 2})
    try:
        body = _teach_native(candidate, env, sent="{}", path="/api/watch/on")
        assert json.loads(body)["watcher"]["running"] is True
        pid = json.loads(_watch_state(env))["pid"]
        assert day.joinpath("watch.loop.lock").read_text() == str(pid)
    finally:
        if day.joinpath("watch.loop.lock").exists() and (pid := json.loads(_watch_state(env)).get("pid")):
            with suppress(ProcessLookupError):
                os.kill(pid, signal.SIGTERM)


def _day_folder(env: dict[str, str]) -> dict[str, bytes]:
    day = Path(env["CAREERBREW_HOME"]) / "day"
    return {p.name: p.read_bytes() for p in day.iterdir()} if day.exists() else {}


@pytest.mark.parametrize(
    ("state", "path"),
    [
        ('{"state": "on", "running": true, "version": 2}', "/api/watch/pause"),
        ('{"state": "on", "version": "2"}', "/api/watch/pause"),
        ('{"state": "on", "version": 2.0}', "/api/watch/pause"),
        ('{"state": "on", "pid": "7", "version": 2}', "/api/watch/off"),
        ('{"state": "on", "pid": -7, "version": 2}', "/api/watch/off"),
        ('{"state": ', "/api/watch/pause"),
        ('{"state": "on", "version": 2}', "/api/watch/bogus"),
        (None, "/api/watch/bogus"),
    ],
)
def test_a_watch_request_rust_does_not_serve_goes_to_python_unwritten(candidate: Path, tmp_path: Path, state: str | None, path: str) -> None:
    """#1280: the request is forwarded (here it fails: there is no Python) and the day folder is as it was."""
    env = synthetic_env(tmp_path)
    if state is not None:
        day = Path(env["CAREERBREW_HOME"]) / "day"
        day.mkdir(parents=True)
        (day / "watch.json").write_text(state, encoding="utf-8")
    before = _day_folder(env)
    assert _teach_native(candidate, env, status=True, sent="{}", path=path) == "502"
    assert _day_folder(env) == before
    assert state is not None or not (Path(env["CAREERBREW_HOME"]) / "day").exists()


@pytest.mark.parametrize("action", ["off", "pause", "resume", "reload"])
def test_a_pid_left_behind_gets_no_signal_from_either_side(candidate: Path, tmp_path: Path, action: str) -> None:
    """#1280: the state file names a live process that is not the watcher. Nobody holds the watcher lock."""
    answer = "import sys; from careerbrew import server; sys.stdout.write(server._encode(server.post(sys.argv[1], {})).decode())"
    for side in ("python", "rust"):
        env = synthetic_env(tmp_path / side)
        other = subprocess.Popen([sys.executable, "-B", "-c", _WATCHER, str(tmp_path / side / "other.lock")], stdout=subprocess.PIPE, text=True)  # noqa: S603
        try:
            assert other.stdout and other.stdout.readline() == "ready\n"
            _watch_state(env, {"state": "on", "pid": other.pid, "version": 2})
            path = f"/api/watch/{action}"
            if side == "python":
                run([sys.executable, "-B", "-c", answer, path], env)
            else:
                _teach_native(candidate, env, sent="{}", path=path)
            time.sleep(0.5)  # a signal would be here by now
        finally:
            other.kill()
            got = other.communicate(timeout=10)[0].split()
        assert got == [], side


def test_a_folder_as_the_loop_file_is_left_to_python_unwritten(candidate: Path, tmp_path: Path) -> None:
    """#1498: Python words the refusal, so Rust writes nothing (here the forward fails: there is no Python)."""
    env = synthetic_env(tmp_path)
    _watch_state(env, {"state": "on", "version": 2})
    (Path(env["CAREERBREW_HOME"]) / "day" / "watch.loop.lock").mkdir()
    before = _watch_state(env)
    for action in ("off", "pause", "resume", "reload"):
        assert _teach_native(candidate, env, status=True, sent="{}", path=f"/api/watch/{action}") == "502", action
    assert _watch_state(env) == before


def test_an_old_state_file_is_served_as_python_serves_it(candidate: Path, tmp_path: Path) -> None:
    """#1280: a version 1 file gains the new keys on the first write."""
    answer = "import sys; from careerbrew import server; sys.stdout.write(server._encode(server.post('/api/watch/resume', {})).decode())"
    seen = []
    for side in ("python", "rust"):
        env = synthetic_env(tmp_path / side)
        _watch_state(env, {"state": "paused"})
        body = run([sys.executable, "-B", "-c", answer], env) if side == "python" else _teach_native(candidate, env, sent="{}", path="/api/watch/resume")
        seen.append((body, _watch_state(env), sorted(_day_folder(env))))
    assert seen[1] == seen[0]


def test_the_native_view_routes_are_the_python_view_routes() -> None:
    """rust-28i: `server::VIEW_ROUTES` (which views write `web.view`) is `telemetry.VIEW_ROUTES`."""
    from careerbrew import telemetry

    source = (ROOT / "crates" / "web" / "src" / "server.rs").read_text()
    block = source.split("pub const VIEW_ROUTES: &[&str] = &[", 1)[1].split("];", 1)[0]
    names = [part.strip().strip('"') for part in block.split(",") if part.strip()]
    assert len(names) == len(set(names))
    assert set(names) == set(telemetry.VIEW_ROUTES)


# rust-25 (#301): request lines Python's `parse_request` refuses or reads oddly, and
# `/api/session/open` bodies `json.loads(bytes)` reads or refuses.
SIGN_IN_VIEWS = {
    "short-body-view": "week",
    "short-body-empty": "today",
    "session-open-no-body": "today",
    "session-open-nan-view": "nan",
    "session-open-infinity-view": "inf",
    "session-open-overflow-view": "inf",
    "session-open-escaped-view": "week",
    "session-open-last-view-wins": "month",
    "session-open-array": "today",
    "session-open-utf8-bom": "week",
    "session-open-surrogate-bytes": "today",
    "session-open-utf16": "week",
}
SIGN_IN_ERRORS = {
    "short-body-invalid": "Unterminated string starting at: line 1 column 10 (char 9)",
    "session-open-not-json": "Expecting value: line 1 column 1 (char 0)",
    "session-open-trailing-comma": "Expecting property name enclosed in double quotes: line 1 column 17 (char 16)",
    "session-open-extra-data": "Extra data: line 3 column 2 (char 18)",
    "session-open-bad-escape": "Invalid \\escape: line 1 column 12 (char 11)",
    "session-open-short-unicode-escape": "Invalid \\uXXXX escape: line 1 column 18 (char 17)",
    "session-open-control-char": "Invalid control character at: line 1 column 13 (char 12)",
    "session-open-unterminated": "Unterminated string starting at: line 1 column 10 (char 9)",
    "session-open-bad-utf8": "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte",
    "session-open-cut-utf8": "'utf-8' codec can't decode bytes in position 2-4: unexpected end of data",
    "session-open-utf16-odd": "'utf-16-le' codec can't decode byte 0x78 in position 32: truncated data",
    "session-open-utf32-out-of-range": "'utf-32-le' codec can't decode bytes in position 4-7: code point not in range(0x110000)",
}
LINE_PAGES = {
    "line-one-word": "Message: Bad request syntax ('GARBAGE').",
    "line-bad-version": "Message: Bad request version ('FOO/1.0').",
    "line-short-version": "Message: Bad request version ('HTTP/1').",
    "line-version-letters": "Message: Bad request version ('HTTP/1.x').",
    "line-version-latin1": "Message: Bad request version ('HTTP/1.é').",
    "line-version-control": "Message: Bad request version ('\\x01').",
    "line-version-html": "Message: Bad request version ('&lt;x&gt;&amp;').",
    "line-http2": "Message: Invalid HTTP version (2.0).",
    "line-http09-post": "Message: Bad HTTP/0.9 request type ('POST').",
}


def test_bad_request_lines_and_sign_in_bodies_answer_like_python(candidate: Path, tmp_path: Path) -> None:
    """#301: Python's request-line pages and sign-in body errors, with no Python handler behind the front."""
    cases = set(SIGN_IN_VIEWS) | set(SIGN_IN_ERRORS) | set(LINE_PAGES) | {"line-four-words", "line-http09-static", "line-http09-refused", "line-double-slash", "line-whitespace-1c"}
    assert cases <= NATIVE
    env = {**synthetic_env(tmp_path), "CAREERBREW_EVENTS": "on"}
    expected = recorded_answers(env)
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    assert sorted(case for case in cases if expected[case] != digest(actual[case], tmp_path)) == []
    answer = {case: json.loads(actual[case]) for case in cases}
    for case, view in SIGN_IN_VIEWS.items():
        assert answer[case]["status"] == 200, case
        assert answer[case]["opened"] == [f"http://127.0.0.1:<port>/#/{view}&token=<token>"], case
    for case, message in SIGN_IN_ERRORS.items():
        assert (answer[case]["status"], answer[case]["body"]) == (400, {"error": f"bad request: {message}"}), case
        assert "opened" not in answer[case], case
        assert answer[case]["events"] == [], case
    for case, message in LINE_PAGES.items():  # Python had read no version: the page alone, no head
        assert answer[case]["status"] == 0, case
        assert f"<p>{message}</p>" in answer[case]["body"]["text"], case
    assert (answer["line-four-words"]["status"], answer["line-four-words"]["reason"]) == (400, "Bad request syntax ('GET / x HTTP/1.0')")
    assert answer["line-http09-static"]["body"]["text"] == '<svg xmlns="http://www.w3.org/2000/svg"></svg>\n'
    assert answer["line-http09-refused"]["status"] == 0
    assert json.loads(answer["line-http09-refused"]["body"]["text"])["error"]
    assert answer["line-double-slash"]["status"] == answer["line-whitespace-1c"]["status"] == 200


# rust-25 (#972): header lines read as Python's email parser reads them. A line that
# is not a header hides every later one; `\r` alone ends a line; a folded value keeps its line end.
HEADERS_SEEN = {"header-cr-splits-lines", "header-envelope-from", "header-leading-continuation", "header-empty-name"}
HEADERS_HIDDEN = {"header-junk-line-first", "header-space-before-colon", "header-cr-blank-ends", "header-folded-token"}


def test_header_lines_answer_like_python(candidate: Path, tmp_path: Path) -> None:
    """#972: malformed and folded header lines, with no Python handler behind the front."""
    cases = HEADERS_SEEN | HEADERS_HIDDEN | {"header-folded-length", "header-folded-length-spaces"}
    assert cases <= NATIVE
    assert {"forward-header-folded", "forward-header-cr-split"} <= FORWARDED
    env = {**synthetic_env(tmp_path), "CAREERBREW_EVENTS": "on"}
    expected = recorded_answers(env)
    actual = by_case(run([str(candidate), "--all"], {**env, "CAREERBREW_NATIVE_PYTHON": "/nonexistent"}))
    assert sorted(case for case in cases if expected[case] != digest(actual[case], tmp_path)) == []
    answer = {case: json.loads(actual[case]) for case in cases}
    for case in HEADERS_SEEN:  # Python reads the Host and token lines: the view answers
        assert answer[case]["status"] == 200, case
    for case in HEADERS_HIDDEN:  # Python never reads a good Host and token pair: refused
        assert answer[case]["status"] in (401, 403), case
    folded = answer["header-folded-length"]
    assert (folded["status"], folded["body"]) == (400, {"error": "bad request: invalid literal for int() with base 10: '0\\r\\n 1'"})
    assert answer["header-folded-length-spaces"]["opened"] == ["http://127.0.0.1:<port>/#/today&token=<token>"]


_REVIEW_FILES = {
    "goals.yaml": "metrics:\n  score_separation:\n    success: 20\n    pivot: 5\n    question: Do the scores separate?\n",
    "jobs/strategy.json": json.dumps({"tiers": {"dream": [{"company": "gitlab"}], "target": [{"company": "Example Widgets"}]}}),
    "jobs/applications.jsonl": '{"company": "Example Shop", "tier": "practice", "stage": "screen", "at": "2026-11-01"}\n',
    "jobs/chosen.json": '{"1": "practice"}\n',
    "metrics.jsonl": '{"metric": "promo_coverage", "value": 0.5, "at": "2026-11-10T09:00:00+00:00"}\n{"metric": "promo_coverage", "value": 0.75, "at": "2026-11-19T09:00:00+00:00"}\n',
    "work/evidence.jsonl": '{"id": "e1", "at": "2026-11-18T09:00:00+00:00"}\n',
    # `glob("*.json")` reads a dot file too, and a time without a zone is UTC.
    "prep/gitlab.json": '{"runs": [{"at": "2026-11-19T09:00:00", "score": 0.5}]}\n',
    "prep/.hidden.json": '{"runs": [{"at": "2026-11-19T09:00:00+00:00", "score": 1.0}]}\n',
}
_CAREER_OPS = {
    "data/applications.md": "| # | Date | Company | Role | Score | Status | Report |\n|---|---|---|---|---|---|---|\n| 1 | 2026-11-02 | Acme | Engineer | 4/5 | Interview | [1](reports/1-acme.md) |\n",
    "data/status-log.tsv": "1\t2026-11-05\tApplied\tInterview\tmanual\t\n",
    "reports/1-acme.md": "# Evaluation: Acme Inc. — Engineer\n",
}
_CALIBRATE = "console.log(JSON.stringify({verdict: {kind: 'separates'}, bands: [{interviewRate: 10}, {interviewRate: 35.5}]}))\n"


def _review_home(root: Path) -> dict[str, str]:
    node = shutil.which("node")
    assert node, "node runs calibrate.mjs"
    env = synthetic_env(root)
    env |= {"PATH": f"{Path(node).parent}:/usr/bin:/bin", "CAREERBREW_EVENTS": "on", "CAREERBREW_CAREER_OPS_DIR": str(root / "career-ops")}
    (root / "career-ops").mkdir()
    (root / "career-ops" / "calibrate.mjs").write_text(_CALIBRATE)
    _teach_setup(env, "teach-no-goal")
    _teach_files(env, _REVIEW_FILES)
    for name, text in _CAREER_OPS.items():
        path = Path(env["CAREERBREW_HOME"]) / "career-ops" / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    return env


def _review_native(candidate: Path, env: dict[str, str]) -> tuple[str, str]:
    """The status and raw body of `GET /api/review` from a server with no Python to forward to."""
    oracle = _oracle_module()
    token = "synthetic-review-token"
    port = oracle._free_port()
    env = env | {"CAREERBREW_SERVE_TOKEN": token}
    with subprocess.Popen([str(candidate), "serve", "--port", str(port), "--python", "/nonexistent"], cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:  # noqa: S603
        try:
            assert proc.stdout and select.select([proc.stdout], [], [], 30)[0], "the native server printed nothing in 30 s"
            assert b"(native)" in proc.stdout.readline()
            case = {"method": "GET", "path": "/api/review", "headers": [["Host", "127.0.0.1:{port}"], ["X-Careerbrew-Token", "{token}"]]}
            raw = oracle.send_raw(port, oracle.request_bytes(case, port, token))
        finally:
            proc.terminate()
            proc.communicate(timeout=10)
    head, _, body = raw.partition(b"\r\n\r\n")
    return head.split()[1].decode(), body.decode()


def _review_rows(env: dict[str, str]) -> list[str]:
    code = "import sys; from careerbrew import paths, store; sys.stdout.write(store.read_text(paths.sub('review.jsonl')) or '')"
    return run([sys.executable, "-B", "-c", code], env).splitlines()


def test_the_review_view_answers_and_records_as_python_does(candidate: Path, tmp_path: Path) -> None:
    """#1280: the same bytes, `review.jsonl` row and `review.run` event, with career-ops and company loops."""
    env = _review_home(tmp_path)
    code = "import sys; from careerbrew import server; sys.stdout.write(server._encode(server.review()).decode())"
    python = run([sys.executable, "-B", "-c", code], env)
    events = _done_events(env, web=False)
    status, native = _review_native(candidate, env)
    assert (status, native) == ("200", python)
    values = {row["metric"]: row["value"] for row in json.loads(native)["metrics"]}
    assert (values["score_separation"], values["prep_score"]) == (25.5, 0.75)
    assert values["practice_pass_rate"] is not None and values["loops_sourced"] is not None
    first, second = _review_rows(env)
    assert first == second
    ran = [row for row in events if row["event"] == "review.run"]
    assert [row for row in _done_events(env, web=False) if row["event"] == "review.run"] == ran * 2


def test_a_review_with_a_gap_list_answers_as_python_does(candidate: Path, tmp_path: Path) -> None:
    """#1838: a saved gap list no longer goes to Python."""
    env = _review_home(tmp_path)
    _teach_files(env, {"tutor/gap-items.yaml": "items: []\n"})
    code = "import sys; from careerbrew import server; sys.stdout.write(server._encode(server.review()).decode())"
    python = run([sys.executable, "-B", "-c", code], env)
    assert _review_native(candidate, env) == ("200", python)
    first, second = _review_rows(env)
    assert first == second


def test_a_review_rust_cannot_measure_is_refused_with_nothing_written(candidate: Path, tmp_path: Path) -> None:
    """#1280: a metric value Rust does not read stops the view before the row."""
    env = _review_home(tmp_path)
    _teach_files(env, {"metrics.jsonl": '{"metric": "promo_coverage", "value": true, "at": "2026-11-19T09:00:00+00:00"}\n'})
    assert _review_native(candidate, env)[0] != "200"
    assert _review_rows(env) == []


# #1979: one request for each ported GET route of `ROUTES` in crates/web/src/server.rs.
TEAM_GETS = (
    "/api/checks",
    "/api/overview",
    "/api/today",
    "/api/week",
    "/api/daylog",
    "/api/daylog/2026-11-20",
    "/api/inbox",
    "/api/jobs",
    "/api/jobs/search",
    "/api/jobs/profession",
    "/api/interviews",
    "/api/interviews/example",
    "/api/work",
    "/api/work/projects",
    "/api/standup",
    "/api/priority",
    "/api/focus",
    "/api/focus/now",
    "/api/focus/today",
    "/api/focus/week",
    "/api/focus/month",
    "/api/focus/quarter",
    "/api/focus/year",
    "/api/focus/company",
    "/api/focus/tomorrow",
    "/api/focus/stale",
    "/api/promises",
    "/api/agents",
    "/api/feed/asks",
    "/api/feed/health",
    "/api/notifications",
    "/api/checklist",
    "/api/review",
    "/api/reports",
    "/api/reports/no-such-report",
    "/api/time-saved",
    "/api/config",
    "/api/actions",
    "/api/setup",
    "/api/cards",
    "/api/library",
    "/api/library/no-such-page",
    "/api/teach",
    "/api/teach/improvements",
    "/api/drill",
    "/api/goals",
    "/api/growth",
    "/api/mistakes",
    "/api/exercises",
    "/api/indie",
)


# Every value differs from the built-in one, so a reader that skips the team answers differently.
TEAM_DEFAULTS = {
    "work_start": "08:00",
    "work_end": "11:30",
    "work_wrap_minutes": 45,
    "feed_ask_overdue_hours": 2,
    "target_level": "staff",
    "ladder": "demo-eng",
    "pm_report_title": "Team update",
    "notify_min_priority": 2,
    "standup_time": "08:30",
    "standup_days": [0, 2, 4],
    "standup_minutes": 20,
    "standup_proof_minutes": 5,
    "standup_window": "since-last",
    "standup_me": ["sam"],
    "standup_tz": "Europe/Paris",
}


def _team_home(root: Path, extra: dict[str, str] | None = None) -> None:
    """A synthetic home whose plugin defaults and saved team change the views."""
    asks = [
        {"id": f"slack:{n}", "source": "slack", "kind": "dm", "at": "2026-11-19T09:00:00+00:00", "title": title, "actor": "sam", "to_me": True, "triage": "act", "personal": False}
        for n, title in ((1, "alpha task question"), (2, "beta question"))
    ]
    files = {
        ".plaintext": "",
        "settings.yaml": "selected_team: team-a\n",
        "plugins.lock.json": json.dumps({"plugins": {"demo": {"name": "demo", "version": "1", "origin": "plugin:demo", "exec_allowed": False}}}),
        "plugins/demo/careerbrew-plugin.yaml": f"name: demo\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {json.dumps(TEAM_DEFAULTS)}\n",
        "plugins/demo/teams.yaml": "team-a: {project_priority: ['beta', 'alpha'], work_days: [0, 1, 2, 3, 4, 5]}\n",
        # The built-in ladder with one competency renamed, so a view that skips the team `ladder` differs.
        "ladders/demo-eng.yaml": (ROOT / "knowledge/ladders/generic-swe.yaml").read_text().replace("id: generic-swe", "id: demo-eng").replace("- id: delivery", "- id: shipping"),
        "work/tasks.yaml": "tasks:\n- id: t001\n  status: open\n  title: alpha task\n- id: t002\n  status: open\n  title: beta fix\n",
        "work/feed/events.jsonl": "".join(f"{json.dumps(row)}\n" for row in asks),
    }
    for name, text in (files | (extra or {})).items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text)


def _mask_minute(answer: Any) -> Any:
    """`pm.updated_at` is when this side saved the PM update, so two sides differ across a minute (#2508)."""
    if isinstance(answer, dict):
        if isinstance(answer.get("pm"), dict) and answer["pm"].get("updated_at"):
            answer["pm"]["updated_at"] = "<saved>"
        for value in answer.values():
            _mask_minute(value)
    return answer


def test_the_saved_minute_is_masked_and_a_missing_one_still_differs() -> None:
    def view(updated_at: str) -> dict[str, Any]:
        return {"log": {"pm": {"updated_at": updated_at}}}

    assert view("10:59") != view("11:00")  # the two sides as run 51917049520 read them
    assert _mask_minute(view("10:59")) == _mask_minute(view("11:00"))
    assert _mask_minute(view("")) != _mask_minute(view("11:00"))


def _ask_team_home(candidate: Path, base: Path, requests: list[tuple[str, str, str]], extra: dict[str, str] | None = None, read: tuple[str, ...] = ()) -> tuple[dict[str, dict[str, tuple[int, Any]]], dict[str, dict[str, str]]]:
    """Send each request to a native front with no interpreter, then to Python, in one team home.

    Return the answers by path and side, and the `read` files each side left.
    """
    oracle = _oracle_module()
    env = synthetic_env(base)
    token = "synthetic-team-token"
    env |= {"CAREERBREW_SERVE_TOKEN": token, "CAREERBREW_ENCRYPT": "off"}
    data = Path(env["CAREERBREW_HOME"])
    # Outside the data root: the native day log refuses a file it does not know.
    dist = data.parent / "dist"
    dist.mkdir()
    (dist / "index.html").write_text("<!doctype html>")
    answers: dict[str, dict[str, tuple[int, Any]]] = {}
    left: dict[str, dict[str, str]] = {}
    commands = {
        "native": lambda port: [str(candidate), "serve", "--port", str(port), "--python", "/nonexistent", "--dist", str(dist)],
        "python": lambda port: [sys.executable, "-I", "-B", str(ORACLE), "--serve-python", str(port)],
    }
    # One server at a time, each on the same new home at the same path.
    for side, command in commands.items():
        shutil.rmtree(data)
        _team_home(data, extra)
        if side == "python":  # `--serve-python` serves the dist the oracle names, inside the home.
            shutil.copytree(dist, data / oracle.DIST)
        port = oracle._free_port()
        with subprocess.Popen(command(port), cwd=ROOT, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as proc:  # noqa: S603
            try:
                oracle._wait(port, token, proc)
                for method, path, sent in requests:
                    case = {"method": method, "path": path, "body": sent, "headers": [["Host", "127.0.0.1:{port}"], ["X-Careerbrew-Token", "{token}"]]}
                    head, _, body = oracle.send_raw(port, oracle.request_bytes(case, port, token)).partition(b"\r\n\r\n")
                    answer = json.loads(body)
                    if path == "/api/teach":  # the wall clock of the request, in both servers
                        answer.get("step", {}).pop("started", None)
                    answers.setdefault(path, {})[side] = (int(head.split()[1]), _mask_minute(answer))
            finally:
                proc.terminate()
        left[side] = {name: (data / name).read_text() if (data / name).exists() else "" for name in read}
    return answers, left


@pytest.fixture(scope="module")
def team_answers(candidate: Path, tmp_path_factory: pytest.TempPathFactory) -> dict[str, dict[str, tuple[int, Any]]]:
    return _ask_team_home(candidate, tmp_path_factory.mktemp("team"), [("GET", path, "") for path in TEAM_GETS])[0]


TEAM_POSTS = (
    ("POST", "/api/drill/voice", json.dumps({"item": "arrays-two-pointers-1", "confirm": True, "met": ["clarify", "approach", "correct", "complexity"], "source": "typed", "seconds": 90})),
    ("POST", "/api/notifications/n1/accept", "{}"),
)
TEAM_WRITES = ("tutor/readiness.jsonl", "goals.yaml", "day/plan-2026-11-20.json")


@pytest.fixture(scope="module")
def team_writes(candidate: Path, tmp_path_factory: pytest.TempPathFactory) -> tuple[dict[str, dict[str, tuple[int, Any]]], dict[str, dict[str, str]]]:
    created = "2026-11-19T09:00:00+00:00"
    proposals = [
        {
            "id": "goal-1",
            "type": "proposal",
            "kind": "goal",
            "status": "open",
            "text": "synthetic goal",
            "why": "synthetic why",
            "created_at": created,
            "data": {"kind": "promotion", "title": "Close the synthetic gap", "date": "2027-02-01", "minutes_per_day": 30},
        },
    ]
    notice = {
        "id": "n1",
        "kind": "suggestion",
        "sub": "goal",
        "item": "goal-1",
        "key": "inbox:goal-1",
        "status": "new",
        "priority": 3,
        "priority_why": "synthetic",
        "why": "synthetic why",
        "headline": "synthetic goal",
        "next": "synthetic next",
        "source": "inbox",
        "at": created,
        "count": 1,
        "refs": [],
        "popup": "sent",
        "popup_id": "p1",
        "resolved": None,
        "snooze_until": None,
    }
    extra = {"day/inbox.json": json.dumps({"items": proposals}), "day/notifications.json": json.dumps({"items": [notice], "popups": []})}
    return _ask_team_home(candidate, tmp_path_factory.mktemp("team-writes"), list(TEAM_POSTS), extra, TEAM_WRITES)


@pytest.mark.parametrize("path", [path for _, path, _ in TEAM_POSTS])
def test_a_team_home_action_answers_like_python_with_no_interpreter(team_writes: tuple[dict[str, dict[str, tuple[int, Any]]], dict[str, dict[str, str]]], path: str) -> None:
    native = team_writes[0][path]["native"]
    assert native[0] == 200, native
    assert native == team_writes[0][path]["python"]


@pytest.mark.parametrize("name", TEAM_WRITES)
def test_a_team_home_action_saves_what_python_saves(team_writes: tuple[dict[str, dict[str, tuple[int, Any]]], dict[str, dict[str, str]]], name: str) -> None:
    def parsed(text: str) -> Any:
        if name.endswith(".jsonl"):
            return [json.loads(line) for line in text.splitlines()]
        return yaml.safe_load(text)

    native, python = team_writes[1]["native"][name], team_writes[1]["python"][name]
    assert native
    assert parsed(native) == parsed(python)


def test_the_team_values_reach_the_saved_rows(team_writes: tuple[dict[str, dict[str, tuple[int, Any]]], dict[str, dict[str, str]]]) -> None:
    """The team work hours decide the replanned day; the drill row is covered by the comparison."""
    saved = team_writes[1]["native"]
    assert all(entry["end"][11:16] <= "11:30" for entry in json.loads(saved["day/plan-2026-11-20.json"])["schedule"])


@pytest.mark.parametrize("path", TEAM_GETS)
def test_a_team_home_view_answers_like_python_with_no_interpreter(team_answers: dict[str, dict[str, tuple[int, Any]]], path: str) -> None:
    native = team_answers[path]["native"]
    assert native[0] != 502, native
    assert native == team_answers[path]["python"]


def test_the_team_home_reaches_the_views(team_answers: dict[str, dict[str, tuple[int, Any]]]) -> None:
    """The comparison is not vacuous: the team values change what the views say."""
    rows = {row["key"]: (row["value"], row["source"]) for row in team_answers["/api/config"]["native"][1]["settings"]}
    assert rows["work_start"] == ("08:00", "plugin")
    assert rows["project_priority"] == (["beta", "alpha"], "team")
    asks = team_answers["/api/feed/asks"]["native"][1]
    assert asks["overdue_hours"] == 2
    assert [p["name"] for p in team_answers["/api/priority"]["native"][1]["projects"]] == ["beta", "alpha"]


def test_the_team_routes_are_every_ported_get_route() -> None:
    source = (ROOT / "crates/web/src/server.rs").read_text()
    exact = set(re.findall(r'\bget\("(/api/[^"]+)", Ported', source))
    prefixes = set(re.findall(r'\bget_prefix\("(/api/[^"]+)", Ported', source))
    assert exact <= set(TEAM_GETS)
    assert all(any(path.startswith(prefix) for path in TEAM_GETS) for prefix in prefixes)


def test_the_launcher_keeps_a_piped_proof_list() -> None:
    """A native hand-over of `work proofs save --file -` needs the text again (US-129)."""
    from careerbrew import console

    save = ["work", "proofs", "save", "--verdict", "pass"]
    assert console._uses_native_stdin("work.proofs.save", [*save, "--file", "-"])
    assert console._uses_native_stdin("work.proofs.save", [*save, "--file=-"])
    assert console._uses_native_stdin("work.proofs.save", [*save, "--fil", "-"])
    assert console._uses_native_stdin("work.proofs.save", [*save, "--fi=-"])
    assert not console._uses_native_stdin("work.proofs.save", [*save, "--file", "proofs.json"])
