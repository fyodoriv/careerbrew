"""US-118: the private proof pack (`careerbrew work linkedin --pack`). Synthetic data and a synthetic plugin only."""

import json
import re

import pytest

from careerbrew import plugins, privacy, runs, store
from careerbrew.cli import main
from careerbrew.work import evidence, proofs

from .conftest import CANARIES

INTERNAL = CANARIES[2]  # a planted internal project name, listed only in the plugin's own terms file
INTERNAL_HOST = "wiki.canary-internal.example"


def _seed(home):
    home.mkdir(parents=True, exist_ok=True)
    (home / "profile.yaml").write_text(f"name: {CANARIES[0]}\nemployer: {CANARIES[1]}\npublic_repos: [example/open-tool]\n")
    store.append_jsonl(
        evidence.evidence_path(),
        [
            {"id": "pr:1", "kind": "pr", "repo": "example/open-tool", "title": "perf: cut p99 latency 40% in the parser", "url": "https://github.com/example/open-tool/pull/12", "at": "2026-09-01", "tags": ["impact"], "origin": "user"},
            {"id": "pr:2", "kind": "pr", "repo": "corp/billing-core", "title": "PROJ-77: migrate billing to the new queue", "url": "https://github.com/corp/billing-core/pull/9", "at": "2026-09-02", "tags": ["impact"], "origin": "user"},
            {"id": "note:1", "kind": "note", "title": f"Led the {INTERNAL} incident review", "impact": "MTTR down from 3 hours to 40 minutes", "at": "2026-09-20", "tags": ["ownership"], "origin": "user"},
            {"id": "slack:1", "kind": "slack", "title": "Recognition in #eng-wins", "at": "2026-09-21", "tags": ["collaboration"], "origin": "user"},
        ],
    )


def _plugin(tmp_path, proofs_yaml: str, manifest_extra: str = ""):
    p = tmp_path / "plugin-proofs"
    p.mkdir()
    (p / "careerbrew-plugin.yaml").write_text("name: proofs-demo\nversion: 1.0.0\nprovides:\n  proofs: proofs.yaml\nsensitive_terms: terms.txt\n" + manifest_extra)
    (p / "terms.txt").write_text(f"{INTERNAL}\n")
    (p / "proofs.yaml").write_text(proofs_yaml)
    plugins.add(str(p))
    return p


PLUGIN_ROWS = (
    "proofs:\n"
    f"  - title: Shipped the {INTERNAL} rollout to 3 regions\n"
    "    metric: error rate -25%\n"
    "    ticket: PROJ-5\n"
    f"    links: [https://{INTERNAL_HOST}/rollout]\n"
    "    tags: [impact]\n"
    "  - title: Mentored four engineers to promotion\n"
    f"    tags: [leadership, {INTERNAL}]\n"
    "    links: [{url: 'https://github.com/example/open-tool/pull/30', public: true}]\n"
)


def _blob(pack) -> str:
    return json.dumps(pack)


def test_the_pack_keeps_public_facts_and_holds_back_internal_ones(home, tmp_path):
    _seed(home)
    _plugin(tmp_path, PLUGIN_ROWS)
    pack = proofs.build(role="Staff Software Engineer")
    blob = _blob(pack)
    for bad in [*CANARIES, "PROJ-77", "PROJ-5", "billing-core", INTERNAL_HOST, "#eng-wins"]:
        assert bad not in blob, bad
    assert "40%" in blob and "40 minutes" in blob and "-25%" in blob, "numbers are kept"
    assert pack["role"] == "Staff Software Engineer", "role titles are kept"
    links = [u for r in pack["rows"] for u in r["links"]]
    assert sorted(links) == ["https://github.com/example/open-tool/pull/12", "https://github.com/example/open-tool/pull/30"], "only listed or marked public repos"
    assert pack["held"] == {"text": 0, "links": 2, "tickets": 2}, "the private repo PR, the internal wiki, and two ticket keys"
    assert pack["plugins"] == 1 and len(pack["rows"]) == 5, "the slack signal is not an accomplishment"
    assert proofs.leaks(pack) == []


