//! `tests/unit/test_telemetry.py`: the key lookups and `telemetry users`.
//! Every home, key and collector is made here; no request leaves this machine.
mod port_home;

use careerbrew_voice::http::{Fixture, Reply};
use port_home::{Home, Ran};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const USERS: &[&str] = &["telemetry", "users"];
const STATUS: &[&str] = &["telemetry", "status"];

fn read_key() -> String {
    ["phx", "fixture0000"].join("_")
}

fn write_key() -> String {
    ["phc", "synthetic0000"].join("_")
}

fn home() -> Home {
    Home::new(&[
        ("machine.yaml", "role: personal\n"),
        ("settings.yaml", "timezone: Etc/UTC\n"),
    ])
}

fn address(server: &Fixture) -> String {
    server.url().strip_suffix("/v1").unwrap().to_owned()
}

fn answer(body: &Value) -> Fixture {
    Fixture::start(vec![Reply::Json(200, body.to_string().into_bytes()); 2]).unwrap()
}

/// A folder whose `security` answers `value` for the service `service`.
fn keychain(home: &Home, service: &str, value: &str) -> String {
    let bin = home.base.join("keychain");
    fs::create_dir_all(&bin).unwrap();
    let tool = bin.join("security");
    let script = format!("#!/bin/sh\n[ \"$3\" = {service} ] && echo '{value}'\n");
    fs::write(&tool, script).unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    bin.to_str().unwrap().to_owned()
}

fn users(home: &Home, envs: &[(&str, &str)], more: &[&str]) -> Ran {
    home.run_with(NOW, envs, &[USERS, more].concat())
}

fn repo_fixtures() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/http")
        .to_str()
        .unwrap()
        .to_owned()
}

#[test]
fn users_prints_only_the_count_from_the_recorded_answer() {
    let home = home();
    let (fixtures, key) = (repo_fixtures(), read_key());
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", fixtures.as_str()),
        ("CAREERBREW_POSTHOG_PERSONAL_KEY", key.as_str()),
    ];
    let (code, out, err) = users(&home, &envs, &["--days", "28"]);
    assert_eq!((code, out.as_str()), (0, "42\n"), "{err}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("public installs only"), "{err}");
    assert!(err.contains("corporate use never reaches PostHog"), "{err}");
    assert!(!err.contains(&key));
}

#[test]
fn users_asks_for_distinct_run_installs_in_the_window_with_the_key_as_a_bearer() {
    let home = home();
    let server = answer(&json!({"results": [[7]]}));
    let (url, key) = (address(&server), read_key());
    let envs = [
        ("CAREERBREW_POSTHOG_API_URL", url.as_str()),
        ("CAREERBREW_POSTHOG_PERSONAL_KEY", key.as_str()),
    ];
    let (code, out, err) = users(&home, &envs, &["--days", "7", "--project", "12345"]);
    assert_eq!((code, out.as_str()), (0, "7\n"), "{err}");
    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, "/api/projects/12345/query/");
    assert_eq!(seen[0].authorization, Some(format!("Bearer {key}")));
    assert_eq!(
        seen[0].body,
        Some(
            json!({"query": {"kind": "HogQLQuery", "query": "SELECT count(DISTINCT distinct_id) FROM events WHERE event = 'cli.run' AND timestamp >= now() - INTERVAL 7 DAY"}})
        )
    );
}

#[test]
fn users_with_no_read_key_names_the_fix_and_prints_no_number() {
    let home = home();
    let (fixtures, key) = (repo_fixtures(), write_key());
    // The write-only project key is not a read key.
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", fixtures.as_str()),
        ("CAREERBREW_POSTHOG_KEY", key.as_str()),
        ("CAREERBREW_POSTHOG_PERSONAL_KEY", ""),
    ];
    let (code, out, err) = users(&home, &envs, &[]);
    assert_eq!((code, out.as_str()), (2, ""), "{err}");
    assert!(
        err.contains("careerbrew secret set posthog_personal_key"),
        "{err}"
    );
    assert!(!err.contains(&key));
}

