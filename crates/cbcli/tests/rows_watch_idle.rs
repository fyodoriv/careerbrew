//! The live-view list (#2075), and a watcher
//! turn with no new data, which moves no version (#2088).
mod port_home;

use careerbrew_web::http::Request;
use careerbrew_web::server::Outcome;
use careerbrew_web::version::{cache_version, files_version, CHANGE_DIRS};
use careerbrew_web::version::{CHANGE_SKIP, CHANGE_SKIP_PREFIXES};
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
const TODAY: &str = "2026-10-19";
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

fn native(home: &Home, args: &[&str]) -> String {
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let env = [
        ("CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap()),
        ("CAREERBREW_NOTIFY", "off"),
    ];
    let (code, out, err) = home.run_with(NOW, &env, args);
    assert_eq!(code, 0, "{args:?}: {out}{err}");
    out
}

/// Check the reported additions separately from the saved daily total.
fn turn(home: &Home, expected_added: usize) -> usize {
    let out = native(home, &["day", "watch", "once"]);
    assert!(
        out.starts_with(&format!("cycle: {expected_added} new result(s), ")),
        "{out}"
    );
    home.read("day/2026-10-19.jsonl").lines().count()
}

fn age_log(home: &Home, log: &str) {
    fs::File::open(home.data.join(log))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
}

#[test]
fn a_quiet_retry_finishes_the_log_after_the_result_was_saved() {
    // Intentional difference from Python (#3212). Recreate the disk state
    // after the result commit but before the daily log replacement.
    let home = Home::new(&[]);
    native(&home, &["start", "--no-watch", "--no-web"]);
    home.write("work/tasks.yaml", TASKS);
    let log = "day/log-2026-10-19.md";
    home.write(log, "# Earlier log\n");
    age_log(&home, log);
    let title = "Shipped synthetic search";
    home.write("work/evidence.jsonl", &note("note:a", title));
    let row = serde_json::json!({
        "id": "note:a", "kind": "note", "title": title, "origin": "user",
        "at": "2026-10-19T08:20:00Z", "source": "evidence"
    });
    home.write("day/2026-10-19.jsonl", &format!("{row}\n"));
    assert_eq!(turn(&home, 0), 1);
    assert_eq!(home.read(log).matches(title).count(), 1);
    let before = versions(&home);
    assert_eq!(turn(&home, 0), 1);
    assert_eq!(versions(&home), before);
}

#[test]
fn a_pivot_that_leaves_the_log_unchanged_rebuilds_only_once() {
    let home = Home::new(&[]);
    native(&home, &["start", "--no-watch", "--no-web"]);
    home.write("work/tasks.yaml", TASKS);
    let log = "day/log-2026-10-19.md";
    home.write("day/2026-10-19.jsonl", "");
    home.write(log, "# Earlier log\n");
    age_log(&home, log);
    assert_eq!(turn(&home, 0), 0);
    let saved = home.read(log);
    age_log(&home, log);
    home.write(
        "day/2026-10-19.jsonl",
        "{\"id\":\"pivot:a\",\"kind\":\"pivot\",\"title\":\"Synthetic pivot\"}\n",
    );
    let rebuilds = || home.read("logs/events.jsonl").matches("day.log").count();
    let before = rebuilds();
    assert_eq!(turn(&home, 0), 1);
    assert_eq!(home.read(log), saved);
    assert_eq!(rebuilds(), before + 1);
    assert_eq!(turn(&home, 0), 1);
    assert_eq!(rebuilds(), before + 1);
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
    let results = turn(&home, 1);
    assert_eq!(results, 1, "the note is the only result of today");

    let before = versions(&home);
    assert_eq!(turn(&home, 0), results);
    assert_eq!(versions(&home), before, "an idle turn");

    home.write("day/cursors.json", "{}");
    let before = versions(&home);
    assert_eq!(turn(&home, 0), results);
    assert_eq!(versions(&home), before, "every source due");

    let second = note("note:b", "Fix the synthetic flaky test");
    home.write("work/evidence.jsonl", &(first + &second));
    home.write("day/cursors.json", "{}");
    let before = versions(&home);
    assert_eq!(turn(&home, 1), results + 1);
    let after = versions(&home);
    assert_ne!(after.0, before.0, "the live views see the new result");
    assert_ne!(after.1, before.1, "the cached views see the new result");
}

/// A feed ask to you at `time` of today: a notification and no result row.
fn ask(home: &Home, id: &str, time: &str) {
    let file = home.base.join("events.jsonl");
    let event = serde_json::json!({"id": id, "source": "acme", "kind": "dm",
        "at": format!("2026-10-19T{time}:00"), "title": "Ask", "to_me": true});
    fs::write(&file, format!("{event}\n")).unwrap();
    native(home, &["work", "feed", "add", file.to_str().unwrap()]);
}

/// The sources that have a saved checkpoint.
fn checkpoints(home: &Home) -> Vec<String> {
    let text = home.read("day/cursors.json");
    let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
    saved.as_object().unwrap().keys().cloned().collect()
}

/// The notification checks in the event log.
fn checks(home: &Home) -> Vec<String> {
    let events = home.read("logs/events.jsonl");
    let rows = events.lines().filter(|line| line.contains("notify.check"));
    rows.map(str::to_owned).collect()
}

fn notices(home: &Home) -> serde_json::Value {
    serde_json::from_str(&home.read("day/notifications.json")).unwrap()
}

/// The same turns with feed notifications on, as the Python fixture has them.
#[test]
fn with_notifications_on_only_news_moves_a_version() {
    let home = Home::new(&[]);
    native(&home, &["start", "--no-watch", "--no-web"]);
    // A start with this setting is still Python's, so it is set after it.
    let settings = home.read("settings.yaml") + "notify_events: true\n";
    home.write("settings.yaml", &settings);
    home.write("work/tasks.yaml", TASKS);
    home.write(
        "work/evidence.jsonl",
        &note("note:a", "Ship the synthetic search"),
    );
    let mut state: serde_json::Value = serde_json::from_str(&home.read("day/watch.json")).unwrap();
    state["state"] = "on".into();
    home.write("day/watch.json", &state.to_string());
    ask(&home, "acme:1", "08:30");
    home.write("day/cursors.json", "{}");
    let results = turn(&home, 1);
    assert_eq!(results, 1, "the note is the only result of today");
    assert_eq!(notices(&home)["items"].as_array().unwrap().len(), 1);

    let before = versions(&home);
    assert_eq!(turn(&home, 0), results);
    assert_eq!(versions(&home), before, "an idle turn");

    let due = checkpoints(&home);
    assert!(!due.is_empty());
    home.write("day/cursors.json", "{}");
    let before = versions(&home);
    assert_eq!(turn(&home, 0), results);
    assert_eq!(versions(&home), before, "every source due");
    assert_eq!(checkpoints(&home), due, "the due sources ran");

    ask(&home, "acme:2", "08:45");
    let before = versions(&home);
    assert_eq!(turn(&home, 0), results, "an ask is no result row");
    let after = versions(&home);
    assert_ne!(after.0, before.0, "the live views see the new notification");
    assert_ne!(
        after.1, before.1,
        "the cached views see the new notification"
    );
    assert_eq!(notices(&home)["items"].as_array().unwrap().len(), 2);

    // A notification of an older version has none of the three fields.
    let mut old = notices(&home);
    for row in old["items"].as_array_mut().unwrap() {
        row.as_object_mut().unwrap().retain(|name, _| {
            !["held_refs", "pending_refs", "snoozed_until_by_ref"].contains(&name.as_str())
        });
    }
    home.write(
        "day/notifications.json",
        &serde_json::to_string_pretty(&old).unwrap(),
    );
    let before = versions(&home);
    let saved = home.read("day/notifications.json");
    let seen = checks(&home).len();
    assert_eq!(turn(&home, 0), results);
    assert_eq!(versions(&home), before, "a legacy notification");
    assert_eq!(home.read("day/notifications.json"), saved);
    let fresh = checks(&home).split_off(seen);
    assert_eq!(fresh.len(), 1, "{fresh:?}");
    assert!(!fresh[0].contains("\"off\""), "the check ran: {fresh:?}");
}

/// The cached views and the Dashboard blocks of the web front.
const CACHED: &[&str] = &[
    "/api/today",
    "/api/focus",
    "/api/feed/asks",
    "/api/week",
    "/api/daylog",
    "/api/work",
    "/api/work/projects",
    "/api/priority",
    "/api/agents",
    "/api/jobs",
    "/api/jobs/search",
    "/api/actions",
    "/api/focus/now",
    "/api/focus/today",
    "/api/focus/week",
    "/api/focus/month",
    "/api/focus/quarter",
    "/api/focus/year",
    "/api/focus/company",
    "/api/focus/tomorrow",
    "/api/focus/stale",
];

/// Sets the read time before the write time, so the next read moves it
/// (`relatime`).
fn unread(path: &Path) {
    let times = fs::FileTimes::new()
        .set_accessed(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000));
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_times(times).unwrap();
}

