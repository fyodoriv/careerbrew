"""The generated action registry (rust-03): one file that the CLI, the web app, and the native pilot read.

scripts/gen-registry.py writes crates/cbcli/registry/registry.json and config/native-routes.txt from
the CLI parser. These tests give the "0 registry discrepancies" number: the committed files equal a
fresh export, the rows equal the parser walk and the frozen capture reference byte for byte, and
every action has its help text and a route line.
"""

import argparse
import importlib.util
import json
import re
import sys
from pathlib import Path
from urllib.parse import urlsplit

import pytest

from careerbrew import actions

ROOT = Path(__file__).resolve().parents[2]
FIX = "fix: uv run python scripts/gen-registry.py"


def _gen():
    spec = importlib.util.spec_from_file_location("gen_registry", ROOT / "scripts" / "gen-registry.py")
    assert spec and spec.loader
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def _committed() -> dict:
    return json.loads(actions.REGISTRY.read_text(encoding="utf-8"))


def _reference() -> Path:
    """The actions reference the Rust capture tests point at (REFERENCE in capture_actions.rs)."""
    src = (ROOT / "xtask" / "src" / "capture_actions.rs").read_text(encoding="utf-8")
    m = re.search(r'const REFERENCE: &str =\s*include_str!\("([^"]+)"\)', src)
    assert m, "capture_actions.rs names its REFERENCE"
    name = Path(m.group(1)).name
    return ROOT / "xtask" / "tests" / "fixtures" / "capture" / name


def test_the_committed_registry_and_routes_equal_a_fresh_export():
    gen = _gen()
    registry = actions.REGISTRY.read_text(encoding="utf-8")
    routes = gen.ROUTES.read_text(encoding="utf-8")
    found = gen.stale(registry, routes)
    assert not found, f"the action registry differs from the CLI parser at: {', '.join(found[:20])}\n{FIX}"
    assert registry == gen.render(gen.export()), FIX


def test_the_registry_rows_equal_the_parser_walk():
    walked = json.loads(json.dumps(actions.registry_rows()))
    rows = actions.catalog()
    assert [r["name"] for r in rows] == [r["name"] for r in walked], FIX
    differ = [a["name"] for a, b in zip(rows, walked, strict=True) if a != b]
    assert not differ, f"{len(differ)} registry discrepancies: {differ[:10]}\n{FIX}"
    assert len(rows) == _committed()["meta"]["rows"]


def test_the_rows_print_byte_equal_to_the_frozen_actions_reference():
    reference = _reference()
    assert reference.is_file(), reference
    assert json.dumps(actions.catalog(), indent=1) + "\n" == reference.read_text(encoding="utf-8"), (
        f"`careerbrew actions --json` moved from {reference.name}: a catalog change needs a successor reference pair (AGENTS.md Gotchas, 2026-11-15)"
    )


def test_every_action_has_its_help_and_a_route_line():
    gen = _gen()
    reg = _committed()
    routes = gen.read_routes(gen.ROUTES.read_text(encoding="utf-8"))
    names = [r["name"] for r in reg["rows"] if "route" not in r]
    assert list(routes) == names, "one route line per action, in registry order"
    assert set(routes.values()) <= set(gen.ROUTE_VALUES)
    for name in names:
        assert name.replace(".", " ") in reg["help"], f"{name}: no help text in the registry"
    assert "" in reg["help"] and reg["help"][""].startswith("usage: careerbrew"), "the root help is stored"
    assert reg["notes"]["terminal_only"] == actions.TERMINAL_ONLY
    assert reg["notes"]["confirm"] == actions.CONFIRM
    assert set(reg["notes"]["yes_from_confirm"]) == actions.YES_FROM_CONFIRM
    assert reg["notes"]["agent_notes"] == actions.AGENT_NOTES


def _left_native(routes_text: str, kept_text: str) -> set[str]:
    """Kept native names whose route is no longer native (retirement needs evidence)."""
    routes = _gen().read_routes(routes_text)
    native = {name for name, route in routes.items() if route == "native"}
    return set(kept_text.splitlines()) - native


def test_no_native_route_leaves_without_retirement_evidence():
    gen = _gen()
    kept = (ROOT / "tests/fixtures/frozen-native-routes.txt").read_text(encoding="utf-8")
    left = _left_native(gen.ROUTES.read_text(encoding="utf-8"), kept)
    assert not left, f"{sorted(left)} left the native set: remove a name from the fixture only with retirement evidence (docs/rust-migration.md, Ports resumed)"


def test_a_new_native_route_passes_and_a_dropped_one_fails():
    header = _gen().ROUTES_HEADER
    kept = "actions\ninit\n"
    assert _left_native(header + "actions native\ninit native\nnew.port native\n", kept) == set(), "a port adds a native route"
    assert _left_native(header + "actions native\ninit python\n", kept) == {"init"}, "a route moved back to Python"
    assert _left_native(header + "actions native\n", kept) == {"init"}, "a route removed from the file"


def test_the_help_was_rendered_by_the_pinned_python_at_80_columns():
    meta = _committed()["meta"]
    pinned = (ROOT / ".python-version").read_text(encoding="utf-8").strip()
    assert meta["columns"] == 80
    assert meta["python"] == ".".join(pinned.split(".")[:2]), "regenerate with the pinned Python"
    assert meta["python"] == f"{sys.version_info.major}.{sys.version_info.minor}", "argparse help changes between Python minor versions: run the tests on the pinned Python"


