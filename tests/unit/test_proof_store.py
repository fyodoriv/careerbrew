"""US-129 (issue #647): the durable store of judged proofs (careerbrew.work.proof_store). Synthetic data only."""

import json

import pytest

from careerbrew import cli, plugins, store, vault
from careerbrew.work import proof_store as ps

PR = "https://github.com/example/shop/pull/12"
CLAIM = "CANARY-PROOF-CLAIM-647 led the parser rewrite"
SNAP = "CANARY-PROOF-SNAPSHOT-647 pull 12 merged"


@pytest.fixture(autouse=True)
def pinned(monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2026-12-10T10:00+00:00")


def _proof(**kw):
    base = {
        "claim": CLAIM,
        "date": "2026-11-03",
        "project": "parser",
        "status": "merged",
        "role": "led",
        "co_owners": ["Sam"],
        "metric": {"value": "CPU fell 5%", "scope": "the fixture benchmark"},
        "sources": [{"url": PR, "fetched_at": "2026-12-10T09:00:00+00:00", "snapshot": SNAP}],
    }
    return base | kw


def _two(claim="explored a cache design", **kw):
    sources = [{"url": f"https://example.com/{n}", "fetched_at": "2026-12-10T09:00:00+00:00", "snapshot": "doc"} for n in ("a", "b")]
    return {"claim": claim, "window": "2026-10", "project": "cache", "status": "research", "role": "executed", "sources": sources} | kw


def test_a_judge_pass_saves_one_record_with_every_field_encrypted():
    r = ps.save([_proof()], "pass", 2)
    assert (r["added"], r["merged"], r["snapshots"]) == (1, 0, 1)
    (rec,) = ps.load()
    assert rec["claim"] == CLAIM and (rec["start"], rec["end"]) == ("2026-11-03", "2026-11-03")
    assert (rec["project"], rec["status"], rec["role"], rec["co_owners"]) == ("parser", "merged", "led", ["Sam"])
    assert (rec["metric"], rec["metric_scope"]) == ("CPU fell 5%", "the fixture benchmark")
    assert (rec["verdict"], rec["round"], rec["judged_at"]) == ("pass", 2, "2026-12-10T10:00:00+00:00")
    (src,) = rec["sources"]
    assert src["url"] == PR and src["fetched_at"] == "2026-12-10T09:00:00+00:00"
    assert ps.snapshot_get(src["snapshot"]) == SNAP
    root = ps._dir()
    for path in (root / "records.jsonl", root / "snapshots" / f"{src['snapshot']}.txt"):
        raw = path.read_bytes()
        assert vault.is_sealed(raw[: len(vault.MAGIC)]) and b"CANARY" not in raw


def test_the_same_source_is_stored_once():
    ps.save([_proof(), _proof(claim="another claim", sources=[{"url": "https://example.com/x", "fetched_at": "2026-12-10T09:00:00+00:00", "snapshot": SNAP}])], "pass")
    assert len(list((ps._dir() / "snapshots").iterdir())) == 1


def test_a_single_source_proof_is_keyed_by_its_url_and_a_resave_merges():
    ps.save([_proof()], "unjudged")
    again = _proof(claim=CLAIM + " (reworded)", sources=[{"url": PR + "/#discussion", "fetched_at": "2026-12-11T09:00:00+00:00", "snapshot": SNAP + " v2"}])
    r = ps.save([again], "pass", 1)
    assert (r["added"], r["merged"]) == (0, 1)
    (rec,) = ps.load()
    assert rec["key"] == f"url:{PR}" and rec["claim"].endswith("(reworded)")
    assert (rec["verdict"], rec["round"]) == ("pass", 1)
    kinds = [(h["kind"], h.get("field")) for h in rec["history"]]
    assert ("merge", "claim") in kinds and ("source", "refetched") in kinds and ("verdict", None) in kinds
    old = next(h["old"] for h in rec["history"] if h.get("field") == "refetched")
    assert ps.snapshot_get(old["snapshot"]) == SNAP  # the earlier snapshot is still on disk


def test_a_multi_source_proof_is_keyed_by_its_normalized_claim_and_merges_sources():
    ps.save([_two()], "pass")
    more = _two(claim="  Explored a CACHE design!  ")
    more["sources"] = [more["sources"][0], {"url": "https://example.com/c", "fetched_at": "2026-12-10T09:00:00+00:00"}]
    r = ps.save([more], "pass")
    (rec,) = ps.load()
    assert r["merged"] == 1 and rec["key"] == "claim:explored a cache design"
    assert [s["url"] for s in rec["sources"]] == ["https://example.com/a", "https://example.com/b", "https://example.com/c"]


def test_an_unchanged_resave_writes_nothing():
    ps.save([_proof()], "pass", 1)
    before = (ps._dir() / "records.jsonl").read_bytes()
    assert ps.save([_proof()], "pass", 1)["unchanged"] == 1
    assert (ps._dir() / "records.jsonl").read_bytes() == before


def test_the_newest_verdict_wins_and_unjudged_never_replaces_a_verdict():
    ps.save([_proof(judged_at="2026-12-09T10:00:00+00:00")], "pass", 2)
    ps.save([_proof(judged_at="2026-12-01T10:00:00+00:00")], "fail", 1)  # an older judgment
    ps.save([_proof()], "unjudged")
    assert (ps.load()[0]["verdict"], ps.load()[0]["round"]) == ("pass", 2)
    ps.save([_proof(judged_at="2026-12-09T12:00:00+02:00")], "fail", 3)  # the same instant as the stored one: the later save wins
    rec = ps.load()[0]
    assert (rec["verdict"], rec["round"]) == ("fail", 3)
    assert [h["old"]["verdict"] for h in rec["history"] if h["kind"] == "verdict"] == ["pass"]


def test_a_correction_keeps_the_old_value_the_reason_and_the_time_and_survives_a_resave():
    pid = ps.save([_proof()], "pass")["ids"][0]
    r = ps.correct(pid, "role", "co-led", "Sam led half")
    assert r == {"id": pid, "field": "role", "changed": True, "corrections": 1}
    ps.correct(pid, "when", "2026-11-01..2026-11-05", "it took a week")
    ps.save([_proof()], "pass")  # the judge saves the old role again
    rec = ps.load()[0]
    assert rec["role"] == "co-led" and (rec["start"], rec["end"]) == ("2026-11-01", "2026-11-05")
    first = rec["history"][0]
    assert first == {"at": "2026-12-10T10:00:00+00:00", "kind": "correct", "field": "role", "old": "led", "reason": "Sam led half"}
    assert rec["history"][1]["old"] == ["2026-11-03", "2026-11-03"]
    assert ps.correct(pid, "role", "co-led", "again")["changed"] is False


def test_a_retired_proof_stays_in_the_file_and_readers_skip_it():
    pid = ps.save([_proof(), _two()], "pass")["ids"][0]
    assert ps.retire(pid, "superseded")["changed"] is True
    assert ps.retire(pid, "superseded")["changed"] is False
    assert len(ps.load()) == 2 and ps.load()[0]["retired"] == {"at": "2026-12-10T10:00:00+00:00", "reason": "superseded"}
    assert [r["id"] for r in ps.query()] != [] and pid not in [r["id"] for r in ps.query()]
    assert pid in [r["id"] for r in ps.query(retired=True)]
    assert ps.view("promo")["count"] == 1
    assert ps.save([_proof()], "pass")["retired"] == 1  # a re-save does not bring it back


def test_query_filters_by_month_project_role_status_and_verdict():
    ps.save([_proof(), _two()], "pass")
    ps.save([{"claim": "raw row", "url": "https://github.com/example/shop/pull/31", "status": "open", "sources": [{"url": "https://github.com/example/shop/pull/31", "fetched_at": "2026-12-10T09:00:00Z"}]}])
    assert len(ps.query()) == 3
    assert [r["project"] for r in ps.query(month="2026-10")] == ["cache"]
    assert [r["project"] for r in ps.query(month="2026-11")] == ["parser"]
    assert [r["project"] for r in ps.query(project="PARSER")] == ["parser"]
    assert [r["role"] for r in ps.query(role="executed")] == ["executed"]
    assert [r["status"] for r in ps.query(status="open")] == ["open"]
    assert [r["verdict"] for r in ps.query(verdict="unjudged")] == ["unjudged"]
    spans = _two(claim="a long project", window="2026-09-20..2026-11-02")
    ps.save([spans], "pass")
    assert len(ps.query(month="2026-10")) == 2 and len(ps.query(month="2026-12")) == 0


def test_the_use_views_show_only_judged_proofs_in_their_groups(home):
    store.write_text(home / "sensitive-terms.txt", "parser\n")
    ps.save([_proof(), _two(), _proof(claim="shipped the widget", status="shipped", role="executed", sources=[{"url": PR.replace("12", "13"), "fetched_at": "2026-12-10T09:00:00Z"}])], "pass")
    ps.save([_proof(claim="failed claim", sources=[{"url": PR.replace("12", "14"), "fetched_at": "2026-12-10T09:00:00Z"}])], "fail")
    ps.save([_proof(claim="raw row", sources=[{"url": PR.replace("12", "15"), "fetched_at": "2026-12-10T09:00:00Z"}])])
    promo = ps.view("promo")
    assert [(g["name"], len(g["rows"])) for g in promo["groups"]] == [("led", 1), ("executed", 2)] and promo["count"] == 3
    monthly = ps.view("monthly", "2026-11")
    assert [(g["name"], len(g["rows"])) for g in monthly["groups"]] == [("parser", 2)]
    linkedin = ps.view("linkedin")
    rows = linkedin["groups"][0]["rows"]
    assert sorted(r["status"] for r in rows) == ["merged", "shipped"]
    assert all(r["privacy_scan"] == "required" and r["findings"] == 1 for r in rows)  # the planted term is counted, never printed


@pytest.mark.parametrize(
    ("change", "needle"),
    [
        ({"claim": ""}, "needs a claim"),
        ({"status": "done"}, "status is one of"),
        ({"role": "owner"}, "role is one of"),
        ({"date": "2026-13-01"}, "YYYY-MM-DD"),
        ({"window": "2026-11-05..2026-11-01", "date": None}, "ends on or after"),
        ({"metric": "CPU fell 5%"}, "needs its scope"),
        ({"sources": [{"url": PR}]}, "needs fetched_at"),
        ({"sources": [{"url": "not a url", "fetched_at": "2026-12-10"}]}, "url with no spaces"),
        ({"role": ""}, "verdict pass needs"),
        ({"round": -1}, "whole number"),
        ({"verdict": "maybe"}, "verdict is one of"),
    ],
)
def test_a_bad_proof_refuses_the_whole_save_and_names_the_field_never_the_text(change, needle):
    with pytest.raises(ps.ProofError) as e:
        ps.save([_two(), _proof(**change)], "pass")
    assert needle in str(e.value) and str(e.value).startswith("proof 2: ") and "CANARY" not in str(e.value)
    assert ps.load() == []


def test_status_and_role_accept_the_spoken_forms():
    ps.save([_proof(status="In Review", role="Co-Led"), _two(status="proof of concept")], "pass")
    assert sorted(r["status"] for r in ps.load()) == ["in-review", "poc"] and ps.load()[0]["role"] == "co-led"


def test_corrections_are_checked(home):
    pid = ps.save([_proof()], "pass")["ids"][0]
    for field, value, reason, needle in (
        ("owner", "x", "r", "field is one of"),
        ("role", "led", " ", "needs a reason"),
        ("status", "", "r", "needs a status"),
        ("metric-scope", "", "r", "needs its scope"),
        ("claim", "", "r", "1 to 2000"),
        ("when", "soon", "r", "YYYY-MM-DD"),
    ):
        with pytest.raises(ps.ProofError, match=needle):
            ps.correct(pid, field, value, reason)
    with pytest.raises(ps.ProofError, match="no proof has this id"):
        ps.retire("p0000000000", "r")
    assert ps.load()[0]["history"] == []


def _cache(tmp_path):
    folder = tmp_path / "cache"
    folder.mkdir()
    (folder / "pr-12.json").write_text(json.dumps({"url": PR, "fetched_at": "2026-12-09T08:00:00Z", "content": SNAP}))
    (folder / "thread.txt").write_text("a raw chat thread")
    (tmp_path / "outside.txt").write_text("outside the folder")
    return folder


def test_import_reads_an_index_with_files_and_keeps_judged_entries(tmp_path):
    folder = _cache(tmp_path)
    index = {
        "claims": {
            CLAIM: {"status": "merged", "role": "led", "date": "2026-11-03", "verdict": "pass", "round": 2, "files": ["pr-12.json", {"file": "thread.txt", "url": "https://chat.example.com/t/1"}]},
            "a raw row": ["pr-12.json", "../outside.txt", "missing.txt"],
        }
    }
    (folder / "index.json").write_text(json.dumps(index))
    r = ps.import_cache(folder)
    assert (r["added"], r["skipped"], r["snapshots"]) == (2, 2, 2)
    judged = next(x for x in ps.load() if x["claim"] == CLAIM)
    assert (judged["verdict"], judged["round"], len(judged["sources"])) == ("pass", 2, 2)
    assert ps.snapshot_get(judged["sources"][0]["snapshot"]) == SNAP and judged["sources"][0]["fetched_at"] == "2026-12-09T08:00:00Z"
    assert ps.snapshot_get(judged["sources"][1]["snapshot"]) == "a raw chat thread" and judged["sources"][1]["fetched_at"]  # the file's own time
    raw = next(x for x in ps.load() if x["claim"] == "a raw row")
    assert raw["verdict"] == "unjudged" and raw["key"] == f"url:{PR}"
    assert ps.view("promo")["count"] == 1  # the use views leave the unjudged row out
    assert ps.import_cache(folder)["unchanged"] == 2  # a second import changes nothing
    assert sorted(p.name for p in folder.iterdir()) == ["index.json", "pr-12.json", "thread.txt"]


def test_import_reads_json_lines_and_a_default_verdict_never_drops_a_raw_row(tmp_path):
    folder = _cache(tmp_path)
    lines = [json.dumps(_proof()), json.dumps({"claim": "a raw row", "url": "https://github.com/example/shop/pull/31", "status": "open"}), "not json", json.dumps({"status": "open"})]
    (folder / "judged.jsonl").write_text("\n".join(lines) + "\n")
    r = ps.import_cache(folder, "pass", 1)
    assert (r["added"], r["skipped"]) == (2, 2)
    assert sorted((x["verdict"], x["round"]) for x in ps.load()) == [("pass", 1), ("unjudged", 1)]


def test_import_reads_an_encrypted_cache_and_refuses_a_folder_with_no_index(tmp_path, home):
    folder = home / "work" / "evidence-cache"
    store.write_text(folder / "index.yaml", "proofs:\n  - claim: sealed claim\n    files: [a.json]\n")
    store.write_text(folder / "a.json", json.dumps({"url": PR, "fetched_at": "2026-12-09T08:00:00Z", "raw": SNAP}))
    assert ps.import_cache(folder)["added"] == 1
    empty = tmp_path / "empty"
    empty.mkdir()
    with pytest.raises(ps.ProofError, match="no index file"):
        ps.import_cache(empty)
    with pytest.raises(ps.ProofError, match="does not exist"):
        ps.import_cache(tmp_path / "nope")


def test_a_read_creates_no_file(home):
    assert ps.query() == [] and ps.view("monthly")["count"] == 0
    assert not (home / "work" / "proofs").exists()


def _run(capsys, *argv):
    rc = cli.main(["work", "proofs", *argv])
    return rc, capsys.readouterr().out


def test_the_cli_prints_counts_and_ids_only_unless_business_text_may_show(tmp_path, capsys, monkeypatch):
    file = tmp_path / "proofs.json"
    file.write_text(json.dumps({"proofs": [_proof()]}))
    rc, out = _run(capsys, "save", "--file", str(file), "--verdict", "pass", "--round", "2")
    assert rc == 0 and "proofs saved: 1 added, 0 merged, 0 unchanged, 0 skipped; 1 new snapshot(s)" in out
    pid = ps.load()[0]["id"]
    shown = ""
    for argv in (
        ["list"],
        ["list", "--json"],
        ["view", "promo"],
        ["view", "monthly", "--json"],
        ["view", "linkedin"],
        ["correct", pid, "--field", "role", "--value", "co-led", "--reason", "CANARY-REASON"],
        ["retire", pid, "--reason", "CANARY-REASON"],
    ):
        rc, out = _run(capsys, *argv)
        assert rc == 0
        shown += out
    assert pid in shown and "CANARY" not in shown and "parser" not in shown and PR not in shown and "Sam" not in shown
    assert "privacy scan: required (0 finding(s))" in shown and "run careerbrew privacy scan --file" in shown
    monkeypatch.setattr(plugins, "effective_policy", lambda: {"agent_may_read_business": True})
    rc, out = _run(capsys, "list", "--retired")
    assert CLAIM in out and PR in out and "metric: CPU fell 5% (the fixture benchmark)" in out and "with Sam" in out and "retired" in out
    rc, out = _run(capsys, "list", "--retired", "--json")
    assert json.loads(out)["proofs"][0]["claim"] == CLAIM


def test_the_cli_refuses_with_exit_2_and_the_story(tmp_path, capsys):
    bad = tmp_path / "bad.json"
    bad.write_text("{not: [valid")
    for argv, needle in (
        (["save", "--file", str(bad)], "not JSON or YAML"),
        (["save", "--file", str(tmp_path / "nope.json")], "cannot read the proofs file"),
        (["list", "--month", "2026-13"], "YYYY-MM"),
        (["import", str(tmp_path / "nope")], "does not exist"),
    ):
        rc, out = _run(capsys, *argv)
        assert rc == 2 and needle in out and "(breaks US-129)" in out


def test_events_hold_counts_only(monkeypatch, home):
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    pid = ps.save([_proof()], "pass")["ids"][0]
    ps.correct(pid, "role", "co-led", "CANARY-REASON")
    ps.view("promo")
    ps.retire(pid, "CANARY-REASON")
    log = (home / "logs" / "events.jsonl").read_text()
    rows = [json.loads(line) for line in log.splitlines()]
    assert [r["action"] for r in rows if r["event"] == "work.proofs"] == ["save", "correct", "view", "retire"]
    assert "CANARY" not in log and "parser" not in log and "example" not in log


def test_a_raw_row_on_the_same_source_adds_nothing_to_a_judged_proof():
    ps.save([_proof()], "pass", 1)
    ps.save([_proof(claim="a raw row with other text", status="open", role="")])
    (rec,) = ps.load()
    assert (rec["claim"], rec["status"], rec["verdict"]) == (CLAIM, "merged", "pass")
    # An older judgment of another claim is its own proof (#672): it leaves the passed record as it was.
    ps.save([_proof(claim="an older judgment", status="draft", judged_at="2026-12-01T10:00:00+00:00")], "fail", 1)
    rec, older = ps.load()
    assert (rec["claim"], rec["status"], rec["verdict"]) == (CLAIM, "merged", "pass")
    assert (older["claim"], older["verdict"]) == ("an older judgment", "fail")
    assert [r["claim"] for g in ps.view("promo")["groups"] for r in g["rows"]] == [CLAIM]


LATENCY = "Cut p95 checkout latency by 30%"
MENTOR = "Mentored two engineers through the cache migration"


def _latency_and_mentoring():
    latency = _proof(claim=LATENCY, role="led", co_owners=[], metric={"value": "30%", "scope": "p95 checkout latency, fixture shop"})
    mentor = _proof(claim=MENTOR, role="co-led", co_owners=[], metric=None)
    return latency, mentor


def test_two_judged_claims_citing_one_url_stay_two_records_with_their_own_metrics():
    latency, mentor = _latency_and_mentoring()
    r = ps.save([latency, mentor], "pass", 1)
    assert (r["added"], r["merged"]) == (2, 0) and len(set(r["ids"])) == 2
    by_claim = {rec["claim"]: rec for rec in ps.load()}
    assert set(by_claim) == {LATENCY, MENTOR}
    assert by_claim[LATENCY]["metric"] == "30%" and by_claim[LATENCY]["role"] == "led"
    assert (by_claim[MENTOR]["metric"], by_claim[MENTOR]["metric_scope"], by_claim[MENTOR]["role"]) == ("", "", "co-led")
    assert by_claim[LATENCY]["key"] == f"url:{PR}" and by_claim[MENTOR]["key"] == f"url:{PR} claim:{ps.norm_claim(MENTOR)}"
    promo = {g["name"]: [x["claim"] for x in g["rows"]] for g in ps.view("promo")["groups"]}
    assert promo == {"led": [LATENCY], "co-led": [MENTOR]}
    # A re-save of either claim lands on its own record, and a raw row for the URL still merges into the judged proof.
    assert ps.save([latency, mentor], "pass", 1)["unchanged"] == 2
    raw = _proof(claim="raw PR title", status="open", role="", sources=[{"url": PR, "fetched_at": "2026-12-11T09:00:00+00:00", "snapshot": SNAP + " v2"}])
    assert ps.save([raw])["merged"] == 1 and len(ps.load()) == 2
    assert {rec["claim"] for rec in ps.load()} == {LATENCY, MENTOR}


def test_a_judged_resave_of_a_corrected_claim_is_the_same_record():
    pid = ps.save([_proof()], "pass", 1)["ids"][0]
    ps.correct(pid, "claim", "led the parser rewrite with Sam", "Sam wrote half")
    r = ps.save([_proof()], "pass", 2)  # the judge saves the old wording again
    assert r["ids"] == [pid] and len(ps.load()) == 1
    assert ps.load()[0]["claim"] == "led the parser rewrite with Sam"


def test_a_save_that_replaces_the_claim_clears_the_fields_it_left_empty():
    ps.save([_proof(claim="raw PR title", status="open", role="")])  # a raw row with a metric and co-owners
    _, mentor = _latency_and_mentoring()
    assert ps.save([mentor], "pass", 1)["merged"] == 1
    (rec,) = ps.load()
    assert (rec["claim"], rec["metric"], rec["metric_scope"], rec["co_owners"]) == (MENTOR, "", "", [])
    old = {h["field"]: h["old"] for h in rec["history"] if h["kind"] == "merge"}
    assert old["metric"] == "CPU fell 5%" and old["co_owners"] == ["Sam"]  # nothing is deleted: history keeps it


def test_a_resave_with_one_more_or_one_fewer_source_is_the_same_record():
    extra = {"url": "https://example.com/more", "fetched_at": "2026-12-10T09:00:00+00:00"}
    ps.save([_proof()], "pass", 1)
    wider = _proof()
    wider["sources"] = [*wider["sources"], extra]
    assert ps.save([wider], "pass", 2)["merged"] == 1
    assert ps.save([_proof()], "pass", 2)["unchanged"] == 1
    (rec,) = ps.load()
    assert rec["key"] == f"url:{PR}" and len(rec["sources"]) == 2 and rec["round"] == 2
    ps.save([_two()], "pass")
    narrower = _two()
    narrower["sources"] = narrower["sources"][:1]
    assert ps.save([narrower], "pass")["unchanged"] == 1 and len(ps.load()) == 2
    other = _proof(sources=[{"url": PR.replace("12", "99"), "fetched_at": "2026-12-10T09:00:00+00:00"}])
    assert ps.save([other], "pass")["added"] == 1  # the same words about another source are another proof


def test_the_same_words_about_other_sources_only_are_another_multi_source_proof():
    """#671: recurring work repeats a sentence, so the claim key alone must not merge two proofs."""

    def proof(month, project, *pulls):
        sources = [{"url": PR.replace("12", str(n)), "fetched_at": "2026-12-10T09:00:00+00:00"} for n in pulls]
        return {"claim": "Fixed flaky CI tests", "window": month, "project": project, "status": "merged", "role": "led", "sources": sources}

    first, second = proof("2026-11", "shop", 1, 2), proof("2026-12", "tools", 9, 10)
    ps.save([first], "pass")
    assert ps.save([second], "pass")["added"] == 1
    assert [(r["project"], len(r["sources"])) for r in ps.query(month="2026-11")] == [("shop", 2)]
    assert [(r["project"], len(r["sources"])) for r in ps.query(month="2026-12")] == [("tools", 2)]
    r = ps.save([first, second], "pass")
    assert (r["added"], r["unchanged"]) == (0, 2)
    wider = ps.save([proof("2026-12", "tools", 9, 10, 11)], "pass")
    assert (wider["added"], wider["merged"]) == (0, 1) and len(ps.load()) == 2
    ps.correct(ps.query(month="2026-12")[0]["id"], "claim", "Stabilized the tools pipeline", "clearer")
    assert ps.save([second], "pass")["added"] == 0 and len(ps.load()) == 2


def _flaky(project, *pulls):
    sources = [{"url": PR.replace("12", str(n)), "fetched_at": "2026-12-10T09:00:00+00:00"} for n in pulls]
    return {"claim": "Fixed flaky CI tests", "window": "2026-11", "project": project, "status": "merged", "role": "led", "sources": sources}


@pytest.mark.parametrize("first", [(1,), (1, 2)])
def test_a_current_claim_wins_over_a_claim_that_was_corrected_away(first):
    old = ps.save([_flaky("a", *first)], "pass")["ids"][0]
    ps.correct(old, "claim", "Stabilized the release job", "clearer")
    current = ps.save([_flaky("b", 9)], "pass")["ids"][0]
    r = ps.save([_flaky("b", 9, 1)], "pass")
    assert r["ids"] == [current] and r["added"] == 0
    assert {x["id"]: (x["project"], len(x["sources"])) for x in ps.load()} == {old: ("a", len(first)), current: ("b", 2)}


@pytest.mark.parametrize("first", [(1,), (1, 2)])
def test_when_two_records_still_match_neither_changes(first):
    ps.save([_flaky("a", *first)], "pass")
    ps.save([_flaky("b", 9)], "pass")
    before = ps.load()
    both = _flaky("c", 9, 1)
    assert ps.save([both], "pass")["added"] == 1
    assert ps.load()[:2] == before
    assert ps.save([both], "pass")["unchanged"] == 1 and len(ps.load()) == 3


def test_the_one_source_shorthand_and_a_zero_metric_are_kept():
    item = {"claim": "short form", "date": "2026-11-03", "status": "merged", "role": "led", "url": PR, "fetched_at": "2026-12-10T09:00:00+00:00", "snapshot": SNAP, "metric": 0, "metric_scope": "errors a day"}
    ps.save([item], "pass")
    (rec,) = ps.load()
    assert rec["metric"] == "0" and ps.snapshot_get(rec["sources"][0]["snapshot"]) == SNAP


@pytest.mark.parametrize("bad", [1e20, float("nan"), float("inf")])
def test_an_impossible_fetch_time_is_refused_not_a_traceback(bad):
    with pytest.raises(ps.ProofError, match="a fetch time is"):
        ps.save([_proof(sources=[{"url": PR, "fetched_at": bad}])], "pass")


def test_a_snapshot_that_is_not_utf8_refuses_the_save_before_any_write(home):
    with pytest.raises(ps.ProofError, match="proof 2: a snapshot is UTF-8 text"):
        ps.save([_two(), _proof(sources=[{"url": PR, "fetched_at": "2026-12-10T09:00:00+00:00", "snapshot": "\ud800"}])], "pass")
    assert not (home / "work" / "proofs").exists()


def test_an_impossible_yaml_date_is_refused_or_skipped_not_a_traceback(tmp_path):
    with pytest.raises(ps.ProofError, match="not JSON or YAML"):
        ps.parse("- claim: x\n  date: 2026-02-30\n")
    folder = tmp_path / "cache"
    folder.mkdir()
    (folder / "index.yaml").write_text("- claim: x\n  date: 2026-02-30\n")
    (folder / "rows.jsonl").write_text(json.dumps({"claim": "kept", "url": PR, "fetched_at": float("nan")}) + "\n" + json.dumps({"claim": "kept", "url": PR}) + "\n")
    r = ps.import_cache(folder)
    assert (r["added"], r["skipped"]) == (1, 2)


def test_import_keeps_a_plain_text_file_under_the_entrys_own_url(tmp_path):
    folder = tmp_path / "cache"
    folder.mkdir()
    (folder / "a.txt").write_text(SNAP)
    (folder / "index.json").write_text(json.dumps([{"claim": "plain file", "url": PR, "files": ["a.txt"]}, {"claim": "one file", "url": PR.replace("12", "13"), "file": "a.txt"}]))
    r = ps.import_cache(folder)
    assert (r["added"], r["skipped"], r["snapshots"]) == (2, 0, 1)
    assert all(ps.snapshot_get(rec["sources"][0]["snapshot"]) == SNAP for rec in ps.load())
