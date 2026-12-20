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


NIGHTLY = ROOT / ".github/workflows/macos-nightly.yml"
# The part matrix of each OS: Linux in the pull-request workflow, macOS in the nightly one.
PART_JOBS = {"linux": (WORKFLOW, ("linux", "linux-rust")), "macos": (NIGHTLY, ("macos",))}
# A run on one of these events must never wait for a macOS runner (issue #880).
PR_PATH = {"pull_request", "push", "merge_group"}


def _parts(os_name: str) -> list[dict]:
    path, names = PART_JOBS[os_name]
    jobs = yaml.safe_load(path.read_text())["jobs"]
    return [part for name in names for part in jobs[name]["strategy"]["matrix"]["part"]]


def _strings(value) -> list[str]:
    """Every string inside a YAML value: a runner label may hide in a list, a matrix, or a `with` input."""
    if isinstance(value, str):
        return [value]
    if isinstance(value, dict):
        return [s for k, v in value.items() for s in _strings(k) + _strings(v)]
    if isinstance(value, list):
        return [s for v in value for s in _strings(v)]
    return []


def _triggers(workflow: dict) -> set[str]:
    on = workflow.get(True, workflow.get("on"))  # PyYAML reads the Actions key "on" as True.
    if isinstance(on, str):
        return {on}
    return set(on or [])


def macos_on_pr_path(workflow: dict, root: Path = ROOT) -> list[str]:
    """The ids of jobs that could ask for a macOS runner on a pull request, push or merge group."""
    if not _triggers(workflow) & PR_PATH:
        return []
    bad = []
    for name, job in (workflow.get("jobs") or {}).items():
        # The runner, the matrix that may feed it, and the inputs of a called workflow.
        seen = _strings(job.get("runs-on")) + _strings(job.get("strategy")) + _strings(job.get("with"))
        uses = job.get("uses", "")
        if uses.startswith("./"):
            for called in (yaml.safe_load((root / uses).read_text()).get("jobs") or {}).values():
                runner = called.get("runs-on")
                # The called workflow takes its runner from an input (checked above) or names one itself.
                if not (isinstance(runner, str) and runner.startswith("${{ inputs.")):
                    seen += _strings(runner) + _strings(called.get("strategy"))
        if any("macos" in s.lower() for s in seen) or (uses and not uses.startswith("./")):
            bad.append(name)  # a remote reusable workflow's runner cannot be checked, so it is refused
    return bad


def test_no_pr_or_push_job_names_a_macos_runner():
    # CI is Linux only (issue #880): the account has 5 macOS slots, and PR runs queued for hours behind them.
    for path in sorted(WORKFLOW.parent.glob("*.y*ml")):
        assert macos_on_pr_path(yaml.safe_load(path.read_text())) == [], f"{path.name} runs macOS on a pull request or push"


@pytest.mark.parametrize(
    "text",
    [
        "on: [pull_request]\njobs:\n  a:\n    runs-on: macos-15\n",
        "on:\n  push:\n    branches: [main]\njobs:\n  a:\n    runs-on: [self-hosted, macOS]\n",
        "on: merge_group\njobs:\n  a:\n    strategy:\n      matrix:\n        os: [ubuntu-24.04, macos-latest]\n    runs-on: ${{ matrix.os }}\n",
        "on: push\njobs:\n  a:\n    uses: ./.github/workflows/gate-part.yml\n    with:\n      os: macos-15\n",
        "on: pull_request\njobs:\n  a:\n    uses: someone/repo/.github/workflows/x.yml@0123456789abcdef0123456789abcdef01234567\n",
    ],
)
def test_the_macos_check_catches_every_way_to_ask_for_a_mac(text):
    assert macos_on_pr_path(yaml.safe_load(text)) == ["a"]


def test_the_macos_check_leaves_linux_and_nightly_jobs_alone():
    linux = "on: pull_request\njobs:\n  a:\n    uses: ./.github/workflows/gate-part.yml\n    with:\n      os: ubuntu-24.04\n"
    nightly = "on:\n  schedule:\n    - cron: '0 0 * * *'\n  workflow_dispatch:\njobs:\n  a:\n    runs-on: macos-15\n"
    assert macos_on_pr_path(yaml.safe_load(linux)) == []
    assert macos_on_pr_path(yaml.safe_load(nightly)) == []


