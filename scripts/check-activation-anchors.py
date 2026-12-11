#!/usr/bin/env python3
"""Gate step `activation-anchors`: fail fast when a Python edit shifts a pinned activation line (#378).

Usage: python -I scripts/check-activation-anchors.py [<repo-root>]   (default: current directory)

Reads every `docs/plans/2026-11-04-rust-activation-*.tsv` table and checks each
node definition line and each cross, local, unresolved and data anchor against
its source file, matching `xtask/tests/activation_manifest.rs` without waiting
for a Rust build. Exit 0 when every anchor matches, 1 on any stale or invalid
row, 2 on a usage error or when no activation table exists.
"""

from __future__ import annotations

import sys
from dataclasses import dataclass
from pathlib import Path

TABLE_GLOB = "2026-11-04-rust-activation-*.tsv"


@dataclass(frozen=True)
class Node:
    symbol: str
    path: str
    line: int
    table: str
    row: int


@dataclass(frozen=True)
class Anchor:
    kind: str
    caller: str
    line: int
    expression: str
    table: str
    row: int


def _line_number(raw: str) -> int | None:
    if not raw.isascii() or not raw.isdigit():
        return None
    value = int(raw)
    return value if value > 0 else None


def _member(symbol: str) -> str:
    return symbol.rsplit(".", 1)[-1]


def _parse_table(path: Path, display: str, nodes: dict[str, Node], anchors: list[Anchor], findings: list[str]) -> bool:
    try:
        rows = path.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeError) as exc:
        findings.append(f"{display}: cannot read table ({type(exc).__name__})")
        return False
    header = rows[0].split("\t") if rows else []
    if len(header) != 3 or header[0] != "activation-manifest-v1" or not header[1].strip() or header[2] != "partial":
        findings.append(f"{display}:1: invalid activation-manifest-v1 header")
        return False
    for number, text in enumerate(rows[1:], start=2):
        if not text:
            continue
        fields = text.split("\t")
        kind = fields[0]
        if kind == "node" and len(fields) == 5:
            _, symbol, owner, source, raw_line = fields
            line = _line_number(raw_line)
            if "." not in symbol or not owner or not source or line is None:
                findings.append(f"{display}:{number}: invalid node row")
                continue
            if symbol in nodes:
                first = nodes[symbol]
                findings.append(f"{display}:{number}: duplicate node {symbol} (first in {first.table}:{first.row})")
                continue
            nodes[symbol] = Node(symbol, source, line, display, number)
        elif kind in {"cross", "local"} and len(fields) == 5:
            _, caller, target, raw_line, expression = fields
            line = _line_number(raw_line)
            if not caller or not target or not expression or line is None:
                findings.append(f"{display}:{number}: invalid {kind} row")
                continue
            anchors.append(Anchor(kind, caller, line, expression, display, number))
        elif kind == "unresolved" and len(fields) == 5:
            _, caller, raw_line, expression, reason = fields
            line = _line_number(raw_line)
            if not caller or not expression or not reason or line is None:
                findings.append(f"{display}:{number}: invalid unresolved row")
                continue
            anchors.append(Anchor(kind, caller, line, expression, display, number))
        elif kind == "data" and len(fields) == 6:
            _, artifact, access, caller, raw_line, expression = fields
            line = _line_number(raw_line)
            if not artifact or access not in {"read", "write"} or not caller or not expression or line is None:
                findings.append(f"{display}:{number}: invalid data row")
                continue
            anchors.append(Anchor(kind, caller, line, expression, display, number))
        else:
            findings.append(f"{display}:{number}: invalid row")
    return True


def _read_lines(root: Path, relative: str, cache: dict[str, list[str] | None]) -> list[str] | None:
    if relative in cache:
        return cache[relative]
    candidate = root / relative
    lines: list[str] | None = None
    if candidate.is_file() and not candidate.is_symlink():
        try:
            lines = candidate.read_text(encoding="utf-8").splitlines()
        except (OSError, UnicodeError):
            lines = None
    cache[relative] = lines
    return lines


def _nearest_line(lines: list[str], needle: str, expected: int) -> int | None:
    matches = [index for index, text in enumerate(lines, start=1) if needle in text]
    if not matches:
        return None
    return min(matches, key=lambda index: (abs(index - expected), index))


