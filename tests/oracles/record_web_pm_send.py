"""Record what the Python web server answers, sends, writes and logs for `POST /api/pm/send`, on synthetic homes.

Run from the repository root:

    uv run python tests/oracles/record_web_pm_send.py

It writes `crates/cbcli/tests/fixtures/web_pm_send.json`, which `crates/cbcli/tests/web_pm_send.rs` replays (#1280).
No request leaves the machine: a fake opener stands where `connectors.http_json` opens the URL, and keeps the bytes.
"""

import json
import re
import subprocess
import sys
import tempfile
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "crates/cbcli/tests/fixtures/web_pm_send.json"
NOW = datetime(2026, 11, 20, 10, 0).isoformat(timespec="minutes")
SETTINGS = "pm_slack: '#synthetic'\n"
SLACK = "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n"
SENT = {"json": {"ok": True, "channel": "C0SYNTH01", "ts": "1700000000.000100"}}


def one(text: str, reply: dict[str, object], to: object = "#synthetic", **more: object) -> dict[str, object]:
    """One post; `to` is the destination the page showed, None for a page that sends none."""
    named = {} if to is None else {"to": to}
    return {"body": {"text": text, **named, **more}, "reply": reply}


POST = """
import http.client, io, json, sys, threading, urllib.error
from careerbrew import connectors, server

posts, sent, out = json.loads(sys.argv[1]), [], []
reply = {}

def opener(request, timeout=30):
    sent.append(request.data.decode())
    if "status" in reply:
        raise urllib.error.HTTPError(request.full_url, reply["status"], "Internal Server Error", {}, None)
    return io.BytesIO((reply["raw"] if "raw" in reply else json.dumps(reply["json"])).encode())

connectors.open_url = opener
with server.make_server(0, "synthetic-token") as http_server:
    threading.Thread(target=http_server.serve_forever, daemon=True).start()
    for post in posts:
        reply.clear()
        reply.update(post["reply"])
        sent.clear()
        client = http.client.HTTPConnection("127.0.0.1", http_server.server_address[1], timeout=30)
        client.request("POST", post.get("path", "/api/pm/send"), json.dumps(post["body"]), {"X-Careerbrew-Token": "synthetic-token", "Content-Type": "application/json"})
        response = client.getresponse()
        out.append({**post, "status": response.status, "answer": response.read().decode(), "sent": list(sent)})
    http_server.shutdown()
print(json.dumps(out))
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
        "CAREERBREW_POSTHOG_KEY": "",
        "CB_SYNTH_SLACK": "synthetic",
        "HTTPS_PROXY": "http://127.0.0.1:9",
        "DO_NOT_TRACK": "1",
        "PYTHONHASHSEED": "0",
        "TZ": "UTC",
        "LC_ALL": "C",
        "PATH": "/usr/bin:/bin",
    }


def write(data: Path, held: dict[str, str]) -> None:
    for name, text in held.items():
        (data / name).parent.mkdir(parents=True, exist_ok=True)
        (data / name).write_text(text, encoding="utf-8")


def still(text: str) -> str:
    """The outcome revision is a random token on both sides."""
    return re.sub(r'("revision": ?")[0-9a-f]{32}"', r'\1<random>"', text)


def files(data: Path) -> dict[str, str]:
    return {str(p.relative_to(data)): still(p.read_text(encoding="utf-8")) for p in sorted(data.rglob("*")) if p.is_file() and "logs" not in p.parts and not p.name.endswith(".lock")}


def events(data: Path) -> list[dict[str, object]]:
    """The send's own rows: the server's `web.*` rows belong to the front."""
    log = data / "logs" / "events.jsonl"
    rows = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
    return [{k: v for k, v in row.items() if k not in ("ts", "ms", "v")} for row in rows if str(row.get("event", "")).startswith(("day.", "secret."))]


def main() -> None:
    plain = {".plaintext": "", "settings.yaml": SETTINGS, "work/connectors.yaml": SLACK}
    refused = {"json": {"ok": False, "error": "not_in_channel"}}
    cases = [
        ("sent", plain, [one("  the synthetic update\n", SENT)]),
        ("non-ascii", plain, [one('Zo\u00eb said "done" \U0001f680\ttab \\ \x7f', SENT)]),
        (
            "installed-slack-source",
            {
                ".plaintext": "",
                "settings.yaml": SETTINGS + "project_priority: ['Synthetic=PLAN-*']\n",
                "plugins.lock.json": json.dumps({"plugins": {"sample": {"name": "sample", "version": "1.0.0", "origin": "plugin:sample"}}}),
                "plugins/sample/careerbrew-plugin.yaml": "name: sample\nversion: 1.0.0\nprovides: {evidence_sources: sources.yaml}\n",
                "plugins/sample/sources.yaml": "sources:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n",
            },
            [one("Shipped [PLAN-3](https://example.com/browse/PLAN-3) after NOTE-9 review", SENT)],
        ),
        (
            "linked-localized-update",
            plain | {"settings.yaml": SETTINGS + "project_priority: null\n"},
            [
                one("\x1cZoë#42 checked [#١٢](https://example.com/12)\u2028Ready.\x1f", SENT),
            ],
        ),
        (
            "draft-save-refuse-reset",
            plain,
            [
                {"path": "/api/pm/draft", "body": {"day": "2026-11-20", "text": "Zoë#42 checked [#١٢](https://example.com/12)\u2028Ready."}, "reply": SENT},
                {"path": "/api/pm/draft", "body": {"day": "2026-11-20", "text": "Ready.\u2028See #١٢"}, "reply": SENT},
                {"path": "/api/pm/draft", "body": {"day": "2026-11-20", "text": "\x1f"}, "reply": SENT},
            ],
        ),
        (
            "draft-day-forms",
            plain,
            [
                {"path": "/api/pm/draft", "body": {"day": "20261120", "text": "Compact date draft."}, "reply": SENT},
                {"path": "/api/pm/draft", "body": {"day": "2026-W47-5", "text": "Week date draft."}, "reply": SENT},
                {"path": "/api/pm/draft", "body": {"day": "2026-W99-5", "text": "Invalid date draft."}, "reply": SENT},
            ],
        ),
        (
            "unlinked-localized-update",
            plain,
            [
                one("Ready.\u2028  See #١٢", SENT) | {"path": "/api/pm/send"},
            ],
        ),
        ("no-receipt", plain, [one("update", {"json": {"ok": True}})]),
        ("refused-then-sent", plain, [one("update", refused), one("update", SENT)]),
        ("refused-without-error", plain, [one("update", {"json": {"ok": False}})]),
        ("not-json", plain, [one("update", {"raw": "<html>synthetic</html>"})]),
        ("open-brace", plain, [one("update", {"raw": "{"})]),
        ("json-list", plain, [one("update", {"raw": "[1]"})]),
        ("json-number", plain, [one("update", {"raw": "5"})]),
        ("http-error-then-again", plain, [one("update", {"status": 500}), one("update", SENT), one("update", SENT, again=True)]),
        ("twice", plain, [one("update", SENT), one(" update ", SENT), one("another", SENT)]),
        ("shown-target", plain, [one("update", SENT, to=" #synthetic ")]),
        ("changed-target", plain, [one("update", SENT, to="#old-channel")]),
        ("no-shown-target", plain, [one("update", SENT, to=None)]),
        ("shown-target-number", plain, [one("update", SENT, to=5)]),
        ("refused-resend-keeps-the-mark", plain, [one("update", SENT), one("update", refused, again=True), one("update", SENT)]),
        ("empty", plain, [one(" \n", SENT)]),
        ("no-target", {".plaintext": "", "work/connectors.yaml": SLACK}, [one("update", SENT)]),
        ("not-connected", {".plaintext": "", "settings.yaml": SETTINGS}, [one("update", SENT)]),
        ("sources-first", plain | {"work/sources.yaml": "sources:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n", "work/connectors.yaml": "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_UNSET'}\n"}, [one("update", SENT)]),
    ]
    record: dict[str, object] = {"now": NOW, "cases": []}
    with tempfile.TemporaryDirectory() as folder:
        for name, home, posts in cases:
            root = Path(folder) / name
            env = environment(root)
            write(root / "data", home)
            done = subprocess.run([sys.executable, "-B", "-c", POST, json.dumps(posts)], cwd=ROOT, env=env, capture_output=True, text=True, check=False)  # noqa: S603
            if done.returncode:
                raise RuntimeError(done.stderr[-3000:])
            got = json.loads(done.stdout.splitlines()[-1])
            record["cases"].append({"name": name, "home": home, "posts": got, "files": files(root / "data"), "events": events(root / "data")})  # type: ignore[attr-defined]
    FIXTURE.write_text(json.dumps(record, indent=1, sort_keys=True) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