def test_the_nightly_macos_workflow_never_runs_on_a_pull_request_or_push():
    workflow = yaml.safe_load(NIGHTLY.read_text())
    assert _triggers(workflow) == {"schedule", "workflow_dispatch"}
    assert workflow["concurrency"]["cancel-in-progress"] is True


# The account's repos share 5 macOS slots (issue #1030). Each repo starts its
# scheduled macOS runs in its own UTC hour: agentbrew 05, careerbrew 07, dotfiles 09.
MACOS_START_HOUR = 7
MACOS_MAX_SLOTS = 2


def macos_jobs(workflow: dict) -> list[str]:
    """Jobs that may take a macOS slot: a named macOS runner, or a runner from a matrix built at run time."""
    found = []
    for name, job in workflow["jobs"].items():
        named = _strings({k: v for k, v in job.items() if k in ("runs-on", "strategy", "with")})
        dynamic = isinstance(job.get("strategy", {}).get("matrix"), str) and "matrix." in str(job.get("runs-on", ""))
        if dynamic or any("macos" in s.lower() for s in named):
            found.append(name)
    return found


def macos_slot_problems(workflow: dict) -> list[str]:
    """Why a workflow with a macOS job could crowd the 5 shared slots; empty when it cannot."""
    jobs = macos_jobs(workflow)
    if not jobs:
        return []
    problems = []
    concurrency = workflow.get("concurrency") or {}
    group = str(concurrency.get("group", ""))
    if concurrency.get("cancel-in-progress") is not True or "github.ref" not in group or "run_id" in group:
        problems.append("concurrency: a newer run of the same ref must cancel the older one")
    on = workflow.get(True, workflow.get("on")) or {}
    for entry in (on.get("schedule") or []) if isinstance(on, dict) else []:
        minute, hour = entry["cron"].split()[:2]
        if hour != str(MACOS_START_HOUR) or not minute.isdigit() or int(minute) % 2 == 0:
            problems.append(f"schedule {entry['cron']!r}: start at an odd minute of {MACOS_START_HOUR:02d}:xx UTC")
    for name in jobs:
        strategy = workflow["jobs"][name].get("strategy")
        if strategy is None:
            continue
        limit = strategy.get("max-parallel")
        bounded = (isinstance(limit, int) and limit <= MACOS_MAX_SLOTS) or bool(isinstance(limit, str) and re.fullmatch(rf"\$\{{\{{ inputs\.\w+ && {MACOS_MAX_SLOTS} \|\| \d+ \}}\}}", limit))
        if not bounded:
            problems.append(f"{name}: max-parallel must keep one run at {MACOS_MAX_SLOTS} macOS slots or fewer")
    return problems


def test_every_macos_workflow_stays_inside_its_share_of_the_slots():
    seen = []
    for path in sorted(WORKFLOW.parent.glob("*.y*ml")):
        workflow = yaml.safe_load(path.read_text())
        if macos_jobs(workflow):
            seen.append(path.name)
        assert macos_slot_problems(workflow) == [], path.name
    assert {"macos-nightly.yml", "noise-floor.yml", "migration-measure.yml"} <= set(seen)


@pytest.mark.parametrize(
    "text",
    [
        "on: workflow_dispatch\njobs:\n  a:\n    runs-on: macos-15\n",
        "on: workflow_dispatch\nconcurrency:\n  group: x-${{ github.run_id }}\n  cancel-in-progress: true\njobs:\n  a:\n    runs-on: macos-15\n",
        "on: workflow_dispatch\nconcurrency:\n  group: x-${{ github.ref }}-${{ github.run_id }}\n  cancel-in-progress: true\njobs:\n  a:\n    runs-on: macos-15\n",
        "on:\n  schedule:\n    - cron: '0 7 * * *'\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  a:\n    runs-on: macos-15\n",
        "on:\n  schedule:\n    - cron: '23 4 * * *'\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  a:\n    runs-on: macos-15\n",
        "on: workflow_dispatch\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  a:\n    strategy:\n      matrix:\n        os: [macos-15]\n    runs-on: ${{ matrix.os }}\n",
        "on: workflow_dispatch\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  a:\n    strategy:\n      max-parallel: 3\n      matrix: ${{ fromJSON(needs.p.outputs.m) }}\n    runs-on: ${{ matrix.os }}\n",
    ],
)
def test_the_slot_check_catches_each_way_to_crowd_the_macos_slots(text):
    assert len(macos_slot_problems(yaml.safe_load(text))) == 1


