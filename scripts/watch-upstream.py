#!/usr/bin/env python3
"""Report changes to a GitHub repository until a deadline."""

import argparse
import json
import re
import subprocess
import sys
import time

QUERY = """
query($owner: String!, $name: String!, $endCursor: String) {
  repository(owner: $owner, name: $name) {
    defaultBranchRef { name target { oid } }
    issues(first: 100, after: $endCursor, orderBy: {field: CREATED_AT, direction: ASC}) {
      nodes { number updatedAt }
      pageInfo { hasNextPage endCursor }
    }
  }
}
"""


class RateLimit(Exception):
    pass


def snapshot(owner, name, remaining):
    result = subprocess.run(
        [
            "gh",
            "api",
            "graphql",
            "--paginate",
            "--slurp",
            "-f",
            f"query={QUERY}",
            "-f",
            f"owner={owner}",
            "-f",
            f"name={name}",
        ],
        capture_output=True,
        timeout=remaining,
        check=False,
    )
    if result.returncode:
        error = (result.stderr + result.stdout).lower()
        if b"rate limit" in error or b"rate_limited" in error or b"http 429" in error:
            raise RateLimit
        raise ValueError("GitHub read failed")

    pages = json.loads(result.stdout)
    issues = {}
    for page in pages:
        nodes = page["data"]["repository"]["issues"]["nodes"]
        issues.update((node["number"], node["updatedAt"]) for node in nodes)
    branch = pages[-1]["data"]["repository"]["defaultBranchRef"]
    return branch, issues


def watch(repo, interval, timeout):
    owner, name = repo.split("/")
    deadline = time.monotonic() + timeout
    previous = None
    while (remaining := deadline - time.monotonic()) > 0:
        delay = interval
        try:
            branch, issues = snapshot(owner, name, remaining)
        except subprocess.TimeoutExpired:
            break
        except RateLimit:
            delay = max(interval, 300)
            print(f"GitHub rate limit. Retry in {delay}s if time remains.", file=sys.stderr)
        else:
            if previous is not None:
                old_branch, old_issues = previous
                if branch != old_branch:
                    head = f"{branch['name']} {branch['target']['oid']}" if branch else "(empty)"
                    print(f"{repo} head {head}", flush=True)
                for number, updated in issues.items():
                    if updated != old_issues.get(number):
                        print(f"{repo} issue #{number} {updated}", flush=True)
            previous = branch, issues
        time.sleep(max(0, min(delay, deadline - time.monotonic())))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", metavar="OWNER/REPO")
    parser.add_argument("--interval", type=int, default=60, help="seconds between polls (60)")
    parser.add_argument("--timeout", type=int, default=1800, help="total seconds to watch (1800)")
    args = parser.parse_args()
    if not re.fullmatch(r"[A-Za-z0-9-]+/[A-Za-z0-9_.-]+", args.repo):
        parser.error("expected OWNER/REPO")
    if min(args.interval, args.timeout) <= 0:
        parser.error("interval and timeout must be positive")
    try:
        watch(args.repo, args.interval, args.timeout)
    except (OSError, IndexError, KeyError, TypeError, ValueError):
        sys.exit("Cannot read repository metadata. Check gh authentication and repository access.")


if __name__ == "__main__":
    main()
