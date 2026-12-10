"""US-124 routes indie work through the shared /work command."""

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