def test_the_slot_check_accepts_a_bounded_run_and_ignores_linux():
    bounded = (
        "on:\n  schedule:\n    - cron: '23 7 * * *'\n  workflow_dispatch:\nconcurrency:\n  group: x-${{ github.ref }}\n  cancel-in-progress: true\n"
        "jobs:\n  a:\n    strategy:\n      max-parallel: ${{ inputs.macos && 2 || 256 }}\n      matrix:\n        os: [ubuntu-24.04, macos-15]\n    runs-on: ${{ matrix.os }}\n"
    )
    linux = "on:\n  schedule:\n    - cron: '0 4 * * *'\njobs:\n  a:\n    runs-on: ubuntu-24.04\n"
    assert macos_slot_problems(yaml.safe_load(bounded)) == []
    assert macos_slot_problems(yaml.safe_load(linux)) == []


def test_a_release_run_queues_and_is_never_cancelled_halfway():
    release = yaml.safe_load((WORKFLOW.parent / "release-on-need.yml").read_text())
    assert release["concurrency"]["cancel-in-progress"] is False


def test_push_ci_replaces_pending_runs_and_lets_running_runs_finish():
    workflow = yaml.safe_load(WORKFLOW.read_text())
    concurrency = workflow["concurrency"]
    assert concurrency["group"] == ("ci-${{ github.event_name }}-${{ github.event_name == 'push' && github.ref || github.event.pull_request.number || github.run_id }}")
    assert concurrency["cancel-in-progress"] == "${{ github.event_name != 'push' }}"


def test_pr_jobs_use_linux_only_and_cancel_superseded_runs():
    for path in WORKFLOW.parent.glob("*.y*ml"):
        workflow = yaml.safe_load(path.read_text())
        triggers = workflow[True]  # PyYAML reads the Actions key "on" as True.
        if "pull_request" not in triggers:
            continue
        assert triggers["pull_request"] == {"branches": ["main"]}
        assert triggers["push"]["branches"] == ["main"]
        if path != WORKFLOW:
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
            assert runner == "ubuntu-24.04"


def test_both_oses_run_their_parts_through_the_one_part_workflow():
    for os_name, (path, names) in PART_JOBS.items():
        jobs = yaml.safe_load(path.read_text())["jobs"]
        for name in names:
            assert jobs[name]["with"]["os"] == {"linux": "ubuntu-24.04", "macos": "macos-15"}[os_name]
            assert jobs[name]["uses"] == "./.github/workflows/gate-part.yml"


def test_linux_reuses_compiled_dependencies_with_a_manual_control():
    workflow = yaml.safe_load(WORKFLOW.read_text())
    assert workflow[True]["workflow_dispatch"]["inputs"]["rust_cache"]["default"] is True
    linux = workflow["jobs"]["linux"]
    assert linux["with"]["rust_cache"] == workflow["jobs"]["linux-rust"]["with"]["rust_cache"]
    assert linux["with"]["rust_cache"] == "${{ github.event_name != 'workflow_dispatch' || inputs.rust_cache == true }}"
    part = yaml.safe_load((ROOT / linux["uses"]).read_text())
    assert part[True]["workflow_call"]["inputs"]["rust_cache"]["default"] is False
    cache = next(step for step in part["jobs"]["part"]["steps"] if step.get("name") == "Cache compiled Rust dependencies")
    assert cache["if"] == "${{ inputs.rust_cache && !inputs.cold && steps.rust-selection.outputs.skip != 'true' }}"
    assert cache["with"]["cache-workspace-crates"] is False
    assert cache["with"]["env-vars"] == "ImageOS ImageVersion"
    assert cache["with"]["key"] == "${{ inputs.steps }}-${{ inputs.rust_group }}-${{ inputs.shard }}"
    assert cache["with"]["save-if"] == "${{ github.ref == format('refs/heads/{0}', github.event.repository.default_branch) }}"


