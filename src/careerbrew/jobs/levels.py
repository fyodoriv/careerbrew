"""levels.fyi through its official free MCP server (https://mcp.levels.fyi/), never the website.

The website answers scripts with 403 and its terms forbid scraping, so careerbrew reads levels.fyi only through
the MCP server levels.fyi publishes for AI assistants (https://www.levels.fyi/mcp/). Without a sign-in it allows
20 tool calls a minute; careerbrew keeps under that with `CALLS_PER_MINUTE`.

The server speaks Streamable HTTP JSON-RPC: one POST per tool call, and the reply is a short SSE stream
(`event: message` / `data: {json}`). No session id is needed. Inputs are levels.fyi slugs (`software-engineer`,
`united-states`); all pay is yearly USD.

What leaves the machine: the search filters only (role words, a location slug, work arrangement, a salary
floor, company slugs). Never a name, a resume, or your own pay. `ALLOWED_TOOLS` is the only list of tools
code may call; `add-salary-submission`, `upload-resume`, `get-profile` and `send-feedback` are never on it.

Pay by company level (`get-salaries-by-company-level`) needs a signed-in levels.fyi account; without one the
tool answers "Sign in to Levels.fyi (free)". A user who signs in with their own free account may give the levels
source a `token:` secret reference (keychain:, op:// or env:) to their own OAuth access token; careerbrew sends it
only on that call, as `Authorization: Bearer`, and never stores, logs or prints it. levels.fyi grants free access
for personal, non-commercial use only, so careerbrew ships no shared token and no client secret.

Tests and e2e runs set `CAREERBREW_HTTP_FIXTURES=<dir>`. Then a call reads the recorded reply
`<dir>/mcp.levels.fyi/<tool>.sse` instead of the network.
"""

from __future__ import annotations

import http.client
import json
import os
import time
import urllib.error
import urllib.request
from typing import Any

from .. import CONTACT, connectors, paths, store

ENDPOINT = "https://mcp.levels.fyi/"
CALLS_PER_MINUTE = 18  # levels.fyi allows 20 a minute without a sign-in; stay under it
MIN_GAP_S = 60 / CALLS_PER_MINUTE
TIMEOUT_S = 30
ALLOWED_TOOLS = frozenset({"search-jobs", "get-job", "get-salaries-by-company-level", "get-company-levels", "search-companies", "search-locations", "search-job-families"})
JOBS_TTL = 6 * 3600
BANDS_TTL = 7 * 24 * 3600  # level pay moves slowly; one lookup a week per company is plenty
BATCH = 5  # get-salaries-by-company-level takes at most 5 companies per call

# Module scope, one process: when this process last called the server. Every call in one `jobs scan` shares it, so
# the whole scan stays under the rate limit. It resets when the process ends; nothing else reads it.
_LAST_CALL: list[float] = [0.0]


class LevelsError(RuntimeError):
    """levels.fyi did not answer usefully: a timeout, an HTTP error, a rate limit, or a tool error. The message says which."""


def _parse(text: str) -> Any:
    """The tool's JSON result from an SSE reply (or a plain JSON-RPC reply)."""
    messages = []
    stripped = text.strip()
    try:
        if stripped.startswith("{"):
            messages.append(json.loads(stripped))
        else:
            messages.extend(json.loads(line[5:].strip()) for line in text.splitlines() if line.startswith("data:"))
    except ValueError as exc:
        raise LevelsError("levels.fyi sent a reply that was cut short or is not JSON") from exc
    reply = next((m for m in messages if isinstance(m, dict) and ("result" in m or "error" in m)), None)
    if reply is None:
        raise LevelsError("levels.fyi sent no JSON-RPC reply")
    if "error" in reply:
        error = reply["error"]
        why = error.get("message", "unknown error") if isinstance(error, dict) else error or "unknown error"
        raise LevelsError(f"levels.fyi refused the call: {str(why)[:200]}")
    result = reply["result"] or {}
    if not isinstance(result, dict):
        raise LevelsError("levels.fyi sent a result that is not an object")
    content = result.get("content") or []
    if not isinstance(content, list):
        raise LevelsError("levels.fyi sent content that is not a list")
    body = next((str(c.get("text", "")) for c in content if isinstance(c, dict) and c.get("type") == "text"), "")
    if result.get("isError"):
        raise LevelsError(f"levels.fyi tool error: {body[:200]}")
    if "structuredContent" in result and not body:
        return result["structuredContent"]
    try:
        return json.loads(body)
    except ValueError as exc:
        raise LevelsError("levels.fyi sent a reply that is not JSON") from exc


