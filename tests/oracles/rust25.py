"""rust-25 oracle: the Python web server's answers to the fixed synthetic HTTP cases.

`--all` seeds the synthetic data root (`CAREERBREW_HOME`) from
`tests/fixtures/web/rust25-cases.json` unless it is seeded already, starts
`server.make_server` on a free OS port in this process, sends every case owned
by the native front, and prints one normalized JSON line per case. Each line
also holds the content-free event rows the case wrote (`events_since`). The
native `web-component --all` prints the same lines for the Rust server; the
xtask `rust25` record compares the two. It never touches port 8765 or owner data.

`--forward <web-component>` instead starts the Python server and the native
server (with its Python handler) as separate processes on free ports in the
same data root, sends every case to both, and prints one JSON line per case
with both answers. Neither Python process runs the cache warmer (#1777). The
native front's Python handler serves other static pages, so a page the front
wrongly forwards to it differs from the Python server's.
"""

from __future__ import annotations

import json
import os
import shlex
import socket
import stat
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "tests" / "fixtures" / "web" / "rust25-cases.json"
SEEDED, DIST, BROWSER, HANDLER = ".rust25-seeded", ".rust25-dist", ".rust25-browser", ".rust25-python"
HANDLER_DIST = ".rust25-handler-dist"
HANDLER_READY = ".rust25-python-ready"


def fixture() -> dict[str, Any]:
    return json.loads(FIXTURE.read_text())


def home() -> Path:
    value = os.environ.get("CAREERBREW_HOME", "")
    if not value:
        raise SystemExit("rust25 oracle: CAREERBREW_HOME is required (a synthetic data root)")
    return Path(value)


def seed(root: Path) -> None:
    from careerbrew import store

    if (root / SEEDED).exists():
        return
    fx = fixture()["seed"]
    (root / "day").mkdir(parents=True, exist_ok=True)
    store.write_json(root / "day" / "web-token.json", fx["token"])
    for f in fx["files"]:
        target = root / f["path"]
        target.parent.mkdir(parents=True, exist_ok=True)
        if f["sealed"]:
            store.write_text(target, f["text"])
        else:
            target.write_text(f["text"])
    for f in fx["dist"]:
        target = root / DIST / f["path"]
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(f["text"])
    browser = root / BROWSER
    browser.write_text('#!/bin/sh\nprintf \'%s\\n\' "$1" >> "$0.log"\nexit 0\n')
    browser.chmod(browser.stat().st_mode | stat.S_IXUSR)
    (root / SEEDED).write_text("")


def held(root: Path, path: str) -> Path:
    """Where a seeded work file waits while a case overwrites it: moving it back keeps the inode and mtime the change version hashes."""
    return root / ("held-" + path.replace("/", "-"))


def apply_setup(root: Path, setup: dict[str, Any] | None) -> None:
    from careerbrew import store

    if not setup:
        return
    if "settings" in setup:
        store.write_yaml(root / "settings.yaml", setup["settings"])
    if "role" in setup:
        store.write_yaml(root / "machine.yaml", {"role": setup["role"]})
    for f in setup.get("files", []):
        target = root / f["path"]
        target.parent.mkdir(parents=True, exist_ok=True)
        if f["path"].startswith("work/") and target.exists():
            target.rename(held(root, f["path"]))
        if f["sealed"]:
            store.write_text(target, f["text"])
        else:
            target.write_text(f["text"])


def clear_setup(root: Path, setup: dict[str, Any] | None) -> None:
    if not setup:
        return
    for f in setup.get("files", []):
        (root / f["path"]).unlink(missing_ok=True)
        if held(root, f["path"]).exists():
            held(root, f["path"]).rename(root / f["path"])
    if "settings" in setup:
        (root / "settings.yaml").unlink(missing_ok=True)
    if "role" in setup:
        (root / "machine.yaml").unlink(missing_ok=True)


def take_after(root: Path, case: dict[str, Any]) -> dict[str, str | None] | None:
    """The files a data-changing case names in `after`, read through the store (None when absent), then removed."""
    from careerbrew import store

    if "after" not in case:
        return None
    files: dict[str, str | None] = {}
    for rel in case["after"]:
        path = root / rel
        files[rel] = store.read_text(path) if path.is_file() else None
        path.unlink(missing_ok=True)
    return files


