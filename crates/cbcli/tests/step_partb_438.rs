//! Project session rules, with Python's answers recorded (#2088).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::assert_same;
use seed::prepare_setup;
use terminal::assert_same_tty;

const NOW: &str = "2026-11-20T09:00:00";
const FILES: &[(&str, &str)] = &[(".plaintext", "")];
const ADD: &[&str] = &["work", "project", "add", "sample"];
const FIRST: &[&str] = &[
    "work",
    "project",
    "rules-set",
    "sample",
    "--yes",
    "--text",
    "synthetic-rule-canary-438",
];
const SESSION: &[&str] = &["work", "session", "open", "sample", "--id", "session-1"];
const READ: &[&str] = &["work", "project", "rules", "sample", "--json"];

fn home(id: &'static str, cli: &'static [&'static [&'static str]]) -> Home {
    prepare_setup(&Setup {
        id,
        cli,
        files: FILES,
    })
}

fn set<'a>(tail: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["work", "project", "rules-set", "sample"];
    args.extend(tail);
    args
}

#[test]
fn rules_are_saved_replaced_cleared_and_shown_as_python_does() {
    strict(NOW);
    let empty = home("438-empty", &[ADD]);
    assert_same(&empty, &set(&["--yes", "--text", "first"]), true, "save");
    assert_same(&empty, &set(&["--text", "first"]), true, "not confirmed");
    assert_same(&empty, READ, true, "restricted, no rules");
    assert_same_tty(&empty, READ, "owner, no rules");

    let saved = home("438-saved", &[ADD, FIRST]);
    assert_same(
        &saved,
        &set(&["--yes", "--text", "second"]),
        true,
        "replace",
    );
    assert_same(&saved, &set(&["--yes", "--clear"]), true, "clear");
    assert_same(&saved, READ, true, "restricted, saved rules");
    assert_same_tty(&saved, READ, "owner reads saved rules");

    let replaced = home(
        "438-replaced",
        &[
            ADD,
            FIRST,
            &[
                "work",
                "project",
                "rules-set",
                "sample",
                "--yes",
                "--text",
                "second",
            ],
        ],
    );
    assert_same_tty(&replaced, READ, "owner reads replaced rules");
    let cleared = home(
        "438-cleared",
        &[
            ADD,
            FIRST,
            &["work", "project", "rules-set", "sample", "--yes", "--clear"],
        ],
    );
    assert_same_tty(&cleared, READ, "owner reads cleared rules");
}

#[test]
fn a_reused_session_reads_the_latest_rules() {
    strict(NOW);
    let open = home("438-open", &[ADD, SESSION, FIRST]);
    assert_same_tty(&open, READ, "owner reads the first rules");
    assert_same(&open, &set(&["--yes", "--text", "new"]), true, "change");
    let changed = home(
        "438-changed",
        &[
            ADD,
            SESSION,
            FIRST,
            &[
                "work",
                "project",
                "rules-set",
                "sample",
                "--yes",
                "--text",
                "new",
            ],
        ],
    );
    assert_same(
        &changed,
        &["work", "session", "open", "sample"],
        true,
        "the session is reused",
    );
    assert_same_tty(&changed, READ, "owner reads the new rules");
}

#[test]
fn rule_text_stays_out_of_restricted_views() {
    strict(NOW);
    let open = home("438-views", &[ADD, FIRST, SESSION]);
    for args in [
        &["work", "project", "list", "--json"][..],
        &["work", "session", "list", "--json"],
        &["day", "run", "--json"],
    ] {
        assert_same(&open, args, true, "a restricted view");
    }
}

/// Hand-written: the session contract is a constant, and the answers of the
/// web action are not a command's output.
#[test]
fn the_contract_names_the_rules_and_the_owner_saves_them_from_the_web() {
    strict(NOW);
    let contract = careerbrew_sessions::sessions::CONTRACT;
    assert!(contract.contains("At the start of each project-session pass"));
    assert!(contract.contains("careerbrew work project rules <project>"));

    let empty = home("438-web", &[ADD]);
    let token = format!(
        r#"{{"token": "{}", "created": "{NOW}+00:00"}}"#,
        "a".repeat(43)
    );
    std::fs::create_dir_all(empty.data.join("day")).unwrap();
    std::fs::write(empty.data.join("day/web-token.json"), token).unwrap();
    std::env::set_var("HOME", &empty.home);
    std::env::set_var("CAREERBREW_HOME", &empty.data);
    std::env::set_var("CAREERBREW_KEY_FILE", &empty.key);
    std::env::set_var("CAREERBREW_NOW", NOW);
    std::env::set_var("CAREERBREW_NATIVE_BIN", common::BIN);
    let web = |action: &str, body: serde_json::Value| {
        let path = format!("/api/actions/work.project.{action}");
        match careerbrew_web::actions_run::post(&path, &body).expect("run here") {
            Ok(answer) => Ok(careerbrew_web::json::dumps(&answer)),
            Err((_, message)) => Err(message),
        }
    };
    let save = serde_json::json!({"values": {"name": "sample", "text": "Owner rule"}});
    assert!(web("rules-set", save.clone())
        .unwrap_err()
        .contains("confirm"));
    let mut confirmed = save;
    confirmed["confirm"] = serde_json::json!(true);
    assert!(web("rules-set", confirmed)
        .unwrap()
        .contains(r#""exit": 0"#));
    let read = serde_json::json!({"values": {"name": "sample", "json": true}});
    let shown = web("rules", read).unwrap();
    assert!(shown.contains("Owner rule"), "{shown}");
}
