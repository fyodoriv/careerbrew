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

const NOTE_223: &str = "agents: run it on every draft before `draft replace`, with --scores from a fresh-context judge; a PASS is saved for that exact text; after a FAIL revise and use a fresh judge; never send";
const NOTE_BEFORE_223: &str = "agents: run it on every draft before `draft replace`; on exit 1 fix the draft (link the open thread, drop a non-member mention, move it to the owning channel) and judge it again; never send";

/// Intentional difference (#170): `day budget` lives only in Rust, so the
/// recorded Python registry has neither its row nor its help.
const BUDGET: &str = "day.budget";

/// Only the native program has this command (#414).
const SIGN_IN: &str = "jobs.levels-sign-in";

/// The commands that the recorded Python registry does not have.
/// Intentional difference #3160: omit the brief and start rows, help and policy note.
const NEW_COMMANDS: [&str; 15] = [
    "study.next",
    "study.answer",
    "study.stats",
    "day.question.due",
    BUDGET,
    SIGN_IN,
    "work.measure",
    "work.brief",
    "work.start",
    "work.chat",
    "board.add",
    "board.next",
    "work.rank",
    "work.label",
    "work.teacher",
];

fn without_work_measure(mut text: String) -> String {
    let group = text.find("  \"study\": \"usage:").unwrap();
    let end = group + text[group..].find('\n').unwrap() + 1;
    text.replace_range(group..end, "");
    let group = text.find("  \"board\": \"usage:").unwrap();
    let end = group + text[group..].find('\n').unwrap() + 1;
    text.replace_range(group..end, "");
    // #3160 has both a confirmation and an agent note.
    let confirm = text.find("   \"day.question.due\": ").unwrap();
    let end = confirm + text[confirm..].find('\n').unwrap() + 1;
    text.replace_range(confirm..end, "");
    for command in [
        "study.next",
        "study.answer",
        "study.stats",
        "day.question.due",
        "work.measure",
        "work.brief",
        "work.start",
        "work.chat",
        "board.add",
        "board.next",
        "work.label",
        "work.teacher",
    ] {
        let row = text
            .find(&format!("  {{\n   \"name\": \"{command}\","))
            .unwrap();
        let row_end = row + text[row..].find("\n  },\n").unwrap() + "\n  },\n".len();
        text.replace_range(row..row_end, "");
        // The recorded Python registry has neither the help nor the policy note.
        for key in [
            format!("  \"{}\": ", command.replace('.', " ")),
            format!("   \"{command}\": "),
        ] {
            let start = text.find(&key).unwrap();
            let end = start + text[start..].find('\n').unwrap() + 1;
            text.replace_range(start..end, "");
        }
    }
    text
}

fn without_work_rank(mut text: String) -> String {
    let row = text.find("  {\n   \"name\": \"work.rank\",").unwrap();
    let row_end = row + text[row..].find("\n  },\n").unwrap() + "\n  },\n".len();
    text.replace_range(row..row_end, "");
    // The recorded Python registry has neither the help nor the terminal note.
    for key in ["  \"work rank\": ", "   \"work.rank\": "] {
        let start = text.find(key).unwrap();
        let end = start + text[start..].find('\n').unwrap() + 1;
        text.replace_range(start..end, "");
    }
    text
}

fn without_budget(mut text: String) -> String {
    let row = text.find("  {\n   \"name\": \"day.budget\",").unwrap();
    let row_end = row + text[row..].find("\n  },\n").unwrap() + "\n  },\n".len();
    text.replace_range(row..row_end, "");
    let help = text.find("  \"day budget\": ").unwrap();
    let help_end = help + text[help..].find('\n').unwrap() + 1;
    text.replace_range(help..help_end, "");
    text.replace(",loop,budget}", ",loop}")
    .replace(
        r"\n    budget              the monthly AI budget: save what the agent's usage\n                        tool reports, or show it with the month-end projection",
        "",
    )
}

/// The registry without `jobs levels-sign-in`.
fn without_levels_sign_in(mut text: String) -> String {
    let start = text
        .find("  {\n   \"name\": \"jobs.levels-sign-in\",")
        .unwrap();
    let end = start + text[start..].find("\n  },\n").unwrap() + "\n  },\n".len();
    text.replace_range(start..end, "");
    let line = text.find("  \"jobs levels-sign-in\": ").unwrap();
    let next = line + text[line..].find('\n').unwrap() + 1;
    text.replace_range(line..next, "");
    let note = text.find("\"jobs.levels-sign-in\": ").unwrap();
    let from = text[..note].rfind('\n').unwrap() + 1;
    let to = note + text[note..].find('\n').unwrap() + 1;
    text.replace_range(from..to, "");
    text.replace(",levels,levels-sign-in,", ",levels,")
    .replace(
        r"    levels-sign-in      sign in to levels.fyi once, so pay bands need no\n                        token typed by hand; --revoke signs out\n",
        "",
    )
}

