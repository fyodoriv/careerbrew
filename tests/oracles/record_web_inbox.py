"""Record what `server.post` answers, writes and logs for the inbox decisions, on synthetic homes.

Run from the repository root:

    uv run python tests/oracles/record_web_inbox.py

It writes `crates/cbcli/tests/fixtures/web_inbox.json`, which `crates/cbcli/tests/web_inbox.rs` replays against `careerbrew-native __web-inbox` (#1280).
"""

import json
import re
import subprocess
import sys
import tempfile
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "crates/cbcli/tests/fixtures/web_inbox.json"
GROUP_FIXTURE = FIXTURE.with_name("web_inbox_group_after_dismiss.json")
# A clock with no offset: the native day log reads it in every zone.
NOW = datetime(2026, 11, 20, 10, 0).isoformat(timespec="minutes")

# Four alike agent tasks (one group) and one question.
SEED = """
import sys
from careerbrew.day import inbox
from careerbrew.work import priorities
term = sys.argv[1]
priorities.add(f"write the {term} doc", 3, 3, 1.0, [], source="user")
for word in ("alpha", "beta", "gamma", "delta"):
    inbox.offer_task(priorities.add(f"{term} agent step {word}", 2, 2, 1.0, [], source="agent", why=f"{term} follow up"))
with inbox._locked():
    inbox._offer({"id": "question-synthetic", "type": "question", "kind": "impact", "text": "What changed?", "why": "impact", "data": {"title": f"write the {term} doc"}})
"""
GROUP = "from careerbrew.day import inbox; import json; print(json.dumps([[i['id'], i.get('group')] for i in inbox.open_items() if i['kind'] == 'agent-task']))"
POST = """
import json, sys
from careerbrew import server
try:
    body = server._encode(server.post(sys.argv[1], json.loads(sys.argv[2]))).decode()
    print(200)
except server.ApiError as exc:
    print(int(exc.status))
    body = str(exc)
sys.stdout.write(body)
"""


def environment(root: Path) -> dict[str, str]:
    for folder in ("data", "home", "keys", "tmp"):
        (root / folder).mkdir(parents=True, exist_ok=True)
    return {
        "HOME": str(root / "home"),
        "CAREERBREW_HOME": str(root / "data"),
        "TMPDIR": str(root / "tmp"),
        "CAREERBREW_KEY_FILE": str(root / "keys" / "backup.key"),
        "CAREERBREW_EVENTS": "on",
        "CAREERBREW_LLM": "off",
        "CAREERBREW_NOTIFY": "off",
        "CAREERBREW_NATIVE": "off",
        "CAREERBREW_NOW": NOW,
        "DO_NOT_TRACK": "1",
        "PYTHONHASHSEED": "0",
        "TZ": "UTC",
        "LC_ALL": "C",
        "PATH": "/usr/bin:/bin",
    }


def python(code: str, env: dict[str, str], *args: str) -> str:
    done = subprocess.run([sys.executable, "-B", "-c", code, *args], cwd=ROOT, env=env, capture_output=True, text=True, check=False)  # noqa: S603
    if done.returncode:
        raise RuntimeError(done.stderr[-3000:])
    return done.stdout


def files(data: Path) -> dict[str, str]:
    return {str(p.relative_to(data)): p.read_text(encoding="utf-8") for p in sorted(data.rglob("*")) if p.is_file() and "logs" not in p.parts and not p.name.endswith(".lock")}


def events(data: Path) -> list[dict[str, object]]:
    log = data / "logs" / "events.jsonl"
    rows = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
    return [{k: v for k, v in row.items() if k not in ("ts", "ms", "v")} for row in rows]


def still(answer: str) -> str:
    """The draft's save time comes from the file clock, so no record holds it."""
    return re.sub(r'"updated_at": "[^"]*"', '"updated_at": "<saved>"', answer)


def write(data: Path, held: dict[str, str]) -> None:
    for name, text in held.items():
        (data / name).parent.mkdir(parents=True, exist_ok=True)
        (data / name).write_text(text, encoding="utf-8")


def ranked_accepts(base: Path, home: dict[str, object]) -> list[dict[str, object]]:
    settings = "timezone: Etc/UTC\nproject_priority: ['sync=sync**']\n"
    projects = "projects:\n  sync-queue:\n    kind: project\n    title: Synthetic project\n    tasks: [t002]\n    sources:\n    - {kind: url, ref: 'https://example.com/synthetic-source', reference: false}\n"
    path = f"/api/inbox/{home['ids'][0]}/accept"  # type: ignore[index]
    cases = []
    for name, changes in (
        ("ranked-project", {"settings.yaml": settings, "work/projects.yaml": projects}),
        ("empty-projects", {"work/projects.yaml": "projects: {}\n"}),
    ):
        root = base / name
        env = environment(root)
        data = root / "data"
        write(data, home["files"])  # type: ignore[arg-type]
        write(data, changes)
        status, _, answer = python(POST, env, path, "{}").partition("\n")
        cases.append(
            {
                "name": name,
                "path": path,
                "before": changes,
                "status": int(status),
                "answer": still(answer),
                "files": files(data),
                "events": events(data),
            }
        )
    return cases


