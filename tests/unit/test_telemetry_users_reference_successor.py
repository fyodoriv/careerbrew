"""The telemetry-users successors only add the `telemetry users` action (#365).

v8 added it to the frozen sessions-page-v7 reference; v9 adds it to income-v8,
which main gained in parallel (US-116).
"""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-search-v6.json": "8e5b216b6f060850d7fc4f93b3f5225c62269a8eea5930f1e9c3d15f6962fdde",
    "http-reference-search-v6.json": "e4e349a750b8e9549f16f98c30eed9fc0577be288d551df40dd23d072ff5ee72",
    "actions-reference-sessions-page-v7.json": "1e504e6801f1c772a668e05fa6f2493e637b2c4d16e2e5c44978b5c174152dc8",
    "http-reference-sessions-page-v7.json": "e96c5005e659689d95456300b044192526ccd82877a29d9543b8daa1203ad699",
    "actions-reference-telemetry-users-v8.json": "2a559139e6759bdea26a682e10b2fd8107f69d8e96b3e2a76a70b6775adcc1ee",
    "http-reference-telemetry-users-v8.json": "167c1df9a3390587337cf1d2ad5da8f2e2a073d6e7ca88e1a18b50c434f3b15f",
    "actions-reference-income-v8.json": "2f30c375b2cc2fe56d0b8ef22ac00e29e02eac94092594aacf6eec3b55d81d33",
    "http-reference-income-v8.json": "b1dce73ba91898d5c6dea1897667cfe50349c02b167c4f031dc39f27d02e7791",
}
ADDED = ["telemetry.users"]
# Each successor and the reference it extends.
PAIRS = [("sessions-page-v7", "telemetry-users-v8"), ("income-v8", "telemetry-users-v9")]


def _load(name: str):
    return json.loads((FIXTURES / name).read_text())


def test_the_older_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_each_successor_only_adds_the_telemetry_users_action():
    for old_rev, new_rev in PAIRS:
        old = _load(f"actions-reference-{old_rev}.json")
        new = _load(f"actions-reference-{new_rev}.json")
        assert [a["name"] for a in new if a["name"] in ADDED] == ADDED
        assert [a for a in new if a["name"] not in ADDED] == old


def test_http_successors_change_only_the_two_catalog_answers():
    for old_rev, new_rev in PAIRS:
        new_actions = _load(f"actions-reference-{new_rev}.json")
        old_http = _load(f"http-reference-{old_rev}.json")
        new_http = _load(f"http-reference-{new_rev}.json")
        assert len(old_http) == len(new_http)
        for index, (before, after) in enumerate(zip(old_http, new_http)):
            if index in (0, 4):
                expected = json.loads(json.dumps(before))
                expected["body"]["actions"] = new_actions
                expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
                assert after == expected
            else:
                assert after == before


def test_the_live_catalog_equals_the_telemetry_users_v9_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == _load("actions-reference-telemetry-users-v9.json")
