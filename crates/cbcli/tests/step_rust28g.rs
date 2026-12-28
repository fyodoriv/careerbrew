//! rust-28g native handlers: parity with the Python CLI in synthetic homes
//! for "telemetry.users", "indie.dashboard", "career.gain.add",
//! "career.gain.judge" and "career.gains".
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};

use common::*;
#[path = "common/terminal.rs"]
mod terminal;
use terminal::assert_same_tty;

const NOW: &str = "2026-12-01T10:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

const GAINS: (&str, &str) = (
    "career/gains.jsonl",
    "{\"id\": \"g001\", \"stage\": \"reply\", \"tool\": \"careerbrew\", \"how\": \"synthetic\", \"evidence\": \"event:cli.run@2026-11-02T10:00:00Z\", \"evidence_kind\": \"event\", \"day\": \"2026-11-02\", \"spend_usd\": 20.0, \"added_at\": \"2026-11-02T10:00:00+00:00\", \"state\": \"confirmed\", \"rounds\": [{\"at\": \"2026-11-03T10:00:00+00:00\", \"result\": \"confirmed\", \"votes\": {\"caused\": 2, \"helped\": 1, \"no\": 0}, \"cited\": 3}]}\n\
     {\"id\": \"g002\", \"stage\": \"screen\", \"tool\": \"agentbrew\", \"how\": \"synthetic\", \"evidence\": \"https://github.com/example/tool/pull/7\", \"evidence_kind\": \"url\", \"day\": \"2026-11-20\", \"spend_usd\": 120.0, \"added_at\": \"2026-11-20T10:00:00+00:00\", \"state\": \"rejected\", \"rounds\": [{\"at\": \"2026-11-21T10:00:00+00:00\", \"result\": \"rejected\"}]}\n\
     {\"id\": \"g003\", \"stage\": \"staff-evidence\", \"tool\": \"careerbrew\", \"how\": \"synthetic\", \"evidence\": \"https://github.com/example/tool/commit/abcdef0\", \"evidence_kind\": \"url\", \"day\": \"2026-11-28\", \"spend_usd\": 10.0, \"added_at\": \"2026-11-28T10:00:00+00:00\", \"state\": \"unconfirmed\", \"rounds\": [{\"votes\": {\"no\": 3}}, {\"votes\": {\"helped\": 1, \"no\": 2}}], \"task\": \"t9\"}\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn same(home: &Home, args: &[&str], label: &str) {
    if let Some((_, path)) = home
        .env
        .iter()
        .find(|(key, _)| key == "CAREERBREW_HTTP_FIXTURES")
    {
        let fixture =
            std::path::Path::new(path).join("eu.posthog.com/api_projects_current_query.json");
        let inputs = serde_json::json!([
            oracle::start(home, args),
            std::fs::read_to_string(fixture).ok(),
            label
        ]);
        let key = format!("http/{}", oracle::next_case());
        let expected = oracle::answer(&key, inputs, || {
            let (got, _) = common::compare_live(home, args, true, label);
            oracle::result(&got)
        });
        assert_eq!(
            oracle::result(&observe(home, args, &Side::Native)),
            expected,
            "{label}"
        );
    } else {
        assert_same(home, args, true, label);
    }
}

fn http_fixtures(home: &mut Home, path: &std::path::Path) {
    home.aliases
        .push((path.display().to_string(), "<http-fixtures>"));
    with_env(home, "CAREERBREW_HTTP_FIXTURES", path.to_str().unwrap());
}

