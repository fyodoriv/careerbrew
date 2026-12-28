//! Issues #1 and #2: the saved work day has a schema version, a step can be
//! skipped with its reason, and the Work day view keeps one section order.
//! Synthetic data only.
mod port_home;
use port_home::{column, Home};
use serde_json::{json, Value};

const NINE: &str = "2026-10-28T09:00:00+00:00";
const TEN: &str = "2026-10-28T10:00:00+00:00";
const FILE: &str = "day/work-2026-10-28.json";

fn home() -> Home {
    Home::new(&[(
        "settings.yaml",
        "timezone: Etc/UTC\nwork_steps: [/standup, /deploy]\n",
    )])
}

fn saved(home: &Home) -> Value {
    serde_json::from_str(&home.read(FILE)).unwrap()
}

fn view(home: &Home, now: &str) -> Value {
    let (status, body) = home.get(now, "/api/workday").expect("answered natively");
    assert_eq!(status, 200, "{body}");
    body
}

#[test]
fn a_skipped_step_needs_its_reason_and_the_file_has_its_version() {
    let home = home();
    for args in [
        &["day", "update", "/deploy", "--skip", " "][..],
        &[
            "day", "update", "/deploy", "--skip", "x", "--status", "done",
        ],
    ] {
        let (code, out, err) = home.run(NINE, args);
        assert_ne!(code, 0, "{out}{err}");
        assert!(out.contains("--skip"), "{out}{err}");
    }
    home.ok(
        NINE,
        &["day", "update", "/deploy", "--skip", "release freeze"],
    );
    let document = saved(&home);
    assert_eq!(document["version"], json!(1));
    assert_eq!(document["updated_at"], json!(NINE));
    let report = view(&home, NINE);
    let step = &report["steps"][0];
    assert_eq!(step["step"], json!("/deploy"));
    assert_eq!(step["status"], json!("skipped"));
    assert_eq!(step["summary"], json!("release freeze"));
    assert_eq!(report["needs_you"], json!([]));
}

#[test]
fn the_view_has_one_section_order_and_old_runs_turn_stale() {
    let home = home();
    home.ok(NINE, &["day", "update", "/standup", "--status", "running"]);
    let report = view(&home, NINE);
    assert_eq!(
        column(&report["sections"], "id"),
        [
            "needs_you",
            "goals",
            "commitments",
            "projects",
            "steps",
            "updates"
        ]
    );
    assert_eq!(report["steps"][0]["status"], json!("running"));
    assert_eq!(report["stale_after_minutes"], json!(30));
    assert_eq!(view(&home, TEN)["steps"][0]["status"], json!("stale"));
}

#[test]
fn a_blocked_step_needs_you_once() {
    let home = home();
    let ask = "approve the draft";
    home.ok(
        NINE,
        &[
            "day",
            "update",
            "/deploy",
            "--status",
            "blocked",
            "--needs-you",
            ask,
        ],
    );
    let report = view(&home, NINE);
    assert_eq!(column(&report["needs_you"], "text"), [ask]);
}

#[test]
fn a_file_without_a_version_loads_and_a_newer_one_is_refused() {
    let home = home();
    home.write(
        FILE,
        r#"{"day":"2026-10-28","rows":[{"step":"/standup","status":"done"}]}"#,
    );
    let report = view(&home, NINE);
    assert_eq!(report["version"], Value::Null);
    assert_eq!(report["steps"][0]["status"], json!("done"));

    home.write(FILE, r#"{"day":"2026-10-28","version":2,"rows":[]}"#);
    let (status, body) = home.get(NINE, "/api/workday").unwrap();
    assert_eq!(status, 500, "{body}");
    assert!(body["error"].as_str().unwrap().contains("schema version 2"));
    let (code, out, err) = home.run(NINE, &["day", "update", "/deploy", "--skip", "no"]);
    assert_ne!(code, 0);
    assert!(out.contains("update careerbrew"), "{out}{err}");
}

#[test]
fn a_clock_without_an_offset_reads_the_day_that_was_written() {
    let home = home();
    let nine = "2026-10-28T09:00";
    home.ok(nine, &["day", "update", "/standup", "--status", "done"]);
    let report = view(&home, nine);
    assert_eq!(report["day"], json!("2026-10-28"));
    assert_eq!(report["steps"][0]["status"], json!("done"));
}