def request_bytes(case: dict[str, Any], port: int, token: str) -> bytes:
    # body_hex: raw body bytes (not UTF-8); request_line: a raw request line (latin-1).
    body = bytes.fromhex(case["body_hex"]) if "body_hex" in case else case.get("body", "").encode()
    head = f"{case['request_line']}\r\n" if "request_line" in case else f"{case['method']} {case['path']} HTTP/1.0\r\n"
    # raw_headers: raw header lines (latin-1, line ends included) sent first.
    head += case.get("raw_headers", "").replace("{port}", str(port)).replace("{token}", token)
    has_length = False
    for name, value in case.get("headers", []):
        has_length |= name.lower() == "content-length"
        head += f"{name}: {value.replace('{port}', str(port)).replace('{token}', token)}\r\n"
    if body and not has_length:
        head += f"Content-Length: {len(body)}\r\n"
    return (head + "\r\n").encode("latin-1") + body


def send_raw(port: int, data: bytes, *, eof: bool = False) -> bytes:
    with socket.create_connection(("127.0.0.1", port), timeout=30) as s:
        s.sendall(data)
        if eof:
            s.shutdown(socket.SHUT_WR)
        chunks = []
        while chunk := s.recv(65536):
            chunks.append(chunk)
    return b"".join(chunks)


def send_case(case: dict[str, Any], port: int, token: str) -> bytes:
    return send_raw(port, request_bytes(case, port, token), eof=case.get("eof", False))


def normalize(case_id: str, raw: bytes, port: int) -> dict[str, Any]:
    if not raw.startswith(b"HTTP/"):  # HTTP/0.9 or no answer: all body text
        return {"case": case_id, "status": 0, "reason": "", "headers": [], "body": {"text": raw.decode("utf-8", "replace")}}
    split = raw.find(b"\r\n\r\n")
    split = len(raw) if split < 0 else split
    head, body = raw[:split].decode("utf-8", "replace"), raw[split + 4 :]
    lines = head.split("\r\n")
    parts = lines[0].split(" ", 2)
    status = int(parts[1]) if len(parts) > 1 and parts[1].isdigit() else 0
    reason = parts[2] if len(parts) > 2 else ""
    headers, ctype = [], ""
    for line in lines[1:]:
        if ":" not in line:
            continue
        name, value = line.split(":", 1)
        name, value = name.strip().lower(), value.strip().replace(f"careerbrew-{port}=", "careerbrew-<port>=")
        if name in ("server", "date"):
            continue
        if name == "content-type":
            ctype = value
        headers.append([name, value])
    parsed: Any
    if ctype.startswith("application/json"):
        try:
            parsed = json.loads(body)
        except ValueError:
            parsed = {"text": body.decode("utf-8", "replace")}
    else:
        parsed = {"text": body.decode("utf-8", "replace")}
    if isinstance(parsed, dict) and isinstance(parsed.get("key"), str) and len(parsed["key"]) == 44:
        parsed["key"] = "<tab-key>"
    if isinstance(parsed, dict) and isinstance(parsed.get("step"), dict) and "started" in parsed["step"]:
        parsed["step"]["started"] = "<started>"
    return {"case": case_id, "status": status, "reason": reason, "headers": headers, "body": parsed}


def log_size(root: Path) -> int:
    log = root / "logs" / "events.jsonl"
    return log.stat().st_size if log.exists() else 0


def events_since(root: Path, offset: int) -> list[dict[str, Any]]:
    """The event rows written after `offset`, without the time-dependent fields (`ts`, `v`, `ms`)."""
    log = root / "logs" / "events.jsonl"
    if not log.exists():
        return []
    rows = []
    for raw in log.read_bytes()[offset:].decode("utf-8", "replace").splitlines():
        try:
            row = json.loads(raw)
        except ValueError:
            continue
        if isinstance(row, dict):
            rows.append({k: v for k, v in row.items() if k not in ("ts", "v", "ms")})
    return rows


