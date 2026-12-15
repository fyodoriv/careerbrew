import re

import pytest

from careerbrew import plugins, privacy, store
from careerbrew.cli import main
from careerbrew.work import evidence, linkedin

from .conftest import CANARIES


def _seed(home):
    home.mkdir(parents=True, exist_ok=True)
    (home / "profile.yaml").write_text(f"name: {CANARIES[0]}\nemployer: {CANARIES[1]}\n")
    store.append_jsonl(
        evidence.evidence_path(),
        [
            {"id": "git:payments-core:1", "kind": "commit", "repo": "payments-core", "title": "perf: cut p99 latency 40% in payments-core", "at": "2026-09-01", "tags": ["impact"], "origin": "user"},
            {"id": "jira:PROJ-102", "kind": "jira", "title": "PROJ-102: Migrate billing to new queue", "at": "2026-09-15", "tags": ["impact"], "url": "https://jira.example.com/browse/PROJ-102", "origin": "user"},
            {"id": "note:1", "kind": "note", "title": f"Led the {CANARIES[1]} incident review", "impact": "MTTR down from 3 hours to 40 minutes", "at": "2026-09-20", "tags": ["ownership"], "origin": "user"},
            {"id": "slack:1", "kind": "slack", "title": "Recognition in #eng-wins", "at": "2026-09-21", "tags": ["collaboration"], "origin": "user"},
            {"id": "git:x:2", "kind": "commit", "title": "chore: bump deps", "at": "2026-09-22", "tags": [], "origin": "user"},
        ],
    )


def test_block_is_public_safe_impact_first_and_fits_limit(home):
    _seed(home)
    r = linkedin.build(role="Senior Software Engineer")
    text = r["text"]
    assert text.startswith("Senior Software Engineer.")
    for bad in [*CANARIES[:2], "PROJ-102", "https://", "payments-core", "perf:", "#eng-wins"]:
        assert bad not in text, bad
    assert "40%" in text and "40 minutes" in text, "numbers are kept by default"
    bullets = [line for line in text.splitlines() if line.startswith("•")]
    assert bullets[0].endswith(".") and "MTTR" in bullets[0], "results with stated impact come first"
    assert len(text) <= linkedin.LIMIT and r["path"].read_text().strip() == text


def test_policy_can_forbid_public_metrics(home, acme_plugin):
    _seed(home)
    m = acme_plugin / "careerbrew-plugin.yaml"
    m.write_text(m.read_text().replace("  allowed_routes: [local]", "  allowed_routes: [local]\n  public_metrics: false"))
    plugins.add(str(acme_plugin))
    r = linkedin.build()
    text = r["text"]
    assert r["public_metrics"] is False and "40%" not in text and "significantly" not in text
    assert not re.search(r"\d", text), "no digit reaches the block when the policy forbids public numbers (#787)"
    assert "• Cut latency in an internal service." in text and "MTTR" not in text, "a clause built on a number goes whole"
    for title in LEAKED_FIGURES:
        line = linkedin._clean(title, set(), [], False)
        assert not re.search(r"\d", line) and not NUMBER_WORDS.search(line), (title, line)
    assert linkedin._clean("Grew checkout revenue to 1.2 million dollars a quarter.", set(), [], False) == "Grew checkout revenue."
    assert linkedin._clean("Cut build time from 40 to 12 minutes", set(), [], False) == "Cut build time."
    assert linkedin._clean("Onboarded 300 enterprise customers.", set(), [], False) == "Onboarded enterprise customers."
    assert linkedin._clean("Built one-click deploys", set(), [], False) == "Built one-click deploys.", "a compound word is not a number"


# The titles that leaked figures before #787, with number words and a later clause.
LEAKED_FIGURES = [
    "Grew checkout revenue to 1.2 million dollars a quarter.",
    "Scaled the queue to 50000 requests per second.",
    "Onboarded 300 enterprise customers.",
    "Cut build time from 40 to 12 minutes",
    "Scaled checkout to 50000 orders per hour: revenue up 25%",
    "Mentored four engineers to promotion",
    "Hired a dozen engineers, cutting hiring time by half",
    "Led one of the largest migrations",
]
NUMBER_WORDS = re.compile(r"\b(four|dozen|half|million|one)\b(?!-)", re.IGNORECASE)


def test_limit_trims_bullets(home):
    home.mkdir(parents=True, exist_ok=True)
    store.append_jsonl(evidence.evidence_path(), [{"id": f"n{i}", "kind": "note", "title": f"Delivered result number {i} " + "for the platform team " * 20, "at": "2026-09-01", "tags": ["impact"], "origin": "user"} for i in range(10)])
    r = linkedin.build(max_bullets=10)
    assert r["chars"] <= linkedin.LIMIT and r["bullets"] < 10


