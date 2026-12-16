"""rust-03 per-action native route: `console._native_route`, run by the console script and `cli.main` (docs/rust-migration.md).

Every case uses a fake `careerbrew-native` in tmp_path and a scratch route file; nothing here builds or runs the real
binary (the e2e story US-111 does). rust-26 deletes this file with the shim.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

from careerbrew import actions, cli, console

ROOT = Path(__file__).resolve().parents[2]


@pytest.fixture
def route(home, tmp_path, monkeypatch):
    """A scratch route file and a fake native binary that records its argv and exits with $FAKE_RC."""
    monkeypatch.setenv("CAREERBREW_EVENTS", "on")
    for key in ("FAKE_OUT", "FAKE_SIGNAL", "FAKE_RC", "CAREERBREW_NATIVE", "CAREERBREW_NATIVE_BIN", "CAREERBREW_ROUTE_ACTIONS", "CAREERBREW_ROUTE_CONFIG_SHOW", "COLUMNS"):
        monkeypatch.delenv(key, raising=False)
    routes = tmp_path / "native-routes.txt"
    routes.write_text("# header\nactions python\nconfig.show python\n", encoding="utf-8")
    monkeypatch.setattr(console, "NATIVE_ROUTES", routes)
    marker = tmp_path / "native-ran.txt"
    fake = tmp_path / "careerbrew-native"
    fake.write_text(f'#!/bin/sh\nprintf "%s\\n" "$@" > "{marker}"\necho "fake stderr" >&2\n[ -n "$FAKE_OUT" ] && echo "$FAKE_OUT"\n[ -n "$FAKE_SIGNAL" ] && kill -"$FAKE_SIGNAL" $$\nexit "${{FAKE_RC:-0}}"\n', encoding="utf-8")
    fake.chmod(0o755)
    monkeypatch.setattr(console, "NATIVE_BIN", fake)

    class Route:
        def __init__(self):
            self.routes, self.marker, self.fake = routes, marker, fake

        def set(self, text: str) -> None:
            routes.write_text("# header\n" + text, encoding="utf-8")

        def ran(self) -> list[str] | None:
            return marker.read_text(encoding="utf-8").splitlines() if marker.exists() else None

        def events(self) -> list[dict]:
            log = home / "logs" / "events.jsonl"
            return [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []

    return Route()


# rust-03 activated `actions`; rust-26 activated the read-only rust-06 and rust-07 commands whose end-to-end parity
# test passes (crates/cbcli/tests/parity.rs). Later steps switch more commands on from their own modules in
# crates/cbcli/src/steps/; `every_native_route_has_a_native_handler` there fails on a native route with no handler.
NATIVE_BY_DEFAULT = {"actions", "machine.show", "plugin.list", "plugin.verify", "connectors.list", "data.status", "backup.verify"}


def test_the_committed_route_file_keeps_the_pilot_native_and_names_only_two_routes():
    routes = console._native_routes()
    assert NATIVE_BY_DEFAULT <= {k for k, v in routes.items() if v == "native"}
    assert set(routes.values()) <= {"python", "native"}
    assert console.NATIVE_ROUTES == ROOT / "config" / "native-routes.txt"


def test_a_three_word_action_is_routed_by_its_dotted_name(route):
    route.set("work.priority.set native\nwork.priority python\n")
    assert console._native_route(["work", "priority", "set", "acme", "--rank", "1"]) == 0
    assert route.ran() == ["work", "priority", "set", "acme", "--rank", "1"]


def test_the_child_gets_the_repo_for_the_default_data_root(route, tmp_path):
    """careerbrew-native cannot find this package's repo itself; the console script passes it."""
    route.set("actions native\n")
    seen = tmp_path / "repo.txt"
    route.fake.write_text(f'#!/bin/sh\nprintf "%s" "$CAREERBREW_NATIVE_REPO" > "{seen}"\n', encoding="utf-8")
    assert console._native_route(["actions", "--json"]) == 0
    assert seen.read_text(encoding="utf-8") == str(ROOT)