def opened_since(root: Path, offset: int, port: int, token: str) -> list[str]:
    """The sign-in links the browser stub logged after `offset`, port and token replaced."""
    log = root / f"{BROWSER}.log"
    text = log.read_bytes()[offset:].decode("utf-8", "replace") if log.exists() else ""
    return [link.replace(f"127.0.0.1:{port}", "127.0.0.1:<port>").replace(token, "<token>") for link in text.split("\n") if link]


def browser_log_size(root: Path) -> int:
    log = root / f"{BROWSER}.log"
    return log.stat().st_size if log.exists() else 0


def line(value: dict[str, Any]) -> str:
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def run_all() -> str:
    root = home()
    seed(root)
    os.environ["BROWSER"] = str(root / BROWSER)
    from careerbrew import server

    server.DIST = root / DIST
    fx = fixture()
    token = fx["seed"]["token"]["token"]
    srv, _thread = server.serve_in_thread(0, os.environ.get("CAREERBREW_SERVE_TOKEN") or None)
    port = srv.server_address[1]
    out = []
    try:
        for case in fx["cases"]:
            if case.get("owner") != "native":
                continue
            apply_setup(root, case.get("setup"))
            offset, opened_at = log_size(root), browser_log_size(root)
            try:
                raw = send_case(case, port, token)
                files = take_after(root, case)
            finally:
                clear_setup(root, case.get("setup"))
            answer = {**normalize(case["id"], raw, port), "events": events_since(root, offset)}
            if files is not None:
                answer["files"] = files
            if opened := opened_since(root, opened_at, port, token):
                answer["opened"] = opened
            out.append(line(answer))
    finally:
        srv.shutdown()
        srv.server_close()
    return "".join(f"{x}\n" for x in out)


def _free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def _wait(port: int, token: str, proc: subprocess.Popen[bytes], seconds: float = 60) -> None:
    deadline = time.monotonic() + seconds
    probe = request_bytes({"method": "GET", "path": "/api/ping", "headers": [["Host", "127.0.0.1:{port}"], ["X-Careerbrew-Token", "{token}"]]}, port, token)
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise SystemExit(f"rust25 oracle: a server exited early ({proc.returncode})")
        try:
            if b" 200 " in send_raw(port, probe).split(b"\r\n", 1)[0] + b" ":
                return
        except OSError:
            pass
        time.sleep(0.1)
    raise SystemExit("rust25 oracle: a server did not answer its ping in time")


def _wait_for_handler(ready: Path, front: subprocess.Popen[bytes], seconds: float = 60) -> None:
    deadline = time.monotonic() + seconds
    while not ready.exists():
        if front.poll() is not None:
            raise SystemExit(f"rust25 oracle: the native front exited early ({front.returncode})")
        if time.monotonic() > deadline:
            raise SystemExit("rust25 oracle: the Python helper did not start in time")
        time.sleep(0.05)


# The change version hashes the data root. Both servers share one, and the native
# front's cache warmer or a request's own write can land between the two reads, so
# every /api/changes answer can differ by timing alone. Ask again until both
# reads see one state.
RACY_PATHS = ("/api/changes",)
RACY_TRIES = 10


def is_racy(case: dict[str, Any]) -> bool:
    return str(case["path"]).startswith(RACY_PATHS)


def _ask_both(case: dict[str, Any], token: str, py_port: int, rs_port: int) -> dict[str, Any]:
    tries = RACY_TRIES if is_racy(case) else 1
    answers: dict[str, Any] = {}
    for attempt in range(tries):
        answers = {name: normalize(case["id"], send_case(case, port, token), port) for name, port in (("python", py_port), ("native", rs_port))}
        if answers["python"] == answers["native"] or attempt == tries - 1:
            break
        time.sleep(0.2)
    return answers


def _ask_each(root: Path, case: dict[str, Any], token: str, py_port: int, rs_port: int) -> dict[str, Any]:
    """A data-changing case: each server starts from the same files, and its answer carries the files it wrote."""
    answers: dict[str, Any] = {}
    for name, port in (("python", py_port), ("native", rs_port)):
        apply_setup(root, case.get("setup"))
        try:
            answer = normalize(case["id"], send_case(case, port, token), port)
            answer["files"] = take_after(root, case)
        finally:
            clear_setup(root, case.get("setup"))
        answers[name] = answer
    return answers


