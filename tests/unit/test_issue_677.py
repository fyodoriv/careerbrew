from careerbrew import store
from careerbrew.jobs import strategy


def test_strategy_counts_current_choices_and_explains_stale_choices(job_home):
    legacy = "gh:Example:101"
    picks = {"2": "target", legacy: "dream"}
    store.write_json(job_home / "jobs" / "chosen.json", picks)

    plan = strategy.build()
    assert plan["chosen"] == 1
    assert plan["stale"] == 1
    assert [row["posting_id"] for row in plan["tiers"]["target"]] == ["2"]
    assert f"careerbrew jobs unchoose {legacy}" in strategy.render(plan)
    assert strategy.chosen() == picks

    assert strategy.unchoose(legacy) == {"2": "target"}
    updated = strategy.build()
    assert updated["chosen"] == 1
    assert updated["stale"] == 0
    assert legacy not in strategy.render(updated)