def test_a_row_whose_text_is_mostly_internal_is_held_back_with_no_text(home):
    home.mkdir(parents=True, exist_ok=True)
    store.append_jsonl(evidence.evidence_path(), [{"id": "n1", "kind": "note", "title": "PROJ-9 https://jira.example.com/browse/PROJ-9 fooBarService", "at": "2026-09-01", "tags": [], "origin": "user"}])
    [row] = proofs.build()["rows"]
    assert row["text"] == "" and row["tickets"] == 1


def _notes(*titles):
    store.append_jsonl(evidence.evidence_path(), [{"id": f"n{i}", "kind": "note", "title": t, "at": f"2026-09-0{i + 1}", "tags": [], "origin": "user"} for i, t in enumerate(titles)])


COMMON_PUBLIC = [
    "Migrated services to gRPC",
    "Added server-side rendering",
    "Built an event-driven pipeline",
    "Shipped the iPhone app",
]


def test_common_public_tech_words_never_hold_a_row_back(home):
    """#791: gRPC, iPhone, event-driven and server-side are public words, not suspected internal names."""
    home.mkdir(parents=True, exist_ok=True)
    _notes(*COMMON_PUBLIC)
    pack = proofs.build()
    assert pack["held"]["text"] == 0 and all(r["text"] and not r["why"] for r in pack["rows"])
    assert privacy.public_suspects("gRPC iPhone event-driven server-side") == []


def test_a_held_row_names_the_unusual_word_and_why(home):
    home.mkdir(parents=True, exist_ok=True)
    _notes("Rebuilt the BillingHub exporter", "Mentored four engineers to promotion")
    pack = proofs.build()
    held = [r for r in pack["rows"] if not r["text"]]
    assert [r["why"] for r in held] == ["unusual word: BillingHub"]
    assert proofs.leaks(pack) == []
    page = runs.proof_pack(pack).tables[0].rows
    assert any("held back: internal (unusual word: BillingHub)" in row[1] for row in page)
    assert "BillingHub" not in " ".join(i.label + i.evidence + i.why for i in runs.proof_pack(pack).next) + runs.proof_pack(pack).headline


def test_an_approved_word_keeps_its_row(home):
    home.mkdir(parents=True, exist_ok=True)
    _notes("Rebuilt the BillingHub exporter")
    assert proofs.build()["held"]["text"] == 1
    (home / "profile.yaml").write_text("approved_words: [billinghub]\n")
    pack = proofs.build()
    assert pack["held"]["text"] == 0 and pack["rows"][0]["text"] == "Rebuilt the BillingHub exporter."


def test_an_approved_word_does_not_unblock_a_sensitive_term(home):
    home.mkdir(parents=True, exist_ok=True)
    (home / "profile.yaml").write_text(f"name: {CANARIES[0]}\nemployer: {CANARIES[1]}\napproved_words: [{CANARIES[1]}]\n")
    _notes(f"Led the {CANARIES[1]} migration of the BillingHub exporter")
    assert CANARIES[1] not in json.dumps(proofs.build())


def test_a_row_held_for_a_ticket_says_so(home):
    home.mkdir(parents=True, exist_ok=True)
    _notes("PROJ-9 https://jira.example.com/browse/PROJ-9 fooBarService")
    [row] = proofs.build()["rows"]
    assert row["text"] == "" and row["why"]


def test_a_suggestion_uses_only_kept_rows(home, tmp_path):
    _seed(home)
    _plugin(tmp_path, PLUGIN_ROWS)
    s = proofs.build(role="Staff Software Engineer")["suggestion"]
    assert s["headline"].startswith("Staff Software Engineer | ")
    assert s["bullets"] and all(b.endswith(".") for b in s["bullets"])
    assert INTERNAL not in s["about"] and "Recent results: " in s["about"] and "40%" in s["about"]


