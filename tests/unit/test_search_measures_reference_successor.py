"""The search-measures action catalog successor (#398) changes only `jobs search-start` and `drill next`."""

import hashlib
import json
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
SEARCH = ["jobs.search-start", "drill.next"]


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_search_measures_successor_changes_only_the_search_actions():
    pins = {
        "actions-reference-work-indie-v22.json": "ffb8e9c9aa5573fb90563334541833cae705672ec4268df3b4e55291a9591bd4",
        "http-reference-work-indie-v22.json": "c04cbf3da665ceaf594ce220f638bfa2391b28f7f0a0eb11b29b38cc7dcd3b95",
    }
    for name, digest in pins.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == digest

    previous = _load("actions-reference-work-indie-v22.json")
    current = _load("actions-reference-search-measures-v20.json")
    assert [a["name"] for a in current] == [a["name"] for a in previous]
    assert sorted(a["name"] for b, a in zip(previous, current, strict=True) if b != a) == sorted(SEARCH)

    old_http = _load("http-reference-work-indie-v22.json")
    new_http = _load("http-reference-search-measures-v20.json")
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = current
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before
