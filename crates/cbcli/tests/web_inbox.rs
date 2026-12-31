//! `careerbrew-native __web-inbox` answers, writes and logs as `server.post`
//! does (#1280). `tests/oracles/record_web_inbox.py` records the Python side.
//! Synthetic data only.

#[cfg(target_os = "linux")]
#[path = "common/lock_probe.rs"]
mod lock_probe;
#[path = "common/study_proposals.rs"]
mod study_proposals;
use serde_json::{json, Map, Value};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

const FIXTURE: &str = include_str!("fixtures/web_inbox.json");
/// The exit code that hands a request to Python.
const FORWARD: i32 = 64;

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

struct Home {
    dir: tempfile::TempDir,
    now: String,
}

impl Home {
    fn new(record: &Value, name: &str) -> Self {
        let home = Self {
            dir: tempfile::tempdir().unwrap(),
            now: record["now"].as_str().unwrap().to_owned(),
        };
        for folder in ["data", "home", "keys", "tmp"] {
            std::fs::create_dir_all(home.dir.path().join(folder)).unwrap();
        }
        for (file, text) in record["homes"][name]["files"].as_object().unwrap() {
            home.write(file, text.as_str().unwrap());
        }
        home
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.data().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn command(&self, path: &str) -> Command {
        self.native(&["__web-inbox", path])
    }

    fn native(&self, args: &[&str]) -> Command {
        let root = self.dir.path();
        let zone = std::env::var("CAREERBREW_TEST_ZONE").unwrap_or_else(|_| "UTC".into());
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command
            .args(args)
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env_clear()
            .env("HOME", root.join("home"))
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.data()),
            )
            .env("TMPDIR", root.join("tmp"))
            .env("CAREERBREW_KEY_FILE", root.join("keys/backup.key"))
            .env("CAREERBREW_EVENTS", "on")
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("CAREERBREW_NOW", &self.now)
            .env("DO_NOT_TRACK", "1")
            .env("TZ", zone)
            .env("LC_ALL", "C")
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let http = root.join("home/http");
        if http.is_dir() {
            command.env("CAREERBREW_HTTP_FIXTURES", http);
            command.env("SYNTHETIC_OUTLOOK", "synthetic-calendar");
        }
        command
    }

    /// A running request with `body` written to its stdin.
    fn start(&self, path: &str, body: &Value) -> Child {
        let mut child = self.command(path).spawn().unwrap();
        let mut pipe = child.stdin.take().unwrap();
        pipe.write_all(body.to_string().as_bytes()).unwrap();
        child
    }

    fn post(&self, path: &str, body: &Value) -> Output {
        finish(self.start(path, body), path)
    }

    /// Every data file but the event log and the lock files.
    fn files(&self) -> Value {
        fn walk(root: &Path, folder: &Path, found: &mut Map<String, Value>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned();
                if path.is_dir() {
                    if name != "logs" {
                        walk(root, &path, found);
                    }
                } else if !name.ends_with(".lock") {
                    found.insert(name, json!(std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        let mut found = Map::new();
        walk(&self.data(), &self.data(), &mut found);
        Value::Object(found)
    }

    fn events(&self) -> Value {
        let text =
            std::fs::read_to_string(self.data().join("logs/events.jsonl")).unwrap_or_default();
        let rows = text.lines().map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            for key in ["ts", "ms", "v"] {
                row.as_object_mut().unwrap().remove(key);
            }
            row
        });
        Value::Array(rows.collect())
    }
}

/// The draft's save time comes from the file clock, so no record holds it.
fn still(body: &str) -> String {
    const KEY: &str = "\"updated_at\": \"";
    let mut parts = body.split(KEY);
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let rest = part.find('"').map_or("", |at| &part[at..]);
        out = format!("{out}{KEY}<saved>{rest}");
    }
    out
}

