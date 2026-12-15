#!/usr/bin/env python3
"""Gate step `activation-anchors`: fail fast when a Python edit moves a pinned activation anchor (#378, #934).

Usage: python -I scripts/check-activation-anchors.py [<repo-root>]   (default: current directory)

Reads every `docs/plans/2026-11-04-rust-activation-*.tsv` table. A node row names a
function and its source file; the function must be declared exactly once there. Each
cross, local, unresolved and data row pins its expression at an offset from that
declaration line (`-1` is the decorator right above it, `0` the `def` line). So an edit
anywhere else in the file changes no row; only an edit inside the function, above the
anchor, does. Matches `xtask/tests/activation_manifest.rs` without waiting for a Rust
build. Exit 0 when every anchor matches, 1 on any stale or invalid row, 2 on a usage
error or when no activation table exists.
"""

from __future__ import annotations

import sys
from dataclasses import dataclass
from pathlib import Path

TABLE_GLOB = "2026-11-04-rust-activation-*.tsv"
VERSION = "activation-manifest-v2"
SOURCE_PREFIX = "src/careerbrew/"


@dataclass(frozen=True)
class Node:
    symbol: str
    path: str
    table: str
    row: int


@dataclass(frozen=True)
class Anchor:
    kind: str
    caller: str
    offset: int
    expression: str
    table: str
    row: int


def _offset(raw: str) -> int | None:
    """An offset cell holds one canonical integer: `-1`, `0`, `12`. No sign for a positive value, no leading zero."""
    digits = raw[1:] if raw.startswith("-") else raw
    if not digits.isascii() or not digits.isdigit() or str(int(raw)) != raw:
        return None
    return int(raw)


def _member(node: Node) -> list[str] | None:
    """The function name, or the class and method name, that the node's source file must declare."""
    if not node.path.startswith(SOURCE_PREFIX) or not node.path.endswith(".py"):
        return None
    module = node.path[len(SOURCE_PREFIX) : -len(".py")].replace("/", ".")
    if not node.symbol.startswith(module + "."):
        return None
    parts = node.symbol[len(module) + 1 :].split(".")
    if not all(parts) or len(parts) > 2 or (len(parts) == 2 and not ("A" <= parts[0][0] <= "Z")):
        return None
    return parts


def _indent(text: str) -> int:
    return len(text) - len(text.lstrip())


def _block_end(lines: list[str], start: int) -> int:
    """The last line (1-based) of the block that the declaration at line `start` opens."""
    indent = _indent(lines[start - 1])
    end = start
    for number in range(start + 1, len(lines) + 1):
        stripped = lines[number - 1].lstrip()
        if not stripped or stripped.startswith("#"):
            continue
        if _indent(lines[number - 1]) <= indent:
            break
        end = number
    return end


def _declarations(parts: list[str], lines: list[str]) -> list[int]:
    """Each line (1-based) that declares the function: at the left margin, or inside its class for a method."""
    declaration = f"def {parts[-1]}("
    if len(parts) == 1:
        return [number for number, text in enumerate(lines, start=1) if text.startswith(declaration)]
    owners = [number for number, text in enumerate(lines, start=1) if text.startswith((f"class {parts[0]}(", f"class {parts[0]}:"))]
    found: list[int] = []
    for owner in owners:
        found += [number for number in range(owner + 1, _block_end(lines, owner) + 1) if lines[number - 1].lstrip().startswith(declaration)]
    return found


def _parse_table(path: Path, display: str, nodes: dict[str, Node], anchors: list[Anchor], findings: list[str]) -> bool:
    try:
        rows = path.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeError) as exc:
        findings.append(f"{display}: cannot read table ({type(exc).__name__})")
        return False
    header = rows[0].split("\t") if rows else []
    if len(header) != 3 or header[0] != VERSION or not header[1].strip() or header[2] != "partial":
        findings.append(f"{display}:1: invalid {VERSION} header")
        return False
    for number, text in enumerate(rows[1:], start=2):
        if not text:
            continue
        fields = text.split("\t")
        kind = fields[0]
        if kind == "node" and len(fields) == 4:
            _, symbol, owner, source = fields
            if "." not in symbol or not owner or not source:
                findings.append(f"{display}:{number}: invalid node row")
                continue
            if symbol in nodes:
                first = nodes[symbol]
                findings.append(f"{display}:{number}: duplicate node {symbol} (first in {first.table}:{first.row})")
                continue
            nodes[symbol] = Node(symbol, source, display, number)
        elif kind in {"cross", "local"} and len(fields) == 5:
            _, caller, target, raw_offset, expression = fields
            offset = _offset(raw_offset)
            if not caller or not target or not expression or offset is None:
                findings.append(f"{display}:{number}: invalid {kind} row")
                continue
            anchors.append(Anchor(kind, caller, offset, expression, display, number))
        elif kind == "unresolved" and len(fields) == 5:
            _, caller, raw_offset, expression, reason = fields
            offset = _offset(raw_offset)
            if not caller or not expression or not reason or offset is None:
                findings.append(f"{display}:{number}: invalid unresolved row")
                continue
            anchors.append(Anchor(kind, caller, offset, expression, display, number))
        elif kind == "data" and len(fields) == 6:
            _, artifact, access, caller, raw_offset, expression = fields
            offset = _offset(raw_offset)
            if not artifact or access not in {"read", "write"} or not caller or not expression or offset is None:
                findings.append(f"{display}:{number}: invalid data row")
                continue
            anchors.append(Anchor(kind, caller, offset, expression, display, number))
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


