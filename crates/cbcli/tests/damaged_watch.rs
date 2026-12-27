//! Damaged inputs stop before a native start or watcher turn can change the home.
mod port_home;

use port_home::Home;
use std::{
    fs,
    path::{Path, PathBuf},
};
const NOW: &str = "2026-10-19T08:00:00+00:00";
const SETTINGS: &str = "timezone: Etc/UTC\nrun_pages: false\n";

fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.push((path.clone(), vec![]));
                walk(&path, out);
            } else {
                out.push((path.clone(), fs::read(path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out.sort();
    out
}

fn guarded(h: &Home, args: &[&str], expected: &str) {
    use std::os::unix::fs::PermissionsExt;
    let hook = h.base.join("unexpected");
    fs::write(&hook, "#!/bin/sh\ntouch \"$HOME/started\"\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
    let dist = h.base.join("dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("index.html"), "").unwrap();
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", proxy.local_addr().unwrap());
    let bin = h.base.join("bin");
    fs::create_dir_all(&bin).unwrap();
    for name in ["git", "gh", "open", "xdg-open", "osascript", "security"] {
        let path = bin.join(name);
        if !path.exists() {
            std::os::unix::fs::symlink(&hook, path).unwrap()
        }
    }
    let search = format!("{}:/usr/bin:/bin", bin.display());
    let hook = hook.to_str().unwrap();
    let before = snapshot(&h.data);
    let (code, out, err) = h.run_with(
        NOW,
        &[
            ("CAREERBREW_NATIVE_PYTHON", hook),
            ("BROWSER", hook),
            ("PATH", &search),
            (
                "CAREERBREW_WEB_BIN",
                h.base.join("missing").to_str().unwrap(),
            ),
            ("CAREERBREW_WEB_DIST", dist.to_str().unwrap()),
            ("HTTPS_PROXY", &url),
            ("HTTP_PROXY", &url),
        ],
        args,
    );
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (1, "", expected),
        "{args:?}"
    );
    assert_eq!(snapshot(&h.data), before);
    assert!(!h.base.join("started").exists());
    proxy.set_nonblocking(true).unwrap();
    assert_eq!(
        proxy.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

const START: &[&str] = &["start", "--no-watch", "--no-refresh"];
const SERVER:&str="error: The careerbrew web server could not start (fix: run careerbrew start --no-web). Nothing was changed.\n";

#[test]
fn text_start_checks_the_web_files_before_launch() {
    for raw in ["[1]", "5", r#""secret""#, "{"] {
        let h = Home::new(&[("settings.yaml", SETTINGS), ("day/web.json", raw)]);
        guarded(&h,START,"error: day/web.json, item 1, key server: expected a JSON object for the web server (fix: restore it from a backup). Nothing was changed.\n");
        h.write("day/web.json", "{}");
        guarded(&h, START, SERVER);
    }
    let h = Home::new(&[("settings.yaml", SETTINGS)]);
    h.ok(NOW, &["start", "--no-web", "--no-watch", "--no-refresh"]);
}

#[test]
fn text_start_replaces_a_cut_token_and_accepts_empty_server_state() {
    for raw in ["[]", "0", r#""""#, "null", "false"] {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let h = Home::new(&[
            ("settings.yaml", &format!("{SETTINGS}serve_port: {port}\n")),
            ("day/web.json", raw),
            ("day/web-token.json", "{"),
        ]);
        let dist = h.base.join("dist");
        fs::create_dir(&dist).unwrap();
        fs::write(dist.join("index.html"), "").unwrap();
        let (code, _, err) = h.run_with(
            NOW,
            &[("CAREERBREW_WEB_DIST", dist.to_str().unwrap())],
            START,
        );
        let state: serde_json::Value = serde_json::from_str(&h.read("day/web.json")).unwrap();
        if let Some(pid) = state["pid"].as_u64().filter(|pid| *pid > 1) {
            assert!(std::process::Command::new("/bin/kill")
                .arg(pid.to_string())
                .status()
                .unwrap()
                .success());
        }
        assert_eq!(code, 0, "{raw}: {err}");
        assert_eq!(state["port"], port);
        assert_eq!(state["kind"], "native");
        let token: serde_json::Value = serde_json::from_str(&h.read("day/web-token.json")).unwrap();
        assert!(careerbrew_web::token::token_shape(
            token["token"].as_str().unwrap()
        ));
    }
}

#[test]
fn all_text_lists_are_checked_before_the_first_step() {
    for (file, raw, where_, why) in [
        (
            "day/inbox.json",
            r#"{"items":[{"status":"open","kind":"note"}]}"#,
            "item 1, key id",
            "id must be text",
        ),
        (
            "day/inbox.json",
            r#"{"items":[{"status":"open","id":"secret","type":"proposal"}]}"#,
            "item 1, key kind",
            "kind must be text",
        ),
        (
            "day/inbox.json",
            "{\n\"items\": 3\n}",
            "line 2",
            "items must be a list",
        ),
        (
            "work/projects.yaml",
            "projects:\n  hidden:\n    sources: secret\n",
            "line 3",
            "sources must be a list",
        ),
        (
            "work/projects.yaml",
            "projects:\n  hidden:\n    sources:\n      - kind: repo\n        ref: 12\n",
            "line 5",
            "ref must be nonempty text",
        ),
        (
            "day/watch.json",
            "{",
            "item 1, key state",
            "cannot read the watcher state",
        ),
    ] {
        let h = Home::new(&[("settings.yaml", SETTINGS), (file, raw)]);
        let message=format!("error: {file}, {where_}: {why} (fix: restore it from a backup). Nothing was changed.\n");
        for args in [
            &["start", "--no-watch", "--no-web"][..],
            &["start", "--no-watch", "--no-web", "--no-refresh"],
        ] {
            guarded(&h, args, &message);
        }
        h.write(
            file,
            if file.ends_with(".yaml") {
                "projects: {}\n"
            } else {
                "{}"
            },
        );
        h.ok(NOW, &["start", "--no-watch", "--no-web", "--no-refresh"]);
    }
}

#[test]
fn watch_on_refuses_before_launch_and_accepts_the_restored_file() {
    use careerbrew_web::{http::Request, server::Outcome};
    let h = Home::new(&[("day/watch.json", "{")]);
    let state = h.front(NOW);
    let post = |action: &str| {
        let req = Request {
            method: "POST".into(),
            target: format!("/api/watch/{action}"),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic-token".into()),
                ("Content-Length".into(), "2".into()),
            ],
            http09: false,
        };
        let Outcome::Answer(response) = state.handle(&req, b"{}") else {
            panic!("handed over")
        };
        (
            response.status,
            serde_json::from_slice::<serde_json::Value>(&response.body).unwrap(),
        )
    };
    let before = snapshot(&h.data);
    let (status, body) = post("on");
    assert_eq!(status, 400);
    assert_eq!(body["error"],"error: day/watch.json, item 1, key state: cannot read the watcher state (fix: restore it from a backup). Nothing was changed.");
    assert_eq!(snapshot(&h.data), before);
    h.write("day/watch.json", r#"{"state":"off","version":2}"#);
    h.write("plugins.lock.json", "{\n  \"plugins\": []\n}");
    let before = snapshot(&h.data);
    let (status, body) = post("on");
    assert_eq!(status, 400);
    assert_eq!(body["error"], "error: plugins.lock.json, line 2: plugins must map names to objects (fix: restore it from a backup). Nothing was changed.");
    assert_eq!(snapshot(&h.data), before);
    fs::remove_file(h.data.join("plugins.lock.json")).unwrap();
    for (file, raw, why) in [
        (
            "work/sources.yaml",
            "sources: @bad\n",
            "cannot read sources",
        ),
        (
            "work/sources.yaml",
            "sources: {}\n",
            "sources must be a list",
        ),
        (
            "work/connectors.yaml",
            "connectors: @bad\n",
            "cannot read connectors",
        ),
        (
            "work/connectors.yaml",
            "connectors: 3\n",
            "connectors must be a list",
        ),
    ] {
        h.write(file, raw);
        let before = snapshot(&h.data);
        let (status, body) = post("on");
        assert_eq!(status, 400, "{file}: {body}");
        assert_eq!(body["error"],format!("error: {file}, line 1: {why} (fix: restore it from a backup). Nothing was changed."));
        assert_eq!(snapshot(&h.data), before);
        fs::remove_file(h.data.join(file)).unwrap();
    }
    h.write(
        "plugins.lock.json",
        r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
    );
    h.write("plugins/demo/careerbrew-plugin.yaml", "name: demo\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults:\n  future_default: true\n");
    let teams = "plugins/demo/teams.yaml";
    h.write(teams, "example:\n  work_start: [\n");
    let before = snapshot(&h.data);
    let (status, body) = post("on");
    assert_eq!(status, 400);
    assert_eq!(body["error"], "error: plugins/demo/teams.yaml, line 2: invalid team_settings mapping (fix: restore the team file from a backup). Nothing was changed.");
    assert_eq!(snapshot(&h.data), before);
    h.write(teams, "example:\n  future_team: [1, 2]\n");
    let (status, body) = post("on");
    let stopped = post("off");
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["watcher"]["state"], "on");
    assert_eq!(stopped.0, 200);
}

#[test]
fn unreadable_plugin_lock_stops_before_a_turn_and_recovers() {
    let extra = format!("{}0{}", "[".repeat(130), "]".repeat(130));
    check_turn(
        "plugins.lock.json",
        &format!(r#"{{"plugins":{{}},"extra":{extra}}}"#),
        "item 1, key record",
        "cannot read the JSON file",
    );
}

#[test]
fn damaged_plugin_lock_stops_before_a_turn_and_recovers() {
    check_turn(
        "plugins.lock.json",
        r#"{"plugins":["private-canary"]}"#,
        "item 1, key plugins",
        "plugins must map names to objects",
    );
}

fn check_turn(file: &str, raw: &str, place: &str, why: &str) {
    let h = Home::new(&[]);
    for name in [
        "day/calendars.yaml",
        "mail.yaml",
        "profile.yaml",
        "settings.yaml",
        "sensitive-terms.txt",
        "work/sources.yaml",
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../profile/examples")
            .join(name);
        h.write(name, &fs::read_to_string(path).unwrap());
    }
    if file == "plugins.lock.json" {
        fs::create_dir_all(h.data.join("plugins")).unwrap();
        h.write(file, r#"{"plugins":{}}"#);
    }
    let path = h.data.join(file);
    let backup = fs::read(&path).ok();
    h.write(file, raw);
    let repair = if file == "work/tasks.yaml" && why == "id must be nonempty text" {
        "give the task a unique text id"
    } else {
        "restore it from a backup"
    };
    let message = format!("error: {file}, {place}: {why} (fix: {repair}). Nothing was changed.\n");
    guarded(&h, &["day", "watch", "once"], &message);
    if file == "plugins.lock.json" {
        guarded(&h, &["day", "watch", "on"], &message);
        // Status loads the plugin's redaction terms before it prints anything.
        guarded(&h, &["day", "watch", "status"], &message);
    } else if file == "day/2026-10-19.jsonl" {
        // Summary counts by kind, even for rows an append cannot match.
        let status = h.ok(NOW, &["day", "watch", "status"]);
        assert!(
            status.contains("today:") && !status.contains("nothing yet"),
            "{status}"
        );
    } else {
        assert!(h.ok(NOW, &["day", "watch", "status"]).contains("today:"));
    }
    if matches!(
        file,
        "work/sources.yaml" | "work/connectors.yaml" | "day/cursors.json"
    ) {
        guarded(&h, &["start", "--no-watch", "--no-web"], &message);
    }
    if let Some(data) = backup {
        fs::write(path, data).unwrap()
    } else {
        fs::remove_file(path).unwrap()
    }
    if file == "day/notifications.json" {
        // A restored empty object has no notices, just like a missing file.
        h.write(file, "{}");
    }
    assert!(h.ok(NOW, &["day", "watch", "once"]).contains("cycle:"));
    if file == "plugins.lock.json" {
        assert!(h.ok(NOW, &["day", "watch", "status"]).contains("today:"));
    }
}

#[test]
fn refresh_refuses_damaged_records_while_status_still_answers() {
    for case in [
        (
            "work/evidence.jsonl",
            "{\"id\":\"private\",\"at\":null}",
            "line 1",
            "at must be a nonempty timestamp",
        ),
        ("work/evidence.jsonl", "{}", "line 1", "id must be text"),
        (
            "work/evidence.jsonl",
            "{\"id\":\"first\"}\n\n{\"id\":\"private\",\"at\":null}",
            "line 3",
            "at must be a nonempty timestamp",
        ),
        (
            "work/evidence.jsonl",
            "{\"id\":\"first\"}\nnot-json",
            "line 2",
            "cannot read the JSON record",
        ),
        (
            "work/feed/events.jsonl",
            "{\"id\":\"hidden\",\"personal\":3}",
            "line 1",
            "personal must be a boolean",
        ),
        (
            "work/feed/originals.jsonl",
            "{}",
            "line 1",
            "id must be text",
        ),
        (
            "work/feed-rules.yaml",
            "rules:\n- when: {kind: 5}\n",
            "line 2",
            "invalid feed rule when",
        ),
        (
            "day/notifications.json",
            r#"{"items":[{"id":"x","key":"y","refs":[3]}]}"#,
            "item 1, key refs",
            "invalid notification refs",
        ),
        (
            "day/2026-10-19.jsonl",
            "{}",
            "line 1",
            "missing or invalid result id",
        ),
        (
            "day/2026-10-19.jsonl",
            r#"{"id":"private","title":5}"#,
            "line 1",
            "title must be text",
        ),
        (
            "work/tasks.yaml",
            "tasks:\n- id: 4\n  title: private\n",
            "line 2",
            "id must be nonempty text",
        ),
        (
            "work/tasks.yaml",
            "tasks:\n- id: private\n  links: 3\n  title: private\n",
            "line 3",
            "links must be a list of links",
        ),
        (
            "goals.yaml",
            "long_term:\n",
            "line 1",
            "long_term must be a list",
        ),
        (
            "goals.yaml",
            "long_term:\n- 3\n",
            "line 2",
            "long_term must be a list of mappings",
        ),
        (
            "day/plan-2026-10-19.json",
            "{}",
            "item 1, key schedule",
            "schedule must be a list",
        ),
        (
            "day/cursors.json",
            r#"{"mail":{"last_good":"29.11.2026"}}"#,
            "item 1, key last_good",
            "last_good must be an ISO timestamp",
        ),
    ] {
        check_turn(case.0, case.1, case.2, case.3)
    }
}

#[test]
fn sources_are_checked_before_any_command_or_request() {
    for authors in ["3", "true", "2026-12-31", "{3: private}"] {
        check_turn(
            "work/sources.yaml",
            &format!("sources:\n- kind: git\n  path: .\n  authors: {authors}\n"),
            "line 4",
            "authors must be text, a list or a mapping with text keys",
        );
    }
}

#[test]
fn sealed_evidence_identifies_the_item_without_quoting_the_value() {
    let h = Home::new(&[]);
    fs::remove_file(h.data.join(".plaintext")).unwrap();
    let key = careerbrew_vault::synthetic::key_for_data(&h.data, &h.base.join("backup.key"), true)
        .unwrap();
    let raw = b"{\"id\":\"first\"}\n\n{\"id\":\"second\"}\n{\"id\":\"private\",\"at\":null}\n";
    let path = h.data.join("work/evidence.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, careerbrew_vault::seal(&key, raw).unwrap()).unwrap();
    guarded(&h,&["day","watch","once"],"error: work/evidence.jsonl, item 3, key at: at must be a nonempty timestamp (fix: restore it from a backup). Nothing was changed.\n");
    fs::remove_file(path).unwrap();
    h.ok(NOW, &["day", "watch", "status"]);
}
