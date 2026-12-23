from __future__ import annotations

import os
import re
import shutil
import subprocess
from pathlib import Path

import pytest

FIXTURES = Path(__file__).resolve().parents[1] / "fixtures"
CANARIES = ["CANARY-PERSON-7Q", "CANARY-EMPLOYER-3X", "PROJECTZEBRA"]
# The checkout's own environment. A unit run must leave it as it found it (task unit-test-relinks-owner-venv).
OWNER_VENV_CFG = Path(__file__).resolve().parents[2] / ".venv" / "pyvenv.cfg"


def venv_change(cfg: Path, before: bytes | None) -> str | None:
    """Why `cfg` differs from its bytes at session start, or None when it is unchanged."""
    if before is None:
        return None
    if not cfg.exists():
        return f"{cfg} was removed during the unit run (fix: uv sync --locked --reinstall)"
    if cfg.read_bytes() != before:
        return f"{cfg.name} changed during the unit run: a test rebuilt the checkout's .venv (fix: uv sync --locked --reinstall)"
    return None


def pytest_sessionstart(session):
    session.config.stash[_OWNER_VENV] = OWNER_VENV_CFG.read_bytes() if OWNER_VENV_CFG.exists() else None


def pytest_sessionfinish(session, exitstatus):
    if hasattr(session.config, "workerinput"):  # an xdist worker: the controller checks once
        return
    message = venv_change(OWNER_VENV_CFG, session.config.stash.get(_OWNER_VENV, None))
    if message:
        session.config.get_terminal_writer().line(f"FAIL  {message}", red=True)
        session.exitstatus = pytest.ExitCode.TESTS_FAILED


_OWNER_VENV = pytest.StashKey[bytes | None]()

# Keys the caller's gate line or shell sets that change how a test's child process runs (#651).
# CHECK_EVALS=1 makes a scratch scripts/check.sh demand evals/run.sh; BASH_ENV and ENV run a
# startup file that can put real tools ahead of a test's PATH stubs. A test may still set them itself.
CALLER_ENV_KEYS = ("CHECK_EVALS", "BASH_ENV", "ENV")


@pytest.fixture(autouse=True, scope="session")
def _no_caller_env_keys():
    """Pytest-process scope: drop the caller's keys before any test runs and restore them at session end."""
    with pytest.MonkeyPatch.context() as mp:
        for key in CALLER_ENV_KEYS:
            mp.delenv(key, raising=False)
        yield


def mark_test_owner(root: Path) -> None:
    """Mark one synthetic home without creating its records folder."""
    root.with_name(f".{root.name}.careerbrew-test-owner").touch()