/// The recorded count of rows.
fn with_the_old_count(text: String) -> String {
    let rows = serde_json::from_str::<Value>(REGISTRY).unwrap()["meta"]["rows"]
        .as_u64()
        .unwrap();
    text.replacen(
        &format!("\"rows\": {rows},"),
        &format!("\"rows\": {},", rows - NEW_COMMANDS.len() as u64),
        1,
    )
}

/// Intentional differences: the recorded Python registry has no scored draft
/// judge and no `--yes` on a draft save (#223), no `--skip` on `day update`
/// (#1), no `--skill` on `day handoff` (#1205), and none of
/// `common::before_newer_options`. The recorded digests prove that nothing
/// else differs.
fn python_registry() -> &'static str {
    static TEXT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let mut text = common::before_loaded_stamp(&common::before_newer_options_json(REGISTRY))
            .replace(NOTE_223, NOTE_BEFORE_223)
            .replace(
                "; a step left out on purpose takes --skip with the reason",
                "",
            )
            .replace(
                "   \"day.loop\": {\n    \"archived\": \"append\"\n   },\n",
                "",
            );
        // #3170: the native flag precedes the required file, so remove
        // its trailing comma instead of a preceding argument's comma.
        for command in ["sync.export", "sync.import"] {
            let row = text.find(&format!("\"name\": \"{command}\"")).unwrap();
            let start = row
                + text[row..]
                    .find("    {\n     \"name\": \"scores\",")
                    .unwrap();
            let end = start + text[start..].find("\n    },\n").unwrap() + "\n    },\n".len();
            assert!(
                text[start..end].contains("transfer only public lesson scores in either direction")
            );
            text.replace_range(start..end, "");
        }
        for help in [
            "ask now for a leak or after an hour for a broken main branch",
            // #3166: options of an existing command. NEW_COMMANDS counts rows only.
            "with --update-only --json, the command stamp and chat key as STAMP:KEY[:UNIX_SECONDS]",
            "accept this chat's pending restart warning after explicit consent",
            "restore and hold the previous version on request",
            "release the hold and update on request",
            "eight-character code from the group preview",
            "save without a PASS record; works for a person at a terminal only",
            "the judge's 1 to 5 for tag, ask, facts, voice, links, value and duplicate, as name=score,name=score",
            "the judge's new text; needed when a score is under 4",
            "you asked and wait for an answer",
            "focus or background: which projects matter now (none clears)",
            "open sessions only before a meeting whose title has this text (none clears)",
            "how many workdays before the meeting the window opens (default 1)",
            "the session keeps one background watch with a 30 minute heartbeat; the watch pass names it when stuck",
            "pass: the id of a session the app shows as archived (give it more than once); its handoff is saved, then it is ended",
            "add lessons: the skill the lesson is for, like work-day; the push address is checked, not your rights",
            // Intentional difference (#33): crucial documents.
            "doc only: each watch pass checks a crucial document for a change",
            "ISO change time of a crucial remote document, from the agent or a connector",
            "print what to write the update from; sends nothing",
            "skip this step today and say why; pass no --status and no --summary",
            // #2: goals.
            "the goal this project is under (none clears)",
            "a goal of your projects, for its status line",
            "one line: where that goal stands today (empty clears it)",
        ] {
            while let Some(at) = text.find(&format!("\"help\": \"{help}\"")) {
                let start = text[..at].rfind(",\n    {").unwrap();
                let end = at + text[at..].find("\n    }").unwrap() + "\n    }".len();
                text.replace_range(start..end, "");
            }
        }
        for (new, old) in [
            (
                "judge a draft before it is saved: the channel, the mentions and seven scores; exit 1 on a failure",
                "check a draft's channel before it is saved: the owning channel, no duplicate thread, every mention a member; exit 1 on a failure",
            ),
            (
                r"judge a draft before it is saved: the channel, the\n                        mentions and seven scores; exit 1 on a failure\n",
                r"check a draft's channel before it is saved: the owning\n                        channel, no duplicate thread, every mention a member;\n                        exit 1 on a failure\n",
            ),
            (r" [--yes]\n                                [--json]\n                                target", r" [--json]\n                                target"),
            (r"  --yes              save without a PASS record; works for a person at a\n                     terminal only\n", ""),
            (r"--read-back READ_BACK [--yes]\n", r"--read-back READ_BACK\n"),
            (r"  --yes                 save without a PASS record; works for a person at a\n                        terminal only\n", ""),
            (r" [--scores SCORES]\n                              [--rewrite REWRITE]", ""),
            (r"  --scores SCORES       the judge's 1 to 5 for tag, ask, facts, voice, links,\n                        value and duplicate, as name=score,name=score\n  --rewrite REWRITE     the judge's new text; needed when a score is under 4\n", ""),
            (r"\n                              [--skill SKILL]", ""),
            (r"  --skill SKILL    add lessons: the skill the lesson is for, like work-day;\n                   the push address is checked, not your rights\n", ""),
            (r"\n                             [--skip SKIP]", ""),
            (r"  --skip SKIP           skip this step today and say why; pass no --status and\n                        no --summary\n", ""),
        ] {
            text = text.replace(new, old);
        }
        with_the_old_count(without_work_measure(without_levels_sign_in(
            without_budget(without_work_rank(text)),
        )))
    });
    &TEXT
}