def test_cargo_and_playwright_restore_on_prs_but_save_only_on_the_default_branch():
    for workflow_name, job, cache_id in (
        ("gate-part.yml", "part", "cargo-cache"),
        ("gate-part.yml", "part", "playwright-cache"),
        ("public-readiness.yml", "public-readiness", "cargo-cache"),
    ):
        workflow = yaml.safe_load((WORKFLOW.parent / workflow_name).read_text())
        steps = workflow["jobs"][job]["steps"]
        restore = next(step for step in steps if step.get("id") == cache_id)
        save = next(step for step in steps if step.get("uses", "").startswith("actions/cache/save@") and step["with"]["key"] == f"${{{{ steps.{cache_id}.outputs.cache-primary-key }}}}")
        assert restore["uses"].startswith("actions/cache/restore@")
        assert "github.ref" not in restore.get("if", "")
        assert "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)" in save["if"]
        assert f"steps.{cache_id}.outputs.cache-primary-key != ''" in save["if"]
        assert f"steps.{cache_id}.outputs.cache-hit != 'true'" in save["if"]
        assert save["with"]["path"] == restore["with"]["path"]


def test_only_linux_workspace_parts_skip_the_release_build():
    assert {p["name"] for p in _parts("linux") if p.get("skip_release")} == {"native", "native-cli"}
    assert all(not p.get("skip_release") for p in _parts("macos"))
    job = yaml.safe_load(WORKFLOW.read_text())["jobs"]["linux-rust"]
    assert job["with"]["skip_release"] == "${{ matrix.part.skip_release == true }}"
    workflow = yaml.safe_load((ROOT / job["uses"]).read_text())
    assert workflow[True]["workflow_call"]["inputs"]["skip_release"]["default"] is False
    setup = next(step for step in workflow["jobs"]["part"]["steps"] if step.get("name") == "Setup (scripts/setup.sh)")
    assert setup["env"]["SETUP_SKIP_RELEASE"] == "${{ inputs.skip_release && '1' || '0' }}"


@pytest.mark.parametrize("os_name", ["linux", "macos"])
def test_the_parts_run_every_gate_step_exactly_once(os_name):
    steps = _gate_steps()
    # The JavaScript-only steps (a root package.json) never run here; evals run only with CHECK_EVALS=1.
    expected = [s for s in steps if s != "evals"]
    seen: list[str] = []
    parts = _parts(os_name)
    for part in parts:
        names = part["steps"].split()
        if "e2e" in names:
            assert names == ["e2e"], "an e2e part runs only e2e, or its other steps would run once per shard"
            continue  # e2e runs in every e2e shard; the shards split its story files
        # The Rust selection test checks the extra parts, which run only rust-test.
        if names == ["rust-test"] and part["name"] != "native":
            continue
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


def test_each_os_has_one_required_check_name_that_waits_for_all_its_parts():
    jobs = yaml.safe_load(WORKFLOW.read_text())["jobs"]
    linux, macos = jobs["gate-linux"], yaml.safe_load(NIGHTLY.read_text())["jobs"]["nightly-macos"]
    assert linux["name"] == "local-gate" and linux["needs"] == ["readiness", "linux", "linux-rust"]
    assert macos["name"] == "nightly (macos-15)" and macos["needs"] == "macos"
    for job in (linux, macos):
        assert "!cancelled()" in job["if"]
        assert "= success ]" in job["steps"][-1]["run"]
    for name in ("linux", "linux-rust"):
        condition = jobs[name]["if"]
        assert "github.event_name != 'pull_request'" in condition
        assert "needs.readiness.result == 'success'" in condition
        assert "needs.readiness.outputs.docs_only == 'false'" in condition
        assert "needs.readiness.outputs.web_only" not in condition
    assert {part["name"] for part in jobs["linux"]["strategy"]["matrix"]["part"]} == {"checks", "e2e-1", "e2e-2"}
    assert {part["name"] for part in jobs["linux-rust"]["strategy"]["matrix"]["part"]} == {"native", "native-cli", "xtask"}


