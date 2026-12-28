//! `tests/unit/test_issue_276.py`: a prep project's four readiness gates, in
//! the commands, the day plan, the week view and Today's next step.
//! Synthetic data only.

use careerbrew_projects::projects;
use careerbrew_vault::transfer::Context;
use careerbrew_web::{
    http::Request,
    server::{Outcome, State},
};
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, MutexGuard},
};

const START: &str = "2026-11-02T09:00:00+00:00";
const RUBRIC: &str = "https://example.com/rubric";
const PORT: u16 = 4173;
const TOKEN: &str = "synthetic-token";

struct World {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
    _env: MutexGuard<'static, ()>,
}

/// One synthetic data root at `START`. The lock keeps `cargo test` threads apart.
fn world() -> World {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    fs::create_dir_all(&root).unwrap();
    env::set_var("HOME", &base);
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    env::set_var("CAREERBREW_KEY_FILE", base.join("backup.key"));
    env::set_var("CAREERBREW_NOW", START);
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_ENCRYPT", "off");
    env::set_var("DO_NOT_TRACK", "1");
    env::set_var("TZ", "UTC");
    env::remove_var("CAREERBREW_NATIVE_REPO");
    env::remove_var("CAREERBREW_EXTRA_KNOWLEDGE");
    fs::write(root.join(".plaintext"), "").unwrap();
    fs::write(
        root.join("settings.yaml"),
        "timezone: Etc/UTC\nrun_pages: false\n",
    )
    .unwrap();
    World {
        _dir: dir,
        base,
        root,
        _env: guard,
    }
}

fn clock(now: &str) {
    env::set_var("CAREERBREW_NOW", now);
}

fn run(args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].concat();
    (
        out.status.code(),
        String::from_utf8_lossy(&text).into_owned(),
    )
}

/// A `work project` command that must succeed.
fn project(args: &[&str]) -> String {
    let (code, text) = run(&[&["work", "project"], args].concat());
    assert_eq!(code, Some(0), "{args:?}: {text}");
    text
}

/// A `work project` command the native binary itself must refuse.
fn refused(args: &[&str], message: &str) {
    let (code, text) = run(&[&["work", "project"], args].concat());
    assert!(!matches!(code, Some(0 | 64)), "{args:?}: {code:?} {text}");
    assert!(text.contains(message), "{args:?}: {message}: {text}");
}

fn add(name: &str, event_on: &str) {
    let mut args = vec!["add", name, "--kind", "prep"];
    if !event_on.is_empty() {
        args.extend(["--event-on", event_on]);
    }
    project(&args);
}

fn prep(w: &World, name: &str) -> Value {
    projects::show(&w.root, name).unwrap()["prep"].clone()
}

fn gate_row(w: &World, gate: &str) -> Value {
    prep(w, "demo")["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["gate"] == gate)
        .unwrap()
        .clone()
}

fn done(w: &World, gate: &str) -> bool {
    gate_row(w, gate)["done"].as_bool().unwrap()
}

/// `day plan --date`, read back from the plan it keeps.
fn plan(w: &World, date: &str) -> Value {
    // The zone is UTC, so the plain form names the same time as `+00:00`.
    // `offset_pin.rs` covers a pin with an offset.
    let now = env::var("CAREERBREW_NOW").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["day", "plan", "--date", date])
        .env("CAREERBREW_NOW", now.trim_end_matches("+00:00"))
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].concat();
    let text = String::from_utf8_lossy(&text);
    assert_eq!(out.status.code(), Some(0), "{text}");
    let kept = fs::read_to_string(w.root.join(format!("day/plan-{date}.json"))).unwrap();
    serde_json::from_str(&kept).unwrap()
}

fn tasks(day: &Value) -> Vec<String> {
    day["schedule"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["task"].as_str().unwrap().to_owned())
        .collect()
}

fn gates(day: &Value) -> usize {
    tasks(day).iter().filter(|t| t.starts_with("gate:")).count()
}

