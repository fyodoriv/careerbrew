"""Record Python HTTP replies for US-131. Run uv run python tests/oracles/record_profession.py."""

import http.client
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "tests/fixtures"
ROUTE = "/api/jobs/profession"
TOKEN = "synthetic-token"
QUESTION = {
    "action": "check",
    "from": "software developer",
    "to": "AI engineer",
    "country": "CA",
    "place": "remote",
    "meanings": ["AI engineer=ai engineer@15-2051.00"],
    "me": {"education": "bachelor", "pay_floor": "150000", "current_base": "160000"},
}
INPUTS = {
    "machine.yaml": "role: personal\n",
    "settings.yaml": "timezone: America/Toronto\n",
    "profile.yaml": "skills: {python: 4}\n",
}


def record(scratch):
    data = scratch / "data"
    home = scratch / "home"
    home.mkdir()
    checkout = scratch / "career-ops"
    shutil.copytree(FIXTURES / "profession/career-ops", checkout)
    path = os.environ["PATH"]
    os.environ.clear()
    os.environ.update(
        PATH=path,
        HOME=str(home),
        TZ="America/Toronto",
        DO_NOT_TRACK="1",
        CAREERBREW_HOME=str(data),
        CAREERBREW_KEY_FILE=str(scratch / "key"),
        CAREERBREW_NOW="2026-12-21T10:00",
        CAREERBREW_CAREER_OPS_DIR=str(checkout),
        CAREERBREW_HTTP_FIXTURES=str(FIXTURES / "http"),
    )
    for name, content in {**INPUTS, ".plaintext": ""}.items():
        file = data / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(content, encoding="utf-8")

    from careerbrew import server

    srv, thread = server.serve_in_thread(0, TOKEN)
    port = srv.server_address[1]

    def ask(method, body=None):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
        try:
            conn.request(method, ROUTE, None if body is None else json.dumps(body), {"X-Careerbrew-Token": TOKEN})
            reply = conn.getresponse()
            return {"status": reply.status, "body": reply.read().decode()}
        finally:
            conn.close()

    def compare(cases, name, body=None):
        reply = ask("GET" if body is None else "POST", body)
        cases.append({"name": name, "request": body, "reply": reply})
        return reply

    try:
        cases = []
        compare(cases, "empty GET")
        compare(cases, "empty POST", {"action": "label", "rule": "openings:ai-engineer", "marks": {"missing": "r"}})
        checked = compare(cases, "new POST check", QUESTION)
        assert checked["status"] == 200, checked
        report = json.loads(checked["body"])["report"]
        path = f"jobs/profession/{report['id']}.json"
        initial = json.loads((data / path).read_text(encoding="utf-8"))
        public = {k: v for k, v in initial.items() if k not in ("private", "labels", "result")}
        compare(cases, "saved GET")
        for sample in report["samples"]:
            if sample["rows"]:
                body = {"action": "label", "rule": sample["rule"], "marks": {row["id"]: "r" for row in sample["rows"]}}
                assert compare(cases, f"mark {sample['rule']}", body)["status"] == 200
        compare(cases, "checked GET")
        compare(cases, "stale mark", {"action": "label", "rule": "pay", "marks": {"retired": "r"}})
        (data / path).write_text("{", encoding="utf-8")
        compare(cases, "damaged GET")
        compare(cases, "damaged POST", {"action": "label", "rule": "pay", "marks": {"missing": "r"}})
        return {"files": INPUTS, "path": path, "public": public, "cases": cases}
    finally:
        srv.shutdown()
        srv.server_close()
        thread.join()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as scratch:
        packet = record(Path(scratch))
    target = ROOT / "crates/web/tests/fixtures/profession-check.json"
    target.write_text(json.dumps(packet, indent=2, ensure_ascii=True) + "\n", encoding="utf-8")
    print(f"Recorded {len(packet['cases'])} synthetic replies", file=sys.stderr)
