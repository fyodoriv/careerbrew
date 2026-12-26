//! `tests/unit/test_watch_idle.py`: the live-view list (#2075), and a watcher
//! turn with no new data, which moves no version (#2088).
mod port_home;

use careerbrew_web::version::{cache_version, files_version, CHANGE_DIRS};
use port_home::Home;
use regex::Regex;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// API paths of the web app's live views:
/// `useData(api.<name>, ..., { live: true })` in `web/src`.
fn live_paths() -> BTreeSet<String> {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src");
    let used = Regex::new(r"useData(?:<\w+>)?\((?:\(\) => )?api\.(\w+)\b[^;\n]*\{ live: true[ ,}]")
        .unwrap();
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(&web).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "ts" || e == "tsx") {
            let text = fs::read_to_string(path).unwrap();
            names.extend(used.captures_iter(&text).map(|c| c[1].to_owned()));
        }
    }
    let api = fs::read_to_string(web.join("api.ts")).unwrap();
    names
        .iter()
        .map(|name| {
            let path = Regex::new(&format!(
                r#"(?m)^\s+{name}: (?:\([^)]*\) => call|view)<.*?>\(["`](/api/[\w/-]+)"#
            ))
            .unwrap();
            let found = path.captures(&api);
            found.unwrap_or_else(|| panic!("api.{name} has no /api/ path"))[1].to_owned()
        })
        .collect()
}

#[test]
fn the_live_view_list_is_read_from_the_web_app() {
    let live = live_paths();
    for path in [
        "/api/today",
        "/api/week",
        "/api/focus/",
        "/api/feed/asks",
        "/api/notifications",
        "/api/daylog",
        "/api/inbox",
        "/api/standup",
    ] {
        assert!(live.contains(path), "{path}: {live:?}");
    }
}

const NOW: &str = "2026-10-19T09:00:00";
const TASKS: &str =
    "tasks:\n- id: t1\n  title: Synthetic follow-up\n  status: open\n  source: user\n";

/// The live views' signal (`/api/changes`) and the response cache's key.
fn versions(home: &Home) -> (String, String) {
    (
        files_version(&home.data, CHANGE_DIRS),
        cache_version(&home.data),
    )
}

/// An evidence row of today, as a saved note is.
fn note(id: &str, title: &str) -> String {
    format!("{{\"at\": \"2026-10-19T08:20:00Z\", \"id\": \"{id}\", \"kind\": \"note\", \"origin\": \"user\", \"tags\": [], \"title\": \"{title}\"}}\n")
}

