"""US-128 (issue #554): the read-only LinkedIn MCP proxy. A fake upstream only, never real LinkedIn."""

from __future__ import annotations

import io
import json
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

import pytest

from careerbrew import linkedin_mcp as lm
from careerbrew import machine

FIXTURES = Path(__file__).resolve().parents[1] / "fixtures" / "linkedin"
CONVERSATION_READERS = ("get_inbox", "get_conversation", "search_conversations")
CANARY = "CANARY-LINKEDIN-ARG-7Q"


class Recorder(io.StringIO):
    def messages(self) -> list[dict]:
        return [json.loads(line) for line in self.getvalue().splitlines() if line.strip()]


def _proxy(**kw) -> tuple[lm.Proxy, Recorder, Recorder]:
    client, upstream = Recorder(), Recorder()
    return lm.Proxy(client, upstream, **kw), client, upstream


def _call(msg_id: int, name: str, args: dict | None = None) -> str:
    return json.dumps({"jsonrpc": "2.0", "id": msg_id, "method": "tools/call", "params": {"name": name, "arguments": args or {"text": CANARY}}})


@pytest.fixture
def fake(tmp_path, monkeypatch, native_fixture_tool):
    log = tmp_path / "fake.log"
    monkeypatch.setenv("FAKE_LINKEDIN_LOG", str(log))
    monkeypatch.setenv("CAREERBREW_LINKEDIN_UPSTREAM", native_fixture_tool("fake-upstream"))
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "xdg"))
    monkeypatch.setenv("CAREERBREW_LINKEDIN_MIN_GAP", "0")
    return log


def test_the_lists_match_the_pinned_release_and_never_overlap():
    assert len(lm.ALLOWED_TOOLS) == 11
    assert not lm.ALLOWED_TOOLS & lm.BLOCKED_TOOLS
    assert {"send_message", "reply_to_conversation", "connect_with_person", "submit_easy_apply", "save_job", "dismiss_job"} <= lm.BLOCKED_TOOLS
    assert lm.UPSTREAM_VERSION.count(".") == 2 and "latest" not in lm.UPSTREAM_VERSION


def _recorded() -> dict:
    return json.loads((FIXTURES / f"tools-list-{lm.UPSTREAM_VERSION}.json").read_text(encoding="utf-8"))


def test_every_allowed_tool_is_read_only_in_the_pinned_release():
    """Issue #679: a pin move needs a new recorded tool list, and every allowed read tool must carry readOnlyHint there."""
    recorded = _recorded()
    assert recorded["upstream"] == lm.UPSTREAM_PACKAGE and recorded["version"] == lm.UPSTREAM_VERSION
    annotations = {t["name"]: t.get("annotations", {}) for t in recorded["tools"]}
    assert lm.ALLOWED_TOOLS <= annotations.keys(), "an allowed tool is missing from the pinned release"
    read_only = {name for name, a in annotations.items() if a.get("readOnlyHint") is True}
    assert lm.ALLOWED_TOOLS - lm.SESSION_TOOLS <= read_only
    assert lm.SESSION_TOOLS <= lm.ALLOWED_TOOLS


def test_every_tool_the_pinned_release_marks_as_changing_state_is_blocked_by_name():
    """A tool without readOnlyHint (session tools aside) gets the read-only refusal, not just the hidden one."""
    changes = {t["name"] for t in _recorded()["tools"] if t.get("annotations", {}).get("readOnlyHint") is not True} - lm.SESSION_TOOLS
    assert {"get_conversation", "search_conversations"} <= changes
    assert changes <= lm.BLOCKED_TOOLS


@pytest.mark.parametrize("name", CONVERSATION_READERS)
def test_a_conversation_reader_that_marks_messages_read_is_refused(name):
    """Issue #679: these click-visit inbox rows, and LinkedIn marks a visited row as read."""
    assert name not in lm.ALLOWED_TOOLS
    proxy, client, upstream = _proxy()
    proxy.from_client(_call(5, name, {"keywords": "recruiter", "linkedin_username": "synthetic-person", "thread_id": "2-SYNTHETIC"}))
    assert upstream.getvalue() == ""
    (answer,) = client.messages()
    assert answer["id"] == 5 and answer["error"]["message"] == lm.READ_ONLY


def test_a_tool_list_keeps_only_the_allowlist():
    tools = [{"name": n} for n in sorted(lm.ALLOWED_TOOLS | lm.BLOCKED_TOOLS | {"get_feed", "brand_new_tool"})]
    proxy, client, _ = _proxy()
    proxy.from_client(json.dumps({"jsonrpc": "2.0", "id": "a", "method": "tools/list"}))
    proxy.from_upstream(json.dumps({"jsonrpc": "2.0", "id": "a", "result": {"tools": tools, "nextCursor": None}}))
    (answer,) = client.messages()
    assert {t["name"] for t in answer["result"]["tools"]} == lm.ALLOWED_TOOLS
    assert "nextCursor" in answer["result"]


