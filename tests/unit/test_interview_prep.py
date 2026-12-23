import shlex

import pytest

from careerbrew import cli, interview, prep


def test_every_seeded_company_loop_uses_known_steps_with_tips():
    steps = interview.steps()
    cs = interview.companies()
    assert {"google", "amazon", "stripe", "gitlab", "datadog"} <= set(cs)
    for c in cs.values():
        for s in c["loop"]:
            assert s["step"] in steps
            assert len(steps[s["step"]]["tips"]) >= 3 and len(steps[s["step"]]["traps"]) >= 3


def test_find_company_by_name_or_id_case_insensitive():
    assert interview.find_company("DATADOG")["name"] == "Datadog"
    assert interview.find_company("GitLab")["id"] == "gitlab"
    assert interview.find_company("nobody") is None


def test_default_loop_depends_on_level():
    senior = interview.loop_for("Nobody Inc", 3)
    junior = interview.loop_for("Nobody Inc", 1)
    assert not senior["known"] and "system-design" in [s["id"] for s in senior["loop"]]
    assert "system-design" not in [s["id"] for s in junior["loop"]]


def test_render_numbers_sources_once():
    text = interview.render(interview.loop_for("Stripe"))
    assert "## Sources" in text and text.count("https://") == text.split("## Sources")[1].count("https://")


def test_story_gap_action_is_a_valid_story_command(home):
    gaps = prep.run("Amazon", answers={})["gaps"]
    hint = next(gap["action"] for gap in gaps if gap["id"] == "behavioral:stories")
    executable, *command = shlex.split(hint.split("`")[1])
    assert executable == "careerbrew"
    args = cli.build_parser().parse_args(command)
    assert args.fn is cli.cmd_prep_story
    assert args.title and args.title != "add"
    assert all((args.competencies, args.situation, args.action, args.result))


def test_prep_measures_readiness_and_stories_and_tracks_trend(home):
    first = prep.run("Amazon", answers={})
    gap_ids = {g["id"] for g in first["gaps"]}
    assert "behavioral:stories" in gap_ids and "coding-onsite:readiness" in gap_ids
    assert first["gaps"][0]["weight"] == max(g["weight"] for g in first["gaps"])
    for i in range(6):
        prep.add_story(f"S{i}", ["leadership", "conflict", "impact", "ownership"], "situation", "action", "result")
    asks = [i["id"] for i in prep.checklist("Amazon")["items"] if not i["auto"]]
    second = prep.run("Amazon", answers=dict.fromkeys(asks, True))
    gate = next(item for item in second["items"] if item["id"] == "behavioral:stories")
    assert "now 6 stories, 4 competencies" in gate["text"]
    assert gate["done"] is True
    assert "behavioral:stories" not in {g["id"] for g in second["gaps"]}
    assert second["score"] > first["score"] and second["trend"] == [first["score"], second["score"]]


@pytest.mark.parametrize("missing_field", ["situation", "action", "result"])
def test_story_gate_normalizes_competencies_and_needs_star_fields(home, missing_field):
    fields = {"situation": "situation", "action": "action", "result": "result"}
    legacy_story = {**fields, "competencies": ["leadership", " Leadership", "LEADERSHIP ", "conflict", " "]}
    incomplete = {**fields, missing_field: " \t", "competencies": ["ownership"]}
    prep.store.write_yaml(prep.stories_path(), {"stories": [legacy_story] * 5 + [incomplete]})

    items = prep.checklist("Amazon")["items"]
    gate = next(item for item in items if item["id"] == "behavioral:stories")
    assert "now 5 stories, 2 competencies" in gate["text"]
    assert gate["done"] is False


def test_add_story_saves_normalized_competencies(home):
    prep.add_story("Story", [" LeadErship ", "leadership", " ", " CONFLICT"])

    assert prep.stories()[0]["competencies"] == ["leadership", "conflict"]


def test_prep_interactive_ask_defaults_to_last_answer(home):
    asks = [i["id"] for i in prep.checklist("Stripe")["items"] if not i["auto"]]
    prep.run("Stripe", answers=dict.fromkeys(asks, True))
    replies = iter([""] * len(asks))
    again = prep.run("Stripe", ask=lambda _q: next(replies))
    assert all(i["done"] for i in again["items"] if not i["auto"])


def test_tests_read_only_the_base_knowledge_set(monkeypatch):
    """conftest sets CAREERBREW_EXTRA_KNOWLEDGE=0, so a checkout with batch files and one without give the same result."""
    assert set(interview.companies()) == {"amazon", "datadog", "gitlab", "google", "stripe"}
    assert interview.patterns()["companies"] == 5
    base = set(interview.sources())
    monkeypatch.delenv("CAREERBREW_EXTRA_KNOWLEDGE")
    assert set(interview.companies()) >= {"amazon", "datadog", "gitlab", "google", "stripe"} and set(interview.sources()) >= base


