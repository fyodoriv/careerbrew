//! The cases of `tests/unit/test_action_parity.py` on the native web run. Every
//! action goes to the native program, with a stored web token for the owner.
//! Expected values are the Python test's own constants. One test holds the
//! cases because they share the process variables.
//!
//! Three Python checks read Python internals and have no native form: how many
//! argument parsers a web run builds, the `argparse` class behind a repeatable
//! option, and the traceback of an exception that a test injects.
mod port_home;

use careerbrew_web::{actions_run, json::dumps};
use port_home::Home;
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, os::unix::fs::PermissionsExt, path::Path};

const NOW: &str = "2026-10-16T10:00:00+00:00";
const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const REGISTRY: &str = include_str!("../registry/registry.json");

fn rows() -> Vec<Value> {
    let registry: Value = serde_json::from_str(REGISTRY).unwrap();
    registry["rows"].as_array().unwrap().clone()
}

fn name(row: &Value) -> &str {
    row["name"].as_str().unwrap()
}

/// A home with a stored web token, so an owner action has its proof.
fn owner(files: &[(&str, &str)]) -> Home {
    // The owner proof reads the real clock too, so the token must not expire.
    let created = "2099-01-01T00:00:00+00:00";
    let token = json!({"token": "synthetic-token-0000000000", "created": created}).to_string();
    let mut all = vec![("day/web-token.json", token.as_str())];
    all.extend_from_slice(files);
    let home = Home::new(&all);
    drop(home.front(NOW));
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/http");
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", fixtures);
    std::env::set_var("CAREERBREW_NOTIFY", "off");
    std::env::set_var("CAREERBREW_LLM", "off");
    std::env::set_var("CAREERBREW_MODEL_SERVERS", "");
    std::env::set_var("CAREERBREW_EVENTS", "on");
    std::env::set_var("CAREERBREW_COMMANDS_DIR", home.base.join("commands"));
    home
}

/// The web run of one action: its answer, or the refusal. `None` needs Python.
fn post(action: &str, values: Value, confirm: bool) -> Option<Result<Value, (u16, String)>> {
    let body = json!({"values": values, "confirm": confirm});
    actions_run::post(&format!("/api/actions/{action}"), &body)
        .map(|answer| answer.map(|j| serde_json::from_str(&dumps(&j)).unwrap()))
}

fn ran(action: &str, values: Value, confirm: bool) -> (i64, String, Value) {
    let answer = post(action, values, confirm)
        .unwrap_or_else(|| panic!("{action} needs Python"))
        .unwrap_or_else(|refusal| panic!("{action}: {refusal:?}"));
    (
        answer["exit"].as_i64().unwrap(),
        answer["output"].as_str().unwrap().to_owned(),
        answer["argv"].clone(),
    )
}

#[track_caller]
fn refused(action: &str, values: Value, confirm: bool, part: &str) {
    match post(action, values, confirm) {
        Some(Err((400, message))) => assert!(message.contains(part), "{action}: {message}"),
        other => panic!("{action}: {other:?}"),
    }
}

/// Put a shell program in the place of the native one for the web run.
fn stand_in(home: &Home, script: &str) {
    let path = home.base.join("stand-in");
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    std::env::set_var("CAREERBREW_NATIVE_BIN", path);
}

/// A stand-in that only records the words it was started with.
fn recorder(home: &Home) {
    stand_in(
        home,
        "cat >/dev/null\nprintf '%s\\n' \"$*\" >> \"$HOME/argv\"",
    );
}

fn recorded(home: &Home) -> String {
    fs::read_to_string(home.base.join("argv")).unwrap_or_default()
}

