"""scripts/local-gate.sh: the full gate for one PR head on this machine, posted as the `mac-gate` status (issue #885).

Each test runs the real script in a tiny repo cloned from a local bare "origin", with stub
scripts/check.sh and scripts/setup.sh in the PR trees, and a stub `gh` and `heavy-run` first on
PATH. The stub gh records each status post in a file, so no test calls the real gh.
"""

import json
import os
import shutil
import signal
import subprocess
import time
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "local-gate.sh"

# The stub gate fails a step named in a `breaks-<step>` file, prints a fake secret first so a
# test can prove it never reaches GitHub, and moves the PR head when STUB_MOVE_HEAD is set.
CHECK_SH = """#!/usr/bin/env bash
echo "gate $(git rev-parse 'HEAD^{tree}') $(ls | tr '\\n' ,)" >> "$STUB_LOG"
echo "TOKEN=synthetic-secret-value-1234"
[ -z "${STUB_SLEEP:-}" ] || sleep "$STUB_SLEEP"
if [ -n "${STUB_MOVE_HEAD:-}" ]; then
  python3 -c 'import json,sys; p=sys.argv[1]; d=json.load(open(p)); d["headRefOid"]="f"*40; json.dump(d,open(p,"w"))' "$STUB_MOVE_HEAD"
fi
for f in breaks-*; do
  [ -e "$f" ] || continue
  echo "check.sh: step '${f#breaks-}' failed" >&2
  exit 1
done
echo "check.sh: full gate passed"
"""
SETUP_SH = '#!/usr/bin/env bash\necho setup >> "$STUB_LOG"\n[ ! -e breaks-setup-sh ]\n'
HEAVY_RUN = '#!/usr/bin/env bash\necho "heavy-run $*" >> "$STUB_LOG"\nexec "$@"\n'

GH = r"""#!/usr/bin/env python3
import json, os, sys
d = os.environ["STUB_GH"]
args = sys.argv[1:]
with open(os.path.join(d, "calls.log"), "a") as f:
    f.write(" ".join(args) + "\n")
if args[:2] == ["pr", "view"]:
    with open(os.path.join(d, f"pr-{args[2]}.json")) as f:
        data = json.load(f)
    if "--jq" in args:
        print(data[args[args.index("--jq") + 1].lstrip(".")])
    else:
        print(json.dumps(data))
elif args[:3] == ["api", "-X", "POST"]:
    fields = dict(a.split("=", 1) for a in args[4:] if "=" in a)
    with open(os.path.join(d, "statuses.jsonl"), "a") as f:
        f.write(json.dumps({"path": args[3], **fields}) + "\n")
    print("{}")
else:
    sys.exit("stub gh: unexpected call " + " ".join(args))
"""


