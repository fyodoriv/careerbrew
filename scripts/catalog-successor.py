#!/usr/bin/env -S uv run python
"""Build a frozen catalog successor from the current parser and main's active reference pair."""

from __future__ import annotations

import argparse
import ast
import hashlib
import json
import os
import re
import runpy
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = Path("xtask/tests/fixtures/capture")
ACTIONS = Path("xtask/src/capture_actions.rs")
HTTP = Path("xtask/src/capture_http.rs")
CONTROLS = Path("xtask/tests/support/http_controls.rs")
CLI_TEST = Path("crates/cbcli/tests/cli.rs")
MANIFEST = Path("docs/plans/2026-11-04-rust-activation-manifest.tsv")


def replace_once(text: str, old: str, new: str) -> str:
    if text.count(old) != 1:
        raise ValueError(f"expected one occurrence of {old.strip()[:100]!r}")
    return text.replace(old, new)


def reference(text: str) -> str:
    match = re.search(r'const REFERENCE: &str =\s*include_str!\(\s*"[^"]*/actions-reference-([a-z0-9-]+)\.json"', text)
    if not match:
        raise ValueError("cannot read active action reference")
    return match[1]


def cli_anchors(text: str) -> str:
    """Locate each CLI node and its call expressions within that function."""
    source = Path("src/careerbrew/cli.py").read_text()
    lines = source.splitlines()
    functions = {f"cli.{n.name}": n for n in ast.parse(source).body if isinstance(n, ast.FunctionDef)}
    rows = [line.split("\t") for line in text.splitlines()]
    nodes = {r[1] for r in rows if r[0] == "node" and r[3] == "src/careerbrew/cli.py"}
    for row in rows:
        if len(row) < 4 or row[1] not in nodes:
            continue
        node = functions[row[1]]
        if row[0] == "node":
            row[4] = str(node.lineno)
        elif row[0] in {"cross", "local", "unresolved"}:
            column = 2 if row[0] == "unresolved" else 3
            expr = row[column + 1]
            matches = [i + 1 for i in range(node.lineno - 1, node.end_lineno or node.lineno) if expr in lines[i]]
            if len(matches) != 1:
                raise ValueError(f"cannot locate unique activation anchor in {row[1]}: {expr}")
            row[column] = str(matches[0])
    return "".join("\t".join(row) + "\n" for row in rows)


def catalog_input(path: Path, base: str) -> str:
    """Take main's side only for competing generated values in a conflict hunk."""
    text = path.read_text()
    if not re.search(r"^<<<<<<< ", text, re.M):
        return text
    main_blob = subprocess.check_output(["git", "rev-parse", f"{base}:{path}"], text=True).strip()
    stages = subprocess.check_output(["git", "ls-files", "--unmerged", "--", str(path)], text=True)
    main_stages = [line.split()[2] for line in stages.splitlines() if line.split()[1] == main_blob and line.split()[2] in {"2", "3"}]
    if len(main_stages) != 1:
        raise ValueError(f"resolve {path}: cannot identify {base}'s side")
    main_side = 0 if main_stages == ["2"] else 1

    def neutral(fragment: str) -> str:
        fragment = re.sub(r"((?:actions|http)-reference-)[a-z0-9-]+-v[0-9]+(\.json)", r"\1<revision>\2", fragment)
        fragment = re.sub(r'("reference_revision"(?:\] != |:))"[a-z0-9-]+-v[0-9]+"', r'\1"<revision>"', fragment)
        if path in {ACTIONS, HTTP}:
            fragment = re.sub(r'"[0-9a-f]{64}"', '"<digest>"', fragment)
        if path == CLI_TEST:
            fragment = re.sub(r"((?:rows\.as_array\(\)\.unwrap\(\)\.len|out\.lines\(\)\.count)\(\), )\d+", r"\1<count>", fragment)
            fragment = re.sub(r"(\\n)\d+( action\(s\))", r"\1<count>\2", fragment)
        elif path == MANIFEST:
            fragment = re.sub(r"(?<=\t)\d+(?=\t|\n)", "<line>", fragment)
        elif path == Path("xtask/src/capture_data.rs"):
            fragment = re.sub(r"(m\.len\(\) != )\d+", r"\1<count>", fragment)
        return fragment

    def choose(match: re.Match[str]) -> str:
        ours, theirs = match.group(1, 2)
        ours = re.split(r"^\|{7} .*?\n", ours, maxsplit=1, flags=re.M)[0]
        if neutral(ours) != neutral(theirs):
            raise ValueError(f"resolve {path}: conflicting edits extend beyond catalog values")
        return (ours, theirs)[main_side]

    result = re.sub(r"^<<<<<<< [^\n]*\n(.*?)^=======\n(.*?)^>>>>>>> [^\n]*\n", choose, text, flags=re.M | re.S)
    if re.search(r"^(?:<<<<<<<|=======|>>>>>>>)", result, re.M):
        raise ValueError(f"resolve the remaining conflict in {path}")
    return result


