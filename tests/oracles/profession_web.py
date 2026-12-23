"""Record what Python answers on `/api/jobs/profession` for made-up homes (#1280).

Run from the repository root; it runs the current tree:

    uv run python tests/oracles/profession_web.py

It writes `crates/web/tests/fixtures/profession.json`, which
`crates/web/tests/profession.rs` replays against the native route. Every name,
posting and number is made up. No request leaves the machine: the job boards,
O*NET and the exchange rates are replaced before `check` runs.
"""

import hashlib
import http.client
import json
import os
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "crates/web/tests/fixtures/profession.json"
NOW = "2026-11-20T09:00:00+00:00"
TOKEN = "synthetic-token-synthetic-token"
PATH = "/api/jobs/profession"
FROM_SOC, ML, DATA = "15-1252.00", "15-2051.00", "15-2051.01"
MEANINGS = [f"AI engineer=ai engineer,machine learning engineer@{ML}", f"Data scientist=data scientist@{DATA}"]
RECENT_MS = 1794000000000
OLD_MS = 1780000000000


def occupation(title, **knowledge):
    return {"title": title, "titles": [title], "education": {"2": 61.5, "3": 30}, "tools": ["Amazon Web Services AWS software", "Apache Kafka", "Docker", "Go"], "knowledge": knowledge}


TABLE = {
    FROM_SOC: occupation("Software Developers", **{"Computers and Electronics": 4.1, "Mathematics": 2.5}),
    ML: occupation("Data Scientists", **{"Computers and Electronics": 4.2, "Mathematics": 4.75, "English Language": 3.6}),
    DATA: occupation("Business Intelligence Analysts", **{"Computers and Electronics": 4.0, "Mathematics": 3.6, "Economics": 2.0}),
}


def job(n, company, title="AI Engineer", location="Toronto, ON, Canada", workplace="remote", text="", salary=None, posted=RECENT_MS, tiers=()):
    return {
        "source": "ashby",
        "company": company,
        "title": title,
        "url": f"https://jobs.example.com/{n}",
        "location": location,
        "workplace": workplace,
        "text": text,
        "posted_ms": posted,
        "salary": salary,
        "pay_tiers": list(tiers),
    }


def cad(low, high, currency="CAD"):
    return {"min": low, "max": high, "currency": currency}


REPLY = {
    "boards": [{"name": "Example Boards", "provider": "ashby", "read": 9, "error": ""}, {"name": "Broken Board", "provider": "ashby", "read": 0, "error": "404"}],
    "postings": [
        job(1, "Northwind Sample", title="AI Engineer, Développement", text="Requirements:\n- Bachelor's degree\n- Python, AWS and Docker", salary=cad(150000, 190000)),
        job(2, "Northwind Sample Inc.", text="Python and Apache Kafka", posted=OLD_MS),
        job(3, "Zebrafinch Sample", title="AI Engineer (Canada)", text="Master's or PhD in Computer Science or Génie logiciel. Docker.", location="Remote - Canada", salary=cad(100000, 120000, "USD")),
        job(4, "Zebrafinch Sample", title="AI Engineer, Toronto", text="Master's or PhD in Computer Science", location="Toronto, Canada"),
        job(5, "Café Sample", title="Machine Learning Engineer", text="PhD in Physics required. Go services.", tiers=[{**cad(210000, 260000), "region": "Canada"}, {**cad(230000, 300000, "USD"), "region": "United States"}]),
        job(6, "Fabrikam Sample", title="Data Scientist", text="College diploma. Salary: $90,000 - $110,000 per year.", posted=None),
        job(7, "Tailspin Sample", title="Data Scientist", text="This role is open only to candidates in the United States. Bachelor's degree. Kafka.", salary=cad(130000, 160000)),
        job(8, "Far Sample", location="Remote - US", text="Python"),
        job(9, "Quiet Sample", title="Machine Learning Engineer", text="", workplace="", location="Vancouver, BC"),
        # Python casefolds a final sigma, so each pair is one job.
        job(10, "Sigma Sample", title="AI Engineer ΟΣ", text="Bachelor's degree. Docker."),
        job(11, "Sigma Sample", title="AI Engineer οσ", text="Bachelor's degree. Docker."),
        job(12, "ΟΔΟΣ Sample", text="Bachelor's degree. Kafka."),
        job(13, "οδοσ Sample", text="Bachelor's degree. Kafka."),
        # Python's \w drops a combining accent, so this pair is one job too.
        job(14, "Accent Sample", title="AI Engineer De\u0301veloppement", text="Bachelor's degree. Docker."),
        job(15, "Accent Sample", title="AI Engineer De veloppement", text="Bachelor's degree. Docker."),
    ],
    "hn": [{"company": "Orange Sample", "text": "Orange Sample | AI Engineer | Remote (Canada) | CA$140,000 - CA$170,000", "url": "https://news.example.com/1", "month": "2026-11"}],
    "hn_months": ["2026-11"],
}

