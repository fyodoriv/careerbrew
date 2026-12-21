"""Job-market facts (US-132): the JSON contract cashcast reads, the private merge, and no money facts here."""

import datetime as dt
import json
import statistics

import pytest
import yaml

from careerbrew import machine, store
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


def test_private_rows_win_by_id_and_new_ids_are_added(home, capsys):
    public_id = PUBLIC["pay"][0]["id"]
    _write(home, yaml.safe_dump({"pay": [dict(PUBLIC["pay"][0], mid=1), _row("offer-exampleco", company="exampleco")]}))
    rows = {r["id"]: r for r in _facts(capsys)["pay"]}
    assert rows[public_id]["mid"] == 1 and rows[public_id]["private"] is True
    assert rows["offer-exampleco"]["private"] is True
    assert len(rows) == len(PUBLIC["pay"]) + 1


@pytest.mark.parametrize(
    ("text", "message"),
    [
        ("pay: [unclosed", "is not valid YAML"),
        ("- a list", "must be a mapping of sections"),
        ("pays: []", "unknown sections: pays"),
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


def test_the_plain_view_says_when_the_facts_are_stale():
    facts = market.load()
    review_by = dt.date.fromisoformat(facts["review_by"])
    assert not any("stale" in line for line in market.lines(facts, review_by))
    assert any("stale" in line for line in market.lines(facts, review_by + dt.timedelta(days=1)))


def test_a_corporate_machine_is_refused(home, capsys):
    machine.set_role("corporate")
    assert main(["jobs", "market"]) == 2
    assert "personal-only" in capsys.readouterr().out
