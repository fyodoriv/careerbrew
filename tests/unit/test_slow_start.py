"""The one server start check with no native copy. It goes with the Python server.

The other start cases are in `crates/cbcli/tests/port_slow_start.rs`.
"""

from __future__ import annotations

from careerbrew import server


def test_a_bind_never_waits_for_a_reverse_name_lookup(monkeypatch):
    """Hosted macOS run 2026-11-13: every real server start missed its wait, because the stdlib
    bind asks the resolver for the host's full name (`socket.getfqdn`), which hangs with no resolver answer."""
    import socket

    def no_resolver(*_a, **_k):
        raise AssertionError("the bind asked the resolver for a name")

    monkeypatch.setattr(socket, "getfqdn", no_resolver)
    srv = server.make_server(0, "synthetic")
    try:
        assert srv.server_name == "127.0.0.1" and srv.server_port == srv.server_address[1]
    finally:
        srv.server_close()
