//! `POST /api/config` answers and saves as Python for the settings a person
//! types (#1838), a web action without its program says so, and an owner action
//! without a stored web token goes to Python. Replay uses recorded answers from synthetic data.

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_vault::transfer::Context;
use careerbrew_web::json::J;
use common::{base, observe_current, repo, restore, strict, Home, Setup, Side, BIN};
use oracle::prepare_setup;
use serde_json::{json, Value};

const PYTHON: &str = "import json, sys
from careerbrew import server
try:
    out = [200, server._encode(server.post('/api/config', json.loads(sys.argv[1]))).decode().rstrip()]
except server.ApiError as exc:
    out = [exc.status, str(exc)]
except server.BAD_INPUT as exc:
    out = [400, f'bad request: {exc}'[:300]]
print(json.dumps(out))";

fn home() -> Home {
    prepare_setup(&Setup {
        id: "web-config-inputs",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "ladder: generic-swe\n"),
        ],
    })
}

fn saved(home: &Home) -> String {
    std::fs::read_to_string(home.data.join("settings.yaml")).unwrap()
}

fn python(home: &Home, body: &Value) -> Value {
    let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
    base(&mut cmd, home);
    let out = cmd
        .args(["-c", PYTHON, &body.to_string()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{body}: {out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

fn native(home: &Home, body: &Value) -> Value {
    std::env::set_var("HOME", &home.home);
    std::env::set_var("CAREERBREW_HOME", &home.data);
    std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
    std::env::set_var("CAREERBREW_EVENTS", "off");
    let ctx = Context::from_env().unwrap();
    match careerbrew_web::views::config_post(&ctx, body).expect("forwarded") {
        Ok(mut answer) => {
            drop_daily_lesson(&mut answer);
            json!([200, careerbrew_web::json::dumps(&answer)])
        }
        Err((status, message)) => json!([status, common::without_daily_lesson(&message)]),
    }
}

/// Intended difference #279: the `daily_lesson` setting is new and off.
fn drop_daily_lesson(view: &mut J) {
    let J::Obj(fields) = view else { return };
    for (name, value) in fields {
        let (J::List(rows), "settings") = (value, name.as_str()) else {
            continue;
        };
        rows.retain(|row| {
            !matches!(row, J::Obj(row) if row.iter().any(|(key, value)| {
                key == "key" && matches!(value, J::Str(value) if value == "daily_lesson")
            }))
        });
    }
}

/// One test: the handlers read the data folder from the process environment.
#[test]
fn web_settings_and_a_missing_program_answer_natively() {
    strict("2026-11-20T09:00:00");
    let cases = [
        ("pm_report_title", json!("Mise à jour du jour")),
        ("pm_slack", json!("#équipe")),
        ("pm_slack", json!(null)),
        ("serve_port", json!(9000)),
        ("start_web", json!(false)),
        ("project_priority", json!("notes=*/notes*, beta")),
        ("standup_tz", json!(" Europe/Berlin ")),
        ("standup_tz", json!("Nowhere/Else")),
        ("work_checkouts", json!("careerbrew, ~/apps/notes")),
        ("work_checkouts", json!("notes")),
        ("work_signin_probe", json!("probe --ok")),
        ("work_signin_probe", json!("probe 'open")),
        ("work_steps", json!("check-mail, plan")),
        (
            "work_steps",
            json!("[{\"name\": \"notes\", \"run\": \"true\"}]"),
        ),
        ("work_steps", json!("Not A Name")),
        ("jobs_weakest_first", json!("behavioral, coding")),
        ("jobs_weakest_first", json!("cooking")),
        ("jobs_last_funnel", json!("9, 4, 2, 1")),
        ("jobs_last_funnel", json!("1,2")),
        ("jobs_last_funnel", json!("1,2,3,4")),
        ("indie_session_model", json!("sonnet")),
        ("indie_session_model", json!("nobody")),
        ("no_such_setting", json!("x")),
        ("it's", json!("x")),
    ];
    for (key, value) in cases {
        let body = json!({"key": key, "value": value});
        let (old, new) = (home(), home());
        let case = format!("post/{}", oracle::next_case());
        let expected = oracle::answer(&case, json!([oracle::start(&old, &[]), body]), || {
            let reply = python(&old, &body);
            json!([reply, saved(&old)])
        });
        assert_eq!(native(&new, &body), expected[0], "{body}");
        assert_eq!(
            saved(&new),
            expected[1].as_str().unwrap(),
            "{body}: settings.yaml"
        );
    }

    let refused = home();
    let before = saved(&refused);
    for (body, message) in [
        (
            json!({"key": "serve_port", "value": [1]}),
            careerbrew_web::views::NOT_TEXT,
        ),
        (
            json!({"key": "work_steps", "value": "[{"}),
            careerbrew_web::views::BAD_STEPS,
        ),
    ] {
        assert_eq!(native(&refused, &body), json!([400, message]), "{body}");
        assert_eq!(saved(&refused), before, "{body}");
    }

    // No token file is stored, so there is no owner proof here: an owner action
    // goes to Python, and an action that needs no owner proof still runs here.
    std::env::set_var("CAREERBREW_NATIVE_BIN", BIN);
    let owner = json!({"values": {"project": "billing"}});
    assert!(!refused.data.join("day/web-token.json").exists());
    assert_eq!(
        careerbrew_web::actions_run::post("/api/actions/work.priority.set", &owner).map(|_| ()),
        None
    );
    assert_eq!(saved(&refused), before);
    let shown = careerbrew_web::actions_run::post("/api/actions/config.show", &json!({}));
    assert!(matches!(shown, Some(Ok(_))), "config.show did not run");

    std::env::set_var("CAREERBREW_NATIVE_BIN", refused.home.join("gone"));
    let answer = careerbrew_web::actions_run::post("/api/actions/config.show", &json!({}));
    assert_eq!(
        answer.map(|answer| answer.map(|_| ())),
        Some(Err((500, careerbrew_web::actions_run::NO_PROGRAM.into())))
    );
    assert_eq!(saved(&refused), before);
}

const RANKING_SETTINGS: &str = "ladder: generic-swe\nserve_port: 9000\ntimezone: null\n";

/// The job rankings are validated in Rust: every accepted and refused value,
/// over each settings file that Python reads (#1835).
#[test]
fn config_set_job_rankings_match_python() {
    strict("2026-11-20T09:00:00");
    let home = |id: &'static str, settings: &'static str| {
        prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new([(".plaintext", ""), ("settings.yaml", settings)])),
        })
    };
    let good = home("plain-settings", RANKING_SETTINGS);
    let saved = home(
        "saved-rankings",
        "jobs_weakest_first: 7\njobs_last_funnel:\n- 9\n",
    );
    let bare = prepare_setup(&Setup {
        id: "plain-no-file",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    for home in [&good, &saved, &bare] {
        for [key, value] in [
            ["jobs_weakest_first", "behavioral, coding"],
            ["jobs_weakest_first", "system-design"],
            ["jobs_weakest_first", ""],
            ["jobs_weakest_first", "cooking"],
            ["jobs_weakest_first", "coding,coding"],
            ["jobs_last_funnel", " 9, 4 ,2,1"],
            ["jobs_last_funnel", "0,0,0,0"],
            ["jobs_last_funnel", "1,2"],
            ["jobs_last_funnel", "1,2,3,4"],
            ["jobs_last_funnel", "9,4,2,x"],
            ["jobs_last_funnel", "1234567890,4,2,1"],
        ] {
            oracle::assert_same(home, &["config", "set", key, value], true, "config.set");
        }
    }
    // A settings file that the native editor cannot keep: exit 64, no write.
    let damaged = home("damaged-settings", "jobs_weakest_first: [coding\n");
    let listed = home("list-settings", "- coding\n");
    let marked = home("two-marks", "\u{feff}\u{feff}ladder: generic-swe\n");
    let later = home(
        "later-mark",
        "ladder: generic-swe\n\u{feff}serve_port: 9000\n",
    );
    let locked = home("locked-settings", RANKING_SETTINGS);
    let path = locked.data.join("settings.yaml");
    let mode = |bits| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    let args = ["config", "set", "jobs_last_funnel", "4,3,2,1"];
    for home in [&damaged, &listed, &marked, &later, &locked] {
        // `observe` rebuilds the home, so lock the file after that step.
        restore(home);
        if std::ptr::eq(home, &locked) {
            mode(0o000);
        }
        let direct = observe_current(home, &args, &Side::Native);
        assert_eq!(direct.code, Some(64), "{args:?}");
        assert!(direct.stdout.is_empty() && direct.events.is_empty());
    }
    mode(0o600);
}
