"""The native program is built on install and on the daily refresh (scripts/build-native.sh).

Each test uses a made-up checkout with a fake rustc and cargo, so nothing is compiled.
"""

import os
import re
import shutil
import subprocess
from pathlib import Path

import pytest

from careerbrew import paths
from careerbrew.workday import self_update, start

REPO = Path(__file__).resolve().parents[2]
PIN = next(line.split('"')[1] for line in (REPO / "rust-toolchain.toml").read_text().splitlines() if line.startswith("channel"))


def _tool(path: Path, body: str) -> None:
    path.write_text(f"#!/bin/sh\n{body}\n")
    path.chmod(0o755)


@pytest.fixture
def checkout(tmp_path, monkeypatch):
    root, tools = tmp_path / "checkout", tmp_path / "tools"
    (root / "scripts").mkdir(parents=True)
    (root / "crates" / "cbcli").mkdir(parents=True)
    tools.mkdir()
    for name in ("build-native.sh", "rust-readiness.sh", "rust-shipped-crates.txt", "install.sh", "telemetry-install.sh"):
        shutil.copy2(REPO / "scripts" / name, root / "scripts" / name)
    shutil.copy2(REPO / "rust-toolchain.toml", root / "rust-toolchain.toml")
    for name in ("Cargo.toml", "Cargo.lock", "crates/cbcli/Cargo.toml"):
        (root / name).write_text("")
    _tool(tools / "rustc", f'case "$1" in -Vv) echo "release: {PIN}" ;; *) echo "rustc {PIN} (fixture)" ;; esac')
    _tool(
        tools / "cargo",
        f'case "$1" in --version) echo "cargo {PIN} (fixture)" ;; build)\n'
        f'  [ ! -f "{tmp_path}/break-build" ] || exit 101\n'
        '  mkdir -p "$CARGO_TARGET_DIR/release"\n'
        "  printf '#!/bin/sh\\necho built\\n' >\"$CARGO_TARGET_DIR/release/careerbrew-native\"\n"
        '  chmod +x "$CARGO_TARGET_DIR/release/careerbrew-native" ;; esac',
    )
    _tool(tools / "rustfmt", "echo 'rustfmt 1'")
    _tool(tools / "clippy-driver", "echo 'clippy 1'")
    monkeypatch.setenv("PATH", f"{tools}:/usr/bin:/bin")
    for name in ("RUSTC", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTUP_TOOLCHAIN", "CAREERBREW_NATIVE_BIN", "SETUP_SKIP_RELEASE", "SETUP_SKIP_DEPS"):
        monkeypatch.delenv(name, raising=False)
    return root


def _run(root: Path, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run(["bash", *args], cwd=root, capture_output=True, text=True, check=False, stdin=subprocess.DEVNULL, timeout=60)


def _program(root: Path) -> Path:
    return root / "target" / "release" / "careerbrew-native"


def _make_old(root: Path) -> None:
    os.utime(_program(root), (1, 1))  # older than every source, as after a pull


def _old_rust(root: Path) -> None:
    _tool(root.parent / "tools" / "rustc", 'case "$1" in -Vv) echo "release: 1.0.0" ;; *) echo "rustc 1.0.0 (fixture)" ;; esac')


def test_build_puts_a_whole_program_in_place_and_check_sees_its_age(checkout):
    assert _run(checkout, "scripts/build-native.sh", "--check").returncode == 1, "no program yet"
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    program = _program(checkout)
    made = checkout / "target" / "native-build" / "release" / "careerbrew-native"
    assert program.stat().st_ino != made.stat().st_ino, "a copy put in place by rename, never the file cargo writes"
    assert not list(program.parent.glob(".careerbrew-native.*")), "no temporary file left"
    assert _run(checkout, "scripts/build-native.sh", "--check").returncode == 0
    _make_old(checkout)
    assert _run(checkout, "scripts/build-native.sh", "--check").returncode == 1


def test_a_failed_build_never_leaves_an_old_program_in_use(checkout):
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    (checkout.parent / "break-build").write_text("")
    assert _run(checkout, "scripts/build-native.sh").returncode == 1
    assert _program(checkout).exists(), "a program as new as the source stays"
    _make_old(checkout)
    done = _run(checkout, "scripts/build-native.sh")
    assert done.returncode == 1 and "Python answers" in done.stdout
    assert not _program(checkout).exists()
    (checkout.parent / "break-build").unlink()
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    assert not Path(f"{_program(checkout)}.old").exists()


def test_the_wrong_rust_is_one_line_with_both_versions_and_its_own_exit(checkout):
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    _old_rust(checkout)
    _make_old(checkout)
    done = _run(checkout, "scripts/build-native.sh")
    assert done.returncode == 3
    [line] = done.stdout.splitlines()
    assert f"pins Rust {PIN}, found 1.0.0" in line and "scripts/build-native.sh" in line
    assert not _program(checkout).exists()


@pytest.mark.parametrize("rust", ["pinned", "old"])
def test_install_builds_the_program_or_says_what_is_missing(checkout, monkeypatch, rust):
    tools = checkout.parent / "tools"
    for name in ("git", "uv", "careerbrew-stub"):
        _tool(tools / name, "exit 0")
    (checkout / "web" / "dist").mkdir(parents=True)
    (checkout / "web" / "dist" / "index.html").write_text("")
    monkeypatch.setenv("CAREERBREW_BIN", str(tools / "careerbrew-stub"))
    monkeypatch.setenv("HW_ARCH", "x86_64")
    if rust == "old":
        _old_rust(checkout)
    done = _run(checkout, "scripts/install.sh", "--role", "corporate")
    assert done.returncode == 0, done.stderr
    assert _program(checkout).exists() == (rust == "pinned")
    last = done.stdout.strip().splitlines()[-1]
    assert ("run scripts/build-native.sh" in last) == (rust == "old"), done.stdout


@pytest.mark.parametrize("rust", ["pinned", "old"])
def test_the_daily_refresh_rebuilds_and_the_day_still_starts(checkout, monkeypatch, rust):
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    _make_old(checkout)  # what a pull leaves behind
    if rust == "old":
        _old_rust(checkout)
    real = self_update.repair_detail
    seen = []

    def repair_detail(argv, cwd):
        seen.append(argv[-1])
        return real(argv, cwd) if argv[-1] == "scripts/build-native.sh" else (True, "")

    monkeypatch.setattr(paths, "REPO_ROOT", checkout)
    monkeypatch.setattr(start, "checkouts", lambda declared, **kwargs: [{"top": str(checkout), "for": ["careerbrew"], "duplicate_of": ""}])
    monkeypatch.setattr(start, "refresh_one", lambda top: {"status": "current", "path": top, "after": "a"})
    monkeypatch.setattr(self_update, "_clean_heads", lambda found: {str(checkout): "# branch.oid a"})
    monkeypatch.setattr(self_update, "declared_steps", lambda: [])
    monkeypatch.setattr(self_update, "primary_agent_roots", lambda: {})
    monkeypatch.setattr(self_update, "launcher_ready", lambda: True)
    monkeypatch.setattr(self_update, "repair_detail", repair_detail)
    got = self_update.run()
    assert got["ok"], got
    assert seen[:2] == ["sync", "scripts/build-native.sh"] and len(seen) == 4, "the later repairs still run"
    repair = got["repairs"][1]
    assert repair["check"] == "native program"
    assert repair["ok"] == (rust == "pinned")
    if rust == "old":
        assert "found 1.0.0" in repair["detail"]
    assert _program(checkout).exists() == (rust == "pinned")
    # A failed or stopped build is not a recent success: the next start builds again.
    assert (paths.data_root() / "work" / "update-success.json").exists() == (rust == "pinned")


def test_check_looks_at_every_file_a_crate_embeds():
    script = (REPO / "scripts" / "build-native.sh").read_text()
    listed = script.split("sources=(", 1)[1].split(")", 1)[0].split()
    embedded = set()
    for source in REPO.glob("crates/*/src/**/*.rs"):
        for found in re.findall(r'include_(?:str|bytes)!\(\s*"([^"]+)"', source.read_text()):
            target = Path(os.path.normpath(source.parent / found)).relative_to(REPO)
            if target.parts[0] != "crates":
                embedded.add(target.as_posix())
    assert embedded, "the scan finds the embedded files"
    missing = sorted(path for path in embedded if not any(path == entry or path.startswith(entry + "/") for entry in listed))
    assert not missing, f"add to sources= in scripts/build-native.sh: {missing}"
