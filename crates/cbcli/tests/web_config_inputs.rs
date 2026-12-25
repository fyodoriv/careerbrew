//! `POST /api/config` answers and saves as Python for the settings a person
//! types (#1838), a web action without its program says so, and an owner action
//! without a stored web token goes to Python. Live Python, so this suite holds
//! no recorded answers. Synthetic data only.

mod common;

use careerbrew_vault::transfer::Context;
use common::{base, prepare_setup, repo, Home, Setup, BIN};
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
        Ok(answer) => json!([200, careerbrew_web::json::dumps(&answer)]),
        Err((status, message)) => json!([status, message]),
    }
}

/// One test: the handlers read the data folder from the process environment.
#[test]
fn web_settings_and_a_missing_program_answer_natively() {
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
        let expected = python(&old, &body);
        assert_eq!(native(&new, &body), expected, "{body}");
        assert_eq!(saved(&new), saved(&old), "{body}: settings.yaml");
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
