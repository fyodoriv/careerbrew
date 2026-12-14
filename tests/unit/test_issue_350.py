"""Issue #350: two Rust step pull requests made from one base merge with no conflict.

A step that adds a crate, a native CLI module and a developer script used to
append to shared lists: the workspace members in `Cargo.toml`, the crates
table in `docs/rust-migration.md`, `pub mod` and `STEPS` in
`crates/cbcli/src/steps/mod.rs`, and `SCAN_SKIP` in
`test_rust_shipped_crates.py`. Two such pull requests conflicted in either
merge order. Now each step adds only its own files, and every collector finds
them: Cargo's `crates/*` glob, the crate files in `docs/rust-crates.d/`,
`crates/cbcli/build.rs` (checked by `crates/cbcli/tests/parity.rs`) and each
script's own `# rust-tooling:` line.

The test copies the real shared files into a scratch repo, adds two synthetic
steps on two branches, and merges them in both orders. A negative control
appends to one shared list on both branches and must conflict.
"""

import shutil
import subprocess
from pathlib import Path

import pytest

from tests.unit import test_rust_shipped_crates as crates

ROOT = Path(__file__).resolve().parents[2]
# The files a step used to edit, plus the folders it now adds to.
SHARED = (
    ".gitignore",
    "Cargo.toml",
    "crates/cbcli/src/steps/mod.rs",
    "docs/rust-migration.md",
    "docs/rust-crates.d",
    "docs/plans/rust-inventory.d/README.md",
    "scripts/rust-shipped-crates.txt",
    "tests/unit/test_rust_shipped_crates.py",
)


def _git(repo: Path, *args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["git", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", *args],
        cwd=repo,
        capture_output=True,
        text=True,
        check=False,
    )


def _ok(repo: Path, *args: str) -> str:
    done = _git(repo, *args)
    assert done.returncode == 0, f"git {' '.join(args)}: {done.stderr}"
    return done.stdout


def _write(repo: Path, rel: str, text: str) -> None:
    path = repo / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def add_step(repo: Path, name: str) -> None:
    """Everything a step that adds a crate, a native module and a script writes."""
    _write(repo, f"crates/{name}/Cargo.toml", f'[package]\nname = "careerbrew-{name}"\nversion = "0.1.0"\n')
    _write(repo, f"crates/{name}/src/lib.rs", "//! A synthetic step crate.\n")
    _write(
        repo,
        f"docs/rust-crates.d/{name}.md",
        f"# `crates/{name}/`\n\n- **Package**: `careerbrew-{name}`\n- **What it is**: the synthetic {name} component\n- **Production use**: none: component parity only\n",
    )
    _write(
        repo,
        f"crates/cbcli/src/steps/{name}.rs",
        f'pub const COMMANDS: &[&str] = &["{name}.run"];\n\npub const STEP: super::Step = super::Step {{\n    id: "{name}",\n    commands: COMMANDS,\n    run,\n}};\n',
    )
    _write(repo, f"crates/cbcli/tests/step_{name}.rs", f'// "{name}.run"\n')
    _write(repo, f"docs/plans/rust-inventory.d/{name}.csv", f"crates/{name}/src/lib.rs,port,{name},synthetic\n")
    _write(
        repo,
        f"scripts/{name}-tool.sh",
        "#!/usr/bin/env bash\n# rust-tooling: builds Rust on purpose.\ncargo build\n",
    )


def _base(tmp_path: Path) -> Path:
    repo = tmp_path / "repo"
    for rel in SHARED:
        src, dst = ROOT / rel, repo / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        (shutil.copytree if src.is_dir() else shutil.copy2)(src, dst)
    _ok(repo, "init", "-q", "-b", "main")
    _ok(repo, "config", "user.name", "test")
    _ok(repo, "config", "user.email", "test@example.com")
    _ok(repo, "add", "-A")
    _ok(repo, "commit", "-qm", "base")
    return repo


def _branch(repo: Path, branch: str, change) -> None:
    _ok(repo, "switch", "-q", "-c", branch, "main")
    change()
    # The root .gitignore is an allowlist: a step stages its own new files by
    # name with -f instead of adding allowlist lines.
    _ok(repo, "add", "-A", "-f")
    _ok(repo, "commit", "-qm", branch)
    _ok(repo, "switch", "-q", "main")


def _conflicts(repo: Path, first: str, second: str) -> list[str]:
    """Merge `first` then `second` into a fresh copy of main; the conflicted paths."""
    work = f"try-{first}-{second}"
    _ok(repo, "switch", "-q", "-c", work, "main")
    try:
        _ok(repo, "merge", "-q", "--no-edit", first)
        if _git(repo, "merge", "-q", "--no-edit", second).returncode == 0:
            return []
        return _ok(repo, "diff", "--name-only", "--diff-filter=U").split()
    finally:
        _git(repo, "merge", "--abort")
        _ok(repo, "switch", "-q", "main")


@pytest.mark.parametrize("order", [("step-a", "step-b"), ("step-b", "step-a")])
def test_two_step_branches_from_one_base_merge_with_no_conflict(tmp_path, order):
    repo = _base(tmp_path)
    _branch(repo, "step-a", lambda: add_step(repo, "syna"))
    _branch(repo, "step-b", lambda: add_step(repo, "synb"))
    assert _conflicts(repo, *order) == []


def test_a_step_adds_files_and_edits_none(tmp_path):
    repo = _base(tmp_path)
    _branch(repo, "step-a", lambda: add_step(repo, "syna"))
    status = _ok(repo, "diff", "--name-status", "main", "step-a").splitlines()
    assert status and all(line.startswith("A\t") for line in status), status


def test_every_collector_finds_a_new_step(tmp_path):
    repo = _base(tmp_path)
    add_step(repo, "syna")
    assert "crates/syna" in crates.members(repo)
    assert crates.production_use(crates.crate_files(repo))["crates/syna"].startswith("none")
    script = "scripts/syna-tool.sh"
    assert crates.skipped(script, (repo / script).read_text())


def test_two_steps_that_append_to_one_shared_list_conflict(tmp_path):
    """Negative control: the old layout conflicts, so the merge check can see one."""
    repo = _base(tmp_path)
    mod = "crates/cbcli/src/steps/mod.rs"

    def append(name: str):
        return lambda: (repo / mod).write_text((repo / mod).read_text() + f"pub mod {name};\n")

    _branch(repo, "step-a", append("syna"))
    _branch(repo, "step-b", append("synb"))
    assert _conflicts(repo, "step-a", "step-b") == [mod]
    assert _conflicts(repo, "step-b", "step-a") == [mod]
