"""Every Rust workspace crate either ships nothing or is rebuilt after a pull.

A merged Rust change must reach the machine. This test fails when a crate is
added, or the "Production use" in its file in docs/rust-crates.d/ stops being
"none", while scripts/rust-shipped-crates.txt does not list it. setup.sh
rebuilds every crate on that list. A scan also fails when app code reaches a
Rust binary or a target/ path for a crate that is not on the list.

No shared list grows with a step (issue #350): the workspace takes every
folder under crates/, each crate has its own docs file, and a script that
builds or checks Rust on purpose says so in its own `# rust-tooling:` line.
"""

import re
import tomllib
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
NOT_SHIPPED = re.compile(r"^none(:|$)")
CRATES_DIR = "docs/rust-crates.d"
# A script under scripts/ that builds or checks Rust on purpose (developer
# tooling; it ships nothing) carries this line, and the scan skips it.
TOOLING_MARK = re.compile(r"^# rust-tooling: \S", re.M)
FIELD = re.compile(r"^- \*\*Production use\*\*: (.+)$", re.M)
HEADING = re.compile(r"^# `([^`]+)`\s*$", re.M)


def members(root: Path = ROOT) -> list[str]:
    """The workspace members, with a glob such as `crates/*` expanded the way Cargo does."""
    found: list[str] = []
    for member in tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["members"]:
        if any(ch in member for ch in "*?["):
            found += sorted(p.parent.relative_to(root).as_posix() for p in root.glob(f"{member}/Cargo.toml"))
        else:
            found.append(member)
    return found


def production_use(files: dict[str, str]) -> dict[str, str]:
    """Crate path to its "Production use", from the crate files (name to text)."""
    rows: dict[str, str] = {}
    for name, text in sorted(files.items()):
        heads, uses = HEADING.findall(text), FIELD.findall(text)
        assert len(heads) == 1 and len(uses) == 1, f"{CRATES_DIR}/{name} needs one `# `path`` heading and one Production use"
        path = heads[0].rstrip("/")
        assert path not in rows, f"{path} has two files in {CRATES_DIR}"
        assert name == f"{path.rsplit('/', 1)[-1]}.md", f"{CRATES_DIR}/{name} is not named after its folder"
        rows[path] = uses[0].strip()
    return rows


def crate_files(root: Path = ROOT) -> dict[str, str]:
    return {p.name: p.read_text() for p in sorted((root / CRATES_DIR).glob("*.md")) if p.name != "README.md"}


def shipped_list(text: str) -> set[str]:
    return {ln.strip() for ln in text.splitlines() if ln.strip() and not ln.startswith("#")}


def unlisted_shipped(rows: dict[str, str], shipped: set[str]) -> list[str]:
    return sorted(m for m, use in rows.items() if not NOT_SHIPPED.match(use) and m not in shipped)


def _rows() -> dict[str, str]:
    return production_use(crate_files())


def _shipped() -> set[str]:
    return shipped_list((ROOT / "scripts/rust-shipped-crates.txt").read_text())


def test_every_crate_has_a_production_use_row():
    assert sorted(_rows()) == sorted(members())


def test_a_crate_that_ships_is_on_the_rebuild_list():
    assert unlisted_shipped(_rows(), _shipped()) == []


def test_a_planted_shipped_crate_off_the_list_fails():
    rows = {"crates/vault": "native vault for every read", "xtask": "none"}
    assert unlisted_shipped(rows, set()) == ["crates/vault"]
    assert unlisted_shipped(rows, {"crates/vault"}) == []
    assert unlisted_shipped({"x": "none yet, ships soon"}, set()) == ["x"]


def test_the_rebuild_list_names_only_workspace_crates():
    assert _shipped() <= set(members())


def test_setup_rebuilds_every_listed_crate():
    setup = (ROOT / "scripts/setup.sh").read_text()
    assert "done < scripts/rust-shipped-crates.txt" in setup
    assert re.search(r'cargo" build --release --locked --manifest-path "\$crate/Cargo.toml"', setup)


def test_a_crate_file_without_one_heading_and_one_use_is_refused():
    with pytest.raises(AssertionError):
        production_use({"vault.md": "- **Production use**: none\n"})
    with pytest.raises(AssertionError):
        production_use({"vault.md": "# `crates/vault/`\n"})
    with pytest.raises(AssertionError):
        production_use({"other.md": "# `crates/vault/`\n\n- **Production use**: none\n"})
    assert production_use({"vault.md": "# `crates/vault/`\n\n- **Production use**: none: parity\n"}) == {"crates/vault": "none: parity"}


