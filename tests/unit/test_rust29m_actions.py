"""rust-29m: the native web front runs `POST /api/actions/<name>` like Python's `actions.run`.

The front answers every refusal itself and runs only the actions in its `RUN` list through the
native CLI. These checks keep that list honest against the Python code, and prove that the
native cases answer with no Python at all.
"""

from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SOURCE = (ROOT / "crates" / "web" / "src" / "actions_run.rs").read_text()
FIXTURE = json.loads((ROOT / "tests" / "fixtures" / "web" / "rust25-cases.json").read_text())
ROUTES = (ROOT / "config" / "native-routes.txt").read_text().splitlines()


def run_list() -> list[str]:
    block = re.search(r"pub const RUN: &\[&str\] = &\[(.*?)\];", SOURCE, re.S)
    assert block, "RUN list not found"
    return re.findall(r'"([^"]+)"', block.group(1))


def test_each_run_action_is_native_and_needs_no_owner_ui_or_saves() -> None:
    from careerbrew import actions, cli, console, time_saved

    names = run_list()
    assert names, "an empty RUN list serves no run"
    catalog = {a["name"]: a for a in actions.catalog()}
    for name in names:
        assert f"{name} native" in ROUTES, name
        assert name in catalog and not catalog[name]["terminal_only"], name
        assert name not in time_saved.COMMAND_ACTION, f"{name}: Python's cli.run row carries `saves`"
        assert name.split(".")[0] not in console.NATIVE_HANDOFF, name
    # The handlers these actions reach never look at the web app's owner flag.
    handler = cli.cmd_config.__code__.co_names + cli.cmd_approvals_list.__code__.co_names
    for word in ("may_show_business", "_owner_ui", "OWNER_UI"):
        assert word not in handler, word


def test_yes_from_confirm_is_read_from_the_registry_python_writes() -> None:
    from careerbrew import actions

    registry = json.loads((ROOT / "crates" / "cbcli" / "registry" / "registry.json").read_text())
    assert sorted(registry["notes"]["yes_from_confirm"]) == sorted(actions.YES_FROM_CONFIRM)
    assert "yes_from_confirm" in SOURCE


def test_every_action_case_names_a_live_action_and_the_not_whole_cases_hit_an_int_field() -> None:
    # A case on a removed action only repeats `actions-run-unknown` (issue #676: two cases kept
    # posting to `jobs.list` after #553 removed it, so no case reached the whole-number check).
    registry = json.loads((ROOT / "crates" / "cbcli" / "registry" / "registry.json").read_text())
    live = {a["name"]: a for a in registry["rows"]}
    dead = []
    for case in FIXTURE["cases"]:
        if case["path"].startswith("/api/actions/") and case["id"] != "actions-run-unknown":
            name = case["path"].removeprefix("/api/actions/").split("?")[0]
            if name not in live:
                dead.append(f"{case['id']}: {name}")
    assert dead == []
    for case_id in ("actions-run-not-whole", "actions-run-float-not-whole"):
        case = next(c for c in FIXTURE["cases"] if c["id"] == case_id)
        args = {a["name"]: a for a in live[case["path"].removeprefix("/api/actions/")]["args"]}
        for field in json.loads(case["body"])["values"]:
            assert args[field]["kind"] == "int", f"{case_id}: {field} is not a whole-number field"


@pytest.fixture(scope="module")
def candidate() -> Path:
    # Module scope: the build runs before a test's own fixtures change HOME, so Cargo finds its cache.
    if shutil.which("cargo") is None:
        pytest.skip("cargo is not installed: the component checks need the Rust toolchain")
    for args in (["-p", "careerbrew-web", "--bin", "web-component"], ["-p", "careerbrew-cli", "--bin", "careerbrew-native"]):
        subprocess.run(["cargo", "build", "--locked", "--offline", *args], cwd=ROOT, check=True, capture_output=True)
    return ROOT / "target" / "debug" / "web-component"


def test_every_action_case_is_native_and_answers_without_python(candidate: Path, tmp_path: Path) -> None:
    for folder in ("data", "home", "keys", "tmp"):
        (tmp_path / folder).mkdir()
    env = {
        "HOME": str(tmp_path / "home"),
        "CAREERBREW_HOME": str(tmp_path / "data"),
        "TMPDIR": str(tmp_path / "tmp"),
        "CAREERBREW_KEY_FILE": str(tmp_path / "keys" / "backup.key"),
        "CAREERBREW_EVENTS": "off",
        "CAREERBREW_LLM": "off",
        "CAREERBREW_NOTIFY": "off",
        "CAREERBREW_POSTHOG_KEY": "",
        "CAREERBREW_NATIVE_PYTHON": "/nonexistent",
        "CAREERBREW_NOW": "2026-11-20T10:00:00+00:00",
        "TZ": "UTC",
        "LC_ALL": "C",
        "PATH": "/usr/bin:/bin",
    }
    done = subprocess.run([str(candidate), "--all"], cwd=ROOT, env=env, capture_output=True, text=True, timeout=240, check=False)
    assert done.returncode == 0, done.stderr[-2000:]
    rows = {json.loads(line)["case"]: json.loads(line) for line in done.stdout.splitlines()}
    ids = {c["id"] for c in FIXTURE["cases"] if c["path"].startswith("/api/actions/") and c["owner"] == "native"}
    assert len(ids) >= 15
    assert ids <= set(rows)
    for case in ids:
        assert rows[case]["status"] in (200, 400), case
    assert rows["actions-run-config-show"]["status"] == 200
    assert rows["actions-run-unknown"]["status"] == 400
    # With the event log on, each case leaves the rows Python leaves: the run's `cli.run` with
    # via `ui` from the native CLI, then the front's `web.act`.
    env["CAREERBREW_EVENTS"] = "on"
    for folder in ("data", "tmp"):
        shutil.rmtree(tmp_path / folder)
        (tmp_path / folder).mkdir()
    native = subprocess.run([str(candidate), "--all"], cwd=ROOT, env=env, capture_output=True, text=True, timeout=240, check=False)
    assert native.returncode == 0, native.stderr[-2000:]
    for folder in ("data", "tmp"):
        shutil.rmtree(tmp_path / folder)
        (tmp_path / folder).mkdir()
    oracle = subprocess.run([sys.executable, "-I", "-B", str(ROOT / "tests" / "oracles" / "rust25.py"), "--all"], cwd=ROOT, env=env, capture_output=True, text=True, timeout=240, check=False)
    assert oracle.returncode == 0, oracle.stderr[-2000:]
    got = {json.loads(line)["case"]: line for line in native.stdout.splitlines()}
    want = {json.loads(line)["case"]: line for line in oracle.stdout.splitlines()}
    shapes = ids | {c["id"] for c in FIXTURE["cases"] if c["owner"] == "native" and c["id"].startswith(("tasks-add-", "tasks-done-", "approvals-decide-", "teach-"))}
    assert sorted(case for case in shapes if got.get(case) != want.get(case)) == []
    events = json.loads(got["actions-run-config-show"])["events"]
    assert [e["event"] for e in events] == ["cli.run", "web.act"]
    assert events[0]["via"] == "ui"