def test_only_linux_checks_uses_four_pytest_workers():
    assert {p["name"]: p["unit_jobs"] for p in _parts("linux") if "unit_jobs" in p} == {"checks": 4}
    linux = yaml.safe_load(WORKFLOW.read_text())["jobs"]["linux"]
    assert linux["with"]["unit_jobs"] == "${{ matrix.part.unit_jobs || 2 }}"
    nightly = yaml.safe_load(NIGHTLY.read_text())["jobs"]["macos"]
    assert "unit_jobs" not in nightly["with"]
    part = yaml.safe_load((ROOT / linux["uses"]).read_text())
    assert part[True]["workflow_call"]["inputs"]["unit_jobs"]["default"] == 2
    assert part["env"]["UNIT_JOBS"] == "${{ inputs.unit_jobs }}"


@pytest.mark.parametrize(
    ("before", "after", "expected"),
    [
        ([], [], ["false", "false"]),
        ([], ["README.md", "docs/nested/guide.md"], ["true", "false"]),
        ([], ["code\nREADME.md"], ["false", "false"]),
        ([], ["web/src/app.ts", "web/code\nsrc/cli.rs"], ["false", "true"]),
        ([], ["src/code\nweb/app.ts"], ["false", "false"]),
        ([], ["README.md", "web/src/app.ts"], ["false", "false"]),
        ([], ["src/cli.rs", "web/src/app.ts"], ["false", "false"]),
        (["outside.ts"], ["web/app.ts"], ["false", "false"]),
        (["web/app.ts"], ["outside.ts"], ["false", "false"]),
        (["web/app.ts"], [], ["false", "true"]),
    ],
)
def test_pr_diff_classifies_both_sides_of_every_path(tmp_path, before, after, expected):
    readiness = yaml.safe_load((WORKFLOW.parent / "public-readiness.yml").read_text())
    job = readiness["jobs"]["public-readiness"]
    assert readiness[True]["workflow_call"]["outputs"]["web_only"]["value"] == "${{ jobs.public-readiness.outputs.web_only }}"
    assert job["outputs"]["web_only"] == "${{ steps.paths.outputs.web_only }}"
    paths = next(step["run"] for step in job["steps"] if step.get("id") == "paths")
    subprocess.run(["git", "init", "-q"], cwd=tmp_path, check=True)

    def commit(files):
        for name in files:
            file = tmp_path / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text("test data")
        subprocess.run(["git", "add", "-A"], cwd=tmp_path, check=True)
        subprocess.run(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "--allow-empty", "-qm", "fixture"],
            cwd=tmp_path,
            check=True,
        )

    commit(before)
    base = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=tmp_path, text=True).strip()
    for name in before:
        (tmp_path / name).unlink()
    commit(after)
    output = tmp_path / "output"
    env = dict(os.environ, BASE=base, GITHUB_OUTPUT=str(output), RUNNER_TEMP=str(tmp_path))
    subprocess.run(["bash", "-ec", paths], cwd=tmp_path, env=env, check=True)
    assert output.read_text().splitlines() == [f"docs_only={expected[0]}", f"web_only={expected[1]}"]
    output.unlink()
    missing = subprocess.run(["bash", "-ec", paths], cwd=tmp_path, env={**env, "BASE": "missing-tree"}, capture_output=True)
    assert missing.returncode != 0 and not output.exists()