def _wait_turn() -> None:
    gap = time.monotonic() - _LAST_CALL[0]
    if gap < MIN_GAP_S:
        time.sleep(MIN_GAP_S - gap)
    _LAST_CALL[0] = time.monotonic()


def call(tool: str, arguments: dict[str, Any], *, timeout: float = TIMEOUT_S, token: str | None = None) -> Any:
    """Call one read-only levels.fyi tool and return its parsed JSON result.

    `token` is the user's own levels.fyi access token, sent as a bearer header; it is never logged or cached."""
    if tool not in ALLOWED_TOOLS:
        raise LevelsError(f"careerbrew never calls the levels.fyi tool {tool}")
    connectors.check_host(ENDPOINT)
    if os.environ.get("CAREERBREW_HTTP_FIXTURES"):
        fixture = connectors._fixture_path(ENDPOINT + tool, ".sse")
        if not fixture.exists():
            raise LevelsError(f"no fixture for levels.fyi {tool}")
        return _parse(fixture.read_text(encoding="utf-8"))
    body = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}
    headers = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream", "User-Agent": f"careerbrew/0.2 (personal job search; contact via {CONTACT})"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(ENDPOINT, data=json.dumps(body).encode(), headers=headers)
    _wait_turn()
    try:
        with connectors.open_url(req, timeout=timeout) as resp:
            try:
                raw = resp.read()
            except http.client.IncompleteRead as exc:
                # The SSE stream closes the connection without the last empty chunk; the message itself is complete.
                raw = exc.partial
            text = raw.decode("utf-8", "replace")
    except urllib.error.HTTPError as exc:
        if exc.code == 401:
            raise LevelsError("levels.fyi did not accept the sign-in token (it lasts one hour); sign in again and update the token") from exc
        if exc.code == 429:
            raise LevelsError("levels.fyi rate limit reached (20 calls a minute without a sign-in); try again in a minute") from exc
        raise LevelsError(f"levels.fyi answered HTTP {exc.code}") from exc
    except TimeoutError as exc:
        raise LevelsError(f"levels.fyi did not answer in {int(timeout)} s") from exc
    except urllib.error.URLError as exc:
        raise LevelsError(f"levels.fyi is unreachable ({type(exc.reason).__name__})") from exc
    return _parse(text)


def cached_call(tool: str, arguments: dict[str, Any], ttl_seconds: float, no_cache: bool = False, token: str | None = None) -> Any:
    """`call`, cached by the tool and its arguments (AGENTS.md rule 10): the same search never runs twice in `ttl_seconds`."""
    if no_cache:
        return call(tool, arguments, token=token)
    # The token is not part of the key: the answer depends on the filters only, and a key never holds a secret.
    value, _hit = store.cached(["levels", tool, json.dumps(arguments, sort_keys=True)], lambda: call(tool, arguments, token=token), ttl_seconds=ttl_seconds)
    return value


# ---------- pay bands ----------

LEVEL_WORDS = {5: ("principal", "staff"), 4: ("staff",), 3: ("senior",)}  # posting seniority -> level names to look for, best first
# A longer title that holds the level word but names another level: "senior staff" is above staff, and
# "member of technical staff" (MTS) is an entry level. A name with one of these never matches the word.
NOT_LEVEL = {
    "staff": ("senior staff", "sr staff", "principal staff", "technical staff", "mts"),
    "senior": ("senior staff", "sr staff", "senior principal", "sr principal"),
    "principal": ("senior principal", "sr principal", "principal staff"),
}
ROLE_WORDS = ("software engineer", "engineer", "swe", "developer")


def bands_path():
    return paths.sub("jobs", "pay-bands.json")


