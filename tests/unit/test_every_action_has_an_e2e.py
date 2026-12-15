"""Every careerbrew action runs in an end-to-end test (goal 2026-10-22: "cover every single feature").

A CLI action is covered when a story script in `tests/e2e/` runs it as a command (`cb <words>` or
`.venv/bin/careerbrew <words>`, outside a comment). A web-only action needs a POST to its route in a browser story.
A mocked answer or an opened form alone does not run the action. A command
that must not run for real in a story (a hidden secret prompt) is covered by its refusal case: the
matcher cannot tell an error-only run from a full one, so read the case before trusting the count.
"""

import re
from pathlib import Path

from careerbrew import actions

ROOT = Path(__file__).resolve().parents[2]


def _stories() -> str:
    lines = (line for p in sorted((ROOT / "tests" / "e2e").glob("*.sh")) for line in p.read_text(encoding="utf-8").splitlines())
    return "\n".join(line for line in lines if not line.lstrip().startswith("#"))  # a comment is not a run


def covered(name: str, stories: str) -> bool:
    words = r"\s+".join(re.escape(w) for w in name.split("."))
    return bool(re.search(rf"(?:(?<![\w\"'-])cb|bin/careerbrew\"?)\s+{words}(?![\w-])", stories))


def web_post_covered(route: str, specs: str) -> bool:
    path = re.escape(route)
    url = rf"""(?:["']{path}["']|`(?:\$\{{[\w.]+\}})?{path}`)"""
    pattern = rf"\bawait\s+(?:page\.)?request\.post\(\s*{url}\s*[,)]"
    return bool(re.search(pattern, specs))


def test_every_action_runs_in_an_e2e_test():
    stories = _stories()
    specs = "\n".join(p.read_text(encoding="utf-8") for p in sorted((ROOT / "web" / "e2e").glob("*.spec.ts")))
    specs = re.sub(r"/\*.*?\*/|^\s*//[^\n]*", "", specs, flags=re.DOTALL | re.MULTILINE)
    missing = []
    for action in actions.catalog():
        ran = web_post_covered(action["route"], specs) if "route" in action else covered(action["name"], stories)
        if not ran:
            missing.append(action["name"])
    assert not missing, f"actions no e2e test runs (add a case to the story that owns each): {missing}"


def test_the_matcher_needs_the_whole_command():
    stories = 'cb jobs strategy\nout="$(cb work feed show)"\nexec "$ROOT/.venv/bin/careerbrew" serve --port 1\n'
    assert covered("jobs.strategy", stories)
    assert covered("work.feed.show", stories)
    assert covered("serve", stories)
    assert not covered("work.feed", "cb work feed-x"), "a longer word is another command"
    assert not covered("jobs.log", stories), "a command nobody runs is missing"
    assert not covered("notify.open", 'expect "$last" "careerbrew notify open n-" "the pop-up names it"'), "a string is not a run"


def test_web_only_coverage_requires_a_post_to_the_exact_route():
    route = "/api/actions/sample.count"
    assert web_post_covered(route, 'const r = await page.request.post("/api/actions/sample.count", {data});')
    assert web_post_covered(route, "await request.post(`${origin}/api/actions/sample.count`, {data});")
    assert not web_post_covered(route, 'await page.request.get("/api/actions/sample.count");')
    assert not web_post_covered(route, 'await page.request.post("/api/actions/sample.count-more", {data});')
