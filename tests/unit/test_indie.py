"""US-112: independent mode. Each personal repo is an income bet; `/indie` ranks them, measures outcomes
per agent-hour, and reviews weekly. Synthetic repos and numbers only."""

from __future__ import annotations

import json
import os
import statistics
import subprocess
import sys
from pathlib import Path

import pytest

from careerbrew import actions, cli, config, connectors, indie, machine, runs, store
from careerbrew.work import projects, sessions

NOW = "2026-11-19T10:00+00:00"
AMOUNT = "43217"
CANARY = "zq-indie-canary-5"
TASKS = "# Tasks\n\n## P1\n\n- [ ] A blocked one\n  - **ID**: blocked-1\n  - **Blocked**: owner step\n\n- [ ] The first open one\n  - **ID**: open-{name}\n"


def _git(path: Path, *args: str, when: str = "") -> None:
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    if when:
        env |= {"GIT_AUTHOR_DATE": when, "GIT_COMMITTER_DATE": when}
    subprocess.run(["git", "-C", str(path), "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", *args], check=True, capture_output=True, env=env)


def _repo(root: Path, name: str, commits: list[tuple[str, str]]) -> Path:
    path = root / name
    path.mkdir(parents=True)
    _git(path, "init", "-q", "-b", "main")
    (path / "TASKS.md").write_text(TASKS.format(name=name), encoding="utf-8")
    _git(path, "add", "-f", "TASKS.md")
    for when, subject in commits:
        _git(path, "commit", "-q", "--allow-empty", "-m", subject, when=when)
    return path


