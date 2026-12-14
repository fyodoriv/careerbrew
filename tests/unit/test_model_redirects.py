"""Model redirect policy at the urllib boundary, using loopback servers and in-memory responses."""

import io
import threading
import urllib.error
import urllib.request
import urllib.response
from contextlib import contextmanager
from email.message import Message
from http.server import BaseHTTPRequestHandler, HTTPServer

import pytest

from careerbrew import machine, models


@contextmanager
def model_server():
    visits = []
    redirects = {}

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            self.send_response(302)
            self.send_header("Location", redirects[self.path])
            self.end_headers()

        def do_GET(self):
            visits.append(self.path)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"choices":[{"message":{"content":"ok"}}]}')

        def log_message(self, *args):
            pass

    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}", redirects, visits
        finally:
            server.shutdown()
            thread.join()


def test_keyed_model_call_stays_on_its_origin(monkeypatch):
    monkeypatch.setattr(machine, "role", lambda: "personal")
    monkeypatch.setenv("no_proxy", "127.0.0.1")
    monkeypatch.setenv("CB_TEST_MODEL_KEY", "fixture")
    with model_server() as (base, redirects, visits), model_server() as (other, _, other_visits):
        redirects.update({"/same": "/end", "/other": other + "/end"})
        assert models._http_transport({"_api_key_env": "CB_TEST_MODEL_KEY"}, base + "/same") == "ok"
        with pytest.raises(urllib.error.URLError):
            models._http_transport({"_api_key_env": "CB_TEST_MODEL_KEY"}, base + "/other")
        assert visits == ["/end"]
        assert other_visits == []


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
    monkeypatch.setattr(urllib.request, "_opener", None)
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