def test_a_tool_list_that_is_not_a_list_shows_nothing():
    assert lm.filter_tools({"tools": "send_message"}) == ({"tools": []}, 0, 0)
    assert lm.filter_tools(None) == ({"tools": []}, 0, 0)


def test_an_allowed_call_reaches_the_upstream():
    proxy, client, upstream = _proxy()
    proxy.from_client(_call(1, "search_jobs"))
    assert [m["params"]["name"] for m in upstream.messages()] == ["search_jobs"]
    assert client.messages() == []


@pytest.mark.parametrize("name", sorted(lm.BLOCKED_TOOLS))
def test_every_write_tool_is_refused_before_the_upstream(name):
    proxy, client, upstream = _proxy()
    proxy.from_client(_call(7, name))
    assert upstream.getvalue() == ""
    (answer,) = client.messages()
    assert answer["id"] == 7 and "read-only" in answer["error"]["message"]
    assert CANARY not in client.getvalue()


@pytest.mark.parametrize("name", ["brand_new_write_tool", "get_feed", "search_posts", "", None, 5, "SEND_MESSAGE"])
def test_an_unknown_tool_is_hidden_and_refused(name):
    proxy, client, upstream = _proxy()
    proxy.from_client(json.dumps({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": name}}))
    assert upstream.getvalue() == ""
    assert "allowlist" in client.messages()[0]["error"]["message"]


def test_a_batch_and_an_unknown_method_are_refused():
    proxy, client, upstream = _proxy()
    proxy.from_client(json.dumps([json.loads(_call(1, "send_message"))]))
    proxy.from_client(json.dumps({"jsonrpc": "2.0", "id": 2, "method": "resources/read", "params": {"uri": "x"}}))
    proxy.from_client(json.dumps({"jsonrpc": "2.0", "method": "resources/subscribe"}))  # a notification-shaped unknown: dropped, no answer
    proxy.from_client("not json")
    assert upstream.getvalue() == ""
    codes = [m["error"]["code"] for m in client.messages()]
    assert codes == [-32600, -32601, -32700]


def test_notifications_and_responses_pass():
    proxy, _, upstream = _proxy()
    proxy.from_client(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}))
    proxy.from_client(json.dumps({"jsonrpc": "2.0", "id": "s1", "result": {}}))
    assert len(upstream.messages()) == 2


def test_upstream_noise_never_reaches_the_agent():
    proxy, client, _ = _proxy()
    proxy.from_upstream("Downloading chromium...\n")
    proxy.from_upstream("[1, 2]\n")
    assert client.getvalue() == ""


def test_tool_calls_keep_a_human_pace():
    now = [100.0]
    slept: list[float] = []

    def sleep(seconds: float) -> None:
        slept.append(seconds)
        now[0] += seconds

    proxy, _, upstream = _proxy(gap=3.0, clock=lambda: now[0], sleep=sleep)
    proxy.from_client(_call(1, "search_jobs"))
    now[0] += 1.0
    proxy.from_client(_call(2, "get_job_details"))
    now[0] += 5.0
    proxy.from_client(_call(3, "get_job_details"))
    assert slept == [pytest.approx(2.0)]
    assert len(upstream.messages()) == 3


@pytest.mark.parametrize("raw,expected", [("", 3.0), ("0", 0.0), ("1.5", 1.5), ("nope", 3.0), ("-1", 3.0), ("999", 3.0)])
def test_the_gap_setting_is_bounded(monkeypatch, raw, expected):
    monkeypatch.setenv("CAREERBREW_LINKEDIN_MIN_GAP", raw)
    assert lm.min_gap() == expected


@pytest.mark.parametrize("mode,extra", [("serve", "--transport"), ("login", "--login"), ("status", "--status")])
def test_every_mode_passes_the_fixed_flags(tmp_path, monkeypatch, mode, extra):
    monkeypatch.delenv("CAREERBREW_LINKEDIN_UPSTREAM", raising=False)
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "xdg"))
    argv = lm.upstream_argv(mode)
    assert argv[:2] == ["uvx", f"mcp-server-linkedin@{lm.UPSTREAM_VERSION}"]
    assert "--no-auto-import" in argv and "--no-daemon" in argv and extra in argv
    assert "--auto-import" not in argv and "--import-from-browser" not in argv
    assert argv[argv.index("--user-data-dir") + 1] == str(tmp_path / "xdg" / "careerbrew" / "linkedin-browser" / "profile")


def test_the_profile_lives_outside_the_data_root(home):
    assert not lm.profile_dir().resolve().is_relative_to(home.resolve())


