"""Model redirect policy at the urllib boundary, using only in-memory responses."""

import io
import urllib.error
import urllib.request
import urllib.response
from email.message import Message

import pytest

from careerbrew import machine, models


@pytest.mark.parametrize(
    ("start", "target", "role", "keyed", "allowed"),
    [
        ("http://localhost:8000/start", "http://localhost:8001/end", "personal", True, False),
        ("https://model.example/start", "/end", "personal", True, True),
        ("http://localhost/start", "http://model.example/end", "corporate", False, False),
        ("https://model.example/start", "http://model.example/end", "personal", False, False),
    ],
)
def test_model_redirect_policy(monkeypatch, start, target, role, keyed, allowed):
    seen = []

    def reply(handler, request):
        url = request.full_url
        seen.append(url)
        headers = Message()
        if url == start:
            headers["Location"] = target
            code, body = 302, b""
        else:
            code, body = 200, b'{"choices":[{"message":{"content":"ok"}}]}'
        response = urllib.response.addinfourl(io.BytesIO(body), headers, url, code)
        response.msg = "synthetic response"
        return response

    monkeypatch.setattr(machine, "role", lambda: role)
    monkeypatch.setenv("CB_TEST_MODEL_KEY", "fixture")
    monkeypatch.setattr(urllib.request.HTTPHandler, "http_open", reply)
    monkeypatch.setattr(urllib.request.HTTPSHandler, "https_open", reply)
    payload = {"_api_key_env": "CB_TEST_MODEL_KEY" if keyed else ""}
    if allowed:
        assert models._http_transport(payload, start) == "ok"
        assert seen == [start, "https://model.example/end"]
    else:
        with pytest.raises(urllib.error.URLError):
            models._http_transport(payload, start)
        assert seen == [start]
