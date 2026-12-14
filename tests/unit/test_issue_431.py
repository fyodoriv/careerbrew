"""Hosted macOS timing regression for last-stone-weight."""

import math

from careerbrew.tutor import exercises


def test_heap_reference_tolerates_one_slow_endpoint(monkeypatch):
    monkeypatch.delenv("CAREERBREW_EXERCISES", raising=False)
    ex = exercises.get("last-stone-weight")
    sizes = exercises._scale_sizes(ex["scale"]["sizes"])
    # Synthetic n log n cost. A slow largest sample gives the old fit a slope of 1.69.
    rows = [{"n": n, "ms": n * math.log(n) * (3.9 if n == max(sizes) else 1) / 10000} for n in sizes]
    assert exercises._complexity(ex, rows)["ok"]


def test_quadratic_last_stone_weight_fails_scaling(monkeypatch):
    monkeypatch.delenv("CAREERBREW_EXERCISES", raising=False)
    ex = exercises.get("last-stone-weight")
    # Removing the first element shifts the remaining list on each round.
    code = """
import bisect

def last_stone_weight(stones):
    heap = sorted(-s for s in stones)
    while len(heap) > 1:
        x, y = heap.pop(0), heap.pop(0)
        if x != y:
            bisect.insort(heap, x - y)
    return -heap[0] if heap else 0
"""
    result = exercises.run(ex, code)
    assert all(case["ok"] for case in result["results"])
    cx = exercises._complexity(ex, result["scale"])
    assert cx and not cx["ok"], cx
    if cx["slope"] is None:
        # A slow runner stops the quadratic run at its CPU or wall limit before a slope exists; that is a rejection too.
        reasons = [row.get("reason", "") for row in result["scale"]]
        assert any("limit" in reason for reason in reasons), result["scale"]