/// One GET on a fresh native web server, so no cached answer is read.
fn get(target: &str) -> Value {
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist");
    let state = State::new(Context::from_env().unwrap(), PORT, Some(TOKEN.into()), dist);
    let request = Request {
        method: "GET".into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), format!("127.0.0.1:{PORT}")),
            ("X-Careerbrew-Token".into(), TOKEN.into()),
        ],
        http09: false,
    };
    let Outcome::Answer(reply) = state.handle(&request, b"") else {
        panic!("{target} was forwarded");
    };
    assert_eq!(reply.status, 200, "{target}");
    serde_json::from_slice(&reply.body).unwrap()
}

fn next_step() -> Value {
    get("/api/today")["next"].clone()
}

#[test]
fn the_project_is_ready_only_when_all_four_gates_pass() {
    let w = world();
    add("demo", "");
    project(&["source", "demo", "url", RUBRIC]);
    project(&["source", "demo", "doc", "pack.md"]);
    for row in prep(&w, "demo")["gates"].as_array().unwrap() {
        let fix = row["fix"].as_str().unwrap();
        assert!(fix.starts_with("careerbrew work project "), "{fix}");
    }
    project(&["gate", "demo", "tool"]);
    project(&["gate", "demo", "questions"]);
    project(&["quiz", "demo", "--asked", "8", "--missed", "0"]);
    project(&["gate", "demo", "links", RUBRIC]);
    assert!(done(&w, "tool") && done(&w, "questions") && done(&w, "quiz"));
    assert!(!done(&w, "links"), "one unread link keeps the gate open");
    refused(
        &["archive", "demo"],
        "not ready: 1 of 4 gate(s) open (links); fix: careerbrew work project gate demo links pack.md",
    );
    project(&["gate", "demo", "links", "pack.md"]);
    assert_eq!(prep(&w, "demo")["ready"], true);
    project(&["archive", "demo"]);
    assert_eq!(projects::list_rows(&w.root).unwrap()[0]["archived"], true);
}

#[test]
fn a_check_stamp_is_not_the_owner_reading_a_link() {
    let w = world();
    add("demo", "");
    project(&["source", "demo", "url", RUBRIC]);
    project(&["check", "demo"]);
    let links = gate_row(&w, "links");
    assert_eq!(links["done"], false);
    assert_eq!(links["note"], "0 of 1 read by you");
    assert_eq!(
        links["fix"],
        format!("careerbrew work project gate demo links {RUBRIC}")
    );
}

#[test]
fn links_name_each_ref_and_an_unknown_ref_is_refused() {
    let w = world();
    add("demo", "");
    project(&["source", "demo", "url", RUBRIC]);
    refused(
        &["gate", "demo", "links"],
        "name each link you read: careerbrew work project gate demo links <ref>",
    );
    refused(
        &["gate", "demo", "links", "https://example.com/other"],
        "has no link https://example.com/other",
    );
    refused(
        &["gate", "demo", "tool", RUBRIC],
        "only the links gate takes refs",
    );
    project(&["gate", "demo", "links", RUBRIC]);
    assert!(done(&w, "links"));
    project(&["gate", "demo", "links", RUBRIC, "--undo"]);
    assert!(!done(&w, "links"));
}

#[test]
fn the_memory_file_is_not_a_link() {
    let w = world();
    let notes = w.base.join("notes.md");
    project(&[
        "add",
        "demo",
        "--kind",
        "prep",
        "--memory",
        notes.to_str().unwrap(),
    ]);
    project(&["check", "demo"]);
    let links = gate_row(&w, "links");
    assert_eq!(links["done"], false);
    assert_eq!(links["note"], "no links in the pack yet");
}