PROFILE = "name: Synthetic Person\nskills:\n  python: 4\n  Docker: 2\n"
INPUTS = "education: bachelor\ncurrency: CAD\npay_floor: 120000.0\ncurrent_base: 135000.0\n"
APPLICATIONS = "".join(json.dumps({"company": f"Past Sample {n}", "tier": "practice", "stage": "screen" if n < 3 else "applied", "at": "2026-09-01T10:00:00+00:00"}) + "\n" for n in range(12))
FILLED = {
    ".plaintext": "",
    "profile.yaml": PROFILE,
    "jobs/profession.yaml": INPUTS,
    "jobs/preferences-2027.yaml": "current_pay_cad_year: 140000\n",
    "jobs/applications.jsonl": APPLICATIONS,
}


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def child(case_file):
    """One home: build it, ask Python over HTTP, and write what it said."""
    case = json.loads(Path(case_file).read_text())
    home = Path(os.environ["CAREERBREW_HOME"])
    for name, body in case["files"].items():
        (home / name).parent.mkdir(parents=True, exist_ok=True)
        (home / name).write_text(body, encoding="utf-8")

    from careerbrew import server, store, vault
    from careerbrew.jobs import profession

    profession.occupations = lambda fresh=False: TABLE
    profession._rates = lambda: {"CAD": 1.0, "USD": 0.72, "EUR": 0.62}
    for target, source in case["reports"]:
        profession.check(source, target, "CA", "any" if source == "analyst" else "remote", MEANINGS, reader=lambda _q, _f: json.loads(json.dumps(REPLY)))
    for name, body in case["after"].items():
        store.write_text(home / name, body)
    for command in case["commands"]:
        subprocess.run([sys.executable, "-m", "careerbrew", *command], cwd=ROOT, check=True, capture_output=True)

    # The home as the replay starts from it: plain text, with the repository path taken out.
    skip = ("logs/", "cache/")
    files = {}
    for path in sorted(home.rglob("*")):
        name = path.relative_to(home).as_posix()
        if path.is_file() and not name.startswith(skip) and not name.endswith(".lock") and name != "backup.key":
            files[name] = path.read_text(encoding="utf-8").replace(str(ROOT), "<repo>")
    if case["sealed"]:
        (home / ".plaintext").unlink()
        vault.encrypt_all()

    srv = server.make_server(0, TOKEN)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    port = srv.server_address[1]
    log = home / "logs/events.jsonl"

    def events(since):
        rows = [json.loads(line) for line in log.read_text().splitlines()[since:]] if log.exists() else []
        kept = ("event", "action", "rows", "meanings", "checked", "rules", "route", "status", "cached")
        return [{k: r[k] for k in kept if k in r} for r in rows if r["event"] in ("jobs.profession", "web.act", "web.api")]

    def ask(method, body=None):
        since = len(log.read_text().splitlines()) if log.exists() else 0
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
        conn.request(method, PATH, body=body, headers={"X-Careerbrew-Token": TOKEN})
        reply = conn.getresponse()
        text = reply.read().decode()
        answer = {"method": method, "body": body, "status": reply.status, "want": text, "cache": reply.getheader("X-Careerbrew-Cache"), "events": events(since)}
        conn.close()
        return answer

    steps = []

    def post(body):
        steps.append(ask("POST", json.dumps(body)))
        saved = sorted((home / "jobs/profession").glob("*.json"))
        steps[-1]["reports"] = {p.name: digest(store.read_text(p)) for p in saved}
        # One home keeps every answer readable; the others keep its digest.
        if case["sealed"] or not case["whole"]:
            if steps[-1]["status"] == 200:
                steps[-1]["want_sha256"] = digest(steps[-1].pop("want"))

    def get():
        steps.append(ask("GET"))
        return json.loads(steps[-1]["want"]) if steps[-1]["status"] == 200 else None

    def mark(rule, letters, **more):
        report = json.loads(ask("GET")["want"])["report"]
        rows = next(s["rows"] for s in report["samples"] if s["rule"] == rule)
        post({"action": "label", "rule": rule, "marks": {r["id"]: letters[i % len(letters)] for i, r in enumerate(rows)}, **more})

    shown = get()
    for body in case["posts"]:
        post(body)
    if shown and shown["report"]:
        rules = [s["rule"] for s in shown["report"]["samples"]]
        post({"action": "label", "rule": rules[0], "marks": {}})
        post({"action": "label", "rule": rules[0], "marks": {"no-such-row": "r"}})
        post({"action": "label", "rule": "no-such-rule", "marks": {"no-such-row": "r"}})
        post({"action": "label", "id": "no-such-report", "rule": rules[0], "marks": {}})
        post({"action": "label", "rule": rules[0], "marks": {shown["report"]["samples"][0]["rows"][0]["id"]: "x"}})
        for rule in rules[: case["marks"]]:
            mark(rule, "r")
        if case["marks"] >= len(rules):
            mark("ask-first", "w")
            mark(rules[0], "-r")
            mark(rules[0], "r", id=shown["report"]["id"])
            mark("education", "rrw")
            mark("pay", "w")
            mark("pay", "r")
            mark("education", "w")
            mark(rules[0], "w")
    get()
    srv.shutdown()
    Path(case_file).write_text(json.dumps({"files": files, "steps": steps}))


