//! rust-26 registry contracts. Record the pinned generator, parser and web API.
//! Replay the results against the current compiled registry and catalog.
mod common;
// Registry probes drive the generator directly instead of the CLI.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
mod catalog {
    include!("../../../xtask/tests/fixtures/capture/catalog.rs");
}

use careerbrew_cli::{
    registry::{Registry, REGISTRY},
    render::json_listing,
};
use common::{base, repo, routes, Home, Setup};
use oracle::prepare_setup;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::process::{Command, Output};

const KEPT: &str = include_str!("../../../tests/fixtures/frozen-native-routes.txt");
const FIX: &str = "uv run python scripts/gen-registry.py";

// Each probe gets a new process. All generator writes go to its test home.
fn home() -> Home {
    prepare_setup(&Setup {
        id: "registry",
        cli: &[],
        files: &[],
    })
}

fn live_probe(home: &Home, code: &str, args: &[&str]) -> Output {
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    base(&mut cmd, home);
    cmd.env("COLUMNS", "200")
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NATIVE", "off")
        .args(["-P", "-s", "-c"])
        .arg(format!(
            r#"
import argparse, contextlib, importlib.util, io, json, os, sys
from pathlib import Path
from careerbrew import actions
spec = importlib.util.spec_from_file_location("gen_registry", "scripts/gen-registry.py")
gen = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gen)
root = Path.home()
gen.ROOT = root
gen.REGISTRY = root / "registry.json"
gen.ROUTES = root / "native-routes.txt"
{code}
"#
        ))
        .args(args)
        .output()
        .unwrap()
}

// The existing registry and catalog are already frozen fixtures. Refer to
// them by content so replay detects drift without copying them per probe.
fn reference(value: &Value) -> Option<Value> {
    let known = [
        ("registry", json!(REGISTRY)),
        ("catalog", json!(catalog::ACTIONS)),
        ("rows", committed()["rows"].take()),
    ];
    known.into_iter().find_map(|(name, expected)| {
        if &expected == value {
            Some(
                json!({"fixture":name, "digest":careerbrew_day::sha256_hex(&expected.to_string())}),
            )
        } else {
            None
        }
    })
}

// Adding a synthetic web action changes the count and appends one row.
// Reuse the tracked registry so its help text is never copied into a record.
fn registry_parts() -> (String, &'static str) {
    let count = committed()["rows"].as_array().unwrap().len();
    let end = REGISTRY.find("\n ],\n \"exclusive\":").unwrap();
    let (rows, rest) = REGISTRY.split_at(end);
    let before = rows.replacen(
        &format!("\"rows\": {count},"),
        &format!("\"rows\": {},", count + 1),
        1,
    );
    (before, rest)
}

fn pack_registry(text: &str) -> Value {
    if text == REGISTRY {
        return pack(json!(text));
    }
    let (before, after) = registry_parts();
    let row = text
        .strip_prefix(&before)
        .and_then(|s| s.strip_suffix(after))
        .expect("the web probe must only append one action");
    let saved = json!({"append":row, "digest":careerbrew_day::sha256_hex(text)});
    assert_eq!(unpack(&saved).as_str().unwrap(), text);
    saved
}

#[test]
#[should_panic(expected = "stale web registry")]
fn changed_registry_row_fails_replay() {
    let (before, after) = registry_parts();
    let mut saved = pack_registry(&format!("{before}, {{}}{after}"));
    saved["append"] = json!(", null");
    unpack(&saved);
}

fn pack(value: Value) -> Value {
    reference(&value).unwrap_or_else(|| json!({"value":value}))
}