def python_handler(root: Path) -> Path:
    """The `--python` of the native front: its `-m careerbrew serve --port 0` child starts as `--serve-handler` does."""
    for f in fixture()["seed"]["dist"]:
        page = root / HANDLER_DIST / f["path"]
        page.parent.mkdir(parents=True, exist_ok=True)
        page.write_text("handler: " + f["text"])
    (root / HANDLER_READY).unlink(missing_ok=True)
    script = root / HANDLER
    serve = shlex.join([sys.executable, "-I", "-B", str(Path(__file__)), "--serve-handler"])
    script.write_text(f'#!/bin/sh\nexec {serve} "$5" {shlex.quote(str(root / HANDLER_READY))}\n')
    script.chmod(script.stat().st_mode | stat.S_IXUSR)
    return script


def run_forward(candidate: str) -> str:
    """Both servers as processes in one data root; every case goes to both."""
    from careerbrew import store

    root = home()
    seed(root)
    env = {**os.environ, "BROWSER": str(root / BROWSER), "CAREERBREW_EVENTS": os.environ.get("CAREERBREW_EVENTS", "off")}
    fx = fixture()
    token = fx["seed"]["token"]["token"]
    py_port, rs_port = _free_port(), _free_port()
    # The Python server reads web/dist from the checkout; this run pins the synthetic one for both.
    py = subprocess.Popen(  # noqa: S603
        [sys.executable, "-I", "-B", str(Path(__file__)), "--serve-python", str(py_port)], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE
    )
    rs = subprocess.Popen(  # noqa: S603
        [candidate, "serve", "--port", str(rs_port), "--python", str(python_handler(root)), "--dist", str(root / DIST)], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE
    )
    out = []
    try:
        _wait(py_port, token, py)
        _wait(rs_port, token, rs)
        # The front answers its ping before its Python helper has started. A helper that
        # starts during an expired-token case would write a new token (#1724). No request
        # can wait for it: the front may answer any route itself.
        _wait_for_handler(root / HANDLER_READY, rs)
        for case in fx["cases"]:
            if "after" in case:
                out.append(line({"case": case["id"], "owner": case["owner"], **_ask_each(root, case, token, py_port, rs_port)}))
                continue
            apply_setup(root, case.get("setup"))
            try:
                answers = _ask_both(case, token, py_port, rs_port)
            finally:
                clear_setup(root, case.get("setup"))
            out.append(line({"case": case["id"], "owner": case["owner"], **answers}))
        if store.read_json(root / "day" / "web-token.json", None) != fx["seed"]["token"]:
            raise SystemExit("rust25 oracle: a server replaced the web token during the run")
    finally:
        for proc in (rs, py):
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
    return "".join(f"{x}\n" for x in out)


class NoWarmer:
    """In place of `server.Warmer`: that rebuilds the PM view and writes the shown draft, which can land between the two saves of one case (#1777)."""

    def __init__(self, cache: object) -> None:
        pass

    def start(self) -> None:
        pass


def serve_python(port: int, dist: str, ready: Path | None = None) -> None:
    from careerbrew import server

    class Started(NoWarmer):
        """`server.run` starts its warmer once the token is read and the port is open."""

        def start(self) -> None:
            if ready:
                ready.touch()

    # The same entry point as `careerbrew serve`, over the synthetic dist and with no cache warmer.
    server.Warmer = Started  # type: ignore[assignment,misc]
    server.DIST = home() / dist
    server.run(port)


def main(argv: list[str]) -> int:
    if argv == ["--all"]:
        sys.stdout.write(run_all())
        return 0
    if len(argv) == 2 and argv[0] == "--forward":
        sys.stdout.write(run_forward(argv[1]))
        return 0
    if len(argv) == 2 and argv[0] == "--serve-python":
        serve_python(int(argv[1]), DIST)
        return 0
    if len(argv) == 3 and argv[0] == "--serve-handler":
        serve_python(int(argv[1]), HANDLER_DIST, Path(argv[2]))
        return 0
    sys.stderr.write("usage: rust25.py --all | --forward <web-component>\n")
    return 2


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