#[test]
fn telemetry_users_matches_python() {
    strict(NOW);
    let mut h = home("rust28g-users", &[ZONE, PLAIN]);
    with_env(&mut h, "CAREERBREW_POSTHOG_PERSONAL_KEY", "");
    same(&h, &["telemetry", "users"], "users no key");
    let mut plugin = prepare_setup(&Setup {
        id: "rust28g-users-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN],
    });
    with_env(&mut plugin, "CAREERBREW_POSTHOG_PERSONAL_KEY", "");
    same(
        &plugin,
        &["telemetry", "users"],
        "users no key with a plugin",
    );

    let mut profiled = home(
        "rust28g-users-profile",
        &[
            ZONE,
            PLAIN,
            ("profile.yaml", "sensitive: [public installs, read key]\n"),
        ],
    );
    let args = ["telemetry", "users"];
    with_env(&mut profiled, "CAREERBREW_POSTHOG_PERSONAL_KEY", "");
    same(&profiled, &args, "telemetry users with matching terms");
    let want = oracle::answer("users/stderr", oracle::start(&profiled, &args), || {
        let output = python(&profiled, &args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap();
        serde_json::json!(output.stderr)
    });
    let mut direct = std::process::Command::new(BIN);
    direct.args(args);
    base(&mut direct, &profiled);
    let native = direct.output().unwrap();
    assert_eq!(
        serde_json::json!(native.stderr),
        want,
        "telemetry stderr uses plain print"
    );
    same(
        &h,
        &["telemetry", "users", "--days", "7"],
        "users days no key",
    );
    same(
        &h,
        &["telemetry", "users", "--project", "12345"],
        "users project no key",
    );
    same(
        &h,
        &["telemetry", "users", "--project", "abc"],
        "users bad project",
    );
    same(&h, &["telemetry", "users", "--days", "0"], "users days 0");
    same(
        &h,
        &["telemetry", "users", "--days", "x"],
        "users days text",
    );
    with_env(&mut h, "CAREERBREW_POSTHOG_PERSONAL_KEY", "not-a-key");
    same(&h, &["telemetry", "users"], "users odd key");
    // A made-up value of the key shape, built at run time (no key literal).
    let shaped = ["phx", "fake"].join("_");
    // Recorded answers stand for PostHog, so no run here uses the network.
    let answers = tempfile::tempdir().unwrap();
    let recorded = answers
        .path()
        .join("eu.posthog.com/api_projects_current_query.json");
    std::fs::create_dir_all(recorded.parent().unwrap()).unwrap();
    let mut read = home("rust28g-users-read", &[ZONE, PLAIN]);
    http_fixtures(&mut read, answers.path());
    with_env(&mut read, "CAREERBREW_POSTHOG_PERSONAL_KEY", &shaped);
    same(&read, &["telemetry", "users"], "users no recorded answer");
    for (body, label) in [
        (r#"{"results": [[42]]}"#, "users count"),
        (r#"{"results": []}"#, "users no count"),
        (r#"{"results": [["7"]]}"#, "users count as text"),
        (r#"{"results": [[1.5]]}"#, "users count with a fraction"),
        (r#"{"results": [[true]]}"#, "users count as a flag"),
        (r#"{"__status": 401}"#, "users key refused"),
        (r#"{"__status": 500}"#, "users server error"),
        ("not JSON", "users answer is not JSON"),
    ] {
        std::fs::write(&recorded, body).unwrap();
        same(&read, &["telemetry", "users"], label);
    }
    users_keychain(answers.path(), &recorded);
    users_roles(answers.path(), &recorded);
    users_request();
    users_allowed(answers.path(), &recorded);
}

/// A written-out personal role is served. A corporate machine hands over: a
/// wrong address is named first, and a host that the plugin policy lists by
/// name gets the request from Python.
fn users_allowed(answers: &std::path::Path, recorded: &std::path::Path) {
    std::fs::write(recorded, r#"{"results": [[42]]}"#).unwrap();
    let args = ["telemetry", "users"];
    let mut personal = home(
        "rust28g-role-personal",
        &[ZONE, PLAIN, ("machine.yaml", "role: personal\n")],
    );
    with_env(
        &mut personal,
        "CAREERBREW_POSTHOG_PERSONAL_KEY",
        &shaped_key(),
    );
    http_fixtures(&mut personal, answers);
    same(&personal, &args, "users with the personal role");

    let corporate: &'static [(&'static str, &'static str)] =
        &[ZONE, PLAIN, ("machine.yaml", "role: corporate\n")];
    let mut wrong = home("rust28g-role-wrong-address", corporate);
    with_env(
        &mut wrong,
        "CAREERBREW_POSTHOG_API_URL",
        "ftp://eu.posthog.com",
    );
    same(&wrong, &args, "users wrong address");

    let (address, seen) = fake_posthog();
    let setup = Setup {
        id: "rust28g-role-allowed",
        cli: &[],
        files: corporate,
    };
    let mut listed = prepare_step(&setup, tempfile::tempdir().unwrap(), |h, _| {
        let plugin = h.home.join("sink");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(
            plugin.join("careerbrew-plugin.yaml"),
            "name: test-sink\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic sink.\npolicy:\n  allowed_hosts: [127.0.0.1]\n",
        )
        .unwrap();
        let done = oracle::setup_command(h, &["plugin", "add", plugin.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    });
    with_env(
        &mut listed,
        "CAREERBREW_POSTHOG_PERSONAL_KEY",
        &shaped_key(),
    );
    with_env(&mut listed, "CAREERBREW_POSTHOG_API_URL", &address);
    users_stopped(&listed, "CAREERBREW_POSTHOG_API_URL", "users listed host");
    assert_eq!(seen.lock().unwrap().len(), 0, "a corporate machine sent");
}

fn users_stopped(home: &Home, needle: &str, label: &str) {
    rust_stops(home, &["telemetry", "users"], needle, label);
}

/// Rust ends the command itself: exit 1, no output, and one sentence.
fn rust_stops(home: &Home, args: &[&str], needle: &str, label: &str) {
    let mut direct = std::process::Command::new(BIN);
    direct.args(args);
    base(&mut direct, home);
    let done = direct.output().unwrap();
    let error = String::from_utf8_lossy(&done.stderr);
    assert_eq!(done.status.code(), Some(1), "{label}: {error}");
    assert!(done.stdout.is_empty(), "{label}");
    assert!(error.contains(needle), "{label}: {error}");
}

/// No key variable: both sides ask the Keychain. A fake `security`, first in
/// `PATH`, answers, so no test reads the real login Keychain.
fn users_keychain(answers: &std::path::Path, recorded: &std::path::Path) {
    std::fs::write(recorded, r#"{"results": [[42]]}"#).unwrap();
    let output = std::process::Command::new("/usr/bin/id")
        .arg("-un")
        .output()
        .unwrap();
    assert!(output.status.success());
    let account = std::str::from_utf8(&output.stdout).unwrap().trim();
    let expected = format!("find-generic-password -s posthog_personal_key -a {account} -w");
    for (id, answer, label) in [
        ("rust28g-users-no-entry", "exit 44", "users Keychain empty"),
        (
            "rust28g-users-entry",
            "printf 'phx_%s\\n' fake",
            "users Keychain key",
        ),
    ] {
        let log = answers.join(id);
        let body = format!("echo \"$*\" >> '{}'\n{answer}", log.display());
        let mut h = home(id, &[ZONE, PLAIN]);
        fake_tools(&mut h, &[("security", &body)]);
        http_fixtures(&mut h, answers);
        same(&h, &["telemetry", "users"], label);
        let asked = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = asked.lines().collect();
        assert_eq!(
            lines.len(),
            if oracle::recording() { 4 } else { 1 },
            "{label}: unexpected lookup count"
        );
        assert!(
            lines.iter().all(|line| *line == expected),
            "{label}: unexpected Keychain arguments"
        );
    }
}

/// A role that may not send: Python's answer, and no request.
fn users_roles(answers: &std::path::Path, recorded: &std::path::Path) {
    std::fs::write(recorded, r#"{"results": [[42]]}"#).unwrap();
    let (address, seen) = fake_posthog();
    for (id, role) in [
        (
            "rust28g-role-corporate",
            Role::Text(&[ZONE, PLAIN, ("machine.yaml", "role: corporate\n")]),
        ),
        (
            "rust28g-role-unknown",
            Role::Text(&[ZONE, PLAIN, ("machine.yaml", "role: x\n")]),
        ),
        (
            "rust28g-role-list",
            Role::Text(&[ZONE, PLAIN, ("machine.yaml", "role: [personal]\n")]),
        ),
        ("rust28g-role-link", Role::Link),
        ("rust28g-role-folder", Role::Folder),
    ] {
        let files: &'static [(&'static str, &'static str)] = match role {
            Role::Text(files) => files,
            _ => &[ZONE, PLAIN],
        };
        let make = || {
            let setup = Setup {
                id,
                cli: &[],
                files,
            };
            let mut h = prepare_step(&setup, tempfile::tempdir().unwrap(), |h, _| {
                let path = h.data.join("machine.yaml");
                match role {
                    Role::Text(_) => {}
                    Role::Link => {
                        let target = h.home.join("role.yaml");
                        std::fs::write(&target, "role: personal\n").unwrap();
                        std::os::unix::fs::symlink(target, path).unwrap();
                    }
                    Role::Folder => std::fs::create_dir(path).unwrap(),
                }
            });
            with_env(&mut h, "CAREERBREW_POSTHOG_PERSONAL_KEY", &shaped_key());
            h
        };
        // The default address, with a recorded answer that must not be read.
        let mut h = make();
        http_fixtures(&mut h, answers);
        same(&h, &["telemetry", "users"], id);
        // A local server that would answer any request.
        let mut h = make();
        with_env(&mut h, "CAREERBREW_POSTHOG_API_URL", &address);
        users_stopped(&h, "CAREERBREW_POSTHOG_API_URL", id);
        assert_eq!(seen.lock().unwrap().len(), 0, "{id}: a request left");
    }
}

#[derive(Clone, Copy)]
enum Role {
    Text(&'static [(&'static str, &'static str)]),
    Link,
    Folder,
}

/// The command against a local server: what it sends, and what it hands over.
fn users_request() {
    let (address, seen) = fake_posthog();
    let key = shaped_key();
    let make = |id| {
        let mut h = home(id, &[ZONE, PLAIN]);
        with_env(&mut h, "CAREERBREW_POSTHOG_PERSONAL_KEY", &shaped_key());
        h
    };
    let mut h = make("rust28g-users-local");
    h.aliases.push((address.clone(), "<posthog>"));
    with_env(&mut h, "CAREERBREW_POSTHOG_API_URL", &address);
    h.fixture = serde_json::json!([h.fixture, POSTHOG_REPLY]).to_string();
    let args = ["telemetry", "users"];
    same(&h, &args, "users local server");
    let requests = seen.lock().unwrap().clone();
    let runs = if oracle::recording() { 3 } else { 1 };
    assert_eq!(requests.len(), runs, "{requests:?}");
    let sent = |request: &str| {
        let lines: Vec<String> = request
            .lines()
            .filter(|line| {
                let lower = line.to_ascii_lowercase();
                lower.starts_with("post ")
                    || lower.starts_with("authorization:")
                    || lower.starts_with("user-agent:")
            })
            .map(|line| match line.split_once(": ") {
                Some((name, value)) => format!("{}: {value}", name.to_ascii_lowercase()),
                None => line.to_owned(),
            })
            .collect();
        let mut lines = lines;
        lines.sort();
        lines
    };
    let native = sent(&requests[runs / 2]);
    assert_eq!(native.len(), 3, "{native:?}");
    assert_eq!(native[0], "POST /api/projects/@current/query/ HTTP/1.1");
    assert_eq!(native[1], format!("authorization: Bearer {key}"));
    assert!(
        native[2].starts_with("user-agent: careerbrew/"),
        "{native:?}"
    );
    let receipt = |headers: &[String]| {
        serde_json::json!([headers[0], "authorization: Bearer <test-key>", headers[2]])
    };
    let expected = oracle::answer("users/request-headers", oracle::start(&h, &args), || {
        let python = sent(&requests[0]);
        assert_eq!(native, python);
        assert_eq!(sent(&requests[2]), python);
        receipt(&python)
    });
    assert_eq!(receipt(&native), expected);

    let mut proxied = make("rust28g-users-proxy");
    // Nothing listens on port 9, so only the proxy (the server) can answer.
    with_env(
        &mut proxied,
        "CAREERBREW_POSTHOG_API_URL",
        "http://127.0.0.1:9",
    );
    proxied.aliases.push((address.clone(), "<posthog>"));
    with_env(&mut proxied, "http_proxy", &address);
    proxied.fixture = serde_json::json!([proxied.fixture, POSTHOG_REPLY]).to_string();
    same(&proxied, &["telemetry", "users"], "users behind a proxy");
    let mut unusable = make("rust28g-users-all-proxy");
    with_env(&mut unusable, "CAREERBREW_POSTHOG_API_URL", &address);
    with_env(&mut unusable, "all_proxy", "socks5://127.0.0.1:9");
    users_stopped(&unusable, "the proxy settings", "users with only all_proxy");
    for (id, other) in [
        ("rust28g-users-other", "http://posthog.example.invalid"),
        ("rust28g-users-tls", "https://127.0.0.1:9"),
        ("rust28g-users-path", "http://127.0.0.1:9/prefix"),
    ] {
        let mut h = make(id);
        with_env(&mut h, "CAREERBREW_POSTHOG_API_URL", other);
        users_stopped(&h, "CAREERBREW_POSTHOG_API_URL", id);
    }
    // Three from the local server case and three through the proxy.
    assert_eq!(seen.lock().unwrap().len(), runs * 2, "a stopped run sent");
    let mut h = home("rust28g-users-line", &[ZONE, PLAIN]);
    with_env(
        &mut h,
        "CAREERBREW_POSTHOG_PERSONAL_KEY",
        &format!("{}\n", shaped_key()),
    );
    same(&h, &["telemetry", "users"], "users key with a line break");
}

/// A made-up value of the key shape, built at run time (no key literal).
fn shaped_key() -> String {
    ["phx", "fake"].join("_")
}

const POSTHOG_REPLY: &str = r#"{"results": [[42]]}"#;

/// A local PostHog that counts 42 and keeps each request.
fn fake_posthog() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let (mut request, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse().unwrap();
                    }
                }
                request.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            log.lock().unwrap().push(request);
            let answer = POSTHOG_REPLY;
            write!(
                reader.get_mut(),
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            )
            .unwrap();
        }
    });
    (address, seen)
}

#[test]
fn indie_dashboard_matches_python() {
    strict(NOW);
    let h = home("rust28g-indie", &[ZONE, PLAIN]);
    same(&h, &["indie", "dashboard"], "dashboard empty");
    same(
        &h,
        &["indie", "dashboard", "--refresh"],
        "dashboard refresh",
    );
    same(&h, &["indie", "dashboard", "--json"], "dashboard json");
    assert_same_tty(
        &h,
        &["indie", "dashboard", "--json"],
        "dashboard owner json",
    );

    // Folders that are gone: every saved number shows, and nothing is cached.
    let saved = home(
        "rust28g-indie-saved",
        &[
            ZONE,
            PLAIN,
            (
                "indie/bets.yaml",
                "bets:\n  sample-proposed:\n    path: /nonexistent/synthetic-indie-proposed\n  sample-active:\n    path: /nonexistent/synthetic-indie-active\n    state: active\n    deadline: '2026-11-19'\n    goal: Publish a sample\n",
            ),
            ("indie/goal.yaml", "monthly: 240\nby: '2027-01-31'\n"),
            (
                "indie/facts.jsonl",
                "{\"bet\":\"sample-active\",\"field\":\"users\",\"source\":\"typed\",\"at\":\"2026-11-15T10:00:00+00:00\",\"value\":5}\n{\"bet\":\"sample-active\",\"field\":\"users\",\"source\":\"typed\",\"at\":\"2026-11-18T10:00:00+00:00\",\"value\":6}\n",
            ),
            (
                "indie/income.jsonl",
                "{\"bet\":\"sample-active\",\"month\":\"2026-11\",\"amount\":1200000.5}\n{\"bet\":\"sample-active\",\"month\":\"2026-10\",\"amount\":30}\n",
            ),
        ],
    );
    for args in [
        &["indie", "dashboard"][..],
        &["indie", "dashboard", "--json"],
    ] {
        same(&saved, args, "dashboard with saved projects");
        assert_same_tty(&saved, args, "dashboard for the owner");
    }
    let damaged = home(
        "rust28g-indie-damaged",
        &[ZONE, PLAIN, ("indie/bets.yaml", "bets: [1]\n")],
    );
    rust_stops(
        &damaged,
        &["indie", "dashboard"],
        "a saved Indie record",
        "dashboard damaged bets",
    );
}

/// A checkout that is there: both sides read `git` and `TASKS.md`. Only the
/// text is compared, because the cache holds the time of each run.
#[test]
fn a_test_repository_never_starts_background_maintenance() {
    let dir = tempfile::tempdir().unwrap();
    for (key, want) in [("maintenance.auto", "false"), ("gc.auto", "0")] {
        let got = std::process::Command::new("git")
            .current_dir(dir.path())
            .args(["config", "--get", key])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&got.stdout).trim(), want, "{key}");
    }
}

#[test]
fn indie_dashboard_reads_a_checkout() {
    strict(NOW);
    let setup = Setup {
        id: "rust28g-indie-live",
        cli: &[],
        files: &[ZONE, PLAIN],
    };
    let mut h = prepare_step(&setup, tempfile::tempdir().unwrap(), |h, _| {
        let repo = h.home.join("work");
        std::fs::create_dir_all(&repo).unwrap();
        for (name, text) in [
            ("LICENSE", "MIT License\n"),
            ("TASKS.md", "## P1\n- [ ] Change A\n  - **ID**: a\n"),
        ] {
            std::fs::write(repo.join(name), text).unwrap();
        }
        for args in [
            &["init", "-q", "--initial-branch=main"][..],
            &["add", "."],
            &["commit", "-qm", "feat: add a synthetic feature"],
        ] {
            let done = std::process::Command::new("git")
                .current_dir(&repo)
                .env("HOME", &h.home)
                .env("GIT_AUTHOR_DATE", "2026-11-18T14:00:00+00:00")
                .env("GIT_COMMITTER_DATE", "2026-11-18T14:00:00+00:00")
                .args([
                    "-c",
                    "user.name=Synthetic",
                    "-c",
                    "user.email=synthetic@example.com",
                ])
                .args(args)
                .status()
                .unwrap();
            assert!(done.success(), "{args:?}");
        }
        std::fs::create_dir_all(h.data.join("indie")).unwrap();
        std::fs::write(
            h.data.join("indie/bets.yaml"),
            format!(
                "bets:\n  sample-live:\n    path: {}\n    state: active\n    users_command: /bin/echo 12\n",
                repo.display()
            ),
        )
        .unwrap();
    });
    with_env(&mut h, "TZ", "UTC");
    h.oracle_inputs.extend(
        ["LICENSE", "TASKS.md", ".git/HEAD", ".git/refs/heads/main"]
            .map(|name| h._dir.path().join("snap/home").join("work").join(name)),
    );
    let args = ["indie", "dashboard", "--refresh"];
    let want = oracle::answer("dashboard/checkout", oracle::start(&h, &args), || {
        let output = python(&h, &args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::json!(portable(
            String::from_utf8(output.stdout).unwrap(),
            &[(h._dir.path().display().to_string(), "<root>")]
        ))
    });
    let mut direct = std::process::Command::new(BIN);
    direct.args(args);
    base(&mut direct, &h);
    let got = direct.output().unwrap();
    assert_eq!(got.status.code(), Some(0), "{got:?}");
    assert_eq!(
        portable(
            String::from_utf8(got.stdout).unwrap(),
            &[(h._dir.path().display().to_string(), "<root>")]
        ),
        want.as_str().unwrap()
    );
}

/// A proxy is no damaged record: the red pull request read goes through it, and
/// settings that cannot be used say so.
#[test]
fn indie_dashboard_with_a_proxy() {
    strict(NOW);
    let tunnel = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", tunnel.local_addr().unwrap());
    tunnel.set_nonblocking(true).unwrap();
    const RED: &str = "timezone: Etc/UTC\nindie_red_first: true\n";
    const USERS: &str = "users_command: /bin/echo 12";
    const UNUSABLE: &str = "socks5://127.0.0.1:9";
    for (id, settings, bet, proxy, code, said) in [
        (
            "rust28g-proxy-red",
            RED,
            USERS,
            &[("HTTPS_PROXY", address.as_str())][..],
            0,
            "",
        ),
        (
            "rust28g-proxy-red-unusable",
            RED,
            USERS,
            &[("HTTPS_PROXY", UNUSABLE)],
            1,
            "the proxy settings cannot be used",
        ),
        // None of these applies to GitHub, so the board shows.
        (
            "rust28g-proxy-red-excepted",
            RED,
            USERS,
            &[("HTTPS_PROXY", UNUSABLE), ("NO_PROXY", "api.github.com")],
            0,
            "",
        ),
        (
            "rust28g-proxy-red-http-only",
            RED,
            USERS,
            &[("HTTP_PROXY", UNUSABLE)],
            0,
            "",
        ),
        (
            "rust28g-proxy-red-all-only",
            RED,
            USERS,
            &[("ALL_PROXY", UNUSABLE)],
            0,
            "",
        ),
        (
            "rust28g-proxy-stripe",
            "timezone: Etc/UTC\n",
            "mrr_stripe: env:SYNTHETIC_STRIPE",
            &[("HTTPS_PROXY", UNUSABLE)],
            1,
            "the proxy settings cannot be used",
        ),
    ] {
        let setup = Setup {
            id,
            cli: &[],
            files: &[PLAIN],
        };
        let mut h = prepare_step(&setup, tempfile::tempdir().unwrap(), |h, _| {
            let repo = h.home.join("work");
            std::fs::create_dir_all(&repo).unwrap();
            std::fs::write(repo.join("TASKS.md"), "## P1\n- [ ] Change A\n").unwrap();
            for args in [
                &["init", "-q", "--initial-branch=main"][..],
                &[
                    "remote",
                    "add",
                    "origin",
                    "https://github.com/example/work.git",
                ],
            ] {
                let done = std::process::Command::new("git")
                    .current_dir(&repo)
                    .env("HOME", &h.home)
                    .args(args)
                    .status()
                    .unwrap();
                assert!(done.success(), "{args:?}");
            }
            for (name, text) in [
                ("settings.yaml", settings.to_owned()),
                (
                    "work/sources.yaml",
                    "sources:\n- kind: github\n  token: env:SYNTHETIC_GITHUB\n".to_owned(),
                ),
                (
                    "indie/bets.yaml",
                    format!(
                        "bets:\n  sample-live:\n    path: {}\n    state: active\n    {bet}\n",
                        repo.display()
                    ),
                ),
            ] {
                let path = h.data.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
        });
        for (name, value) in proxy {
            with_env(&mut h, name, value);
        }
        // Only the tunnel case has a token: the others never reach GitHub.
        if id == "rust28g-proxy-red" {
            with_env(&mut h, "SYNTHETIC_GITHUB", "synthetic-token");
        }
        let mut direct = std::process::Command::new(BIN);
        direct.args(["indie", "dashboard", "--refresh"]);
        base(&mut direct, &h);
        let got = direct.output().unwrap();
        assert_eq!(got.status.code(), Some(code), "{id}: {got:?}");
        assert_eq!(got.stdout.is_empty(), code != 0, "{id}");
        let error = String::from_utf8_lossy(&got.stderr);
        assert!(error.contains(said), "{id}: {error}");
        assert!(!error.contains("saved Indie record"), "{id}: {error}");
        if id == "rust28g-proxy-red" {
            // The read asked the proxy for a tunnel to GitHub, which this
            // listener never opens, so the board shows no red pull request.
            let (mut stream, _) = tunnel.accept().expect("a request through the proxy");
            stream.set_nonblocking(false).unwrap();
            let mut head = [0u8; 1024];
            let read = std::io::Read::read(&mut stream, &mut head).unwrap();
            let head = String::from_utf8_lossy(&head[..read]);
            assert!(head.starts_with("CONNECT api.github.com:443"), "{head}");
            assert!(!head.contains("synthetic-token"), "{head}");
        }
    }
}

#[test]
fn corporate_machine_refuses() {
    strict(NOW);
    let corporate = prepare_setup(&Setup {
        id: "rust28g-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[ZONE, PLAIN],
    });
    same(&corporate, &["career", "gains"], "gains corporate");
    same(&corporate, &["career", "gain", "judge"], "judge corporate");
    same(&corporate, &["indie", "dashboard"], "dashboard corporate");
}

#[test]
fn career_gains_and_dashboard_with_terms() {
    strict(NOW);
    let h = home(
        "rust28g-terms",
        &[
            ZONE,
            PLAIN,
            GAINS,
            (
                "profile.yaml",
                "sensitive: [g001, gains, judged, evidence, project, '003']\n",
            ),
        ],
    );
    for args in [
        &["career", "gains"][..],
        &["career", "gains", "--json"],
        &["career", "gain", "judge"],
        &["career", "gain", "judge", "--json"],
        &[
            "career",
            "gain",
            "add",
            "--stage",
            "reply",
            "--tool",
            "careerbrew",
            "--how",
            "Synthetic note",
            "--evidence",
            "unknown",
            "--spend-usd",
            "10",
        ],
        &["indie", "dashboard"],
    ] {
        same(&h, args, "career commands with profile terms");
    }
}

#[test]
fn career_views_with_a_plugin() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "career-views-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN, GAINS],
    });
    for args in [
        &["career", "gains"][..],
        &["career", "gain", "judge"],
        &[
            "career",
            "gain",
            "add",
            "--stage",
            "reply",
            "--tool",
            "careerbrew",
            "--how",
            "   ",
            "--evidence",
            "event:x@y",
            "--spend-usd",
            "10",
        ],
        &["indie", "dashboard"],
    ] {
        same(&h, args, "career view with a plugin");
    }
}

#[test]
fn temporary_copy_after_each_commit() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        assert!(std::process::Command::new("git")
            .current_dir(&repo)
            .args(["-c", "user.name=S", "-c", "user.email=s@example.com"])
            .args(args)
            .status()
            .unwrap()
            .success());
    };
    git(&["init", "-q"]);
    let mut bad = 0;
    for i in 0..300 {
        std::fs::write(repo.join("f"), format!("{i}")).unwrap();
        git(&["add", "f"]);
        git(&["commit", "-qm", "c"]);
        let snap = dir.path().join(format!("snap{i}"));
        let done = std::process::Command::new("/bin/cp")
            .arg("-Rp")
            .arg(&repo)
            .arg(&snap)
            .output()
            .unwrap();
        bad += usize::from(!done.status.success());
        std::fs::remove_dir_all(&snap).unwrap();
    }
    assert_eq!(bad, 0, "copies failed: {bad}");
}
