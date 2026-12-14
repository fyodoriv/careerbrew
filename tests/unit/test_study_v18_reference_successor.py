"""The study-v18 successor joins two v17 successors built on ops-install-v16.

ops-run-args-v17 (issue #698) changed `ops.run`; study-v17 (US-125) added the study commands.
v18 is study-v17 with `ops.run` from ops-run-args-v17, so both v17 pairs stay byte-identical.
`test_study_reference_successor.py` checks the live catalog against v18.
"""

import hashlib
import json
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
PINS = {
    "actions-reference-ops-run-args-v17.json": "d33ca0a9fd88b0fe0931e502c283349b3bb67500781ce8cc2490185f90fa8512",
    "http-reference-ops-run-args-v17.json": "115521670d8ec1ffa09c9fc11f6f78b83baade7f888da55bb85b714ea698e3fd",
    "actions-reference-study-v17.json": "f41fa4f35841ca842c151286cdf6d88099db4d70a8f3a3202e88e973f0f65d02",
    "http-reference-study-v17.json": "b2cdbd0ca938c476462007e5f9f1e8ff7239cb5f24678c8b31242a24a13f8337",
}


def _load(name):
    return json.loads((FIXTURES / name).read_text())


def test_the_v17_references_stay_byte_identical():
    for name, expected in PINS.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == expected


def test_v18_is_the_study_catalog_with_the_new_ops_run():
    ops_run = next(a for a in _load("actions-reference-ops-run-args-v17.json") if a["name"] == "ops.run")
    study = _load("actions-reference-study-v17.json")
    new = _load("actions-reference-study-v18.json")
    assert [a["name"] for a in new] == [a["name"] for a in study]
    assert new == [ops_run if a["name"] == "ops.run" else a for a in study]
    assert [n["name"] for q, n in zip(study, new, strict=True) if q != n] == ["ops.run"]


def test_http_successor_changes_only_the_two_catalog_answers():
    new_actions = _load("actions-reference-study-v18.json")
    old_http = _load("http-reference-ops-run-args-v17.json")
    new_http = _load("http-reference-study-v18.json")
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = new_actions
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before
