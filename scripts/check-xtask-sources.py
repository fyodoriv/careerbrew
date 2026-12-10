#!/usr/bin/env python3
"""Report Rust sources the xtask allowlist would leave out of a commit."""

import os
import subprocess
import sys


def main() -> int:
    listing = subprocess.run(
        ["git", "ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--", "xtask/src", "xtask/tests"],
        stdout=subprocess.PIPE,
        check=True,
    )
    ignored = [os.fsdecode(path) for path in listing.stdout.split(b"\0") if path.endswith(b".rs")]
    if not ignored:
        return 0
    print("Ignored xtask Rust sources. For each intended source, add its rule to .gitignore and stage the file:", file=sys.stderr)
    for path in ignored:
        if not path.isprintable():
            print(f"Rename the file with non-printable characters first: {ascii(path)}", file=sys.stderr)
            continue
        literal = "".join("\\" + char if char in "\\*?[]" else char for char in path)
        print(f"!/{literal}", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