def _check_declaration(node: Node, lines: list[str] | None, findings: list[str]) -> bool:
    where = f"{node.table}:{node.row}: node {node.symbol}"
    if lines is None:
        findings.append(f"{where}: source file {node.path} is missing or not UTF-8")
        return False
    declaration = f"def {_member(node.symbol)}("
    if 1 <= node.line <= len(lines) and lines[node.line - 1].lstrip().startswith(declaration):
        return True
    found = next((index for index, text in enumerate(lines, start=1) if text.lstrip().startswith(declaration)), None)
    hint = f" (declaration moved to {node.path}:{found})" if found is not None else ""
    findings.append(f"{where}: {node.path}:{node.line} does not declare '{declaration}'{hint}")
    return False


def _check_anchor(anchor: Anchor, node: Node, lines: list[str], declared: bool, findings: list[str]) -> None:
    where = f"{anchor.table}:{anchor.row}: {anchor.kind} {anchor.caller}"
    if not 1 <= anchor.line <= len(lines):
        findings.append(f"{where}: {node.path}:{anchor.line} is out of range (file has {len(lines)} lines)")
        return
    text = lines[anchor.line - 1]
    if anchor.expression not in text:
        found = _nearest_line(lines, anchor.expression, anchor.line)
        hint = f" (expression moved to {node.path}:{found})" if found is not None else ""
        findings.append(f"{where}: {node.path}:{anchor.line} does not contain {anchor.expression!r}{hint}")
        return
    if not declared:
        return
    if anchor.line < node.line:
        if anchor.line + 1 != node.line or not anchor.expression.startswith("@"):
            findings.append(f"{where}: {node.path}:{anchor.line} precedes {node.symbol} without being its decorator")
        return
    declaration = lines[node.line - 1]
    indent = len(declaration) - len(declaration.lstrip())
    for body in lines[node.line : anchor.line]:
        stripped = body.lstrip()
        if stripped and not stripped.startswith("#") and len(body) - len(stripped) <= indent:
            findings.append(f"{where}: {node.path}:{anchor.line} is outside its function")
            return


def check(root: Path) -> tuple[int, int, list[str]] | None:
    plans = root / "docs" / "plans"
    tables = sorted(plans.glob(TABLE_GLOB)) if plans.is_dir() else []
    if not tables:
        return None
    nodes: dict[str, Node] = {}
    anchors: list[Anchor] = []
    findings: list[str] = []
    for table in tables:
        _parse_table(table, table.relative_to(root).as_posix(), nodes, anchors, findings)
    cache: dict[str, list[str] | None] = {}
    declared: dict[str, bool] = {}
    for symbol, node in nodes.items():
        lines = _read_lines(root, node.path, cache)
        declared[symbol] = _check_declaration(node, lines, findings)
    for anchor in anchors:
        node = nodes.get(anchor.caller)
        if node is None:
            findings.append(f"{anchor.table}:{anchor.row}: {anchor.kind} caller {anchor.caller} has no node row")
            continue
        lines = cache[node.path]
        if lines is not None:
            _check_anchor(anchor, node, lines, declared[node.symbol], findings)
    checked = len(nodes) + len(anchors)
    return checked, len(tables), findings


def main(argv: list[str]) -> int:
    if len(argv) > 1:
        print("usage: check-activation-anchors.py [<repo-root>]", file=sys.stderr)
        return 2
    root = Path(argv[0]) if argv else Path.cwd()
    result = check(root)
    if result is None:
        print(f"check-activation-anchors: no {TABLE_GLOB} tables under {root / 'docs' / 'plans'}", file=sys.stderr)
        return 2
    checked, table_count, findings = result
    for finding in findings:
        print(finding, file=sys.stderr)
    if findings:
        print(
            f"check-activation-anchors: {len(findings)} finding(s); refresh the pinned lines in docs/plans/{TABLE_GLOB} (docs/rust-migration.md#source-map-refresh-rule)",
            file=sys.stderr,
        )
        return 1
    print(f"check-activation-anchors: {checked} anchors verified across {table_count} tables")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
