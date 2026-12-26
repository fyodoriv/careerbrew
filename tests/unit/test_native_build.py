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


def _sources() -> list[str]:
    script = (REPO / "scripts" / "build-native.sh").read_text()
    return script.split("sources=(", 1)[1].split(")", 1)[0].split()


@pytest.fixture
def checkout(tmp_path, monkeypatch):
    root, tools = tmp_path / "checkout", tmp_path / "tools"
    (root / "scripts").mkdir(parents=True)
    (root / "crates" / "cbcli").mkdir(parents=True)
    tools.mkdir()
    for name in ("build-native.sh", "input-key.sh", "rust-readiness.sh", "rust-shipped-crates.txt", "install.sh", "telemetry-install.sh", "native-program.sh"):
        shutil.copy2(REPO / "scripts" / name, root / "scripts" / name)
    shutil.copy2(REPO / "rust-toolchain.toml", root / "rust-toolchain.toml")
    for name in _sources():
        if (REPO / name).is_dir():
            (root / name).mkdir(parents=True, exist_ok=True)
        elif not (root / name).exists():  # keep the copied rust-toolchain.toml
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text("")
    (root / "crates" / "cbcli" / "Cargo.toml").write_text("")
    (root / "crates" / "cbcli" / "src").mkdir()
    (root / "crates" / "cbcli" / "src" / "lib.rs").write_text("")
    subprocess.run(["git", "init", "-q"], cwd=root, check=True)
    _tool(tools / "rustc", f'case "$1" in -Vv|-vV) echo "release: {PIN}"; echo "host: fixture-host" ;; *) echo "rustc {PIN} (fixture)" ;; esac')
    # The output goes under the --target folder, as cargo does it. Marker files next to the checkout
    # make the build fail, produce nothing, or change the source while it runs.
    _tool(
        tools / "cargo",
        f'case "$1" in --version) echo "cargo {PIN} (fixture)" ;;\n'
        f'fetch) echo "$*" >>"{tmp_path}/fetches"; [ ! -f "{tmp_path}/no-network" ] || exit 101 ;; build)\n'
        f'  echo build >>"{tmp_path}/builds"\n'
        f'  [ ! -f "{tmp_path}/break-build" ] || exit 101\n'
        f'  [ ! -f "{tmp_path}/no-output" ] || exit 0\n'
        f'  [ ! -f "{tmp_path}/pull-during-build" ] || echo pulled >>"{root}/Cargo.lock"\n'
        '  while [ "$1" != --target ]; do shift; done\n'
        '  mkdir -p "$CARGO_TARGET_DIR/$2/release"\n'
        "  printf '#!/bin/sh\\necho built\\n' >\"$CARGO_TARGET_DIR/$2/release/careerbrew-native\"\n"
        '  chmod +x "$CARGO_TARGET_DIR/$2/release/careerbrew-native" ;; esac',
    )
    _tool(tools / "uv", "exit 0")  # a machine with Python: a program that is not current goes aside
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


def _pull(root: Path) -> None:
    with (root / "Cargo.lock").open("a") as lock:
        lock.write("changed\n")


def _builds(root: Path) -> int:
    log = root.parent / "builds"
    return len(log.read_text().splitlines()) if log.exists() else 0


def _check(root: Path) -> int:
    return _run(root, "scripts/build-native.sh", "--check").returncode


def _old_rust(root: Path) -> None:
    _tool(root.parent / "tools" / "rustc", 'case "$1" in -Vv) echo "release: 1.0.0" ;; *) echo "rustc 1.0.0 (fixture)" ;; esac')


def test_build_puts_a_whole_program_in_place_and_leaves_a_current_one_alone(checkout):
    assert _check(checkout) == 1, "no program yet"
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    program = _program(checkout)
    made = checkout / "target" / "native-build" / "fixture-host" / "release" / "careerbrew-native"
    inode = program.stat().st_ino
    assert inode != made.stat().st_ino, "a copy put in place by rename, never the file cargo writes"
    assert not list(program.parent.glob(".careerbrew-native.*")), "no temporary file left"
    assert _check(checkout) == 0
    os.utime(checkout / "Cargo.lock", (4_000_000_000, 4_000_000_000))  # a new time, the same content
    _old_rust(checkout)  # a machine with no usable cargo keeps a current program
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    assert _builds(checkout) == 1 and program.stat().st_ino == inode, "cargo not called, file not replaced"


def test_the_libraries_of_the_doctor_checks_are_downloaded_and_tried_again(checkout):
    """Issue #1868: the doctor runs careerbrew-xtask offline, so its libraries must be here already."""
    fetches, no_network = checkout.parent / "fetches", checkout.parent / "no-network"
    no_network.write_text("")
    first = _run(checkout, "scripts/build-native.sh")
    assert first.returncode == 0 and _check(checkout) == 0, "a failed download never costs the program"
    assert "run: cargo fetch --locked" in first.stdout
    no_network.unlink()
    for _ in range(2):  # the program is current: the first run repairs the gap, the second has nothing to do
        again = _run(checkout, "scripts/build-native.sh")
        assert again.returncode == 0 and "cargo fetch" not in again.stdout
    assert fetches.read_text() == "fetch --locked\n" * 2 and _builds(checkout) == 1
    _pull(checkout)
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    assert fetches.read_text() == "fetch --locked\n" * 3, "a new Cargo.lock is downloaded again"


