"""US-131: the profession-switch report, from the public reads to the saved verdict. All data is synthetic."""

from __future__ import annotations

import json
import shutil
from pathlib import Path

import pytest

from careerbrew import actions, cli, connectors, machine, privacy, report, runs, server, store
from careerbrew.jobs import profession, search, strategy

FIXTURES = Path(__file__).resolve().parents[1] / "fixtures"
CANARIES = ("CANARY-PERSON-7Q", "CANARY-EMPLOYER-3X", "PROJECTZEBRA")
MEANING = "openings:ai-engineer"
ASK = ["AI engineer=ai engineer@15-2051.00"]


def job(n, company, title="AI Engineer", location="Toronto, Canada", workplace="remote", text="Python", salary=None):
    return {
        "source": "ashby",
        "company": company,
        "title": title,
        "url": f"https://jobs.example.com/{n}",
        "location": location,
        "workplace": workplace,
        "text": text,
        "posted_ms": None,
        "salary": salary,
        "pay_tiers": [],
    }


REPLY = {
    "boards": [{"name": "Example Boards", "provider": "ashby", "read": 6, "error": ""}, {"name": "Broken Board", "provider": "ashby", "read": 0, "error": "404"}],
    "postings": [
        job(1, "Sample One", text="Requirements:\n- Bachelor's degree\n- Python and Docker", salary={"min": 150000, "max": 190000, "currency": "CAD"}),
        job(2, "Sample One Inc.", text="Python"),
        job(3, "Sample Two", text="Master's or PhD in Computer Science", location="Remote - Canada", workplace="hybrid"),
        job(4, "Sample Three", text="PhD in Physics required", salary={"min": 100000, "max": 120000, "currency": "USD"}),
        job(5, "Sample Four", location="Remote - US"),
    ],
    "hn": [],
    "hn_months": [],
}


@pytest.fixture
def sources(home, monkeypatch):
    """The public side from fixtures, with every outgoing request recorded."""
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", str(FIXTURES / "http"))
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-21T10:00")
    checkout = home.parent / "career-ops-checkout"
    shutil.copytree(FIXTURES / "profession" / "career-ops", checkout)
    monkeypatch.setenv("CAREERBREW_CAREER_OPS_DIR", str(checkout))
    sent: list[str] = []
    real = connectors.http_get
    monkeypatch.setattr(connectors, "http_get", lambda url, headers=None: sent.append(json.dumps([url, headers])) or real(url, headers))
    monkeypatch.setattr(profession, "_bridge", lambda _home, request: sent.append(json.dumps(request)) or json.loads(json.dumps(REPLY)))
    return sent


def check(**kw):
    return profession.check("software developer", "AI engineer", "CA", "remote", kw.pop("given", ASK), **kw)


def label_all(rep, wrong=()):
    for rule, rows in rep["samples"].items():
        rep = profession.label(rep["id"], rule, "".join("w" if (rule, i) in wrong else "r" for i in range(len(rows))))
    return rep


def verdict(rep):
    return rep["result"]["verdicts"][0]


def inputs(**values):
    store.write_yaml(profession.paths.sub(*profession.INPUTS_FILE), values)


def test_no_private_value_is_ever_sent(job_home, sources):
    inputs(education="bachelor", current_base=123457, pay_floor=98765, hours_week=7)
    store.write_yaml(profession.paths.sub(*search.PREFERENCES_FILE), {"current_pay_cad_year": 123457, "note": CANARIES[2]})
    check(fresh=True)
    assert len(sources) == 1 + 1 + len(profession.ONET_FILES), "O*NET files, the posting reader, and the rates"
    everything = "\n".join(sources)
    assert "ai engineer" in everything
    for private in (*CANARIES, "123457", "98765", "bachelor", "typescript"):
        assert private.casefold() not in everything.casefold()


def test_a_profession_name_that_holds_a_sensitive_term_is_refused_before_any_request(job_home, sources):
    with pytest.raises(privacy.PrivacyError):
        profession.check("software developer", f"engineer at {CANARIES[1]}", "CA", "remote")
    assert sources == []


