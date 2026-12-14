#!/usr/bin/env python3
"""Release careerbrew when a green main commit needs one (issue #870).

Safe gate (`gate`): the CI push run on main's head SHA concluded `success`, that
SHA is still the head of `origin/main`, and every required check run on that SHA
(including `public-readiness`) concluded `success`. Otherwise exits 0 with a notice.

Need gate (`plan`): at least one commit since the last reachable `v*` tag is a
Conventional Commit `feat`, `fix` or `perf`, or marks a breaking change. Bump
(SemVer 2.0.0): breaking -> minor while 0.x, else major; feat -> minor; fix/perf
-> patch. Release notes are built from commit subjects only. Never commits to main.
"""

from __future__ import annotations

import argparse
import html
import json
import re
import subprocess
import sys
import time
import tomllib
from dataclasses import dataclass
from pathlib import Path
from typing import Any

VERSION_RE = re.compile(r"^v?(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
HEADER_RE = re.compile(r"^(?P<type>[A-Za-z]+)(?:\((?P<scope>[^()\r\n]+)\))?(?P<bang>!)?:[ \t]+\S")
BREAKING_RE = re.compile(r"^BREAKING[ -]CHANGE:", re.MULTILINE)
CONTROL_CHARS_RE = re.compile(r"[\x00-\x08\x0b-\x1f\x7f]")
RELEASE_TYPES = frozenset({"feat", "fix", "perf"})
CATEGORIES = ("breaking", "feat", "fix", "perf", "other")
SECTION_TITLES = {
    "breaking": "Breaking changes",
    "feat": "Features",
    "fix": "Fixes",
    "perf": "Performance",
    "other": "Other changes",
}
BLOCKING_CONCLUSIONS = frozenset({"failure", "cancelled", "timed_out", "action_required", "stale", "startup_failure"})
DEFAULT_REQUIRED_CHECKS = ("gate (ubuntu-24.04)", "gate (macos-15)", "public-readiness")
# Commit statuses posted only on a pull request head (scripts/local-gate.sh, issue #885). A
# squash merge makes a new commit on main, so they never report there: skip them, or the
# release would wait for a check that never comes.
PR_ONLY_CONTEXTS = frozenset({"local-gate"})
GIT_TIMEOUT_SECONDS = 120


@dataclass(frozen=True)
class Commit:
    sha: str
    subject: str
    body: str = ""


@dataclass(frozen=True)
class ReleasePlan:
    version: str
    tag: str
    bump: str
    previous_tag: str | None
    commits: tuple[Commit, ...]


def parse_version(text: str) -> tuple[int, int, int] | None:
    """A plain SemVer 2.0.0 `x.y.z` (or `vx.y.z`), without leading zeroes or pre-release tags."""
    match = VERSION_RE.match(text.strip())
    if not match:
        return None
    return (int(match.group(1)), int(match.group(2)), int(match.group(3)))


def format_version(version: tuple[int, int, int]) -> str:
    return ".".join(str(part) for part in version)


def classify_commit(subject: str, body: str = "") -> str | None:
    """`breaking`, `feat`, `fix`, `perf`, or None when the commit does not need a release."""
    header = subject.strip()
    match = HEADER_RE.match(header)
    breaking = bool(match and match.group("bang")) or bool(BREAKING_RE.search(body)) or header.startswith(("BREAKING CHANGE:", "BREAKING-CHANGE:"))
    if breaking:
        return "breaking"
    if not match:
        return None
    kind = match.group("type").lower()
    return kind if kind in RELEASE_TYPES else None


def bump_version(current: tuple[int, int, int], bump: str) -> tuple[int, int, int]:
    major, minor, patch = current
    if bump == "major":
        return (major + 1, 0, 0)
    if bump == "minor":
        return (major, minor + 1, 0)
    if bump == "patch":
        return (major, minor, patch + 1)
    raise ValueError(f"unknown bump: {bump}")


def plan_release(commits: list[Commit], tags: list[str], pyproject_version: str | None) -> ReleasePlan | None:
    """Return the release to cut, or None when no commit since the last `v*` tag needs one."""
    kinds = [classify_commit(c.subject, c.body) for c in commits]
    if not any(kind is not None for kind in kinds):
        return None
    semver_tags = [(tag, parsed) for tag in tags if tag.startswith("v") and (parsed := parse_version(tag)) is not None]
    last_tag, current = max(semver_tags, key=lambda item: item[1]) if semver_tags else (None, (0, 0, 0))
    file_version = parse_version(pyproject_version or "")
    if file_version is not None and file_version > current and f"v{format_version(file_version)}" not in tags:
        version = file_version
        bump = "pyproject"
    else:
        seen = set(kinds)
        if "breaking" in seen:
            bump = "minor" if current[0] == 0 else "major"
        elif "feat" in seen:
            bump = "minor"
        else:
            bump = "patch"
        version = bump_version(current, bump)
    text = format_version(version)
    return ReleasePlan(version=text, tag=f"v{text}", bump=bump, previous_tag=last_tag, commits=tuple(commits))


def sanitize_subject(subject: str) -> str:
    """One plain-text line with HTML escaped, so a subject cannot inject markup into release notes."""
    return html.escape(" ".join(CONTROL_CHARS_RE.sub("", subject).split()), quote=False)


def build_notes(plan: ReleasePlan, repo: str) -> str:
    """Markdown notes built from commit subjects only (never bodies, diffs, or author emails)."""
    if not REPO_RE.match(repo):
        raise ValueError(f"invalid repository name: {repo!r}")
    grouped: dict[str, list[str]] = {key: [] for key in CATEGORIES}
    for commit in plan.commits:
        kind = classify_commit(commit.subject, commit.body)
        category = kind if kind in CATEGORIES else "other"
        grouped[category].append(sanitize_subject(commit.subject))
    lines = [f"## careerbrew {plan.version}", ""]
    for key in CATEGORIES:
        subjects = grouped[key]
        if subjects:
            lines.extend([f"### {SECTION_TITLES[key]}", ""])
            lines.extend(f"- {subject}" for subject in subjects)
            lines.append("")
    if plan.previous_tag:
        lines.append(f"**Full changelog**: https://github.com/{repo}/compare/{plan.previous_tag}...{plan.tag}")
    else:
        lines.append(f"**Full changelog**: https://github.com/{repo}/commits/{plan.tag}")
    return "\n".join(lines).rstrip() + "\n"


def evaluate_checks(check_runs: list[dict[str, Any]], required: tuple[str, ...] = DEFAULT_REQUIRED_CHECKS) -> tuple[str, str]:
    """`pass`, `pending`, or `blocked` for every check run on one commit (latest run per name)."""
    latest: dict[str, dict[str, Any]] = {}
    for run in sorted(check_runs, key=lambda item: int(item.get("id", 0))):
        latest[str(run.get("name", ""))] = run
    for name, run in latest.items():
        if run.get("status") == "completed" and run.get("conclusion") in BLOCKING_CONCLUSIONS:
            return "blocked", f"check '{name}' concluded {run.get('conclusion')}"
    for name in required:
        run = latest.get(name)
        if run is None:
            return "pending", f"required check '{name}' has not reported yet"
        if run.get("status") != "completed":
            return "pending", f"required check '{name}' is {run.get('status')}"
        if run.get("conclusion") != "success":
            return "blocked", f"required check '{name}' concluded {run.get('conclusion')}"
    for name, run in latest.items():
        if run.get("status") != "completed":
            return "pending", f"check '{name}' is {run.get('status')}"
    return "pass", f"{len(required)} required checks green across {len(latest)} check runs"


def evaluate_workflow_run(event_name: str, payload: dict[str, Any], candidate_sha: str, main_sha: str, ci_conclusion: str | None) -> tuple[bool, str]:
    if candidate_sha != main_sha:
        return False, f"commit {candidate_sha[:8]} is not the head of main ({main_sha[:8]})"
    if event_name == "workflow_run":
        run = payload.get("workflow_run") or {}
        if run.get("event") != "push" or run.get("head_branch") != "main":
            return False, "triggering CI run was not a push to main"
        if run.get("conclusion") != "success":
            return False, f"triggering CI run concluded {run.get('conclusion')}"
    if ci_conclusion != "success":
        return False, f"CI on {main_sha[:8]} concluded {ci_conclusion or 'not completed'}"
    return True, "CI succeeded on the head of main"


def _run(args: list[str], cwd: Path | None = None, check: bool = True) -> subprocess.CompletedProcess[str]:
    return subprocess.run(args, cwd=cwd, check=check, capture_output=True, text=True, timeout=GIT_TIMEOUT_SECONDS)


def _git(repo_dir: Path, *args: str) -> str:
    return _run(["git", *args], cwd=repo_dir).stdout.strip()


def fetch_main_and_tags(repo_dir: Path) -> None:
    _git(repo_dir, "fetch", "--quiet", "--force", "origin", "+refs/heads/main:refs/remotes/origin/main", "+refs/tags/*:refs/tags/*")


def read_pyproject_version(repo_dir: Path, sha: str) -> str | None:
    raw = _git(repo_dir, "show", f"{sha}:pyproject.toml")
    version = tomllib.loads(raw).get("project", {}).get("version")
    return version if isinstance(version, str) else None


def read_commits(repo_dir: Path, sha: str, since_tag: str | None) -> list[Commit]:
    rev_range = f"{since_tag}..{sha}" if since_tag else sha
    raw = _run(["git", "log", "--no-merges", "--format=%H%x1f%s%x1f%b%x1e", rev_range], cwd=repo_dir).stdout
    commits = []
    for record in raw.split("\x1e"):
        if not record.strip():
            continue
        parts = record.strip("\r\n").split("\x1f")
        if len(parts) != 3:
            raise ValueError("unexpected git log record")
        commits.append(Commit(sha=parts[0].strip(), subject=parts[1], body=parts[2]))
    return commits


def _gh_json(args: list[str]) -> Any:
    return json.loads(_run(["gh", "api", *args]).stdout)


def _ci_conclusion(repo: str, sha: str) -> str | None:
    data = _gh_json(["-X", "GET", f"repos/{repo}/actions/workflows/ci.yml/runs", "-f", "branch=main", "-f", "event=push", "-f", f"head_sha={sha}", "-f", "per_page=10"])
    runs = sorted(data.get("workflow_runs", []), key=lambda item: int(item.get("id", 0)))
    if not runs or runs[-1].get("status") != "completed":
        return None
    conclusion = runs[-1].get("conclusion")
    return str(conclusion) if conclusion is not None else None


def _required_checks(repo: str) -> tuple[str, ...]:
    try:
        data = _gh_json([f"repos/{repo}/branches/main/protection"])
        checks = data.get("required_status_checks") or {}
        names = tuple(str(item["context"]) for item in checks.get("checks", []) if item.get("context"))
        if not names:
            names = tuple(str(name) for name in checks.get("contexts", []))
        names = tuple(name for name in names if name not in PR_ONLY_CONTEXTS)
        return names or DEFAULT_REQUIRED_CHECKS
    except (subprocess.CalledProcessError, KeyError, TypeError, ValueError):
        return DEFAULT_REQUIRED_CHECKS


def _check_runs(repo: str, sha: str) -> list[dict[str, Any]]:
    out = _run(["gh", "api", "--paginate", f"repos/{repo}/commits/{sha}/check-runs?per_page=100", "--jq", ".check_runs[]"]).stdout
    return [json.loads(line) for line in out.splitlines() if line.strip()]


def write_outputs(path: str | None, outputs: dict[str, str]) -> None:
    if not path:
        return
    with open(path, "a", encoding="utf-8") as handle:
        for key, value in outputs.items():
            handle.write(f"{key}={value}\n")


def notice(message: str) -> None:
    print(f"::notice::{message.replace(chr(13), ' ').replace(chr(10), ' ')}")


def cmd_gate(args: argparse.Namespace) -> int:
    repo_dir = Path(args.repo_dir)
    payload = json.loads(Path(args.event_json).read_text(encoding="utf-8")) if args.event_json else {}
    fetch_main_and_tags(repo_dir)
    main_sha = _git(repo_dir, "rev-parse", "origin/main")
    run = payload.get("workflow_run") or {}
    candidate_sha = str(run.get("head_sha") or main_sha) if args.event == "workflow_run" else main_sha
    if candidate_sha != main_sha or (args.event == "workflow_run" and (run.get("conclusion") != "success" or run.get("event") != "push" or run.get("head_branch") != "main")):
        _, reason = evaluate_workflow_run(args.event, payload, candidate_sha, main_sha, None)
        write_outputs(args.github_output, {"release": "false"})
        notice(f"release-on-need: {reason}; nothing released")
        return 0

    required = _required_checks(args.repo)
    deadline = time.monotonic() + max(0, args.wait_seconds)
    while True:
        fetch_main_and_tags(repo_dir)
        tip = _git(repo_dir, "rev-parse", "origin/main")
        if tip != main_sha:
            write_outputs(args.github_output, {"release": "false"})
            notice(f"release-on-need: main moved to {tip[:8]} while waiting; nothing released")
            return 0
        try:
            ci_conclusion = _ci_conclusion(args.repo, main_sha)
            ok, reason = evaluate_workflow_run(args.event, payload, candidate_sha, tip, ci_conclusion)
            if not ok and ci_conclusion is not None:
                write_outputs(args.github_output, {"release": "false"})
                notice(f"release-on-need: {reason}; nothing released")
                return 0
            status, detail = evaluate_checks(_check_runs(args.repo, main_sha), required)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired, ValueError) as exc:
            write_outputs(args.github_output, {"release": "false"})
            notice(f"release-on-need: could not verify checks on {main_sha[:8]} ({type(exc).__name__}); nothing released")
            return 0
        if ok and status == "pass":
            write_outputs(args.github_output, {"release": "true", "sha": main_sha})
            print(f"release-on-need: safe gate passed for {main_sha[:8]} ({detail})")
            return 0
        if status == "blocked" or time.monotonic() >= deadline:
            write_outputs(args.github_output, {"release": "false"})
            why = detail if status == "blocked" else f"still waiting: {detail}"
            notice(f"release-on-need: {why}; nothing released")
            return 0
        time.sleep(max(1, args.interval))


