"""The Rust PR selector and layer check use Cargo's workspace metadata."""

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

SELECTOR = Path(__file__).resolve().parents[2] / "scripts/rust-workspace.py"


@pytest.fixture
def workspace(tmp_path, monkeypatch):
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=tmp_path, text=True).strip()

    def package(name, *dependencies):
        root = tmp_path / "crates" / name
        root.mkdir(parents=True)
        (root / "input.rs").write_text(name)
        return {
            "id": name,
            "name": name,
            "manifest_path": str(root / "Cargo.toml"),
            "dependencies": [{"path": str(tmp_path / "crates" / dep)} for dep in dependencies],
        }

    packages = [package("leaf"), package("domain", "leaf"), package("app", "domain"), package("other")]
    metadata = tmp_path / "metadata.json"
    metadata.write_text(json.dumps({"workspace_root": str(tmp_path), "workspace_members": [pkg["id"] for pkg in packages], "packages": packages}))
    cargo = tmp_path / "cargo"
    cargo.write_text('#!/bin/sh\n[ "$*" = "metadata --locked --format-version 1" ] && cat metadata.json\n')
    cargo.chmod(0o755)
    monkeypatch.setenv("PATH", f"{tmp_path}{os.pathsep}{os.environ['PATH']}")
    (tmp_path / "config").mkdir()
    (tmp_path / "config/rust-layers.json").write_text(json.dumps({"layers": [["leaf", "other"], ["domain"], ["app"]]}))
    git("init", "-q")
    git("config", "user.name", "Test")
    git("config", "user.email", "test@example.com")
    git("add", "--", "crates")
    git("commit", "-qm", "base")
    return tmp_path, git, git("rev-parse", "HEAD")


def run_selector(root, *args):
    return subprocess.run([sys.executable, SELECTOR, *args], cwd=root, capture_output=True, text=True, check=False)


@pytest.mark.parametrize(
    ("changed", "expected"),
    [
        ("crates/leaf/input.rs", "app domain leaf"),
        ("crates/leaf/path with\na newline.rs", "app domain leaf"),
        ("crates/other/input.rs", "other"),
        ("crates/other-extra/input.rs", "all"),
        ("Cargo.toml", "all"),
        ("Cargo.lock", "all"),
        (".cargo/config.toml", "all"),
        ("rust-toolchain.toml", "all"),
        (".github/workflows/ci.yml", "all"),
        ("web/src/main.ts", "all"),
        ("crates/cbcli/registry/registry.json", "all"),
    ],
)
def test_affected_tree(workspace, changed, expected):
    root, git, base = workspace
    path = root / changed
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("changed")
    git("add", "--", changed)
    git("commit", "-qm", "change")
    result = run_selector(root, "affected", base)
    assert result.returncode == 0, result.stderr
    assert result.stdout.strip() == expected
    assert f"affected crates: {4 if expected == 'all' else len(expected.split())}/4" in result.stderr


def test_deleted_crate_file_and_cross_boundary_rename(workspace):
    root, git, base = workspace
    git("rm", "-q", "--", "crates/leaf/input.rs")
    git("commit", "-qm", "delete")
    assert run_selector(root, "affected", base).stdout.strip() == "app domain leaf"
    git("mv", "--", "crates/other/input.rs", "outside.rs")
    git("commit", "-qm", "rename")
    assert run_selector(root, "affected", base).stdout.strip() == "all"


def test_missing_base_uses_full_workspace(workspace):
    root, _, _ = workspace
    result = run_selector(root, "affected", "0" * 40)
    assert result.returncode == 0 and result.stdout.strip() == "all"


def test_layer_report_lists_edges_and_transitive_fanout(workspace):
    root, _, _ = workspace
    result = run_selector(root, "layers")
    assert result.returncode == 0, result.stderr
    assert "app -> domain" in result.stdout
    assert "domain -> leaf" in result.stdout
    assert "widest crate: leaf (2 reverse dependencies)" in result.stdout


@pytest.mark.parametrize(
    ("layers", "diagnostic"),
    [
        ([["app", "other"], ["domain"], ["leaf"]], "app -> domain"),
        ([["app", "domain"], ["leaf"]], "missing: other"),
        ([["app", "domain", "other"], ["leaf", "leaf"]], "duplicate: leaf"),
        ([["app", "domain", "other"], ["leaf", "unknown"]], "unknown: unknown"),
    ],
)
def test_layer_policy_rejects_invalid_edges_and_members(workspace, layers, diagnostic):
    root, _, _ = workspace
    (root / "config/rust-layers.json").write_text(json.dumps({"layers": layers}))
    result = run_selector(root, "layers")
    assert result.returncode != 0
    assert diagnostic in result.stderr
