//! `GET /api/week` and the planner focus blocks answer with Python's bytes (#1256). The files under
//! `week_view/expected/` are what `server.view` printed for the made-up home
//! under `week_view/home/` at `PIN`. Synthetic data only.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use std::fs;
use std::path::{Path, PathBuf};

/// A Friday, so the week covers a weekend and the Monday after it.
const PIN: &str = "2026-11-20T09:20";

/// The requests, in the order of the expected files.
const TARGETS: &[&str] = &[
    "/api/week",
    "/api/week?days=1",
    "/api/week?days=5",
    "/api/week?days=14",
    "/api/week?days=99&x=1",
    "/api/week?days=-3",
    "/api/focus/today",
    "/api/focus/week",
    "/api/focus/month",
    "/api/focus/tomorrow",
];

fn here() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/week_view")
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// One GET through the front, as the browser sends it; None when forwarded.
fn get(state: &State, target: &str) -> Option<(String, String)> {
    let request = Request {
        method: "GET".into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:8765".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    match state.handle(&request, b"") {
        Outcome::Answer(answer) => {
            assert_eq!(answer.status, 200, "{target}");
            let mark = answer.header("X-Careerbrew-Cache").unwrap().to_owned();
            Some((mark, String::from_utf8(answer.body).unwrap()))
        }
        Outcome::Forward(step) => {
            assert!(["rust-17", "rust-09"].contains(&step), "{target}");
            None
        }
    }
}

/// The request is forwarded while `file` holds `text`.
fn forwards(state: &State, data: &Path, file: &str, text: &str) {
    let path = data.join(file);
    let before = fs::read(&path).unwrap();
    fs::write(&path, text).unwrap();
    assert_eq!(get(state, "/api/week"), None, "{file}: {text}");
    fs::write(path, before).unwrap();
}

/// One test: the view reads the data folder from the process environment.
#[test]
fn the_week_answers_as_python() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let home = dir.path().join("home");
    copy(&here().join("home"), &data);
    fs::create_dir_all(&home).unwrap();
    fs::copy(here().join("cal.ics"), home.join("cal.ics")).unwrap();
    std::env::set_var("HOME", &home);
    std::env::set_var("CAREERBREW_HOME", &data);
    std::env::set_var("CAREERBREW_NOW", PIN);
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("TZ", "UTC");
    std::env::remove_var("CAREERBREW_EXTRA_KNOWLEDGE");
    std::env::remove_var("CAREERBREW_NATIVE_REPO");
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist");
    let ctx = Context::from_env().unwrap();
    let state = State::new(ctx, 8765, Some("synthetic".into()), dist);

    for (i, target) in TARGETS.iter().enumerate() {
        let file = here().join(format!("expected/{i}.json"));
        let want = fs::read_to_string(file).unwrap();
        let (mark, body) = get(&state, target).unwrap_or_else(|| panic!("{target} was forwarded"));
        assert_eq!(mark, "miss", "{target}");
        assert_eq!(body, want.trim_end(), "{target}");
        assert_eq!(get(&state, target), Some(("hit".into(), body)), "{target}");
    }
    // Forms Python reads or rejects itself.
    for target in [
        "/api/week?days=x",
        "/api/week?days=%35",
        "/api/week?days=+5",
    ] {
        assert_eq!(get(&state, target), None, "{target}");
    }
    // Inputs the port does not serve, each after a changed file.
    forwards(&state, &data, "settings.yaml", "selected_team: synthetic\n");
    forwards(&state, &data, "settings.yaml", "ladder: missing\n");
    forwards(
        &state,
        &data,
        "work/tasks.yaml",
        "tasks:\n- {id: a, title: A, links: [1]}\n",
    );
    // A missing calendar is a note, and Python logs an event for it.
    forwards(
        &state,
        &data,
        "day/calendars.yaml",
        "calendars:\n- {kind: ics, path: '~/none.ics'}\n",
    );
}
