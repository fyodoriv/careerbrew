"""Run the real successor command across two synthetic catalog branches."""

import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = Path("xtask/tests/fixtures/capture")
CHAIN = FIXTURES / "catalog-chain.in"
SCRIPT = Path("scripts/catalog-successor.py")
REGISTRY = Path("crates/cbcli/registry/registry.json")


def run(root, *command, check=True):
    env = {**os.environ, "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull}
    return subprocess.run(command, cwd=root, env=env, capture_output=True, text=True, check=check, timeout=120)


def update_row(root, index, help_text):
    path = root / REGISTRY
    registry = json.loads(path.read_bytes())
    registry["rows"][index]["help"] = help_text
    path.write_text(json.dumps(registry, indent=2) + "\n")


def pair(root, name):
    return [root / FIXTURES / f"{kind}-reference-{name}.json" for kind in ("actions", "http")]


def current_revision():
    return (ROOT / CHAIN).read_text().split('"')[1]


def assert_http_delta(before, after, actions):
    expected = json.loads(before.read_bytes())
    for i in (0, 4):
        expected[i]["body"]["actions"] = actions
        expected[i]["headers"]["content-length"] = str(len(json.dumps(expected[i]["body"]).encode()))
    assert json.loads(after.read_bytes()) == expected


def test_the_live_catalog_equals_the_latest_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    latest, _ = pair(ROOT, current_revision())
    assert json.loads(json.dumps(actions.catalog())) == json.loads(latest.read_bytes())


def test_parallel_catalog_merge(tmp_path):
    root = tmp_path / "checkout"
    root.mkdir()
    run(root, "git", "init", "-b", "main")
    run(root, "git", "config", "user.name", "Fixture")
    run(root, "git", "config", "user.email", "fixture@example.invalid")
    # An editable install finds each checkout's registry through its copied Python source.
    shutil.copytree(ROOT / "src/careerbrew", root / "src/careerbrew", ignore=shutil.ignore_patterns("__pycache__"))
    current = current_revision()
    for path in (SCRIPT, CHAIN, REGISTRY, *pair(Path(), current)):
        (root / path).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / path, root / path)
    update_row(root, 0, json.loads((root / REGISTRY).read_bytes())["rows"][0]["help"])
    run(root, "git", "add", ".")
    run(root, "git", "commit", "-m", "base catalog")
    initial_chain = (root / CHAIN).read_bytes()
    refused = run(root, sys.executable, str(SCRIPT), "../escape", check=False)
    assert refused.returncode and (root / CHAIN).read_bytes() == initial_chain
    frozen = [path.read_bytes() for path in pair(root, current)]
    run(root, "git", "switch", "-c", "feature")
    update_row(root, 0, "synthetic feature action")
    run(root, sys.executable, str(SCRIPT), "feature")
    run(root, "git", "add", ".")
    run(root, "git", "commit", "-m", "feature catalog")
    run(root, "git", "switch", "main")
    update_row(root, -1, "synthetic main action")
    run(root, sys.executable, str(SCRIPT), "upstream")
    run(root, "git", "add", ".")
    run(root, "git", "commit", "-m", "main catalog")
    upstream = [path.read_bytes() for path in pair(root, "upstream")]
    run(root, "git", "switch", "feature")
    started = time.monotonic()
    assert run(root, "git", "merge", "--no-commit", "main", check=False).returncode == 1
    assert run(root, "git", "diff", "--name-only", "--diff-filter=U").stdout.splitlines() == [str(CHAIN)]
    # An edited feature pair must survive a refusal.
    branch_file = pair(root, "feature")[0]
    saved = branch_file.read_bytes()
    branch_file.write_bytes(b"pending synthetic edit")
    assert run(root, sys.executable, str(SCRIPT), "--rebase", check=False).returncode
    assert branch_file.read_bytes() == b"pending synthetic edit"
    branch_file.write_bytes(saved)
    result = run(root, sys.executable, str(SCRIPT), "--rebase")
    assert time.monotonic() - started < 120
    assert "predecessor upstream" in result.stdout
    assert not run(root, "git", "diff", "--name-only", "--diff-filter=U").stdout
    assert not run(root, "git", "diff", "--name-only").stdout
    new_actions, new_http = pair(root, "feature")
    rows = json.loads(new_actions.read_bytes())
    assert rows[0]["help"] == "synthetic feature action"
    assert rows[-1]["help"] == "synthetic main action"
    assert rows == json.loads((root / REGISTRY).read_bytes())["rows"]
    assert_http_delta(pair(root, "upstream")[1], new_http, rows)
    assert [path.read_bytes() for path in pair(root, current)] == frozen
    assert [path.read_bytes() for path in pair(root, "upstream")] == upstream
    entry = (root / CHAIN).read_text().splitlines()[1]
    for path in (new_actions, new_http):
        assert hashlib.sha256(path.read_bytes()).hexdigest() in entry
    assert entry.endswith(f", {len(rows)}, {len(list((root / 'src/careerbrew').rglob('*.py')))}),")