/// A request takes under a second. A longer one is stuck, most often on a
/// lock that its own process already holds.
const LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The child's output, or a failure that names the request and, on Linux, the
/// files the child holds open and every lock of the machine.
fn finish(child: Child, what: &str) -> Output {
    let id = child.id();
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || sent.send(child.wait_with_output()));
    if let Ok(output) = received.recv_timeout(LIMIT) {
        return output.unwrap();
    }
    let open = std::fs::read_dir(format!("/proc/{id}/fd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = std::fs::read_link(entry.path()).ok()?;
            let inode = std::fs::metadata(entry.path()).ok()?.ino();
            Some(format!("{inode} {}", file.display()))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let locks = std::fs::read_to_string("/proc/locks").unwrap_or_default();
    let _ = Command::new("kill").args(["-9", &id.to_string()]).status();
    panic!("{what} did not end in {LIMIT:?}; child {id}\nopen files:\n{open}\nlocks:\n{locks}");
}

/// The status and the body of a served answer.
fn served(output: &Output) -> (u16, String) {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = String::from_utf8(output.stdout.clone()).unwrap();
    let (status, body) = text.split_once('\n').unwrap();
    (status.parse().unwrap(), still(body.trim_end_matches('\n')))
}

fn forwards(home: &Home, path: &str, body: &Value, why: &str) {
    let before = home.files();
    let output = home.post(path, body);
    assert_eq!(output.status.code(), Some(FORWARD), "{why}: {output:?}");
    assert_eq!(home.files(), before, "{why}");
    assert_eq!(home.events(), json!([]), "{why}");
}

#[test]
fn every_recorded_case_answers_writes_and_logs_as_python() {
    let record = fixture();
    let cases = record["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 15);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let home = Home::new(&record, case["home"].as_str().unwrap());
        let (status, body) = served(&home.post(case["path"].as_str().unwrap(), &case["body"]));
        assert_eq!(json!(status), case["status"], "{name}: {body}");
        assert_eq!(body, case["answer"].as_str().unwrap(), "{name}");
        assert_eq!(home.files(), case["files"], "{name}");
        assert_eq!(home.events(), case["events"], "{name}");
    }
}

/// The ids and the group of the plain home.
fn plain(record: &Value) -> (Vec<String>, String) {
    let home = &record["homes"]["plain"];
    let ids = home["ids"].as_array().unwrap();
    (
        ids.iter()
            .map(|id| id.as_str().unwrap().to_owned())
            .collect(),
        home["group"].as_str().unwrap().to_owned(),
    )
}

#[test]
fn the_second_of_three_members_refuses_before_the_first_is_written() {
    let record = fixture();
    let (ids, group) = plain(&record);
    let home = Home::new(&record, "plain");
    let file = home.data().join("day/inbox.json");
    let mut inbox: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let mut broken = 0;
    for item in inbox["items"].as_array_mut().unwrap() {
        if item["id"] == ids[1].as_str() {
            item["data"].as_object_mut().unwrap().remove("task");
            broken += 1;
        }
    }
    assert_eq!(broken, 1);
    home.write("day/inbox.json", &inbox.to_string());
    let body = json!({"yes": true, "ids": ids[..3]});
    forwards(
        &home,
        &format!("/api/inbox-group/{group}/accept"),
        &body,
        "a member this port cannot read",
    );
    // The first member alone is served, so the refusal is the second one's.
    let (status, _) = served(&home.post(&format!("/api/inbox/{}/accept", ids[0]), &json!({})));
    assert_eq!(status, 200);
}

#[test]
fn an_empty_plugin_lock_allows_native_dismiss() {
    let record = fixture();
    let (ids, _) = plain(&record);
    let home = Home::new(&record, "plain");
    let lock = "{\"plugins\": {}}\n";
    home.write("plugins.lock.json", lock);
    let case = record["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "plain/dismiss")
        .unwrap();
    let (status, body) = served(&home.post(&format!("/api/inbox/{}/dismiss", ids[0]), &json!({})));
    assert_eq!(json!(status), case["status"]);
    assert_eq!(body, case["answer"].as_str().unwrap());
    let mut expected = case["files"].clone();
    expected["plugins.lock.json"] = json!(lock);
    assert_eq!(home.files(), expected);
    assert_eq!(home.events(), case["events"]);
}

#[test]
fn ranked_and_empty_project_accepts_match_python() {
    let record = fixture();
    let cases = record["ranked_accepts"].as_array().unwrap();
    assert_eq!(cases.len(), 2);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let home = Home::new(&record, "plain");
        for (path, content) in case["before"].as_object().unwrap() {
            home.write(path, content.as_str().unwrap());
        }
        let (status, answer) = served(&home.post(case["path"].as_str().unwrap(), &json!({})));
        assert_eq!(json!(status), case["status"], "{name}: {answer}");
        assert_eq!(answer, case["answer"].as_str().unwrap(), "{name}");
        assert_eq!(home.files(), case["files"], "{name}");
        assert_eq!(home.events(), case["events"], "{name}");
    }
}

#[test]
fn accepting_an_attached_source_matches_python() {
    let record = fixture();
    let case: Value =
        serde_json::from_str(include_str!("fixtures/web_inbox_existing_source.json")).unwrap();
    compare_decision(&record, &case);
}

// #816: the untagged review tasks in these plans earn collaboration.
// Compare the full saved text without changing the Python recordings.
fn review_files(case: &Value) -> Value {
    let mut files = case["files"].clone();
    if let Some(plan) = files.get_mut("day/plan-2026-11-20.json") {
        *plan = Value::String(plan.as_str().unwrap().replace(
            "closes promotion gap ;",
            "closes promotion gap collaboration;",
        ));
    }
    files
}

fn compare_decision(record: &Value, case: &Value) {
    let home = Home::new(record, "plain");
    let route = case["route"].as_str().unwrap();
    for (name, text) in case["before"].as_object().unwrap() {
        home.write(name, text.as_str().unwrap());
    }
    for (name, text) in case["home_files"].as_object().into_iter().flatten() {
        let path = home.dir.path().join("home").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text.as_str().unwrap()).unwrap();
    }
    let body = case.get("body").cloned().unwrap_or_else(|| json!({}));
    let (status, answer) = served(&home.post(route, &body));
    assert_eq!(json!(status), case["status"], "{route}");
    assert_eq!(answer, case["answer"].as_str().unwrap(), "{route}");
    assert_eq!(home.files(), review_files(case), "{route}");
    assert_eq!(home.events(), case["events"], "{route}");
}

#[test]
fn decisions_with_open_proposals_match_python() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/web_inbox_mixed_proposals.json")).unwrap();
    assert_eq!(cases.len(), 6);
    let record = fixture();
    for case in cases {
        compare_decision(&record, &case);
    }
}