def test_a_policy_that_forbids_public_metrics_keeps_every_number_out_of_the_pack(home, tmp_path):
    """#787: `public_metrics: false` reaches the pack too: no metric, no digit or number word in any kept text."""
    _seed(home)
    _plugin(tmp_path, PLUGIN_ROWS, "policy:\n  public_metrics: false\n")
    pack = proofs.build(role="Staff Software Engineer on a team of 12")
    s = pack["suggestion"]
    texts = [pack["role"], s["headline"], s["about"], *s["bullets"], *(r["text"] for r in pack["rows"])]
    assert all(r["metric"] == "" for r in pack["rows"])
    assert "Recent results" not in s["about"]
    assert not re.search(r"\d", "\n".join(texts)), texts
    assert not re.search(r"\b(four|twelve|million)\b", "\n".join(texts), re.IGNORECASE)
    assert "Mentored engineers to promotion." in s["bullets"] and pack["role"] == "Staff Software Engineer on a team"


def test_a_malformed_plugin_row_is_skipped_and_counted(home, tmp_path):
    _seed(home)
    _plugin(tmp_path, "proofs:\n  - just text\n  - {title: Wrote the public design guide}\n")
    pack = proofs.build()
    assert pack["skipped"] == 1 and pack["plugins"] == 1


def test_the_final_leak_check_blocks_the_page(home, tmp_path, monkeypatch, capsys):
    _seed(home)
    _plugin(tmp_path, PLUGIN_ROWS)
    monkeypatch.setattr(proofs.linkedin, "_clean", lambda t, *a: t)  # simulate a scrub bug
    monkeypatch.setattr(proofs, "_safe", lambda text, terms: True)  # and a filter bug
    with pytest.raises(privacy.PrivacyError, match="proof pack blocked"):
        proofs_page_or_raise()
    assert main(["work", "linkedin", "--pack"]) == 2
    got = capsys.readouterr()
    assert "proof pack blocked" in got.err + got.out
    assert INTERNAL not in got.out + got.err
    assert list(home.glob("out/reports/proof-pack-*.html")) == [], "no page is written"


def test_the_final_leak_check_covers_a_sensitive_calendar_day(home, capsys):
    _notes("Reduced parser latency")
    (home / "profile.yaml").write_text("sensitive: ['2026-09-01']\n")
    assert main(["work", "linkedin", "--pack"]) == 2
    got = capsys.readouterr()
    assert "proof pack blocked" in got.err + got.out
    assert "2026-09-01" not in got.err + got.out
    assert list(home.glob("out/reports/proof-pack-*.html")) == []


def proofs_page_or_raise():
    from careerbrew import cli

    cli._proof_pack(cli.build_parser().parse_args(["work", "linkedin", "--pack"]))


def test_the_cli_writes_a_private_page_and_prints_counts_only(home, tmp_path, capsys):
    _seed(home)
    _plugin(tmp_path, PLUGIN_ROWS)
    assert main(["work", "linkedin", "--pack", "--role", "Staff Software Engineer"]) == 0
    out = capsys.readouterr().out
    assert "proof-pack: " in out and "page: " in out
    for bad in [*CANARIES, "PROJ-", "Mentored", "billing"]:
        assert bad not in out, bad
    page = next((home / "out" / "reports").glob("proof-pack-*.html")).read_text()
    assert page.count(proofs.HELD) == 4 and "Mentored four engineers to promotion." in page
    assert all(c not in page for c in CANARIES)


def test_proofs_is_a_plugin_resource_kind():
    assert "proofs" in plugins.RESOURCE_KINDS


