"""Do the tests of an exercise refuse a nearly right answer? Mutate each reference solution and run its tests.

Usage: uv run python scripts/mutate-exercises.py [exercise-id ...]   (default: the AI engineering exercises)
Exit 0 when 90% or more of the mutants fail and no exercise has 3 or more survivors, else 1.
Mutants that answer like the reference are listed in mutate-exercises-equivalent.yaml and left out of the count.
"""

from __future__ import annotations

import ast
import sys
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any

import yaml

from careerbrew.tutor import exercises

EQUIVALENT = Path(__file__).with_name("mutate-exercises-equivalent.yaml")
FLIPS: dict[type[ast.cmpop], tuple[type[ast.cmpop], str, str]] = {
    ast.Gt: (ast.GtE, ">", ">="),
    ast.GtE: (ast.Gt, ">=", ">"),
    ast.Lt: (ast.LtE, "<", "<="),
    ast.LtE: (ast.Lt, "<=", "<"),
    ast.Eq: (ast.NotEq, "==", "!="),
    ast.NotEq: (ast.Eq, "!=", "=="),
}


def _edits(node: ast.AST) -> Iterator[tuple[str, Callable[[ast.AST], ast.AST]]]:
    """The one-step changes of one node: a label and a function that returns the changed node."""
    if isinstance(node, ast.Compare):
        for i, op in enumerate(node.ops):
            if type(op) in FLIPS:
                new, before, after = FLIPS[type(op)]

                def flip(n: Any, i: int = i, new: type[ast.cmpop] = new) -> ast.AST:
                    n.ops[i] = new()
                    return n

                yield f"{before} -> {after}", flip
    elif isinstance(node, ast.Constant) and type(node.value) is int:
        for step in (1, -1):

            def shift(n: Any, step: int = step) -> ast.AST:
                n.value += step
                return n

            yield f"{node.value} -> {node.value + step}", shift
    elif isinstance(node, ast.BoolOp):
        other = ast.Or if isinstance(node.op, ast.And) else ast.And

        def swap(n: Any) -> ast.AST:
            n.op = other()
            return n

        yield ("and -> or" if other is ast.Or else "or -> and"), swap
    elif isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.Not):
        yield "drop not", lambda n: n.operand  # type: ignore[attr-defined]
    elif isinstance(node, ast.Name) and node.id in ("min", "max"):
        other_name = "max" if node.id == "min" else "min"

        def rename(n: Any) -> ast.AST:
            n.id = other_name
            return n

        yield f"{node.id} -> {other_name}", rename


class _Apply(ast.NodeTransformer):
    def __init__(self, target: int, edit: Callable[[ast.AST], ast.AST]) -> None:
        self.target, self.edit, self.seen = target, edit, -1

    def visit(self, node: ast.AST) -> ast.AST:
        self.seen += 1
        if self.seen == self.target:
            return self.edit(node)
        return self.generic_visit(node)


class _Index(ast.NodeVisitor):
    """Number the nodes in the order `_Apply` meets them."""

    def __init__(self) -> None:
        self.nodes: list[ast.AST] = []

    def visit(self, node: ast.AST) -> None:
        self.nodes.append(node)
        self.generic_visit(node)


def mutants(source: str) -> Iterator[tuple[str, str, str]]:
    """(source line, change, mutated code). A change that repeats on the same line gets a number."""
    lines = source.splitlines()
    index = _Index()
    index.visit(ast.parse(source))
    seen: dict[tuple[str, str], int] = {}
    for number, node in enumerate(index.nodes):
        for label, edit in _edits(node):
            line = lines[node.lineno - 1].strip()  # type: ignore[attr-defined]
            count = seen[(line, label)] = seen.get((line, label), 0) + 1
            tree = _Apply(number, edit).visit(ast.parse(source))
            yield line, label if count == 1 else f"{label} (#{count})", ast.unparse(ast.fix_missing_locations(tree))


def passes(ex: dict[str, Any], code: str) -> bool:
    """The app's own runner, without the timing check."""
    outcome = exercises.run(ex, code, with_scale=False)
    return not outcome.get("error") and all(t["ok"] for t in outcome["results"])


def measure(ex: dict[str, Any], equivalent: list[dict[str, str]]) -> tuple[int, int, list[str], list[str]]:
    """(mutants counted, mutants that fail, survivors, listed equivalents that match nothing or fail)."""
    if not passes(ex, ex["solution"]):
        raise SystemExit(f"{ex['id']}: the reference solution fails its own tests")
    listed = {(row["line"], row["change"]) for row in equivalent}
    counted = killed = 0
    survivors: list[str] = []
    used: set[tuple[str, str]] = set()
    for line, change, code in mutants(ex["solution"]):
        survived = passes(ex, code)
        if (line, change) in listed and survived:
            used.add((line, change))
            continue
        counted += 1
        if survived:
            survivors.append(f"{change} in `{line}`")
        else:
            killed += 1
    stale = [f"{change} in `{line}`" for line, change in sorted(listed - used)]
    return counted, killed, survivors, stale


def main(ids: list[str]) -> int:
    exercises.CPU_SECONDS, exercises.WALL_SECONDS = 2, 5  # a mutant that loops for ever counts as caught
    listed = yaml.safe_load(EQUIVALENT.read_text(encoding="utf-8")) or {}
    rows = [e for e in exercises.load() if (e["id"] in ids if ids else 201 <= e["order"] <= 251)]
    total = caught = bad = 0
    for ex in rows:
        counted, killed, survivors, stale = measure(ex, listed.get(ex["id"], []))
        total, caught = total + counted, caught + killed
        bad += len(survivors) >= 3 or bool(stale)
        print(f"{ex['order']}-{ex['id']}: mutants {counted}, killed {killed}, survivors {len(survivors)}")
        for row in survivors:
            print(f"  survives: {row}")
        for row in stale:
            print(f"  stale equivalent entry: {row}")
    share = caught / total if total else 0.0
    print(f"total: mutants {total}, killed {caught} ({share:.1%}), survivors {total - caught}, exercises over the limit {bad}")
    return int(share < 0.9 or bad > 0)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
