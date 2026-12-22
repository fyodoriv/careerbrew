"""Record what the pinned Python prints, writes and logs for `work standup` on a terminal.

Run from the repository root:

    uv run python tests/oracles/tty_standup.py

It writes `crates/cbcli/tests/fixtures/tty_standup.json`, which
`crates/cbcli/tests/tty_standup.rs` replays against the native command.
"""

import io
import json
import os
import pty
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PIN = "011bda764"
NOW = "2026-11-05T09:40:00+00:00"
EVENTS = ("work.standup", "work.standup.notes", "work.standup.rows", "cli.error")
FIELDS = ("event", "status", "rows", "groups", "hidden", "actions", "on_rows", "gated", "passed", "failed", "talk", "extra", "proofs")


GIT = {
    "GIT_AUTHOR_NAME": "fixture",
    "GIT_AUTHOR_EMAIL": "fixture@example.invalid",
    "GIT_AUTHOR_DATE": "2026-11-01T00:00:00+00:00",
    "GIT_COMMITTER_NAME": "fixture",
    "GIT_COMMITTER_EMAIL": "fixture@example.invalid",
    "GIT_COMMITTER_DATE": "2026-11-01T00:00:00+00:00",
    "GIT_CONFIG_NOSYSTEM": "1",
}


def export(pin, scratch):
    """The frozen tree of `pin`, without private data, as its own checkout."""
    excluded = [":!private/**", ":!data/**", ":!**/private/**", ":!**/data/**"]
    archive = subprocess.run(["git", "archive", pin, "--", ".", *excluded], cwd=ROOT, check=True, capture_output=True).stdout
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        tar.extractall(scratch, filter="data")
    repository(scratch, scratch.parent)


def repository(folder, home):
    """A checkout of `folder` with one commit whose hash depends only on its files."""
    env = {"PATH": "/usr/bin:/bin", "HOME": str(home), **GIT}
    for args in (["init", "-q", "-b", "main"], ["add", "-A"], ["commit", "-qm", "test: create fixture"]):
        subprocess.run(["git", *args], cwd=folder, env=env, check=True, capture_output=True)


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


def masked(text, scratch, tree):
    commit = subprocess.run(["git", "rev-parse", "--short=12", "HEAD"], cwd=tree, check=True, capture_output=True, text=True).stdout.strip()
    text = text.replace(str(tree), "<repo>").replace(str(scratch), "<base>")
    return text.replace(commit, "<commit>").replace(commit[:8], "<commit>")


def inputs():
    """A synthetic home with two rows and recent work, and each call on it."""
    rows = {
        "rows": [
            {"title": "Demo search", "status": "In progress", "owner": "me", "keys": ["PROJ-1"], "url": "https://example.com/1"},
            {"title": "Demo billing", "status": "", "owner": "Sample", "keys": ["PROJ-2"], "url": ""},
        ],
        "groups": [],
        "ticket_projects": ["PROJ"],
        "saved_at": "2026-11-05T08:00:00+00:00",
    }
    evidence = [
        {"id": "e1", "at": "2026-11-04T15:00:00+00:00", "title": "Merge PROJ-1 ranking", "source": "note", "tags": [], "links": []},
        {"id": "e2", "at": "2026-11-04T16:00:00+00:00", "title": "Write the release notes", "source": "note", "tags": [], "links": []},
    ]
    home = {
        ".plaintext": "",
        "settings.yaml": "timezone: Etc/UTC\n",
        "work/standup.json": json.dumps(rows),
        "work/evidence.jsonl": "".join(json.dumps(e) + "\n" for e in evidence),
    }
    empty = {".plaintext": "", "settings.yaml": "timezone: Etc/UTC\n"}
    proof = {"Demo search": {"verdict": "fail", "proofs": [], "reason": "the page is old"}}

    def case(name, args, files=home):
        return {"name": name, "args": args, "files": files, "now": NOW}

    return [
        case("empty", [], empty),
        case("empty-show", ["--show"], empty),
        case("rows", []),
        case("rows-show", ["--show"]),
        case("failed-show", ["--show", "--proof", "<base>/proof.json"], {**home, "../proof.json": json.dumps(proof)}),
    ]


def home_of(base, case):
    home = base / "data"
    home.mkdir(parents=True)
    for name, body in case["files"].items():
        (home / name).parent.mkdir(parents=True, exist_ok=True)
        (home / name).write_text(body)
    return home


def written(home, base, tree):
    """Every file the command left in the data folder, but logs and locks."""
    out = {}
    for path in sorted(home.rglob("*")):
        name = path.relative_to(home).as_posix()
        if path.is_file() and not name.startswith("logs/") and not name.endswith(".lock"):
            out[name] = masked(path.read_text(), base, tree)
    return out


def answer(tree, base, case):
    home = home_of(base, case)
    env = {
        "PATH": "/usr/bin:/bin",
        "HOME": str(base),
        "CAREERBREW_HOME": str(home),
        "CAREERBREW_KEY_FILE": str(base / "backup.key"),
        "CAREERBREW_NOW": case["now"],
        "CAREERBREW_ENCRYPT": "off",
        "CAREERBREW_NATIVE": "off",
        "CAREERBREW_EVENTS": "on",
        "DO_NOT_TRACK": "1",
        "SHELL": "/bin/sh",
        "PYTHONPATH": str(tree / "src"),
    }
    args = [a.replace("<base>", str(base)) for a in case["args"]]
    code, stdout = on_terminal([sys.executable, "-m", "careerbrew", "work", "standup", *args], cwd=tree, env=env)
    if "Traceback" in stdout:
        raise SystemExit(f"{case['name']}: {stdout}")
    events = []
    for path in sorted(home.glob("logs/*.jsonl")):
        for line in path.read_text().splitlines():
            row = json.loads(line)
            if row["event"] in EVENTS:
                events.append({key: row[key] for key in FIELDS if key in row})
    return {**case, "code": code, "stdout": masked(stdout, base, tree), "written": written(home, base, tree), "events": events}


def main():
    with tempfile.TemporaryDirectory() as temp:
        scratch = Path(temp).resolve()
        tree = scratch / "tree"
        tree.mkdir()
        export(PIN, tree)
        cases = [answer(tree, scratch / case["name"], case) for case in inputs()]
    out = ROOT / "crates/cbcli/tests/fixtures/tty_standup.json"
    out.write_text(json.dumps({"pin": PIN, "cases": cases}, indent=1, sort_keys=True) + "\n")
    print(out.relative_to(ROOT))


if __name__ == "__main__":
    main()
