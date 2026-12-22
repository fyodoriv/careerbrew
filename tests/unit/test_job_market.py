"""Job-market facts (US-132): the JSON contract cashcast reads, the private merge, and no money facts here."""

import datetime as dt
import json
import re
import statistics
import tomllib

import pytest
import yaml

from careerbrew import actions, machine, paths, plugins, store
from careerbrew.cli import main
from careerbrew.jobs import market

PUBLIC = yaml.safe_load(market.public_path().read_text(encoding="utf-8"))
AMOUNTS = {"low", "mid", "high", "base_low", "base_mid", "base_high"}
# Every field the public file may hold. A new one is a contract change (docs/cashcast.md), never a tax, rent or savings fact.
FIELDS = {
    "pay": {"id", "city", "currency", "role", "level", "company", "salary_only", "reports", "basis", "notes", "source", "confidence"} | AMOUNTS,
    "postings": {"id", "city", "currency", "role", "level", "title", "low", "high", "date", "source", "confidence"},
    "hiring": {"id", "role", "city", "fact", "source", "confidence"},
    "permits": {"id", "country", "fact", "source", "rule_source", "confidence"},
}


def _facts(capsys, *args: str) -> dict:
    assert main(["jobs", "market", "--json", *args]) == 0
    return json.loads(capsys.readouterr().out)


@pytest.fixture(autouse=True)
def _no_reader(monkeypatch):
    monkeypatch.delenv("CAREERBREW_READER", raising=False)


@pytest.fixture
def as_cashcast(monkeypatch):
    monkeypatch.setenv("CAREERBREW_READER", "cashcast")


def _write(home, text: str) -> None:
    store.write_text(home / "jobs" / "market.yaml", text)


def _row(row_id: str, **fields) -> dict:
    return {"id": row_id, "city": "toronto", "role": "ai-engineer", "level": "staff", "currency": "CAD", "low": 1000, "mid": 2000, "high": 3000, **fields}


def test_the_public_facts_hold_no_money_fields():
    assert set(PUBLIC) == {"as_of", "review_by", *market.SECTIONS}
    for section in market.SECTIONS:
        for row in PUBLIC[section]:
            assert set(row) <= FIELDS[section], (section, row["id"], set(row) - FIELDS[section])
            assert not [f for f in row if any(word in f for word in ("tax", "rent", "price", "saving"))], row["id"]
        ids = [row["id"] for row in PUBLIC[section]]
        assert len(ids) == len(set(ids)), section


def test_each_median_matches_its_postings():
    medians = [r for r in PUBLIC["pay"] if r["basis"] == "postings" and not r.get("company")]
    assert medians
    for row in medians:
        posts = [p for p in PUBLIC["postings"] if all(p[f] == row[f] for f in ("city", "role", "level"))]
        assert posts, row["id"]
        expected = {
            "low": statistics.median(p["low"] for p in posts),
            "mid": statistics.median((p["low"] + p["high"]) / 2 for p in posts),
            "high": statistics.median(p["high"] for p in posts),
        }
        for field, value in expected.items():
            assert abs(row[field] - value) <= 500, (row["id"], field, value)


def test_the_posting_sample_follows_its_written_rules():
    """One posting per company, no group without a median, and Toronto counts every job open to all of Canada."""
    companies: dict[tuple, list[str]] = {}
    for post in PUBLIC["postings"]:
        companies.setdefault((post["city"], post["role"], post["level"]), []).append(post["title"].split(",")[0].lower())
    rows = [r for r in PUBLIC["pay"] if r["basis"] == "postings"]
    reports = {(r["city"], r["role"], r["level"]): r["reports"] for r in rows if not r.get("company")}
    assert reports == {group: len(set(names)) for group, names in companies.items()}
    assert reports == {group: len(names) for group, names in companies.items()}
    for row in rows:
        if row.get("company") and row["city"] == "toronto":
            assert row["company"] in companies[row["city"], row["role"], row["level"]], row["id"]


def test_the_json_contract(home, capsys):
    facts = _facts(capsys)
    assert list(facts) == ["schema", "as_of", "review_by", "pay", "postings", "hiring", "permits"]
    assert facts["schema"] == "careerbrew.jobs-market/1"
    assert (facts["as_of"], facts["review_by"]) == (PUBLIC["as_of"], PUBLIC["review_by"])
    for section in market.SECTIONS:
        assert facts[section] == PUBLIC[section], section


def test_filters_keep_permits_and_hiring_rows_with_no_city(home, capsys):
    facts = _facts(capsys, "--role", "AI engineer", "--level", "staff", "--city", "toronto")
    for section in ("pay", "postings"):
        assert facts[section]
        assert {(r["role"], r["level"], r["city"]) for r in facts[section]} == {("ai-engineer", "staff", "toronto")}
    expected = [r["id"] for r in PUBLIC["hiring"] if r["role"] == "ai-engineer" and r.get("city") in (None, "toronto")]
    assert [r["id"] for r in facts["hiring"]] == expected
    assert facts["permits"] == PUBLIC["permits"]


