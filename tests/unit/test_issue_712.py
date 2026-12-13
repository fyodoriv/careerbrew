"""Issue #712: `data encrypt` leaves career-ops's own folder plaintext, so career-ops (Node) and the report reader keep working."""

from careerbrew import backup, store, vault
from careerbrew.cli import main
from careerbrew.jobs import career_ops

REPORT = "# Evaluation: Synthetic Co — Staff Engineer\n\n**Score:** 4.2/5\n"
PORTALS = "tracked_companies:\n  - name: Synthetic Co\n"


def _seed(home):
    ops = home / "career-ops"
    (ops / "reports").mkdir(parents=True)
    report = ops / "reports" / "001-synthetic-co.md"
    report.write_text(REPORT, encoding="utf-8")
    portals = ops / "portals.yml"
    portals.write_text(PORTALS, encoding="utf-8")
    record = home / "work" / "note.md"
    record.parent.mkdir(parents=True)
    record.write_text("synthetic record\n", encoding="utf-8")
    return report, portals, record


def test_encrypt_all_leaves_career_ops_files_byte_identical(home):
    report, portals, record = _seed(home)
    before = {p: p.read_bytes() for p in (report, portals)}
    assert not vault.sealable(report) and not vault.sealable(portals), "career-ops reads and writes its folder directly"
    vault.encrypt_all()
    assert {p: p.read_bytes() for p in (report, portals)} == before
    assert vault.is_sealed(record.read_bytes()), "a careerbrew record next to it is still sealed"
    rows = career_ops.reports()
    assert [(r["id"], r["company"], r["score"]) for r in rows] == [("1", "Synthetic Co", 4.2)]


def test_status_does_not_count_career_ops_files_or_nudge_to_seal_them(home, capsys):
    _seed(home)
    vault.encrypt_all()
    status = vault.status()
    assert status["plaintext"] == 0 and status["files"] == status["sealed"]
    capsys.readouterr()
    assert main(["data", "status"]) == 0
    assert "still plaintext" not in capsys.readouterr().out


def test_a_store_write_under_career_ops_stays_plaintext(home):
    target = home / "career-ops" / "data" / "applications.md"
    store.write_text(target, "| # | Company |\n")
    assert target.read_bytes() == b"| # | Company |\n"


def test_backups_keep_career_ops_files_inside_the_encrypted_archive(home, tmp_path, monkeypatch):
    report, portals, _ = _seed(home)
    monkeypatch.setenv("CAREERBREW_BACKUP_DIRS", str(tmp_path / "backups"))
    [archive] = backup.create()
    assert b"Synthetic Co" not in archive.read_bytes(), "the archive itself is encrypted"
    backup.restore(archive, tmp_path / "restored")
    restored = tmp_path / "restored" / "career-ops"
    assert (restored / "reports" / report.name).read_bytes() == report.read_bytes()
    assert (restored / "portals.yml").read_bytes() == portals.read_bytes()
