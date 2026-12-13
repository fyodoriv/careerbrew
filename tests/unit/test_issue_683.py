"""Issue #683: each row of the weekly drill block in docs/practice.md names a command that runs that row's part."""

import re
import shlex

from careerbrew import cli, paths
from careerbrew.tutor import engine as tutor

DOC = paths.REPO_ROOT / "docs" / "practice.md"


def _rows() -> dict[str, dict[str, str]]:
    text = DOC.read_text(encoding="utf-8")
    block = text.split("### A weekly drill block", 1)[1].split("\n## ", 1)[0]
    lines = [ln for ln in block.splitlines() if ln.startswith("|")]
    head = [c.strip() for c in lines[0].strip("|").split("|")]
    out = {}
    for ln in lines[2:]:
        cells = dict(zip(head, (c.strip() for c in ln.strip("|").split("|")), strict=True))
        out[cells["Day"]] = cells
    return out


def _command(cell: str) -> list[str]:
    first = re.search(r"`(careerbrew [^`]+)`", cell)
    assert first, f"no command in {cell!r}"
    return shlex.split(first.group(1))[1:]


def test_every_day_names_a_command_the_cli_accepts():
    parser = cli.build_parser()
    for day, row in _rows().items():
        argv = [a.replace("<id>", "x").replace("<file>", "a.wav") for a in _command(row["Command"])]
        parser.parse_args(argv)  # exits on an unknown command or flag
        assert argv[0] == "drill", day


def test_days_one_to_three_run_an_item_of_their_own_part(capsys):
    rows = _rows()
    have = sorted(tutor.items())
    for day in ("1", "2", "3"):
        row = rows[day]
        part = re.search(r"`([a-z-]+-)\*`", row["Drill"])
        assert part, f"day {day} names no item prefix"
        prefix = part.group(1)
        argv = _command(row["Command"])
        assert argv[:2] == ["drill", "speak"], f"day {day} must name a command that takes an item id"
        assert argv[2] == f"{prefix}<id>", f"day {day} names an item of another part"
        item = next(i for i in have if i.startswith(prefix))
        speak = [item if a == argv[2] else a for a in argv[:3]] + ["--text", "requirements and tradeoffs"]
        before = len(tutor.attempts())
        capsys.readouterr()
        assert cli.main(speak) == 0
        assert len(tutor.attempts()) == before, f"day {day}: speak only proposes a grade (#770)"
        record = re.search(r"careerbrew (drill answer \S+ --met \S*.*)$", capsys.readouterr().out, re.M)
        assert record, f"day {day}: speak prints no drill answer line"
        assert cli.main(shlex.split(record.group(1))) == 0
        rows_now = tutor.attempts()
        assert len(rows_now) == before + 1 and rows_now[-1]["item"].startswith(prefix), day


def test_the_doc_does_not_send_a_part_day_to_drill_next():
    for day in ("1", "2", "3"):
        cmd = _command(_rows()[day]["Command"])
        assert cmd[:2] not in (["drill", "next"], ["drill", "session"]), day
