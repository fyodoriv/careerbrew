"""Record what the pinned Python prints, writes and logs for the day commands in a home with a plugin.

Run from the repository root:

    uv run python tests/oracles/day_plugin.py

It writes `crates/cbcli/tests/fixtures/day_plugin.json`, which
`crates/cbcli/tests/day_plugin.rs` replays against the native commands.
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
PIN = "bb135935012e4f87facff124fa1c4a459a7e8228"
EVENTS = ("day.inbox.suggest", "work.session", "workday.start", "workday.update", "workday.verify", "workday.question", "workday.end", "report.write", "cli.error")
FIELDS = ("event", "status", "source_kind", "checkouts", "traps", "signin", "command", "action", "changed", "needs_you", "error_class", "step_kind", "ok", "ended", "stale")
NOW = "2026-11-05T09:40:00+00:00"
DAY = NOW[:10]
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


def inputs():
    """One synthetic home with a plugin, and each command on it."""
    steps = [
        {"step": "/demo-mail", "about": "Read the synthetic mail.", "uses": ["browser:mail"]},
        {"step": "/demo-notes", "after": ["/demo-mail"], "about": "Write acmeterm notes."},
    ]
    manifest = {"name": "demo", "version": "1", "sensitive_terms": "terms.txt", "provides": {"skills": "skills"}, "work_steps": steps}
    lock = {"plugins": {"demo": {"name": "demo", "version": "1", "origin": "plugin:demo", "local_path": "<base>/src"}}}
    home = {
        ".plaintext": "",
        "settings.yaml": "timezone: Etc/UTC\nwork_checkouts: []\n",
        "plugins.lock.json": json.dumps(lock),
        "plugins/demo/careerbrew-plugin.yaml": json.dumps(manifest),
        "plugins/demo/terms.txt": "acmeterm\n",
        "plugins/demo/skills/demo-mail/SKILL.md": "---\ndescription: Read mail.\n---\nRead `~/demo-missing.md` first.\n",
        "plugins/demo/skills/demo-notes/SKILL.md": "---\ndescription: Write notes.\n---\nWrite the notes.\n",
        "../src/Agentfile.yaml": "workSteps: [/demo-lost]\n",
    }
    corporate = {**home, "machine.yaml": "role: corporate\n"}
    # Only `day start` and `day run` read `work_checkouts` natively.
    plain = {**home, "settings.yaml": "timezone: Etc/UTC\n"}
    suggest = ["suggest", "--plugin", "demo", "--what", " Review  the\tacmeterm plan ", "--why", "the feed named it", "--accept", "nothing else", "--ref", "PROJ-123"]
    old_row = {"accept": "a", "at": "2026-11-01T09:00:00+00:00", "link": "", "origin": "plugin:demo", "plugin": "demo", "ref": "PROJ-123", "task": "", "what": "old", "why": "old"}
    planner = {"at": "2026-11-01T09:00:00+00:00", "task": "T-1"}
    rows = "".join(json.dumps(r, sort_keys=True) + "\n" for r in (old_row, planner))

    def case(name, args, files=home, **more):
        return {"name": name, "args": args, "files": files, "now": NOW, **more}

    first = [
        case("start", ["start"]),
        case("start-json", ["start", "--json"]),
        case("run", ["run"]),
        case("run-json", ["run", "--json"]),
        case("run-corporate", ["run", "--json"], corporate),
        case("check", ["check"], plain),
        case("check-json", ["check", "--json"], plain),
        case("check-terminal", ["check"], plain, terminal=True),
        case("end", ["end"], plain),
        case("update", ["update", "/demo-mail", "--status", "running"], plain),
        case("update-done", ["update", "/demo-notes", "--status", "done", "--summary", "Wrote the acmeterm notes."], plain),
        case("update-blocked", ["update", "/demo-mail", "--status", "blocked", "--needs-you", "Sign in to the acmeterm mail"], plain),
        case("update-unknown", ["update", "/demo-gone", "--status", "running"], plain),
        case("suggest-new", suggest),
        case("suggest-missing", ["suggest", "--plugin", "demo", "--what", " ", "--why", "w", "--accept", " "]),
        case("suggest-unknown", ["suggest", "--plugin", "other", "--what", "w", "--why", "y", "--accept", "a"]),
    ]
    # A plugin command in a subfolder, named by one of the owner's own steps.
    nested = {
        **home,
        "settings.yaml": "timezone: Etc/UTC\nwork_checkouts: []\nwork_steps: ['/team:review']\n",
        "plugins/demo/careerbrew-plugin.yaml": json.dumps({**manifest, "provides": {"skills": "skills", "commands": "commands"}}),
        "plugins/demo/commands/team/review.md": "---\ndescription: Review the team queue.\n---\nReview the queue.\n",
    }
    first.append(case("run-subfolder", ["run", "--json"], nested))
    # The normal daily order: the earlier commands run first, on the same home.
    morning = [["start"]]
    failed = {**home, "settings.yaml": "timezone: Etc/UTC\nwork_checkouts: []\nwork_signin_probe: /usr/bin/false\n"}
    for name, args, files, before in (
        ("check-after-start", ["check"], home, morning),
        ("check-json-after-start", ["check", "--json"], home, morning),
        ("end-after-start", ["end"], home, morning),
        ("check-after-failed-signin", ["check", "--json"], failed, morning),
        ("end-after-failed-signin", ["end"], failed, morning),
    ):
        first.append(case(name, args, files, before=before))
    # A long-running plugin step has no timeout; both steps have run for hours.
    long_steps = [steps[0], {**steps[1], "longRunning": True}]
    running = [{"step": s["step"], "status": "running", "started": f"{DAY}T05:00:00+00:00"} for s in steps]
    long_home = {
        **plain,
        "plugins/demo/careerbrew-plugin.yaml": json.dumps({**manifest, "work_steps": long_steps}),
        f"day/work-{DAY}.json": json.dumps({"day": DAY, "rows": running, "handled": {}}),
    }
    first.append(case("check-long-running", ["check"], long_home))
    first.append(case("check-json-long-running", ["check", "--json"], long_home))
    # Two sessions of the day before: one wrote its handoff, one did not.
    day_before = {"project": "Sample", "day": "2026-11-04", "started": "2026-11-04T09:00:00+00:00", "ended": "", "handoff": "", "handoff_link": "", "handoff_id": ""}
    sessions = [
        {**day_before, "id": "sess-done", "handoff": "Next: the review.", "handoff_at": "2026-11-04T16:00:00+00:00"},
        {**day_before, "id": "sess-open"},
    ]
    swept = {**home, "work/sessions.json": json.dumps({"sessions": sessions, "claims": []})}
    first.append(case("start-old-session", ["start"], swept))
    first.append(case("start-json-old-session", ["start", "--json"], swept))
    # The handed-off session stays open while its agent runs, and while it
    # holds a claim.
    handed = {**home, "work/sessions.json": json.dumps({"sessions": sessions[:1], "claims": []})}
    run = {"at": f"{DAY}T09:30:00+00:00", "agent": "claude-code", "run": "sess-done", "status": "running", "title": "Review", "url": "", "project": "Sample"}
    first.append(case("start-session-agent-runs", ["start"], {**handed, "work/agents/events.jsonl": json.dumps(run) + "\n"}))
    claim = {"resource": "pr:demo/demo#1", "session": "sess-done", "at": f"{DAY}T09:00:00+00:00", "until": f"{DAY}T12:00:00+00:00"}
    claimed = {**home, "work/sessions.json": json.dumps({"sessions": sessions[:1], "claims": [claim]})}
    first.append(case("start-session-claim", ["start"], claimed))
    # A clean preflight, so only the failed sign-in probe keeps the browser
    # step of the operator turn out of `ready`. A passed probe lets it in.
    clean = {
        **failed,
        "plugins/demo/careerbrew-plugin.yaml": json.dumps({**manifest, "work_steps": [{**steps[0], "operatorTurn": True}, steps[1]]}),
        "plugins/demo/skills/demo-mail/SKILL.md": "---\ndescription: Read mail.\n---\nRead the mail.\n",
        "../src/Agentfile.yaml": "workSteps: []\n",
    }
    signed_in = {**clean, "settings.yaml": clean["settings.yaml"].replace("/usr/bin/false", "/usr/bin/true")}
    done = json.dumps(
        {
            "at": "",
            "attempt": 0,
            "ended": "",
            "error_class": "",
            "link": "",
            "needs_you": "",
            "next": "",
            "retry": False,
            "seconds": None,
            "started": "",
            "status": "done",
            "step": "/careerbrew",
            "summary": "",
            "timed_out": False,
            "verify": "",
        },
        sort_keys=True,
    )
    edit = [f"day/work-{DAY}.json", '"rows": []', f'"rows": [{done}]']
    for name, files in (("check-browser-waits-for-signin", clean), ("check-browser-after-signin", signed_in)):
        first.append(case(name, ["check", "--json"], files, before=morning, edit=edit))
    # Yesterday's question from the plugin, rechecked by a command. The plugin
    # was added without `--allow-exec`, so the command must not run.
    question = {
        "id": "q-demo",
        "step": "/demo-notes",
        "text": "Is the demo page up?",
        "options": [],
        "pick": "",
        "createdAt": "2026-11-04T09:00:00+00:00",
        "recheck": "/usr/bin/touch <base>/marker",
        "source": "plugin:demo",
        "closed": "",
        "closedAt": "",
    }
    asked = {
        **home,
        "day/work-2026-11-04.json": json.dumps({"day": "2026-11-04", "handled": {}, "rows": [], "questions": [question]}),
        "day/handoff-2026-11-04.json": json.dumps({"items": [{"id": "q-demo", "section": "questions", "text": "Is the demo page up?", "question": "q-demo"}]}),
    }
    first.append(case("start-plugin-recheck", ["start", "--json"], asked))
    seeded = {**home, "day/suggestions.jsonl": rows}
    first.append(case("suggest-again", suggest, seeded))
    return first


def home_of(scratch, case):
    shutil.rmtree(scratch, ignore_errors=True)
    home = scratch / "data"
    home.mkdir(parents=True)
    for name, body in case["files"].items():
        (home / name).parent.mkdir(parents=True, exist_ok=True)
        (home / name).write_text(body.replace("<base>", str(scratch)))
    repository(scratch / "src", scratch)
    # Fixed stand-ins, so the shell checks read the same on every machine.
    for name, line in (("sed", "echo 'sed (GNU sed) 4.9'"), ("bash", "echo 5"), ("python3", "exit 0")):
        tool = scratch / "bin" / name
        tool.parent.mkdir(exist_ok=True)
        tool.write_text(f"#!/bin/sh\n{line}\n")
        tool.chmod(0o755)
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


def masked(text, scratch, tree):
    commit = subprocess.run(["git", "rev-parse", "--short=12", "HEAD"], cwd=tree, check=True, capture_output=True, text=True).stdout.strip()
    text = text.replace(str(tree), "<repo>").replace(str(scratch), "<base>")
    return text.replace(commit, "<commit>").replace(commit[:8], "<commit>")


def written(home, scratch, tree):
    """Every file the command left in the data folder, but logs, locks and the plugin's own."""
    out = {}
    for path in sorted(home.rglob("*")):
        name = path.relative_to(home).as_posix()
        if path.is_file() and not name.startswith(("logs/", "plugins")) and not name.endswith(".lock"):
            # `updated_at` is the wall clock, not `CAREERBREW_NOW`.
            out[name] = re.sub(r'("updated_at": ")[^"]*', r"\1<now>", masked(path.read_text(), scratch, tree))
    return out