def test_the_posting_reader_gets_an_empty_data_root(home, monkeypatch):
    monkeypatch.setenv("CAREER_OPS_ROOT", str(home / "career-ops"))
    monkeypatch.setenv("SOME_TOKEN", CANARIES[0])
    seen = {}

    class Done:
        returncode, stdout = 0, "{}"

    monkeypatch.setattr(profession.subprocess, "run", lambda *a, **kw: seen.update(kw) or Done())
    profession._bridge("/checkout", {})
    assert set(seen["env"]) <= {"PATH", "HOME", "TMPDIR", "SYSTEMROOT", "CAREER_OPS_ROOT"}
    assert seen["env"]["CAREER_OPS_ROOT"] == seen["cwd"] != str(home / "career-ops")


def test_companies_are_counted_not_posts_and_only_the_asked_place(home, sources):
    rep = check()
    assert sorted(strategy.company_key(r["company"]) for r in rep["samples"][MEANING]) == ["sample one", "sample three"]


def test_nothing_is_estimated_until_the_samples_are_labeled(home, sources):
    inputs(education="bachelor", pay_floor=140000)
    rep = check()
    v = verdict(rep)
    assert v["estimate"] is None
    assert v["waiting"] == [MEANING, "education", "pay"]
    assert "not checked" in v["text"]
    assert "%" not in v["text"]
    assert verdict(label_all(rep))["estimate"]["label"] == "estimate"


def test_the_verdict_names_only_the_conditions_you_gave(home, sources):
    text = verdict(label_all(check()))["text"]
    assert "education" not in text
    assert "floor" not in text
    inputs(education="phd", pay_floor=100000)
    text = verdict(label_all(check()))["text"]
    assert "the education you have now" in text
    assert "your floor" in text


def test_wrong_labels_lower_the_count(home, sources):
    rep = check()
    assert verdict(label_all(rep))["openings"]["value"] == 2
    assert verdict(label_all(rep, wrong={(MEANING, 0)}))["openings"]["value"] == 1


def test_labels_survive_a_new_check_of_the_same_question(home, sources, monkeypatch):
    rep = label_all(check())
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-28T10:00")
    later = check(fresh=True)
    assert later["id"] != rep["id"]
    assert verdict(later)["estimate"] == verdict(rep)["estimate"]


def test_labeling_reads_no_public_source(home, sources):
    rep = check()
    sources.clear()
    label_all(rep)
    assert sources == []


def test_pay_is_one_currency_with_base_and_total_apart(home, sources):
    inputs(current_base=100000)
    pay = verdict(check())["pay"]
    assert pay["currency"] == "CAD"
    # 150,000 to 190,000 CAD, and 100,000 to 120,000 USD at 1.25: 125,000 to 150,000 CAD.
    assert (pay["base"]["postings"], pay["base"]["low"], pay["base"]["high"]) == (2, 125000, 190000)
    assert pay["base"]["change_pct"] is not None
    assert pay["total"]["postings"] == 0


@pytest.mark.parametrize("us_place", ["Remote - North America", "New York, United States"])
@pytest.mark.parametrize("us_first", [True, False])
def test_one_job_posted_per_country_uses_the_version_of_this_country(home, sources, monkeypatch, us_place, us_first):
    """Mistake 8: a merge by company and title kept one version, so jobs lost the pay range of this country."""
    us = job(1, "Sample One", location=us_place, salary={"min": 200000, "max": 240000, "currency": "USD"}) | {"posted_ms": 2_000}
    here = job(2, "Sample One", salary={"min": 150000, "max": 190000, "currency": "CAD"}) | {"posted_ms": 1_000}
    monkeypatch.setitem(REPLY, "postings", [us, here] if us_first else [here, us])
    rep = check()
    base = verdict(rep)["pay"]["base"]
    assert (base["postings"], base["low"], base["median"], base["high"]) == (1, 150000, 170000, 190000)
    for rule in (MEANING, "pay"):
        assert [r["url"] for r in rep["samples"][rule]] == [here["url"]], rule


def middle_cell(rep):
    table = next(t for t in runs.profession_switch(rep).tables if t.title == "Posted yearly pay against yours")
    return table.rows[0][table.headers.index("Middle")]


