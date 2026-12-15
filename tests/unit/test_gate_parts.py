"""The hosted gate runs in parallel parts (docs/ci.md, "Parallel parts").

`CHECK_STEPS` makes scripts/check.sh run only the steps it names, and
`E2E_SHARD=i/n` makes scripts/e2e.sh run one share of the story files.
These tests prove that the parts of the workflow together run every gate step
and every story file exactly once, so a split can never drop a check.
"""

import os
import re
import shutil
import subprocess
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = ROOT / ".github/workflows/ci.yml"
CHECK = ROOT / "scripts/check.sh"


def _gate_steps() -> list[str]:
    """Every step name in scripts/check.sh, in order, once each."""
    names: list[str] = []
    for name in re.findall(r"(?<![\w#-])step ([a-z0-9-]+) ", "\n".join(line.split("#")[0] for line in CHECK.read_text().splitlines())):
        if name not in names:
            names.append(name)
    return names


def _parts(os_name: str) -> list[dict]:
    return yaml.safe_load(WORKFLOW.read_text())["jobs"][os_name]["strategy"]["matrix"]["part"]


def test_pr_jobs_use_linux_only_and_cancel_superseded_runs():
    for path in WORKFLOW.parent.glob("*.y*ml"):
        workflow = yaml.safe_load(path.read_text())
        triggers = workflow[True]  # PyYAML reads the Actions key "on" as True.
        if "pull_request" not in triggers:
            continue
        assert triggers["pull_request"] == {"branches": ["main"]}
        assert triggers["push"]["branches"] == ["main"]
        assert workflow["concurrency"]["cancel-in-progress"] is True
        assert "github.event.pull_request.number" in workflow["concurrency"]["group"]
        for job in workflow["jobs"].values():
            runner = job.get("runs-on")
            if "uses" in job:
                called = yaml.safe_load((ROOT / job["uses"]).read_text())["jobs"]
                if job["uses"] == "./.github/workflows/public-readiness.yml":
                    assert list(called) == ["public-readiness"]
                    runner = called["public-readiness"]["runs-on"]
                else:
                    assert job["uses"] == "./.github/workflows/gate-part.yml"
                    assert list(called) == ["part"]
                    assert called["part"]["runs-on"] == "${{ inputs.os }}" and "strategy" not in called["part"]
                    runner = job["with"]["os"]
            if runner != "ubuntu-24.04":
                assert runner == "macos-15"
                assert job.get("if") == "github.event_name != 'pull_request'"


def test_macos_splits_rust_tests_by_package():
    parts = _parts("macos")
    assert sorted(part.get("rust_group", "") for part in parts if "rust-test" in part["steps"].split()) == ["cli", "workspace-except-cli"]
    jobs = yaml.safe_load(WORKFLOW.read_text())["jobs"]
    assert jobs["macos"]["with"]["rust_group"] == "${{ matrix.part.rust_group || '' }}"
    reusable = yaml.safe_load((WORKFLOW.parent / "gate-part.yml").read_text())
    gate = next(step for step in reusable["jobs"]["part"]["steps"] if step.get("run") == "scripts/check.sh")
    assert gate["env"]["RUST_TEST_GROUP"] == "${{ inputs.rust_group }}"


def test_both_oses_run_their_parts_through_the_one_part_workflow():
    jobs = yaml.safe_load(WORKFLOW.read_text())["jobs"]
    assert [jobs[os]["with"]["os"] for os in ("linux", "macos")] == ["ubuntu-24.04", "macos-15"]
    assert {jobs[os]["uses"] for os in ("linux", "macos")} == {"./.github/workflows/gate-part.yml"}


