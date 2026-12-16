"""`/work`'s work-day and indie tracks run sessions the same way (US-107, US-112, US-124): one color source, one shared contract,
and one shared rules block in both skills (`/work` loads each track's skill). A change to one side fails here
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
COMMANDS = ("commands/work.md", "commands/work.md")  # US-124: /work runs both the work-day and the indie track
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
        (lambda t: t.replace("Re-title on every state change", "Keep the first title"), "differs"),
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


def test_project_brief_template_opens_with_a_measurable_goal():
    for contract in (workday_plan.build()["sessions"], indie.plan()["contract"]):
        goal = contract.splitlines()[0]
        assert goal.startswith("/goal ")
        assert "<item>" in goal and "<end state>" in goal and "<check>" in goal
        assert "Tried:" in contract and "Blocked because:" in contract


def test_both_plans_show_the_same_attention_legend_and_no_name_colors(tmp_path, monkeypatch, capsys):
    monkeypatch.setattr(cli, "may_show_business", lambda: True)  # an owner terminal; restricted output is tested below
    projects.add("alpha")
    _bet(tmp_path, "alpha")
    capsys.readouterr()
    assert cli.main(["day", "run", "--json"]) == 0
    work = json.loads(capsys.readouterr().out)
    assert cli.main(["indie", "run", "--json"]) == 0
    mine = json.loads(capsys.readouterr().out)
    assert work["attention"] == mine["attention"] == sessions.ATTENTION  # one legend, in both modes
    assert "session_colors" not in work and "session_colors" not in mine  # no color is picked from a name


@pytest.fixture
def session():
    projects.add("alpha")
    sessions.open_session("alpha", "sess-a")
    return lambda: next(r for r in sessions.listing(include_ended=True) if r["id"] == "sess-a")


def test_a_session_goes_soon_working_now_then_done(session):
    assert session()["attention"] == "soon"  # open, no ask, no running event: idle with open work
    sessions.take("pr:example/app#1", "sess-a")
    assert session()["attention"] == "working"  # it holds a claim: busy, nothing needed from the owner
    q = sessions.ask("sess-a", "Merge the synthetic PR?", recheck="https://example.com/decision")
    assert session()["attention"] == "now"  # an open ask beats everything
    from careerbrew.workday import questions

    questions.close(q["id"], "merge")
    assert session()["attention"] == "working"  # the ask was answered
    sessions.write_handoff("sess-a", "merged; nothing left")
    assert session()["attention"] == "working"  # handed off, but it still holds the claim
    sessions.release("pr:example/app#1", "sess-a")
    assert session()["attention"] == "done"
    assert sessions.title(session()) == "⚪ alpha"


@pytest.mark.parametrize(
    ("pr_state", "has_handoff", "emoji"),
    [
        ("ready", True, "🟡"),
        ("merged", True, "⚪"),
        ("merged", False, "🟡"),
    ],
)
def test_pr_attention_with_no_work_in_flight(session, pr_state, has_handoff, emoji):
    if has_handoff:
        sessions.write_handoff("sess-a", "Synthetic handoff")
    assert cli.main(["work", "session", "pr-state", "sess-a", pr_state]) == 0
    assert session()["pr_state"] == pr_state
    assert sessions.title(session()) == f"{emoji} alpha"


def test_pr_review_respects_active_work_and_can_be_cleared(session):
    sessions.write_handoff("sess-a", "Synthetic handoff")
    sessions.record_pr_state("sess-a", "ready")
    sessions.take("pr:example/app#2", "sess-a")
    assert session()["attention"] == "working"
    sessions.ask("sess-a", "Synthetic question?", recheck="https://example.com/decision")
    assert session()["attention"] == "now"
    sessions.record_pr_state("sess-a", "none")
    assert "pr_state" not in session()


def test_a_running_agent_event_is_working(session):
    from careerbrew.work import agents

    agents.record("synthetic-agent", "synthetic step", "running", project="alpha", run="sess-a")
    assert session()["attention"] == "working"


def test_a_handoff_with_newer_work_in_flight_is_still_working(session, monkeypatch):
    from careerbrew.work import agents

    sessions.write_handoff("sess-a", "PR 1 merged")
    assert session()["attention"] == "done"
    sessions.take("pr:example/app#2", "sess-a")  # a newer PR, claimed while its CI runs
    assert session()["attention"] == "working", "a merged PR alone never means done"
    sessions.release("pr:example/app#2", "sess-a")
    assert session()["attention"] == "done"
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-19T11:00+00:00")
    agents.record("synthetic-agent", "newer step", "done", project="alpha", run="sess-a")
    assert session()["attention"] == "working", "activity newer than the handoff is not done"


def test_the_public_row_keeps_the_attention_and_no_name(session, monkeypatch, capsys):
    monkeypatch.setattr(cli, "may_show_business", lambda: False)
    assert cli.main(["work", "session", "list", "--json"]) == 0
    out = capsys.readouterr().out
    assert '"attention": "soon"' in out and "alpha" not in out


def test_every_state_has_one_emoji_and_meaning():
    assert list(sessions.ATTENTION) == ["now", "soon", "working", "done"]
    assert len({v["emoji"] for v in sessions.ATTENTION.values()}) == 4 and all(v["means"] for v in sessions.ATTENTION.values())


def test_session_pr_catalog_only_adds_pr_state():
    fixtures = ROOT / "xtask/tests/fixtures/capture"
    previous = json.loads((fixtures / "actions-reference-signed-releases-v19.json").read_text())
    current = json.loads((fixtures / "actions-reference-session-pr-v20.json").read_text())
    assert [a for a in current if a["name"] != "work.session.pr-state"] == previous
    assert sum(a["name"] == "work.session.pr-state" for a in current) == 1
