#!/usr/bin/env python3
"""Stop a commit that the hosted native part would refuse.

Two checks: no Rust source or Cargo.toml under crates/ or xtask/ is ignored by
Git, and each added file that the migration inventory covers has a row.
"""

import csv
import io
import os
import re
import subprocess
import sys

RULE = "xtask/src/inventory.rs"
FRAGMENT_EXAMPLE = "<your-change>.csv"


def git(*args: str) -> str:
    out = subprocess.run(["git", *args], stdout=subprocess.PIPE, check=True).stdout
    return os.fsdecode(out)


def paths(*args: str) -> list[str]:
    return [path for path in git(*args).split("\0") if path]


def staged(files: list[str]) -> list[str]:
    """The staged text of each file, through one Git process: there are hundreds."""
    request = b"".join(b":" + os.fsencode(path) + b"\n" for path in files)
    out = io.BytesIO(subprocess.run(["git", "cat-file", "--batch"], input=request, stdout=subprocess.PIPE, check=True).stdout)
    texts = []
    for _ in files:
        size = int(out.readline().split()[2])
        texts.append(out.read(size).decode("utf-8"))
        out.read(1)
    return texts


def shown(path: str) -> str:
    return path if path.isprintable() else ascii(path)


def is_ignored(path: str) -> bool:
    return subprocess.run(["git", "check-ignore", "-q", "--no-index", "--", path]).returncode == 0


def allow_lines(path: str) -> list[str]:
    """The .gitignore lines that admit one file, parent directories first."""

    def literal(text: str) -> str:
        return "".join("\\" + char if char in "\\*?[]" else char for char in text)

    parts = path.split("/")
    lines: list[str] = []
    for end in range(1, len(parts)):
        parent = "/".join(parts[:end])
        # Below an ignored directory, each level needs its own pair of rules.
        if lines or is_ignored(parent):
            lines += [f"!/{literal(parent)}/", f"/{literal(parent)}/*"]
    return [*lines, f"!/{literal(path)}"]


def hidden_sources() -> bool:
    ignored = paths(
        "ls-files",
        "-z",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--",
        "crates",
        "xtask",
        ":(exclude,glob)**/target/**",
    )
    ignored = [p for p in ignored if p.endswith(".rs") or p.rsplit("/", 1)[-1] == "Cargo.toml"]
    for path in ignored:
        if not path.isprintable():
            print(f"Rename the file with non-printable characters first: {ascii(path)}", file=sys.stderr)
            continue
        print(f"Git ignores {path}. Add to .gitignore, then stage both:", file=sys.stderr)
        for line in allow_lines(path):
            print(line, file=sys.stderr)
    return bool(ignored)


def constant(rule: str, name: str) -> list[str]:
    """The strings of one constant in the inventory check, so both use one rule."""
    found = re.search(rf"^const {name}: [^=]+=([^;]+);", rule, re.MULTILINE)
    values = re.findall(r'"([^"]*)"', found.group(1)) if found else []
    if not values:
        sys.exit(f"check-commit-files: cannot read {name} from {RULE}; update this script")
    return values


def missing_rows() -> bool:
    added = paths("diff", "--cached", "--name-only", "--diff-filter=A", "--no-renames", "-z")
    if not added or not os.path.exists(RULE):
        return False
    with open(RULE, encoding="utf-8") as source:
        rule = source.read()
    inventory = constant(rule, "INVENTORY")[0]
    fragments = constant(rule, "FRAGMENTS")[0]
    config = set(constant(rule, "NATIVE_CONFIG"))
    extensions = tuple(constant(rule, "SOURCE_EXTENSIONS"))
    modes = {}
    for entry in paths("ls-files", "--stage", "-z"):
        metadata, path = entry.split("\t", 1)
        modes[path] = metadata.split(" ", 1)[0]
    covered = [p for p in added if modes.get(p) == "100755" or p in config or p.endswith(extensions)]
    if not covered:
        return False
    tables = [path for path in modes if path == inventory or (path.startswith(fragments) and path.endswith(".csv") and "/" not in path[len(fragments) :])]
    named = {row[0] for text in staged(tables) for row in csv.reader(io.StringIO(text)) if row}
    missing = [p for p in covered if p not in named]
    for path in missing:
        row = io.StringIO()
        kind = ("keep-native", "rust-00") if path.endswith((".rs", ".toml", ".lock")) else ("port", "rust-27")
        csv.writer(row, lineterminator="").writerow([path, *kind, "What this file does"])
        print(f"No inventory row names {shown(path)}.", file=sys.stderr)
        print(f"Add this row to {fragments}{FRAGMENT_EXAMPLE} (no header), then stage it:", file=sys.stderr)
        print(shown(row.getvalue()), file=sys.stderr)
    return bool(missing)


def main() -> int:
    os.chdir(git("rev-parse", "--show-toplevel").rstrip("\n"))
    # Run both, so one commit attempt reports every problem.
    failed = [hidden_sources(), missing_rows()]
    return 1 if any(failed) else 0


if __name__ == "__main__":
    sys.exit(main())
