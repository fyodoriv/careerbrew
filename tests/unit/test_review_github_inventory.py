"""The watch pass turns a listed pull request into one review offer."""

import json
import shlex

import yaml

from careerbrew import cli, plugins
from careerbrew.work import review_ask
from careerbrew.workday import questions, watch


def test_watch_offers_a_review_only_from_a_listed_pr(tmp_path, home, monkeypatch):
    url = "https://github.com/example/review-demo/pull/41"
    monkeypatch.setenv("CAREERBREW_NOW", "2026-11-04T15:00+00:00")
    monkeypatch.setattr(review_ask, "recheck_pr", lambda _, **__: ("unknown", "fixture"))
    cli.main(["init"])

    # A stand-in for the inventory command (xtask/tests/review_github_inventory.rs covers the real one).
    fixture = tmp_path / "inventory.json"
    plugin = tmp_path / "review-plugin"
    plugin.mkdir()
    command = shlex.join(["/bin/cat", str(fixture)])
    (plugin / plugins.MANIFEST).write_text(
        yaml.safe_dump(
            {
                "name": "review-plugin",
                "version": "1.0.0",
                "work_steps": [{"step": "/review-prs", "review_ask_cycle": command}],
            }
        )
    )
    plugins.add(str(plugin), allow_exec=True)

    fixture.write_text(json.dumps({"complete": True, "pull_requests": []}))
    first = watch.run_pass()
    assert any(row["step"] == "/review-prs" and row["result"] == "ok" for row in first["steps"])
    assert questions.open_records() == []

    facts = {"url": url, "owned": True, "open": True, "draft": False, "checks_green": True, "mergeable": True, "threads_resolved": True, "reviewer_requested": False, "review_submitted": False}
    fixture.write_text(json.dumps({"complete": True, "pull_requests": [facts]}))
    watch.run_pass()
    (offer,) = questions.open_records()
    assert offer["recheck"] == f"careerbrew:review-pr {url}"
    watch.run_pass()
    assert [row["id"] for row in questions.open_records()] == [offer["id"]]