fn unpack(saved: &Value) -> Value {
    if let Some(row) = saved["append"].as_str() {
        let (before, after) = registry_parts();
        let text = format!("{before}{row}{after}");
        assert_eq!(
            saved["digest"],
            careerbrew_day::sha256_hex(&text),
            "stale web registry"
        );
        return json!(text);
    }
    if let Some(v) = saved.get("value") {
        return v.clone();
    }
    let result = match saved["fixture"].as_str().unwrap() {
        "registry" => json!(REGISTRY),
        "catalog" => json!(catalog::ACTIONS),
        "rows" => committed()["rows"].take(),
        _ => panic!("unknown fixture"),
    };
    assert_eq!(
        saved["digest"],
        careerbrew_day::sha256_hex(&result.to_string()),
        "stale registry fixture"
    );
    result
}

fn probe(home: &Home, code: &str, args: &[&str]) -> Output {
    use std::os::unix::process::ExitStatusExt;
    let inputs = json!([careerbrew_day::sha256_hex(code), args]);
    let key = oracle::next_case();
    let files = ["registry.json", "native-routes.txt"];
    // Bind even the deliberately stale registry to the probe.
    let before = files.map(|file| fs::read_to_string(home.home.join(file)).ok());
    let saved = oracle::answer(
        &key,
        json!([oracle::start(home, args), inputs, before]),
        || {
            let out = live_probe(home, code, args);
            let encode = |bytes: Vec<u8>| {
                String::from_utf8(bytes)
                    .unwrap()
                    .replace(home.home.to_str().unwrap(), "<home>")
                    .replace(repo().to_str().unwrap(), "<repo>")
            };
            let stdout = encode(out.stdout);
            let mut outputs = json!({});
            for (file, old) in files.into_iter().zip(before) {
                let changed = fs::read_to_string(home.home.join(file)).ok();
                if changed != old {
                    outputs[file] = changed
                        .map(|text| {
                            if file == "registry.json" {
                                pack_registry(&text)
                            } else {
                                pack(json!(text))
                            }
                        })
                        .unwrap_or(Value::Null);
                }
            }
            let stdout = if let Ok(Value::Array(values)) = serde_json::from_str::<Value>(&stdout) {
                json!({"items":values.into_iter().map(pack).collect::<Vec<_>>()})
            } else {
                json!({"text":stdout})
            };
            json!({"inputs":inputs,"code":out.status.code().unwrap(),"stdout":stdout,"stderr":encode(out.stderr),"files":outputs})
        },
    );
    assert_eq!(saved["inputs"], inputs, "stale generator probe");
    for file in files {
        if let Some(value) = saved["files"].get(file) {
            let path = home.home.join(file);
            if value.is_null() {
                fs::remove_file(path).unwrap();
            } else {
                fs::write(path, unpack(value).as_str().unwrap()).unwrap();
            }
        }
    }
    let stdout = if let Some(items) = saved["stdout"]["items"].as_array() {
        serde_json::to_vec(&items.iter().map(unpack).collect::<Vec<_>>()).unwrap()
    } else {
        saved["stdout"]["text"]
            .as_str()
            .unwrap()
            .as_bytes()
            .to_vec()
    };
    Output {
        status: std::process::ExitStatus::from_raw((saved["code"].as_i64().unwrap() as i32) << 8),
        stdout,
        stderr: saved["stderr"].as_str().unwrap().as_bytes().to_vec(),
    }
}

