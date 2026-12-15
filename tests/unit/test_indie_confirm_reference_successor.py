"""The indie-confirm successor gates typed indie readings, income records and goal changes behind --yes (issue #355)."""

import json
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
GATED = {"indie.goal", "indie.income", "indie.measure"}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_indie_confirm_successor_only_gates_the_three_owner_number_writes():
    old = _load("actions-reference-merge-train-v20.json")
    new = _load("actions-reference-indie-confirm-v22.json")
    assert [a["name"] for a in new] == [a["name"] for a in old]
    changed = {n["name"] for o, n in zip(old, new, strict=True) if o != n}
    assert changed == GATED
    for before, after in zip(old, new, strict=True):
        if before["name"] not in GATED:
            continue
        assert after["confirm"] and after["confirm"] != before["confirm"]
        if before["name"] == "indie.measure":
            assert [a["flag"] for a in after["args"]] == [a["flag"] for a in before["args"]]
            continue
        assert [a["flag"] for a in after["args"]] == [a["flag"] for a in before["args"][:-1]] + ["--yes", before["args"][-1]["flag"]]
        yes = after["args"][-2]
        assert (yes["name"], yes["kind"], yes["required"], yes["default"]) == ("yes", "flag", False, None)
