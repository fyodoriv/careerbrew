"""Record what Python's `day send` prints, writes and logs on a terminal and with `--yes`, on synthetic homes.

Run from the repository root:

    uv run python tests/oracles/record_day_send.py

It writes `crates/cbcli/tests/fixtures/day_send.json`, which `crates/cbcli/tests/step_day_send.rs` replays (#1589).
No request leaves the machine: `CAREERBREW_HTTP_FIXTURES` answers in place of Slack.
"""

import json
import os
import pty
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "crates/cbcli/tests/fixtures/day_send.json"
NOW = "2026-11-30T10:00:00"
SETTINGS = "pm_slack: '#synthetic'\n"
SLACK = "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n"
TASKS = "tasks:\n- {id: t001, title: Synthetic refactor, estimate_h: 2}\n"
SENT = '{"ok": true, "channel": "C0SYNTH01", "ts": "1700000000.000100"}'
REFUSED = '{"ok": false, "error": "not_in_channel"}'
CLI = [sys.executable, "-B", "-m", "careerbrew.cli"]


def environment(root: Path, replies: Path) -> dict[str, str]:
    for folder in ("home", "keys", "tmp"):
        (root / folder).mkdir(parents=True, exist_ok=True)
    return {
        "HOME": str(root / "home"),
        "CAREERBREW_HOME": str(root / "data"),
        "TMPDIR": str(root / "tmp"),
        "CAREERBREW_KEY_FILE": str(root / "keys" / "backup.key"),
        "CAREERBREW_HTTP_FIXTURES": str(replies),
        "CAREERBREW_EVENTS": "on",
        "CAREERBREW_LLM": "off",
        "CAREERBREW_NOTIFY": "off",
        "CAREERBREW_NATIVE": "off",
        "CAREERBREW_NOW": NOW,
        "CAREERBREW_POSTHOG_KEY": "",
        "CB_SYNTH_SLACK": "synthetic",
        "DO_NOT_TRACK": "1",
        "PYTHONHASHSEED": "0",
        "PYTHONPATH": str(ROOT / "src"),
        "COLUMNS": "80",
        "TZ": "UTC",
        "LC_ALL": "C.UTF-8",
        "PATH": "/usr/bin:/bin",
    }


def run(args: list[str], env: dict[str, str], tty: bool) -> tuple[int, str]:
    if not tty:
        done = subprocess.run([*CLI, *args], cwd=ROOT, env=env, capture_output=True, text=True, check=False)  # noqa: S603
        return done.returncode, done.stdout
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(ROOT)
        os.execve(CLI[0], [*CLI, *args], env)  # noqa: S606
    out = b""
    while True:
        try:
            chunk = os.read(fd, 65536)
        except OSError:
            break
        if not chunk:
            break
        out += chunk
    _, status = os.waitpid(pid, 0)
    return os.waitstatus_to_exitcode(status), out.decode().replace("\r\n", "\n")


def still(text: str) -> str:
    """The outcome revision is a random token on both sides."""
    return re.sub(r'("revision": ?")[0-9a-f]{32}"', r'\1<random>"', text)


def files(data: Path) -> dict[str, str]:
    return {str(p.relative_to(data)): still(p.read_text(encoding="utf-8")) for p in sorted(data.rglob("*")) if p.is_file() and "logs" not in p.parts and not p.name.endswith(".lock")}


def events(data: Path) -> list[dict[str, object]]:
    log = data / "logs" / "events.jsonl"
    rows = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
    return [{k: v for k, v in row.items() if k not in ("ts", "ms", "v")} for row in rows]


def main() -> None:
    plain = {".plaintext": "", "settings.yaml": SETTINGS}
    linked = plain | {"work/connectors.yaml": SLACK}
    tasks = linked | {"work/tasks.yaml": TASKS}
    send, yes = ["day", "send"], ["day", "send", "--yes"]
    # name, home, Slack's reply, terminal, the commands in order.
    cases = [
        ("preview", plain, SENT, True, [send]),
        ("preview-with-a-task", tasks, SENT, True, [send]),
        ("preview-without-a-target", {".plaintext": ""}, SENT, True, [send]),
        ("preview-of-a-text", plain, SENT, True, [[*send, "--text", "Shipped a synthetic change."]]),
        ("sent", linked, SENT, False, [yes]),
        ("sent-on-a-terminal", linked, SENT, True, [yes]),
        ("sent-with-a-task", tasks, SENT, False, [yes]),
        ("refused-by-slack", linked, REFUSED, False, [yes]),
        ("not-json", linked, "<html>synthetic</html>", False, [yes]),
        ("sent-twice", linked, SENT, False, [yes, yes]),
        ("not-connected", plain, SENT, False, [yes]),
        # An invented private word, split over two lines of one printed text.
        ("preview-of-a-split-term", plain | {"sensitive-terms.txt": "zephyrword\n"}, SENT, True, [[*send, "--text", "Shipped zephyr\nword today."]]),
    ]
    record: dict[str, object] = {"now": NOW, "cases": []}
    with tempfile.TemporaryDirectory() as folder:
        # The same home twice: the mark of an earlier send, without and with `--again`.
        # Only the mark can keep the first one from a second post. The loop adds the file.
        cases += [("marked", linked, SENT, False, [yes]), ("marked-again", linked, SENT, False, [[*yes, "--again"]])]
        mark = "day/pm-sending-2026-11-30.json"
        for name, home, reply, tty, commands in cases:
            if name.startswith("marked"):
                sent = next(case for case in record["cases"] if case["name"] == "sent")  # type: ignore[attr-defined]
                home = home | {mark: sent["runs"][0]["files"][mark]}
            root = Path(folder).resolve() / name
            replies = root / "replies"
            (replies / "slack.com").mkdir(parents=True)
            (replies / "slack.com" / "api_chat.postMessage.json").write_text(reply, encoding="utf-8")
            env = environment(root, replies)
            for path, text in home.items():
                (root / "data" / path).parent.mkdir(parents=True, exist_ok=True)
                (root / "data" / path).write_text(text, encoding="utf-8")
            runs = []
            for args in commands:
                code, stdout = run(args, env, tty)
                runs.append({"args": args, "code": code, "stdout": stdout, "files": files(root / "data"), "events": events(root / "data")})
            record["cases"].append({"name": name, "home": home, "reply": reply, "tty": tty, "runs": runs})  # type: ignore[attr-defined]
    FIXTURE.write_text(json.dumps(record, indent=1, sort_keys=True) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