@pytest.fixture(autouse=True)
def apps(tmp_path, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", NOW)
    cli.main(["init"])
    root = tmp_path / "apps"
    _repo(root, "alpha", [("2026-11-03T10:00+00:00", "feat: early"), ("2026-11-18T15:00+00:00", "feat: one"), ("2026-11-18T16:00+00:00", "fix: two"), ("2026-11-18T17:00+00:00", "docs: not an outcome")])
    _repo(root, "beta", [("2026-11-18T09:00+00:00", "chore: upkeep only")])
    _repo(root / "tooling", "gamma", [("2026-11-10T09:00+00:00", "perf: faster")])
    (root / "notes").mkdir()
    config.set_value("indie_roots", str(root))
    return root


def _activate(name: str, kind: str = "product") -> None:
    indie.set_bet(name, kind=kind, hypothesis=f"{CANARY} people pay for {name}", metric="weekly users", success=10, pivot=3, measure=BASELINE)
    assert cli.main(["indie", "decide", name, "activate", "--yes"]) == 0


BASELINE = f'{sys.executable} -c "print(5)"'


def _plan() -> dict:
    return indie.plan()


def test_scan_finds_repos_two_levels_deep_and_proposes_each_once():
    got = indie.scan()
    assert got["bets"] == ["alpha", "beta", "gamma"] and got["added"] == ["alpha", "beta", "gamma"]
    assert indie.scan()["added"] == []
    assert {b["state"] for b in indie.bets().values()} == {"proposed"}


def test_indie_repos_limits_the_bets_to_the_named_repos():
    config.set_value("indie_repos", "alpha, gamma")
    assert indie.scan()["bets"] == ["alpha", "gamma"]


def test_a_bet_with_no_hypothesis_is_a_question_for_the_owner_not_work():
    p = _plan()
    assert p["sessions"] == [] and p["questions"] == ["alpha", "beta", "gamma"]
    assert all(b["next"]["kind"] == "question" and not b["slot"] for b in p["bets"])
    assert p["coverage"] == {"repos": 3, "with_next_action": 3, "with_task": 0}


def test_only_the_owner_activates_a_bet_and_only_with_a_full_hypothesis(capsys):
    indie.scan()
    assert cli.main(["indie", "decide", "alpha", "activate"]) == 2
    assert "add --yes after the owner says so" in capsys.readouterr().out
    assert cli.main(["indie", "decide", "alpha", "activate", "--yes"]) == 2
    assert "lacks kind, hypothesis, metric, success, pivot, measure" in capsys.readouterr().out
    _activate("alpha")
    assert indie.bets()["alpha"]["state"] == "active"
    assert "alpha" in projects._load()  # noqa: SLF001 (a session needs the project record)


@pytest.mark.parametrize("args", [["goal", "--monthly", "2"], ["income", "--month", "2026-10", "--amount", "0"], ["measure", "alpha", "--value", "0"]])
def test_indie_write_requires_owner_confirmation(args, capsys):
    indie.scan()
    _activate("alpha")
    before = indie.progress(), indie.readings()
    capsys.readouterr()
    assert cli.main(["indie", *args, "--json"]) == 2
    out = capsys.readouterr().out
    assert "--yes" in out
    assert all(word not in out for word in ("percent", "KEEP", "WATCH", "PIVOT"))
    assert (indie.progress(), indie.readings()) == before


def test_stored_measure_and_confirmed_web_writes():
    indie.scan()
    _activate("alpha")
    assert cli.main(["indie", "measure", "alpha"]) == 0
    for name, fields in [
        ("indie.goal", {"monthly": 2}),
        ("indie.income", {"month": "2026-10", "amount": 0}),
        ("indie.measure", {"id": "alpha", "value": 0}),
    ]:
        with pytest.raises(actions.ActionError, match="confirm to run"):
            actions.run(name, fields)
        assert actions.run(name, fields, confirm=True)["exit"] == 0
    assert indie.progress()["months_recorded"] == 1
    assert indie.readings()[-1]["value"] == 0


def test_an_active_bet_gets_a_session_and_its_first_unblocked_task():
    indie.scan()
    _activate("alpha")
    p = _plan()
    assert p["sessions"] == ["alpha"]
    top = p["bets"][0]
    assert top["bet"] == "alpha" and top["slot"] and top["next"]["kind"] == "task"
    assert top["next"]["id"] == "open-alpha" and top["next"]["priority"] == "P1"


def test_red_first_prefers_owned_open_failure_in_current_repo(apps, home, monkeypatch):
    _git(apps / "alpha", "remote", "add", "origin", "git@github.com:example/alpha.git")
    indie.scan()
    _activate("alpha")
    store.write_yaml(home / "work" / "connectors.yaml", {"connectors": [{"kind": "github", "token": "env:CB_TEST_GITHUB"}]})
    monkeypatch.setenv("CB_TEST_GITHUB", "synthetic")
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", str(Path(__file__).resolve().parents[1] / "fixtures" / "http"))
    read = connectors.http_json
    queries = []

    def capture(url, headers, body, **kwargs):
        queries.append(body["variables"]["filter"])
        return read(url, headers, body, **kwargs)

    monkeypatch.setattr(connectors, "http_json", capture)
    assert _plan()["bets"][0]["next"]["kind"] == "task"
    assert not queries
    config.set_value("indie_red_first", "true")
    assert _plan()["bets"][0]["next"] == {"kind": "red_pr", "number": 8, "do": "fix failing checks on PR #8"}
    assert queries == ["repo:example/alpha is:pr is:open author:@me status:failure sort:created-asc"]

    _git(apps / "alpha", "remote", "set-url", "origin", "https://github.com/example/other.git")
    assert _plan()["bets"][0]["next"]["id"] == "open-alpha"
    assert "repo:example/other " in queries[-1]
    monkeypatch.delenv("CB_TEST_GITHUB")
    assert _plan()["bets"][0]["next"]["id"] == "open-alpha"


def test_active_bet_prefers_its_first_open_unblocked_task(apps):
    indie.scan()
    _activate("alpha")
    queue = apps / "alpha" / "TASKS.md"
    queue.write_text(
        "## P0\n- [ ] Project work\n  - **ID**: general\n"
        "- [x] Finished\n  - **ID**: finished\n  - **Bet**: alpha\n"
        "- [ ] Another bet\n  - **ID**: other\n  - **Bet**: alpha-two\n"
        "- [ ] Waiting\n  - **ID**: waiting\n  - **Bet**: alpha\n  - **Blocked by**: owner\n"
        "## P1\n- [ ] First matching task\n  - **Bet**: alpha\n  - **ID**: sample\n"
        "- [ ] Later matching task\n  - **ID**: later\n  - **Bet**: alpha\n",
        encoding="utf-8",
    )
    action = _plan()["bets"][0]["next"]
    assert action["id"] == "sample"
    assert action["priority"] == "P1"
    queue.write_text(queue.read_text(encoding="utf-8").replace("**Bet**: alpha\n", "**Bet**: beta\n"), encoding="utf-8")
    assert _plan()["bets"][0]["next"]["id"] == "general"


def test_the_plan_carries_the_attention_legend_and_no_name_colors():
    indie.scan()
    _activate("alpha")
    p = _plan()
    assert p["attention"] == sessions.ATTENTION and "session_colors" not in p
    assert [v["emoji"] for v in p["attention"].values()] == ["🔴", "🟡", "🟢", "⚪"]
    assert "re-title" in " ".join(p["flow"]) and "re-title it each time" in p["contract"]


def test_ranking_moves_sessions_toward_the_bet_whose_work_pays_back():
    indie.scan()
    for name in ("alpha", "beta", "gamma"):
        _activate(name)
    config.set_value("work_session_cap", "2")
    assert [b["bet"] for b in indie.rank() if b["slot"]] == ["alpha", "gamma"]  # untried: most recent outcomes first
    indie.log_day("alpha", 2.0, day="2026-11-18")  # two outcomes since that day
    indie.log_day("beta", 2.0, day="2026-11-18")  # none
    rows = {b["bet"]: b for b in indie.rank()}
    assert rows["gamma"]["rank"] == 1 and rows["gamma"]["slot"]  # the untried bet is tried first
    assert rows["alpha"]["score"] > rows["beta"]["score"]
    assert rows["alpha"]["slot"] and not rows["beta"]["slot"]
    indie.log_day("gamma", 2.0, day="2026-11-18")
    assert [b["bet"] for b in indie.rank() if b["slot"]][0] == "alpha"


def test_a_bet_under_its_pivot_line_twice_is_held_until_the_owner_decides(capsys):
    indie.scan()
    _activate("alpha")
    assert cli.main(["indie", "measure", "--yes", "alpha", "--value", "1"]) == 0
    assert _plan()["sessions"] == ["alpha"]  # one reading does not hold it
    assert cli.main(["indie", "measure", "--yes", "alpha", "--value", "2"]) == 0
    assert "held until the owner decides" in capsys.readouterr().out
    p = _plan()
    assert p["sessions"] == [] and "alpha" in p["questions"]
    assert next(b for b in p["bets"] if b["bet"] == "alpha")["next"]["kind"] == "decide"
    assert cli.main(["indie", "decide", "alpha", "persevere", "--yes"]) == 0
    assert _plan()["sessions"] == ["alpha"]
    indie.measure("alpha", 12)
    indie.measure("alpha", 1)
    assert _plan()["sessions"] == ["alpha"]  # KEEP then PIVOT: not two in a row


def test_readings_are_keep_watch_or_pivot_and_lower_is_better_flips_them():
    indie.scan()
    _activate("alpha")
    assert [indie.measure("alpha", v)["status"] for v in (12, 5, 2)] == ["KEEP", "WATCH", "PIVOT"]
    indie.set_bet("alpha", higher_is_better=False, success=3, pivot=10)
    assert [indie.measure("alpha", v)["status"] for v in (2, 5, 12)] == ["KEEP", "WATCH", "PIVOT"]


@pytest.mark.parametrize(("command", "reason"), [("~/bin/tool", "~"), ("tool&&next", "&&"), ("tool|next", "|"), ("tool;next", ";"), ("cd folder", "cd")])
def test_measure_rejects_shell_syntax_before_saving(command, reason, capsys):
    indie.scan()
    indie.set_bet("alpha", measure=BASELINE)
    assert cli.main(["indie", "bet", "alpha", "--yes", "--measure", command]) == 2
    error = capsys.readouterr().out
    assert "no shell" in error and reason in error
    assert indie.bet("alpha")["measure"] == BASELINE


def test_measure_accepts_quoted_and_escaped_literals():
    indie.scan()
    command = rf"""{sys.executable} -c "import sys; print(len(sys.argv) - 1)" '~/demo' "&&" \| ';' cd"""
    indie.set_bet("alpha", measure=command)
    assert indie.measure("alpha")["value"] == 5


def test_sponsors_measure_records_a_zero_reading_and_reports_its_day(apps, tmp_path, monkeypatch, capsys):
    fixtures = tmp_path / "http" / "api.github.com"
    fixtures.mkdir(parents=True)
    reply = fixtures / "graphql.json"
    reply.write_text(json.dumps({"data": {"viewer": {"sponsorshipsAsMaintainer": {"totalCount": 0}}}}))
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", str(fixtures.parent))
    monkeypatch.setenv("PATH", os.pathsep.join([str(tmp_path), str(Path(sys.executable).parent), os.environ["PATH"]]))
    indie.scan()
    indie.set_bet("alpha", measure="careerbrew-sponsors-count")
    assert indie.measure("alpha")["value"] == 0
    reply.write_text(json.dumps({"errors": [{"message": CANARY}], "data": {"viewer": None}}))
    with pytest.raises(indie.IndieError, match="no reading recorded"):
        indie.measure("alpha")
    assert len(indie.readings("alpha")) == 1
    capsys.readouterr()
    assert cli.main(["indie", "bets", "--json"]) == 0
    by_id = {row["bet"]: row for row in json.loads(capsys.readouterr().out)["bets"]}
    assert by_id["alpha"]["last_read_day"] == indie.readings("alpha")[0]["at"][:10]
    assert by_id["beta"]["last_read_day"] is None


@pytest.mark.parametrize("count", [None, True, -1, "2"])
def test_sponsors_helper_refuses_invalid_counts(count, monkeypatch, capsys):
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", "unused")
    monkeypatch.setattr(connectors, "http_json", lambda *args, **kwargs: {"data": {"viewer": {"sponsorshipsAsMaintainer": {"totalCount": count}}}})
    capsys.readouterr()
    assert indie.sponsors_count_command() == 1
    assert capsys.readouterr().out == ""


def test_sponsors_uses_only_the_signed_in_account_and_requests_only_the_count(tmp_path, monkeypatch, capsys):
    gh = tmp_path / "gh"
    gh.write_text("""#!/bin/sh
[ "$*" = 'api --hostname github.com graphql -f query={ viewer { sponsorshipsAsMaintainer(first: 1, activeOnly: true, includePrivate: true) { totalCount } } }' ] || exit 1
[ -z "$GH_TOKEN$GITHUB_TOKEN" ] || exit 1
echo '{"data":{"viewer":{"sponsorshipsAsMaintainer":{"totalCount":17}}}}'
""")
    gh.chmod(0o700)
    monkeypatch.delenv("CAREERBREW_HTTP_FIXTURES", raising=False)
    monkeypatch.setenv("GH_TOKEN", CANARY)
    monkeypatch.setenv("GITHUB_TOKEN", CANARY)
    monkeypatch.setenv("PATH", str(tmp_path) + os.pathsep + os.environ["PATH"])
    capsys.readouterr()
    assert indie.sponsors_count_command() == 0
    assert capsys.readouterr().out == "17\n"
    gh.write_text(f"#!/bin/sh\necho {CANARY} >&2\nexit 1\n")
    assert indie.sponsors_count_command() == 1
    captured = capsys.readouterr()
    assert captured.out == "" and CANARY not in captured.err


def test_corporate_sponsors_helper_stops_before_github(monkeypatch):
    monkeypatch.setattr(machine, "role", lambda: "corporate")
    monkeypatch.setattr(connectors, "github_sponsors_count", lambda: pytest.fail("unexpected GitHub request"))
    assert indie.sponsors_count_command() == 1


def test_a_measure_command_runs_in_the_repo_without_a_shell(apps):
    indie.scan()
    _activate("alpha")
    (apps / "alpha" / "value.txt").write_text("7\n", encoding="utf-8")
    indie.set_bet("alpha", measure=f"{sys.executable} -c \"print('users'); print(open('value.txt').read())\"")
    assert indie.measure("alpha")["value"] == 7.0
    indie.set_bet("alpha", measure=f"{sys.executable} -c \"print('no number')\"")
    with pytest.raises(indie.IndieError, match="must print a number"):
        indie.measure("alpha")


def test_tool_bets_get_at_most_one_session_a_day():
    indie.scan()
    _activate("alpha", "enabler")
    _activate("gamma", "enabler")
    _activate("beta")
    rows = {b["bet"]: b for b in indie.rank()}
    assert rows["beta"]["slot"] and sum(rows[n]["slot"] for n in ("alpha", "gamma")) == 1
    assert "at most 1 tool bet a day" in next(rows[n]["reason"] for n in ("alpha", "gamma") if not rows[n]["slot"])


def test_paused_and_killed_bets_get_no_session():
    indie.scan()
    _activate("alpha")
    _activate("beta")
    indie.decide("alpha", "pause")
    indie.decide("beta", "kill")
    p = _plan()
    assert p["sessions"] == [] and "alpha" not in p["questions"]


def test_review_counts_outcomes_per_week_and_what_each_one_cost():
    indie.scan()
    indie.log_day("alpha", 3.0, asks=1, day="2026-11-18")
    got = indie.review(4)
    weeks = got["weeks"]
    assert [w["week_ending"] for w in weeks] == ["2026-10-29", "2026-11-05", "2026-11-12", "2026-11-19"]
    assert [w["outcomes"] for w in weeks] == [0, 1, 1, 2]  # feat, perf, then feat + fix; docs and chore are upkeep
    assert weeks[3]["agent_hours"] == 3.0 and weeks[3]["hours_per_outcome"] == 1.5 and weeks[3]["asks_per_outcome"] == 0.5
    assert weeks[1]["agent_hours"] is None and weeks[1]["hours_per_outcome"] is None  # missing hours are not zero
    assert got["trend"]["outcomes"] == {"earlier": 0.5, "recent": 1.5}
    assert {b["bet"]: b["outcomes"] for b in got["bets"]} == {"alpha": 3, "beta": 0, "gamma": 1}


def test_agent_hours_come_from_the_owners_command_when_it_is_set(tmp_path):
    indie.scan()
    fake = tmp_path / "agent-time.py"
    fake.write_text("import json, sys\nproject, days = sys.argv[1], int(sys.argv[2])\nprint(json.dumps({'toolMs': days * 3_600_000 // 7 if project == 'alpha' else 0}))\n", encoding="utf-8")
    config.set_value("indie_agent_time_command", f"{sys.executable} {fake} {{project}} {{days}}")
    indie.log_day("alpha", 3.0, asks=1, day="2026-11-18")
    review = indie.review(4)
    weeks = review["weeks"]
    assert [w["agent_hours"] for w in weeks] == [1.0] * 4
    assert weeks[-1]["hours_per_outcome"] == 0.5
    assert weeks[-2]["asks_per_outcome"] is None
    assert review["trend"]["asks_per_outcome"]["recent"] == 0.5
    assert review["trend"]["asks_per_outcome"]["earlier"] is None


def test_end_records_hours_and_asks_from_the_days_sessions(monkeypatch):
    indie.scan()
    _activate("alpha")
    sessions.open_session("alpha", "sess-alpha")
    sessions.ask("sess-alpha", "Ship the synthetic change?", recheck="https://example.com/decision")
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-19T11:30+00:00")
    rows = indie.end()
    assert rows == [{"id": "2026-11-19:alpha", "day": "2026-11-19", "bet": "alpha", "hours": 1.5, "asks": 1, "session": "sess-alpha"}]
    assert indie.end({"alpha": 0.5})[0]["hours"] == 0.5
    assert len(indie.day_rows()) == 1  # one row per bet and day


def test_no_amount_and_no_hypothesis_leave_through_agent_output(capsys):
    indie.scan()
    _activate("alpha")
    assert cli.main(["indie", "goal", "--yes", "--monthly", AMOUNT, "--by", "2027-12-31"]) == 0
    assert cli.main(["indie", "income", "--yes", "--month", "2026-10", "--amount", "4321.7", "--bet", "alpha"]) == 0
    for argv in (["goal"], ["goal", "--json"], ["income", "--json"], ["bets", "--json"], ["bet", "alpha", "--json"], ["bet", "alpha"], ["run", "--json"], ["review", "--json"], ["run"], ["review"]):
        assert cli.main(["indie", *argv]) == 0
    out = capsys.readouterr().out
    assert "10.0% of the target" in out
    assert AMOUNT not in out and "4321" not in out and CANARY not in out
    page = runs.indie_day(indie.plan())
    assert AMOUNT not in json.dumps([vars(i) for i in [*page.done, *page.next, *page.blockers]]) and CANARY not in page.headline


def test_the_owner_reads_a_bets_hypothesis_in_their_own_terminal(capsys, monkeypatch):
    indie.scan()
    _activate("alpha")
    monkeypatch.setattr(cli, "may_show_business", lambda: True)
    assert cli.main(["indie", "bet", "alpha"]) == 0
    assert CANARY in capsys.readouterr().out


def test_bad_input_is_refused_with_the_story(capsys):
    indie.scan()
    assert cli.main(["indie", "bet", "nope"]) == 2
    assert cli.main(["indie", "goal", "--yes", "--monthly", "-5"]) == 2
    assert cli.main(["indie", "income", "--yes", "--amount", "5"]) == 2
    assert cli.main(["indie", "end", "--hours", "alpha"]) == 2
    out = capsys.readouterr().out
    assert out.count("breaks US-112") == 4


def test_indie_is_refused_on_a_corporate_machine(capsys):
    machine.set_role("corporate", "")
    assert cli.main(["indie", "run", "--json"]) == 2
    assert "personal-only" in capsys.readouterr().out


def test_the_day_page_lists_sessions_and_owner_decisions():
    indie.scan()
    _activate("alpha")
    page = runs.indie_day(indie.plan())
    assert page.counts == {"bets": 3, "with_next_action": 3, "sessions": 1, "questions": 2}
    assert any(i.id == "ask-beta" for i in page.next) and any(i.id == "goal" for i in page.next)


def test_the_ranking_beats_round_robin_in_a_seeded_eight_week_simulation():
    gain = indie.simulation_gain()
    assert gain["mean"] >= 0.30 and gain["p10"] >= 0.20 and gain["worst"] > 0, gain
    seeds = range(100, 300)
    mine = [indie.simulate("ucb", s) for s in seeds]
    control = [indie.simulate("round-robin", s) for s in seeds]

    def mean(rows, weeks, key):
        return statistics.mean(sum(r[w][key] for w in weeks) / len(weeks) for r in rows)

    assert mean(mine, (6, 7), "hours_per_outcome") < 0.85 * mean(mine, (0, 1), "hours_per_outcome")  # it gets cheaper as it learns
    assert mean(mine, (6, 7), "outcomes") > 1.15 * mean(mine, (0, 1), "outcomes")  # and delivers more
    assert mean(mine, (6, 7), "outcomes") > 1.4 * mean(control, (6, 7), "outcomes")
    assert indie.simulate("ucb", 7) == indie.simulate("ucb", 7)  # seeded: the same run every time


def test_an_active_bet_that_lost_a_field_gets_no_session():
    indie.scan()
    _activate("alpha")
    indie.set_bet("alpha", metric="")
    p = _plan()
    row = next(b for b in p["bets"] if b["bet"] == "alpha")
    assert p["sessions"] == [] and "alpha" in p["questions"] and row["next"]["kind"] == "question" and "lacks metric" in row["reason"]


def test_a_failed_measure_command_records_no_reading(apps):
    indie.scan()
    _activate("alpha")
    indie.set_bet("alpha", measure=f'{sys.executable} -c "print(0); raise SystemExit(3)"')
    with pytest.raises(indie.IndieError, match="failed .exit 3.: no reading recorded"):
        indie.measure("alpha")
    assert [r.get("baseline") for r in indie.readings("alpha")] == [True]  # only the baseline that activation took
    with pytest.raises(indie.IndieError, match="unbalanced quote"):
        indie.set_bet("alpha", measure="echo 'open")


def test_an_agent_never_sees_a_reading_or_a_line(monkeypatch, capsys):
    indie.scan()
    _activate("alpha")
    monkeypatch.setattr(cli, "may_show_business", lambda: False)
    capsys.readouterr()
    assert cli.main(["indie", "measure", "--yes", "alpha", "--value", "4242"]) == 0
    assert cli.main(["indie", "measure", "--yes", "alpha", "--value", "4242", "--json"]) == 0
    assert cli.main(["indie", "bet", "alpha", "--json"]) == 0
    out = capsys.readouterr().out
    assert "4242" not in out and CANARY not in out and '"has_success": true' in out and '"success"' not in out


@pytest.mark.parametrize(("flag", "value"), [("--measure", "echo 9"), ("--measure", ""), ("--success", "11"), ("--pivot", "4")])
def test_only_the_owner_changes_a_stored_command_or_line(flag, value, capsys):
    indie.scan()
    _activate("alpha")
    before = indie.bet("alpha")
    capsys.readouterr()
    assert cli.main(["indie", "bet", "alpha", flag, value, "--kind", "sponsors", "--users", "5"]) == 2
    assert f"changing {flag} of bet alpha" in capsys.readouterr().out
    assert indie.bet("alpha") == before and not indie._file("facts.jsonl").exists()
    assert cli.main(["indie", "bet", "alpha", flag, value, "--yes"]) == 0
    assert indie.bet("alpha") != before


def test_a_first_or_unchanged_command_and_line_need_no_yes():
    indie.scan()
    first = ["indie", "bet", "alpha", "--measure", BASELINE, "--success", "10", "--pivot", "3"]
    assert cli.main(first) == 0
    assert cli.main(first) == 0
    assert indie.measure("alpha")["value"] == 5


def test_the_trend_is_total_cost_over_total_outcomes():
    indie.scan()
    indie.log_day("alpha", 3.0, asks=1, day="2026-11-18")
    indie.log_day("gamma", 4.0, asks=2, day="2026-11-10")
    trend = indie.review(4)["trend"]
    assert trend["hours_per_outcome"] == {"earlier": None, "recent": round(7.0 / 3, 2)}  # weeks 3 and 4: 7 hours, 3 outcomes
    assert trend["asks_per_outcome"]["recent"] == 1.0
    assert indie.plan()["coverage"]["with_task"] == 0
    with pytest.raises(indie.IndieError, match="--by is a date"):
        indie.set_goal(100, "soon")


def test_each_bet_session_starts_on_the_default_model_and_effort():
    assert indie.plan()["session_start"] == {"model": "opus", "model_id": "claude-opus-5-5", "effort": "low"}


def test_a_changed_session_model_and_effort_show_in_the_plan():
    config.set_value("indie_session_model", "sonnet")
    config.set_value("indie_session_effort", "medium")
    assert indie.plan()["session_start"] == {"model": "sonnet", "model_id": "claude-sonnet-5-5", "effort": "medium"}
    rows = {r["key"]: r for r in config.effective()}
    assert rows["indie_session_effort"]["source"] == "settings.yaml" and rows["indie_session_effort"]["default"] == "low"


def test_a_bad_session_effort_or_model_is_refused_and_the_old_value_stays():
    with pytest.raises(ValueError, match="use one of low, medium, high, xhigh, max"):
        config.set_value("indie_session_effort", "turbo")
    with pytest.raises(ValueError, match="use one of"):
        config.set_value("indie_session_model", "claude-opus-5-5")  # the id lives in config/models.yaml; the setting names its alias
    assert config.get("indie_session_effort") == "low" and config.get("indie_session_model") == "opus"


def test_measurement_comes_before_the_bet(capsys):
    """Owner, 2026-11-29: a bet is activated only with a measure command that runs; its first reading is the baseline."""
    indie.scan()
    indie.set_bet("alpha", kind="product", hypothesis=f"{CANARY} people pay", metric="weekly users", success=10, pivot=3)
    assert cli.main(["indie", "decide", "alpha", "activate", "--yes"]) == 2
    assert "lacks measure" in capsys.readouterr().out
    indie.set_bet("alpha", measure=f'{sys.executable} -c "raise SystemExit(4)"')
    with pytest.raises(indie.IndieError, match="baseline reading failed"):
        indie.decide("alpha", "activate")
    assert indie.bets()["alpha"]["state"] == "proposed" and indie.readings("alpha") == []
    indie.set_bet("alpha", measure=f'{sys.executable} -c "print(1)"')
    assert indie.decide("alpha", "activate")["state"] == "active"
    assert [(r["value"], r.get("baseline")) for r in indie.readings("alpha")] == [(1.0, True)]
    indie.measure("alpha", 1)  # one PIVOT reading after the baseline: the baseline never counts toward a hold
    assert not indie.held("alpha", indie.bets()["alpha"])


def test_an_active_bet_with_no_measure_command_builds_it_first():
    indie.scan()
    _activate("alpha")
    indie.set_bet("alpha", measure="")
    row = next(b for b in _plan()["bets"] if b["bet"] == "alpha")
    assert row["slot"] and row["next"]["kind"] == "measure" and "measurement comes first" in row["reason"]


def _hand_written_settings(**values) -> None:
    from careerbrew import config_io

    config_io.write_settings(config_io.read_settings() | values)


def test_a_hand_edited_bad_model_or_effort_falls_back_with_a_warning():
    _hand_written_settings(indie_session_model="gone", indie_session_effort="Low")
    got = indie.plan()["session_start"]
    assert (got["model"], got["model_id"], got["effort"]) == ("opus", "claude-opus-5-5", "low")
    assert "indie_session_model 'gone'" in got["warning"] and "indie_session_effort 'Low'" in got["warning"]


def test_only_a_bad_effort_keeps_the_valid_model_and_warns_about_the_effort_alone():
    config.set_value("indie_session_model", "sonnet")
    _hand_written_settings(indie_session_effort="turbo")
    got = indie.session_start()
    assert (got["model"], got["model_id"], got["effort"]) == ("sonnet", "claude-sonnet-5-5", "low")
    assert "indie_session_effort 'turbo'" in got["warning"] and "indie_session_model" not in got["warning"]


@pytest.mark.parametrize("alias", [None, "", "  ", " opus ", "None"])
def test_a_blank_none_or_padded_alias_never_becomes_a_session_model(monkeypatch, alias):
    from careerbrew import models, store

    real = store.read_yaml
    table = {None: "claude-none-1", "  ": "claude-blank-1", " sonnet ": "claude-sonnet-5-5", "opus": "claude-opus-5-5", 7: "claude-int-1"}
    monkeypatch.setattr(store, "read_yaml", lambda path, default=None: {"session_models": table} if path.name == "models.yaml" else real(path, default))
    assert models.session_models() == {"sonnet": "claude-sonnet-5-5", "opus": "claude-opus-5-5"}
    _hand_written_settings(indie_session_model=alias)
    got = indie.session_start()
    assert (got["model"], got["model_id"]) == ("opus", "claude-opus-5-5")
    assert "indie_session_model" in got["warning"]


def test_a_valid_choice_has_no_warning():
    config.set_value("indie_session_model", "haiku")
    assert "warning" not in indie.session_start()


def test_no_session_models_in_models_yaml_is_a_clear_error(monkeypatch):
    from careerbrew import models

    monkeypatch.setattr(models, "session_models", lambda: {})
    with pytest.raises(indie.IndieError, match="config/models.yaml has no session_models alias 'opus'"):
        indie.session_start()


@pytest.mark.parametrize("raw", [{"opus": ""}, {"opus": None}, {"opus": "  "}, ["opus"], "opus"])
def test_a_blank_or_malformed_session_model_is_never_passed_on(monkeypatch, raw):
    from careerbrew import models, store

    real = store.read_yaml
    monkeypatch.setattr(store, "read_yaml", lambda path, default=None: {"session_models": raw} if path.name == "models.yaml" else real(path, default))
    assert models.session_models() == {}
    with pytest.raises(indie.IndieError, match="session_models"):
        indie.session_start()


def test_the_shipped_models_yaml_has_the_default_session_alias():
    from careerbrew import config, models

    known = models.session_models()
    assert known[str(config.DEFAULTS["indie_session_model"][0])].startswith("claude-")


def test_declared_issue_queue_prefers_the_active_bet(tmp_path, monkeypatch):
    import json
    import subprocess

    (tmp_path / "Agentfile.yaml").write_text("task_backend: github-issues\nrepo: example/project\n")
    rows = [
        {"number": 1, "body": "- **ID**: general", "labels": [{"name": "priority/P0"}]},
        {"number": 2, "body": "- **ID**: waiting\n- **Bet**: sample", "labels": [{"name": "blocked"}]},
        {"number": 3, "body": "- **ID**: sample-task\n- **Bet**: sample", "labels": [{"name": "priority/P1"}]},
    ]

    def read_issues(args, **kwargs):
        assert any("repos/example/project/issues?" in arg for arg in args)
        return subprocess.CompletedProcess(args, 0, json.dumps([rows]), "")

    monkeypatch.setattr(subprocess, "run", read_issues)
    assert indie.next_action({"path": str(tmp_path)}, "sample")["id"] == "sample-task"
    assert indie.next_action({"path": str(tmp_path)}, "other")["id"] == "general"


def test_first_reading_refuses_early_and_plans_only_due_bets(monkeypatch):
    indie.scan()
    indie.set_bet("alpha", first_reading="2026-11-20")
    _activate("alpha")
    _activate("beta")
    with pytest.raises(indie.IndieError, match="2026-11-20"):
        indie.measure("alpha", 0)
    assert [r.get("baseline") for r in indie.readings("alpha")] == [True]
    assert _plan()["measure_bets"] == ["beta"]
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-20T12:00+00:00")
    assert set(_plan()["measure_bets"]) == {"alpha", "beta"}
    assert indie.measure("alpha", 0)["status"] == "PIVOT"


def test_first_reading_undo_preserves_other_bets_and_decision_boundary():
    indie.scan()
    _activate("alpha")
    _activate("beta")
    indie.measure("alpha", 0)
    indie.decide("alpha", "persevere")
    indie.measure("beta", 7)
    undo = ["indie", "measure", "alpha", "--remove-last"]
    assert cli.main(undo) == 2
    assert len(indie.readings("alpha")) == 2
    assert cli.main([*undo, "--yes"]) == 0
    assert [r.get("baseline") for r in indie.readings("alpha")] == [True]
    assert indie.readings("beta")[-1]["value"] == 7
    indie.measure("alpha", 0)
    indie.measure("alpha", 0)
    assert indie.held("alpha", indie.bet("alpha"))
    assert cli.main([*undo, "--yes"]) == 0
    assert not indie.held("alpha", indie.bet("alpha"))