#[test]
fn misses_keep_the_quiz_gate_open_until_each_is_asked_again_cleanly() {
    let w = world();
    add("demo", "");
    project(&["quiz", "demo", "--asked", "10", "--missed", "3"]);
    assert_eq!(
        prep(&w, "demo")["quiz"],
        json!({"at": START, "asked": 10, "missed": 3, "score": 0.7})
    );
    assert!(!done(&w, "quiz"));
    refused(
        &["quiz", "demo", "--asked", "2", "--missed", "0"],
        "asks each of them again, so --asked is at least 3",
    );
    project(&["quiz", "demo", "--asked", "3", "--missed", "1"]);
    assert!(!done(&w, "quiz"), "a re-quiz with a miss keeps it open");
    project(&["quiz", "demo", "--asked", "1", "--missed", "0"]);
    assert!(done(&w, "quiz"));
    assert_eq!(prep(&w, "demo")["quizzes"], 3);
}

#[test]
fn a_bad_quiz_count_is_refused() {
    let w = world();
    add("demo", "");
    for (asked, missed) in [("0", "0"), ("3", "4"), ("501", "0")] {
        refused(
            &["quiz", "demo", "--asked", asked, "--missed", missed],
            "a quiz asks 1 to",
        );
    }
    // The argument reader stops a negative count before the quiz rule does.
    refused(
        &["quiz", "demo", "--asked", "5", "--missed=-1"],
        "use 0 or a larger number",
    );
    // The quiz rule refuses it in its own words.
    let refusal = projects::quiz(&w.root, "demo", 5, -1).unwrap_err();
    assert!(refusal.message.contains("a quiz asks 1 to"), "{refusal:?}");
    assert!(!done(&w, "quiz"));
}

#[test]
fn a_bad_event_time_is_refused_and_keeps_the_day() {
    let w = world();
    add("demo", "2026-11-03");
    for time in ["24:00", "9:5", "09:00Z", ""] {
        let event = format!("2026-11-03T{time}");
        let (code, text) = run(&["work", "project", "set", "demo", "--event-on", &event]);
        assert_eq!(code, Some(2), "{event:?}: {text}");
        let fix = format!("the event day looks like 2026-11-03, not '{event}'");
        assert!(text.contains(&fix), "{event:?}: {text}");
    }
    assert_eq!(prep(&w, "demo")["event_on"], "2026-11-03");
}

#[test]
fn the_stored_quiz_holds_counts_and_its_time_only() {
    let w = world();
    add("demo", "");
    project(&["quiz", "demo", "--asked", "5", "--missed", "1"]);
    assert_eq!(
        projects::load(&w.root).unwrap()["demo"]["quizzes"],
        json!([{"at": START, "asked": 5, "missed": 1}])
    );
}

#[test]
fn refusals_name_the_project_gate_and_quiz_rule() {
    let w = world();
    project(&["add", "plain"]);
    refused(&["gate", "plain", "tool"], "not a prep project");
    refused(
        &["quiz", "plain", "--asked", "3", "--missed", "0"],
        "not a prep project",
    );
    add("demo", "");
    refused(
        &["gate", "demo", "quiz"],
        "quiz gate is not marked by hand: careerbrew work project quiz demo",
    );
    refused(&["gate", "demo", "deck"], "unknown gate deck");
    project(&["gate", "demo", "tool"]);
    project(&["gate", "demo", "tool", "--undo"]);
    assert!(!done(&w, "tool"));
}

#[test]
fn set_changes_the_kind_and_the_event_day() {
    let w = world();
    refused(&["add", "x", "--kind", "talk"], "unknown project kind talk");
    refused(
        &["add", "x", "--kind", "prep", "--event-on", "next tuesday"],
        "looks like 2026-11-03",
    );
    refused(
        &["add", "x", "--event-on", "2026-11-03"],
        "only a prep project has an event day",
    );
    project(&["add", "x"]);
    project(&["set", "x", "--kind", "prep", "--event-on", "2026-11-05"]);
    assert_eq!(prep(&w, "x")["event_on"], "2026-11-05");
    project(&["set", "x", "--kind", "none", "--event-on", "none"]);
    assert_eq!(prep(&w, "x"), Value::Null);
}