fn observe(home: &Home, code: &str, args: &[&str]) -> Value {
    let out = probe(home, code, args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn committed() -> Value {
    serde_json::from_str(REGISTRY).unwrap()
}

#[test]
fn exclusive_group_members_require_one_long_flag() {
    let result = observe(
        &home(),
        r#"
rejected = []
for flags in [("-a",), ("--all", "-a"), ("--all", "--everything")]:
    group = argparse.ArgumentParser().add_mutually_exclusive_group()
    try:
        gen._group_flag(group.add_argument(*flags, action="store_true"))
    except ValueError as e:
        assert "exactly one long option" in str(e)
        rejected.append(flags)
print(json.dumps(len(rejected)))
"#,
        &[],
    );
    assert_eq!(result, 3);
}

#[test]
fn fresh_export_matches_every_byte_and_restores_the_terminal_width() {
    let h = home();
    fs::write(h.home.join("registry.json"), REGISTRY).unwrap();
    fs::copy(
        repo().join("config/native-routes.txt"),
        h.home.join("native-routes.txt"),
    )
    .unwrap();
    let result = observe(
        &h,
        r#"
fresh = gen.export()
print(json.dumps([gen.render(fresh), os.environ["COLUMNS"],
    gen.stale(gen.REGISTRY.read_text(), gen.ROUTES.read_text()),
    "%d.%d" % sys.version_info[:2]]))
"#,
        &[],
    );
    assert!(result[0].as_str() == Some(REGISTRY), "{FIX}");
    assert_eq!(result[1], "200");
    assert_eq!(result[2], json!([]), "{FIX}");
    let meta = &committed()["meta"];
    let pinned = include_str!("../../../.python-version")
        .trim()
        .split('.')
        .take(2)
        .collect::<Vec<_>>()
        .join(".");
    assert_eq!(meta["columns"], 80);
    assert_eq!(meta["python"], pinned);
    assert_eq!(meta["python"], result[3]);
}

#[test]
fn live_parser_catalog_and_compiled_rows_match_the_current_frozen_pair() {
    let result = observe(
        &home(),
        r#"
catalog = actions.catalog()
walk = actions.registry_rows()
actions.REGISTRY = gen.REGISTRY
fallback = actions.catalog()
print(json.dumps([catalog, walk, fallback, json.dumps(catalog, indent=1) + "\n", fallback == walk]))
"#,
        &[],
    );
    let registry = Registry::load().unwrap();
    assert_eq!(
        result[4], true,
        "missing registry must return the parser rows directly"
    );
    let rows = json_listing(&registry.rows.iter().collect::<Vec<_>>());
    assert!(rows == catalog::ACTIONS, "native catalog drift");
    assert!(
        result[3].as_str() == Some(catalog::ACTIONS),
        "Python catalog drift"
    );
    let expected = committed();
    assert_eq!(expected["meta"]["rows"], registry.rows.len());
    for (i, label) in ["catalog", "parser", "missing registry"].iter().enumerate() {
        let actual = result[i].as_array().unwrap();
        assert_eq!(actual.len(), registry.rows.len(), "{label}");
        for (row, seen) in expected["rows"].as_array().unwrap().iter().zip(actual) {
            assert_eq!(seen, row, "{label} disagrees for {}. {FIX}", row["name"]);
        }
    }
}

#[test]
fn every_command_has_help_a_route_and_the_live_policy_notes() {
    let registry = Registry::load().unwrap();
    let names: Vec<_> = registry
        .rows
        .iter()
        .filter(|r| r.get("route").is_none())
        .map(|r| r.get("name").unwrap().as_str().unwrap())
        .collect();
    let table = routes();
    assert_eq!(
        table.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        names
    );
    assert!(registry.help("").unwrap().starts_with("usage: careerbrew"));
    for (name, route) in &table {
        assert!(matches!(route.as_str(), "native" | "python"));
        assert!(registry.help(&name.replace('.', " ")).is_some(), "{name}");
    }
    let result = observe(
        &home(),
        r#"
print(json.dumps([list(gen.read_routes(Path("config/native-routes.txt").read_text()).items()),
    {"terminal_only": actions.TERMINAL_ONLY, "confirm": actions.CONFIRM,
     "yes_from_confirm": sorted(actions.YES_FROM_CONFIRM), "agent_notes": actions.AGENT_NOTES}]))
"#,
        &[],
    );
    assert_eq!(result[0], json!(table));
    assert_eq!(result[1], committed()["notes"]);
}

fn retired<'a>(kept: &'a str, table: &[(String, String)]) -> BTreeSet<&'a str> {
    let native: BTreeSet<_> = table
        .iter()
        .filter(|(_, route)| route == "native")
        .map(|(name, _)| name.as_str())
        .collect();
    kept.lines().filter(|name| !native.contains(name)).collect()
}