def rebuild(name: str, base: str) -> dict[Path, str]:
    if not re.fullmatch("[a-z][a-z0-9]*(?:-[a-z0-9]+)*", name):
        raise ValueError("use a lowercase catalog name with letters, digits and hyphens")
    old = reference(subprocess.check_output(["git", "show", f"{base}:{ACTIONS}"], text=True))
    version = int(old.rsplit("-v", 1)[1]) + 1
    new = name if re.search(r"-v\d+$", name) else f"{name}-v{version}"
    if not new.endswith(f"-v{version}"):
        raise ValueError(f"the next catalog version after {old} is v{version}")
    if reference(catalog_input(ACTIONS, base)) != old:
        raise ValueError(f"start from {base}'s catalog inputs ({old}) and apply the parser change")

    before = [FIXTURES / f"{kind}-reference-{old}.json" for kind in ("actions", "http")]
    after = [FIXTURES / f"{kind}-reference-{new}.json" for kind in ("actions", "http")]
    if any(path.exists() for path in after):
        raise ValueError(f"successor {new} already exists")

    gen = runpy.run_path("scripts/gen-registry.py")
    registry = gen["export"]()
    rows = registry["rows"]
    if registry["meta"]["python"] != Path(".python-version").read_text().strip():
        raise ValueError("use the repository Python version (uv run)")
    routes = gen["ROUTES"].read_text()
    for line in routes.splitlines():
        if line.strip() and not line.startswith("#") and (len(line.split()) != 2 or line.split()[1] not in gen["ROUTE_VALUES"]):
            raise ValueError("resolve native route choices before rebuilding")
    outputs = {
        gen["REGISTRY"]: gen["render"](registry),
        gen["ROUTES"]: gen["render_routes"]([row["name"] for row in rows], gen["read_routes"](routes)),
        after[0]: json.dumps(rows, indent=1) + "\n",
    }
    previous_rows = json.loads(before[0].read_bytes())
    if previous_rows == rows:
        raise ValueError("the parser has no catalog changes")
    cases = json.loads(before[1].read_bytes())
    catalog_cases = [case for case in cases if case["path"] == "/api/actions" and case["body"].get("actions") == previous_rows]
    if len(catalog_cases) != 2:
        raise ValueError("expected two frozen HTTP catalog responses")
    for case in catalog_cases:
        case["body"]["actions"] = rows
        case["headers"]["content-length"] = str(len(json.dumps(case["body"]).encode()))
    outputs[after[1]] = json.dumps(cases, indent=2) + "\n"
    old_hash = [hashlib.sha256(path.read_bytes()).hexdigest() for path in before]
    new_hash = [hashlib.sha256(outputs[path].encode()).hexdigest() for path in after]

    # Move active pointers, then reinsert the predecessor into the historical lists.
    paths = [ACTIONS, HTTP, CONTROLS, CLI_TEST, Path("xtask/src/verify.rs"), Path("xtask/tests/verify.rs"), Path("tests/unit/test_hosted_ci.py")]
    for path in paths:
        source = catalog_input(path, base)
        if old not in source:
            raise ValueError(f"missing predecessor {old} in {path}")
        outputs[path] = source.replace(old, new)
    for i, path in enumerate([ACTIONS, HTTP]):
        outputs[path] = replace_once(outputs[path], old_hash[i], new_hash[i])
    for path in (ACTIONS, CONTROLS):
        for prev, successor in zip(before, after, strict=True):
            line = f'        "{successor}",\n'
            # Match the complete source-list row, excluding the indented pin tuples.
            outputs[path] = replace_once(outputs[path], "\n" + line, f'\n        "{prev}",\n' + line)
    pin = f'        (\n            "{after[0]}",\n            REFERENCE_SHA256,\n        ),'
    historical = "".join(f'        (\n            "{path}",\n            "{digest}",\n        ),\n' for path, digest in zip(before, old_hash, strict=True))
    outputs[ACTIONS] = replace_once(outputs[ACTIONS], old_hash[1], new_hash[1])
    outputs[ACTIONS] = replace_once(outputs[ACTIONS], pin, historical + pin)

    ignore = Path(".gitignore")
    outputs[ignore] = catalog_input(ignore, base)
    for prev, successor in zip(before, after, strict=True):
        outputs[ignore] = replace_once(outputs[ignore], f"!/{prev}\n", f"!/{prev}\n!/{successor}\n")
    old_n, n = len(previous_rows), len(rows)
    for label, a, b in [("len(), {});", old_n, n), ("out.lines().count(), {});", old_n + 1, n + 1), ("\\n{} action(s);", old_n, n)]:
        outputs[CLI_TEST] = replace_once(outputs[CLI_TEST], label.format(a), label.format(b))

    explicit = outputs[ACTIONS].split("for name in [", 1)[1].split("] {", 1)[0]
    source_paths = set(re.findall(r'^\s*"([^"]+)",$', explicit, re.M))
    source_paths.update(str(p) for p in Path("src/careerbrew").rglob("*.py"))
    data = Path("xtask/src/capture_data.rs")
    count_pattern = r"expected\.as_object\(\)\.is_none_or\(\|m\| m\.len\(\) != (\d+)\)"
    data_source = catalog_input(data, base)
    match = re.search(count_pattern, data_source)
    if not match:
        raise ValueError("cannot locate DATA source census")
    outputs[data] = replace_once(data_source, match[0], match[0].replace(match[1], str(len(source_paths))))
    outputs[MANIFEST] = cli_anchors(catalog_input(MANIFEST, base))
    for path in paths:
        if path.suffix == ".rs":
            outputs[path] = subprocess.run(["rustfmt", "--emit", "stdout", "--edition", "2021", "--config", "skip_children=true"], input=outputs[path], text=True, capture_output=True, check=True).stdout
    return outputs


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("name", help="topic slug, optionally with its next -vN suffix")
    parser.add_argument("--base", default="origin/main", help="main revision holding the predecessor (default: origin/main)")
    args = parser.parse_args()
    os.chdir(ROOT)
    sys.path.insert(0, str(ROOT / "src"))
    with tempfile.TemporaryDirectory() as home:
        os.environ["CAREERBREW_HOME"] = home
        outputs = rebuild(args.name, args.base)
        for path, content in outputs.items():
            if not path.exists() or path.read_text() != content:
                path.write_text(content)
                print(path.resolve().relative_to(ROOT))


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError) as exc:
        sys.exit(f"catalog-successor: {exc}")