@pytest.fixture(autouse=True)
def home(tmp_path, monkeypatch):
    from careerbrew import plugins

    # Subprocess-based CLI tests must not deploy into the owner's agent configuration.
    client_home = tmp_path / ".test-client-home"
    client_home.mkdir()
    monkeypatch.setenv("HOME", str(client_home))
    bin_dir = tmp_path / ".agentbrew-test-bin"
    bin_dir.mkdir()
    helper = bin_dir / "agentbrew"
    helper.write_text('#!/bin/sh\n[ "$*" = "sync --only commands" ] || exit 2\n[ -f Agentfile.yaml ] || exit 3\n')
    helper.chmod(0o755)

    monkeypatch.setenv("PATH", str(bin_dir) + os.pathsep + os.environ.get("PATH", ""))
    monkeypatch.setattr(plugins, "_run_agentbrew", lambda folder: None)  # external deployment has its own scratch fixture
    monkeypatch.setenv("CAREERBREW_CODEX_CONFIG", str(tmp_path / "no-codex.toml"))
    root = tmp_path / "data"
    mark_test_owner(root)
    monkeypatch.setenv("CAREERBREW_HOME", str(root))
    monkeypatch.setenv("CAREERBREW_EVENTS", "off")
    monkeypatch.setenv("CAREERBREW_EXTRA_KNOWLEDGE", "0")  # only the base knowledge set: the same result with or without the optional batch files
    monkeypatch.setenv("TZ", "Etc/GMT+4")  # the zone an empty `timezone` setting falls back to: fixed UTC-4, no place name
    monkeypatch.setenv("CAREERBREW_POSTHOG_KEY", "")  # never the Keychain key: no test sends real telemetry
    monkeypatch.setenv("CAREERBREW_POSTHOG_PERSONAL_KEY", "")  # never the Keychain read key: no test reads PostHog (#365)
    monkeypatch.setenv("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9")
    monkeypatch.setenv("CAREERBREW_COMMANDS_DIR", str(tmp_path / "commands"))
    monkeypatch.setenv("CAREERBREW_LLM", "off")
    monkeypatch.setenv("CAREERBREW_CLAUDE_CONFIG", str(tmp_path / "no-claude.json"))  # never the real agent config (#312)
    monkeypatch.setenv("CAREERBREW_KEY_FILE", str(tmp_path / "key" / "backup.key"))
    monkeypatch.setenv("CAREERBREW_BACKUP_DIRS", str(tmp_path / "backups"))
    monkeypatch.setenv("CAREERBREW_PAIR_KEY_FILE", str(tmp_path / "key" / "pair.key"))
    monkeypatch.setenv("CAREERBREW_PUBLIC_CARDS", str(tmp_path / "public-cards"))
    monkeypatch.setenv("CAREERBREW_EXERCISES", str(FIXTURES / "exercises"))
    monkeypatch.setenv("XDG_STATE_HOME", str(tmp_path / "state"))  # checkup runs (issue #232): never the owner's ~/.local/state
    monkeypatch.setenv("UV_PYTHON_DOWNLOADS", "never")  # uv never installs a Python under the temp HOME, so it cannot relink a venv to one
    return root


@pytest.fixture
def job_home(home):
    """A home with a profile and three synthetic career-ops evaluation reports (tests/fixtures/career-ops)."""
    (home / "jobs").mkdir(parents=True, exist_ok=True)
    shutil.copytree(FIXTURES / "career-ops", home / "career-ops")
    (home / "profile.yaml").write_text(f"name: {CANARIES[0]}\nemployer: {CANARIES[1]}\ncurrent_level: 3\ntarget_salary: 180000\nremote_preference: remote\nskills: {{python: 4, typescript: 3, sql: 3}}\nwant_to_learn: [llm, rust]\n")
    return home


@pytest.fixture(scope="session")
def native_fixture_binary():
    """Build once per pytest worker before the function-scoped home replaces HOME."""
    root = FIXTURES.parents[1]
    subprocess.run(["cargo", "build", "--quiet", "--locked", "-p", "careerbrew-xtask", "--bin", "synthetic-fixture"], cwd=root, check=True)
    return root / os.environ.get("CARGO_TARGET_DIR", "target") / "debug" / "synthetic-fixture"


@pytest.fixture
def native_fixture_tool(home, tmp_path, native_fixture_binary):
    """Only this test's PATH sees the selected command."""

    def link(name):
        (tmp_path / ".agentbrew-test-bin" / name).symlink_to(native_fixture_binary)
        return name

    return link


@pytest.fixture
def acme_plugin(tmp_path, native_fixture_tool):
    native_fixture_tool("careerbrew-fixture-tickets")
    dest = tmp_path / "plugin-acme"
    shutil.copytree(FIXTURES / "plugin-acme", dest)
    return dest


def readme_repo() -> str:
    """The project's repository address, read from the README link, so no test holds an owner name."""
    readme = Path(__file__).resolve().parents[2] / "README.md"
    found = re.findall(r"github\.com/([\w-]+/careerbrew)", readme.read_text())
    assert found, "README.md has no github.com/<owner>/careerbrew link"
    return found[0]
