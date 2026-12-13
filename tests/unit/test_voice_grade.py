"""Issue #770: the voice keyword grade ignores negated cues, matches hyphen variants, and is only a proposal.

Synthetic answers only.
"""

import pytest

from careerbrew.tutor import engine, voice

NON_ANSWER = "I don't know. No clarify, no edge case, no brute force, I can't say if it returns anything, no idea of the time complexity, and no example."


def test_negated_cues_do_not_meet_criteria(home):
    assert voice.grade("arrays-two-pointers-1", NON_ANSWER) == []
    assert voice.grade("beh-conflict-1", "I do not remember the situation, there was no result and I learned nothing.") == []
    assert voice.grade("arrays-two-pointers-1", "I don\u2019t know the time complexity") == [], "a curly apostrophe negates too"
    hyphen = "A brute-force double loop is quadratic; the optimal approach uses two indices from both ends."
    assert "approach" in voice.grade("arrays-two-pointers-1", hyphen)
    assert "approach" in voice.grade("arrays-two-pointers-1", "Start with brute force, then two-pointers.")


def test_a_negation_reaches_only_its_own_clause(home):
    met = voice.grade("arrays-two-pointers-1", "Not O(n^2) but O(n) time. There are no duplicates, so I clarify the input first.")
    assert met == ["clarify", "complexity"]
    assert voice.grade("beh-impact-1", "We cut latency by 40.5%, no regressions.") == ["result"], "a dot inside a number ends no clause"


def test_plain_answers_keep_their_grade(home):
    assert voice.grade("arrays-two-pointers-1", "Clarify edge cases first. Brute force is O(n^2), two pointers is O(n).") == ["clarify", "approach", "complexity"]
    assert voice.grade("beh-impact-1", "I decided and we cut cost by 30%") == ["ownership", "result"]


def test_a_voice_answer_is_recorded_only_when_confirmed(home):
    out = voice.answer("arrays-two-pointers-1", text=NON_ANSWER, seconds=30)
    assert out["met"] == [] and out["recorded"] is False
    assert engine.attempts() == []
    assert voice.record_command("arrays-two-pointers-1", out["met"], 30) == 'careerbrew drill answer arrays-two-pointers-1 --met "" --seconds 30'
    done = voice.confirm("arrays-two-pointers-1", ["clarify"], "typed", seconds=30)
    assert done["row"]["met"] == ["clarify"] and done["row"]["graded_by"] == "voice-typed"
    assert [a["item"] for a in engine.attempts()] == ["arrays-two-pointers-1"]
    with pytest.raises(voice.VoiceError, match="source"):
        voice.confirm("arrays-two-pointers-1", ["clarify"], "llm")


def test_the_cli_proposes_and_names_the_record_command(home, capsys):
    from argparse import Namespace

    from careerbrew import cli

    code = cli.cmd_drill_speak(Namespace(item="arrays-two-pointers-1", text=NON_ANSWER, audio=None, seconds=None, aloud=False))
    printed = capsys.readouterr().out
    assert code == 0 and "Proposed: none" in printed and "Not recorded" in printed
    assert 'careerbrew drill answer arrays-two-pointers-1 --met ""' in printed
    assert engine.attempts() == []


def test_the_web_api_records_only_the_confirmed_criteria(home):
    from careerbrew import server

    out = server._drill_voice({"item": "arrays-two-pointers-1", "text": NON_ANSWER})
    assert out["met"] == [] and engine.attempts() == []
    done = server._drill_voice({"item": "arrays-two-pointers-1", "confirm": True, "met": ["approach"], "source": out["source"]})
    assert done["row"]["met"] == ["approach"] and engine.attempts()[-1]["graded_by"] == "voice-typed"
    for bad in ({"met": "approach"}, {"met": ["nope"]}, {"met": [], "source": "llm"}, {"met": [], "seconds": -1}):
        with pytest.raises(server.ApiError):
            server._drill_voice({"item": "arrays-two-pointers-1", "confirm": True, "source": "typed", **bad})