def test_final_leak_check_blocks(home, monkeypatch):
    _seed(home)
    monkeypatch.setattr(linkedin, "_clean", lambda t, *a: t)  # simulate a scrub bug
    with pytest.raises(privacy.PrivacyError, match="blocked"):
        linkedin.build()


def test_cli_show_prints_public_text(home, capsys, monkeypatch):
    from careerbrew import actions

    _seed(home)
    assert main(["work", "linkedin", "--show"]) == 0
    out = capsys.readouterr().out
    assert "never posts" in out and "block hidden" in out and "•" not in out
    monkeypatch.setattr(plugins, "effective_policy", lambda: {"agent_may_read_business": True})
    assert main(["work", "linkedin", "--show"]) == 0
    out = capsys.readouterr().out
    assert "never posts" in out and "•" in out and CANARIES[1] not in out
    monkeypatch.setattr(plugins, "effective_policy", lambda: {"agent_may_read_business": False})
    token = actions.OWNER_UI.set(True)
    try:
        assert main(["work", "linkedin", "--show"]) == 0
        assert "•" in capsys.readouterr().out
    finally:
        actions.OWNER_UI.reset(token)


def test_bullets_read_as_past_tense_results(home):
    _seed(home)
    text = linkedin.build()["text"]
    assert "the an " not in text and "Improved cut" not in text
    assert "Cut p99 latency 40% in an internal service." in text
    assert "Migrated billing to new queue." in text


def test_scrub_removes_emails_hosts_refs_paths_and_inword_terms(home):
    _seed(home)
    evidence.note(
        "fix: email bob@corp.example.com; acme/infra#12 (#123) svc.corp.example.com ~/work/svc and /" + "Users/me/x projectzebrav2",
        ["impact"],
        impact="cut pages 50%; see oncall.corp.example.com",
    )
    (home / "sensitive-terms.txt").write_text("PROJECTZEBRA\n")
    text = linkedin.build()["text"]
    for bad in ["@", "corp.example.com", "acme/infra", "#12", "#123", "~/", "/Users/", "projectzebra", "v2", "; ;", " and."]:
        assert bad.lower() not in text.lower(), bad
    # That note was mostly links and ids, so the gutted-bullet rule drops it entirely.


def test_scrub_keeps_ordinary_slashes():
    from careerbrew import privacy

    assert privacy.scrub_public("Built CI/CD for read/write paths", []) == "Built CI/CD for read/write paths"


def test_gutted_bullets_are_skipped(home):
    home.mkdir(parents=True, exist_ok=True)
    evidence.note("see https://a.example.com/x/y/z and 10.0.0.1 and go/dash and @bob", ["impact"])
    evidence.note("Cut build time 30% for the mobile team", ["impact"])
    text = linkedin.build()["text"]
    assert "Cut build time 30%" in text and "see" not in text.lower().split("\n", 2)[-1]


# Issue #786: the CLI says to add a suspect name to <data root>/sensitive-terms.txt, which `init` writes sealed.
# Plain text appended after the sealed part must count, whether or not the sealed token ends in `=` padding.
@pytest.mark.parametrize("seed", ["", "# names that must never leave careerbrew\n"], ids=["token-with-padding", "token-without-padding"])
def test_appended_term_to_sealed_terms_file_is_honored_or_refused(home, seed):
    from careerbrew import vault

    _seed(home)
    terms = home / "sensitive-terms.txt"
    store.write_text(terms, seed)
    raw = terms.read_bytes()
    assert vault.is_sealed(raw)
    padded = raw.endswith(b"=")
    assert padded == (seed == ""), "the two seeds cover a token with and without base64 padding"
    canary = "Zorblax"
    store.append_jsonl(evidence.evidence_path(), [{"id": "note:z", "kind": "note", "title": f"Launched the {canary}-Gateway rollout to all regions", "impact": "cut errors 40%", "at": "2026-09-23", "tags": ["impact"], "origin": "user"}])
    with terms.open("ab") as f:  # what `printf 'Zorblax\n' >> sensitive-terms.txt` does
        f.write(f"{canary}\n".encode())
    assert canary in privacy.sensitive_terms()
    assert canary not in linkedin.build()["text"]


def test_a_rewrite_seals_the_appended_terms_and_other_sealed_files_keep_their_reading(home):
    from careerbrew import vault

    home.mkdir(parents=True, exist_ok=True)
    terms = home / "sensitive-terms.txt"
    store.write_text(terms, "Alphacode\n")
    with terms.open("ab") as f:
        f.write(b"Betacode\n")
    assert store.read_text(terms) == "Alphacode\nBetacode\n"
    store.write_text(terms, store.read_text(terms) or "")
    raw = terms.read_bytes()
    assert vault.is_sealed(raw) and b"Betacode" not in raw
    assert privacy.sensitive_terms() == ["Alphacode", "Betacode"]
    # Only the data root's terms file reads appended text; any other sealed file reads as before.
    other = home / "notes.txt"
    store.write_text(other, "kept\n")
    with other.open("ab") as f:
        f.write(b"tail\n")
    assert store.read_text(other) == "kept\n"


