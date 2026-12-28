//! Issue #3145: a late evening counts for the day in the zone of the data folder.
//! Every record here is synthetic.
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Home {
    _dir: tempfile::TempDir,
    home: PathBuf,
    data: PathBuf,
}

fn home(zone: &str) -> Home {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let out = Home {
        home: root.join("home"),
        data: root.join("data"),
        _dir: dir,
    };
    fs::create_dir_all(&out.home).unwrap();
    put(&out.data, ".plaintext", "");
    put(
        &out.data,
        "settings.yaml",
        &format!("timezone: {zone}\nrun_pages: false\n"),
    );
    out
}

fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn run(h: &Home, now: &str, args: &[&str]) -> (Option<i32>, String) {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .env_clear()
        .current_dir(&repo)
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &h.home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&h.data),
        )
        .env("CAREERBREW_KEY_FILE", h.home.join("key"))
        .env("CAREERBREW_NATIVE_REPO", &repo)
        .env("CAREERBREW_NATIVE_PYTHON", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .args(args)
        .output()
        .unwrap();
    (
        output.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    )
}

fn answer(h: &Home, now: &str, args: &[&str]) -> Value {
    let (code, out) = run(h, now, args);
    assert_eq!(code, Some(0), "{args:?}: {out}");
    serde_json::from_str(&out).unwrap_or_else(|error| panic!("{error}: {out}"))
}

// Case 3: 00:30 in Kolkata is still the day before in UTC.
#[test]
fn a_start_after_local_midnight_is_an_active_day() {
    let h = home("Asia/Kolkata");
    put(
        &h.data,
        "day/work-2027-01-01.json",
        r#"{"start":{"at":"2026-12-31T19:00:00Z"}}"#,
    );
    let (code, out) = run(&h, "2027-01-01T01:00:00", &["day", "active"]);
    assert_eq!(code, Some(0), "{out}");
}

// Case 4: a goal set on 1 December local time rises on 1 January, not before.
#[test]
fn the_growth_target_waits_for_a_full_local_month() {
    let h = home("Asia/Kolkata");
    put(&h.data, "machine.yaml", "role: corporate\n");
    put(
        &h.data,
        "goals.yaml",
        "queue:\n- id: g1\n  kind: grow\n  title: Grow into AI engineering\n  topics: [ai engineering]\n  minutes_per_day: 30\n  set_at: '2026-11-30T19:00:00+00:00'\n",
    );
    let target =
        |now: &str| answer(&h, now, &["work", "growth", "--json"])["share"]["target"].clone();
    assert_eq!(target("2026-12-31T12:00:00"), 10);
    assert_eq!(target("2027-01-01T12:00:00"), 20);
}

fn project(h: &Home) -> Value {
    let yaml = fs::read_to_string(h.data.join("work/projects.yaml")).unwrap();
    careerbrew_setup::value::yaml_read(&yaml).unwrap()["projects"]["alpha"].clone()
}

// Case 6: 09:00 in Auckland is still the year before in UTC.
#[test]
fn an_archived_project_records_the_local_day() {
    let h = home("Pacific/Auckland");
    let now = "2027-01-01T09:00:00";
    let (code, out) = run(&h, now, &["work", "project", "add", "alpha"]);
    assert_eq!(code, Some(0), "{out}");
    let (code, out) = run(&h, now, &["work", "project", "archive", "alpha"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(project(&h)["status_since"], "2027-01-01");
    assert_eq!(project(&h)["archived_at"], "2026-12-31T20:00:00+00:00");
}

// Case 6: an older record has `archived_at` and no `status_since`.
#[test]
fn an_older_archive_stamp_reads_as_its_local_day() {
    let h = home("Pacific/Auckland");
    put(
        &h.data,
        "work/projects.yaml",
        "projects:\n  alpha:\n    title: Alpha\n    archived_at: '2026-12-31T20:00:00+00:00'\n",
    );
    let (code, out) = run(
        &h,
        "2027-02-01T09:00:00",
        &["work", "project", "archive", "alpha"],
    );
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(project(&h)["status_since"], "2027-01-01");
}

// Case 8: the computer is on UTC, careerbrew is set to Auckland.
#[test]
fn day_start_recalls_a_memory_file_of_the_last_local_workday() {
    let h = home("Pacific/Auckland");
    put(&h.data, "day/handoff-2026-12-31.json", r#"{"items":[]}"#);
    let memory = h.home.join(".claude/projects/demo/memory");
    // 00:30 on 31 December and 23:30 on 30 December in Auckland.
    for (name, at) in [
        ("kept.md", "2026-12-30T11:30:00Z"),
        ("earlier.md", "2026-12-30T10:30:00Z"),
    ] {
        put(&memory, name, "x\n");
        let at = chrono::DateTime::parse_from_rfc3339(at).unwrap();
        fs::File::options()
            .write(true)
            .open(memory.join(name))
            .unwrap()
            .set_modified(at.into())
            .unwrap();
    }
    let body = answer(
        &h,
        "2027-01-01T09:00:00",
        &["day", "start", "--gate", "--json"],
    );
    assert_eq!(
        body["memory"],
        json!(["~/.claude/projects/demo/memory/kept.md"])
    );
}

// Case 9: 20:30 on 31 December in Toronto is 1 January in UTC.
#[test]
fn the_field_report_starts_on_the_local_day() {
    let h = home("America/Toronto");
    put(
        &h.data,
        "logs/events.jsonl",
        "{\"event\":\"cli.run\",\"command\":\"day.log\",\"status\":\"ok\",\"saves\":\"day_log\",\"ms\":100,\"ts\":\"2027-01-01T01:30:00Z\"}\n",
    );
    let body = answer(&h, "2026-12-31T21:00:00", &["metrics", "field", "--json"]);
    assert_eq!(body["since"], "2026-12-31");
}

// Case 5: two numbers typed an hour apart over local midnight are two days.
// The web API is the owner's view: it shows users. nextest runs each test in
// its own process, so these variables reach no other test.
#[test]
fn the_indie_board_shows_a_change_over_local_midnight() {
    use careerbrew_web::server::{Outcome, State};
    let h = home("America/Toronto");
    put(
        &h.data,
        "indie/bets.yaml",
        "bets:\n  alpha:\n    path: /nonexistent/synthetic-indie-alpha\n    state: active\n    deadline: '2027-03-01'\n    goal: Publish a sample\n",
    );
    put(
        &h.data,
        "indie/facts.jsonl",
        concat!(
            "{\"bet\":\"alpha\",\"field\":\"users\",\"source\":\"typed\",\"at\":\"2027-01-01T04:30:00+00:00\",\"value\":100}\n",
            "{\"bet\":\"alpha\",\"field\":\"users\",\"source\":\"typed\",\"at\":\"2027-01-01T05:30:00+00:00\",\"value\":120}\n",
        ),
    );
    std::env::set_var("HOME", &h.home);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&h.data),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", h.home.join("key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", "2027-01-01T01:00:00");
    std::env::set_var("DO_NOT_TRACK", "1");
    let state = State::new(
        careerbrew_vault::transfer::Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        h.home.join("dist"),
    );
    let request = careerbrew_web::http::Request {
        method: "GET".into(),
        target: "/api/indie".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    let Outcome::Answer(got) = state.handle(&request, b"") else {
        panic!("the Indie board handed over");
    };
    let body: Value = serde_json::from_slice(&got.body).unwrap();
    assert_eq!(got.status, 200, "{body}");
    let users = &body["projects"][0]["users"];
    assert_eq!(users["change_pct"].as_f64(), Some(20.0), "{body}");
}