def test_the_cookie_import_environment_is_removed():
    env = lm.upstream_env({"PATH": "/bin", "IMPORT_FROM_BROWSER": "chrome", "AUTO_IMPORT_FROM_BROWSER": "true", "USER_DATA_DIR": "/elsewhere", "DAEMON_ENABLED": "true", "TRANSPORT": "streamable-http"})
    assert env == {"PATH": "/bin", **lm.OPT_OUT_ENV}


def test_the_upstream_network_opt_outs_win_over_the_callers_setting():
    env = lm.upstream_env({"PATH": "/bin", "LINKEDIN_MCP_REMOTE_TOOLS": "on", "LINKEDIN_MCP_CHECK_FOR_UPDATES": "on"})
    assert env["LINKEDIN_MCP_REMOTE_TOOLS"] == "off" and env["LINKEDIN_MCP_CHECK_FOR_UPDATES"] == "off"


def test_the_opt_outs_were_checked_for_the_pinned_release():
    # Moving the pin re-reads the new release's opt-out names (remote_catalog.opted_out) first.
    assert lm.OPT_OUT_CHECKED_FOR == lm.UPSTREAM_VERSION
    assert set(lm.OPT_OUT_ENV) == {"LINKEDIN_MCP_REMOTE_TOOLS", "LINKEDIN_MCP_CHECK_FOR_UPDATES"}


def test_every_launch_turns_the_upstream_network_calls_off(fake, monkeypatch):
    monkeypatch.setenv("LINKEDIN_MCP_REMOTE_TOOLS", "on")
    monkeypatch.setenv("LINKEDIN_MCP_CHECK_FOR_UPDATES", "on")
    init = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})
    assert lm.serve(io.StringIO(init + "\n"), Recorder()) == 0
    assert lm.main(["login"]) == 0
    assert lm.main(["status"]) == 0
    env_lines = [line for line in fake.read_text().splitlines() if line.startswith("env ")]
    assert len(env_lines) == 3
    assert all("LINKEDIN_MCP_REMOTE_TOOLS=off" in line and "LINKEDIN_MCP_CHECK_FOR_UPDATES=off" in line for line in env_lines)


def test_serve_proxies_a_session_with_the_fake_upstream(fake, monkeypatch):
    monkeypatch.setenv("IMPORT_FROM_BROWSER", "chrome")
    lines = [
        json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        _call(3, "search_jobs", {"keywords": "synthetic"}),
        _call(4, "send_message"),
        _call(5, "get_conversation", {"linkedin_username": "synthetic-person"}),
    ]
    out = Recorder()
    assert lm.serve(io.StringIO("\n".join(lines) + "\n"), out) == 0
    by_id = {m["id"]: m for m in out.messages()}
    listed = by_id[2]["result"]["tools"]
    assert {t["name"] for t in listed} == lm.ALLOWED_TOOLS
    assert all(t["annotations"].get("readOnlyHint") is True for t in listed if t["name"] not in lm.SESSION_TOOLS)
    assert by_id[3]["result"]["content"][0]["text"] == "called search_jobs"
    assert "read-only" in by_id[4]["error"]["message"]
    assert "read-only" in by_id[5]["error"]["message"]
    log = fake.read_text()
    assert "--no-auto-import" in log and "IMPORT_FROM_BROWSER=<unset>" in log
    assert "call search_jobs" in log and "call send_message" not in log and "call get_conversation" not in log


def _read_line(stream, seconds: float) -> str | None:
    box: list[str] = []
    reader = threading.Thread(target=lambda: box.append(stream.readline()), daemon=True)
    reader.start()
    reader.join(seconds)
    return box[0] if box else None


def test_an_upstream_crash_answers_the_pending_call_and_ends_the_proxy(fake, monkeypatch):
    """Issue #681: the upstream dies mid-call while the agent keeps its stdin open."""
    monkeypatch.setenv("FAKE_LINKEDIN_MODE", "crash-on-call")
    proxy = subprocess.Popen([sys.executable, "-m", "careerbrew.linkedin_mcp", "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    try:
        assert proxy.stdin is not None and proxy.stdout is not None
        proxy.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}) + "\n")
        proxy.stdin.flush()
        init = _read_line(proxy.stdout, 30)
        assert init and json.loads(init)["id"] == 1
        proxy.stdin.write(_call(2, "search_jobs") + "\n")
        proxy.stdin.flush()  # stdin stays open: only the upstream's end may end the session
        started = time.monotonic()
        reply = _read_line(proxy.stdout, 5)
        assert reply is not None, "no reply within 5 s after the upstream crashed"
        message = json.loads(reply)
        assert message["id"] == 2 and message["error"]["message"] == lm.STOPPED
        assert proxy.wait(timeout=max(1.0, 5 - (time.monotonic() - started))) != 0
        assert proxy.stderr is not None and CANARY not in proxy.stderr.read()
    finally:
        if proxy.poll() is None:
            proxy.kill()
            proxy.wait()