def test_the_help_width_ignores_the_terminal(monkeypatch):
    gen = _gen()
    monkeypatch.setenv("COLUMNS", "200")
    assert gen.export()["help"] == _committed()["help"], "the export pins COLUMNS=80 whatever the terminal is"
    import os

    assert os.environ["COLUMNS"] == "200", "the export restores the caller's COLUMNS"


def test_a_stale_registry_names_what_differs_and_the_fix(tmp_path, monkeypatch, capsys):
    gen = _gen()
    reg = _committed()
    reg["rows"][0]["help"] = "changed by hand"
    del reg["help"]["config set"]
    bad = tmp_path / "registry.json"
    bad.write_text(gen.render(reg), encoding="utf-8")
    monkeypatch.setattr(gen, "REGISTRY", bad)
    monkeypatch.setattr(gen, "ROOT", tmp_path)
    monkeypatch.setattr(gen, "ROUTES", tmp_path / "native-routes.txt")
    (tmp_path / "native-routes.txt").write_text(gen.ROUTES_HEADER + "init native\n", encoding="utf-8")
    assert gen.main(["--check"]) == 1
    err = capsys.readouterr().err
    assert f"rows.{reg['rows'][0]['name']}" in err and "help['config set']" in err and "native-routes.txt" in err
    assert FIX.removeprefix("fix: ") in err


def test_a_regeneration_keeps_a_native_route(tmp_path, monkeypatch):
    gen = _gen()
    monkeypatch.setattr(gen, "REGISTRY", tmp_path / "registry.json")
    monkeypatch.setattr(gen, "ROUTES", tmp_path / "native-routes.txt")
    (tmp_path / "native-routes.txt").write_text(gen.ROUTES_HEADER + "actions native\ngone.away native\n", encoding="utf-8")
    assert gen.main([]) == 0
    routes = gen.read_routes((tmp_path / "native-routes.txt").read_text(encoding="utf-8"))
    assert routes["actions"] == "native" and routes["init"] == "python"
    assert "gone.away" not in routes, "a removed action loses its line"
    assert (tmp_path / "registry.json").read_text(encoding="utf-8") == actions.REGISTRY.read_text(encoding="utf-8")


def test_a_missing_registry_walks_the_parser(tmp_path, monkeypatch):
    # A copy of src/ alone (the Rust capture tests make one) has no registry file.
    monkeypatch.setattr(actions, "REGISTRY", tmp_path / "missing.json")
    assert actions.catalog() == actions.registry_rows()


def test_web_only_action_is_generated_discovered_and_run_without_a_cli_verb(home, tmp_path, monkeypatch, capsys):
    from careerbrew import cli, machine, server

    calls = []

    def handle(args):
        calls.append(args.count)
        print(f"count={args.count}")
        return 0

    name = "jobs.synthetic-count"
    parser = argparse.ArgumentParser(description="Report a synthetic count")
    parser.add_argument("--count", type=int, required=True)
    monkeypatch.setitem(actions.WEB_ACTIONS, name, actions.WebAction(parser, handle, confirm="runs the synthetic handler"))

    gen = _gen()
    registry = tmp_path / "registry.json"
    routes = tmp_path / "routes.txt"
    monkeypatch.setattr(gen, "REGISTRY", registry)
    monkeypatch.setattr(gen, "ROUTES", routes)
    monkeypatch.setattr(actions, "REGISTRY", registry)
    assert gen.main([]) == 0
    capsys.readouterr()
    assert name not in gen.read_routes(routes.read_text())
    assert name.replace(".", " ") not in json.loads(registry.read_text())["help"]
    assert name not in {r["name"] for r in actions.catalog_from_parser()}

    assert cli.main(["actions", name, "--json"]) == 0
    (row,) = json.loads(capsys.readouterr().out)
    assert row in server.view(urlsplit("/api/actions"))["actions"]
    route = row["route"]
    assert row["command"] == f"POST {route}"
    assert row["args"][0]["name"] == "count"
    assert row["args"][0]["required"]
    assert row["args"][0]["kind"] == "int"

    monkeypatch.setattr(cli, "build_parser", lambda: pytest.fail("web dispatch built the CLI parser"))
    for body, error in [
        ({"values": {"count": "1"}}, "confirm"),
        ({"values": {"count": "1"}, "confirm": "false"}, "confirm"),
        ({"confirm": True}, "required"),
        ({"values": {"other": 2}, "confirm": True}, "unknown field"),
        ({"values": {"count": "many"}, "confirm": True}, "whole number"),
        ({"values": {"count": {}}, "confirm": True}, "scalar values"),
    ]:
        with pytest.raises(server.ApiError, match=error):
            server.post(route, body)
    assert not calls
    body = {"values": {"count": 0}, "confirm": True}
    result = server.post(route, body)
    assert result == {"action": name, "argv": ["POST", route], "exit": 0, "output": "count=0\n"}
    assert calls == [0]
    monkeypatch.setattr(machine, "role", lambda: "corporate")
    with pytest.raises(server.ApiError, match="personal-only"):
        server.post(route, body)
    assert calls == [0]


def test_web_only_declaration_cannot_replace_a_cli_action(monkeypatch):
    monkeypatch.setitem(actions.WEB_ACTIONS, "actions", actions.WebAction(argparse.ArgumentParser(), lambda args: 0))
    with pytest.raises(ValueError, match="duplicate web action name: actions"):
        actions.registry_rows()