# Issue #788: an unlisted codename is not in sensitive-terms.txt yet, so only the business gate keeps it off an agent's pipe.
def test_show_and_suspects_stay_off_an_agents_pipe(home, capsys, monkeypatch):
    from careerbrew import actions

    home.mkdir(parents=True, exist_ok=True)
    evidence.note("Led the ZorblaxGateway migration", ["impact"], impact="cut pages 40%")
    assert main(["work", "linkedin", "--show"]) == 0
    out = capsys.readouterr().out
    assert "1 bullet(s)" in out and "1 suspect word(s)" in out
    assert "own terminal" in out and "web app" in out
    assert "ZorblaxGateway" not in out and "40%" not in out and "•" not in out
    saved = (home / "out" / "linkedin.md").read_text()
    assert "ZorblaxGateway" in saved and "40%" in saved, "the block on disk is unchanged"

    monkeypatch.setattr(plugins, "effective_policy", lambda: {"agent_may_read_business": True})
    assert main(["work", "linkedin", "--show"]) == 0
    out = capsys.readouterr().out
    assert "may be internal names: ZorblaxGateway" in out and "• Led the ZorblaxGateway migration: cut pages 40%." in out

    monkeypatch.setattr(plugins, "effective_policy", lambda: {"agent_may_read_business": False})
    token = actions.OWNER_UI.set(True)
    try:
        assert main(["work", "linkedin", "--show"]) == 0
        out = capsys.readouterr().out
        assert "ZorblaxGateway" in out and "40%" in out, "the owner's web app still shows the block"
    finally:
        actions.OWNER_UI.reset(token)


# Issue #789: equal-score rows used to sort by date ascending, so a 6-bullet block dropped this year's work.
def test_equal_scores_keep_the_newest_results(home):
    from careerbrew.work import proofs

    home.mkdir(parents=True, exist_ok=True)
    words = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"]
    store.append_jsonl(
        evidence.evidence_path(),
        [{"id": f"n{i}", "kind": "note", "title": f"Shipped the {word} rollout", "at": f"{2019 + i}-06-01", "tags": ["impact"], "origin": "user"} for i, word in enumerate(words)],
    )
    text = linkedin.build(max_bullets=6)["text"]
    assert "hotel" in text and "golf" in text, "2026 and 2025 win the tie"
    assert "alpha" not in text and "bravo" not in text, "2019 and 2020 are left out"
    pack = proofs.build(max_rows=6)
    assert [r["at"][:4] for r in pack["rows"][:2]] == ["2026", "2025"]


# Issue #790: the role line is scrubbed, never rewritten into past tense by _clean or the model.
@pytest.mark.parametrize("role", ["Lead Engineer, Platform", "Support Engineer", "Design Lead, Payments"])
def test_role_keeps_its_words(home, monkeypatch, capsys, role):
    home.mkdir(parents=True, exist_ok=True)
    evidence.note("Cut build time 30%", ["impact"])
    monkeypatch.setattr(linkedin.models, "complete", lambda prompt, kind, fallback: ("Delivered platform outcomes.", "fake"))
    assert main(["work", "linkedin", "--role", role, "--show"]) == 0
    capsys.readouterr()
    intro = (home / "out" / "linkedin.md").read_text().splitlines()[0]
    assert intro.startswith(f"{role}. "), intro
    assert not intro.startswith(("Led ", "Supported ", "Designed "))


def test_role_is_still_scrubbed(home, acme_plugin):
    home.mkdir(parents=True, exist_ok=True)
    evidence.note("Cut build time 30%", ["impact"])
    (home / "sensitive-terms.txt").write_text("Zorblax\n")
    intro = linkedin.build(role="Lead Engineer, Zorblax Payments")["text"].splitlines()[0]
    assert "Zorblax" not in intro and intro.startswith("Lead Engineer,")
    m = acme_plugin / "careerbrew-plugin.yaml"
    m.write_text(m.read_text().replace("  allowed_routes: [local]", "  allowed_routes: [local]\n  public_metrics: false"))
    plugins.add(str(acme_plugin))
    intro = linkedin.build(role="Lead Engineer, 3rd Platform")["text"].splitlines()[0]
    assert not re.search(r"\d", intro) and intro.startswith("Lead Engineer")
