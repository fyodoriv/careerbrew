//! `tests/unit/test_telemetry.py`: the key lookups and `telemetry users`.
//! Every home, key and collector is made here; no request leaves this machine.
#[path = "common/lock_probe.rs"]
mod lock_probe;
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
// Recorded answers from a folder that is not there: no request leaves.
const NOWHERE: (&str, &str) = ("CAREERBREW_HTTP_FIXTURES", "/nonexistent/fixtures");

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

/// A folder whose `security` finds nothing.
fn no_keychain(home: &Home) -> String {
    let bin = home.base.join("no-keychain");
    fs::create_dir_all(&bin).unwrap();
    let tool = bin.join("security");
    fs::write(&tool, "#!/bin/sh\nexit 44\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    bin.to_str().unwrap().to_owned()
}

/// `telemetry users`. It reaches a local collector or recorded answers, and
/// never the real Keychain tool.
fn users(home: &Home, envs: &[(&str, &str)], more: &[&str]) -> Ran {
    let bin = no_keychain(home);
    let mut all = vec![("PATH", bin.as_str())];
    if !envs
        .iter()
        .any(|(name, _)| *name == "CAREERBREW_POSTHOG_API_URL")
    {
        all.push(NOWHERE);
    }
    all.extend_from_slice(envs);
    home.run_with(NOW, &all, &[USERS, more].concat())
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
    let empty = no_keychain(&home);
    for path in [empty.as_str(), "/nonexistent"] {
        let out = status(&[("PATH", path), ("USER", "synthetic")]);
        assert!(out.contains("key: none"), "{path}: {out}");
    }
}

fn packaged_key_files(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for (folder, legacy) in [
        ("crates/cbcli/src", false),
        ("crates/cbcli/src/steps", false),
        ("config", false),
        ("src/careerbrew", true),
    ] {
        let entries = match fs::read_dir(root.join(folder)) {
            Ok(entries) => entries,
            Err(error) if legacy && error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => panic!("{folder}: {error}"),
        };
        found.extend(
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.contains("key") && name.ends_with(".txt"))
                .map(|name| format!("{folder}/{name}")),
        );
    }
    found
}

#[test]
fn no_key_file_is_in_the_packaged_source() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = packaged_key_files(&source);
    assert!(found.is_empty(), "{found:?}");

    // The scan still detects a key file in a checkout with no Python package.
    let native = tempfile::tempdir().unwrap();
    fs::create_dir_all(native.path().join("crates/cbcli/src/steps")).unwrap();
    fs::create_dir(native.path().join("config")).unwrap();
    let planted = "crates/cbcli/src/steps/fixture-key.txt";
    fs::write(native.path().join(planted), "").unwrap();
    assert_eq!(packaged_key_files(native.path()), [planted]);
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

const START: &[&str] = &["start", "--no-watch", "--no-web", "--no-refresh"];
// A start takes a local time with no offset.
const START_NOW: &str = "2026-11-30T09:00:00";
const ON: &[&str] = &["telemetry", "on"];
const SEND: &[&str] = &["telemetry", "send"];
const PREVIEW: &[&str] = &["telemetry", "send", "--dry-run", "--json"];
const QUESTION: &str = "share anonymous usage counts?";

/// The checkout this test was built from: a start reads its step files.
fn checkout() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap().to_str().unwrap().to_owned()
}

/// The switches off, a made-up key, and a collector that records requests.
fn sending(home: &Home, more: &[(&str, &str)], args: &[&str], server: &Fixture) -> Ran {
    let (url, key, repo) = (address(server), write_key(), checkout());
    let mut envs = vec![
        ("DO_NOT_TRACK", "0"),
        ("CAREERBREW_EVENTS", "on"),
        ("CAREERBREW_TELEMETRY_URL", url.as_str()),
        ("CAREERBREW_POSTHOG_KEY", key.as_str()),
        ("CAREERBREW_NATIVE_REPO", repo.as_str()),
    ];
    envs.extend_from_slice(more);
    let now = if args == START { START_NOW } else { NOW };
    home.run_with(now, &envs, args)
}