def paid(n, company, middle):
    return job(n, company, salary={"min": middle - 10000, "max": middle + 10000, "currency": "CAD"})


def test_a_middle_pay_that_rests_on_one_employer_says_so(home, sources, monkeypatch):
    """Mistake 9: the pay comparison passed only because of one company with two very high ranges."""
    inputs(current_base=150000)
    usual = [paid(n, f"Sample {n}", middle) for n, middle in enumerate((110000, 111000, 112000, 113000, 130000, 131000, 132000))]
    high = [paid(8, "Sample High", 300000) | {"title": "Senior AI Engineer"}, paid(9, "Sample High", 320000)]
    monkeypatch.setitem(REPLY, "postings", usual + high)
    assert middle_cell(check()) == "130,000 (without Sample High: 113,000, -13.1%)"
    monkeypatch.setitem(REPLY, "postings", usual[:4])
    assert middle_cell(check(fresh=True)) == "111,500"


def test_no_opening_found_is_never_a_zero_percent_chance(home, sources):
    rep = profession.check("software developer", "registered nurse", "CA", "any")
    v = verdict(rep)
    assert v["name"] == "Registered Nurses"
    assert v["estimate"] is None
    assert "does not mean that there are no jobs" in v["text"]
    assert "licence" in v["first_step"]


def test_a_source_that_fails_is_named_and_does_not_stop_the_report(home, sources, monkeypatch):
    def broken(url, headers=None):
        raise OSError("no network")

    monkeypatch.setattr(connectors, "http_get", broken)
    rep = check()
    unread = " ".join(rep["result"]["unread"])
    for name in ("Broken Board", "O*NET 31.1", "Bank of Canada rates"):
        assert name in unread
    assert verdict(rep)["openings"]["found"] == 2


def test_every_source_is_saved_with_its_terms(home, sources):
    rep = profession.load(check()["id"])
    assert all(s["url"].startswith("https://") and s["terms"] for s in rep["sources"])
    assert "CC BY 4.0" in next(s["terms"] for s in rep["sources"] if s["name"].startswith("O*NET"))


def test_the_saved_report_is_encrypted_and_the_page_summary_holds_no_posting_text(home, sources):
    inputs(education="bachelor", current_base=123457)
    rep = check()
    raw = (home / "jobs" / "profession" / f"{rep['id']}.json").read_bytes()
    assert b"Sample One" not in raw
    page = runs.profession_switch(rep)
    summary = json.dumps(report.summary(page))
    for text in ("Sample One", "123457", "AI engineer", "software developer"):
        assert text not in summary
    assert "Sample One" in report.render(page)


def test_past_results_replace_the_assumed_offer_rate(home, sources, monkeypatch):
    assert "assumption" in verdict(check())["inputs"]["offer_rate_from"]
    monkeypatch.setattr(search, "funnel", lambda *a, **kw: {"applied": 40, "screen": 8, "onsite": 3, "offer": 1})
    got = verdict(check())["inputs"]
    assert got["offer_rate_from"] == "your 40 past applications"
    assert got["offer_rate_low"] < 1 / 40 < got["offer_rate_high"]


@pytest.mark.parametrize(
    ("args", "words"),
    [
        (["set", "--set", "pay_floor=abc"], "must be a number"),
        (["set", "--set", "salary=1"], "use KEY=VALUE"),
        (["check", "--from", "a", "--to", "b", "--country", "ZZ"], "country must be one of"),
        (["show"], "no report yet"),
    ],
)
def test_a_wrong_value_is_refused_in_plain_words(home, sources, capsys, args, words):
    assert cli.main(["jobs", "profession", *args]) != 0
    assert words in "".join(capsys.readouterr())