@pytest.mark.parametrize("os_name", ["linux", "macos"])
def test_the_parts_run_every_gate_step_exactly_once(os_name):
    steps = _gate_steps()
    # The JavaScript-only steps (a root package.json) never run here; evals run only with CHECK_EVALS=1.
    expected = [s for s in steps if s != "evals"]
    seen: list[str] = []
    parts = _parts(os_name)
    groups = [part.get("rust_group") for part in parts if "rust-test" in part["steps"].split()]
    assert groups == (["workspace-rest", "new-user", "xtask"] if os_name == "linux" else ["workspace-except-cli", "cli"])
    for part in parts:
        names = part["steps"].split()
        if "e2e" in names:
            assert names == ["e2e"], "an e2e part runs only e2e, or its other steps would run once per shard"
            continue  # e2e runs in every e2e shard; the shards split its story files
        if part.get("rust_group") in {"new-user", "xtask", "cli"}:
            names.remove("rust-test")
        seen += names
    seen += ["e2e"]
    assert sorted(seen) == sorted(set(seen)), "a step runs in two parts"
    assert set(seen) == set(expected), {"missing": set(expected) - set(seen), "extra": set(seen) - set(expected)}


@pytest.mark.parametrize("os_name", ["linux", "macos"])
def test_the_e2e_parts_name_every_shard_once(os_name):
    shards = [p["shard"] for p in _parts(os_name) if "e2e" in p["steps"].split()]
    total = {s.split("/")[1] for s in shards}
    assert len(total) == 1, shards
    n = int(total.pop())
    assert sorted(shards) == [f"{i}/{n}" for i in range(1, n + 1)]


def test_each_os_has_one_required_check_name_that_waits_for_all_its_parts(tmp_path):
    jobs = yaml.safe_load(WORKFLOW.read_text())["jobs"]
    linux, macos = jobs["gate-linux"], jobs["gate-macos"]
    assert linux["name"] == "local-gate" and linux["needs"] == ["readiness", "linux"]
    assert "needs.readiness.outputs.docs_only == 'false'" in jobs["linux"]["if"]
    assert macos["name"] == "gate (macos-15)" and macos["needs"] == "macos"
    assert "github.event_name != 'pull_request'" in macos["if"]
    for job in (linux, macos):
        assert "!cancelled()" in job["if"]
        assert "= success ]" in job["steps"][-1]["run"]
    readiness = yaml.safe_load((ROOT / jobs["readiness"]["uses"]).read_text())["jobs"]["public-readiness"]
    paths = next(step["run"] for step in readiness["steps"] if step.get("id") == "paths")
    subprocess.run(["git", "init", "-q"], cwd=tmp_path, check=True)
    base = subprocess.check_output(["git", "mktree"], cwd=tmp_path, input=b"").decode().strip()
    output = tmp_path / "output"
    env = dict(os.environ, BASE=base, GITHUB_OUTPUT=str(output), RUNNER_TEMP=str(tmp_path))
    for filename, expected in [("README.md", "true"), ("docs/nested/guide.md", "true"), ("code\nREADME.md", "false")]:
        file = tmp_path / filename
        file.parent.mkdir(parents=True, exist_ok=True)
        file.touch()
        subprocess.run(["git", "add", filename], cwd=tmp_path, check=True)
        subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-qm", "fixture"], cwd=tmp_path, check=True)
        subprocess.run(["bash", "-ec", paths], cwd=tmp_path, env=env, check=True)
        assert output.read_text().splitlines()[-1] == f"docs_only={expected}"
    script = linux["steps"][-1]["run"]
    for ready in ("success", "failure", "skipped"):
        for docs in ("true", "false", ""):
            for result in ("success", "skipped", "failure", "cancelled"):
                env = dict(os.environ, EVENT="pull_request", READY=ready, DOCS=docs, RESULT=result)
                passed = subprocess.run(["bash", "-ec", script], env=env).returncode == 0
                assert passed == (ready == "success" and (docs, result) in {("true", "skipped"), ("false", "success")})


# ---- CHECK_STEPS in a tiny repo with stub step scripts ----