fn native(home: &Home, args: &[&str]) {
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let env = [
        ("CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap()),
        ("CAREERBREW_NOTIFY", "off"),
    ];
    let (code, out, err) = home.run_with(NOW, &env, args);
    assert_eq!(code, 0, "{args:?}: {out}{err}");
}

/// One native watcher turn, then the number of saved results of the day.
fn turn(home: &Home) -> usize {
    native(home, &["day", "watch", "once"]);
    home.read("day/2026-10-19.jsonl").lines().count()
}

#[test]
fn an_idle_turn_moves_no_version_and_a_new_result_moves_both() {
    // A home after a start, with work, the watcher on and one note of today.
    let home = Home::new(&[]);
    native(&home, &["start", "--no-watch", "--no-web"]);
    home.write("work/tasks.yaml", TASKS);
    let first = note("note:a", "Ship the synthetic search");
    home.write("work/evidence.jsonl", &first);
    let mut state: serde_json::Value = serde_json::from_str(&home.read("day/watch.json")).unwrap();
    state["state"] = "on".into();
    home.write("day/watch.json", &state.to_string());
    // As after an hour: every source is due.
    home.write("day/cursors.json", "{}");
    let results = turn(&home);
    assert!(results > 0, "the note is a result of today");

    let before = versions(&home);
    assert_eq!(turn(&home), results);
    assert_eq!(versions(&home), before, "an idle turn");

    home.write("day/cursors.json", "{}");
    let before = versions(&home);
    assert_eq!(turn(&home), results);
    assert_eq!(versions(&home), before, "every source due");

    let second = note("note:b", "Fix the synthetic flaky test");
    home.write("work/evidence.jsonl", &(first + &second));
    home.write("day/cursors.json", "{}");
    let before = versions(&home);
    assert!(turn(&home) > results);
    let after = versions(&home);
    assert_ne!(after.0, before.0, "the live views see the new result");
    assert_ne!(after.1, before.1, "the cached views see the new result");
}

/// A started home with one open task and the watcher on.
fn watching() -> Home {
    let home = Home::new(&[]);
    native(&home, &["start", "--no-watch", "--no-web"]);
    home.write("work/tasks.yaml", TASKS);
    let mut state: serde_json::Value = serde_json::from_str(&home.read("day/watch.json")).unwrap();
    state["state"] = "on".into();
    home.write("day/watch.json", &state.to_string());
    home
}

/// The rows the last cycle added, as the watcher saved them.
fn added(home: &Home) -> u64 {
    let state: serde_json::Value = serde_json::from_str(&home.read("day/watch.json")).unwrap();
    state["last_cycle"]["added"].as_u64().unwrap()
}

/// True when any object in `value` has this `kind`.
fn has_kind(value: &serde_json::Value, kind: &str) -> bool {
    match value {
        serde_json::Value::Array(items) => items.iter().any(|item| has_kind(item, kind)),
        serde_json::Value::Object(map) => {
            value["kind"] == kind || map.values().any(|item| has_kind(item, kind))
        }
        _ => false,
    }
}

/// `test_watcher_cycle_with_new_rows_rebuilds_log_and_inbox`.
#[test]
fn a_cycle_with_a_new_row_rebuilds_the_log_and_the_inbox() {
    let home = watching();
    home.write(
        "work/evidence.jsonl",
        &note("pr:9", "Ship the export").replace("\"note\"", "\"pr\""),
    );
    home.write("day/cursors.json", "{}");
    native(&home, &["day", "watch", "once"]);
    assert_eq!(added(&home), 1);
    let log = home.read("day/log-2026-10-19.md");
    assert!(log.contains("Ship the export"), "{log}");
    let inbox: serde_json::Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
    assert!(has_kind(&inbox, "impact"), "{inbox}");
}

/// `test_watcher_settles_when_evidence_stored_an_id_twice`: one rebuild for
/// the corrected row, then the watcher adds nothing.
#[test]
fn a_cycle_settles_when_the_evidence_holds_an_id_twice() {
    let home = watching();
    home.write(
        "work/connectors.yaml",
        "connectors:\n- kind: github\n  token: env:CB_T\n  user: me\n",
    );
    let stale = note("github:reviews-2026-10-19", "Reviewed 1411 pull requests")
        .replace("\"note\"", "\"github\"");
    home.write("work/evidence.jsonl", &stale.repeat(2));
    home.write("day/2026-10-19.jsonl", &stale);
    let fixtures = tempfile::tempdir().unwrap();
    let api = fixtures.path().join("api.github.com");
    fs::create_dir_all(&api).unwrap();
    let search = serde_json::json!({"total_count": 1, "items": [{
        "id": 7, "number": 7, "title": "Synthetic 7", "created_at": "2026-10-10T10:00:00Z",
        "state": "open", "html_url": "https://github.example.test/o/r/pull/7",
        "repository_url": "https://api.github.com/repos/o/r"}]});
    fs::write(api.join("search_issues.json"), search.to_string()).unwrap();
    let review =
        serde_json::json!([{"user": {"login": "me"}, "submitted_at": "2026-10-19T08:00:00Z"}]);
    fs::write(
        api.join("repos_o_r_pulls_7_reviews.json"),
        review.to_string(),
    )
    .unwrap();

    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let env = [
        ("CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap()),
        ("CAREERBREW_NOTIFY", "off"),
        (
            "CAREERBREW_HTTP_FIXTURES",
            fixtures.path().to_str().unwrap(),
        ),
        ("CB_T", "x"),
    ];
    let mut cycles = Vec::new();
    for _ in 0..3 {
        home.write("day/cursors.json", "{}");
        let (code, out, err) = home.run_with(NOW, &env, &["day", "watch", "once"]);
        assert_eq!(code, 0, "{out}{err}");
        cycles.push(added(&home));
    }
    assert_eq!(cycles, [1, 0, 0]);
    for file in ["work/evidence.jsonl", "day/2026-10-19.jsonl"] {
        let text = home.read(file);
        let reviews = text.lines().filter(|line| line.contains("github:reviews-"));
        let titles: Vec<String> = reviews
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .map(|row| row["title"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(titles, ["Reviewed 1 pull requests"], "{file}: {text}");
    }
}