def homes():
    two = [["AI engineer", "analyst"], ["AI engineer", "software developer"]]
    one = two[1:]
    base = {"reports": [], "after": {}, "commands": [], "sealed": False, "posts": [], "marks": 0, "whole": False}
    unknown = [{}, {"action": "erase"}, {"action": "label"}, {"action": "label", "rule": "pay", "marks": {"a": "r"}}]
    terms = {"sensitive-terms.txt": "zebrafinch\n"}
    return {
        "new": {**base, "files": {".plaintext": ""}, "posts": unknown},
        "inputs-only": {**base, "files": FILLED, "posts": unknown[:2]},
        "filled": {**base, "files": FILLED, "reports": one, "after": terms, "marks": 99, "whole": True},
        "two-reports": {**base, "files": FILLED, "reports": two, "marks": 2},
        "assumed": {**base, "files": {".plaintext": ""}, "reports": one, "marks": 99},
        "sealed": {**base, "files": FILLED, "reports": one, "after": terms, "sealed": True, "marks": 3},
        "plugin": {**base, "files": FILLED, "reports": one, "commands": [["plugin", "add", "tests/fixtures/plugin-acme"]], "marks": 3},
        "far-zone": {**base, "files": FILLED, "reports": one, "tz": "Pacific/Kiritimati", "marks": 2},
        "team": {**base, "files": FILLED, "reports": one, "commands": [["plugin", "add", "tests/fixtures/plugin-1249-team"]], "marks": 2},
        "damaged": {**base, "files": {".plaintext": "", "jobs/profession/broken.json": "{"}},
    }


def main():
    out = {}
    for name, case in homes().items():
        with tempfile.TemporaryDirectory() as temp:
            scratch = Path(temp).resolve()
            (scratch / "data").mkdir()
            case_file = scratch / "case.json"
            case_file.write_text(json.dumps(case))
            env = {
                "PATH": os.environ["PATH"],
                "HOME": str(scratch),
                "TZ": case.get("tz", "UTC"),
                "PYTHONPATH": str(ROOT / "src"),
                "CAREERBREW_HOME": str(scratch / "data"),
                "CAREERBREW_KEY_FILE": str(scratch / "backup.key"),
                "CAREERBREW_NOW": NOW,
                "CAREERBREW_NATIVE": "off",
                "CAREERBREW_EVENTS": "on",
                "DO_NOT_TRACK": "1",
            }
            subprocess.run([sys.executable, __file__, str(case_file)], cwd=ROOT, env=env, check=True)
            zone = {"tz": case["tz"]} if "tz" in case else {}
            out[name] = {"sealed": case["sealed"], **zone, **json.loads(case_file.read_text())}
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps({"now": NOW, "homes": out}, indent=1) + "\n", encoding="utf-8")
    print(OUT.relative_to(ROOT))


if __name__ == "__main__":
    if len(sys.argv) > 1:
        child(sys.argv[1])
    else:
        main()