def test_the_child_learns_whether_stdout_is_a_terminal(route, tmp_path, monkeypatch):
    """The binary's output is captured, so it cannot see the terminal itself; `may_show_business` needs it (rust-28p)."""
    route.set("actions native\n")
    seen = tmp_path / "tty.txt"
    route.fake.write_text(f'#!/bin/sh\nprintf "%s" "$CAREERBREW_NATIVE_STDOUT_TTY" > "{seen}"\n', encoding="utf-8")
    for tty, want in ((True, "1"), (False, "0")):
        monkeypatch.setattr(cli.sys.stdout, "isatty", lambda tty=tty: tty, raising=False)
        monkeypatch.setenv("CAREERBREW_NATIVE_STDOUT_TTY", "1" if want == "0" else "0")
        assert console._native_route(["actions", "--json"]) == 0
        assert seen.read_text(encoding="utf-8") == want


def test_a_python_route_does_not_run_the_binary(route):
    assert console._native_route(["actions", "--json"]) is None
    assert route.ran() is None and route.events() == []


def test_a_native_route_runs_the_binary_with_the_full_argv_and_returns_its_code(route, monkeypatch):
    route.set("actions native\n")
    monkeypatch.setenv("FAKE_RC", "3")
    assert console._native_route(["actions", "--json"]) == 3
    assert route.ran() == ["actions", "--json"]


def test_a_two_word_action_is_routed_by_its_dotted_name(route):
    route.set("config.show native\n")
    assert console._native_route(["config", "show"]) == 0
    assert route.ran() == ["config", "show"]


def test_a_missing_binary_falls_back_to_python_with_a_content_free_event(route, monkeypatch, tmp_path):
    route.set("actions native\n")
    monkeypatch.setenv("CAREERBREW_NATIVE_BIN", str(tmp_path / "gone"))
    assert console._native_route(["actions", "--json"]) is None
    (event,) = route.events()
    assert event["event"] == "cli.native_fallback" and event["command"] == "actions"
    assert str(tmp_path) not in json.dumps(event)


def test_a_file_that_is_not_executable_falls_back_too(route):
    route.set("actions native\n")
    route.fake.chmod(0o644)
    assert console._native_route(["actions"]) is None
    assert [e["event"] for e in route.events()] == ["cli.native_fallback"]


def test_exit_64_falls_back_to_python_and_logs_unsupported(route, monkeypatch, capsys):
    route.set("actions native\n")
    monkeypatch.setenv("FAKE_RC", "64")
    assert console._native_route(["actions", "--json"]) is None
    assert route.ran() == ["actions", "--json"]
    assert [e["event"] for e in route.events()] == ["cli.native_unsupported"]
    assert "fake stderr" not in capsys.readouterr().err  # the native refusal is not shown before Python runs


def test_the_kill_switch_keeps_python(route, monkeypatch):
    route.set("actions native\n")
    monkeypatch.setenv("CAREERBREW_NATIVE", "off")
    assert console._native_route(["actions", "--json"]) is None
    assert route.ran() is None


def test_the_env_override_wins_both_ways(route, monkeypatch):
    route.set("actions native\nconfig.show python\n")
    monkeypatch.setenv("CAREERBREW_ROUTE_ACTIONS", "python")
    assert console._native_route(["actions"]) is None
    monkeypatch.setenv("CAREERBREW_ROUTE_CONFIG_SHOW", "native")
    assert console._native_route(["config", "show"]) == 0
    assert route.ran() == ["config", "show"]


def test_an_unknown_override_value_keeps_the_file_route(route, monkeypatch):
    route.set("actions python\n")
    monkeypatch.setenv("CAREERBREW_ROUTE_ACTIONS", "yes")
    assert console._native_route(["actions"]) is None