def test_a_changed_file_with_an_old_time_is_old_and_compiled_again(checkout):
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    root_file = checkout / "crates" / "cbcli" / "src" / "lib.rs"
    os.utime(root_file, (1, 1))
    _pull(checkout)
    os.utime(checkout / "Cargo.lock", (1, 1))
    assert _check(checkout) == 1
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    assert root_file.stat().st_mtime > 1, "the crate root has a new time, so cargo compiles the crate"
    assert _check(checkout) == 0 and _builds(checkout) == 2


@pytest.mark.parametrize("gone", ["Cargo.lock", "target/release/careerbrew-native.key"])
def test_a_missing_input_or_key_means_old(checkout, gone):
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    (checkout / gone).unlink()
    assert _check(checkout) == 1


def test_a_source_that_changes_during_the_build_is_not_published(checkout):
    (checkout.parent / "pull-during-build").write_text("")
    done = _run(checkout, "scripts/build-native.sh")
    assert done.returncode == 1 and "changed during the build" in done.stdout
    assert not _program(checkout).exists()


def test_a_build_target_setting_cannot_move_the_program(checkout, monkeypatch):
    monkeypatch.setenv("CARGO_BUILD_TARGET", "some-other-target")
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    assert _program(checkout).exists() and _check(checkout) == 0


def test_a_build_that_leaves_no_program_is_not_a_success(checkout):
    (checkout.parent / "no-output").write_text("")
    done = _run(checkout, "scripts/build-native.sh")
    assert done.returncode == 1 and "no program that runs" in done.stdout
    assert not Path(f"{_program(checkout)}.key").exists()


def test_a_failed_copy_leaves_no_partial_file(checkout):
    _tool(
        checkout.parent / "tools" / "cp",
        'case "$2" in */.careerbrew-native.*) printf half >"$2"; exit 1 ;; esac\nexec /bin/cp "$@"',
    )
    done = _run(checkout, "scripts/build-native.sh")
    assert done.returncode == 1
    assert not list(_program(checkout).parent.glob(".careerbrew-native.*"))
    assert not _program(checkout).exists()


@pytest.mark.skipif(os.geteuid() == 0, reason="root can write a read-only folder")
def test_a_read_only_folder_is_reported_with_its_fix(checkout):
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    _pull(checkout)
    folder = _program(checkout).parent
    folder.chmod(0o500)
    try:
        done = _run(checkout, "scripts/build-native.sh")
    finally:
        folder.chmod(0o755)
    assert done.returncode == 1 and "chmod u+w target/release" in done.stdout
    assert done.stderr, "the real error is printed too"


def test_a_failed_build_never_leaves_an_old_program_in_use(checkout):
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    (checkout.parent / "break-build").write_text("")
    _pull(checkout)
    done = _run(checkout, "scripts/build-native.sh")
    assert done.returncode == 1 and "Python answers" in done.stdout
    assert not _program(checkout).exists()
    (checkout.parent / "break-build").unlink()
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    assert not Path(f"{_program(checkout)}.old").exists()


def test_the_guides_give_the_same_time_limit():
    for path in ("skills/careerbrew-work-day/tracks.md", "skills/careerbrew-work-day/SKILL.md", "docs/corporate-machine.md"):
        text = (REPO / path).read_text()
        assert "up to 30 minutes" in text, path
        assert "10 minutes" not in text, path


def test_the_wrong_rust_is_one_line_with_both_versions_and_its_own_exit(checkout):
    assert _run(checkout, "scripts/build-native.sh").returncode == 0
    _old_rust(checkout)
    _pull(checkout)
    done = _run(checkout, "scripts/build-native.sh")
    assert done.returncode == 3
    [line] = done.stdout.splitlines()
    assert f"pins Rust {PIN}, found 1.0.0" in line and "scripts/build-native.sh" in line
    assert not _program(checkout).exists()


@pytest.mark.parametrize("rust", ["pinned", "old"])
def test_install_builds_the_program_or_says_what_is_missing(checkout, monkeypatch, rust):
    tools = checkout.parent / "tools"
    for name in ("uv", "careerbrew-stub"):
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
    _pull(checkout)  # what a pull leaves behind
    if rust == "old":
        _old_rust(checkout)
    real = self_update.repair_detail
    seen = []

    def repair_detail(argv, cwd):
        seen.append(argv[-1])
        return real(argv, cwd) if argv[-1] == "scripts/native-program.sh" else (True, "")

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
    assert seen[:2] == ["sync", "scripts/native-program.sh"] and len(seen) == 4, "the later repairs still run"
    repair = got["repairs"][1]
    assert repair["check"] == "native program"
    assert repair["ok"] == (rust == "pinned")
    if rust == "old":
        assert "found 1.0.0" in repair["detail"]
    assert _program(checkout).exists() == (rust == "pinned")
    # A failed or stopped build is not a recent success: the next start builds again.
    assert (paths.data_root() / "work" / "update-success.json").exists() == (rust == "pinned")


def test_check_looks_at_every_file_a_crate_embeds():
    listed = _sources()
    assert all((REPO / entry).exists() for entry in listed), "a missing input makes every program old"
    embedded = set()
    for source in REPO.glob("crates/*/src/**/*.rs"):
        for found in re.findall(r'include_(?:str|bytes)!\(\s*"([^"]+)"', source.read_text()):
            target = Path(os.path.normpath(source.parent / found)).relative_to(REPO)
            if target.parts[0] != "crates":
                embedded.add(target.as_posix())
    assert embedded, "the scan finds the embedded files"
    missing = sorted(path for path in embedded if not any(path == entry or path.startswith(entry + "/") for entry in listed))
    assert not missing, f"add to sources= in scripts/build-native.sh: {missing}"