def test_a_glob_member_expands_to_each_folder_with_a_manifest(tmp_path):
    (tmp_path / "Cargo.toml").write_text('[workspace]\nmembers = ["tool", "crates/*"]\n')
    for name in ("b", "a"):
        (tmp_path / "crates" / name).mkdir(parents=True)
        (tmp_path / "crates" / name / "Cargo.toml").write_text("")
    (tmp_path / "crates" / "a" / "nested").mkdir()
    (tmp_path / "crates" / "a" / "nested" / "Cargo.toml").write_text("")
    assert members(tmp_path) == ["tool", "crates/a", "crates/b"]


def test_only_a_script_with_its_own_tooling_line_is_skipped():
    assert skipped("scripts/x.sh", "#!/bin/sh\n# rust-tooling: builds Rust on purpose.\n")
    assert not skipped("scripts/x.sh", "#!/bin/sh\necho '# rust-tooling: no'\n")
    assert not skipped("src/careerbrew/x.py", "# rust-tooling: builds Rust on purpose.\n")
    assert not skipped("scripts/x.sh", "#!/bin/sh\n# rust-tooling:\n")


def _package_names() -> dict[str, str]:
    names = {}
    for m in members():
        data = tomllib.loads((ROOT / m / "Cargo.toml").read_text())
        names[data["package"]["name"]] = m
    return names


def _shipped_bins(shipped: set[str]) -> set[str]:
    """Binary names of the listed crates: each `[[bin]]` name, else the package name."""
    bins = set()
    for m in shipped:
        data = tomllib.loads((ROOT / m / "Cargo.toml").read_text())
        bins |= {b["name"] for b in data.get("bin", [])} or {data["package"]["name"]}
    return bins


def reaches_off_list(line: str, unlisted: set[str], shipped_bins: set[str]) -> bool:
    """True when a line names an unlisted crate, or a target/ path that is not a listed crate's binary."""
    if unlisted and re.search(r"(?<![\w-])(" + "|".join(map(re.escape, unlisted)) + r")(?![\w-])", line):
        return True
    paths = re.findall(r"target/(?:debug|release)(?:/[\w.-]+)?", line)
    return any(p.rsplit("/", 1)[-1] not in shipped_bins for p in paths)


def test_a_target_path_is_allowed_only_for_a_listed_binary():
    assert not reaches_off_list("x = 'target/release/careerbrew-native'", set(), {"careerbrew-native"})
    assert reaches_off_list("x = 'target/release/careerbrew-native'", set(), set())
    assert reaches_off_list("x = 'target/release/other-tool'", set(), {"careerbrew-native"})
    assert reaches_off_list("x = 'target/debug'", set(), {"careerbrew-native"})
    assert reaches_off_list("run purevec here", {"purevec"}, set())


def test_a_package_name_does_not_match_a_longer_hyphenated_name():
    assert not reaches_off_list("skills/careerbrew-learn-project", {"careerbrew-learn"}, set())
    assert reaches_off_list("cargo run -p careerbrew-learn", {"careerbrew-learn"}, set())


def skipped(rel: str, text: str) -> bool:
    """True for a script under scripts/ that marks itself Rust developer tooling."""
    return rel.startswith("scripts/") and TOOLING_MARK.search(text) is not None


def test_app_code_reaches_no_rust_binary_off_the_list():
    shipped = _shipped()
    unlisted = {n for n, m in _package_names().items() if m not in shipped}
    shipped_bins = _shipped_bins(shipped)
    hits = []
    for top in ("src", "web/src", "commands", "scripts"):
        for path in sorted((ROOT / top).rglob("*")):
            rel = path.relative_to(ROOT).as_posix()
            if not path.is_file() or path.suffix in {".png", ".txt", ".pyc"}:
                continue
            text = path.read_text(errors="ignore")
            if skipped(rel, text):
                continue
            hits += [f"{rel}:{n}" for n, ln in enumerate(text.splitlines(), 1) if reaches_off_list(ln, unlisted, shipped_bins)]
    assert hits == [], f"app code reaches a Rust binary that setup never rebuilds: {hits}"
