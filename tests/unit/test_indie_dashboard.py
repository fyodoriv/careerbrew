"""US-119: the Indie dashboard. Every personal project on one page, each fact with its source or why it is
unknown. Synthetic repos, a counting fake gh, and synthetic numbers only."""

from __future__ import annotations

import json
import os
import stat
import subprocess
import sys
from pathlib import Path

import pytest

from careerbrew import cli, config, indie, indie_dashboard, machine, server

NOW = "2026-11-19T10:00+00:00"
FIXTURES = Path(__file__).resolve().parents[1] / "fixtures"
USERS = 4321  # a synthetic user count that must never leave the owner's view
MRR_TYPED = 8765
INCOME = "27183"
CANARY = "zq-dashboard-canary-9"


def _git(path: Path, *args: str, when: str = "") -> None:
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    if when:
        env |= {"GIT_AUTHOR_DATE": when, "GIT_COMMITTER_DATE": when}
    subprocess.run(["git", "-C", str(path), "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", *args], check=True, capture_output=True, env=env)


def _repo(root: Path, name: str, files: dict[str, str], commits: list[tuple[str, str]]) -> Path:
    path = root / name
    path.mkdir(parents=True)
    _git(path, "init", "-q", "-b", "main")
    _git(path, "remote", "add", "origin", f"https://github.com/synthetic-owner/{name}.git")
    for rel, text in files.items():
        (path / rel).parent.mkdir(parents=True, exist_ok=True)
        (path / rel).write_text(text, encoding="utf-8")
        _git(path, "add", "-f", rel)
    for when, subject in commits:
        _git(path, "commit", "-q", "--allow-empty", "-m", subject, when=when)
    return path


@pytest.fixture
def fake_gh(tmp_path, monkeypatch):
    """A gh on PATH that counts its calls and prints the synthetic GraphQL answer."""
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    calls = tmp_path / "gh-calls"
    gh = bin_dir / "gh"
    gh.write_text(f"#!/bin/sh\necho call >> '{calls}'\ncat '{FIXTURES / 'indie' / 'gh-graphql.json'}'\n", encoding="utf-8")
    gh.chmod(gh.stat().st_mode | stat.S_IEXEC)
    monkeypatch.setenv("PATH", f"{bin_dir}{os.pathsep}{os.environ['PATH']}")
    return lambda: len(calls.read_text().splitlines()) if calls.exists() else 0


@pytest.fixture
def no_gh(monkeypatch):
    monkeypatch.setattr(indie_dashboard, "_gh", lambda: "")