def cmd_plan(args: argparse.Namespace) -> int:
    if not REPO_RE.match(args.repo):
        raise ValueError(f"invalid repository name: {args.repo!r}")
    repo_dir = Path(args.repo_dir)
    fetch_main_and_tags(repo_dir)
    sha = _git(repo_dir, "rev-parse", args.sha)
    tip = _git(repo_dir, "rev-parse", "origin/main")
    if sha != tip:
        write_outputs(args.github_output, {"needed": "false"})
        notice(f"release-on-need: {sha[:8]} is no longer the head of main ({tip[:8]}); nothing released")
        return 0
    tags = [line for line in _git(repo_dir, "tag", "--merged", sha, "--list").splitlines() if line]
    semver_tags = [(tag, parsed) for tag in tags if tag.startswith("v") and (parsed := parse_version(tag)) is not None]
    last_tag = max(semver_tags, key=lambda item: item[1])[0] if semver_tags else None
    commits = read_commits(repo_dir, sha, last_tag)
    plan = plan_release(commits, tags, read_pyproject_version(repo_dir, sha))
    if plan is None:
        write_outputs(args.github_output, {"needed": "false"})
        notice(f"release-on-need: no feat, fix, perf or breaking commit since {last_tag or 'the first commit'}; nothing to release")
        return 0
    notes_path = Path(args.notes)
    notes_path.parent.mkdir(parents=True, exist_ok=True)
    notes_path.write_text(build_notes(plan, args.repo), encoding="utf-8")
    write_outputs(
        args.github_output,
        {"needed": "true", "version": plan.version, "tag": plan.tag, "bump": plan.bump, "notes": str(notes_path), "sha": sha},
    )
    print(f"release-on-need: {plan.tag} ({plan.bump}, {len(commits)} commit(s) since {plan.previous_tag or 'the first commit'})")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    gate = sub.add_parser("gate", help="check that CI and every required check succeeded on main's head")
    gate.add_argument("--repo", required=True)
    gate.add_argument("--event", required=True, choices=("workflow_run", "workflow_dispatch"))
    gate.add_argument("--event-json", default="")
    gate.add_argument("--repo-dir", default=".")
    gate.add_argument("--wait-seconds", type=int, default=180)
    gate.add_argument("--interval", type=int, default=15)
    gate.add_argument("--github-output", default="")
    gate.set_defaults(func=cmd_gate)

    plan = sub.add_parser("plan", help="decide the next version since the last v* tag and write subject-only notes")
    plan.add_argument("--sha", required=True)
    plan.add_argument("--repo", required=True)
    plan.add_argument("--notes", required=True)
    plan.add_argument("--repo-dir", default=".")
    plan.add_argument("--github-output", default="")
    plan.set_defaults(func=cmd_plan)

    args = parser.parse_args(argv)
    if not REPO_RE.match(args.repo):
        parser.error("--repo must be OWNER/REPO")
    if getattr(args, "wait_seconds", 0) < 0 or getattr(args, "interval", 1) < 1:
        parser.error("--wait-seconds must be >= 0 and --interval must be >= 1")
    try:
        return int(args.func(args))
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired, OSError, ValueError, tomllib.TOMLDecodeError) as exc:
        print(f"release-on-need: {type(exc).__name__}: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