@pytest.mark.parametrize("argv", [["--version"], ["-h"], ["--bogus", "actions"], [], ["--no-watch"], ["--no-web", "actions"], ["nosuch"]])
def test_a_leading_flag_a_bare_run_or_an_unknown_command_goes_to_python(route, argv):
    route.set("actions native\n")
    assert console._native_route(argv) is None
    assert route.ran() is None


def test_help_routes_native_only_at_80_columns(route, monkeypatch):
    route.set("actions native\n")
    assert console._native_route(["actions", "--help"]) is None
    monkeypatch.setenv("COLUMNS", "120")
    assert console._native_route(["actions", "-h"]) is None
    monkeypatch.setenv("COLUMNS", "80")
    assert console._native_route(["actions", "-h"]) == 0


def test_a_missing_route_file_routes_nothing(route, monkeypatch, tmp_path):
    monkeypatch.setattr(console, "NATIVE_ROUTES", tmp_path / "absent.txt")
    assert console._native_route(["actions"]) is None


def test_main_with_argv_never_routes(route, monkeypatch):
    """`cli.main(argv)` (tests, `actions.run`) skips the prelude; only the console script's `main()` routes."""
    route.set("actions native\n")
    monkeypatch.setattr(sys, "argv", ["careerbrew", "actions", "--json"])
    assert cli.main(["actions", "--json"]) == 0
    assert route.ran() is None
    assert cli.main() == 0
    assert route.ran() == ["actions", "--json"]


def test_the_console_script_routes_once_and_runs_a_refusal_in_python(route, monkeypatch, capsys):
    """rust-26: `console.main` tries the binary itself, then runs `cli.main` with the argv, which skips the prelude."""
    route.set("actions native\n")
    monkeypatch.setenv("FAKE_RC", "64")
    monkeypatch.setattr(sys, "argv", ["careerbrew", "actions", "--json"])
    assert console.main() == 0
    assert json.loads(capsys.readouterr().out)  # Python's own `actions --json` answer
    assert [e["event"] for e in route.events()].count("cli.native_unsupported") == 1  # one native try, not two


_NO_CLI_CHILD = """
import sys
from pathlib import Path
from careerbrew import console
console.NATIVE_ROUTES, console.NATIVE_BIN = Path(sys.argv[1]), Path(sys.argv[2])
sys.argv = ["careerbrew", *sys.argv[3:]]
rc = console.main()
print("cli imported:", "careerbrew.cli" in sys.modules, flush=True)
sys.exit(rc)
"""


def test_a_command_the_binary_serves_never_imports_the_cli(route):
    """rust-26: a served command pays for the route file, env and binary only; a refusal still loads `cli` and runs it."""
    route.set("actions native\n")
    for rc, imported in (("0", False), ("64", True)):
        env = {**os.environ, "FAKE_RC": rc}
        done = subprocess.run([sys.executable, "-c", _NO_CLI_CHILD, str(route.routes), str(route.fake), "actions", "--json"], capture_output=True, text=True, env=env, check=False, timeout=120)  # noqa: S603
        assert done.returncode == 0, done.stderr
        assert done.stdout.splitlines()[-1] == f"cli imported: {imported}"


def test_python_dash_m_careerbrew_routes_without_the_cli(route, home):
    """`python -m careerbrew` (the parity harness, the web app's background start) runs the console script."""
    env = {**os.environ, "CAREERBREW_HOME": str(home), "CAREERBREW_NATIVE_BIN": str(route.fake), "FAKE_OUT": "native out"}
    done = subprocess.run([sys.executable, "-X", "importtime", "-m", "careerbrew", "actions", "--json"], capture_output=True, text=True, env=env, check=False, timeout=120)  # noqa: S603
    assert (done.returncode, done.stdout) == (0, "native out\n"), done.stderr
    assert route.ran() == ["actions", "--json"]
    assert "careerbrew.console" in done.stderr and "careerbrew.cli" not in done.stderr


def test_the_web_path_never_runs_the_native_binary(route, monkeypatch):
    route.set("actions native\n")
    monkeypatch.setattr(sys, "argv", ["careerbrew", "actions", "--json"])
    actions.run("actions", {})
    assert route.ran() is None


