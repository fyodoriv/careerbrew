"""Issue 833: career-ops reports whose heading uses ` -- ` (the fr, nl, it, id, ja, ko, pl, da, nb and hi
templates) were dropped, so `jobs strategy` and `jobs choose` never saw them. Synthetic data only."""

import re

import pytest

from careerbrew import paths
from careerbrew.jobs import career_ops as cops
from careerbrew.jobs import strategy

# Every report heading line in the career-ops pin (`config/career-ops.yaml`, commit 1c5d53d7; the same at cd3a80d7), copied
# verbatim with its file. The regional sets (at, in, sg) follow `modes/oferta.md`.
PINNED = {
    "modes/oferta.md": "# Evaluation: {Company} — {Role}",
    "batch/batch-prompt.md": "# Evaluation: {Company} — {Role}",
    "batch/batch-prompt-match.md": "# Evaluation: {Company} — {Role}",
    "modes/ar/fursah.md": "# Evaluation: {Company} — {Role}",
    "modes/da/oferta.md": "# Evaluering: {Virksomhed} -- {Rolle}",
    "modes/de/angebot.md": "# Bewertung: {Firma} — {Rolle}",
    "modes/es/oferta.md": "# Evaluación: {Empresa} — {Rol}",
    "modes/fr/offre.md": "# Evaluation : {Entreprise} -- {Role}",
    "modes/hi/naukri.md": "# मूल्यांकन: {Company} -- {Role}",
    "modes/id/lowongan.md": "# Evaluasi: {Perusahaan} -- {Role}",
    "modes/it/annuncio.md": "# Valutazione: {Azienda} -- {Ruolo}",
    "modes/ja/kyujin.md": "# Evaluation: {Company} -- {Role}",
    "modes/ko/gonggo.md": "# Evaluation : {Company} -- {Role}",
    "modes/nb/stilling.md": "# Evaluering: {Virksomhet} -- {Rolle}",
    "modes/nl/vacature.md": "# Evaluatie: {Bedrijf} -- {Functie}",
    "modes/pl/oferta.md": "# Ocena: {Firma} -- {Rola}",
    "modes/pt/oferta.md": "# Avaliação: {Empresa} — {Cargo}",
    "modes/ru/oferta.md": "# Оценка: {Компания} — {Роль}",
    "modes/tr/is-ilani.md": "# Değerlendirme: {Şirket} — {Rol}",
    "modes/ua/oferta.md": "# Оцінка: {Компанія} — {Роль}",
    "modes/vi/tuyen-dung.md": "# Evaluation: {Công ty} — {Vai trò}",
    "modes/zh/oferta.md": "# Evaluation: {Company} — {Role}",
    "modes/zh-TW/oferta.md": "# 評估報告: {公司名稱} — {職缺名稱}",
}


def _render(template: str, company: str, role: str) -> str:
    values = iter((company, role))
    return re.sub(r"\{[^}]+\}", lambda _m: next(values), template)


@pytest.mark.parametrize("source", sorted(PINNED))
def test_every_pinned_template_heading_gives_a_company_and_a_role(source):
    """The issue's measurement: each pinned heading, rendered with synthetic values, parses."""
    row = cops.parse_report("004-x.md", _render(PINNED[source], "Example Shop", "Staff Engineer") + "\n\n**Score:** 4.2/5\n")
    assert row is not None, source
    assert (row["company"], row["role"], row["score"]) == ("Example Shop", "Staff Engineer", 4.2), source


def _names(heading: str) -> tuple[str, str]:
    row = cops.parse_report("1-x.md", heading + "\n")
    assert row is not None, heading
    return row["company"], row["role"]


def test_a_hyphen_inside_a_name_stays_in_the_name():
    """The em dash and ` -- ` win over a plain ` - `, so a hyphen in the role or company is kept."""
    assert _names("# Evaluation: Acme — Staff Engineer - Platform") == ("Acme", "Staff Engineer - Platform")
    assert _names("# Evaluatie: Rolls - Royce -- Engineer") == ("Rolls - Royce", "Engineer")
    assert _names("# Evaluation: Example Labs - Staff Engineer") == ("Example Labs", "Staff Engineer")
    assert cops.parse_report("1-x.md", "# Evaluation: Synthetic-Labs\n") is None, "an unspaced hyphen is not a separator"


def test_jobs_choose_finds_a_report_with_a_double_hyphen_heading():
    """The issue's failure scenario: `jobs choose 4 target` said the report did not exist."""
    folder = paths.data_root() / "career-ops" / "reports"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "004-example-shop.md").write_text(_render(PINNED["modes/nl/vacature.md"], "Example Shop", "Staff Engineer") + "\n\n**Score:** 4.2/5\n", encoding="utf-8")  # scored: issue 837 refuses an unscored pick
    assert [(r["id"], r["company"]) for r in cops.reports()] == [("4", "Example Shop")]
    assert strategy.choose("4", "target") == {"4": "target"}