def test_batch_files_load_from_their_own_folder(tmp_path, monkeypatch):
    from careerbrew import paths

    root = tmp_path / "repo"
    for folder, cid in (("companies", "base-co"), ("companies-extra", "batch-co")):
        (root / "knowledge" / folder).mkdir(parents=True)
        (root / "knowledge" / folder / f"{cid}.yaml").write_text(f"id: {cid}\nname: {cid}\nloop:\n  - {{step: behavioral, notes: n, sources: [s]}}\nsources: [s]\n")
    (root / "knowledge" / "sources.yaml").write_text("sources:\n  s: {title: Base, url: 'https://example.com/a'}\n")
    (root / "knowledge" / "sources-extra.yaml").write_text("sources:\n  t: {title: Batch, url: 'https://example.com/b'}\n")
    monkeypatch.setattr(paths, "REPO_ROOT", root)
    assert set(interview.companies()) == {"base-co"} and set(interview.sources()) == {"s"}
    monkeypatch.setenv("CAREERBREW_EXTRA_KNOWLEDGE", "1")
    assert set(interview.companies()) == {"base-co", "batch-co"} and set(interview.sources()) == {"s", "t"}


def test_every_batch_file_loads_when_the_batch_set_is_on(monkeypatch):
    """Runs only in a checkout that has the batch folder; the public copy has none."""
    from careerbrew import paths

    files = sorted((paths.REPO_ROOT / "knowledge" / "companies-extra").glob("*.yaml"))
    if not files:
        pytest.skip("no batch company files in this checkout")
    monkeypatch.setenv("CAREERBREW_EXTRA_KNOWLEDGE", "1")
    known = set(interview.sources())
    for f in files:
        info = interview.loop_for(f.stem)
        assert info["known"] and info["loop"], f.stem
        assert {*info["sources"], *(s for step in info["loop"] for s in step["company_sources"])} <= known, f.stem
        assert info["company"] in interview.render(info), f.stem


def test_unique_gaps_and_shared_history(monkeypatch):
    company = {"name": "Orbit Test", "aliases": ["OT"], "complete": True, "loop": [{"step": s} for s in ("online-assessment", "coding-onsite", "coding-onsite", "behavioral", "hiring-manager")]}
    monkeypatch.setattr(interview, "companies", lambda: {"orbit-test": company})
    first = prep.run("Orbit Test", {"logistics": True})
    assert len(first["items"]) == len({i["id"] for i in first["items"]})
    assert [i["id"] for i in first["gaps"] if i["auto"]] == ["coding-onsite:readiness", "behavioral:readiness", "behavioral:stories"]
    for name in ("Orbit Test Inc", "Orbit Test, Inc.", "orbit.test LLC", "OT"):
        assert interview.find_company(name) == company
    second = prep.run("OT")
    assert second["trend"] == [first["score"]] * 2


def test_ambiguous_alias_does_not_guess(monkeypatch):
    monkeypatch.setattr(interview, "companies", lambda: {"one": {"name": "Test Inc"}, "two": {"name": "Test LLC"}})
    with pytest.raises(ValueError, match="one.*two"):
        interview.find_company("Test Ltd")


def test_bad_yes_does_not_write_history(capsys):
    assert cli.main(["prep", "check", "UnknownCo", "--yes", "logistic,behavioral:readiness"]) != 0
    out = capsys.readouterr().out
    assert all(key in out for key in ("logistic,", "behavioral:readiness", "logistics"))
    assert not prep.history_path("UnknownCo").exists()


def test_default_goal_and_cited_advice(monkeypatch):
    from careerbrew import goals, server

    assert "shared default" in goals.focus({"kind": "interview", "company": "UnknownCo"})["why"]
    advice = {"text": "Explain choices", "sources": ["ref"]}
    info = {"company": "UnknownCo", "known": False, "loop": [{"id": "coding-onsite", "tips": [advice], "traps": [advice]}]}
    monkeypatch.setattr(interview, "loop_for", lambda company: info)
    monkeypatch.setattr(interview, "sources", lambda: {"ref": {"url": "https://example.com/guide", "title": "Guide"}})
    assert interview.render(info).count("Explain choices [1]") == 2
    assert "[1]" not in interview.render(info, with_sources=False)
    assert server.interview_detail("UnknownCo")["source_list"]["ref"]["title"] == "Guide"


def test_render_prints_the_loops_checked_date():
    text = interview.render(interview.loop_for("Stripe"))
    assert "Loop checked: 2026-10-18" in text
    assert "Loop checked:" not in interview.render(interview.loop_for("Nobody Inc"))


def yaml_load(path):
    import yaml

    return yaml.safe_load(path.read_text(encoding="utf-8"))


def test_base_research_sources_every_loop_step_and_company_tip():
    from careerbrew import paths

    raw = yaml_load(paths.REPO_ROOT / "knowledge" / "research" / "interview-research.yaml")
    assert str(raw["meta"]["researched_on"]) == "2026-10-18"
    for cid, c in raw["companies"].items():
        for step in c["loop"]:
            assert step.get("sources"), (cid, step["step"])
        for tip in c.get("company_tips", []):
            assert isinstance(tip, dict) and tip.get("sources"), (cid, tip)
