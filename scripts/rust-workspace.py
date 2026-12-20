#!/usr/bin/env python3
# rust-tooling: reads Cargo's graph for the Rust gate and ships nothing.
"""Select Rust PR checks and verify the workspace layers without compiling a tool."""

import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path


class Workspace:
    def __init__(self):
        metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--format-version", "1"]))
        root = Path(metadata["workspace_root"])
        members = set(metadata["workspace_members"])
        packages = [package for package in metadata["packages"] if package["id"] in members]
        roots = {Path(package["manifest_path"]).parent: package["name"] for package in packages}
        if not packages or any(not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_-]*", name) for name in roots.values()):
            raise ValueError("invalid Cargo workspace package names")
        self.owners = {folder.relative_to(root): name for folder, name in roots.items()}
        self.reverse = {name: set() for name in roots.values()}
        self.edges = set()
        self.external_paths = False
        for package in packages:
            # Cargo lists every declaration, including inactive optional,
            # target-specific, dev, and build dependencies.
            for dependency in package["dependencies"]:
                path = dependency.get("path")
                if path is None:
                    continue
                name = roots.get(Path(path))
                if name is None:
                    self.external_paths = True
                    continue
                self.edges.add((package["name"], name))
                self.reverse[name].add(package["name"])

    def dependents(self, seeds):
        affected = set(seeds)
        pending = list(affected)
        while pending:
            for dependent in self.reverse[pending.pop()] - affected:
                pending.append(dependent)
                affected.add(dependent)
        return affected

    def owner(self, path):
        # The web crate embeds CLI registry files directly, outside Cargo's graph.
        if path.is_relative_to("crates/cbcli/registry"):
            return None
        return next((self.owners[parent] for parent in path.parents if parent != Path(".") and parent in self.owners), None)

    def affected(self, base):
        if self.external_paths:
            return self.all_packages("path dependencies outside the workspace")
        if not re.fullmatch(r"[0-9a-f]{40}", base):
            return self.all_packages("invalid PR base")
        try:
            subprocess.run(["git", "merge-base", "--is-ancestor", base, "HEAD"], check=True, stderr=subprocess.DEVNULL)
            # With renames disabled, both the old and new paths must have owners.
            diff = subprocess.check_output(
                ["git", "diff", "--no-renames", "--no-ext-diff", "--no-textconv", "--name-only", "-z", base, "HEAD", "--"],
                stderr=subprocess.DEVNULL,
            )
        except subprocess.CalledProcessError:
            return self.all_packages("PR base or diff unavailable")
        owners = {self.owner(Path(os.fsdecode(path))) for path in diff.split(b"\0") if path}
        if not owners or None in owners:
            return self.all_packages("diff has shared or unowned inputs or is empty")
        selected = self.dependents(owners)
        print(f"affected crates: {len(selected)}/{len(self.reverse)}", file=sys.stderr)
        return " ".join(sorted(selected))

    def all_packages(self, reason):
        count = len(self.reverse)
        print(f"affected crates: {count}/{count} ({reason})", file=sys.stderr)
        return "all"

    def check_layers(self):
        levels = {}
        errors = []
        policy = json.loads(Path("config/rust-layers.json").read_text(encoding="utf-8"))
        for level, names in enumerate(policy["layers"]):
            for name in names:
                if name in levels:
                    errors.append(f"duplicate: {name}")
                levels[name] = level
        for name in sorted(self.reverse.keys() - levels.keys()):
            errors.append(f"missing: {name}")
        for name in sorted(levels.keys() - self.reverse.keys()):
            errors.append(f"unknown: {name}")

        for consumer, dependency in sorted(self.edges):
            print(f"{consumer} -> {dependency}")
            if consumer in levels and dependency in levels and levels[consumer] < levels[dependency]:
                errors.append(f"layer violation: {consumer} -> {dependency}")

        # Sort first so ties produce the same report in every checkout.
        counts = {name: len(self.dependents([name])) - 1 for name in sorted(self.reverse)}
        widest = max(counts, key=counts.__getitem__)
        print(f"widest crate: {widest} ({counts[widest]} reverse dependencies)")
        for error in errors:
            print(error, file=sys.stderr)
        return bool(errors)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("layers")
    commands.add_parser("affected").add_argument("base", help="base SHA for the checked-out PR merge commit")
    args = parser.parse_args()

    try:
        workspace = Workspace()
        if args.command == "layers":
            return workspace.check_layers()
        print(workspace.affected(args.base))
        return 0
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError, TypeError) as error:
        print(f"Rust workspace: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