def save_bands(reply: dict[str, Any], location: str, family: str, names: dict[str, str] | None = None) -> int:
    """Merge one get-salaries-by-company-level reply into `jobs/pay-bands.json`. Returns the companies with levels.

    Each band is saved under its slug and under the slug of the company's plain name (`names`), so a posting
    from another source finds it by company name."""
    companies = reply.get("companies") if isinstance(reply, dict) else None
    if not isinstance(companies, list):
        return 0  # an off-shape reply (a list, a string, no companies) saves nothing and never raises
    path = bands_path()
    bands = store.read_json(path, {}) or {}
    n = 0
    for company in companies:
        rows = company.get("levels") if isinstance(company, dict) else None
        levels = [
            {"level": str(lv.get("level", "")), "name": str(lv.get("secondaryLevelName") or ""), "median": lv.get("medianTotalCompensation")}
            for lv in (rows if isinstance(rows, list) else [])
            if isinstance(lv, dict) and isinstance(lv.get("medianTotalCompensation"), int | float) and not isinstance(lv.get("medianTotalCompensation"), bool)
        ]
        if levels:
            slug = str(company.get("companySlug", ""))
            for key in {slug, slug_of((names or {}).get(slug, slug))}:
                bands[key] = {"location": location, "family": family, "levels": levels}
            n += 1
    store.write_json_if_changed(path, bands)
    return n


def lookup_bands(names: dict[str, str], *, location: str, family: str, no_cache: bool = False, token: str | None = None) -> int:
    """Fetch the level pay of each company (slug -> plain name), five per call, and save them. Returns the companies with levels.

    levels.fyi answers this tool only for a signed-in user, so it needs `token` (see the module docstring)."""
    found = 0
    unique = [s for s in names if s]
    for i in range(0, len(unique), BATCH):
        args = {"jobFamilySlug": family, "locationSlug": location, "companySlugs": unique[i : i + BATCH]}
        found += save_bands(cached_call("get-salaries-by-company-level", args, BANDS_TTL, no_cache, token) or {}, location, family, names)
    return found


_BANDS_CACHE: dict[str, Any] = {}  # module scope, keyed by the bands file's size and mtime: re-read when it changes


def _bands() -> dict[str, Any]:
    path = paths.data_root() / "jobs" / "pay-bands.json"  # read only: never create the jobs folder to look
    stamp = f"{path}:{path.stat().st_size}:{path.stat().st_mtime_ns}" if path.exists() else ""
    if _BANDS_CACHE.get("stamp") != stamp:
        _BANDS_CACHE.update(stamp=stamp, bands=(store.read_json(path, {}) or {}) if stamp else {})
    return _BANDS_CACHE["bands"]


def slug_of(company: str) -> str:
    """levels.fyi's slug for a plain company name: lower case, words joined by hyphens (`Example Co` -> `example-co`)."""
    return "-".join("".join(ch if ch.isalnum() else " " for ch in company.lower()).split())


def level_median(company: str, seniority: int) -> float | None:
    """The yearly median total pay at `company` for a posting of this seniority, from saved levels.fyi bands.

    A staff posting (seniority 4) uses the level levels.fyi names Staff; principal falls back to staff; senior uses
    Senior. None when the company has no saved band or no level with that name.
    """
    bands = _bands()
    band = bands.get(slug_of(company)) if isinstance(bands, dict) else None
    if not isinstance(band, dict):
        return None
    rows = [lv for lv in band.get("levels") or [] if isinstance(lv, dict) and isinstance(lv.get("median"), int | float) and not isinstance(lv.get("median"), bool)]
    for word in LEVEL_WORDS.get(seniority, ()):
        # An exact name ("Staff", "Staff Engineer") wins over a longer one that only holds the word.
        matches = [(rank, i) for i, lv in enumerate(rows) if (rank := _level_match(lv, word)) is not None]
        best = min(matches, default=None)
        if best is not None:
            return float(rows[best[1]]["median"])
    return None


def _words(text: Any) -> str:
    return " ".join("".join(ch if ch.isalnum() else " " for ch in str(text or "").lower()).split())


def _level_match(lv: dict[str, Any], word: str) -> int | None:
    """0 when a level's name is exactly the level word (with or without a role word), 1 when it holds the word whole
    and is not a longer title for another level (`NOT_LEVEL`), else None. Level and name are checked apart."""
    found = None
    for name in (_words(lv.get("level")), _words(lv.get("name"))):
        padded = f" {name} "
        if f" {word} " not in padded or any(f" {other} " in padded for other in NOT_LEVEL.get(word, ())):
            continue
        exact = name == word or any(name == f"{word} {role}" for role in ROLE_WORDS)
        found = 0 if exact else (found if found == 0 else 1)
    return found