#[test]
fn staged_inbox_decisions_rebuild_the_log_as_python_does() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/web_inbox_task_decisions.json")).unwrap();
    assert_eq!(cases.len(), 14);
    let record = fixture();
    for mut case in cases {
        // Intentional difference #3337: graphs and the three interview plans.
        if case["route"] == "/api/inbox/proposal-study/accept" {
            study_proposals::cap_study(&mut case);
        }
        compare_decision(&record, &case);
    }
}

#[test]
fn an_undated_prep_project_accepts_a_source_without_adding_an_event() {
    let record = fixture();
    let case: Value =
        serde_json::from_str(include_str!("fixtures/web_inbox_existing_source.json")).unwrap();
    let home = Home::new(&record, "plain");
    home.write(
        "day/inbox.json",
        case["before"]["day/inbox.json"].as_str().unwrap(),
    );
    home.write(
        "work/projects.yaml",
        "projects:\n  sample: {title: Sample, kind: prep, tasks: [], sources: []}\n",
    );
    let (status, body) = served(&home.post(case["route"].as_str().unwrap(), &json!({})));
    assert_eq!(status, 200, "{body}");
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(answer["item"]["status"], "accepted");
    let files = home.files();
    let projects = files["work/projects.yaml"].as_str().unwrap();
    assert_eq!(projects.matches("https://example.com/guide").count(), 1);
    assert!(!projects.contains("event_on"));
}

