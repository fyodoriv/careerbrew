"""Issue 649: postings saved to career-ops's inbox before a filter change stayed pending.
career-ops added `reconcile --refilter` upstream (career-ops PR 9104); careerbrew pins a commit that
has it and tells the owner how to run it. Synthetic data only."""

from pathlib import Path

from careerbrew import cli
from careerbrew.jobs import career_ops as cops

ROOT = Path(__file__).resolve().parents[2]
REFILTER_MERGE = "1c5d53d727254b30249f61c469dd9456414bb451"


def test_the_pin_includes_the_upstream_refilter_and_reconcile_stays_runnable():
    manifest = cops.manifest()
    assert manifest["commit"] == REFILTER_MERGE
    assert manifest["features"]["script:reconcile"]["via"] == "run"


def test_ops_run_passes_the_refilter_flags_to_the_script():
    args = cli.build_parser().parse_args(["ops", "run", "reconcile", "--refilter", "--dry-run"])
    assert (args.script, args.args) == ("reconcile", ["--refilter", "--dry-run"])


def test_the_guides_name_the_refilter_with_a_dry_run_first():
    doc = (ROOT / "docs" / "career-ops.md").read_text()
    skill = (ROOT / "skills" / "careerbrew-career-ops" / "SKILL.md").read_text()
    for text in (doc, skill):
        assert "careerbrew ops run reconcile --refilter --dry-run" in text
    assert "does not re-filter" not in doc


def test_the_new_spanish_reply_aliases_count_as_a_screen():
    # `templates/states.yml` at the new pin adds `respondida` and `contestada` to Responded.
    assert cops.stage("respondida") == cops.stage("Contestada") == "screen"
    # `evaluado` joins Evaluated, which is no application.
    assert cops.stage("evaluado") is None
