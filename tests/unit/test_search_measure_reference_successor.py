"""Only the two search setup and drill selection flags change in this catalog."""

import json
from pathlib import Path

from careerbrew import actions

FIXTURES = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"


def test_weekly_search_options_match_the_live_catalog():
    old = json.loads((FIXTURES / "actions-reference-career-ops-trim-v14.json").read_text())
    new = json.loads((FIXTURES / "actions-reference-search-measures-v15.json").read_text())
    assert json.loads(json.dumps(actions.catalog())) == new
    assert [a["name"] for a, b in zip(old, new, strict=True) if a != b] == ["jobs.search-start", "drill.next"]