#[test]
fn adding_a_route_is_safe_but_retirement_requires_evidence() {
    let lost = retired(KEPT, &routes());
    assert!(
        lost.is_empty(),
        "native routes retired without evidence: {lost:?}"
    );
    let kept = "actions\ninit\n";
    let mut rows = vec![
        ("actions".into(), "native".into()),
        ("init".into(), "native".into()),
        ("new.port".into(), "native".into()),
    ];
    assert!(retired(kept, &rows).is_empty());
    rows[1].1 = "python".into();
    assert_eq!(retired(kept, &rows), BTreeSet::from(["init"]));
    rows.remove(1);
    assert_eq!(retired(kept, &rows), BTreeSet::from(["init"]));
}

#[test]
fn stale_check_reports_the_row_page_route_file_and_repair() {
    let h = home();
    let mut registry = committed();
    registry["rows"][0]["help"] = json!("changed by hand");
    registry["help"]
        .as_object_mut()
        .unwrap()
        .remove("config set")
        .unwrap();
    fs::write(h.home.join("registry.json"), registry.to_string()).unwrap();
    fs::write(h.home.join("native-routes.txt"), "init native\n").unwrap();
    let out = probe(&h, "sys.exit(gen.main(['--check']))", &[]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    let row = format!("rows.{}", registry["rows"][0]["name"].as_str().unwrap());
    for needle in [row.as_str(), "help['config set']", "native-routes.txt", FIX] {
        assert!(err.contains(needle), "missing {needle} in {err}");
    }
}

#[test]
fn regeneration_preserves_native_routes_and_defaults_new_ones_to_python() {
    let h = home();
    let path = h.home.join("native-routes.txt");
    fs::write(&path, "actions native\ngone.away native\n").unwrap();
    let out = probe(&h, "sys.exit(gen.main([]))", &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = fs::read_to_string(path).unwrap();
    assert!(text.lines().any(|line| line == "actions native"));
    assert!(text.lines().any(|line| line == "init python"));
    assert!(!text.contains("gone.away"));
    assert!(fs::read_to_string(h.home.join("registry.json")).unwrap() == REGISTRY);
}

#[test]
fn web_only_declarations_cannot_replace_cli_actions() {
    let error = observe(
        &home(),
        r#"
actions.WEB_ACTIONS["actions"] = actions.WebAction(argparse.ArgumentParser(), lambda args: 0)
try:
    actions.registry_rows()
except ValueError as exc:
    print(json.dumps(str(exc)))
"#,
        &[],
    );
    assert!(error
        .as_str()
        .unwrap()
        .contains("duplicate web action name: actions"));
}

#[test]
fn web_only_action_is_discoverable_but_dispatches_only_on_a_valid_confirmation() {
    let name = "jobs.synthetic-count";
    let invalid = [
        (json!({"values":{"count":"1"}}), "confirm"),
        (json!({"values":{"count":"1"},"confirm":"false"}), "confirm"),
        (json!({"confirm":true}), "required"),
        (
            json!({"values":{"other":2},"confirm":true}),
            "unknown field",
        ),
        (
            json!({"values":{"count":"many"},"confirm":true}),
            "whole number",
        ),
        (
            json!({"values":{"count":{}},"confirm":true}),
            "scalar values",
        ),
    ];
    let valid = json!({"values":{"count":0},"confirm":true});
    let mut requests: Vec<_> = invalid.iter().map(|(body, _)| ("personal", body)).collect();
    requests.extend([("personal", &valid), ("corporate", &valid)]);
    let h = home();
    let result = observe(
        &h,
        r#"
from urllib.parse import urlsplit
from careerbrew import cli, machine, server
from unittest.mock import patch
name, requests = sys.argv[1], json.loads(sys.argv[2])
calls = []
def handle(args):
    calls.append(args.count)
    print(f"count={args.count}")
    return 0
parser = argparse.ArgumentParser(description="Report a synthetic count")
parser.add_argument("--count", type=int, required=True)
actions.WEB_ACTIONS[name] = actions.WebAction(parser, handle, confirm="runs the synthetic handler")
actions.REGISTRY = gen.REGISTRY
with contextlib.redirect_stdout(io.StringIO()):
    generated = gen.main([])
with contextlib.redirect_stdout(io.StringIO()) as output:
    status = cli.main(["actions", name, "--json"])
rows = json.loads(output.getvalue())
web = server.view(urlsplit("/api/actions"))["actions"]
cli_names = [r["name"] for r in actions.catalog_from_parser()]
responses = []
with patch.object(cli, "build_parser", side_effect=RuntimeError("unexpected CLI parser")) as build:
    for role, body in requests:
        with patch.object(machine, "role", return_value=role):
            try:
                response = server.post(rows[0]["route"], body)
            except server.ApiError as exc:
                response = str(exc)
            responses.append([response, list(calls)])
print(json.dumps(dict(generated=generated, status=status, rows=rows, web=[item for item in web if item["name"] == name],
    names=cli_names, responses=responses, builds=build.call_count)))
"#,
        &[name, &json!(requests).to_string()],
    );
    assert_eq!(result["generated"], 0);
    assert_eq!(result["status"], 0);
    assert_eq!(result["builds"], 0);
    let routes = fs::read_to_string(h.home.join("native-routes.txt")).unwrap();
    assert!(!routes
        .lines()
        .any(|line| line.split_whitespace().next() == Some(name)));
    let registry: Value =
        serde_json::from_slice(&fs::read(h.home.join("registry.json")).unwrap()).unwrap();
    assert!(registry["help"].get(name.replace('.', " ")).is_none());
    assert!(!result["names"].as_array().unwrap().contains(&json!(name)));
    let [row] = result["rows"].as_array().unwrap().as_slice() else {
        panic!("expected one action")
    };
    assert!(result["web"].as_array().unwrap().contains(row));
    let route = format!("/api/actions/{name}");
    assert_eq!(row["route"], route);
    assert_eq!(row["command"], format!("POST {route}"));
    let field = &row["args"][0];
    assert_eq!(field["name"], "count");
    assert_eq!(field["required"], true);
    assert_eq!(field["kind"], "int");
    let responses = &result["responses"];
    for (i, (_, error)) in invalid.iter().enumerate() {
        assert!(responses[i][0].as_str().unwrap().contains(error));
        assert_eq!(responses[i][1], json!([]));
    }
    assert_eq!(
        responses[invalid.len()],
        json!([{"action":name, "argv":["POST",route],"exit":0,"output":"count=0\n"},[0]])
    );
    let denied = &responses[invalid.len() + 1];
    assert!(denied[0].as_str().unwrap().contains("personal-only"));
    assert_eq!(denied[1], json!([0]));
}

#[test]
fn work_indie_guidance_names_the_shared_command() {
    let check = |text: &str| {
        assert!(text.contains("/work"));
        assert!(!text.contains("/indie"));
    };
    let registry = Registry::load().unwrap();
    check(registry.help("").unwrap());
    for (name, field) in [
        ("day.sessions-page", "terminal_only"),
        ("indie.decide", "agent_note"),
    ] {
        let row = registry
            .rows
            .iter()
            .find(|row| row.get("name").and_then(|v| v.as_str()) == Some(name))
            .unwrap();
        check(row.get(field).unwrap().as_str().unwrap());
    }
    let result = careerbrew_purevec::run(
        "settings",
        &json!({"vectors":[{"id":"defaults","op":"effective","input":{}}]}),
    )
    .unwrap();
    let defaults = result["results"][0]["output"]["ok"].as_array().unwrap();
    fn field<'a>(row: &'a Value, name: &str) -> &'a str {
        let pair = row["v"]
            .as_array()
            .unwrap()
            .iter()
            .find(|pair| pair[0]["v"] == name)
            .unwrap();
        pair[1]["v"].as_str().unwrap()
    }
    for name in ["indie_session_model", "indie_session_effort"] {
        let row = defaults
            .iter()
            .find(|row| field(row, "key") == name)
            .unwrap();
        check(field(row, "help"));
    }
}