def answer(tree, scratch, case):
    home = home_of(scratch, case)
    env = {
        "PATH": f"{scratch}/bin:/usr/bin:/bin",
        "HOME": str(scratch),
        "CAREERBREW_HOME": str(home),
        "CAREERBREW_KEY_FILE": str(scratch / "backup.key"),
        "CAREERBREW_NOW": case["now"],
        "CAREERBREW_ENCRYPT": "off",
        "CAREERBREW_NATIVE": "off",
        "CAREERBREW_EVENTS": "on",
        "DO_NOT_TRACK": "1",
        "SHELL": "/bin/sh",
        "PYTHONPATH": str(tree / "src"),
    }
    day = [sys.executable, "-m", "careerbrew", "day"]
    for step in case.get("before", []):
        subprocess.run([*day, *step], cwd=tree, env=env, capture_output=True, check=True)
    if "edit" in case:
        name, old, new = case["edit"]
        text = (home / name).read_text()
        assert text.count(old) == 1, f"{case['name']}: {old}"
        (home / name).write_text(text.replace(old, new))
    command = [*day, *case["args"]]
    if case.get("terminal"):
        code, stdout = on_terminal(command, cwd=tree, env=env)
    else:
        done = subprocess.run(command, cwd=tree, env=env, capture_output=True, text=True)
        code, stdout = done.returncode, done.stdout
        if "Traceback" in done.stderr:
            raise SystemExit(f"{case['name']}: {done.stderr}")
    events = []
    for path in sorted(home.glob("logs/*.jsonl")):
        for line in path.read_text().splitlines():
            row = json.loads(line)
            if row["event"] in EVENTS:
                events.append({key: row[key] for key in FIELDS if key in row})
    return {**case, "code": code, "stdout": masked(stdout, scratch, tree), "written": written(home, scratch, tree), "events": events}


def main():
    with tempfile.TemporaryDirectory() as temp:
        scratch = Path(temp).resolve()
        tree = scratch / "tree"
        tree.mkdir()
        export(PIN, tree)
        cases = [answer(tree, scratch / "home", case) for case in inputs()]
    out = ROOT / "crates/cbcli/tests/fixtures/day_plugin.json"
    out.write_text(json.dumps({"pin": PIN, "cases": cases}, indent=1, sort_keys=True) + "\n")
    print(out.relative_to(ROOT))


if __name__ == "__main__":
    main()
