"""One task source: careerbrew's tasks are GitHub issues (label `tasks.md`), never a TASKS.md.

Parallel agent sessions kept conflicting on TASKS.md, so the repo declares one backend.
"""

import re
import subprocess
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]


def test_agentfile_declares_github_issues_for_this_repo():
    agentfile = yaml.safe_load((ROOT / "Agentfile.yaml").read_text(encoding="utf-8"))
    assert agentfile["task_backend"] == "github-issues"
    assert str(agentfile["repo"]).endswith("/careerbrew")


def test_the_repo_has_no_task_file():
    assert not (ROOT / "TASKS.md").exists(), "tasks live in GitHub issues; move each one to an issue"
    assert "!/TASKS.md" not in (ROOT / ".gitignore").read_text(encoding="utf-8")


def _guard(tmp_path: Path) -> Path:
    """scripts/check.sh's no_task_file function (the `tasks` gate step), as a script of its own."""
    text = (ROOT / "scripts" / "check.sh").read_text(encoding="utf-8")
    assert "\nstep tasks no_task_file\n" in text
    body = re.search(r"(?ms)^no_task_file\(\) \{\n.*?^\}\n", text)
    assert body, "no_task_file() not found in scripts/check.sh"
    script = tmp_path / "guard.sh"
    script.write_text(body.group(0) + "no_task_file\n", encoding="utf-8")
    return script


def test_the_tasks_gate_step_fails_when_a_task_file_comes_back(tmp_path):
    script = _guard(tmp_path)
    repo = tmp_path / "repo"
    repo.mkdir()
    assert subprocess.run(["bash", str(script)], cwd=repo, capture_output=True, text=True, check=False).returncode == 0
    (repo / "TASKS.md").write_text("# Tasks\n", encoding="utf-8")
    r = subprocess.run(["bash", str(script)], cwd=repo, capture_output=True, text=True, check=False)
    assert r.returncode == 1
    assert "tasks live in GitHub issues (label tasks.md)" in r.stdout


def test_agents_md_names_the_issue_commands():
    text = (ROOT / "AGENTS.md").read_text(encoding="utf-8")
    for needle in [
        "gh issue list --label tasks.md --state open",
        "--label tasks.md --label priority/P2",
        "gh issue edit <N> --add-assignee @me",
        "`Closes #<N>`",
    ]:
        assert needle in text, needle