@pytest.fixture(autouse=True)
def apps(tmp_path, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", NOW)
    cli.main(["init"])
    root = tmp_path / "apps"
    _repo(
        root,
        "alpha",
        {"TASKS.md": "# Tasks\n\n- [ ] one\n- [ ] two\n", "LICENSE": "MIT License\n", "Cargo.toml": "[package]\n", ".github/workflows/ci.yml": "on: push\n", "VISION.md": "# Vision\n\n## Goal\n\n- Ship the paid plan\n"},
        [("2026-11-17T10:00+00:00", "feat: one"), ("2026-11-18T10:00+00:00", "fix: two")],
    )
    _repo(root, "beta", {"Agentfile.yaml": "task_backend: github-issues\n"}, [("2026-11-01T10:00+00:00", "chore: upkeep")])
    _repo(root, "gamma", {".tasksmd.json": json.dumps({"backend": "jira"})}, [("2026-11-02T10:00+00:00", "docs: notes")])
    config.set_value("indie_roots", str(root))
    indie.scan()
    return root


def _board(**kw) -> dict:
    return indie_dashboard.board(**kw)


def _project(board: dict, ident: str) -> dict:
    return next(p for p in board["projects"] if p["id"] == ident)


FIELDS = ("users", "mrr", "revenue", "open_source", "license", "ci", "rust", "stars", "open_prs", "outside_authors", "release", "tasks", "bet", "goal", "last_commit", "outcomes", "agent_hours")


def test_every_field_has_a_value_or_says_why_it_is_unknown(fake_gh):
    for p in _board()["projects"]:
        for f in FIELDS:
            cell = p[f]
            assert cell["value"] is not None or cell["why"], (p["id"], f)
            assert cell["value"] is None or cell["source"], (p["id"], f)
        assert p["next"]["do"] and p["attention"]["level"] in ("now", "soon", "ok")


def test_gh_facts_fill_open_source_license_ci_rust_and_extras(fake_gh):
    a = _project(_board(), "alpha")
    assert a["open_source"]["value"] is True and a["license"]["value"] == "MIT"
    assert a["ci"]["value"] == "free (public repo)" and a["ci"]["status"] == "red" and a["ci"]["branch"] == "main"
    assert a["rust"]["value"] is True and a["rust"]["share_pct"] == 25.0
    assert a["stars"]["value"] == 7 and a["open_prs"]["value"] == 2 and a["outside_authors"]["value"] == 2
    assert a["release"]["value"] == "v0.3.0"
    assert a["attention"]["level"] == "now" and any("CI" in r or "red" in r for r in a["attention"]["reasons"])


def test_a_cached_read_calls_gh_zero_times_and_refresh_reads_again(fake_gh):
    _board()
    first = fake_gh()
    assert first == 3  # one GraphQL call per repo
    again = _board()
    assert fake_gh() == first and all(p["cached"] for p in again["projects"])
    _board(refresh=True)
    assert fake_gh() == 2 * first


def test_without_gh_local_files_fill_what_they_can(no_gh):
    a = _project(_board(), "alpha")
    assert a["license"] == {"value": "MIT", "source": "LICENSE file", "why": ""}
    assert a["ci"]["value"] == "GitHub Actions" and a["rust"]["value"] is True
    assert a["open_source"]["value"] is None and "gh" in a["open_source"]["why"]
    assert a["goal"]["value"] == "Ship the paid plan" and a["goal"]["source"] == "VISION.md"


def test_the_task_backend_follows_the_agentbrew_order(no_gh, apps):
    b = _board()
    assert _project(b, "alpha")["tasks"]["value"] == "tasks-md" and _project(b, "alpha")["tasks"]["open"]["value"] == 2
    assert _project(b, "beta")["tasks"]["value"] == "github-issues" and _project(b, "beta")["tasks"]["source"] == "Agentfile.yaml"
    assert _project(b, "gamma")["tasks"]["value"] == "jira" and _project(b, "gamma")["tasks"]["source"] == ".tasksmd.json"
    # Agentfile.yaml wins over .tasksmd.json
    (apps / "gamma" / "Agentfile.yaml").write_text("task_backend: tasks-md\n", encoding="utf-8")
    assert indie_dashboard.task_backend(apps / "gamma")["backend"] == "tasks-md"


def test_users_come_from_the_command_before_a_typed_value_with_their_change(no_gh, capsys):
    assert cli.main(["indie", "bet", "alpha", "--users", "100"]) == 0
    assert _project(_board(), "alpha")["users"]["source"] == "typed"
    assert cli.main(["indie", "bet", "alpha", "--users-command", f'{sys.executable} -c "print({USERS})"']) == 0
    u = _project(_board(), "alpha")["users"]
    assert u["value"] == USERS and u["source"] == "command"


def test_mrr_reads_stripe_with_a_read_only_key(no_gh, monkeypatch):
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", str(FIXTURES / "http"))
    monkeypatch.setenv("SYNTHETIC_STRIPE_KEY", "rk_test_synthetic")
    assert cli.main(["indie", "bet", "alpha", "--mrr-stripe", "env:SYNTHETIC_STRIPE_KEY"]) == 0
    m = _project(_board(), "alpha")["mrr"]
    assert m["value"] == 40.0 and m["source"] == "stripe"  # 2 x $15 a month + $120 a year / 12


def test_revenue_is_last_months_income_with_its_change(no_gh):
    assert cli.main(["indie", "income", "--yes", "--month", "2026-09", "--amount", "100", "--bet", "alpha"]) == 0
    assert cli.main(["indie", "income", "--yes", "--month", "2026-10", "--amount", "150", "--bet", "alpha"]) == 0
    r = _project(_board(), "alpha")["revenue"]
    assert r["value"] == 150.0 and r["change_pct"] == 50.0 and r["month"] == "2026-10"
    assert _project(_board(), "beta")["revenue"]["value"] is None


def test_attention_items_come_first(fake_gh):
    ids = [p["attention"]["level"] for p in _board()["projects"]]
    assert ids == sorted(ids, key={"now": 0, "soon": 1, "ok": 2}.get)


def test_a_bad_deadline_or_secret_reference_is_refused(no_gh, capsys):
    assert cli.main(["indie", "bet", "alpha", "--deadline", "next week"]) != 0
    assert cli.main(["indie", "bet", "alpha", "--mrr-stripe", "rk_live_pasted_key"]) != 0
    assert "rk_live_pasted_key" not in json.dumps(indie.bets())


def test_numbers_and_words_never_reach_an_agent_or_the_event_log(no_gh, monkeypatch, capsys, tmp_path):
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    indie.set_bet("alpha", kind="product", hypothesis=f"{CANARY} people pay", metric="weekly users", success=10, pivot=3, goal=f"{CANARY} goal")
    assert cli.main(["indie", "bet", "alpha", "--users", str(USERS), "--mrr", str(MRR_TYPED)]) == 0
    assert cli.main(["indie", "income", "--yes", "--month", "2026-10", "--amount", INCOME, "--bet", "alpha"]) == 0
    capsys.readouterr()
    assert cli.main(["indie", "dashboard", "--json"]) == 0  # not a tty: an agent
    out = capsys.readouterr().out
    data = json.loads(out)
    alpha = _project(data, "alpha")
    assert alpha["users"]["known"] is True and alpha["mrr"]["known"] is True and alpha["revenue"]["known"] is True
    for secret in (str(USERS), str(MRR_TYPED), INCOME, CANARY):
        assert secret not in out
    assert cli.main(["indie", "dashboard"]) == 0
    text = capsys.readouterr().out
    for secret in (str(USERS), str(MRR_TYPED), INCOME, CANARY):
        assert secret not in text
    log = "".join(p.read_text() for p in Path(os.environ["CAREERBREW_HOME"]).rglob("events*.jsonl"))
    assert "indie.dashboard" in log
    for secret in (str(USERS), str(MRR_TYPED), INCOME, CANARY):
        assert secret not in log


def test_the_owner_page_shows_the_numbers(no_gh):
    assert cli.main(["indie", "bet", "alpha", "--users", str(USERS)]) == 0
    assert _project(server.indie_view(), "alpha")["users"]["value"] == USERS


def test_corporate_machine_refuses_the_dashboard(no_gh, capsys):
    machine.set_role("corporate", "")
    with pytest.raises(indie_dashboard.DashboardError):
        _board()
    with pytest.raises(server.ApiError):
        server.indie_view()
    assert "/api/indie" in server.JOB_PATHS
    assert cli.main(["indie", "dashboard"]) != 0


def test_a_killed_bet_leaves_the_board(no_gh):
    assert cli.main(["indie", "decide", "gamma", "kill", "--yes"]) == 0
    assert "gamma" not in [p["id"] for p in _board()["projects"]]
