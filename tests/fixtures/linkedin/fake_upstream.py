"""A fake LinkedIn MCP server for US-128 (never real LinkedIn).

It speaks newline-delimited JSON-RPC on stdio like the pinned upstream, lists every tool of that
release plus one new write tool, and answers each call with `called <name>`. It appends its argv,
the cookie-import and network opt-out environment it saw, and each call it received to the file FAKE_LINKEDIN_LOG.
`--login` and `--status` print one line and exit, like the upstream's terminal modes.

FAKE_LINKEDIN_MODE picks a failure (issue #681): `crash-on-call` exits with status 3 on the first
tools/call without answering it; `ignore-term` ignores SIGTERM and never exits on its own after
its stdin closes, like a stuck browser. It writes its pid to the log (`pid N`) so a test can check
that nothing is left running.
"""

from __future__ import annotations

import json
import os
import signal
import sys
import time

TOOLS = [
    "get_person_profile",
    "search_people",
    "connect_with_person",
    "get_sidebar_profiles",
    "get_my_profile",
    "get_company_profile",
    "get_company_posts",
    "search_companies",
    "get_company_employees",
    "get_job_details",
    "get_job_apply_url",
    "get_easy_apply_form",
    "search_jobs",
    "get_saved_jobs",
    "dismiss_job",
    "get_feed",
    "search_posts",
    "get_inbox",
    "get_conversation",
    "search_conversations",
    "archive_conversation",
    "send_message",
    "reply_to_conversation",
    "close_session",
    "get_session_status",
    "brand_new_write_tool",
]


def log(line: str) -> None:
    with open(os.environ["FAKE_LINKEDIN_LOG"], "a", encoding="utf-8") as fh:
        fh.write(line + "\n")


def main() -> int:
    args = sys.argv[1:]
    log("argv " + " ".join(args))
    seen = ("IMPORT_FROM_BROWSER", "AUTO_IMPORT_FROM_BROWSER", "LINKEDIN_MCP_REMOTE_TOOLS", "LINKEDIN_MCP_CHECK_FOR_UPDATES")
    log("env " + " ".join(f"{key}={os.environ.get(key, '<unset>')}" for key in seen))
    if "--login" in args:
        print("fake login: signed in to the dedicated profile")
        return 0
    if "--status" in args:
        print("fake status: session valid")
        return 0
    mode = os.environ.get("FAKE_LINKEDIN_MODE", "")
    if mode == "ignore-term":
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
    log(f"pid {os.getpid()}")
    for line in sys.stdin:
        if not line.strip():
            continue
        msg = json.loads(line)
        method, msg_id = msg.get("method"), msg.get("id")
        if method is None or msg_id is None:
            continue
        if method == "initialize":
            result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake-linkedin", "version": "0"}}
        elif method == "tools/list":
            result = {"tools": [{"name": name, "inputSchema": {"type": "object"}} for name in TOOLS]}
        elif method == "tools/call":
            name = msg["params"]["name"]
            log("call " + name)
            if mode == "crash-on-call":
                return 3
            result = {"content": [{"type": "text", "text": "called " + name}]}
        else:
            result = {}
        sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": msg_id, "result": result}) + "\n")
        sys.stdout.flush()
    while mode == "ignore-term":  # stuck: only SIGKILL ends it
        time.sleep(1)
    return 0


if __name__ == "__main__":
    sys.exit(main())
