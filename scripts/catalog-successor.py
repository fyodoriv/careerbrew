#!/usr/bin/env python3
"""Freeze the CLI catalog, or rebuild a branch's frozen pair during a merge from main."""

import argparse
import fcntl
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = Path("xtask/tests/fixtures/capture")
CHAIN = FIXTURES / "catalog-chain.in"
NAME = r"[a-z0-9]+(?:-[a-z0-9]+)*"
ROW = re.compile(rf'    \("({NAME})", "([0-9a-f]{{64}})", "([0-9a-f]{{64}})", (\d+), (\d+)\),')


@dataclass(frozen=True)
class Reference:
    name: str
    actions_hash: str
    http_hash: str
    count: int
    python_sources: int

    def row(self):
        return f'    ("{self.name}", "{self.actions_hash}", "{self.http_hash}", {self.count}, {self.python_sources}),'

    def paths(self):
        return [FIXTURES / f"{kind}-reference-{self.name}.json" for kind in ("actions", "http")]

    def read_pair(self, commit=None):
        data = [subprocess.check_output(["git", "show", f"{commit}:{path}"]) if commit else path.read_bytes() for path in self.paths()]
        if [digest(item) for item in data] != [self.actions_hash, self.http_hash]:
            raise ValueError(f"frozen bytes differ for {self.name}")
        return [json.loads(item) for item in data]


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read_chain(text):
    lines = text.splitlines()
    if lines[:1] != ["catalog!("] or lines[-1:] != [");"] or len(lines) < 3:
        raise ValueError("invalid catalog chain")
    refs = []
    for line in lines[1:-1]:
        match = ROW.fullmatch(line)
        if not match:
            raise ValueError("invalid catalog chain entry")
        name, actions, http, count, sources = match.groups()
        refs.append(Reference(name, actions, http, int(count), int(sources)))
    if len({ref.name for ref in refs}) != len(refs):
        raise ValueError("duplicate catalog name")
    return refs


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def revision(ref):
    result = subprocess.run(["git", "rev-parse", "--verify", "--quiet", ref], capture_output=True, text=True)
    return result.stdout.strip() if result.returncode == 0 else None


def branch_inputs():
    upstream = revision("refs/remotes/origin/main") or revision("refs/heads/main")
    if not upstream:
        raise ValueError("fetch main before rebuilding")
    merge = revision("MERGE_HEAD")
    if merge and merge != upstream:
        raise ValueError("the in-progress merge must come from the current main revision")
    ancestor = git("merge-base", "HEAD", upstream)
    base = read_chain(git("show", f"{ancestor}:{CHAIN}"))
    branch = read_chain(git("show", f"HEAD:{CHAIN}"))
    main = read_chain(git("show", f"{upstream}:{CHAIN}"))
    if branch[1:] != base or len(main) <= len(base) or main[-len(base) :] != base:
        raise ValueError("expected one committed branch successor and newer successors on main")
    if branch[0].name in {ref.name for ref in main}:
        raise ValueError("main already uses this successor name")
    if not merge:
        if git("status", "--porcelain"):
            raise ValueError("commit the branch changes before rebuilding")
        status = subprocess.run(["git", "merge", "--no-ff", "--no-commit", upstream]).returncode
        if status not in (0, 1) or revision("MERGE_HEAD") != upstream:
            raise ValueError("could not start the merge from main")
    unresolved = set(git("diff", "--name-only", "--diff-filter=U").splitlines())
    if unresolved != {str(CHAIN)}:
        raise ValueError("resolve and stage feature conflicts, regenerate the registry, and leave catalog-chain.in conflicted before retrying")
    if git("diff", "--name-only", "--", "crates/cbcli/registry/registry.json"):
        raise ValueError("stage the merged registry before rebuilding")
    return main, branch[0], base[0]