#[test]
fn an_open_priority_bracket_is_literal_during_acceptance() {
    let record = fixture();
    let home = Home::new(&record, "plain");
    let settings = "timezone: Etc/UTC\nproject_priority: ['sync=sync[']\n";
    home.write("settings.yaml", settings);
    // No task contains this literal, so the saved Python acceptance still applies.
    let case = record["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "plain/accept")
        .unwrap();
    let (status, answer) = served(&home.post(case["path"].as_str().unwrap(), &case["body"]));
    assert_eq!(json!(status), case["status"]);
    assert_eq!(answer, case["answer"].as_str().unwrap());
    let mut expected_files = review_files(case);
    expected_files["settings.yaml"] = settings.into();
    assert_eq!(home.files(), expected_files);
    assert_eq!(home.events(), case["events"]);
}

#[test]
fn what_python_must_do_is_forwarded_unwritten() {
    let record = fixture();
    let (ids, _) = plain(&record);
    let dismiss = format!("/api/inbox/{}/dismiss", ids[0]);
    for kind in [
        "goal",
        "feed-task",
        "feed-rule",
        "plugin",
        "source",
        "task-done",
    ] {
        let home = Home::new(&record, "plain");
        let file = home.data().join("day/inbox.json");
        let mut inbox: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        inbox["items"].as_array_mut().unwrap().push(json!({
            "id": "proposal-synthetic", "type": "proposal", "kind": kind, "status": "open",
            "text": "A synthetic proposal", "why": "synthetic", "data": {},
        }));
        home.write("day/inbox.json", &inbox.to_string());
        forwards(
            &home,
            "/api/inbox/proposal-synthetic/accept",
            &json!({}),
            kind,
        );
    }
    let home = Home::new(&record, "plain");
    forwards(
        &home,
        &dismiss,
        &json!({"text": 7}),
        "a text that is no string",
    );
}

fn goal_home() -> Home {
    let home = Home::new(&fixture(), "plain");
    home.write("machine.yaml", "role: personal\n");
    let inbox = json!({"items": [{
        "id": "goal-1", "type": "proposal", "kind": "goal", "status": "open",
        "text": "Practise reviews", "why": "synthetic", "created_at": "2026-11-19T09:00:00+00:00",
        "data": {"kind": "learn", "title": "Practise reviews", "date": "2026-12-04", "minutes_per_day": 30}
    }]});
    home.write("day/inbox.json", &inbox.to_string());
    home
}

// Taking the goals directory lock again during validation hung this request.
#[test]
fn a_goal_accept_finishes_while_validating_the_new_day_log() {
    let home = goal_home();
    let child = home.start("/api/inbox/goal-1/accept", &json!({}));
    let (status, body) = served(&finish(child, "accepting a goal under the goals lock"));
    assert_eq!(status, 200, "{body}");
    assert!(home.files()["goals.yaml"]
        .as_str()
        .unwrap()
        .contains("Practise reviews"));
}

fn install_plugin(home: &Home) {
    let src = home.dir.path().join("home/src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("careerbrew-plugin.yaml"),
        "name: synth-plugin\nversion: 0.1.0\n",
    )
    .unwrap();
    let add = home
        .native(&["plugin", "add", src.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(add.status.success(), "{add:?}");
}

// A lock error returned exit 64 and handed unsafe removal to Python.
#[test]
fn purge_refuses_a_linked_day_or_inbox_lock_without_removing_the_plugin() {
    use std::os::unix::fs::symlink;
    for name in ["day", "day/inbox.lock"] {
        let home = goal_home();
        install_plugin(&home);
        let path = home.data().join(name);
        let target = home.dir.path().join("linked");
        if name == "day" {
            std::fs::rename(&path, &target).unwrap();
        } else {
            std::fs::write(&target, "").unwrap();
        }
        symlink(&target, &path).unwrap();
        let before = home.files();
        let out = home
            .native(&["plugin", "remove", "synth-plugin", "--purge-data"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{name}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("repair the inbox or evidence file"),
            "{out:?}"
        );
        assert_eq!(home.files(), before);
        assert_eq!(std::fs::read_link(path).unwrap(), target);
    }
}

#[cfg(target_os = "linux")]
fn suggested_home() -> (Home, [&'static str; 12]) {
    let home = Home::new(&fixture(), "plain");
    home.write("day/inbox.json", r#"{"items":[]}"#);
    home.write("work/tasks.yaml", "tasks: []\n");
    install_plugin(&home);
    let suggest = [
        "day",
        "suggest",
        "--plugin",
        "synth-plugin",
        "--ref",
        "review",
        "--what",
        "Review notes",
        "--why",
        "Check work",
        "--accept",
        "Open notes",
    ];
    let seed = home.native(&suggest).output().unwrap();
    assert!(seed.status.success(), "{seed:?}");
    (home, suggest)
}

// Both waiting writers could put a removed plugin back into the Inbox.
#[cfg(target_os = "linux")]
#[test]
fn queued_suggest_and_refresh_leave_both_files_purged() {
    queued_refresh(&["day", "inbox"]);
}

#[cfg(target_os = "linux")]
#[test]
fn queued_watcher_leaves_both_files_purged() {
    queued_refresh(&["day", "watch", "once"]);
}

#[cfg(target_os = "linux")]
fn queued_refresh(args: &[&str]) {
    let (home, suggest) = suggested_home();
    let inbox = home.data().join("day/inbox.lock");
    let sibling = home.data().join("day/.suggestions.jsonl.lock");
    let pause = careerbrew_vault::lock::acquire_exact(&sibling).unwrap();
    let purge = home
        .native(&["plugin", "remove", "synth-plugin", "--purge-data"])
        .spawn()
        .unwrap();
    wait_for_inbox_lock(&purge, &sibling);
    let queued = home.native(&suggest).spawn().unwrap();
    let refresh = home
        .native(args)
        .env(
            "CAREERBREW_NATIVE_REPO",
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .canonicalize()
                .unwrap(),
        )
        .spawn()
        .unwrap();
    wait_for_inbox_lock(&queued, &inbox);
    wait_for_inbox_lock(&refresh, &inbox);
    drop(pause);
    let removed = finish(purge, "purge");
    assert!(removed.status.success(), "{removed:?}");
    let rejected = finish(queued, "queued suggestion");
    assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stdout).contains("plugin synth-plugin is not installed")
    );
    let refreshed = finish(refresh, "queued refresh");
    assert!(refreshed.status.success(), "{refreshed:?}");
    let files = home.files();
    assert_eq!(files["day/suggestions.jsonl"], "");
    assert!(!files["day/inbox.json"]
        .as_str()
        .unwrap()
        .contains("synth-plugin"));
}

// Checking only the plugin name resurrected a purged suggestion after reinstall.
#[cfg(target_os = "linux")]
#[test]
fn refresh_reloads_suggestions_after_a_plugin_is_reinstalled() {
    use std::io::{BufRead, BufReader};
    let (home, _) = suggested_home();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    home.write(
        "work/connectors.yaml",
        &format!(
            "connectors:\n- {{kind: jira, base_url: 'http://{addr}', token: 'env:SYNTH_JIRA'}}\n"
        ),
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = server.accept().unwrap();
        for line in BufReader::new(&stream).lines() {
            if line.unwrap().is_empty() {
                break;
            }
        }
        tx.send(stream).unwrap();
    });
    let refresh = home
        .native(&["day", "inbox"])
        .env("SYNTH_JIRA", "synthetic")
        .spawn()
        .unwrap();
    let mut reply = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    let purge = home
        .native(&["plugin", "remove", "synth-plugin", "--purge-data"])
        .output()
        .unwrap();
    assert!(purge.status.success(), "{purge:?}");
    install_plugin(&home);
    let body = r#"{"issues":[{"key":"ABC-7","fields":{"summary":"Synthetic ticket"}}]}"#;
    write!(reply, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    drop(reply);
    let out = finish(refresh, "refresh after reinstall");
    assert!(out.status.success(), "{out:?}");
    let files = home.files();
    assert_eq!(files["day/suggestions.jsonl"], "");
    let inbox = files["day/inbox.json"].as_str().unwrap();
    assert!(inbox.contains("ABC-7"), "{inbox}");
    assert!(!inbox.contains("Review notes"), "{inbox}");
}

// Purge could either overwrite a decision or wait for the Inbox under the goals lock.
#[cfg(target_os = "linux")]
#[test]
fn purge_and_goal_acceptance_finish_within_ten_seconds() {
    use std::time::{Duration, Instant};
    let home = goal_home();
    install_plugin(&home);
    let mut rows: Value =
        serde_json::from_str(home.files()["day/inbox.json"].as_str().unwrap()).unwrap();
    let mut plugin = rows["items"][0].clone();
    plugin["id"] = json!("remove-me");
    plugin["origin"] = json!("plugin:synth-plugin");
    rows["items"].as_array_mut().unwrap().push(plugin.clone());
    home.write("day/inbox.json", &rows.to_string());
    home.write("day/suggestions.jsonl", &format!("{plugin}\n"));
    let inbox = home.data().join("day/inbox.lock");
    let sibling = home.data().join("day/.suggestions.jsonl.lock");
    let held = careerbrew_vault::lock::acquire_exact(&inbox).unwrap();
    let pause = careerbrew_vault::lock::acquire_exact(&sibling).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let purge = home
        .native(&["plugin", "remove", "synth-plugin", "--purge-data"])
        .spawn()
        .unwrap();
    wait_for_inbox_lock(&purge, &inbox);
    lock_probe::acquire(&std::fs::File::open(home.data()).unwrap()).unwrap();
    drop(held);
    // Purge has read the Inbox but cannot publish until it reads suggestions.
    wait_for_inbox_lock(&purge, &sibling);
    assert!(std::fs::File::open(&inbox).unwrap().try_lock().is_err());
    let goal = home.start("/api/inbox/goal-1/accept", &json!({}));
    wait_for_inbox_lock(&goal, &inbox);
    drop(pause);
    let timed = |mut child: Child| {
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("goal acceptance or purge blocked for 10 seconds");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        child.wait_with_output().unwrap()
    };
    let removed = timed(purge);
    assert!(removed.status.success(), "{removed:?}");
    assert_eq!(served(&timed(goal)).0, 200);
    let files = home.files();
    assert_eq!(files["day/suggestions.jsonl"], "");
    let saved: Value = serde_json::from_str(files["day/inbox.json"].as_str().unwrap()).unwrap();
    assert_eq!(saved["items"].as_array().unwrap().len(), 1);
    assert_eq!(saved["items"][0]["id"], "goal-1");
    assert_eq!(saved["items"][0]["status"], "accepted");
    assert!(home.files()["goals.yaml"]
        .as_str()
        .unwrap()
        .contains("Practise reviews"));
}

#[test]
fn two_accepts_at_once_both_land() {
    let record = fixture();
    let (ids, _) = plain(&record);
    let home = Home::new(&record, "plain");
    let running: Vec<_> = ids[..2]
        .iter()
        .map(|id| home.start(&format!("/api/inbox/{id}/accept"), &json!({})))
        .collect();
    for child in running {
        assert_eq!(served(&finish(child, "a waiting decision")).0, 200);
    }
    let inbox: Value =
        serde_json::from_str(&std::fs::read_to_string(home.data().join("day/inbox.json")).unwrap())
            .unwrap();
    let accepted = inbox["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["status"] == "accepted")
        .count();
    assert_eq!(accepted, 2);
    let tasks = std::fs::read_to_string(home.data().join("work/tasks.yaml")).unwrap();
    assert_eq!(tasks.matches("status: proposed").count(), 2, "{tasks}");
}

#[test]
fn a_waiting_decision_checks_the_replaced_inbox_before_writing() {
    // The day log cannot be rebuilt over an item whose type is no text.
    waiting_decision("question-synthetic", |item| {
        item["type"] = json!(1);
    });
}

#[test]
fn a_waiting_decision_refuses_a_valid_replacement_of_its_target() {
    waiting_decision("", |item| {
        item["text"] = json!("A different valid suggestion");
        item["data"]["task"] = json!("t003");
    });
}

#[test]
fn finishing_a_task_from_inbox_checks_its_title_under_the_task_lock() {
    let record = fixture();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/web_inbox_task_decisions.json")).unwrap();
    let case = cases
        .iter()
        .find(|case| case["name"] == "task-done")
        .unwrap();
    let home = Home::new(&record, "plain");
    for (name, text) in case["before"].as_object().unwrap() {
        home.write(name, text.as_str().unwrap());
    }
    let tasks = home.data().join("work/tasks.yaml");
    let path = careerbrew_vault::lock::lock_path(&tasks);
    let lock = careerbrew_vault::lock::acquire_exact(&path).unwrap();
    let child = home.start(case["route"].as_str().unwrap(), &json!({}));
    wait_for_inbox_lock(&child, &path);
    let replaced = std::fs::read_to_string(&tasks).unwrap().replacen(
        "write the synthetic doc",
        "a replacement synthetic task",
        1,
    );
    home.write("work/tasks.yaml", &replaced);
    let saved = home.files();
    drop(lock);
    let (status, answer) = served(&finish(child, "a waiting decision"));
    assert_eq!(status, 409, "{answer}");
    assert!(answer.contains("the task changed"));
    assert_eq!(home.files(), saved);
}

#[test]
fn dismiss_all_skips_a_member_dismissed_while_waiting() {
    let record = fixture();
    let case: Value =
        serde_json::from_str(include_str!("fixtures/web_inbox_group_after_dismiss.json")).unwrap();
    let home = Home::new(&record, "plain");
    let path = home.data().join("day/inbox.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&path).unwrap();
    let child = home.start(case["route"].as_str().unwrap(), &case["body"]);
    wait_for_inbox_lock(&child, &path);
    for (file, text) in case["before"].as_object().unwrap() {
        home.write(file, text.as_str().unwrap());
    }
    drop(lock);

    let (status, answer) = served(&finish(child, "a waiting decision"));
    assert_eq!(json!(status), case["status"]);
    assert_eq!(answer, case["answer"].as_str().unwrap());
    assert_eq!(home.files(), case["files"]);
    assert_eq!(home.events(), case["events"]);
}

#[test]
fn a_waiting_decision_reads_its_clock_after_taking_the_lock() {
    let record = fixture();
    let (ids, _) = plain(&record);
    let home = Home::new(&record, "plain");
    home.write("settings.yaml", "timezone: Etc/UTC\n");
    let path = home.data().join("day/inbox.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&path).unwrap();
    let child = home.start(&format!("/api/inbox/{}/dismiss", ids[0]), &json!({}));
    wait_for_inbox_lock(&child, &path);
    home.write("settings.yaml", "timezone: America/New_York\n");
    drop(lock);

    let (status, answer) = served(&finish(child, "a waiting decision"));
    assert_eq!(status, 200, "{answer}");
    let response: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(response["item"]["decided_at"], "2026-11-20T10:00:00-05:00");
}

fn waiting_decision(id: &str, replace: impl FnOnce(&mut Value)) {
    let record = fixture();
    let (ids, _) = plain(&record);
    let home = Home::new(&record, "plain");
    let path = home.data().join("day/inbox.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&path).unwrap();
    let child = home.start(&format!("/api/inbox/{}/dismiss", ids[0]), &json!({}));
    wait_for_inbox_lock(&child, &path);
    let mut inbox: Value =
        serde_json::from_str(&std::fs::read_to_string(home.data().join("day/inbox.json")).unwrap())
            .unwrap();
    let changed = inbox["items"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|item| item["id"] == if id.is_empty() { ids[0].as_str() } else { id })
        .unwrap();
    replace(changed);
    home.write("day/inbox.json", &inbox.to_string());
    let before = home.files();
    drop(lock);

    let output = finish(child, "a waiting decision");
    let (status, message) = served(&output);
    assert_eq!(status, 409);
    assert!(message.contains("reload Today"), "{message}");
    assert_eq!(home.files(), before);
    assert_eq!(home.events(), json!([]));
}

/// Wait until the child opens the file and blocks on the held lock.
#[cfg(target_os = "linux")]
fn wait_for_inbox_lock(child: &Child, path: &Path) {
    let fds = format!("/proc/{}/fd", child.id());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let opened = std::fs::read_dir(&fds)
            .unwrap()
            .flatten()
            .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|target| target == path));
        if opened {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the child did not reach the inbox lock"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[cfg(not(target_os = "linux"))]
fn wait_for_inbox_lock(_: &Child, _: &Path) {
    std::thread::sleep(std::time::Duration::from_millis(500));
}

/// The plain home with one member of its group changed.
fn with_member(record: &Value, id: &str, change: impl Fn(&mut Value)) -> Home {
    let home = Home::new(record, "plain");
    let file = home.data().join("day/inbox.json");
    let mut inbox: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let mut changed = 0;
    for item in inbox["items"].as_array_mut().unwrap() {
        if item["id"] == id {
            change(item);
            changed += 1;
        }
    }
    assert_eq!(changed, 1);
    home.write("day/inbox.json", &inbox.to_string());
    home
}

#[test]
fn a_group_python_must_do_is_forwarded_unwritten() {
    let record = fixture();
    let (ids, group) = plain(&record);
    let accept = format!("/api/inbox-group/{group}/accept");
    let body = json!({"yes": true, "ids": ids[..3]});
    for kind in ["goal", "source"] {
        let home = with_member(&record, &ids[1], |item| item["kind"] = json!(kind));
        forwards(&home, &accept, &body, kind);
    }
}

/// `_set_task_status` skips a task that is gone, so Python still counts the
/// member as decided. `step_web_accept_titles.rs` compares odd titles.
#[test]
fn a_group_member_whose_task_is_gone_is_decided_natively() {
    let record = fixture();
    let (ids, group) = plain(&record);
    let home = with_member(&record, &ids[1], |item| {
        item["data"]["task"] = json!("t-missing");
    });
    let (status, body) = served(&home.post(
        &format!("/api/inbox-group/{group}/accept"),
        &json!({"yes": true, "ids": ids[..3]}),
    ));
    assert_eq!(status, 200, "{body}");
    let result = &serde_json::from_str::<Value>(&body).unwrap()["result"];
    assert_eq!(result["decided"], 3, "{result}");
    assert_eq!(result["failed"], json!([]), "{result}");
    let inbox: Value =
        serde_json::from_str(&std::fs::read_to_string(home.data().join("day/inbox.json")).unwrap())
            .unwrap();
    for item in inbox["items"].as_array().unwrap() {
        if ids[..3].iter().any(|id| item["id"] == *id) {
            assert_eq!(item["status"], "accepted", "{item}");
        }
    }
}

#[test]
fn an_expired_suggestion_reopens_and_rebuilds_the_day_log() {
    let record = fixture();
    let (ids, _) = plain(&record);
    let id = &ids[0];
    let home = with_member(&record, id, |item| {
        item["status"] = json!("expired");
        item["expired"] = json!({"at": record["now"]});
        item["maybe_done"] = json!({"score": 1});
    });
    let path = format!("/api/inbox/{id}/reopen");
    let (status, body) = served(&home.post(&path, &json!({})));
    assert_eq!(status, 200);
    let expected = &record["reopen"];
    assert_eq!(json!(status), expected["status"]);
    assert_eq!(body, expected["answer"].as_str().unwrap());
    assert_eq!(home.files(), expected["files"]);
    assert_eq!(home.events(), expected["events"]);
    let response: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(response["item"]["status"], "open");
    assert_eq!(response["item"]["keep"], true);
    assert!(response["item"].get("expired").is_none());
    assert!(response["item"].get("maybe_done").is_none());
    let files = home.files();
    let saved: Value = serde_json::from_str(files["day/inbox.json"].as_str().unwrap()).unwrap();
    assert!(saved["items"]
        .as_array()
        .unwrap()
        .contains(&response["item"]));
    assert_eq!(files["day/log-2026-11-20.md"], response["markdown"]);
    assert_eq!(home.events()[0]["event"], "day.inbox.reopen");
    assert_eq!(home.events()[0]["story"], "us-74");
    assert_eq!(served(&home.post(&path, &json!({}))).0, 400);
    assert_eq!(home.files(), files);
}

#[test]
fn reopening_a_ticket_or_an_unusual_link_is_served() {
    let record = fixture();
    let (ids, _) = plain(&record);
    let id = &ids[0];
    for (kind, link_with_port) in [("new-task", false), ("agent-task", true)] {
        let home = with_member(&record, id, |item| {
            item["kind"] = json!(kind);
            item["status"] = json!("expired");
            item["expired"] = json!({"at": record["now"]});
            if kind == "new-task" {
                item["data"] = json!({"title":"Read the synthetic ticket","event":"jira:SYN-1"});
            }
        });
        if link_with_port {
            let tasks = std::fs::read_to_string(home.data().join("work/tasks.yaml")).unwrap();
            let (before, after) = tasks.split_once("- id: t003\n").unwrap();
            let before = before.strip_suffix("  links: []\n").unwrap();
            home.write(
                "work/tasks.yaml",
                &format!(
                    "{before}  links:\n  - {{label: Review, url: 'https://git.example.com:8443/org/repo/pull/7'}}\n- id: t003\n{after}"
                ),
            );
        }
        let path = format!("/api/inbox/{id}/reopen");
        // `step_rust16` compares both rows with Python.
        assert_eq!(served(&home.post(&path, &json!({}))).0, 200, "{kind}");
    }
    let signed = with_member(&record, id, |item| {
        item["status"] = json!("expired");
        item["expired"] = json!({"at": record["now"]});
    });
    let tasks = std::fs::read_to_string(signed.data().join("work/tasks.yaml")).unwrap();
    let (before, after) = tasks.split_once("- id: t003\n").unwrap();
    let before = before.strip_suffix("  links: []\n").unwrap();
    signed.write(
        "work/tasks.yaml",
        &format!(
            "{before}  links:\n  - {{label: Review, url: 'https://synthetic@git.example.com/org/repo/pull/7'}}\n- id: t003\n{after}"
        ),
    );
    let path = format!("/api/inbox/{id}/reopen");
    assert_eq!(
        served(&signed.post(&path, &json!({}))).0,
        200,
        "a link whose host includes sign-in information"
    );
}

#[test]
fn a_failure_after_a_write_answers_500() {
    let record = fixture();
    let (ids, _) = plain(&record);
    // Today's log is a folder, so the day log cannot be saved.
    let home = Home::new(&record, "plain");
    std::fs::create_dir_all(home.data().join("day/log-2026-11-20.md")).unwrap();
    let accept = format!("/api/inbox/{}/accept", ids[0]);
    assert_eq!(
        served(&home.post(&accept, &json!({}))),
        (
            500,
            "the decision is saved, but the day log could not be read".to_owned()
        )
    );
    // The inbox cannot be written, after the task list was.
    let home = Home::new(&record, "plain");
    let day = home.data().join("day");
    // A served refusal first: it creates the lock files, which a read-only
    // folder could not.
    let unknown = home.post("/api/inbox/nobody/dismiss", &json!({}));
    assert_eq!(served(&unknown).0, 400);
    std::fs::set_permissions(&day, std::fs::Permissions::from_mode(0o555)).unwrap();
    let dismiss = format!("/api/inbox/{}/dismiss", ids[0]);
    let output = home.post(&dismiss, &json!({}));
    std::fs::set_permissions(&day, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        served(&output),
        (500, "could not update the inbox (breaks US-74)".to_owned())
    );
}

/// An answer to a competency question tags the task with no Python.
#[test]
fn a_competency_answer_is_saved_natively() {
    let record = fixture();
    let home = Home::new(&record, "plain");
    let file = home.data().join("day/inbox.json");
    let mut inbox: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    inbox["items"].as_array_mut().unwrap().push(json!({
        "id": "competency-synthetic", "type": "question", "kind": "competency", "status": "open",
        "text": "A synthetic question", "data": {"task": "t001", "source": "user"},
        "created_at": home.now,
    }));
    home.write("day/inbox.json", &inbox.to_string());
    let route = "/api/inbox/competency-synthetic/answer";
    let (status, body) = served(&home.post(route, &json!({"text": "no-such-area"})));
    assert_eq!(status, 400, "{body}");
    assert!(body.starts_with("unknown competencies"), "{body}");
    let (status, body) = served(&home.post(route, &json!({"text": "delivery"})));
    assert_eq!(status, 200, "{body}");
    let tasks = std::fs::read_to_string(home.data().join("work/tasks.yaml")).unwrap();
    assert!(tasks.contains("- delivery"), "{tasks}");
}

/// A second request mid-write leaves its temp files beside the data. The
/// accept must still answer 200, and read none of them.
#[test]
fn another_writers_temp_file_does_not_stop_a_saved_accept() {
    let record = fixture();
    let (ids, _) = plain(&record);
    let home = Home::new(&record, "plain");
    let temps = [
        "day/.inbox.json.4242.0a1b2c3d.tmp",
        "work/.tasks.yaml.4242.deadbeef.tmp",
    ];
    for name in temps {
        home.write(name, "half a write");
    }
    let accept = format!("/api/inbox/{}/accept", ids[0]);
    assert_eq!(served(&home.post(&accept, &json!({}))).0, 200);
    for name in temps {
        assert_eq!(
            std::fs::read_to_string(home.data().join(name)).unwrap(),
            "half a write"
        );
    }
}

#[test]
fn a_lost_child_answers_500_and_is_never_forwarded() {
    let lost = std::io::Error::other("synthetic wait failure");
    let answer = careerbrew_web::day_views::inbox_answer(Err(lost)).expect("never forwarded");
    let Err((status, message)) = answer else {
        panic!("a lost child is an error");
    };
    assert_eq!(status, 500);
    assert!(message.contains("check it before you repeat it"));
}

fn task_decision(name: &str) -> Value {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/web_inbox_task_decisions.json")).unwrap();
    cases.into_iter().find(|case| case["name"] == name).unwrap()
}

/// The plain home with the files a recorded decision starts from.
fn home_of(record: &Value, case: &Value) -> Home {
    let home = Home::new(record, "plain");
    for (name, text) in case["before"].as_object().unwrap() {
        home.write(name, text.as_str().unwrap());
    }
    home
}

/// A device sign-in that gives no token: there is no recorded answer for it.
fn with_device_outlook(home: &Home) {
    std::fs::create_dir_all(home.dir.path().join("home/http")).unwrap();
    home.write(
        "work/connectors.yaml",
        "connectors:\n- {kind: outlook, auth: device, client_id: synthetic, token: 'env:SYNTHETIC_OUTLOOK'}\n",
    );
}

#[test]
fn a_refusal_after_a_device_sign_in_still_hands_over() {
    let record = fixture();
    let case = task_decision("task-done");
    let home = home_of(&record, &case);
    with_device_outlook(&home);
    home.write("work/tasks.yaml", "tasks: []\n");
    forwards(
        &home,
        case["route"].as_str().unwrap(),
        &json!({}),
        "a task that is gone",
    );
}

#[test]
fn a_source_accept_never_waits_for_a_sent_day_under_the_projects_lock() {
    let record = fixture();
    let case = task_decision("source-prep");
    let home = home_of(&record, &case);
    let projects = careerbrew_vault::lock::lock_path(&home.data().join("work/projects.yaml"));
    let held = careerbrew_vault::lock::acquire_exact(&projects).unwrap();
    let child = home.start(case["route"].as_str().unwrap(), &json!({}));
    wait_for_inbox_lock(&child, &projects);
    // A promise outcome takes the sent day first and the projects after it.
    let sent =
        careerbrew_vault::lock::acquire_exact(&home.data().join("day/.pm-sent-2026-11-19.lock"))
            .unwrap();
    let before = home.files();
    drop(held);
    let output = finish(child, "a source accept beside a promise outcome");
    assert_eq!(output.status.code(), Some(FORWARD), "{output:?}");
    assert_eq!(home.files(), before);
    drop(sent);
}

#[test]
fn accepting_a_feed_rule_that_is_already_saved_accepts_the_suggestion() {
    let record = fixture();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/web_inbox_task_decisions.json")).unwrap();
    let case = cases
        .iter()
        .find(|case| case["route"] == "/api/inbox/proposal-rule/accept")
        .unwrap();
    let home = home_of(&record, case);
    // An earlier accept that stopped after its first write leaves this file.
    home.write(
        "work/feed-rules.yaml",
        case["files"]["work/feed-rules.yaml"].as_str().unwrap(),
    );
    let (status, answer) = served(&home.post(case["route"].as_str().unwrap(), &json!({})));
    assert_eq!(status, 200, "{answer}");
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(home.data().join("day/inbox.json")).unwrap())
            .unwrap();
    assert_eq!(saved["items"][0]["status"], "accepted");
}

#[test]
fn a_task_renamed_before_the_request_is_marked_done() {
    let record = fixture();
    let case = task_decision("task-done");
    let home = home_of(&record, &case);
    let path = home.data().join("work/tasks.yaml");
    let tasks = std::fs::read_to_string(&path).unwrap();
    let renamed = tasks.replacen("write the synthetic doc", "a renamed synthetic task", 1);
    assert_ne!(tasks, renamed);
    home.write("work/tasks.yaml", &renamed);
    let (status, answer) = served(&home.post(case["route"].as_str().unwrap(), &json!({})));
    assert_eq!(status, 200, "{answer}");
    let saved = std::fs::read_to_string(path).unwrap();
    assert!(saved.contains("a renamed synthetic task"), "{saved}");
    assert!(saved.contains("status: done"), "{saved}");
}