def _check_repo(tmp_path: Path) -> Path:
    root = tmp_path / "repo"
    (root / "scripts").mkdir(parents=True)
    shutil.copy(CHECK, root / "scripts/check.sh")
    (root / "scripts/check-docs.sh").write_text("#!/usr/bin/env bash\necho docs >> ran\n")
    (root / "scripts/input-key.sh").write_text("#!/usr/bin/env bash\necho key\n")
    for f in ("check.sh", "check-docs.sh", "input-key.sh"):
        (root / "scripts" / f).chmod(0o755)
    subprocess.run(["git", "init", "-q"], cwd=root, check=True)
    return root


def _check(root: Path, steps: str, *args: str) -> subprocess.CompletedProcess[str]:
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_") and k != "CHECK_EVALS"}
    env.update({"CHECK_STEPS": steps, "NO_CACHE": "1", "CHECK_OFFLINE": "1", "PATH": "/usr/bin:/bin"})
    return subprocess.run(["bash", "scripts/check.sh", *args], cwd=root, env=env, capture_output=True, text=True, timeout=60, check=False)


@pytest.mark.parametrize(
    ("suite", "expected"),
    [
        ("", ["test --all"]),
        ("cli", ["build --workspace --bins", "test --package careerbrew-cli"]),
        ("workspace-except-cli", ["build --workspace --bins", "test --workspace --exclude careerbrew-cli"]),
    ],
)
def test_rust_test_runs_the_selected_packages(tmp_path, suite, expected):
    root = _check_repo(tmp_path)
    (root / "Cargo.toml").touch()
    cargo = root / "cargo"
    cargo.write_text('#!/bin/sh\n[ -z "${RUST_TEST_GROUP:-}" ] || exit 1\necho "$*" >> calls\n')
    cargo.chmod(0o755)
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(CHECK_STEPS="rust-test", NO_CACHE="1", CHECK_OFFLINE="1", PATH=f"{root}:/usr/bin:/bin", RUST_TEST_GROUP=suite)
    subprocess.run(["bash", "scripts/check.sh"], cwd=root, env=env, check=True, timeout=60)
    assert (root / "calls").read_text().splitlines() == expected


def test_check_steps_runs_only_the_named_steps(tmp_path):
    root = _check_repo(tmp_path)
    r = _check(root, "docs")
    assert r.returncode == 0, r.stdout + r.stderr
    assert (root / "ran").read_text().split() == ["docs"]
    assert "check.sh: steps docs passed" in r.stdout
    # learnings, leaks, sources and stories would run uv or scripts the stub repo does not have.
    assert "learnings" not in r.stdout + r.stderr


def test_check_steps_refuses_a_name_that_is_not_a_step(tmp_path):
    root = _check_repo(tmp_path)
    r = _check(root, "docs unti")
    assert r.returncode == 1
    assert "unti" in r.stderr and "did not run" in r.stderr


def test_a_step_does_not_pass_the_filter_on_to_its_children(tmp_path):
    # The hosted checks part ran unit tests that run check.sh in a scratch repo; they saw the part's filter and failed.
    root = _check_repo(tmp_path)
    (root / "scripts/check-docs.sh").write_text('#!/usr/bin/env bash\necho "${CHECK_STEPS-unset}" >> ran\n')
    r = _check(root, "docs")
    assert r.returncode == 0, r.stdout + r.stderr
    assert (root / "ran").read_text().split() == ["unset"]


# ---- E2E_SHARD in a tiny repo with stub stories ----


def _e2e_repo(tmp_path: Path, stories: dict[str, str]) -> Path:
    root = tmp_path / "e2e"
    (root / "scripts").mkdir(parents=True)
    (root / "tests/e2e").mkdir(parents=True)
    shutil.copy(ROOT / "scripts/e2e.sh", root / "scripts/e2e.sh")
    for name, head in stories.items():
        (root / "tests/e2e" / name).write_text(f'#!/usr/bin/env bash\n{head}\necho {name} >> "$RAN"\n')
    return root