#[test]
fn the_read_key_comes_from_the_variable_then_the_keychain() {
    let home = home();
    let server = answer(&json!({"results": [[1]]}));
    let url = address(&server);
    let saved = ["phx", "fromkeychain"].join("_");
    let bin = keychain(&home, "posthog_personal_key", &saved);
    let found = [
        ("CAREERBREW_POSTHOG_API_URL", url.as_str()),
        ("PATH", bin.as_str()),
        ("USER", "synthetic"),
    ];
    let (code, _, err) = users(&home, &found, &[]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        server.seen()[0].authorization,
        Some(format!("Bearer {saved}"))
    );
    // A set variable ends the lookup, also when it is empty or has a wrong shape.
    let project = ["phc", "projectkey"].join("_");
    let spaced = ["phx", "two words"].join("_");
    for bad in ["", project.as_str(), spaced.as_str(), "phx_", "token"] {
        let envs = [&found[..], &[("CAREERBREW_POSTHOG_PERSONAL_KEY", bad)]].concat();
        let (code, out, err) = users(&home, &envs, &[]);
        assert_eq!((code, out.as_str()), (2, ""), "{bad}: {err}");
    }
    // No Keychain tool reads as no key.
    let none = [found[0], ("PATH", "/nonexistent"), found[2]];
    let (code, _, err) = users(&home, &none, &[]);
    assert_eq!(code, 2, "{err}");
    assert_eq!(server.seen().len(), 1);
}

#[test]
fn users_refuses_an_answer_with_no_whole_count() {
    let home = home();
    let key = read_key();
    for (body, why) in [
        (json!({"results": []}), "no count"),
        (json!({"results": [["42"]]}), "not a whole number"),
        (json!({"results": [[-1]]}), "not a whole number"),
        (json!({"results": [[true]]}), "not a whole number"),
        (json!({"error": "x"}), "no count"),
    ] {
        let server = answer(&body);
        let url = address(&server);
        let envs = [
            ("CAREERBREW_POSTHOG_API_URL", url.as_str()),
            ("CAREERBREW_POSTHOG_PERSONAL_KEY", key.as_str()),
        ];
        let (code, out, err) = users(&home, &envs, &[]);
        assert_eq!((code, out.as_str()), (1, ""), "{body}: {err}");
        assert!(err.contains(why), "{body}: {err}");
    }
}

#[test]
fn users_names_a_refused_key_without_printing_it() {
    let home = home();
    let fixtures = home.base.join("http");
    fs::create_dir_all(fixtures.join("eu.posthog.com")).unwrap();
    fs::write(
        fixtures.join("eu.posthog.com/api_projects_current_query.json"),
        "{\"__status\": 403}",
    )
    .unwrap();
    let key = read_key();
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
        ("CAREERBREW_POSTHOG_PERSONAL_KEY", key.as_str()),
    ];
    let (code, out, err) = users(&home, &envs, &[]);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(
        err.contains("PostHog answered 403") && err.contains("query:read"),
        "{err}"
    );
    assert!(!err.contains(&key));
}

#[test]
fn users_is_refused_by_a_host_policy_that_leaves_out_posthog() {
    let home = home();
    let source = home.base.join("source");
    fs::create_dir(&source).unwrap();
    fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: sample\nversion: '1'\npolicy: {allowed_hosts: [example.com]}\n",
    )
    .unwrap();
    home.ok(NOW, &["plugin", "add", source.to_str().unwrap()]);
    let (fixtures, key) = (repo_fixtures(), read_key());
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", fixtures.as_str()),
        ("CAREERBREW_POSTHOG_PERSONAL_KEY", key.as_str()),
    ];
    let (code, out, err) = users(&home, &envs, &[]);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(err.contains("eu.posthog.com"), "{err}");
}