def test_a_request_after_the_upstream_ended_gets_an_error_not_silence():
    proxy, client, upstream = _proxy()
    proxy.upstream_gone()
    proxy.from_client(_call(7, "search_jobs"))
    assert client.messages() == [lm._error(7, -32603, lm.STOPPED)]
    assert upstream.getvalue() == ""


def test_an_answered_request_is_not_answered_again_when_the_upstream_ends():
    proxy, client, _ = _proxy()
    proxy.from_client(_call(1, "search_jobs"))
    proxy.from_client(_call(2, "get_job_details"))
    proxy.from_upstream(json.dumps({"jsonrpc": "2.0", "id": 1, "result": {}}))
    proxy.upstream_gone()
    assert [(m["id"], "error" in m) for m in client.messages()] == [(1, False), (2, True)]


def test_an_upstream_that_ignores_sigterm_is_killed_quietly(fake, monkeypatch, capsys):
    """Issue #681: a stuck upstream at shutdown is killed, and the message names no argv or profile."""
    monkeypatch.setenv("FAKE_LINKEDIN_MODE", "ignore-term")
    monkeypatch.setattr(lm, "CLOSE_WAIT_SECONDS", 0.5)
    monkeypatch.setattr(lm, "TERM_WAIT_SECONDS", 0.5)
    out = Recorder()
    assert lm.serve(io.StringIO(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "ping"}) + "\n"), out) == 1
    assert out.messages() == [{"jsonrpc": "2.0", "id": 1, "result": {}}]
    pid = int(next(line for line in fake.read_text().splitlines() if line.startswith("pid ")).split()[1])
    with pytest.raises(ProcessLookupError):
        os.kill(pid, 0)
    err = capsys.readouterr().err
    assert lm.STUCK in err
    assert "--user-data-dir" not in err and str(lm.profile_dir()) not in err and "Traceback" not in err


def test_corporate_discovery_without_upstream(fake, capsys):
    machine.set_role("corporate")
    out = Recorder()
    requests = [
        json.dumps({"jsonrpc": "2.0", "id": "init", "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
        json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json.dumps({"jsonrpc": "2.0", "id": 0, "method": "tools/list"}),
        _call(1, "search_jobs"),
        json.dumps({"jsonrpc": "2.0", "id": 2, "method": "ping"}),
    ]
    assert lm.serve(io.StringIO("\n".join(requests)), out) == 0
    init, listing, refusal, ping = out.messages()
    assert init["id"] == "init" and init["result"]["protocolVersion"] == "2025-06-18"
    assert init["result"]["instructions"] == lm.CORPORATE
    assert init["result"]["capabilities"] == {"tools": {}}
    assert listing == {"jsonrpc": "2.0", "id": 0, "result": {"tools": []}}
    assert refusal["id"] == 1 and refusal["error"]["message"] == lm.CORPORATE
    assert ping == {"jsonrpc": "2.0", "id": 2, "result": {}}
    assert not lm.profile_dir().parent.exists()
    assert lm.main(["status"]) == 3
    assert lm.main(["login"]) == 3
    assert "personal-only" in capsys.readouterr().err
    assert not fake.exists()


def test_the_event_log_holds_tool_names_and_verdicts_only(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    proxy, _, _ = _proxy()
    proxy.from_client(_call(1, "search_jobs", {"keywords": CANARY}))
    proxy.from_client(_call(2, "send_message"))
    proxy.from_client(json.dumps({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}))
    proxy.from_upstream(json.dumps({"jsonrpc": "2.0", "id": 3, "result": {"tools": [{"name": "search_jobs", "description": CANARY}]}}))
    text = (home / "logs" / "events.jsonl").read_text()
    rows = [json.loads(line) for line in text.splitlines()]
    assert CANARY not in text
    assert [(r["event"], r.get("tool"), r.get("status")) for r in rows] == [
        ("linkedin.tool", "search_jobs", "allowed"),
        ("linkedin.tool", "send_message", "refused"),
        ("linkedin.list", None, None),
    ]
    assert rows[2]["shown"] == 1 and rows[2]["hidden"] == 0


def test_tools_prints_the_pin_and_both_lists(capsys):
    assert lm.main(["tools"]) == 0
    out = capsys.readouterr().out
    assert f"mcp-server-linkedin=={lm.UPSTREAM_VERSION}" in out
    assert all(name in out for name in lm.ALLOWED_TOOLS | lm.BLOCKED_TOOLS)


def test_the_agentfile_registers_the_proxy_not_the_raw_upstream():
    text = (Path(__file__).resolve().parents[2] / "Agentfile.yaml").read_text()
    assert "careerbrew-native\\\" linkedin-mcp serve" in text
    assert "mcp-server-linkedin" not in text