/// The exit code and screen of a start on a terminal with `typed` waiting.
fn started(home: &Home, more: &[(&str, &str)], typed: &str) -> (i32, String) {
    let (key, repo) = (write_key(), checkout());
    let mut envs = vec![
        ("DO_NOT_TRACK", "0"),
        ("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9"),
        ("CAREERBREW_POSTHOG_KEY", key.as_str()),
        ("CAREERBREW_NATIVE_REPO", repo.as_str()),
    ];
    envs.extend_from_slice(more);
    home.tty_typed(START_NOW, &envs, START, typed)
}

/// What a person at a terminal sees from a start when `typed` is waiting.
fn asked(home: &Home, more: &[(&str, &str)], typed: &str) -> String {
    let (code, screen) = started(home, more, typed);
    assert_eq!(code, 0, "{screen}");
    screen
}

fn saved(home: &Home, name: &str) -> String {
    fs::read_to_string(home.data.join(name)).unwrap_or_default()
}

fn role(text: &str, settings: &str) -> Home {
    let home = home();
    home.write("machine.yaml", text);
    home.write("settings.yaml", settings);
    home.write(
        "logs/events.jsonl",
        "{\"ts\": \"2026-11-20T08:00:00+00:00\", \"event\": \"cli.run\", \"command\": \"start\"}\n",
    );
    home
}

/// A home with no data file: a native start takes this one. A file that
/// differs from its shipped example hands a start to Python.
fn bare() -> Home {
    Home::new(&[])
}

// A command that reads no machine file; the daily send runs after it.
const PLAIN: &[&str] = &["actions"];
const LATER: &str = "2026-11-20T10:00:00+00:00";

/// A yes from long ago with its event still queued.
fn waiting(home: &Home) {
    home.write(
        "telemetry.json",
        "{\"install_id\": \"0123456789abcdef0123456789abcdef\", \"telemetry_consent_time\": \"2000-01-01T00:00:00Z\", \"offset\": 0}",
    );
}

/// Runs `PLAIN` with the switches off, to a local collector or nowhere.
fn automatic(home: &Home, server: Option<&Fixture>) {
    let (key, url) = (write_key(), server.map(address));
    let mut envs = vec![
        ("DO_NOT_TRACK", "0"),
        ("CAREERBREW_EVENTS", "on"),
        ("CAREERBREW_POSTHOG_KEY", key.as_str()),
    ];
    match &url {
        Some(url) => envs.push(("CAREERBREW_TELEMETRY_URL", url.as_str())),
        None => envs.push(NOWHERE),
    }
    let (code, out, err) = home.run_with(LATER, &envs, PLAIN);
    assert_eq!(code, 0, "{out}{err}");
}

/// Every file and folder of the data folder.
fn listed(dir: &Path) -> Vec<String> {
    let mut all = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(listed(&path));
        }
        all.push(path.display().to_string());
    }
    all.sort();
    all
}

#[test]
fn a_start_with_no_terminal_asks_nothing_and_sends_nothing() {
    let (home, server) = (bare(), answer(&json!({})));
    let (code, out, err) = sending(&home, &[], START, &server);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!err.contains(QUESTION) && !out.contains(QUESTION), "{err}");
    assert!(!saved(&home, "settings.yaml").contains("telemetry_consent"));
    let (code, out, err) = sending(&home, &[], SEND, &server);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("nothing sent: not answered"), "{out}");
    assert!(server.seen().is_empty());
}

#[test]
fn the_question_names_what_and_where_and_is_not_asked_again() {
    let home = bare();
    let screen = asked(&home, &[], "y\n");
    for part in [
        "What is sent",
        "never sent",
        "PostHog EU",
        "telemetry send --dry-run",
    ] {
        assert!(screen.contains(part), "{part}: {screen}");
    }
    assert!(saved(&home, "settings.yaml").contains("telemetry_consent: 'yes'"));
    assert!(saved(&home, "telemetry.json").contains("telemetry_consent_time"));
    let again = asked(&home, &[], "n\n");
    assert!(!again.contains(QUESTION), "{again}");
    assert!(saved(&home, "settings.yaml").contains("telemetry_consent: 'yes'"));
}

#[test]
fn the_question_is_never_asked_in_ci_or_with_an_off_switch() {
    for switch in [("CI", "true"), ("DO_NOT_TRACK", "1")] {
        let home = bare();
        let screen = asked(&home, &[switch], "y\n");
        assert!(!screen.contains(QUESTION), "{switch:?}: {screen}");
        assert!(!saved(&home, "settings.yaml").contains("telemetry_consent"));
    }
}