#[test]
fn users_refuses_a_window_out_of_range() {
    let home = home();
    for days in ["0", "366", "7.5"] {
        let (code, _, err) = users(&home, &[], &["--days", days]);
        assert_eq!(code, 2, "{days}: {err}");
        assert!(err.contains("1 to 365"), "{days}: {err}");
    }
}

#[test]
fn users_refuses_a_project_that_is_not_an_id() {
    let home = home();
    let key = read_key();
    let envs = [("CAREERBREW_POSTHOG_PERSONAL_KEY", key.as_str())];
    let (code, out, err) = users(&home, &envs, &["--project", "../admin"]);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(err.contains("project id"), "{err}");
}

#[test]
fn the_write_key_comes_from_the_variable_then_the_keychain() {
    let home = home();
    let key = write_key();
    let bin = keychain(&home, "posthog_key", &key);
    let found = [("PATH", bin.as_str()), ("USER", "synthetic")];
    let status = |envs: &[(&str, &str)]| {
        let (code, out, err) = home.run_with(NOW, envs, STATUS);
        assert_eq!(code, 0, "{out}{err}");
        assert!(!out.contains(&key) && !err.contains(&key));
        out
    };
    let out = status(&found);
    assert!(out.contains("key: keychain"), "{out}");
    let from_env = [&found[..], &[("CAREERBREW_POSTHOG_KEY", key.as_str())]].concat();
    let out = status(&from_env);
    assert!(out.contains("key: env"), "{out}");
    let wrong = [&found[..], &[("CAREERBREW_POSTHOG_KEY", "not-a-key")]].concat();
    let out = status(&wrong);
    assert!(out.contains("key: none"), "{out}");
    // No Keychain entry, and then no Keychain tool: no key, and none is committed.
    for path in ["/usr/bin:/bin", "/nonexistent"] {
        let out = status(&[("PATH", path), ("USER", "synthetic")]);
        assert!(out.contains("key: none"), "{path}: {out}");
    }
}

#[test]
fn no_key_file_is_in_the_packaged_source() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/careerbrew");
    let found: Vec<_> = fs::read_dir(source)
        .into_iter()
        .flatten()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("key") && name.ends_with(".txt"))
        .collect();
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn the_write_key_never_appears_in_output_logs_or_saved_state() {
    let home = Home::new(&[
        ("machine.yaml", "role: personal\n"),
        (
            "settings.yaml",
            "timezone: Etc/UTC\ntelemetry_consent: 'yes'\n",
        ),
        (
            "telemetry.json",
            "{\"install_id\": \"0123456789abcdef0123456789abcdef\", \"telemetry_consent_time\": \"2000-01-01T00:00:00Z\", \"offset\": 0}",
        ),
        (
            "logs/events.jsonl",
            "{\"ts\": \"2026-11-20T08:00:00Z\", \"event\": \"cli.run\", \"command\": \"review\", \"status\": \"ok\"}\n",
        ),
    ]);
    let server = Fixture::start(vec![Reply::Json(500, b"{}".to_vec()); 4]).unwrap();
    let (url, key) = (address(&server), write_key());
    let envs = [
        ("CAREERBREW_TELEMETRY_URL", url.as_str()),
        ("CAREERBREW_POSTHOG_KEY", key.as_str()),
        ("CAREERBREW_EVENTS", "on"),
        ("DO_NOT_TRACK", "0"),
    ];
    for args in [
        STATUS,
        &["telemetry", "send", "--dry-run"],
        &["telemetry", "on"],
        &["telemetry", "send"],
    ] {
        let (_, out, err) = home.run_with(NOW, &envs, args);
        assert!(
            !out.contains(&key) && !err.contains(&key),
            "{args:?}: {out}{err}"
        );
    }
    assert!(!server.seen().is_empty(), "the send reached the collector");
    for file in ["logs/events.jsonl", "telemetry.json", "settings.yaml"] {
        assert!(!home.read(file).contains(&key), "{file}");
    }
}
