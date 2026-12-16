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
            self.rfile.read(int(self.headers.get("Content-Length", "0")))
            visits.append((self.path, self.headers.get("Authorization") == "Bearer fixture"))
            if self.path in redirects:
                self.send_response(302)
                self.send_header("Location", redirects[self.path])
                self.end_headers()
                return
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"choices":[{"message":{"content":"ok"}}]}')

        do_GET = do_POST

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


@pytest.mark.parametrize("paths", [["/other"], ["/chain", "/other"]], ids=["direct", "chained"])
def test_keyed_model_call_stays_on_its_origin(monkeypatch, paths):
    monkeypatch.setattr(machine, "role", lambda: "personal")
    monkeypatch.setenv("no_proxy", "127.0.0.1")
    monkeypatch.setenv("CB_TEST_MODEL_KEY", "fixture")
    with model_server() as (base, redirects, visits), model_server() as (other, _, other_visits):
        redirects.update({"/same": "/end", "/other": other + "/end", "/chain": "/other"})
        assert models._http_transport({"_api_key_env": "CB_TEST_MODEL_KEY"}, base + "/same") == "ok"
        assert visits == [("/same", True), ("/end", True)]

        visits.clear()
        with pytest.raises(urllib.error.URLError, match="another address"):
            models._http_transport({"_api_key_env": "CB_TEST_MODEL_KEY"}, base + paths[0])
        assert visits == [(path, True) for path in paths]
        assert other_visits == []


@pytest.mark.parametrize(
    ("start", "target", "role", "keyed", "allowed", "via"),
    [
        ("http://localhost:8000/start", "http://localhost:8001/end", "personal", True, False, None),
        ("https://model.example/start", "/end", "personal", True, True, None),
        ("http://localhost/start", "http://model.example/end", "corporate", False, False, None),
        ("http://localhost/start", "http://model.example/end", "corporate", False, False, "http://localhost/next"),
        ("https://model.example/start", "http://model.example/end", "personal", False, False, None),
    ],
)
def test_model_redirect_policy(monkeypatch, start, target, role, keyed, allowed, via):
    seen = []
    redirects = {start: via, via: target} if via else {start: target}

    def reply(handler, request):
        url = request.full_url
        seen.append(url)
        headers = Message()
        if url in redirects:
            headers["Location"] = redirects[url]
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
        assert seen == ([start, via] if via else [start])
