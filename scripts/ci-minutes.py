"""Measure hosted runner time by PR push (branch and head SHA). See docs/ci.md."""

import argparse
import json
import subprocess
from collections import defaultdict
from datetime import datetime
from statistics import median


def gh(*args):
    return json.loads(subprocess.check_output(["gh", *args], timeout=90))


def pushes(before, after, count):
    fields = "headBranch,headSha,createdAt,updatedAt,workflowName,databaseId,status"
    window = f"<={before}" if before else f">{after}"
    runs = gh("run", "list", "--event", "pull_request", "--created", window, "--limit", "200", "--json", fields)
    if after and len(runs) == 200:
        raise SystemExit("The start of the after window may be truncated. Narrow the query before comparing.")
    groups = defaultdict(list)
    for run in sorted(runs, key=lambda r: r["createdAt"], reverse=bool(before)):
        groups[run["headBranch"], run["headSha"]].append(run)
    sample = [group for group in groups.values() if any(r["workflowName"] == "CI" for r in group)]
    if before:
        sample = [group for group in sample if all(r["status"] == "completed" and r["updatedAt"] <= before for r in group)]
    sample = sample[:count]
    if len(sample) != count or any(r["status"] != "completed" for group in sample for r in group):
        raise SystemExit(f"Need {count} complete pushes. Wait for this window to finish.")
    return sample


def measure(group):
    costs = defaultdict(list)
    for run in group:
        name = run["workflowName"]
        jobs = gh("run", "view", str(run["databaseId"]), "--json", "jobs")["jobs"]
        for job in jobs:
            if job["conclusion"] == "skipped" or not job["steps"]:
                continue
            elapsed = datetime.fromisoformat(job["completedAt"]) - datetime.fromisoformat(job["startedAt"])
            costs[name].append(elapsed.total_seconds() / 60)
    return costs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    window = parser.add_mutually_exclusive_group(required=True)
    window.add_argument("--before", help="last pushes through this UTC timestamp")
    window.add_argument("--after", help="first pushes after this UTC timestamp")
    parser.add_argument("--count", type=int, default=20)
    args = parser.parse_args()
    if args.count < 1:
        parser.error("count must be positive")
    rows = []
    for group in pushes(args.before, args.after, args.count):
        row = measure(group)
        print(group[0]["headSha"][:12], *(f"{name}={len(times)} jobs/{sum(times):.3f} min" for name, times in sorted(row.items())), flush=True)
        rows.append(row)
    print(f"{len(rows)} pushes, medians including cancellations")
    for name in sorted(set().union(*rows)):
        print(f"{name}: {median(len(row[name]) for row in rows):g} jobs, {median(sum(row[name]) for row in rows):.3f} job-minutes")
    print(f"Total: {median(sum(map(sum, row.values())) for row in rows):.3f} job-minutes")


if __name__ == "__main__":
    main()
