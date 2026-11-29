"""`/work` and `/indie` sessions work the same way (US-107, US-112): one color source, one shared contract,
and one shared rules block in both commands and both skills. A change to one side fails here until the
other side has it too. Synthetic names only."""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

import pytest

from careerbrew import cli, config, indie
from careerbrew.work import projects, sessions
from careerbrew.workday import plan as workday_plan

ROOT = Path(__file__).resolve().parents[2]
FILES = ("skills/careerbrew-work-day/SKILL.md", "skills/careerbrew-indie/SKILL.md")
COMMANDS = ("commands/work.md", "commands/indie.md")
BLOCK = re.compile(r"<!-- careerbrew:shared-sessions:start -->\n(.*?)<!-- careerbrew:shared-sessions:end -->", re.S)


@pytest.fixture(autouse=True)
def home(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-19T10:00+00:00")
    cli.main(["init"])


def _blocks() -> dict[str, list[str]]:
    return {f: BLOCK.findall((ROOT / f).read_text(encoding="utf-8")) for f in FILES}


def test_every_session_file_holds_the_shared_block_once():
    assert {f: len(b) for f, b in _blocks().items()} == dict.fromkeys(FILES, 1)


def test_the_shared_block_is_the_same_in_work_and_indie():
    texts = {f: b[0] for f, b in _blocks().items()}
    assert len(set(texts.values())) == 1, f"the shared sessions block differs; copy one version into all of {FILES}"


def test_both_commands_load_the_skill_that_holds_the_block():
    for command, skill in zip(COMMANDS, FILES, strict=True):
        assert f"skills/{Path(skill).parent.name}/SKILL.md" in (ROOT / command).read_text(encoding="utf-8")


def test_a_changed_block_on_one_side_fails_the_check(tmp_path):
    work, indie_text = ((ROOT / f).read_text(encoding="utf-8") for f in FILES[:2])
    edited = indie_text.replace("Never pick a color yourself", "Pick any color")
    assert edited != indie_text
    assert BLOCK.findall(work)[0] != BLOCK.findall(edited)[0]  # the drift the parity test above catches


def test_both_contracts_start_with_the_shared_rules():
    assert workday_plan.build()["sessions"].startswith(sessions.SHARED_CONTRACT)
    assert sessions.SHARED_CONTRACT in indie.CONTRACT and indie.plan()["contract"] == indie.CONTRACT


def test_both_plans_take_colors_from_one_function(tmp_path):
    projects.add("alpha")
    projects.add("quiet-one")
    projects.edit("quiet-one", quiet_until="2026-12-01")
    work = workday_plan.build()["session_colors"]
    assert work["alpha"] == sessions.look("alpha") and "quiet-one" not in work  # a quiet project gets no session today
    repo = tmp_path / "apps" / "alpha"
    repo.mkdir(parents=True)
    subprocess.run(["git", "init", "-q", str(repo)], check=True, capture_output=True)
    config.set_value("indie_roots", str(tmp_path / "apps"))
    indie.scan()
    indie.set_bet("alpha", kind="product", hypothesis="synthetic", metric="weekly users", success=10, pivot=3, measure=f'{sys.executable} -c "print(5)"')
    assert cli.main(["indie", "decide", "alpha", "activate", "--yes"]) == 0
    assert indie.plan()["session_colors"]["alpha"] == work["alpha"]  # one name, one color, in both modes


def test_a_color_is_the_same_every_day_and_every_process():
    assert sessions.look("alpha") == {"color": "brown", "emoji": "🟤", "title": "🟤 alpha"}  # pinned: sha256, never hash()
    assert {sessions.look(n)["emoji"] for n in ("a", "b", "c", "d", "e", "f", "g", "h", "i", "j")} <= {e for _, e in sessions.COLORS}


def test_restricted_output_shows_no_project_names(monkeypatch, capsys):
    projects.add("restricted-one")
    monkeypatch.setattr(cli, "may_show_business", lambda: False)
    assert cli.main(["day", "run", "--json"]) == 0
    out = capsys.readouterr().out
    assert '"session_colors": {}' in out and "restricted-one" not in out