def _e2e(root: Path, shard: str) -> subprocess.CompletedProcess[str]:
    env = {**os.environ, "E2E_JOBS": "2", "E2E_SHARD": shard, "RAN": str(root / f"ran-{shard.replace('/', '-')}")}
    return subprocess.run(["bash", "scripts/e2e.sh"], cwd=root, env=env, capture_output=True, text=True, timeout=60, check=False)


STORIES = {
    "us-01-heavy.sh": "# e2e: weight: 600",
    "us-02-a.sh": "",
    "us-03-b.sh": "# e2e: weight: 40",
    "us-04-c.sh": "",
    "us-05-d.sh": "# e2e: weight: 90",
}


@pytest.mark.parametrize("n", [1, 2, 3])
def test_the_shards_run_every_story_exactly_once(tmp_path, n):
    root = _e2e_repo(tmp_path, STORIES)
    ran: list[str] = []
    for i in range(1, n + 1):
        r = _e2e(root, f"{i}/{n}")
        assert r.returncode == 0, r.stdout + r.stderr
        ran += (root / f"ran-{i}-{n}").read_text().split() if (root / f"ran-{i}-{n}").exists() else []
    assert sorted(ran) == sorted(STORIES)


def test_the_heaviest_story_gets_a_shard_of_its_own_weight(tmp_path):
    root = _e2e_repo(tmp_path, STORIES)
    assert _e2e(root, "1/2").returncode == 0
    # 600 is more than all the others together (40 + 90 + 2 x 10), so shard 1 holds it alone.
    assert (root / "ran-1-2").read_text().split() == ["us-01-heavy.sh"]
    assert _e2e(root, "2/2").returncode == 0
    assert sorted((root / "ran-2-2").read_text().split()) == ["us-02-a.sh", "us-03-b.sh", "us-04-c.sh", "us-05-d.sh"]


def test_the_real_weight_lines_are_read(tmp_path):
    # The stories carry a note after the number; a weight that does not parse falls back to 10 and unbalances the shards.
    lines = [t.read_text().splitlines()[1] for t in sorted((ROOT / "tests/e2e").glob("us-*.sh")) if "# e2e: weight:" in t.read_text()]
    assert len(lines) >= 10 and len({re.sub(r"\d+", "N", line) for line in lines}) == 1, "every weight line has one shape"
    heavy = (ROOT / "tests/e2e/us-72-every-control.sh").read_text().splitlines()[1]
    # Named to sort first: read as 10, round-robin would put us-01-a beside the heavy story.
    root = _e2e_repo(tmp_path, {"us-01-a.sh": "", "us-02-b.sh": "", "us-72-heavy.sh": heavy})
    assert _e2e(root, "1/2").returncode == 0
    assert (root / "ran-1-2").read_text().split() == ["us-72-heavy.sh"]


@pytest.mark.parametrize("bad", ["0/2", "3/2", "2", "a/b", "1/0"])
def test_a_wrong_shard_fails_with_the_format(tmp_path, bad):
    root = _e2e_repo(tmp_path, STORIES)
    r = _e2e(root, bad)
    assert r.returncode == 2
    assert "E2E_SHARD" in r.stderr and "i/n" in r.stderr


def test_a_story_does_not_inherit_the_shard(tmp_path):
    root = _e2e_repo(tmp_path, {"us-01-a.sh": 'echo "${E2E_SHARD-unset}" >> "$RAN.env"'})
    assert _e2e(root, "1/1").returncode == 0
    assert (root / "ran-1-1.env").read_text().split() == ["unset"]


def test_a_shard_run_does_not_write_the_whole_suite_results(tmp_path):
    root = _e2e_repo(tmp_path, STORIES)
    assert _e2e(root, "1/2").returncode == 0
    assert not (root / ".metrics/e2e-results.json").exists()
