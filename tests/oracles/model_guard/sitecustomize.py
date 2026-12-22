"""Test-only guard for the Python side of the step tests (#1382).

The tests put this folder first on `PYTHONPATH`. A model request then
reaches only a server that `CAREERBREW_MODEL_SERVERS` lists as
`host:port`, so no test or recording reaches the machine's own model.
Python startup code is the one way in: the recorder runs a pinned tree.
"""

import errno
import os
import sys
import urllib.error
import urllib.parse
import urllib.request

_allowed = os.environ.get("CAREERBREW_MODEL_SERVERS")
_open = urllib.request.OpenerDirector.open


def _guarded(self, fullurl, *args, **kwargs):
    url = urllib.parse.urlsplit(getattr(fullurl, "full_url", fullurl))
    allowed = [server.strip() for server in (_allowed or "").split(",")]
    if url.path.endswith("/chat/completions") and url.netloc not in allowed:
        raise urllib.error.URLError(ConnectionRefusedError(errno.ECONNREFUSED, "Connection refused"))
    return _open(self, fullurl, *args, **kwargs)


if _allowed is not None:
    urllib.request.OpenerDirector.open = _guarded

# Python imports only the first `sitecustomize`. Run the next one, if any.
_here = os.path.dirname(os.path.abspath(__file__))
sys.path[:] = [entry for entry in sys.path if os.path.abspath(entry) != _here]
_guard = sys.modules.pop("sitecustomize")
try:
    import sitecustomize  # noqa: F401
except ModuleNotFoundError as error:
    if error.name != "sitecustomize":
        raise
    sys.modules["sitecustomize"] = _guard
