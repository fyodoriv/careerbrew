"""Exercise two generations of the catalog on a local synthetic main ref."""

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = Path("xtask/tests/fixtures/capture")


def test_rebuild_after_main_gains_a_successor(tmp_path):
    # Copy only the inputs the generator and parser need. The scratch repo owns every write.
    for directory in ("src", "scripts", "xtask", "crates/cbcli", "config", "docs/plans", "tests/unit"):
        shutil.copytree(ROOT / directory, tmp_path / directory, ignore=shutil.ignore_patterns("__pycache__"))
    for file in (".gitignore", ".python-version", "rust-toolchain.toml"):
        shutil.copyfile(ROOT / file, tmp_path / file)

    env = {**os.environ, "HOME": str(tmp_path), "CAREERBREW_HOME": str(tmp_path / "synthetic")}
    # Keep rustup's installed formatter available under the synthetic home.
    for key, folder in [("RUSTUP_HOME", ".rustup"), ("CARGO_HOME", ".cargo")]:
        env[key] = os.environ.get(key, str(Path.home() / folder))

    def run(*args, check=True):
        return subprocess.run(args, cwd=tmp_path, env=env, capture_output=True, text=True, check=check)

    pointer = Path("xtask/src/capture_actions.rs")
    consumer = Path("xtask/src/verify.rs")

    def save_base(message):
        run("git", "add", "-f", str(pointer), str(consumer))
        run("git", "commit", "-m", message)

    run("git", "init", "-b", "main")
    run("git", "config", "user.name", "Fixture")
    run("git", "config", "user.email", "fixture@example.com")
    save_base("initial catalog")
    run("git", "switch", "-c", "feature")
    # This consumer still points to the feature's original successor when main gets another.
    verifier = tmp_path / consumer
    original = verifier.read_text()
    changed, replacements = re.subn(r"http-reference-[a-z0-9-]+-v[0-9]+\.json", "http-reference-branch-v99.json", original)
    assert replacements == 1
    verifier.write_text(changed)
    save_base("branch catalog pointer")
    run("git", "switch", "main")
    cli = tmp_path / "src/careerbrew/cli.py"
    initial = cli.read_text()
    help_text = "create the private data folder from examples"
    assert initial.count(help_text) == 1
    script = [sys.executable, "scripts/catalog-successor.py"]

    cli.write_text(initial.replace(help_text, "synthetic main help"))
    run(*script, "first", "--base", "main")
    save_base("main gains a successor")
    files = list((tmp_path / FIXTURES).glob("*-reference-first-v*.json"))
    assert len(files) == 2
    frozen = {p: hashlib.sha256(p.read_bytes()).digest() for p in files}
    run("git", "switch", "feature")
    assert run("git", "merge", "main", check=False).returncode == 1
    assert "<<<<<<<" in verifier.read_text()
    cli.write_text(cli.read_text().replace("synthetic main help", "synthetic feature help") + "\n")
    result = run(*script, "second", "--base", "main")
    actions, http = sorted((tmp_path / FIXTURES).glob("*-reference-second-v*.json"))
    assert str(actions.relative_to(tmp_path)) in result.stdout
    assert http.name in verifier.read_text() and "<<<<<<<" not in verifier.read_text()
    assert int(actions.stem.rsplit("-v", 1)[1]) == int(files[0].stem.rsplit("-v", 1)[1]) + 1
    rows = json.loads(actions.read_text())
    assert rows[0]["help"] == "synthetic feature help"
    assert rows == json.loads((tmp_path / "crates/cbcli/registry/registry.json").read_text())["rows"]
    assert all(hashlib.sha256(p.read_bytes()).digest() == digest for p, digest in frozen.items())
    old_http = json.loads(next(p for p in files if p.name.startswith("http")).read_text())
    new_http = json.loads(http.read_text())
    assert [i for i, pair in enumerate(zip(old_http, new_http, strict=True)) if pair[0] != pair[1]] == [0, 4]
    for i in (0, 4):
        assert new_http[i]["body"]["actions"] == rows
        assert new_http[i]["headers"]["content-length"] == str(len(json.dumps(new_http[i]["body"]).encode()))
    for fixture, source in [(actions, "capture_actions.rs"), (http, "capture_http.rs")]:
        assert hashlib.sha256(fixture.read_bytes()).hexdigest() in (tmp_path / "xtask/src" / source).read_text()
    assert run(*script, "../invalid", "--base", "main", check=False).returncode != 0
