"""Agentfiles under a symlinked parent keep their missing-file and containment meaning (#899).

macOS temp and home folders often sit behind a symlink (`/var` -> `/private/var`).
A missing Agentfile there must be skipped, an existing one must be read, and an
Agentfile that points outside its folder must still be flagged.
"""

from careerbrew.workday import workflow_check


def _plan_steps(tmp_path, agentfile):
    details: list[str] = []
    rows = workflow_check.check([{"step": "/careerbrew", "path": None}], repo=tmp_path / "repo", agentfiles=[agentfile], report={"version": 1, "commands": []}, required_agents=set(), details=details)
    return {r["check"]: r for r in rows}["plan-steps"], [d for d in details if d.startswith("unplanned Agentfile step")]


def _linked_home(tmp_path):
    real = tmp_path / "private/home"
    (real / ".config/agentbrew").mkdir(parents=True)
    (tmp_path / "repo").mkdir()
    link = tmp_path / "home"
    link.symlink_to(real, target_is_directory=True)
    return real / ".config/agentbrew", link / ".config/agentbrew/Agentfile.yaml"


def test_missing_agentfile_under_a_symlinked_parent_is_skipped(tmp_path):
    _, agentfile = _linked_home(tmp_path)
    row, details = _plan_steps(tmp_path, agentfile)
    assert row["ok"], details
    assert row["value"] == "0 missing legacy step(s)"


def test_existing_agentfile_under_a_symlinked_parent_is_read(tmp_path):
    real, agentfile = _linked_home(tmp_path)
    (real / "Agentfile.yaml").write_text("workSteps: [/careerbrew, /lost]\n")
    row, details = _plan_steps(tmp_path, agentfile)
    assert not row["ok"]
    assert details == ["unplanned Agentfile step: /lost"]


def test_agentfile_symlink_outside_its_folder_is_still_unreadable(tmp_path):
    real, agentfile = _linked_home(tmp_path)
    outside = tmp_path / "outside.yaml"
    outside.write_text("workSteps: [/careerbrew]\n")
    (real / "Agentfile.yaml").symlink_to(outside)
    row, details = _plan_steps(tmp_path, agentfile)
    assert not row["ok"]
    assert details == ["unplanned Agentfile step: unreadable Agentfile"]