@pytest.mark.parametrize(
    ("event", "ready", "docs", "checks", "rust", "expected"),
    [
        ("pull_request", "success", "true", "skipped", "skipped", True),
        ("pull_request", "success", "false", "success", "success", True),
        ("pull_request", "failure", "true", "skipped", "skipped", False),
        ("pull_request", "skipped", "false", "success", "success", False),
        ("pull_request", "success", "", "skipped", "skipped", False),
        ("pull_request", "success", "false", "success", "skipped", False),
        ("pull_request", "success", "false", "success", "failure", False),
        ("pull_request", "success", "false", "failure", "success", False),
        ("pull_request", "success", "false", "cancelled", "success", False),
        ("push", "skipped", "", "success", "success", True),
        ("push", "skipped", "", "success", "skipped", False),
        ("schedule", "skipped", "", "success", "success", True),
        ("workflow_dispatch", "skipped", "", "success", "success", True),
    ],
)
def test_required_linux_summary_checks_the_selected_parts(event, ready, docs, checks, rust, expected):
    script = yaml.safe_load(WORKFLOW.read_text())["jobs"]["gate-linux"]["steps"][-1]["run"]
    env = dict(os.environ, EVENT=event, READY=ready, DOCS=docs, RESULT=checks, RUST_RESULT=rust)
    assert (subprocess.run(["bash", "-ec", script], env=env).returncode == 0) == expected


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


@pytest.mark.parametrize("os_name", ["linux", "macos"])
def test_parallel_rust_parts_run_each_cargo_selection_once(tmp_path, os_name):
    path, names = PART_JOBS[os_name]
    inputs = yaml.safe_load(path.read_text())["jobs"][names[-1]]["with"]
    assert inputs["rust_group"] == ("${{ matrix.part.rust_group }}" if os_name == "linux" else "${{ matrix.part.rust_group || '' }}")
    root = _check_repo(tmp_path)
    (root / "Cargo.toml").touch()
    cargo = root / "cargo"
    cargo.write_text('#!/bin/sh\ncase "$1" in test|nextest) echo "$*" >> ran ;; esac\n')
    cargo.chmod(0o755)
    env = dict(os.environ, PATH=f"{root}:/usr/bin:/bin", CHECK_STEPS="rust-test", CHECK_EVALS="0")
    parts = [part for part in _parts(os_name) if "rust-test" in part["steps"].split()]
    assert len(parts) == (3 if os_name == "linux" else 2)
    for part in parts:
        env["RUST_TEST_GROUP"] = part["rust_group"]
        subprocess.run(["bash", "scripts/check.sh"], cwd=root, env=env, check=True, timeout=60)
    expected = ["test -p careerbrew-xtask"]
    if os_name == "linux":
        expected += [
            "nextest run -p careerbrew-cli --no-fail-fast",
            "test --doc -p careerbrew-cli",
            "test --workspace --exclude careerbrew-xtask --exclude careerbrew-cli",
        ]
    else:
        expected += [
            "test --workspace --exclude careerbrew-xtask -- --skip new_user",
            "test --workspace --exclude careerbrew-xtask -- new_user",
        ]
    assert sorted((root / "ran").read_text().splitlines()) == sorted(expected)


@pytest.mark.parametrize(
    ("selection", "expected"),
    [
        (
            "careerbrew-cli careerbrew-web",
            [
                "clippy -p careerbrew-cli -p careerbrew-web --all-targets -- -D warnings",
                "build -p careerbrew-xtask --bins",
                "test -p careerbrew-web",
                "nextest run -p careerbrew-cli --no-fail-fast",
                "test --doc -p careerbrew-cli",
            ],
        ),
        (
            "careerbrew-xtask",
            [
                "clippy -p careerbrew-xtask --all-targets -- -D warnings",
                "build --workspace --bins",
                "test -p careerbrew-xtask",
            ],
        ),
        (
            "all",
            [
                "clippy --all-targets -- -D warnings",
                "build -p careerbrew-xtask --bins",
                "test --workspace --exclude careerbrew-xtask --exclude careerbrew-cli",
                "nextest run -p careerbrew-cli --no-fail-fast",
                "test --doc -p careerbrew-cli",
                "build --workspace --bins",
                "test -p careerbrew-xtask",
            ],
        ),
    ],
)
def test_linux_pr_rust_selection_reaches_cargo(tmp_path, selection, expected):
    root = _check_repo(tmp_path)
    (root / "Cargo.toml").touch()
    cargo = root / "cargo"
    cargo.write_text('#!/bin/sh\n[ -z "$RUST_AFFECTED_PACKAGES" ] && echo "$*" >> ran\n')
    cargo.chmod(0o755)
    env = dict(os.environ, PATH=f"{root}:/usr/bin:/bin", RUST_AFFECTED_PACKAGES=selection, CHECK_EVALS="0")
    for group in ("workspace-libs", "cli-nextest", "xtask"):
        env["CHECK_STEPS"] = "rust-clippy rust-test" if group == "workspace-libs" else "rust-test"
        env["RUST_TEST_GROUP"] = group
        subprocess.run(["bash", "scripts/check.sh"], cwd=root, env=env, check=True, timeout=60)
    assert (root / "ran").read_text().splitlines() == expected


