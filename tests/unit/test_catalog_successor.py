"""Exercise two generations of the catalog on a local synthetic main ref."""

import hashlib
import json
import os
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

    consumer = Path("xtask/src/verify.rs")

    run("git", "init", "-b", "main")
    run("git", "config", "user.name", "Fixture")
    run("git", "config", "user.email", "fixture@example.com")
    run("git", "add", ".")
    run("git", "commit", "-m", "initial catalog")
    cli = tmp_path / "src/careerbrew/cli.py"
    initial = cli.read_text()
    help_text = "create the private data folder from examples"
    script = [sys.executable, "scripts/catalog-successor.py"]
    manifest = tmp_path / "docs/plans/2026-11-04-rust-activation-manifest.tsv"
    main_node = "node\tcli.main\trust-26\tsrc/careerbrew/cli.py\t"

    def anchor():
        return int(next(line.removeprefix(main_node) for line in manifest.read_text().splitlines() if line.startswith(main_node)))

    original_anchor = anchor()

    def add_action(source, topic, before):
        assert source.count(before) == 1
        return source.replace(before, f'    add(sub, "{topic}", cmd_init, "synthetic action")\n' + before)

    feature = add_action(initial, "fixture-feature", '    tl = sub.add_parser("telemetry"')
    main = add_action(initial, "fixture-main", '    mt = sub.add_parser("metrics"')
    run("git", "switch", "-c", "feature")
    cli.write_text(feature.replace(help_text, "synthetic feature help"))
    run(*script, "branch", "--base", "main")
    run("git", "add", ".")
    run("git", "commit", "-m", "feature gains an action")
    run("git", "switch", "main")
    cli.write_text(main.replace(help_text, "synthetic main help"))
    run(*script, "first", "--base", "main")
    run("git", "add", ".")
    run("git", "commit", "-m", "main gains an action")
    files = list((tmp_path / FIXTURES).glob("*-reference-first-v*.json"))
    assert len(files) == 2
    frozen = {p: hashlib.sha256(p.read_bytes()).digest() for p in files}
    run("git", "switch", "feature")
    assert run("git", "merge", "main", check=False).returncode == 1
    verifier = tmp_path / consumer
    assert "<<<<<<<" in verifier.read_text() and "<<<<<<<" in cli.read_text()
    cli.write_text(add_action(main, "fixture-feature", '    tl = sub.add_parser("telemetry"').replace(help_text, "synthetic feature help"))
    run("git", "add", "src/careerbrew/cli.py")
    result = run(*script, "combined", "--base", "main")
    actions, http = sorted((tmp_path / FIXTURES).glob("*-reference-combined-v*.json"))
    assert str(actions.relative_to(tmp_path)) in result.stdout
    assert http.name in verifier.read_text() and "<<<<<<<" not in verifier.read_text()
    assert int(actions.stem.rsplit("-v", 1)[1]) == int(files[0].stem.rsplit("-v", 1)[1]) + 1
    rows = json.loads(actions.read_text())
    names = [row["name"] for row in rows]
    routes = (tmp_path / "config/native-routes.txt").read_text().splitlines()
    for name in ("fixture-main", "fixture-feature"):
        assert names.count(name) == 1 and routes.count(f"{name} python") == 1
    previous = json.loads(next(p for p in files if p.name.startswith("actions")).read_text())
    assert len(rows) == len(previous) + 1
    assert f"rows.as_array().unwrap().len(), {len(rows)});" in (tmp_path / "crates/cbcli/tests/cli.rs").read_text()
    assert anchor() == original_anchor + 2
    assert cli.read_text().splitlines()[anchor() - 1].startswith("def main(")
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
