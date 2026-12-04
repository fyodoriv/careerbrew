"""levels.fyi through its official MCP server (issue #317): level pay bands (`jobs levels`), and the rules around them.

career-ops finds and scores jobs now; careerbrew keeps levels.fyi pay bands as an extra on its offer modes.

Every reply here is a small synthetic recording in `tests/fixtures/http/mcp.levels.fyi/` or a stub; no test calls
the network.
"""

import io
import json
import urllib.error

import pytest

from careerbrew import store
from careerbrew.cli import main
from careerbrew.jobs import levels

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


# ---------- jobs levels: the careerbrew extra on career-ops's offer modes ----------


def test_jobs_levels_fetches_and_shows_a_companys_level_pay(levels_home, capsys):
    assert main(["jobs", "levels", "ExampleCo", "--token", TOKEN_REF]) == 0
    out = capsys.readouterr().out
    assert "1 company with levels.fyi pay bands" in out
    assert "E5 Staff Engineer: 410,000 USD a year" in out
    assert levels.level_median("ExampleCo", 4) == 410000, "the band is saved for the offer modes to read"


def test_jobs_levels_without_a_sign_in_asks_for_one_and_calls_nothing(home, stub, monkeypatch, capsys):
    calls, _replies = stub
    monkeypatch.delenv(TOKEN_ENV, raising=False)
    assert main(["jobs", "levels", "ExampleCo", "--token", TOKEN_REF]) == 1
    assert "careerbrew secret set levels-fyi" in capsys.readouterr().out
    assert calls == []
    assert not levels.bands_path().exists()


def test_jobs_levels_with_no_company_reads_saved_bands_only(home, stub, capsys):
    calls, _replies = stub
    _band([("L6", "Staff Engineer", 400000)])
    assert main(["jobs", "levels", "--json"]) == 0
    assert json.loads(capsys.readouterr().out)["ladderco"]["levels"][0]["median"] == 400000
    assert calls == [], "showing saved bands never calls levels.fyi"


def test_jobs_levels_reads_the_cache_within_a_week(levels_home, stub, monkeypatch):
    calls, replies = stub
    monkeypatch.setenv(TOKEN_ENV, "synthetic-levels-token")
    replies["get-salaries-by-company-level"] = [levels._parse((FIXTURES / "http" / "mcp.levels.fyi" / "get-salaries-by-company-level.sse").read_text())]
    for extra in ([], [], ["--no-cache"]):
        assert main(["jobs", "levels", "ExampleCo", "--token", TOKEN_REF, *extra]) == 0
    assert [tool for tool, _ in calls] == ["get-salaries-by-company-level"] * 2, "the second run reads the cache; --no-cache asks again"
    assert set(STUB_TOKENS) == {"synthetic-levels-token"}


def test_a_failed_lookup_is_one_clear_line(levels_home, monkeypatch, capsys):
    def refuse(*_a, **_k):
        raise levels.LevelsError("levels.fyi did not accept the sign-in token (it lasts one hour); sign in again and update the token")

    monkeypatch.setattr(levels, "call", refuse)
    assert main(["jobs", "levels", "ExampleCo", "--token", TOKEN_REF, "--no-cache"]) == 1
    assert "sign in again" in capsys.readouterr().out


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