def _x(path: Path, body: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(body)
    path.chmod(0o755)


class Gate:
    def __init__(self, tmp: Path):
        self.tmp = tmp
        self.origin = tmp / "origin.git"
        self.repo = tmp / "repo"
        self.scratch = tmp / "scratch"
        self.gh = tmp / "gh"
        self.gh.mkdir()
        self.log = tmp / "stub.log"
        self.log.touch()
        gitconfig = tmp / "gitconfig"
        gitconfig.write_text("[user]\n\tname = Test\n\temail = test@example.com\n[core]\n\thooksPath = /dev/null\n[commit]\n\tgpgsign = false\n[init]\n\tdefaultBranch = main\n")
        bin_dir = tmp / "bin"
        _x(bin_dir / "gh", GH)
        _x(bin_dir / "heavy-run", HEAVY_RUN)
        # BASH_ENV (set by some dotfiles) would run first in every bash and could put the real gh back first on PATH.
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_") and k not in {"BASH_ENV", "ENV"}}
        self.env.update(
            PATH=f"{bin_dir}{os.pathsep}{self.env['PATH']}",
            GIT_CONFIG_GLOBAL=str(gitconfig),
            STUB_GH=str(self.gh),
            STUB_LOG=str(self.log),
            LOCAL_GATE_SCRATCH=str(self.scratch),
        )
        self.git("init", "-q", "--bare", str(self.origin), cwd=tmp)
        self.git("clone", "-q", str(self.origin), str(self.repo), cwd=tmp)
        _x(self.repo / "scripts" / "check.sh", CHECK_SH)
        _x(self.repo / "scripts" / "setup.sh", SETUP_SH)
        _x(self.repo / "scripts" / "local-gate.sh", SCRIPT.read_text())
        (self.repo / "README.md").write_text("synthetic\n")
        (self.repo / ".gitignore").write_text(".metrics/\n")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "base")
        self.git("push", "-q", "origin", "HEAD:main")

    def git(self, *args: str, cwd: Path | None = None) -> str:
        r = subprocess.run(["git", *args], cwd=cwd or self.repo, env=self.env, capture_output=True, text=True, check=True)
        return r.stdout.strip()

    def pr(self, n: int, files: dict[str, str], *, fork: bool = False, state: str = "OPEN") -> str:
        """Make PR <n>: a branch off origin/main that adds <files>, pushed as refs/pull/<n>/head."""
        self.git("checkout", "-q", "-B", f"pr-{n}", "origin/main")
        for path, body in files.items():
            _x(self.repo / path, body)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", f"pr {n}")
        sha = self.git("rev-parse", "HEAD")
        self.git("push", "-q", "origin", f"HEAD:refs/pull/{n}/head")
        self.git("checkout", "-q", "--detach", "origin/main")
        data = {"number": n, "state": state, "isCrossRepository": fork, "baseRefName": "main", "headRefOid": sha, "url": f"https://github.example.com/owner/repo/pull/{n}"}
        (self.gh / f"pr-{n}.json").write_text(json.dumps(data))
        return sha

    def run(self, *args: str, **env: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            ["bash", str(self.repo / "scripts" / "local-gate.sh"), *args],
            cwd=self.repo,
            env={**self.env, **env},
            capture_output=True,
            text=True,
            check=False,
            timeout=120,
        )

    def statuses(self) -> list[dict[str, str]]:
        f = self.gh / "statuses.jsonl"
        return [json.loads(line) for line in f.read_text().splitlines()] if f.exists() else []

    def gates(self) -> list[str]:
        return [line for line in self.log.read_text().splitlines() if line.startswith("gate ")]

    def clean(self) -> bool:
        """The scratch worktree and the fetched ref are gone."""
        leftover = list(self.scratch.iterdir()) if self.scratch.exists() else []
        worktrees = self.git("worktree", "list", "--porcelain").count("worktree ")
        refs = self.git("for-each-ref", "refs/local-gate/")
        return not leftover and worktrees == 1 and refs == ""


@pytest.fixture
def g(tmp_path):
    return Gate(tmp_path)


def _summary(r: subprocess.CompletedProcess[str]) -> str:
    return r.stdout.strip().splitlines()[-1]


def test_a_passing_head_gets_pending_then_success_on_its_sha(g):
    sha = g.pr(11, {"a.txt": "a\n"})
    r = g.run("11")
    assert r.returncode == 0, r.stdout + r.stderr
    assert _summary(r).startswith(f"local-gate: passed: #11 {sha[:8]} on main"), r.stdout
    posts = g.statuses()
    assert [p["state"] for p in posts] == ["pending", "success"]
    assert {p["path"] for p in posts} == {f"repos/owner/repo/statuses/{sha}"}
    assert {p["context"] for p in posts} == {"mac-gate"}
    assert posts[-1]["description"].startswith("full gate passed on main ")
    assert all(len(p["description"]) <= 140 for p in posts)
    # The gate ran once, on main merged with the PR head, through the Mac-wide queue.
    assert len(g.gates()) == 1 and "a.txt" in g.gates()[0]
    assert "heavy-run scripts/check.sh" in g.log.read_text()
    assert g.clean()


def test_a_failing_gate_posts_failure_with_the_step_and_no_gate_output(g):
    sha = g.pr(12, {"breaks-unit": "x\n"})
    r = g.run("12")
    assert r.returncode == 1, r.stdout + r.stderr
    assert "failed: #12" in _summary(r) and "step 'unit' failed" in _summary(r)
    last = g.statuses()[-1]
    assert last["state"] == "failure" and last["path"].endswith(sha)
    assert last["description"].startswith("step 'unit' failed on main ")
    # The gate printed a secret-shaped line; it reaches neither GitHub nor the terminal.
    assert "synthetic-secret" not in json.dumps(g.statuses())
    assert "synthetic-secret" not in r.stdout + r.stderr
    assert g.clean()