def test_exit_64_after_stdout_shows_none_of_it(route, monkeypatch, capsys):
    """Review: a refusal that printed first would duplicate output once Python runs; native output is held until exit."""
    route.set("actions native\n")
    monkeypatch.setenv("FAKE_RC", "64")
    monkeypatch.setenv("FAKE_OUT", "partial native line")
    assert console._native_route(["actions", "--json"]) is None
    assert "partial native line" not in capsys.readouterr().out


def test_native_stdout_and_stderr_reach_the_caller(route, monkeypatch, capsys):
    route.set("actions native\n")
    monkeypatch.setenv("FAKE_OUT", "native out")
    assert console._native_route(["actions", "--json"]) == 0
    seen = capsys.readouterr()
    assert seen.out == "native out\n" and seen.err == "fake stderr\n"


def test_a_signal_killed_child_exits_128_plus_the_signal(route, monkeypatch):
    route.set("actions native\n")
    monkeypatch.setenv("FAKE_SIGNAL", "9")
    assert console._native_route(["actions", "--json"]) == 137


def test_a_binary_that_cannot_start_falls_back_to_python(route, monkeypatch):
    route.set("actions native\n")
    route.fake.write_text("#!/nonexistent/interpreter\n", encoding="utf-8")
    assert console._native_route(["actions", "--json"]) is None
    assert [e["event"] for e in route.events()] == ["cli.native_fallback"]


def test_ctrl_c_during_a_native_run_exits_130_with_no_traceback(route, monkeypatch):
    route.set("actions native\n")

    def interrupted(*_a, **_k):
        raise KeyboardInterrupt

    monkeypatch.setattr(subprocess, "run", interrupted)
    assert console._native_route(["actions", "--json"]) == 130


_SERVE_CHILD = """
import os, sys
from pathlib import Path
from careerbrew import console
console.NATIVE_ROUTES, console.NATIVE_BIN = Path(sys.argv[1]), Path(sys.argv[2])
print(os.getpid(), flush=True)
print("fell back", console._native_route(sys.argv[3:]), flush=True)
"""


def _serve_child(route, args: list[str]) -> list[str]:
    route.set("serve native\n")
    # The fake binary execs its Python in turn, as careerbrew-native does; it prints the pid it runs as.
    route.fake.write_text('#!/bin/sh\necho "$$" "$CAREERBREW_NATIVE_HANDOFF" "$@"\n', encoding="utf-8")
    done = subprocess.run([sys.executable, "-c", _SERVE_CHILD, str(route.routes), str(route.fake), *args], capture_output=True, text=True, check=False, timeout=120)  # noqa: S603
    assert done.returncode == 0, done.stderr
    return done.stdout.splitlines()


def test_serve_execs_the_binary_in_place_so_the_started_pid_is_the_one_that_listens(route):
    """rust-28a3: `server.start_background` records the pid of `careerbrew serve`; a child binary broke US-37/71/72."""
    first, second = _serve_child(route, ["serve", "--port", "8999"])
    assert second == f"{first} 1 serve --port 8999"


def test_a_serve_argv_the_binary_may_refuse_stays_in_python(route):
    """No way back after exec: `--port=N`, help, or extra flags run in Python and never start the binary."""
    for args in (["serve", "--port=8999"], ["serve", "--port", "x"], ["serve", "--port", "1", "--extra"]):
        _pid, line = _serve_child(route, args)
        assert line == "fell back None"  # the binary never ran: it would have printed its pid instead


def test_python_dash_m_careerbrew_cli_runs(home):
    """Review: the route helpers sat after the `__main__` guard, so `python -m careerbrew.cli` hit NameError."""
    done = subprocess.run([sys.executable, "-m", "careerbrew.cli", "--help"], capture_output=True, text=True, env={**os.environ, "CAREERBREW_HOME": str(home)}, check=False, timeout=120)
    assert done.returncode == 0, done.stderr
    assert "NameError" not in done.stderr
