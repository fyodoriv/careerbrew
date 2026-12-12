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


def compose(previous: list[dict], folder: Path) -> list[dict]:
    """Apply reviewed action edits to one frozen predecessor, preserving its order."""
    if not folder.is_dir():
        raise ValueError("missing reviewed changes directory")
    rows = {row["name"]: row for row in previous}
    additions: dict[str, list[dict]] = {}
    for path in sorted(folder.glob("*.json")):
        edit = json.loads(path.read_bytes())
        name = path.stem
        if set(edit) != {"before", "after", "insert_after"} or edit["before"] != rows.get(name):
            raise ValueError(f"unexpected predecessor for {name}")
        after = edit["after"]
        if after is not None and after.get("name") != name:
            raise ValueError(f"action name differs from filename: {name}")
        anchor = edit["insert_after"]
        if name in rows and anchor is None:
            rows[name] = after
        elif name not in rows and after is not None and (anchor == "" or anchor in rows):
            additions.setdefault(anchor, []).append(after)
        else:
            raise ValueError(f"invalid insertion position for {name}")
    result = list(additions.get("", []))
    for name, row in rows.items():
        if row is not None:
            result.append(row)
        result.extend(additions.get(name, []))
    return result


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
    parser.add_argument("--changes", type=Path, help="directory of reviewed per-action edits")
    args = parser.parse_args()
    try:
        rows = json.loads(REGISTRY.read_bytes())["rows"]
        if args.changes is not None:
            previous, _ = pair(FIXTURES, args.predecessor)
            reviewed = compose(json.loads(previous.read_bytes()), args.changes)
            if reviewed != rows:
                raise ValueError("reviewed changes differ from registry rows or order")
            rows = reviewed
        generate(FIXTURES, args.predecessor, args.successor, rows, check=args.check)
    except (OSError, ValueError, KeyError) as exc:
        print(exc, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