def _find_declaration(node: Node, lines: list[str] | None, findings: list[str]) -> int | None:
    """The line (1-based) that declares the node's function, or None with a finding."""
    where = f"{node.table}:{node.row}: node {node.symbol}"
    if lines is None:
        findings.append(f"{where}: source file {node.path} is missing or not UTF-8")
        return None
    parts = _member(node)
    if parts is None:
        findings.append(f"{where}: {node.path} cannot own this symbol")
        return None
    found = _declarations(parts, lines)
    if len(found) == 1:
        return found[0]
    declaration = f"def {parts[-1]}("
    place = f"in class {parts[0]}" if len(parts) == 2 else "at the left margin"
    seen = f"{len(found)} times (lines {', '.join(map(str, found))})" if found else "nowhere"
    findings.append(f"{where}: {node.path} must declare '{declaration}' once {place}; found {seen}")
    return None


def _moved_hint(anchor: Anchor, node: Node, lines: list[str], declared: int) -> str:
    """Where the expression is now inside the function, as the offset to type into the row."""
    first = declared - 1 if declared > 1 and lines[declared - 2].lstrip().startswith("@") else declared
    numbers = [number for number in range(first, _block_end(lines, declared) + 1) if anchor.expression in lines[number - 1]]
    if not numbers:
        return ""
    expected = declared + anchor.offset
    found = min(numbers, key=lambda number: (abs(number - expected), number))
    return f" (expression is at {node.path}:{found}: set the offset to {found - declared})"


def _check_anchor(anchor: Anchor, node: Node, lines: list[str], declared: int, findings: list[str]) -> None:
    where = f"{anchor.table}:{anchor.row}: {anchor.kind} {anchor.caller}"
    line = declared + anchor.offset
    if not 1 <= line <= len(lines) or anchor.expression not in lines[line - 1]:
        hint = _moved_hint(anchor, node, lines, declared)
        findings.append(f"{where}: {node.path}:{line} (offset {anchor.offset} from the declaration at line {declared}) does not contain {anchor.expression!r}{hint}")
        return
    if anchor.offset < 0:
        if anchor.offset != -1 or not anchor.expression.startswith("@"):
            findings.append(f"{where}: {node.path}:{line} precedes {node.symbol} without being its decorator")
        return
    indent = _indent(lines[declared - 1])
    for body in lines[declared:line]:
        stripped = body.lstrip()
        if stripped and not stripped.startswith("#") and _indent(body) <= indent:
            findings.append(f"{where}: {node.path}:{line} is outside its function")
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
    declared: dict[str, int | None] = {}
    for symbol, node in nodes.items():
        lines = _read_lines(root, node.path, cache)
        declared[symbol] = _find_declaration(node, lines, findings)
    for anchor in anchors:
        node = nodes.get(anchor.caller)
        if node is None:
            findings.append(f"{anchor.table}:{anchor.row}: {anchor.kind} caller {anchor.caller} has no node row")
            continue
        lines = cache[node.path]
        line = declared[node.symbol]
        if lines is not None and line is not None:
            _check_anchor(anchor, node, lines, line, findings)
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
            f"check-activation-anchors: {len(findings)} finding(s); refresh the offsets in docs/plans/{TABLE_GLOB} (docs/rust-migration.md#source-map-refresh-rule)",
            file=sys.stderr,
        )
        return 1
    print(f"check-activation-anchors: {checked} anchors verified across {table_count} tables")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
