"""Issue 838: pass rates took a company's tier from the last row in the file, so a Notion re-import (tier
`history`, older rows written after the owner's) erased a practice loop. Synthetic data only."""

import pytest

from careerbrew.jobs import strategy

OWNER = {"company": "Example Labs", "tier": "practice", "stage": "onsite", "at": "2026-12-10T10:00:00+00:00", "origin": "user"}
NOTION_OLDER = {"company": "Example Labs", "tier": "history", "stage": "applied", "at": "2026-11-01T10:00:00+00:00", "origin": "notion"}
NOTION_NEWER = {"company": "Example Labs", "tier": "history", "stage": "applied", "at": "2026-12-12T10:00:00+00:00", "origin": "notion"}


@pytest.mark.parametrize("rows", [[OWNER, NOTION_OLDER], [NOTION_OLDER, OWNER]], ids=["owner-first", "notion-first"])
def test_row_order_never_changes_the_practice_loops(rows):
    assert strategy.pass_rates(rows)["practice"] == {"loops": 1, "pass_rate": 1.0}


@pytest.mark.parametrize("rows", [[OWNER, NOTION_NEWER], [NOTION_NEWER, OWNER]], ids=["owner-first", "notion-first"])
def test_a_newer_history_row_never_replaces_the_owners_tier(rows):
    assert strategy.pass_rates(rows)["practice"] == {"loops": 1, "pass_rate": 1.0}


def test_the_newest_owner_tier_wins_over_an_older_one_in_any_file_order():
    later = {**OWNER, "tier": "target", "stage": "offer", "at": "2026-12-11T10:00:00+00:00"}
    for rows in ([later, OWNER], [OWNER, later]):
        rates = strategy.pass_rates(rows)
        assert rates["target"]["loops"] == 1 and rates["practice"]["loops"] == 0