def reopen_case(base: Path, home: dict[str, object]) -> dict[str, object]:
    root = base / "reopen"
    env = environment(root)
    data = root / "data"
    write(data, home["files"])  # type: ignore[arg-type]
    item_id = home["ids"][0]  # type: ignore[index]
    path = data / "day" / "inbox.json"
    inbox = json.loads(path.read_text(encoding="utf-8"))
    item = next(item for item in inbox["items"] if item["id"] == item_id)
    item.update(status="expired", expired={"at": NOW}, maybe_done={"score": 1})
    path.write_text(json.dumps(inbox), encoding="utf-8")
    status, _, answer = python(POST, env, f"/api/inbox/{item_id}/reopen", "{}").partition("\n")
    return {"status": int(status), "answer": still(answer), "files": files(data), "events": events(data)}


def group_after_dismiss(base: Path, home: dict[str, object]) -> dict[str, object]:
    root = base / "group-after-dismiss"
    env = environment(root)
    data = root / "data"
    original = home["files"]
    ids = home["ids"]
    write(data, original)  # type: ignore[arg-type]
    python("import sys; from careerbrew.day import inbox; inbox.dismiss(sys.argv[1])", env, ids[0])  # type: ignore[index]
    before = {path: text for path, text in files(data).items() if original.get(path) != text}  # type: ignore[attr-defined]
    route = f"/api/inbox-group/{home['group']}/dismiss"
    body = {"yes": True, "ids": ids[:2]}  # type: ignore[index]
    status, _, answer = python(POST, env, route, json.dumps(body)).partition("\n")
    return {"route": route, "body": body, "before": before, "status": int(status), "answer": still(answer), "files": files(data), "events": events(data)}


def main() -> None:
    record: dict[str, object] = {"now": NOW, "homes": {}, "cases": []}
    with tempfile.TemporaryDirectory() as folder:
        base = Path(folder)
        for name, term in (("plain", "synthetic"), ("private-term", "Acme")):
            env = environment(base / name)
            data = base / name / "data"
            write(data, {".plaintext": "", **({"sensitive-terms.txt": "acme\n"} if name == "private-term" else {})})
            python(SEED, env, term)
            rows = json.loads(python(GROUP, env))
            record["homes"][name] = {"files": files(data), "ids": [row[0] for row in rows], "group": rows[0][1]}  # type: ignore[index]
        for name, home in record["homes"].items():  # type: ignore[attr-defined]
            ids, group = home["ids"], home["group"]
            cases = [
                ("accept", f"/api/inbox/{ids[0]}/accept", {}),
                ("dismiss", f"/api/inbox/{ids[0]}/dismiss", {}),
                ("answer", "/api/inbox/question-synthetic/answer", {"text": "  cut   the synthetic wait  "}),
                ("group-accept", f"/api/inbox-group/{group}/accept", {"yes": True, "ids": ids[:2]}),
                ("group-dismiss", f"/api/inbox-group/{group}/dismiss", {"yes": True, "ids": ids}),
            ]
            if name == "plain":
                cases += [
                    ("empty-answer", "/api/inbox/question-synthetic/answer", {"text": " "}),
                    ("unknown-item", "/api/inbox/nobody/dismiss", {}),
                    ("group-unconfirmed", f"/api/inbox-group/{group}/dismiss", {"ids": ids}),
                    ("group-no-ids", f"/api/inbox-group/{group}/accept", {"yes": True, "ids": []}),
                    ("question-accept", "/api/inbox/question-synthetic/accept", {}),
                ]
            for case, path, body in cases:
                root = base / f"{name}-{case}"
                env = environment(root)
                write(root / "data", home["files"])
                status, _, answer = python(POST, env, path, json.dumps(body)).partition("\n")
                record["cases"].append(  # type: ignore[attr-defined]
                    {
                        "name": f"{name}/{case}",
                        "home": name,
                        "path": path,
                        "body": body,
                        "status": int(status),
                        "answer": still(answer),
                        "files": files(root / "data"),
                        "events": events(root / "data"),
                    }
                )
        plain = record["homes"]["plain"]  # type: ignore[index]
        record["ranked_accepts"] = ranked_accepts(base, plain)
        record["reopen"] = reopen_case(base, plain)
        group = group_after_dismiss(base, plain)
    FIXTURE.write_text(json.dumps(record, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    GROUP_FIXTURE.write_text(json.dumps(group, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