#[test]
fn the_commands_print_the_gates_their_fixes_and_the_list_counts() {
    let _w = world();
    let added = project(&["add", "demo", "--kind", "prep", "--event-on", "2026-11-03"]);
    assert!(
        added.contains("it is done only when these 4 gates pass"),
        "{added}"
    );
    assert!(
        added.contains("fix: careerbrew work project gate demo tool"),
        "{added}"
    );
    let quiz = project(&["quiz", "demo", "--asked", "4", "--missed", "1"]);
    assert!(quiz.contains("score 75% (3 of 4), 1 miss(es)"), "{quiz}");
    assert!(
        quiz.contains("careerbrew work project quiz demo --asked 1 --missed <n>"),
        "{quiz}"
    );
    let listed = project(&["list"]);
    assert!(listed.contains("prep ready 0/4"), "{listed}");
    let rows: Value = serde_json::from_str(&project(&["list", "--json"])).unwrap();
    assert_eq!(
        rows["projects"][0]["prep"]["quiz"],
        json!({"at": START, "asked": 4, "missed": 1, "score": 0.75})
    );
}

#[test]
fn an_archived_prep_project_adds_no_gate_blocks() {
    let w = world();
    add("done", "2026-11-03");
    project(&["archive", "done", "--force"]);
    assert_eq!(projects::list_rows(&w.root).unwrap()[0]["archived"], true);
    let day = NaiveDate::from_ymd_opt(2026, 11, 3).unwrap();
    assert!(projects::gate_blocks(&w.root, day).unwrap().is_empty());
}

#[test]
fn the_event_day_plan_starts_with_the_open_gates() {
    let w = world();
    fs::write(
        w.root.join("goals.yaml"),
        "queue:\n- {id: g, kind: learn, title: Learn hashing, topics: [arrays and hashing], \
         date: '2026-11-20', minutes_per_day: 60}\n",
    )
    .unwrap();
    add("demo", "2026-11-03T16:00");
    project(&["gate", "demo", "tool"]);
    let day = plan(&w, "2026-11-03");
    let want = ["gate:demo:links", "gate:demo:questions", "gate:demo:quiz"];
    let all = tasks(&day);
    assert_eq!(all[..3], want, "{all:?}");
    assert!(all[3].starts_with("goal:"), "{all:?}");
    let first = &day["schedule"][0];
    assert_eq!(first["project"], "demo");
    assert_eq!(first["gate"], true);
    assert_eq!(
        first["reason"],
        "the event is today and this gate is open (see: careerbrew work project show demo)"
    );
    let before = plan(&w, "2026-11-02");
    assert_eq!(tasks(&before)[..3], want);
    let reason = before["schedule"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("the event is tomorrow"), "{reason}");
    assert_eq!(gates(&plan(&w, "2026-11-01")), 0);
    let week = get("/api/week?days=3");
    assert_eq!(week["days"][1]["day"], "2026-11-03");
    assert_eq!(tasks(&week["days"][1])[..3], want);
    assert_eq!(gates(&week["days"][2]), 0, "never after the event");
}

#[test]
fn a_monday_event_gets_its_gates_on_the_workday_before() {
    let w = world();
    add("demo", "2026-11-09");
    let friday = plan(&w, "2026-11-06");
    assert_eq!(tasks(&friday)[0], "gate:demo:tool");
    let reason = friday["schedule"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("the event is on Mon Nov 9"), "{reason}");
    assert_eq!(gates(&plan(&w, "2026-11-05")), 0);
}

#[test]
fn the_next_step_is_the_first_open_gate_that_fits() {
    let w = world();
    clock("2026-11-03T09:00:00+00:00");
    add("demo", "2026-11-03T16:00");
    let next = next_step();
    assert_eq!(next["kind"], "gate", "{next}");
    assert_eq!(next["task"], "gate:demo:tool");
    project(&["gate", "demo", "tool"]);
    assert_eq!(next_step()["task"], "gate:demo:links");
    drop(w);

    // Ten minutes of work time are left: a 15 minute gate does not fit.
    let _w = world();
    clock("2026-11-03T17:20:00+00:00");
    add("demo", "2026-11-03T18:00");
    let next = next_step();
    assert_ne!(next["kind"], "gate", "{next}");
}

