"""The command-paths preflight skips placeholder paths and warns on fallback paths (#933)."""

import pytest

from careerbrew.workday import workflow_check


def _row(tmp_path, text):
    (tmp_path / "commands").mkdir(exist_ok=True)
    (tmp_path / "commands/work.md").write_text(text)
    rows = workflow_check.check([], repo=tmp_path, agentfiles=[], report={"version": 1, "commands": []}, required_agents=set())
    return {r["check"]: r for r in rows}["command-paths"]


@pytest.mark.parametrize(
    "line",
    [
        "Write `~/.cache/<plugin>/fixes-<day>.json` first.",
        "Read ~/.cache/{plugin}/fixes.json first.",
        "Read ~/.cache/plugin-*/fixes.json first.",
        "Read ~/.cache/<plugin>/ first.",
    ],
)
def test_placeholder_path_is_not_missing(tmp_path, line):
    row = _row(tmp_path, line + "\n")
    assert row["ok"], row
    assert row["value"] == "0 missing path(s)"


@pytest.mark.parametrize(
    "line",
    [
        "When no such skill is installed, read ~/.never-installed/skill.md instead.",
        "Fallback: read `~/.never-installed/skill.md`.",
        "Optional: also read ~/.never-installed/skill.md.",
    ],
)
def test_fallback_path_warns_without_blocking(tmp_path, line):
    row = _row(tmp_path, line + "\n")
    assert row["ok"], row
    assert row["value"] == "0 missing path(s), 1 optional path(s) not found"


def test_plain_missing_path_still_blocks(tmp_path):
    row = _row(tmp_path, "Follow ~/missing-work-checkout/file.md\n")
    assert not row["ok"]
    assert row["value"] == "1 missing path(s)"


def test_path_before_a_closing_angle_bracket_is_still_checked(tmp_path):
    row = _row(tmp_path, "See <~/missing-work-checkout/file.md>\n")
    assert not row["ok"]
    assert row["value"] == "1 missing path(s)"


def test_fallback_word_on_another_line_does_not_excuse_a_missing_path(tmp_path):
    row = _row(tmp_path, "Optional extras are listed below.\nFollow ~/missing-work-checkout/file.md\n")
    assert not row["ok"]


@pytest.mark.parametrize("line", ["Follow **~/missing-work-checkout/file.md** now.", "Follow __~/missing-work-checkout/file.md__ now.", "Follow *~/missing-work-checkout/file.md*."])
def test_emphasis_around_a_path_does_not_hide_a_missing_path(tmp_path, line):
    row = _row(tmp_path, line + "\n")
    assert not row["ok"], row
    assert row["value"] == "1 missing path(s)"


def test_emphasized_path_that_exists_passes(tmp_path, monkeypatch):
    monkeypatch.setenv("HOME", str(tmp_path))
    (tmp_path / "there.md").write_text("x")
    row = _row(tmp_path, "Follow **~/there.md** now.\n")
    assert row["ok"], row


def test_glob_after_a_slash_is_skipped(tmp_path):
    row = _row(tmp_path, "Read everything in ~/.cache/plugin/* first.\n")
    assert row["ok"], row