#[test]
fn no_answer_asks_again_at_most_once_a_day_and_three_times() {
    let home = bare();
    assert!(asked(&home, &[], "\n").contains(QUESTION));
    let same_day = asked(&home, &[], "\n");
    assert!(!same_day.contains(QUESTION), "{same_day}");
    let mut state: Value = serde_json::from_str(&saved(&home, "telemetry.json")).unwrap();
    assert_eq!(state["ask_count"], 1);
    state["asked_day"] = json!("2000-01-01");
    state["ask_count"] = json!(3);
    home.write("telemetry.json", &state.to_string());
    let fourth = asked(&home, &[], "y\n");
    assert!(!fourth.contains(QUESTION), "{fourth}");
}

#[test]
fn two_terminals_never_both_ask() {
    for _ in 0..50 {
        two_terminals_never_both_ask_once();
    }
}

fn two_terminals_never_both_ask_once() {
    let home = bare();
    let lock = fs::File::create(home.data.join("telemetry-ask.lock")).unwrap();
    lock_probe::acquire(&lock).unwrap();
    let screen = asked(&home, &[], "y\n");
    assert!(!screen.contains(QUESTION), "{screen}");
    assert!(!saved(&home, "telemetry.json").contains("ask_count"));
    drop(lock);
    assert!(asked(&home, &[], "y\n").contains(QUESTION));
}

#[test]
fn a_corporate_machine_with_no_answer_sends_nothing() {
    let (home, server) = (role("role: corporate\n", ""), answer(&json!({})));
    let (code, out, err) = sending(&home, &[], PREVIEW, &server);
    assert_eq!(code, 0, "{err}");
    let preview: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(preview["would_send"], false, "{out}");
    assert!(
        preview["why"].as_str().unwrap().contains("corporate"),
        "{out}"
    );
    let screen = started(&home, &[], "y\n").1;
    assert!(!screen.contains(QUESTION), "{screen}");
    automatic(&home, Some(&server));
    assert!(server.seen().is_empty());
}

#[test]
fn an_opt_in_with_no_personal_role_writes_nothing() {
    const NO_ROLE: &str = "names no known role";
    for (machine, why) in [
        ("role: corporate\n", "corporate"),
        ("role: [\n", "unreadable"),
        ("role: unknown\n", NO_ROLE),
        ("role: Personal\n", NO_ROLE),
        ("label: test\n", NO_ROLE),
        ("", NO_ROLE),
    ] {
        let home = role(machine, "");
        let before = listed(&home.data);
        let server = answer(&json!({}));
        let (key, read, url) = (write_key(), read_key(), address(&server));
        // The default destination is PostHog; the second run names a proxy.
        for proxy in [None, Some(url.as_str())] {
            let mut envs = vec![
                ("DO_NOT_TRACK", "0"),
                ("CAREERBREW_POSTHOG_KEY", key.as_str()),
                ("CAREERBREW_POSTHOG_PERSONAL_KEY", read.as_str()),
            ];
            if proxy.is_none() {
                envs.push(NOWHERE);
            }
            if let Some(url) = proxy {
                envs.push(("CAREERBREW_TELEMETRY_URL", url));
                envs.push(("CAREERBREW_POSTHOG_API_URL", url));
            }
            let (code, out, err) = home.run_with(NOW, &envs, ON);
            assert_eq!(code, 2, "{machine:?}: {out}{err}");
            assert!(out.starts_with("error: "), "{machine:?}: {out}");
            assert!(out.contains(why), "{machine:?}: {out}");
            if proxy.is_some() {
                let (code, out, err) = home.run_with(NOW, &envs, USERS);
                assert_ne!(code, 0, "{machine:?}: {out}{err}");
            }
        }
        assert!(server.seen().is_empty(), "{machine:?}");
        assert_eq!(listed(&home.data), before, "{machine:?}");
    }
}