fn was_read(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).unwrap().atime() != 1000
}

// The Day Log route launches the native CLI beside the web executable.
fn ran_beside_native_cli(case: &str) -> bool {
    const CHILD: &str = "CAREERBREW_TEST_WATCH_IDLE_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return false;
    }
    let bin = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let front = bin.path().join("front");
    std::fs::hard_link(std::env::current_exe().unwrap(), &front).unwrap();
    std::fs::hard_link(
        env!("CARGO_BIN_EXE_careerbrew-native"),
        bin.path().join("careerbrew-native"),
    )
    .unwrap();
    let out = std::process::Command::new(front)
        .args(["--exact", case, "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{said}{err}"
    );
    true
}

/// A file that the versions skip must be no input of a cached or live view:
/// the view would show stale data.
#[test]
fn no_cached_or_live_view_reads_a_file_the_versions_skip() {
    if !cfg!(target_os = "linux") {
        return; // Only Linux moves the read time on each read after it is reset.
    }
    if ran_beside_native_cli("no_cached_or_live_view_reads_a_file_the_versions_skip") {
        return;
    }
    let home = Home::new(&[]);
    native(&home, &["start", "--no-watch", "--no-web"]);
    home.write("work/tasks.yaml", TASKS);
    home.write(
        "work/evidence.jsonl",
        &note("note:a", "Ship the synthetic search"),
    );
    let mut state: serde_json::Value = serde_json::from_str(&home.read("day/watch.json")).unwrap();
    state["state"] = "on".into();
    home.write("day/watch.json", &state.to_string());
    home.write("day/cursors.json", "{}");
    turn(&home, 1);
    // The feed's folder exists on a real home with sources.
    fs::create_dir_all(home.data.join("work/feed")).unwrap();
    // Every skipped name, as a file in every folder of the data root: the
    // versions skip by name at any depth. `logs/` is not watched at all.
    let names = CHANGE_SKIP
        .iter()
        .map(|name| (*name).to_owned())
        .chain(
            CHANGE_SKIP_PREFIXES
                .iter()
                .map(|prefix| format!("{prefix}{TODAY}.json")),
        )
        .collect::<Vec<_>>();
    let mut folders = vec![home.data.clone()];
    let mut skipped = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() && entry.path() != home.data.join("logs") {
                folders.push(entry.path());
            }
        }
        for name in &names {
            let file = folder.join(name);
            if !file.exists() {
                fs::write(&file, "{}").unwrap();
            }
            skipped.push(file);
        }
    }
    // A shown draft of another day is an input of no view.
    for prefix in CHANGE_SKIP_PREFIXES {
        let other = home.data.join(format!("day/{prefix}2026-10-18.json"));
        fs::write(&other, "{}").unwrap();
        skipped.push(other);
    }
    // The Day Log compares the draft it showed today before it writes it again
    // (`pm_learn::remember`): a writer's own file is no input, as in the Python
    // test. The test below proves that its content does not reach the answer.
    let own = home.data.join(format!("day/pm-shown-{TODAY}.json"));
    for folder in ["work", "work/feed", "day"] {
        let file = home.data.join(folder).join("cursors.json");
        assert!(skipped.contains(&file), "{}", file.display());
    }
    let live = live_paths();
    let paths = CACHED
        .iter()
        .map(|path| (*path).to_owned())
        .chain(live.into_iter().filter(|path| !path.ends_with('/')))
        .collect::<BTreeSet<_>>();
    let input = home.data.join("work/tasks.yaml");
    skipped.iter().for_each(|path| unread(path));
    unread(&input);
    for path in &paths {
        let (status, body) = home.get(NOW, path).expect(path);
        assert_eq!(status, 200, "{path}: {body}");
        for file in &skipped {
            if path == "/api/daylog" && *file == own {
                unread(file);
                continue;
            }
            assert!(!was_read(file), "{path} reads {}", file.display());
        }
    }
    assert!(was_read(&input), "a read moves the read time");
}