fn the_catalog_is_one_for_the_cli_and_the_web_app() {
    let all = rows();
    let names: BTreeSet<&str> = all.iter().map(name).collect();
    assert!(names.len() >= 110);
    for row in &all {
        assert!(
            row["ui"] == true || row["terminal_only"].is_string(),
            "{row}"
        );
    }
    let home = owner(&[]);
    let listed: Value = serde_json::from_str(&home.ok(NOW, &["actions", "--json"])).unwrap();
    let cli: BTreeSet<&str> = listed.as_array().unwrap().iter().map(name).collect();
    assert_eq!(cli, names);
    let (status, body) = home.get(NOW, "/api/actions").expect("served natively");
    assert_eq!(status, 200);
    let web: BTreeSet<&str> = body["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(name)
        .collect();
    assert_eq!(web, names);
    let actions = body["actions"].as_array().unwrap();
    let show = actions.iter().find(|r| name(r) == "config.show").unwrap();
    assert_eq!(
        show["help"],
        "every setting, its value, and where it comes from"
    );
    assert_eq!(ran("config.show", json!({}), false).0, 0);
    let command = include_str!("../../../commands/careerbrew.md");
    assert!(command.contains("careerbrew actions"));

    // The short list for agents leaves out only web copies.
    let short: Value =
        serde_json::from_str(&home.ok(NOW, &["actions", "@agent", "--json"])).unwrap();
    let short = short.as_array().unwrap();
    let kept: BTreeSet<&str> = short.iter().map(name).collect();
    let listed = listed.as_array().unwrap();
    let omitted: Vec<&Value> = listed.iter().filter(|r| !kept.contains(name(r))).collect();
    assert_eq!(omitted.len(), 20);
    assert!(omitted
        .iter()
        .all(|r| r["ui"] == true && !r["terminal_only"].is_string()));
    let same: Vec<&Value> = listed.iter().filter(|r| kept.contains(name(r))).collect();
    assert_eq!(short.iter().collect::<Vec<_>>(), same);
    for word in [
        "backup.verify",
        "backup.restore",
        "sync.export",
        "sync.import",
        "plugin.verify",
        "data.status",
        "notify.check",
    ] {
        assert!(kept.contains(word), "{word}");
    }
    let one: Value =
        serde_json::from_str(&home.ok(NOW, &["actions", "config.show", "--json"])).unwrap();
    let show: Vec<&Value> = omitted
        .iter()
        .filter(|r| name(r) == "config.show")
        .copied()
        .collect();
    assert_eq!(one.as_array().unwrap().iter().collect::<Vec<_>>(), show);
}

fn confirmation_guards_the_hard_actions() {
    let all = rows();
    let registry: Value = serde_json::from_str(REGISTRY).unwrap();
    let flagged: BTreeSet<&str> = registry["notes"]["yes_from_confirm"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let with_yes: BTreeSet<&str> = all
        .iter()
        .filter(|row| {
            row["confirm"].is_string()
                && row["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a["name"] == "yes" && a["flag"] == "--yes" && a["kind"] == "flag")
        })
        .map(name)
        .collect();
    assert_eq!(with_yes.len(), 14);
    assert_eq!(with_yes, flagged);
    for action in ["indie.bet", "indie.goal", "indie.income", "indie.measure"] {
        assert!(with_yes.contains(action), "{action}");
    }

    let home = owner(&[]);
    recorder(&home);
    for action in [
        "plugin.add",
        "plugin.remove",
        "data.decrypt",
        "data.encrypt",
        "backup.restore",
        "sync.export",
        "sync.import",
        "machine.set",
        "day.send",
        "approvals.decide",
        "exercises.submit",
        "research.page",
    ] {
        refused(action, json!({}), false, "confirm");
    }
    assert_eq!(recorded(&home), "", "nothing runs before the confirmation");
    assert_eq!(ran("data.decrypt", json!({}), true).0, 0);
    assert_eq!(recorded(&home), "data decrypt --yes\n");
}

fn a_confirmed_decrypt_changes_only_this_home() {
    let home = owner(&[]);
    fs::remove_file(home.data.join(".plaintext")).unwrap();
    let key = home.base.join("backup.key");
    let key = careerbrew_vault::synthetic::key_for_data(&home.data, &key, true).unwrap();
    let path = home.data.join("profile.yaml");
    let sealed = careerbrew_vault::seal(&key, b"name: Synthetic test\n").unwrap();
    fs::write(&path, &sealed).unwrap();
    refused("data.decrypt", json!({}), false, "confirm");
    assert_eq!(fs::read(&path).unwrap(), sealed);
    let (code, out, _) = ran("data.decrypt", json!({}), true);
    assert_eq!(code, 0, "{out}");
    assert!(home.read("profile.yaml").contains("Synthetic test"));
}

fn values_are_checked_and_never_become_flags() {
    let home = owner(&[]);
    refused(
        "secret.set",
        json!({"service": "x"}),
        false,
        "terminal only",
    );
    refused(
        "machine.set",
        json!({"role": "corporate"}),
        false,
        "confirm",
    );
    refused("config.set", json!({}), false, "required");
    refused("machine.set", json!({"role": "boss"}), true, "one of");
    refused("config.show", json!({"nope": 1}), false, "unknown field");
    refused(
        "plugin.add",
        json!({"source": ["./evil", "--allow-exec"]}),
        true,
        "one value",
    );
    refused(
        "config.set",
        json!({"key": "--purge-data", "value": "x"}),
        false,
        "cannot start with",
    );
    refused("day.log", json!({"show": "yes"}), false, "on or off");
    refused(
        "interview",
        json!({"company": "Stripe", "level": "3; rm -rf"}),
        false,
        "whole number",
    );
    let (code, out, argv) = ran(
        "config.set",
        json!({"key": "work_end", "value": "18:00"}),
        false,
    );
    assert!(code == 0 && out.contains("saved to settings.yaml"), "{out}");
    assert_eq!(
        argv,
        json!(["careerbrew", "config", "set", "--", "work_end", "18:00"])
    );
    assert_eq!(ran("machine.set", json!({"role": "corporate"}), true).0, 0);

    let home_two = owner(&[]);
    recorder(&home_two);
    ran("day.send", json!({"text": "- shipped the export"}), true);
    assert!(
        recorded(&home_two).contains("--text=- shipped the export"),
        "{}",
        recorded(&home_two)
    );
    drop(home);
}

fn every_repeatable_option_takes_a_list() {
    let home = owner(&[]);
    recorder(&home);
    let mut seen = 0;
    for row in rows() {
        let args = row["args"].as_array().unwrap();
        for many in args.iter().filter(|a| a["many"] == true) {
            if row["terminal_only"].is_string() {
                continue;
            }
            let mut values = serde_json::Map::new();
            for required in args.iter().filter(|a| a["required"] == true) {
                let value = required["choices"][0].as_str().unwrap_or("1");
                values.insert(required["name"].as_str().unwrap().into(), json!(value));
            }
            values.insert(
                many["name"].as_str().unwrap().into(),
                json!(["9001", "9002"]),
            );
            fs::write(home.base.join("argv"), "").unwrap();
            ran(name(&row), values.into(), true);
            let argv = recorded(&home);
            assert!(
                argv.contains("9001") && argv.contains("9002"),
                "{}: {argv}",
                name(&row)
            );
            seen += 1;
        }
    }
    assert!(seen >= 15, "{seen}");
}

fn every_argument_free_action_runs_without_python() {
    let free: Vec<Value> = rows()
        .into_iter()
        .filter(|row| {
            row["ui"] == true
                && !row["confirm"].is_string()
                && !row["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a["required"] == true)
        })
        .collect();
    assert!(free.len() > 100, "{}", free.len());
    let mut failed = Vec::new();
    for row in &free {
        let home = owner(&[]);
        home.ok(NOW, &["init"]);
        match post(name(row), json!({}), false) {
            Some(Ok(answer))
                if answer["exit"].is_i64()
                    && !answer["output"].as_str().unwrap().contains("panicked") => {}
            other => failed.push(format!("{}: {other:?}", name(row))),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

fn errors_reach_the_web_app_with_their_output() {
    let _home = owner(&[]);
    let (code, out, _) = ran(
        "work.project.prd",
        json!({"name": "demo", "slot": "0"}),
        false,
    );
    assert_eq!(code, 2, "{out}");
    assert_eq!(
        out,
        "error: --slot is the plan slot in dev weeks, more than 0 and at most 520 (got 0)\n"
    );
    let (code, out, _) = ran(
        "work.project.list",
        json!({"active": true, "all": true}),
        false,
    );
    assert_eq!(code, 2, "{out}");
    assert_eq!(out.matches("usage:").count(), 1, "{out}");
    assert!(
        out.contains("error:") && !out.lines().any(|l| l == "2"),
        "{out}"
    );

    let home = owner(&[]);
    let folder = home.data.join("ladder-dir");
    fs::create_dir_all(&folder).unwrap();
    let (code, out, _) = ran(
        "ladder.import",
        json!({"file": folder.to_str().unwrap()}),
        false,
    );
    assert_eq!(code, 2, "{out}");
    assert!(out.starts_with("error: IsADirectoryError"), "{out}");
    let log = home.read("logs/events.jsonl");
    assert!(
        log.lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .any(|row| row["event"] == "cli.error"
                && row["command"] == "ladder.import"
                && row["via"] == "ui"),
        "{out}{log}"
    );

    // A program that dies answers as a stopped action, not as a result.
    let home = owner(&[]);
    stand_in(&home, "cat >/dev/null\nkill -9 $$");
    assert_eq!(
        post("config.show", json!({}), false),
        Some(Err((500, actions_run::STOPPED.to_owned())))
    );
}

fn the_owner_sees_titles_that_an_agent_does_not() {
    let home = owner(&[]);
    let task = json!({"title": "Ship the invoice export", "impact": 4, "urgency": 4, "hours": 1});
    let (code, out, _) = ran("work.task", task, false);
    assert_eq!(code, 0, "{out}");
    let (_, out, _) = ran("work.focus", json!({}), false);
    assert!(out.contains("Ship the invoice export"), "{out}");
    assert!(!home
        .ok(NOW, &["work", "focus"])
        .contains("Ship the invoice export"));
}

fn a_slow_action_does_not_block_or_mix_with_another() {
    let home = owner(&[]);
    stand_in(
        &home,
        &format!(
            "if [ \"$1 $2\" = 'config show' ]; then cat >/dev/null; echo 'slow started'; : > \"$HOME/started\"\n\
             tries=0; while [ ! -f \"$HOME/gate\" ] && [ \"$tries\" -lt 1200 ]; do sleep 0.05; tries=$((tries+1)); done\n\
             echo 'slow done'; exit 0; fi\nexec {BIN} \"$@\""
        ),
    );
    std::thread::scope(|scope| {
        let slow = scope.spawn(|| ran("config.show", json!({}), false));
        let started = home.base.join("started");
        for _ in 0..600 {
            if started.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(started.exists(), "the slow action never started");
        let fast = ran(
            "config.set",
            json!({"key": "work_end", "value": "18:00"}),
            false,
        );
        let held = !slow.is_finished();
        fs::write(home.base.join("gate"), "").unwrap();
        let slow = slow.join().unwrap();
        assert!(held, "the fast action waited for the slow one");
        assert!(
            !fast.1.contains("slow") && fast.1.contains("saved to settings.yaml"),
            "{}",
            fast.1
        );
        assert_eq!(slow.1, "slow started\nslow done\n");
    });
}

#[test]
fn a_web_run_needs_no_python_and_keeps_the_guards() {
    for (label, case) in [
        (
            "catalog",
            the_catalog_is_one_for_the_cli_and_the_web_app as fn(),
        ),
        ("confirm", confirmation_guards_the_hard_actions),
        ("decrypt", a_confirmed_decrypt_changes_only_this_home),
        ("values", values_are_checked_and_never_become_flags),
        ("lists", every_repeatable_option_takes_a_list),
        ("errors", errors_reach_the_web_app_with_their_output),
        ("owner view", the_owner_sees_titles_that_an_agent_does_not),
        ("slow", a_slow_action_does_not_block_or_mix_with_another),
        (
            "argument free",
            every_argument_free_action_runs_without_python,
        ),
    ] {
        println!("case: {label}");
        case();
    }
}