def test_private_rows_win_by_id_and_new_ids_are_added(home, capsys, as_cashcast):
    public_id = PUBLIC["pay"][0]["id"]
    _write(home, yaml.safe_dump({"pay": [dict(PUBLIC["pay"][0], mid=1), _row("offer-exampleco", company="exampleco")]}))
    rows = {r["id"]: r for r in _facts(capsys, "--show")["pay"]}
    assert rows[public_id]["mid"] == 1 and rows[public_id]["private"] is True
    assert rows["offer-exampleco"]["private"] is True
    assert len(rows) == len(PUBLIC["pay"]) + 1


@pytest.mark.parametrize(
    ("text", "message"),
    [
        ("pay: [unclosed", "is not valid YAML"),
        ("- a list", "must be a mapping of sections"),
        ("exampleco: []", "has unknown sections"),
        ("pay: {}\nhiring: 7", "`hiring` must be a list"),
        ("pay: [text]", "`pay` row 1 must be a mapping"),
        ("pay: [{id: x}]", "needs text in: city, role, level, currency"),
        (yaml.safe_dump({"pay": [_row("x", mid="lots")]}), "needs a number in: mid"),
    ],
)
def test_a_broken_private_file_is_a_clear_error(home, capsys, text, message):
    _write(home, text)
    assert main(["jobs", "market", "--json"]) == 2
    out = capsys.readouterr().out
    assert message in out and "jobs/market.yaml" in out


@pytest.mark.parametrize("field", ["role", "level", "city"])
def test_an_unknown_value_lists_the_ones_on_file(home, capsys, field):
    assert main(["jobs", "market", f"--{field}", "nowhere"]) == 2
    out = capsys.readouterr().out
    assert f"unknown {field} `nowhere`; on file: " in out
    assert PUBLIC["pay"][0][field] in out


def _private_offers(home) -> None:
    _write(home, yaml.safe_dump({"pay": [dict(PUBLIC["pay"][0], mid=1234567), _row("offer-exampleco", company="exampleco", role="exampleco-role", mid=7654321)]}))


@pytest.mark.parametrize("args", [(), ("--json",)])
def test_private_rows_are_hidden_without_show(home, capsys, args):
    _private_offers(home)
    assert main(["jobs", "market", *args]) == 0
    out = capsys.readouterr().out
    for secret in ("exampleco", "1234567", "1,234,567", "7654321", "7,654,321"):
        assert secret not in out, secret
    assert "private_hidden" in out if args else "2 private row(s) hidden" in out


def _canary(home) -> None:
    _write(home, yaml.safe_dump({"pay": [_row("offer-canary", company="canaryco")]}))


@pytest.mark.parametrize("args", [("--show",), ("--json", "--show")])
def test_a_piped_show_keeps_private_rows_hidden(home, capsys, args):
    _canary(home)
    assert main(["jobs", "market", *args]) == 0
    out = capsys.readouterr().out
    assert "canary" not in out
    assert ('"private_hidden": 1' if "--json" in args else "1 private row(s) hidden") in out
    assert main(["jobs", "market", "--city", "nowhere", *args]) == 2
    out = capsys.readouterr().out
    assert "canary" not in out and "own terminal" in out


def test_the_cashcast_reader_needs_json(home, capsys, as_cashcast):
    _canary(home)
    assert main(["jobs", "market", "--show"]) == 0
    assert "canary" not in capsys.readouterr().out
    assert main(["jobs", "market", "--json"]) == 0
    assert "canary" not in capsys.readouterr().out
    assert main(["jobs", "market", "--json", "--show"]) == 0
    assert "offer-canary" in capsys.readouterr().out


@pytest.mark.parametrize("owner", ["terminal", "web app"])
def test_the_owner_sees_private_rows_with_show(home, capsys, monkeypatch, owner):
    _canary(home)
    token = None
    if owner == "terminal":
        monkeypatch.setattr("sys.stdout.isatty", lambda: True)
    else:
        token = actions.OWNER_UI.set(True)
    try:
        assert main(["jobs", "market", "--show"]) == 0
    finally:
        if token:
            actions.OWNER_UI.reset(token)
    assert "canaryco (private)" in capsys.readouterr().out


def test_the_hidden_count_keeps_the_public_row(home, capsys):
    _private_offers(home)
    facts = _facts(capsys)
    assert facts["private_hidden"] == 2
    assert facts["pay"] == PUBLIC["pay"]