def test_hosted_layer_step_requires_the_policy_and_runs_the_checker(tmp_path):
    root = _check_repo(tmp_path)
    (root / "Cargo.toml").touch()
    python = root / "python3"
    python.write_text('#!/bin/sh\n[ "$*" = "scripts/rust-workspace.py layers" ] && echo layers >> ran\n')
    python.chmod(0o755)
    env = dict(os.environ, PATH=f"{root}:/usr/bin:/bin", CHECK_STEPS="rust-layers", CHECK_EVALS="0")
    command = ["bash", "scripts/check.sh"]
    result = subprocess.run(command, cwd=root, env=env, capture_output=True, text=True, timeout=60)
    assert result.returncode != 0
    assert "did not run: rust-layers" in result.stderr
    (root / "config").mkdir()
    (root / "config/rust-layers.json").touch()
    subprocess.run(command, cwd=root, env=env, check=True, timeout=60)
    assert (root / "ran").read_text().splitlines() == ["layers"]


@pytest.mark.parametrize(
    ("group", "steps", "selection", "skip"),
    [
        ("xtask", "rust-test", "careerbrew-cli", "true"),
        ("cli-nextest", "rust-test", "careerbrew-xtask", "true"),
        ("xtask", "rust-test", "all", "false"),
        ("cli-nextest", "rust-test", "careerbrew-cli", "false"),
        ("workspace-libs", "rust-layers rust-clippy rust-test", "careerbrew-cli", "false"),
    ],
)
def test_pr_workflow_skips_only_unaffected_test_only_parts(tmp_path, group, steps, selection, skip):
    workflow = yaml.safe_load((WORKFLOW.parent / "gate-part.yml").read_text())
    job = workflow["jobs"]["part"]["steps"]
    selector = next(step for step in job if step.get("id") == "rust-selection")
    assert selector["if"] == "github.event_name == 'pull_request' && inputs.rust_group != ''"
    for name in ("Setup (scripts/setup.sh)", "Gate part (scripts/check.sh)"):
        assert next(step for step in job if step.get("name") == name)["if"] == "steps.rust-selection.outputs.skip != 'true'"
    python = tmp_path / "python3"
    python.write_text('#!/bin/sh\n[ "$*" = "scripts/rust-workspace.py affected base" ] || exit 1\necho "$SELECTION"\n')
    python.chmod(0o755)
    output = tmp_path / "output"
    env = dict(os.environ, PATH=f"{tmp_path}:/usr/bin:/bin", BASE="base", GROUP=group, STEPS=steps, SELECTION=selection, GITHUB_OUTPUT=str(output))
    subprocess.run(["bash", "-ec", selector["run"]], env=env, check=True, timeout=60)
    assert output.read_text().splitlines() == [f"packages={selection}", f"skip={skip}"]


def test_check_steps_runs_only_the_named_steps(tmp_path):
    root = _check_repo(tmp_path)
    r = _check(root, "docs")
    assert r.returncode == 0, r.stdout + r.stderr
    assert (root / "ran").read_text().split() == ["docs"]
    assert "check.sh: steps docs passed" in r.stdout
    # learnings, leaks, sources and stories would run cargo or scripts the stub repo does not have.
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