/// The catalog before #223 is the reference pair before this change's successor.
const PYTHON_CATALOG: &str =
    include_str!("../../../xtask/tests/fixtures/capture/actions-reference-work-usage-v28.json");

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
const FIX: &str = "cargo xtask gen-registry --from <registry.json>";
#[path = "../../../xtask/src/gen_registry/export.rs"]
mod export;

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
        .env("GEN_EXPORT", export::EXPORT)
        .args(["-P", "-s", "-c"])
        .arg(format!(
            r#"
import argparse, contextlib, io, json, os, sys, types
from pathlib import Path
from careerbrew import actions
gen = types.ModuleType("gen_registry")
exec(os.environ["GEN_EXPORT"], gen.__dict__)
root = Path.home()
gen.REGISTRY = root / "registry.json"
gen.ROUTES = root / "native-routes.txt"
gen.read_routes = lambda text: dict(line.split() for line in text.splitlines() if line and not line.startswith(chr(35)))
def write(argv):
    fresh = gen.export()
    gen.REGISTRY.write_text(gen.render(fresh))
    gen.ROUTES.write_text("".join(f"{{r['name']}} python\n" for r in fresh["rows"] if "route" not in r))
    return 0
gen.main = write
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
        ("registry", json!(python_registry())),
        ("catalog", json!(PYTHON_CATALOG)),
        ("rows", python_committed()["rows"].take()),
    ];
    known.into_iter().find_map(|(name, expected)| {
        if &expected == value {
            Some(
                json!({"fixture":name, "digest":careerbrew_day::sha256_hex(&common::recorded_repair_help(&expected.to_string()))}),
            )
        } else {
            None
        }
    })
}

// Adding a synthetic web action changes the count and appends one row.
// Reuse the tracked registry so its help text is never copied into a record.
fn registry_parts() -> (String, &'static str) {
    let count = python_committed()["rows"].as_array().unwrap().len();
    let end = python_registry().find("\n ],\n \"exclusive\":").unwrap();
    let (rows, rest) = python_registry().split_at(end);
    let before = rows.replacen(
        &format!("\"rows\": {count},"),
        &format!("\"rows\": {},", count + 1),
        1,
    );
    (before, rest)
}

fn pack_registry(text: &str) -> Value {
    if text == python_registry() {
        return pack(json!(text));
    }
    let (before, after) = registry_parts();
    let row = text
        .strip_prefix(&before)
        .and_then(|s| s.strip_suffix(after))
        .expect("the web probe must only append one action");
    let saved = json!({"append":row, "digest":careerbrew_day::sha256_hex(&common::recorded_repair_help(text))});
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
            careerbrew_day::sha256_hex(&common::recorded_repair_help(&text)),
            "stale web registry"
        );
        return json!(text);
    }
    if let Some(v) = saved.get("value") {
        return v.clone();
    }
    let result = match saved["fixture"].as_str().unwrap() {
        "registry" => json!(python_registry()),
        "catalog" => json!(PYTHON_CATALOG),
        "rows" => python_committed()["rows"].take(),
        _ => panic!("unknown fixture"),
    };
    assert_eq!(
        saved["digest"],
        careerbrew_day::sha256_hex(&common::recorded_repair_help(&result.to_string())),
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

fn python_committed() -> Value {
    serde_json::from_str(python_registry()).unwrap()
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
        result[3].as_str() == Some(PYTHON_CATALOG),
        "Python catalog drift"
    );
    let expected = python_committed();
    let recorded = expected["rows"].as_array().unwrap().len();
    assert_eq!(expected["meta"]["rows"], recorded);
    assert_eq!(
        recorded + NEW_COMMANDS.len(),
        registry.rows.len(),
        "only {NEW_COMMANDS:?} are added"
    );
    for (i, label) in ["catalog", "parser", "missing registry"].iter().enumerate() {
        let actual = result[i].as_array().unwrap();
        assert_eq!(actual.len(), recorded, "{label}");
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
    let recorded_table: Vec<_> = table
        .iter()
        .filter(|(name, _)| !NEW_COMMANDS.contains(&name.as_str()))
        .collect();
    assert_eq!(result[0], json!(recorded_table));
    let recorded: Value = serde_json::from_str(&common::recorded_repair_help(
        &python_committed()["notes"].to_string(),
    ))
    .unwrap();
    assert_eq!(result[1], recorded);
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