/// The answer of a native route, with its cache mark.
fn answered(home: &Home, path: &str) -> (u16, Option<String>, serde_json::Value) {
    let request = Request {
        method: "GET".into(),
        target: path.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
        ],
        http09: false,
    };
    let Outcome::Answer(response) = home.front(NOW).handle(&request, b"") else {
        panic!("{path} is not native");
    };
    let mark = response.header("X-Careerbrew-Cache").map(str::to_owned);
    let body = serde_json::from_slice(&response.body)
        .unwrap_or_else(|error| panic!("{path} gave no JSON: {error}"));
    (response.status, mark, body)
}

#[test]
fn every_live_route_with_an_argument_is_a_cached_view() {
    if ran_beside_native_cli("every_live_route_with_an_argument_is_a_cached_view") {
        return;
    }
    let home = Home::new(&[]);
    native(&home, &["start", "--no-watch", "--no-web"]);
    let prefixes = live_paths()
        .into_iter()
        .filter(|path| path.ends_with('/'))
        .collect::<Vec<_>>();
    assert!(!prefixes.is_empty());
    for prefix in prefixes {
        let cached = CACHED
            .iter()
            .filter(|path| path.starts_with(&prefix))
            .collect::<Vec<_>>();
        assert!(!cached.is_empty(), "{prefix}");
        for path in cached {
            let (status, mark, body) = answered(&home, path);
            assert_eq!(status, 200, "{path}: {body}");
            assert_eq!(mark.as_deref(), Some("miss"), "{path} is not cached");
        }
    }
}

#[test]
fn the_shown_draft_on_disk_is_no_input_of_the_day_log() {
    if ran_beside_native_cli("the_shown_draft_on_disk_is_no_input_of_the_day_log") {
        return;
    }
    let home = Home::new(&[]);
    native(&home, &["start", "--no-watch", "--no-web"]);
    home.write("work/tasks.yaml", TASKS);
    let shown = format!("day/pm-shown-{TODAY}.json");
    home.write(
        &shown,
        r#"{"raw": "First raw draft", "shown": "First draft"}"#,
    );
    let (status, _, first) = answered(&home, "/api/daylog");
    assert_eq!(status, 200, "{first}");
    home.write(
        &shown,
        r#"{"raw": "Other raw draft", "shown": "Other draft"}"#,
    );
    let (status, _, second) = answered(&home, "/api/daylog");
    assert_eq!(status, 200, "{second}");
    assert_eq!(second, first, "the answer follows the draft on disk");
}