def live_catalog():
    with tempfile.TemporaryDirectory() as home:
        env = {"HOME": home, "CAREERBREW_HOME": home, "CAREERBREW_EVENTS": "off", "CAREERBREW_TELEMETRY": "0", "PATH": os.defpath, "PYTHONPATH": str(ROOT / "src"), "PYTHONDONTWRITEBYTECODE": "1"}
        return subprocess.check_output([sys.executable, "-c", "from careerbrew.cli import main; raise SystemExit(main(['actions', '--json']))"], cwd=ROOT, env=env)


def by_name(rows):
    items = {row["name"]: row for row in rows}
    if len(items) != len(rows):
        raise ValueError("duplicate action name")
    return items


def check_merged_rows(base, branch, main, live):
    base, branch, main, live = map(by_name, (base, branch, main, live))
    for key in base.keys() | branch.keys() | main.keys():
        before, ours, theirs = (rows.get(key) for rows in (base, branch, main))
        if ours == before:
            expected = theirs
        elif theirs == before or theirs == ours:
            expected = ours
        else:
            continue  # The feature merge owns edits made on both sides.
        if live.get(key) != expected:
            raise ValueError("merged registry lost an action change; rebuild the registry and retry")


def generate(name, rebase):
    if rebase:
        chain, feature, base = branch_inputs()
        name = feature.name
    else:
        chain = read_chain(CHAIN.read_text())
    if not name or not re.fullmatch(NAME, name) or name in {ref.name for ref in chain}:
        raise ValueError("use a new lowercase catalog name, with words separated by hyphens")
    old, http = chain[0].read_pair()
    raw = live_catalog()
    rows = json.loads(raw)
    if not isinstance(rows, list) or not rows or rows == old:
        raise ValueError("expected a changed, nonempty catalog; regenerate the action registry first")
    by_name(rows)
    if rebase:
        check_merged_rows(base.read_pair()[0], feature.read_pair("HEAD")[0], old, rows)
    for index in (0, 4):
        case = http[index]
        if case["body"]["actions"] != old:
            raise ValueError(f"HTTP case {index} differs from the predecessor catalog")
        case["body"]["actions"] = rows
        case["headers"]["content-length"] = str(len(json.dumps(case["body"]).encode()))
    http_bytes = (json.dumps(http, indent=2) + "\n").encode()
    sources = sum(1 for path in (ROOT / "src/careerbrew").rglob("*.py") if path.is_file())
    ref = Reference(name, digest(raw), digest(http_bytes), len(rows), sources)
    paths = ref.paths()
    manifest = "\n".join(["catalog!(", ref.row(), *(item.row() for item in chain), ");", ""])
    outputs = dict(zip([*paths, CHAIN], [raw, http_bytes, manifest.encode()], strict=True))
    for path in paths:
        if rebase:
            original = subprocess.check_output(["git", "show", f"HEAD:{path}"])
            indexed = subprocess.check_output(["git", "show", f":{path}"])
            available = path.is_file() and path.read_bytes() in (original, outputs[path]) and indexed == original
        else:
            available = not git("ls-files", "--", str(path)) and (not path.exists() or path.read_bytes() == outputs[path])
        if path.is_symlink() or not available:
            raise ValueError(f"refusing to overwrite {path.name}")
    # Publish the pointer last. Identical files from an interrupted first run can be reused.
    with tempfile.TemporaryDirectory(dir=FIXTURES) as scratch:
        for path, data in outputs.items():
            (Path(scratch) / path.name).write_bytes(data)
        for path in outputs:
            os.replace(Path(scratch) / path.name, path)
    if rebase:
        git("add", "--", *map(str, outputs))
    print(f"{name}: {len(rows)} actions, HTTP cases 0 and 4, predecessor {chain[0].name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("name", nargs="?")
    mode.add_argument("--rebase", action="store_true")
    args = parser.parse_args()
    os.chdir(ROOT)
    try:
        directory = os.open(FIXTURES, os.O_RDONLY)
        try:
            fcntl.flock(directory, fcntl.LOCK_EX | fcntl.LOCK_NB)
            generate(args.name, args.rebase)
        finally:
            os.close(directory)
    except (ValueError, OSError, KeyError, IndexError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"catalog-successor: {error}\n")


if __name__ == "__main__":
    main()
