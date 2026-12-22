"""Record what the pinned Python prints, writes and logs for a first `day end` (#1401).

Run from the repository root:

    uv run python tests/oracles/day_end.py

It writes `crates/cbcli/tests/fixtures/day_end.json`, which
`crates/cbcli/tests/day_end.rs` replays against the native command.
"""

import io
import json
import os
import pty
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PIN = "3f5ac0e74d9e5c65a51ca0fc5e542a5732d50e48"
EVENTS = ("day.log", "calendar.error", "work.ladder_grade", "workday.loop", "report.write", "workday.end")
FIELDS = (
    "event",
    "status",
    "action",
    "items",
    "command",
    "done",
    "blockers",
    "next",
    "lines",
    "none",
    "strong",
    "stopped",
    "left",
    "by_clock",
    "prs",
    "questions",
    "loops_left",
    "pm_edited",
    "steps_waiting",
    "steps_running",
    "steps_done",
    "steps_blocked",
    "steps_failed",
    "needs_you",
)
DAY = "2026-11-05"


def export(pin, scratch):
    """The frozen tree of `pin`, without private data."""
    excluded = [":!private/**", ":!data/**", ":!**/private/**", ":!**/data/**"]
    archive = subprocess.run(["git", "archive", pin, "--", ".", *excluded], cwd=ROOT, check=True, capture_output=True).stdout
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        tar.extractall(scratch, filter="data")


def inputs():
    """Synthetic homes: an empty one, one with rows, PRs and a question, and the output forms."""
    base = {".plaintext": "", "settings.yaml": "timezone: America/New_York\n"}
    rows = [
        {"step": "/inbox", "status": "done", "at": f"{DAY}T10:00:00-05:00", "summary": "", "link": "https://github.com/acme/atlas/pull/3"},
        {"step": "/review", "status": "blocked", "at": f"{DAY}T11:00:00-05:00", "summary": "", "needs_you": "Approve the plan", "link": "https://github.com/Acme/Atlas/pull/3/files"},
    ]
    day = {"day": DAY, "rows": rows, "handled": {"pr:zed/app#2": "/inbox", "pr:acme/ledger#9": "/review", "pr:acme/atlas#3": "/inbox", "ticket:DEMO-4": "/inbox"}}
    kept = {"day": DAY, "items": [{"id": "h-11111111", "section": "gotchas", "text": "Restart the watcher"}, {"id": "h-22222222", "section": "prs", "text": "Old PR", "owner": "end-of-day"}]}
    log = json.dumps({"noun": "pr", "kind": "pr", "id": "pr:acme/atlas#3", "title": "feat: Add atlas export", "at": f"{DAY}T11:00:00-05:00", "source": "github", "origin": "user", "state": "open"}) + "\n"
    busy = {**base, f"day/work-{DAY}.json": json.dumps(day), f"day/handoff-{DAY}.json": json.dumps(kept), f"day/{DAY}.jsonl": log}
    quiet = {**base, "settings.yaml": base["settings.yaml"] + "run_pages: false\n"}
    now = f"{DAY}T17:40:00"
    wrapped = {**busy, f"day/work-{DAY}.json": json.dumps({**day, "wrapup": {"at": f"{DAY}T17:00-05:00", "reminded": "sent"}})}
    question = {"id": "q-atlas", "step": "/review", "text": "Merge the atlas change?", "createdAt": f"{DAY}T09:00:00-05:00", "recheck": "", "source": "agent"}
    asked = {**busy, f"day/work-{DAY}.json": json.dumps({**day, "questions": [question]})}
    # A row of a plan step, so its text reaches the page.
    shown = {"step": "/careerbrew", "status": "blocked", "at": f"{DAY}T12:00:00-05:00", "summary": "", "needs_you": "Approve the atlas plan"}
    private = {**busy, "sensitive-terms.txt": "atlas\nledger\n", f"day/work-{DAY}.json": json.dumps({**day, "rows": [*rows, shown]})}
    work_role = {**busy, "machine.yaml": "role: corporate\n"}
    return [
        {"name": "new", "now": now, "args": [], "files": base},
        {"name": "busy", "now": now, "args": [], "files": busy},
        {"name": "busy-json", "now": now, "args": ["--json"], "files": busy},
        {"name": "no-pages", "now": now, "args": [], "files": quiet},
        {"name": "terminal", "now": now, "args": [], "files": busy, "terminal": True},
        {"name": "wrapped-up", "now": now, "args": [], "files": wrapped},
        {"name": "question", "now": now, "args": [], "files": asked},
        {"name": "private-terms", "now": now, "args": [], "files": private},
        {"name": "private-terms-terminal", "now": now, "args": [], "files": private, "terminal": True},
        {"name": "work-role", "now": now, "args": [], "files": work_role},
    ]


