"""US-124 routes indie work through the shared /work command."""

import json
from pathlib import Path

from careerbrew import actions, cli, config


def test_indie_guidance_uses_the_work_command():
    guidance = [
        cli.build_parser().format_help(),
        actions.TERMINAL_ONLY["day.sessions-page"],
        actions.AGENT_NOTES["indie.decide"],
        config.DEFAULTS["indie_session_model"][2],
        config.DEFAULTS["indie_session_effort"][2],
    ]
    for text in guidance:
        assert "/indie" not in text
        assert "/work" in text


def test_successor_changes_only_the_two_command_pointers():
    fixtures = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
    before = json.loads((fixtures / "actions-reference-career-ops-trim-v14.json").read_text())
    after = json.loads((fixtures / "actions-reference-work-indie-v15.json").read_text())
    for row in before:
        if row["name"] == "day.sessions-page":
            row["terminal_only"] = row["terminal_only"].replace("/work or /indie", "/work")
        elif row["name"] == "indie.decide":
            row["agent_note"] = row["agent_note"].replace("/indie", "/work indie")
    assert after == before

    old_http = json.loads((fixtures / "http-reference-career-ops-trim-v14.json").read_text())
    new_http = json.loads((fixtures / "http-reference-work-indie-v15.json").read_text())
    for case in (0, 4):
        old_http[case]["body"]["actions"] = after
        old_http[case]["headers"]["content-length"] = str(len(json.dumps(old_http[case]["body"]).encode()))
    assert new_http == old_http