#[test]
fn a_start_with_no_personal_role_never_asks() {
    let server = answer(&json!({}));
    let url = address(&server);
    let envs = [("CAREERBREW_TELEMETRY_URL", url.as_str())];
    // Corporate start is native. A damaged record stops the start. Roles that
    // the prompt cannot read still hand over.
    for (machine, expected) in [
        ("role: corporate\n", 0),
        ("role: [\n", 1),
        ("role: unknown\n", 64),
        ("role: Personal\n", 64),
        ("label: test\n", 64),
        ("", 64),
    ] {
        let home = Home::new(&[("machine.yaml", machine)]);
        let (code, screen) = started(&home, &envs, "y\n");
        assert_eq!(code, expected, "{machine:?}: {screen}");
        assert!(!screen.contains(QUESTION), "{machine:?}: {screen}");
        assert!(!saved(&home, "settings.yaml").contains("telemetry_consent"));
        assert!(!home.data.join("telemetry.json").exists(), "{machine:?}");
    }
    assert!(server.seen().is_empty());
}

#[test]
fn a_restored_yes_on_a_corporate_or_damaged_machine_never_sends() {
    for machine in ["role: corporate\n", "role: [\n", "role: Personal\n"] {
        let home = role(machine, "telemetry_consent: 'yes'\n");
        let server = answer(&json!({}));
        let (key, url) = (write_key(), address(&server));
        for proxy in [None, Some(url.as_str())] {
            let mut envs = vec![
                ("DO_NOT_TRACK", "0"),
                ("CAREERBREW_EVENTS", "on"),
                ("CAREERBREW_POSTHOG_KEY", key.as_str()),
            ];
            match proxy {
                Some(url) => envs.push(("CAREERBREW_TELEMETRY_URL", url)),
                None => envs.push(NOWHERE),
            }
            let (code, out, err) = home.run_with(NOW, &envs, SEND);
            assert_eq!(code, 0, "{machine:?}: {out}{err}");
            assert!(out.starts_with("nothing sent: "), "{machine:?}: {out}");
            let (code, out, err) = home.run_with(NOW, &envs, ON);
            assert_eq!(code, 2, "{machine:?}: {out}{err}");
        }
        automatic(&home, Some(&server));
        assert!(!home.data.join("telemetry.json").exists(), "{machine:?}");
        // With an event ready to go, the automatic send still does nothing.
        waiting(&home);
        automatic(&home, Some(&server));
        automatic(&home, None);
        assert!(
            !saved(&home, "telemetry.json").contains("last_attempt_day"),
            "{machine:?}"
        );
        assert!(server.seen().is_empty(), "{machine:?}");
    }
    // The control: the same home with a personal role does send.
    let home = role("role: personal\n", "telemetry_consent: 'yes'\n");
    let server = answer(&json!({}));
    waiting(&home);
    automatic(&home, Some(&server));
    assert_eq!(server.seen().len(), 1);
}

#[test]
fn a_change_to_corporate_stops_a_saved_yes_and_the_query() {
    let (home, server) = (role("role: personal\n", ""), answer(&json!({})));
    let (code, out, err) = sending(&home, &[], ON, &server);
    assert_eq!(code, 0, "{out}{err}");
    home.write("machine.yaml", "role: corporate\n");
    // An old yes, and an event dated after it, wait to go.
    waiting(&home);
    home.write(
        "logs/events.jsonl",
        "{\"ts\": \"2026-11-20T09:30:00+00:00\", \"event\": \"cli.run\", \"command\": \"review\"}\n",
    );
    automatic(&home, Some(&server));
    let (_, out, _) = sending(&home, &[], PREVIEW, &server);
    let preview: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(preview["would_send"], false, "{out}");
    let (_, out, _) = sending(&home, &[], SEND, &server);
    assert!(out.starts_with("nothing sent: "), "{out}");
    let (key, url) = (read_key(), address(&server));
    let query = [
        ("CAREERBREW_POSTHOG_API_URL", url.as_str()),
        ("CAREERBREW_POSTHOG_PERSONAL_KEY", key.as_str()),
    ];
    let (code, out, err) = sending(&home, &query, USERS, &server);
    assert_ne!(code, 0, "{out}{err}");
    assert!(format!("{out}{err}").contains("corporate"), "{out}{err}");
    assert!(server.seen().is_empty());
    // The control: with the personal role back, the waiting event goes.
    home.write("machine.yaml", "role: personal\n");
    automatic(&home, Some(&server));
    assert_eq!(server.seen().len(), 1);
}