def home_of(scratch, case):
    shutil.rmtree(scratch, ignore_errors=True)
    home = scratch / "data"
    home.mkdir(parents=True)
    for name, body in case["files"].items():
        (home / name).parent.mkdir(parents=True, exist_ok=True)
        (home / name).write_text(body)
    return home


def on_terminal(command, **options):
    """The exit code and the text of a run with all three streams on a pseudo-terminal."""
    master, slave = pty.openpty()
    child = subprocess.Popen(command, stdin=slave, stdout=slave, stderr=slave, **options)
    os.close(slave)
    out = b""
    while True:
        try:
            part = os.read(master, 4096)
        except OSError:
            break
        if not part:
            break
        out += part
    os.close(master)
    return child.wait(), out.decode().replace("\r\n", "\n")


def masked(text, scratch):
    text = text.replace(str(scratch), "<base>")
    return re.sub(r'("updated_at": ?")[^"]*(")', r"\1\2", text)


def answer(tree, scratch, case):
    home = home_of(scratch, case)
    env = {
        "PATH": "/usr/bin:/bin",
        "HOME": str(scratch),
        "CAREERBREW_HOME": str(home),
        "CAREERBREW_KEY_FILE": str(scratch / "backup.key"),
        "CAREERBREW_NOW": case["now"],
        "CAREERBREW_ENCRYPT": "off",
        "CAREERBREW_NATIVE": "off",
        "CAREERBREW_EVENTS": "on",
        "DO_NOT_TRACK": "1",
        "PYTHONPATH": str(tree / "src"),
    }
    command = [sys.executable, "-m", "careerbrew", "day", "end", *case["args"]]
    if case.get("terminal"):
        code, stdout = on_terminal(command, cwd=tree, env=env)
    else:
        done = subprocess.run(command, cwd=tree, env=env, capture_output=True, text=True)
        code, stdout = done.returncode, done.stdout
    if code:
        raise SystemExit(f"{case['name']}: exit {code}: {stdout}")
    files = {}
    for pattern in (f"day/work-{DAY}.json", f"day/handoff-{DAY}.json"):
        path = home / pattern
        files[pattern] = json.loads(masked(path.read_text(), scratch)) if path.exists() else None
    files[f"day/log-{DAY}.md"] = (home / f"day/log-{DAY}.md").read_text()
    pages = sorted((home / "out/reports").glob("*"))
    for path in [home / f"day/pm-shown-{DAY}.json", home / "day/loops.json", *pages]:
        name = path.relative_to(home).as_posix()
        files[name] = masked(path.read_text(), scratch) if path.exists() else None
    events = []
    for path in sorted(home.glob("logs/*.jsonl")):
        for line in path.read_text().splitlines():
            row = json.loads(line)
            if row["event"] in EVENTS:
                events.append({key: row[key] for key in FIELDS if key in row})
    return {**case, "stdout": masked(stdout, scratch), "written": files, "events": events}


def main():
    with tempfile.TemporaryDirectory() as temp:
        scratch = Path(temp).resolve()
        tree = scratch / "tree"
        export(PIN, tree)
        cases = [answer(tree, scratch / "home", case) for case in inputs()]
    out = ROOT / "crates/cbcli/tests/fixtures/day_end.json"
    out.write_text(json.dumps({"pin": PIN, "cases": cases}, indent=1, sort_keys=True) + "\n")
    print(out.relative_to(ROOT))


if __name__ == "__main__":
    main()
