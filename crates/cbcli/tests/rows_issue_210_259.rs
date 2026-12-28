//! Cases of handoff and issue 259 (#2088):
//! the handoff line of a start and the next action of a failed row.
//! Synthetic data only.

use serde_json::Value;
use std::path::Path;
use std::process::Command;

/// A synthetic plain home with these settings lines.
fn home(settings: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(temp.path().join("data")).unwrap();
    std::fs::write(temp.path().join("data/.plaintext"), "").unwrap();
    std::fs::write(
        temp.path().join("data/settings.yaml"),
        format!("timezone: Etc/UTC\n{settings}"),
    )
    .unwrap();
    temp
}

/// The exit code and the printed text of one command at `now`.
fn run(home: &Path, now: &str, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        // No Python: a hand-over fails the command (#2631).
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.code().unwrap(), text)
}

fn ok(home: &Path, now: &str, args: &[&str]) -> String {
    let (code, text) = run(home, now, args);
    assert_eq!(code, 0, "{args:?}: {text}");
    text
}

#[test]
fn a_start_with_pages_off_shows_the_handoff_before_today() {
    let temp = home("run_pages: false\n");
    let home = temp.path();
    let item = "Synthetic review on PR 12";
    ok(
        home,
        "2026-10-21T17:00:00",
        &["day", "handoff", "add", "waiting", item],
    );
    let text = ok(
        home,
        "2026-10-22T09:00:00",
        &["start", "--no-watch", "--no-web", "--no-refresh"],
    );
    let at = |want: &str| {
        text.lines()
            .position(|line| line.contains(want))
            .unwrap_or_else(|| panic!("no line with {want:?}: {text}"))
    };
    assert!(
        at("handoff from 2026-10-21: 1 item(s)") < at("today: "),
        "{text}"
    );
}

#[test]
fn a_failed_row_needs_a_class_and_says_to_renew_the_token() {
    let temp = home("");
    let home = temp.path();
    let now = "2026-10-28T09:00:00";
    ok(home, now, &["init"]);
    let row = || {
        let text = ok(home, now, &["day", "run", "--json"]);
        let day: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
        let rows = day["dashboard"]["rows"].as_array().unwrap();
        rows.iter()
            .find(|row| row["step"] == "/careerbrew")
            .unwrap_or_else(|| panic!("no row: {text}"))
            .clone()
    };
    let failed = ["day", "update", "/careerbrew", "--status", "failed"];
    let (code, text) = run(home, now, &failed);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("failed needs an error class"), "{text}");
    ok(
        home,
        now,
        &[&failed[..], &["--error-class", "auth"]].concat(),
    );
    let saved = row();
    assert_eq!(
        (&saved["status"], &saved["error_class"]),
        (&"failed".into(), &"auth".into()),
        "{saved}"
    );
    let next = saved["next"].as_str().unwrap();
    assert!(next.contains("renew the token /careerbrew uses"), "{saved}");
    ok(
        home,
        now,
        &["day", "update", "/careerbrew", "--status", "done"],
    );
    let cleared = row();
    assert_eq!(
        (&cleared["error_class"], &cleared["next"]),
        (&"".into(), &"".into()),
        "{cleared}"
    );
}

/// #2631: a start serves a settings file that lacks the example's keys.
#[test]
fn a_start_on_a_partial_settings_file_is_served() {
    for settings in ["", "run_pages: false\n"] {
        let temp = home(settings);
        ok(
            temp.path(),
            "2026-10-22T09:00:00",
            &["start", "--no-watch", "--no-web", "--no-refresh"],
        );
    }
}

/// Every path in the data folder, so a new folder shows too.
fn tree(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        out.push(path.display().to_string());
        if path.is_dir() {
            out.extend(tree(&path));
        }
    }
    out.sort();
    out
}

/// A link in the place of a day input stays with Python: the log checks
/// refuse it. Any other link is ignored (#3071).
fn link(temp: &tempfile::TempDir) {
    let link = temp.path().join("data/tutor");
    std::os::unix::fs::symlink("/nonexistent-synthetic", link).unwrap();
}

fn track_web(data: &Path, port: u16) {
    std::fs::create_dir_all(data.join("day")).unwrap();
    std::fs::write(
        data.join("day/web-token.json"),
        "{\n  \"created\": \"2026-10-21T09:00:00+00:00\",\n  \"token\": \"synthetic_token_0123456789abcdef\"\n}",
    )
    .unwrap();
    let state = format!("{{\n  \"pid\": 1,\n  \"port\": {port}\n}}");
    std::fs::write(data.join("day/web.json"), state).unwrap();
}

#[test]
fn a_declined_start_leaves_the_data_folder_unchanged() {
    let temp = home("run_pages: false\n");
    link(&temp);
    let data = temp.path().join("data");
    let before = tree(&data);
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    let (code, text) = run(temp.path(), "2026-10-22T09:00:00", args);
    assert_eq!(code, 64, "{text}");
    assert_eq!(tree(&data), before, "{text}");
}

#[test]
fn a_declined_start_sends_no_ping_to_a_tracked_web_app() {
    let temp = home("");
    link(&temp);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    track_web(&temp.path().join("data"), port);
    let args = &["start", "--no-watch", "--no-refresh"];
    let (code, text) = run(temp.path(), "2026-10-22T09:00:00", args);
    assert_eq!(code, 64, "{text}");
    let asked = listener.accept().map(|(_, from)| from);
    assert!(asked.is_err(), "a ping before the hand-over: {asked:?}");
}

/// The watcher and the web app are on by default, and the port is 8765: a
/// settings file that lacks one of the three still starts both (#2631).
#[test]
fn a_start_without_one_service_setting_starts_both_services() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    // A running web app: every request gets the answer a ping checks.
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0u8; 4096]);
            let answer = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"ok\": true}";
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    for settings in [
        "start_web: true\nserve_port: 8765\n",
        "start_watch: true\nserve_port: 8765\n",
        "start_watch: true\nstart_web: true\n",
    ] {
        let temp = home(settings);
        let data = temp.path().join("data");
        track_web(&data, port);
        // To `watch.running()` a watcher is running, so none starts.
        let lock = std::fs::File::create(data.join("day/watch.lock")).unwrap();
        lock.lock().unwrap();
        ok(
            temp.path(),
            "2026-10-22T09:00:00",
            &["start", "--no-refresh"],
        );
        let page = std::fs::read_to_string(data.join("out/reports/latest.html")).unwrap();
        for step in ["Day watcher on", "Web app running"] {
            assert!(page.contains(step), "{settings:?}: {step}");
        }
    }
}