def test_the_command_runs_the_whole_path(home, sources, capsys):
    assert cli.main(["jobs", "profession", "set", "--set", "education=bachelor"]) == 0
    assert cli.main(["jobs", "profession", "check", "--from", "software developer", "--to", "AI engineer", "--place", "remote", "--meaning", ASK[0]]) == 0
    capsys.readouterr()
    assert cli.main(["jobs", "profession", "label"]) == 0
    assert f"--rule {MEANING}: 0 of 2 rows labeled" in capsys.readouterr().out
    assert cli.main(["jobs", "profession", "label", "--rule", MEANING]) == 0
    assert "https://jobs.example.com/" in capsys.readouterr().out
    assert cli.main(["jobs", "profession", "label", "--rule", MEANING, "--labels", "r"]) != 0
    assert cli.main(["jobs", "profession", "label", "--rule", MEANING, "--labels", "rr"]) == 0
    capsys.readouterr()
    assert cli.main(["jobs", "profession", "show", "--json"]) == 0
    assert json.loads(capsys.readouterr().out)["result"]["checks"][MEANING]["status"] == "checked"


def test_a_corporate_machine_refuses_the_command(home, sources, capsys, monkeypatch):
    monkeypatch.setattr(machine, "role", lambda: "corporate")
    assert cli.main(["jobs", "profession", "check", "--from", "a", "--to", "b"]) != 0
    assert "personal-only" in "".join(capsys.readouterr())
    assert sources == []


def test_catalog_adds_only_the_profession_report():
    fixtures = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
    old = json.loads((fixtures / "actions-reference-questions-v23.json").read_text())
    new = json.loads((fixtures / "actions-reference-profession-switch-v24.json").read_text())
    assert [a for a in new if a["name"] != "jobs.profession"] == old
    assert len(new) == len(old) + 1
    # Pin only this row: a later catalog successor may change other actions.
    live = {a["name"]: a for a in json.loads(json.dumps(actions.catalog()))}
    assert live["jobs.profession"] == next(a for a in new if a["name"] == "jobs.profession")


# ---------- the web page (`/api/jobs/profession`) ----------


def test_the_web_page_asks_and_labels_and_shows_the_report_pages_numbers(home, sources):
    path = "/api/jobs/profession"
    assert server.profession_switch()["report"] is None
    ask = {"action": "check", "from": "software developer", "to": "AI engineer", "country": "CA", "place": "remote", "meanings": ASK, "me": {"education": "bachelor", "pay_floor": "150000"}}
    d = server.post(path, ask)
    assert d["me"] == {"education": "bachelor", "pay_floor": 150000.0}
    assert d["report"]["question"]["meanings"] == ["AI engineer=ai engineer@15-2051.00"], "the form gets back what it can send again"
    assert d["report"]["verdicts"][0]["estimate"] is None
    for s in d["report"]["samples"]:
        d = server.post(path, {"action": "label", "id": d["report"]["id"], "rule": s["rule"], "labels": "r" * len(s["rows"])})
    shown = d["report"]["verdicts"][0]
    saved = verdict(profession.load())
    assert (shown["text"], shown["estimate"]["high"]) == (saved["text"], saved["estimate"]["high"])
    page = [t for t in runs.profession_switch(profession.load()).tables if not t.title.startswith("Sample for ")]
    assert [t["rows"] for t in d["report"]["tables"]] == [t.rows for t in page]
    json.dumps(d)


def test_the_web_page_sends_no_private_value(job_home, sources):
    body = {"action": "check", "from": "software developer", "to": "AI engineer", "meanings": ASK, "me": {"pay_floor": "154321", "current_base": "165432"}}
    server.post("/api/jobs/profession", body)
    assert sources
    assert not [x for x in ("154321", "165432", *CANARIES) if x in "\n".join(sources)]


@pytest.mark.parametrize(
    ("body", "words"),
    [
        ({"action": "check", "from": "a", "to": "b", "me": {"pay_floor": "0"}}, "pay_floor must be above 0"),
        ({"action": "check", "from": "a", "to": "b", "me": {"skills": "x"}}, "use one of"),
        ({"action": "check", "from": "", "to": "b"}, "name both professions"),
        ({"action": "label", "rule": "pay", "labels": "r"}, "no report yet"),
        ({"action": "send"}, "check or label"),
    ],
)
def test_the_web_page_refuses_a_wrong_request_before_any_public_read(home, sources, body, words):
    with pytest.raises(server.ApiError, match=words) as refused:
        server.post("/api/jobs/profession", body)
    assert refused.value.status == 400
    assert sources == []