def test_a_head_that_moved_during_the_run_gets_its_result_and_exit_3(g):
    sha = g.pr(13, {"c.txt": "c\n"})
    r = g.run("13", STUB_MOVE_HEAD=str(g.gh / "pr-13.json"))
    assert r.returncode == 3, r.stdout + r.stderr
    assert "head moved to ffffffff during the run, so run the gate again" in _summary(r)
    # The status goes on the sha that was gated, never on the new head.
    assert g.statuses()[-1]["state"] == "success"
    assert {p["path"] for p in g.statuses()} == {f"repos/owner/repo/statuses/{sha}"}
    assert g.clean()


def test_a_fork_pr_is_refused_before_any_code_runs_or_status_posts(g):
    g.pr(14, {"d.txt": "d\n"}, fork=True)
    r = g.run("14")
    assert r.returncode == 2, r.stdout + r.stderr
    assert "comes from a fork" in _summary(r)
    assert g.statuses() == [] and g.gates() == [] and "setup" not in g.log.read_text()
    assert g.clean()


def test_a_closed_pr_and_a_bad_argument_are_refused(g):
    g.pr(15, {"e.txt": "e\n"}, state="MERGED")
    r = g.run("15")
    assert r.returncode == 2 and "#15 is MERGED" in _summary(r)
    assert g.run("15x").returncode == 2
    assert g.run("15", "16").returncode == 2
    assert g.statuses() == []


def test_a_conflict_with_main_posts_failure_without_running_the_gate(g):
    sha = g.pr(16, {"README.md": "from the PR\n"})
    (g.repo / "README.md").write_text("from main\n")
    g.git("commit", "-q", "-am", "main moves")
    g.git("push", "-q", "origin", "HEAD:main")
    r = g.run("16")
    assert r.returncode == 1, r.stdout + r.stderr
    assert "conflicts with main" in _summary(r)
    assert [p["state"] for p in g.statuses()] == ["failure"]
    assert g.statuses()[0]["path"].endswith(sha) and g.gates() == []
    assert g.clean()


def test_a_failed_setup_is_a_failure_named_as_setup(g):
    g.pr(17, {"breaks-setup-sh": "x\n"})
    r = g.run("17")
    assert r.returncode == 1, r.stdout + r.stderr
    assert g.statuses()[-1]["state"] == "failure"
    assert g.statuses()[-1]["description"].startswith("scripts/setup.sh failed")
    assert g.gates() == []


def test_a_run_stopped_after_pending_posts_error_and_cleans_up(g):
    sha = g.pr(19, {"g.txt": "g\n"})
    p = subprocess.Popen(["bash", str(g.repo / "scripts" / "local-gate.sh"), "19"], cwd=g.repo, env={**g.env, "STUB_SLEEP": "3"}, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    deadline = time.monotonic() + 60
    while not g.gates() and time.monotonic() < deadline:
        time.sleep(0.1)
    assert g.gates(), "the stub gate never started"
    p.send_signal(signal.SIGTERM)
    p.communicate(timeout=60)
    assert p.returncode == 130
    # The stopped run leaves no `pending` behind on the PR head.
    assert [s["state"] for s in g.statuses()] == ["pending", "error"]
    assert g.statuses()[-1]["path"].endswith(sha)
    assert g.clean()


def test_no_post_runs_the_gate_but_posts_nothing(g):
    g.pr(18, {"f.txt": "f\n"})
    r = g.run("--no-post", "18")
    assert r.returncode == 0, r.stdout + r.stderr
    assert g.statuses() == [] and len(g.gates()) == 1
    assert "api" not in (g.gh / "calls.log").read_text()


def test_the_script_never_pushes_merges_or_bypasses_review():
    code = "\n".join(line for line in SCRIPT.read_text().splitlines() if not line.lstrip().startswith("#"))
    # The one allowed force: removing the script's own scratch worktree (`$wt`), never a ref or a push.
    allowed = 'git worktree remove --force "$wt"'
    assert code.count(allowed) == 1, allowed
    code = code.replace(allowed, "")
    for word in ("git push", "pr merge", "--force", "--admin", "rebase", "set -x"):
        assert word not in code, word


def test_the_stub_gh_is_the_gh_a_bash_script_finds(g):
    assert shutil.which("gh", path=g.env["PATH"]) == str(g.tmp / "bin" / "gh")
