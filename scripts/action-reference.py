#!/usr/bin/env python3
"""Generate a frozen successor pair from the registry and a reviewed predecessor."""

import argparse
import hashlib
import json
import os
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
REGISTRY = ROOT / "crates/cbcli/registry/registry.json"


def pair(folder: Path, revision: str) -> tuple[Path, Path]:
    if not re.fullmatch(r"[a-z0-9]+(?:-[a-z0-9]+)*", revision):
        raise ValueError("expected a lowercase reference name")
    return folder / f"actions-reference-{revision}.json", folder / f"http-reference-{revision}.json"


def generate(folder: Path, before: str, after: str, rows: list[dict], *, check: bool) -> None:
    old_actions, old_http = pair(folder, before)
    new_actions, new_http = pair(folder, after)
    if before == after:
        raise ValueError("choose a new successor name")
    previous = json.loads(old_actions.read_bytes())
    if rows == previous:
        if new_actions.exists() or new_http.exists():
            raise ValueError("catalog unchanged; no successor expected")
        print("catalog unchanged; no successor needed")
        return

    http = json.loads(old_http.read_bytes())
    cases = [case for case in http if case["path"] == "/api/actions" and case["status"] == 200]
    if [case["name"] for case in cases] != ["actions", "localhost"]:
        raise ValueError("unexpected catalog response cases")
    for case in cases:
        if case["body"] != {"actions": previous}:
            raise ValueError("predecessor HTTP and action references disagree")
        case["body"]["actions"] = rows
        case["headers"]["content-length"] = str(len(json.dumps(case["body"]).encode()))

    outputs = {new_actions: (json.dumps(rows, indent=1) + "\n").encode(), new_http: (json.dumps(http, indent=2) + "\n").encode()}
    missing = {}
    for path, data in outputs.items():
        if path.exists():
            if path.read_bytes() != data:
                raise ValueError(f"frozen reference differs: {path.name}")
        elif check:
            raise ValueError(f"missing reference: {path.name}")
        else:
            missing[path] = data
    if missing:
        with tempfile.TemporaryDirectory(dir=folder) as staging:
            for path, data in missing.items():
                staged = Path(staging) / path.name
                staged.write_bytes(data)
                os.link(staged, path)
    for path, data in outputs.items():
        print(f"{hashlib.sha256(data).hexdigest()}  {path.name}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("predecessor")
    parser.add_argument("successor")
    parser.add_argument("--check", action="store_true", help="verify both files without writing")
    args = parser.parse_args()
    try:
        generate(FIXTURES, args.predecessor, args.successor, json.loads(REGISTRY.read_bytes())["rows"], check=args.check)
    except (OSError, ValueError, KeyError) as exc:
        print(exc, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