#[test]
fn date_only_gates_stay_on_the_preceding_workday() {
    let w = world();
    add("demo", "2026-11-03");
    assert_eq!(
        plan(&w, "2026-11-02")["schedule"].as_array().unwrap().len(),
        4
    );
    assert!(tasks(&plan(&w, "2026-11-03")).is_empty());
    clock("2026-11-03T00:00:00+00:00");
    assert!(tasks(&get("/api/week?days=1")["days"][0]).is_empty());
    clock("2026-11-03T10:00:00+00:00");
    assert_ne!(next_step()["kind"], "gate");
}

#[test]
fn a_morning_event_never_places_gates_after_the_meeting() {
    let w = world();
    let ics = w.base.join("work.ics");
    fs::write(
        &ics,
        "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:s0\nDTSTART:20261103T090000Z\n\
         DTEND:20261103T100000Z\nSUMMARY:Synthetic\nEND:VEVENT\nEND:VCALENDAR\n",
    )
    .unwrap();
    fs::create_dir_all(w.root.join("day")).unwrap();
    fs::write(
        w.root.join("day/calendars.yaml"),
        format!("calendars:\n- kind: ics\n  path: '{}'\n", ics.display()),
    )
    .unwrap();
    add("demo", "2026-11-03T09:00");
    let day = plan(&w, "2026-11-03");
    assert!(tasks(&day).is_empty(), "{day}");
    assert_eq!(day["unplaced"].as_array().unwrap().len(), 4, "{day}");
    clock("2026-11-03T00:00:00+00:00");
    assert!(tasks(&get("/api/week?days=1")["days"][0]).is_empty());
    clock("2026-11-03T10:00:00+00:00");
    assert_ne!(next_step()["kind"], "gate");
}

#[test]
fn a_gate_must_finish_by_the_event_even_with_a_saved_plan() {
    let w = world();
    add("demo", "2026-11-03T09:15");
    clock("2026-11-03T09:00:00+00:00");
    let day = plan(&w, "2026-11-03");
    let week = get("/api/week?days=1");
    for row in [&day, &week["days"][0]] {
        assert_eq!(tasks(row), ["gate:demo:tool"], "{row}");
        let end = row["schedule"][0]["end"].as_str().unwrap();
        assert_eq!(&end[11..16], "09:15");
    }
    assert_eq!(next_step()["kind"], "gate");
    for time in ["09:01", "09:15", "10:00"] {
        clock(&format!("2026-11-03T{time}:00+00:00"));
        assert_ne!(next_step()["kind"], "gate", "{time}");
    }
    project(&["set", "demo", "--event-on", "2026-11-03"]);
    assert_ne!(next_step()["kind"], "gate");
}

#[test]
fn a_prep_project_starts_with_four_open_gates_and_a_plain_one_has_none() {
    let w = world();
    add("demo", "2026-11-03");
    project(&["add", "plain"]);
    let demo = prep(&w, "demo");
    let rows = demo["gates"].as_array().unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r["gate"].as_str().unwrap()).collect();
    assert_eq!(names, ["tool", "links", "questions", "quiz"]);
    assert_eq!(demo["done"], 0);
    assert_eq!(demo["total"], 4);
    assert_eq!(demo["ready"], false);
    assert_eq!(demo["event_on"], "2026-11-03");
    for row in rows {
        let fix = row["fix"].as_str().unwrap();
        assert!(fix.starts_with("careerbrew work project "), "{fix}");
    }
    assert_eq!(prep(&w, "plain"), Value::Null);
    let watched = projects::watch_list(&w.root).unwrap();
    let plain = watched.iter().find(|p| p["name"] == "plain").unwrap();
    assert_eq!(plain.get("prep"), None, "{plain}");
}
