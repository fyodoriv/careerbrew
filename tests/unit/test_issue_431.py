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
    # 5 s of CPU keeps the test short. The n = 100,000 run alone needs over 20 s even at 1 ns per compared item.
    monkeypatch.setattr(exercises, "SCALE_CPU_SECONDS", 5)
    ex = exercises.get("last-stone-weight")
    # The naive answer scans the whole list for each of the two heaviest stones in every round.
    # Issue #900: the old control (list.pop(0) plus insort) is quadratic only in memmove. A hosted Linux runner
    # measured its slope at 1.59, under the 1.6 limit, so it flaked.
    code = """
def last_stone_weight(stones):
    stones = list(stones)
    while len(stones) > 1:
        x = max(stones)
        stones.remove(x)
        y = max(stones)
        stones.remove(y)
        if x != y:
            stones.append(x - y)
    return stones[0] if stones else 0
"""
    result = exercises.run(ex, code)
    assert all(case["ok"] for case in result["results"])
    cx = exercises._complexity(ex, result["scale"])
    assert cx and not cx["ok"], cx
    if cx["slope"] is None:
        # The run stops at its CPU or wall limit before a slope exists; that is a rejection too.
        reasons = [row.get("reason", "") for row in result["scale"]]
        assert any("limit" in reason for reason in reasons), result["scale"]
