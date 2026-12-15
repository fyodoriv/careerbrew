"""The job-plan action catalog successor (#403) changes only `jobs metric`'s choices."""

import hashlib
import json
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"


def test_the_job_plan_successor_changes_only_the_metric_choices():
    pins = {
        "actions-reference-session-pr-v20.json": "c927f4e899f175269c810246522607604d1ca877eaf12018c2b078fdc0df8369",
        "http-reference-session-pr-v20.json": "29cf38f32f4e9ac7027d9f250bac921332977e186231cb435035251290d2e601",
    }
    for name, digest in pins.items():
        assert hashlib.sha256((FIXTURES / name).read_bytes()).hexdigest() == digest

    previous = json.loads((FIXTURES / "actions-reference-session-pr-v20.json").read_text())
    current = json.loads((FIXTURES / "actions-reference-job-plan-v20.json").read_text())
    assert [a["name"] for a in current] == [a["name"] for a in previous]
    assert [a["name"] for b, a in zip(previous, current, strict=True) if b != a] == ["jobs.metric"]
    metric = next(a for a in current if a["name"] == "jobs.metric")
    assert "funnel" in metric["args"][0]["choices"]

    old_http = json.loads((FIXTURES / "http-reference-session-pr-v20.json").read_text())
    new_http = json.loads((FIXTURES / "http-reference-job-plan-v20.json").read_text())
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = current
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before
