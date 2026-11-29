"""`/work` and `/indie` sessions work the same way (US-107, US-112): one color source, one shared contract,
and one shared rules block in both skills (each command loads its skill). A change to one side fails here
until the other side has it too. Synthetic names only."""

from __future__ import annotations

import json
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
RUST_CONTRACT = re.compile(r'^pub const CONTRACT: &str = "(.*)";$', re.M)


@pytest.fixture(autouse=True)
def pinned_clock(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-19T10:00+00:00")
    cli.main(["init"])


def _texts() -> dict[str, str]:
    return {f: (ROOT / f).read_text(encoding="utf-8") for f in FILES}


def drift(texts: dict[str, str]) -> list[str]:
    """Why the shared sessions block is not one block in every file: empty when the two sides match."""
    found = {f: BLOCK.findall(t) for f, t in texts.items()}
    problems = [f"{f}: holds the shared block {len(b)} time(s), not once" for f, b in found.items() if len(b) != 1]
    if not problems and len({b[0] for b in found.values()}) != 1:
        problems.append(f"the shared sessions block differs; copy one version into all of {', '.join(texts)}")
    return problems


def _bet(tmp_path: Path, name: str, *, active: bool = True) -> None:
    repo = tmp_path / "apps" / name
    repo.mkdir(parents=True)
    subprocess.run(["git", "init", "-q", str(repo)], check=True, capture_output=True)
    config.set_value("indie_roots", str(tmp_path / "apps"))
    indie.scan()
    if active:
        indie.set_bet(name, kind="product", hypothesis="synthetic", metric="weekly users", success=10, pivot=3, measure=f'{sys.executable} -c "print(5)"')
        assert cli.main(["indie", "decide", name, "activate", "--yes"]) == 0


def test_the_shared_block_is_once_in_each_skill_and_the_same_in_both():
    assert drift(_texts()) == []


@pytest.mark.parametrize(
    ("edit", "why"),
    [
        (lambda t: t.replace("Never pick a color yourself", "Pick any color"), "differs"),
        (lambda t: BLOCK.sub("", t), "0 time(s)"),
        (lambda t: t + "\n<!-- careerbrew:shared-sessions:start -->\nextra\n<!-- careerbrew:shared-sessions:end -->\n", "2 time(s)"),
    ],
)
def test_a_change_on_one_side_only_fails_the_check(edit, why):
    texts = _texts()
    texts[FILES[1]] = edit(texts[FILES[1]])
    assert any(why in p for p in drift(texts))


def test_both_commands_load_the_skill_that_holds_the_block():
    for command, skill in zip(COMMANDS, FILES, strict=True):
        assert f"skills/{Path(skill).parent.name}/SKILL.md" in (ROOT / command).read_text(encoding="utf-8")


def test_both_contracts_hold_the_shared_rules():
    assert workday_plan.build()["sessions"].startswith(sessions.SHARED_CONTRACT)
    assert sessions.SHARED_CONTRACT in indie.CONTRACT and indie.plan()["contract"] == indie.CONTRACT
    rust = RUST_CONTRACT.search((ROOT / "crates/sessions/src/sessions.rs").read_text(encoding="utf-8"))
    assert rust and rust.group(1).replace('\\"', '"') == sessions.CONTRACT  # the work contract keeps matching its Rust copy


def test_both_cli_plans_name_each_session_with_the_same_color(tmp_path, monkeypatch, capsys):
    monkeypatch.setattr(cli, "may_show_business", lambda: True)  # an owner terminal; restricted output is tested below
    projects.add("alpha")
    projects.add("quiet-one")
    projects.edit("quiet-one", quiet_until="2026-12-01")
    _bet(tmp_path, "alpha")
    _bet(tmp_path, "beta", active=False)  # a proposed bet holds no session slot
    capsys.readouterr()
    assert cli.main(["day", "run", "--json"]) == 0
    work = json.loads(capsys.readouterr().out)["session_colors"]
    assert cli.main(["indie", "run", "--json"]) == 0
    mine = json.loads(capsys.readouterr().out)["session_colors"]
    assert work["alpha"] == mine["alpha"] == sessions.look("alpha")  # one name, one color, in both modes
    assert "quiet-one" not in work and "beta" not in mine  # a quiet project and a bet with no slot get no title


def test_a_color_is_the_same_every_day_and_every_process():
    assert sessions.look("alpha") == {"color": "brown", "emoji": "🟤", "title": "🟤 alpha"}  # pinned: sha256, never hash()
    assert {sessions.look(f"name-{n}")["color"] for n in range(100)} == {c for c, _ in sessions.COLORS}  # every color is reachable
    assert sessions.look("")["title"] == f"{sessions.look('')['emoji']} "  # names are checked before; an empty one still gets a color


def test_restricted_output_shows_no_project_names(monkeypatch, capsys):
    projects.add("restricted-one")
    monkeypatch.setattr(cli, "may_show_business", lambda: False)
    assert cli.main(["day", "run", "--json"]) == 0
    out = capsys.readouterr().out
    assert '"session_colors": {}' in out and "restricted-one" not in out