def test_the_run_page_builder_keeps_text_out_of_the_labels():
    pack = {
        "rows": [{"text": "Cut p99 latency 40%.", "links": ["https://github.com/example/open-tool/pull/12"], "held_links": 1, "tickets": 1, "metric": "40%", "tags": ["impact"], "source": "evidence", "at": "2026-09-01"}],
        "held": {"text": 0, "links": 1, "tickets": 1},
        "skipped": 0,
        "role": "",
        "suggestion": {"headline": "Software engineer | impact", "about": "I focus on impact.", "bullets": ["Cut p99 latency 40%."]},
        "plugins": 0,
    }
    r = runs.proof_pack(pack)
    labels = " ".join(i.label + i.evidence + i.why for i in r.done + r.blockers + r.next) + r.headline
    assert "Cut p99" not in labels
    assert r.counts["held_links"] == 1 and r.counts["links_kept"] == 1


# ---------- robustness: common plugin YAML shapes and bad input never crash the pack ----------

PUBLIC_ROW = "  - {title: Wrote the public design guide for the parser, at: '2026-09-02', impact: cut review time 30%, tags: [design]}\n"


@pytest.mark.parametrize(
    "row",
    [
        "  - {title: Cut build time in half for the parser, at: 2026-09-01}\n",  # an unquoted date next to a quoted one
        "  - {title: Cut build time in half for the parser, impact: 40}\n",  # a number, not text
        "  - title: Cut build time in half for the parser\n    tags:\n",  # an empty tags list
        "  - {title: Cut build time in half for the parser, tags: [[impact]]}\n",  # a list inside the tags
    ],
    ids=["date-at", "int-impact", "empty-tags", "nested-tags"],
)
def test_a_common_plugin_row_shape_never_crashes_the_pack(home, tmp_path, capsys, row):
    home.mkdir(parents=True, exist_ok=True)
    _plugin(tmp_path, "proofs:\n" + PUBLIC_ROW + row)
    assert main(["work", "linkedin", "--pack"]) == 0
    got = capsys.readouterr()
    assert "proof-pack: " in got.out
    assert "Traceback" not in got.out + got.err
    assert len(proofs.build()["rows"]) == 2, "both rows are read; none is lost to the bad type"


def test_a_malformed_link_is_held_back_not_a_crash(home, tmp_path, capsys):
    home.mkdir(parents=True, exist_ok=True)
    _plugin(tmp_path, "proofs:\n  - {title: Wrote the public design guide for the parser, links: ['https://[bad/x/y']}\n")
    pack = proofs.build()
    assert pack["held"]["links"] == 1 and pack["rows"][0]["links"] == []
    assert main(["work", "linkedin", "--pack"]) == 0
    assert "Invalid IPv6" not in capsys.readouterr().out


def test_a_proofs_file_with_invalid_yaml_is_skipped_and_counted(home, tmp_path, capsys):
    home.mkdir(parents=True, exist_ok=True)
    _plugin(tmp_path, "proofs: [unclosed, {title: x\n")
    assert proofs.build()["skipped"] == 1
    assert main(["work", "linkedin", "--pack"]) == 0
    got = capsys.readouterr()
    assert "proof-pack: " in got.out and "Traceback" not in got.out + got.err


@pytest.mark.parametrize("since", ["yesterday", "2026-13-01", "2026-9-1"])
def test_since_must_be_an_iso_date(home, capsys, since):
    home.mkdir(parents=True, exist_ok=True)
    assert main(["work", "linkedin", "--pack", "--since", since]) == 2
    assert "--since takes a date as YYYY-MM-DD" in capsys.readouterr().out
    assert list(home.glob("out/reports/proof-pack-*.html")) == [], "no page is written"


def test_since_keeps_evidence_on_and_after_the_cutoff(home):
    titles = ["Reduced parser latency", "Improved parser throughput", "Added parser benchmarks"]
    days = ["2026-08-31", "2026-09-01", "2026-09-02"]
    store.append_jsonl(evidence.evidence_path(), [{"id": f"note:{day}", "kind": "note", "title": title, "at": day} for title, day in zip(titles, days, strict=True)])
    assert main(["work", "linkedin", "--pack", "--since", "2026-09-01"]) == 0
    page = next((home / "out/reports").glob("proof-pack-*.html")).read_text()
    before, on_cutoff, after = titles
    assert before not in page
    assert on_cutoff in page and after in page
