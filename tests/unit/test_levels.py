"""levels.fyi through its official MCP server (issue #317): open jobs, level pay, and the rules around them.

Every reply here is a small synthetic recording in `tests/fixtures/http/mcp.levels.fyi/` or a stub; no test calls
the network.
"""

import io
import json
import urllib.error

import pytest
import yaml

from careerbrew import secrets, store
from careerbrew.cli import main
from careerbrew.jobs import criteria, levels, platforms, sources, want

from .conftest import FIXTURES


def _sse(result: dict) -> str:
    reply = {"result": {"content": [{"type": "text", "text": json.dumps(result)}]}, "jsonrpc": "2.0", "id": 1}
    return f"event: message\ndata: {json.dumps(reply)}\n\n"


TOKEN_ENV = "CAREERBREW_TEST_LEVELS_TOKEN"
TOKEN_REF = f"env:{TOKEN_ENV}"
STUB_TOKENS: list[str | None] = []  # module scope, cleared by each `stub`: the token the stub saw on each call


@pytest.fixture
def levels_home(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", str(FIXTURES / "http"))
    monkeypatch.setenv(TOKEN_ENV, "synthetic-levels-token")  # a stand-in for the user's own sign-in token
    (home / "jobs").mkdir(parents=True, exist_ok=True)
    (home / "jobs" / "sources.yaml").write_text(yaml.safe_dump({"sources": [{"kind": "levels", "query": "staff software engineer", "token": TOKEN_REF}]}))
    (home / "jobs" / "criteria.yaml").write_text(yaml.safe_dump({"remote": "required", "min_salary": 250000, "regions_ok": ["global", "us"]}))
    return home


@pytest.fixture
def stub(monkeypatch):
    """Replace the network call with a recorder; `replies[tool]` is a list of results, used in order."""
    calls: list[tuple[str, dict]] = []
    replies: dict[str, list[dict]] = {}

    def fake(tool, arguments, *, timeout=levels.TIMEOUT_S, token=None):
        calls.append((tool, arguments))
        STUB_TOKENS.append(token)
        queue = replies.get(tool) or [{}]
        return queue.pop(0) if len(queue) > 1 else queue[0]

    monkeypatch.delenv("CAREERBREW_HTTP_FIXTURES", raising=False)
    monkeypatch.setattr(levels, "call", fake)
    STUB_TOKENS.clear()
    return calls, replies


def test_a_recorded_sse_reply_parses_to_the_tool_result():
    text = (FIXTURES / "http" / "mcp.levels.fyi" / "search-jobs.sse").read_text()
    result = levels._parse(text)
    assert [j["jobId"] for j in result["jobs"]] == ["lvx0001", "lvx0002", "lvx0003"]
    assert levels._parse(json.dumps(json.loads(text.splitlines()[1][5:]))) == result, "a plain JSON-RPC reply parses the same"


@pytest.mark.parametrize(
    "text, words",
    [
        ('event: message\ndata: {"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"bad slug"}}\n', "refused the call: bad slug"),
        ('event: message\ndata: {"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[{"type":"text","text":"unknown company"}]}}\n', "tool error: unknown company"),
        ('event: message\ndata: {"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","te', "cut short"),
        ("event: ping\n\n", "no JSON-RPC reply"),
    ],
)
def test_a_bad_reply_is_a_clear_error(text, words):
    with pytest.raises(levels.LevelsError, match=words):
        levels._parse(text)


@pytest.mark.parametrize("tool", ["add-salary-submission", "upload-resume", "get-profile", "send-feedback"])
def test_code_never_calls_a_tool_that_sends_the_owners_data(tool, monkeypatch):
    sent: list[object] = []
    monkeypatch.setattr(levels.connectors, "open_url", lambda *a, **k: sent.append(a))
    assert tool not in levels.ALLOWED_TOOLS
    with pytest.raises(levels.LevelsError, match="never calls"):
        levels.call(tool, {})
    assert sent == [], "refused before any request"


class _Reply(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


def test_a_live_call_posts_json_rpc_and_waits_its_turn(monkeypatch):
    monkeypatch.delenv("CAREERBREW_HTTP_FIXTURES", raising=False)
    seen: list = []
    sleeps: list[float] = []

    def fake_open(req, timeout):
        seen.append((req.full_url, json.loads(req.data), dict(req.header_items()), timeout))
        return _Reply(_sse({"jobs": []}).encode())

    clock = iter([100.0, 100.0, 101.0, 104.0])
    monkeypatch.setattr(levels.connectors, "open_url", fake_open)
    monkeypatch.setattr(levels.time, "monotonic", lambda: next(clock))
    monkeypatch.setattr(levels.time, "sleep", sleeps.append)
    monkeypatch.setattr(levels, "_LAST_CALL", [0.0])
    assert levels.call("search-jobs", {"query": "staff engineer"}) == {"jobs": []}
    assert levels.call("search-jobs", {"query": "staff engineer"}) == {"jobs": []}
    url, body, headers, timeout = seen[0]
    assert url == "https://mcp.levels.fyi/" and timeout == levels.TIMEOUT_S
    assert body == {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "search-jobs", "arguments": {"query": "staff engineer"}}}
    assert headers["Accept"] == "application/json, text/event-stream"
    assert "Authorization" not in headers, "no sign-in header without the user's own token"
    assert sleeps == [pytest.approx(levels.MIN_GAP_S - 1.0)], "the second call waits so a scan stays under 20 calls a minute"
    assert levels.CALLS_PER_MINUTE < 20


@pytest.mark.parametrize(
    "exc, words",
    [
        (urllib.error.HTTPError("https://mcp.levels.fyi/", 429, "Too Many Requests", {}, None), "rate limit"),  # type: ignore[arg-type]
        (urllib.error.HTTPError("https://mcp.levels.fyi/", 401, "Unauthorized", {}, None), "did not accept the sign-in token"),  # type: ignore[arg-type]
        (urllib.error.HTTPError("https://mcp.levels.fyi/", 503, "Unavailable", {}, None), "HTTP 503"),  # type: ignore[arg-type]
        (TimeoutError("timed out"), "did not answer in 30 s"),
        (urllib.error.URLError(OSError("no route")), "unreachable"),
    ],
)
def test_network_failures_are_clear_errors(exc, words, monkeypatch):
    monkeypatch.delenv("CAREERBREW_HTTP_FIXTURES", raising=False)
    monkeypatch.setattr(levels.time, "sleep", lambda _s: None)

    def boom(req, timeout):
        raise exc

    monkeypatch.setattr(levels.connectors, "open_url", boom)
    with pytest.raises(levels.LevelsError, match=words):
        levels.call("search-jobs", {})


def test_the_users_own_token_goes_only_in_the_bearer_header(monkeypatch):
    monkeypatch.delenv("CAREERBREW_HTTP_FIXTURES", raising=False)
    monkeypatch.setattr(levels.time, "sleep", lambda _s: None)
    seen: list = []

    def fake_open(req, timeout):
        seen.append((req.data, dict(req.header_items())))
        return _Reply(_sse({"companies": []}).encode())

    monkeypatch.setattr(levels.connectors, "open_url", fake_open)
    levels.call("get-salaries-by-company-level", {"companySlugs": ["exampleco"]}, token="synthetic-levels-token")
    data, headers = seen[0]
    assert headers["Authorization"] == "Bearer synthetic-levels-token"
    assert b"synthetic-levels-token" not in data, "the token is never in the request body"


def test_the_host_policy_applies(monkeypatch):
    monkeypatch.setattr(levels.connectors.plugins, "effective_policy", lambda: {"allowed_hosts": ["api.github.com"]})
    with pytest.raises(levels.connectors.ConnectorError, match="mcp.levels.fyi"):
        levels.call("search-jobs", {})


def test_scan_maps_jobs_to_postings_with_pay_remote_and_apply_link(levels_home):
    ps = {p.id: p for p in sources.scan()}
    assert set(ps) == {"levels:lvx0001", "levels:lvx0002", "levels:lvx0003"}
    paid = ps["levels:lvx0001"]
    assert (paid.company, paid.salary_min, paid.salary_max, paid.remote) == ("Stripe", 210000, 270000, True)
    assert paid.url == "https://careers.example.com/stripe/lvx0001", "the apply link"
    assert "https://www.levels.fyi/jobs?jobId=lvx0001" in paid.description, "link back to the levels.fyi page"
    assert paid.source_name == "levels.fyi" and paid.region == "us", "a remote job limited to the United States reads as us"
    office = ps["levels:lvx0003"]
    assert office.remote is False and office.salary_max is None, "a non-USD range is left out, never mixed with USD"
    assert office.url == "https://www.levels.fyi/jobs?jobId=lvx0003", "no apply link: the levels.fyi page"
    kept, rejected = criteria.apply(list(ps.values()))
    assert {p.id for p in kept} == {"levels:lvx0001", "levels:lvx0002"} and rejected["not-remote"] == 1
    assert sources.by_source_note(list(ps.values())) == "; by source: levels.fyi 3"


def test_the_scan_summary_counts_levels_postings(levels_home, capsys):
    assert main(["jobs", "scan"]) == 0
    out = capsys.readouterr().out
    assert "scanned 3 posting(s) from 1 source(s); 2 pass your criteria; by source: levels.fyi 3" in out


def test_search_arguments_come_from_criteria_and_the_source(levels_home, stub):
    calls, replies = stub
    replies["search-jobs"] = [{"jobs": [], "nextOffset": 50}, {"jobs": [], "nextOffset": 100}, {"jobs": [], "nextOffset": 150}]
    store.write_yaml(levels_home / "jobs" / "sources.yaml", {"sources": [{"kind": "levels", "query": "platform engineer", "levels": ["mid_staff", "principal"], "location": "united-states", "pages": 2}]})
    sources.scan()
    assert [tool for tool, _ in calls] == ["search-jobs", "search-jobs"], "pages caps the calls even when more pages exist"
    first, second = calls[0][1], calls[1][1]
    assert first == {
        "query": "platform engineer",
        "sortBy": "date_published",
        "limit": 25,
        "workArrangements": ["remote"],
        "minBaseCompensation": 250000,
        "standardLevels": ["mid_staff", "principal"],
        "locationSlug": "united-states",
        "postedWithinDays": 30,
    }
    assert second == {**first, "offset": 50}


def test_a_search_with_no_criteria_floor_sends_no_salary_or_arrangement(home, stub):
    calls, _replies = stub
    (home / "jobs").mkdir(parents=True, exist_ok=True)
    store.write_yaml(home / "jobs" / "sources.yaml", {"sources": [{"kind": "levels"}]})
    sources.scan()
    args = calls[0][1]
    assert args["query"] == "software engineer" and "minBaseCompensation" not in args and "workArrangements" not in args


def test_level_pay_is_looked_up_five_companies_a_call_for_postings_with_no_pay(levels_home, stub):
    calls, replies = stub
    jobs = [{"jobId": f"j{i}", "title": "Staff Software Engineer", "company": f"Co {i}", "companySlug": f"co-{i}", "workArrangement": "remote", "locations": []} for i in range(7)]
    replies["search-jobs"] = [{"jobs": jobs, "nextOffset": None}]
    store.write_yaml(levels_home / "jobs" / "sources.yaml", {"sources": [{"kind": "levels", "pay_band_companies": 6, "token": TOKEN_REF}]})
    sources.scan()
    bands = [args for tool, args in calls if tool == "get-salaries-by-company-level"]
    sent = {tool: token for (tool, _), token in zip(calls, STUB_TOKENS, strict=True)}
    assert sent == {"search-jobs": None, "get-salaries-by-company-level": "synthetic-levels-token"}, "the token goes only with the pay call"
    assert [b["companySlugs"] for b in bands] == [["co-0", "co-1", "co-2", "co-3", "co-4"], ["co-5"]], "at most 5 a call, capped at 6"
    assert all(b["jobFamilySlug"] == "software-engineer" and b["locationSlug"] == "united-states" for b in bands)


def test_a_company_level_median_fills_the_comp_feature_when_a_posting_has_no_range(levels_home):
    ps = {p.id: p for p in sources.scan()}
    crit = criteria.load()
    no_pay = ps["levels:lvx0002"]
    assert no_pay.salary_max is None and no_pay.seniority == 4
    assert levels.level_median("ExampleCo", 4) == 410000, "staff posting: the level levels.fyi names Staff"
    assert levels.level_median("ExampleCo", 5) == 560000 and levels.level_median("ExampleCo", 3) == 260000
    assert levels.level_median("ExampleCo", 2) is None, "no named level for an unknown seniority: no guess"
    assert levels.level_median("Stripe", 4) is None, "no saved band: no guess"
    assert want.features(no_pay, {}, crit)["comp"] == 1.0, "410k median against a 250k floor"
    (levels_home / "jobs" / "pay-bands.json").unlink()
    assert want.features(no_pay, {}, crit)["comp"] == 0.5, "without a band the comp feature is neutral, as before"


def test_pay_bands_are_cached_by_their_inputs(levels_home, stub):
    calls, replies = stub
    replies["search-jobs"] = [{"jobs": [{"jobId": "a", "title": "Staff Engineer", "company": "ExampleCo", "companySlug": "exampleco", "workArrangement": "remote"}]}]
    replies["get-salaries-by-company-level"] = [levels._parse((FIXTURES / "http" / "mcp.levels.fyi" / "get-salaries-by-company-level.sse").read_text())]
    sources.scan()
    sources.scan()
    assert [tool for tool, _ in calls] == ["search-jobs", "get-salaries-by-company-level"], "the second scan reads both from the cache"
    sources.scan(no_cache=True)
    assert len(calls) == 4


def test_an_unavailable_levels_source_is_skipped_with_the_reason(home, monkeypatch, tmp_path, capsys):
    monkeypatch.setenv("CAREERBREW_HTTP_FIXTURES", str(tmp_path / "no-replies"))
    (home / "jobs").mkdir(parents=True, exist_ok=True)
    store.write_yaml(home / "jobs" / "sources.yaml", {"sources": [{"kind": "levels"}]})
    with pytest.raises(platforms.SourceUnavailableError):
        platforms.fetch({"kind": "levels"})
    lines: list[str] = []
    with pytest.raises(secrets.MissingSecretError, match="did not answer"):
        sources.scan(on_skip=lines.append)
    assert lines == ["skipped levels: no fixture for levels.fyi search-jobs; fix: run careerbrew jobs scan again later"]


def test_jobs_found_before_a_failure_are_kept(levels_home, stub, monkeypatch):
    calls, replies = stub
    replies["search-jobs"] = [{"jobs": [{"jobId": "a", "title": "Staff Engineer", "company": "ExampleCo", "companySlug": "exampleco", "workArrangement": "remote"}], "nextOffset": 25}]
    real = levels.call

    def second_page_fails(tool, arguments, *, timeout=levels.TIMEOUT_S, token=None):
        if arguments.get("offset"):
            raise levels.LevelsError("levels.fyi rate limit reached")
        return real(tool, arguments, timeout=timeout, token=token)

    monkeypatch.setattr(levels, "call", second_page_fails)
    assert [p.id for p in sources.scan()] == ["levels:a"]


@pytest.mark.parametrize("with_ref", [False, True])
def test_without_a_sign_in_the_jobs_come_in_and_no_pay_is_asked_for(levels_home, stub, monkeypatch, with_ref):
    """levels.fyi answers pay by level only for a signed-in user: no token, or one that does not resolve, skips it."""
    calls, replies = stub
    replies["search-jobs"] = [{"jobs": [{"jobId": "a", "title": "Staff Engineer", "company": "ExampleCo", "companySlug": "exampleco", "workArrangement": "remote"}]}]
    monkeypatch.delenv(TOKEN_ENV, raising=False)
    store.write_yaml(levels_home / "jobs" / "sources.yaml", {"sources": [{"kind": "levels", "token": TOKEN_REF} if with_ref else {"kind": "levels"}]})
    assert [p.id for p in sources.scan()] == ["levels:a"]
    assert [tool for tool, _ in calls] == ["search-jobs"]


def test_a_sign_in_refusal_keeps_the_jobs(levels_home, stub, monkeypatch):
    _calls, replies = stub
    replies["search-jobs"] = [{"jobs": [{"jobId": "a", "title": "Staff Engineer", "company": "ExampleCo", "companySlug": "exampleco", "workArrangement": "remote"}]}]
    fake = levels.call
    refusal = 'event: message\ndata: {"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[{"type":"text","text":"Sign in to Levels.fyi (free) to use get-salaries-by-company-level."}]}}\n'

    def refuse_pay(tool, arguments, *, timeout=levels.TIMEOUT_S, token=None):
        if tool == "get-salaries-by-company-level":
            return levels._parse(refusal)
        return fake(tool, arguments, timeout=timeout, token=token)

    monkeypatch.setattr(levels, "call", refuse_pay)
    assert [p.id for p in sources.scan()] == ["levels:a"], "an expired or refused sign-in never drops the jobs"


# ---------- robustness: whole level names and off-shape replies ----------


def _band(rows: list[tuple[str, str, int]]) -> None:
    levels_list = [{"level": lv, "name": name, "median": median} for lv, name, median in rows]
    store.write_json(levels.bands_path(), {"ladderco": {"location": "united-states", "family": "software-engineer", "levels": levels_list}})


def test_level_median_skips_member_of_technical_staff_for_a_staff_posting(home):
    """An MTS ladder listed low to high: "Member of Technical Staff" is entry level, never the staff level."""
    _band([("MTS 1", "Member of Technical Staff", 150000), ("Senior MTS", "", 250000), ("Staff Engineer", "", 400000)])
    assert levels.level_median("LadderCo", 4) == 400000
    assert levels.level_median("LadderCo", 3) == 250000


def test_level_median_skips_senior_staff_on_a_ladder_listed_high_to_low(home):
    _band([("L7", "Senior Staff Engineer", 600000), ("L6", "Staff Engineer", 400000), ("L5", "Senior Engineer", 250000)])
    assert levels.level_median("LadderCo", 4) == 400000, "senior staff is above staff"
    assert levels.level_median("LadderCo", 3) == 250000, "senior staff is not senior"


def test_level_median_is_none_when_no_level_has_the_wanted_name(home):
    """A band whose levels are all named otherwise ("Lead Engineer") has no staff, senior or principal median."""
    _band([("L4", "Lead Engineer", 350000), ("L5", "Distinguished Engineer", 500000)])
    assert [levels.level_median("LadderCo", s) for s in (3, 4, 5)] == [None, None, None]


def test_level_median_is_none_for_a_bands_file_that_is_not_a_map(home):
    store.write_json(levels.bands_path(), [{"ladderco": {}}])
    assert levels.level_median("LadderCo", 4) is None


def test_level_median_skips_a_true_or_false_median(home):
    _band([("L6", "Staff Engineer", 400000)])
    bands = store.read_json(levels.bands_path(), {})
    bands["ladderco"]["levels"].insert(0, {"level": "L6", "name": "Staff", "median": True})
    store.write_json(levels.bands_path(), bands)
    assert levels.level_median("LadderCo", 4) == 400000, "a bool is not a pay number"


@pytest.mark.parametrize(
    "text",
    [
        'data: {"jsonrpc":"2.0","id":1,"error":"rate limited"}\n',
        'data: {"jsonrpc":"2.0","id":1,"result":[1]}\n',
        'data: {"jsonrpc":"2.0","id":1,"result":{"content":["x"]}}\n',
        'data: {"jsonrpc":"2.0","id":1,"result":{"content":"x"}}\n',
        "data: [1, 2]\n",
    ],
)
def test_an_off_shape_reply_is_a_levels_error_not_a_crash(text):
    with pytest.raises(levels.LevelsError):
        levels._parse(text)


@pytest.mark.parametrize(
    "reply",
    [
        [{"companySlug": "exampleco"}],
        "rate limited",
        {"companies": "exampleco"},
        {"companies": ["exampleco"]},
        {"companies": [{"companySlug": "exampleco", "levels": ["E5"]}]},
        {"companies": [{"companySlug": "exampleco", "levels": "E5"}]},
    ],
)
def test_save_bands_saves_nothing_from_an_off_shape_reply(home, reply):
    assert levels.save_bands(reply, "united-states", "software-engineer") == 0
