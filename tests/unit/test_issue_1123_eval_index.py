"""#1123: the clean privacy eval scans its own synthetic checkout."""

import importlib.util
import os
import shutil
import subprocess
from pathlib import Path

import pytest

from careerbrew import paths


def _runner():
    path = Path(__file__).resolve().parents[2] / "evals" / "run.py"
    spec = importlib.util.spec_from_file_location("synthetic_eval_runner", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.mark.parametrize("refresh_fixture", [False, True], ids=["parent-index", "fixture-index"])
def test_clean_privacy_eval_isolates_git_index(tmp_path, monkeypatch, capsys, refresh_fixture):
    from careerbrew import privacy

    runner = _runner()
    skill = "careerbrew-privacy-guard"
    cases = [case for case in runner.load_cases() if case["skill"] == skill]
    parent = tmp_path / "parent"
    parent.mkdir()
    source = paths.REPO_ROOT / "skills" / skill
    shutil.copytree(source, parent / "skills" / skill)
    git_env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    subprocess.run(["git", "-C", str(parent), "init", "-q", "--template="], env=git_env, check=True)
    (parent / "clean.txt").write_text("Example document.\n")
    subprocess.run(["git", "-C", str(parent), "add", "-f", "clean.txt"], env=git_env, check=True)
    monkeypatch.setattr(paths, "REPO_ROOT", parent)
    monkeypatch.setattr(runner, "load_cases", lambda: cases)
    monkeypatch.setenv("EVALS_LABELS", str(tmp_path / "labels.jsonl"))
    monkeypatch.setenv("EVALS_LLM", "0")
    monkeypatch.setenv("GIT_DIR", str(parent / ".git"))
    monkeypatch.setenv("GIT_INDEX_FILE", str(parent / ".git" / "index"))
    original_git = privacy._git
    scanned = []

    def refresh_after_first_index_read(repo, *args):
        if not scanned and args == privacy._STAGED_DIFF:
            scanned.append(repo)
            target = repo if refresh_fixture else parent
            subprocess.run(["git", "-C", str(target), "update-index", "--force-write-index"], env=git_env, check=True)
        return original_git(repo, *args)

    monkeypatch.setattr(privacy, "_git", refresh_after_first_index_read)
    status = runner.run_all()
    output = capsys.readouterr().out
    assert status == int(refresh_fixture), output
    assert ("scan-incomplete" in output) == refresh_fixture
    assert len(scanned) == 1 and scanned[0] != parent and not scanned[0].exists()
    assert os.environ["GIT_INDEX_FILE"] == str(parent / ".git" / "index")