def test_an_error_names_no_private_row(home, capsys):
    _private_offers(home)
    assert main(["jobs", "market", "--role", "nowhere"]) == 2
    out = capsys.readouterr().out
    assert "exampleco" not in out and "2 private row(s) hidden" in out
    _write(home, "exampleco: []")
    assert main(["jobs", "market"]) == 2
    assert "exampleco" not in capsys.readouterr().out


def test_show_keeps_real_values_in_the_json(home, capsys, as_cashcast):
    store.write_text(home / "profile.yaml", "employer: Examplecorp\n")
    _write(home, yaml.safe_dump({"pay": [_row("offer-examplecorp", company="Examplecorp")]}))
    row = next(r for r in _facts(capsys, "--show")["pay"] if r.get("private"))
    assert (row["id"], row["company"]) == ("offer-examplecorp", "Examplecorp")


@pytest.mark.parametrize("name", ["jobs/market.yaml", "private/jobs/market.yaml", "JOBS/Market.yaml"])
def test_data_show_hides_the_offers_from_a_pipe(home, capsys, name):
    _canary(home)
    if not (home / name.removeprefix("private/")).is_file():
        pytest.skip("this file system tells the letter cases apart")
    assert main(["data", "show", name]) == 3
    out = capsys.readouterr().out
    assert "canary" not in out and "holds your offers" in out


def test_data_show_keys_and_other_job_files_keep_their_rule(home, capsys):
    _canary(home)
    store.write_text(home / "jobs" / "leads.md", "a lead\n")
    assert main(["data", "show", "jobs/market.yaml", "--keys"]) == 0
    assert "canary" not in capsys.readouterr().out
    assert main(["data", "show", "jobs/leads.md"]) == 0
    assert "a lead" in capsys.readouterr().out


def test_data_show_keys_names_only_known_offer_fields(home, capsys):
    _write(home, "exampleco:\n  pay: 1\npay:\n  - id: a\n    canaryco: {low: 1}\n")
    assert main(["data", "show", "jobs/market.yaml", "--keys"]) == 0
    out = capsys.readouterr().out
    assert "canary" not in out and "exampleco" not in out
    assert "pay[].id: str" in out and "unknown keys not shown: 2" in out


def test_data_show_prints_the_offers_when_the_policy_allows(home, capsys, monkeypatch):
    _canary(home)
    monkeypatch.setattr(plugins, "effective_policy", lambda: {"agent_may_read_business": True})
    assert main(["data", "show", "jobs/market.yaml"]) == 0
    assert "offer-canary" in capsys.readouterr().out


@pytest.mark.parametrize("tag", ["bool", "int", "float", "timestamp"])
@pytest.mark.parametrize("command", [["jobs", "market"], ["data", "show", "jobs/market.yaml", "--keys"]])
def test_a_parse_error_never_quotes_the_file(home, capsys, tag, command):
    _write(home, f"pay: !!{tag} canaryco\n")
    assert main(command) != 0
    out = capsys.readouterr().out
    assert "canary" not in out and "jobs/market.yaml" in out


def test_the_plain_view_prints_sources_and_notes():
    out = "\n".join(market.lines(market.load(), dt.date(2026, 12, 21)))
    for row in PUBLIC["pay"]:
        assert row["source"] in out and row.get("notes", "") in out, row["id"]


MONEY_WORDS = {"tax", "taxes", "rent", "rents", "price", "prices", "saving", "savings"}
READERS = {".yaml": lambda text: list(yaml.safe_load_all(text)), ".yml": lambda text: list(yaml.safe_load_all(text)), ".json": json.loads, ".toml": tomllib.loads, ".sh": lambda text: []}  # a script holds no data keys


def _keys(value):
    if isinstance(value, dict):
        for key, item in value.items():
            yield str(key)
            yield from _keys(item)
    elif isinstance(value, list):
        for item in value:
            yield from _keys(item)


def test_no_knowledge_file_holds_money_facts():
    for path in sorted(p for p in (paths.REPO_ROOT / "knowledge").rglob("*") if p.is_file() and p.suffix != ".md"):
        assert path.suffix in READERS, f"teach this test to read {path.name}"
        money = [k for k in _keys(READERS[path.suffix](path.read_text(encoding="utf-8"))) if MONEY_WORDS.intersection(re.split(r"[^a-z]+", k.lower()))]
        assert not money, (path.name, money)


def test_the_plain_view_says_when_the_facts_are_stale():
    facts = market.load()
    review_by = dt.date.fromisoformat(facts["review_by"])
    assert not any("stale" in line for line in market.lines(facts, review_by))
    assert any("stale" in line for line in market.lines(facts, review_by + dt.timedelta(days=1)))


def test_a_corporate_machine_is_refused(home, capsys):
    machine.set_role("corporate")
    assert main(["jobs", "market"]) == 2
    assert "personal-only" in capsys.readouterr().out
