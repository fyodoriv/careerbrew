"""Model routing with a privacy guard.

`complete()` picks the first route in config/models.yaml that may see the
data, calls it, and falls back to a deterministic answer when no model is
reachable. Rules:
- personal or business data goes only to routes with `private_data: true`;
- plugin policies (plugins.effective_policy) can narrow the allowed routes;
- text sent to a non-private route is also scanned for sensitive terms.
"""

from __future__ import annotations

import json
import os
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable
from dataclasses import dataclass
from typing import Any

from . import connectors, events, machine, paths, privacy, store
from .connectors import LOCAL_HOSTS

Transport = Callable[[dict[str, Any], str], str]


@dataclass
class Route:
    name: str
    provider: str
    model: str
    private_data: bool
    base_url: str = ""
    api_key_env: str = ""


def routes() -> list[Route]:
    cfg = store.read_yaml(paths.config_dir() / "models.yaml", {}) or {}
    out = []
    for r in cfg.get("routes", []):
        out.append(
            Route(
                name=r["name"],
                provider=r.get("provider", ""),
                model=str(r.get("model", "")),
                private_data=bool(r.get("private_data", False)),
                base_url=os.path.expandvars(r.get("base_url", "")),
                api_key_env=r.get("api_key_env", ""),
            )
        )
    return out


def session_models() -> dict[str, str]:
    """Alias to model id for agent sessions careerbrew asks a host to start (`session_models` in models.yaml)."""
    cfg = store.read_yaml(paths.config_dir() / "models.yaml", {}) or {}
    raw = cfg.get("session_models") if isinstance(cfg, dict) else None
    if not isinstance(raw, dict):
        return {}
    # A blank or non-text id or alias is left out, so a session never starts with "" or "None" as its model,
    # and a padded alias such as " sonnet " reads as "sonnet".
    return {k.strip(): v.strip() for k, v in raw.items() if isinstance(k, str) and k.strip() and isinstance(v, str) and v.strip()}


def _on_this_machine(r: Route) -> bool:
    return _local_url(r.base_url)


def _local_url(url: str) -> bool:
    return urllib.parse.urlsplit(url).hostname in LOCAL_HOSTS


def allowed_routes(sensitivity: str) -> list[Route]:
    if sensitivity not in privacy.SENSITIVITIES:
        raise ValueError(f"unknown sensitivity {sensitivity!r}; use one of {privacy.SENSITIVITIES}")
    from . import plugins

    policy = plugins.effective_policy()
    corporate = machine.role() == "corporate"
    out = []
    for r in routes():
        if sensitivity != privacy.PUBLIC and not r.private_data:
            continue
        if policy.get("allowed_routes") is not None and r.name not in policy["allowed_routes"]:
            continue
        if corporate and sensitivity != privacy.PUBLIC and not _on_this_machine(r):
            continue  # corporate business data goes to no hosted model, whatever private_data says
        out.append(r)
    return out


def _http_transport(payload: dict[str, Any], url: str, timeout: float = 60) -> str:
    headers = {"Content-Type": "application/json"}
    key_env = payload.pop("_api_key_env", "")
    if key_env and os.environ.get(key_env):
        headers["Authorization"] = f"Bearer {os.environ[key_env]}"
    req = urllib.request.Request(url, data=json.dumps(payload).encode(), headers=headers)
    local_only = _local_url(url) and machine.role() == "corporate"

    def check_target(target: str) -> None:
        if local_only and not _local_url(target):
            raise urllib.error.URLError("corporate local model redirect must stay on this machine")

    try:
        with connectors.open_with_redirect_policy(req, timeout, check_target) as resp:
            body = json.loads(resp.read())
    except connectors.ConnectorError as exc:
        raise urllib.error.URLError(str(exc)) from exc
    return body["choices"][0]["message"]["content"]


def complete(
    prompt: str,
    sensitivity: str,
    fallback: Callable[[], str],
    transport: Transport | None = None,
) -> tuple[str, str]:
    """Return (text, route name). Route "fallback" means no model answered."""
    if os.environ.get("CAREERBREW_LLM", "on") == "off":
        return fallback(), "fallback"
    transport = transport or _http_transport
    candidates = allowed_routes(sensitivity)
    for r in candidates:
        if not r.private_data:
            privacy.assert_clean(prompt, f"route:{r.name}")
        payload: dict[str, Any] = {
            "model": r.model,
            "messages": [{"role": "user", "content": prompt}],
            "temperature": 0,
            "_api_key_env": r.api_key_env,
        }
        try:
            text = transport(payload, r.base_url.rstrip("/") + "/chat/completions")
        except (urllib.error.URLError, OSError, KeyError, ValueError, TimeoutError):
            events.emit("llm.unavailable", route=r.name)
            continue
        events.emit("llm.call", route=r.name)
        return text, r.name
    return fallback(), "fallback"
