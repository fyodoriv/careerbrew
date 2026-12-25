//! rust-28g native handlers: parity with the Python CLI in synthetic homes
//! for "telemetry.users", "indie.dashboard", "career.gain.add",
//! "career.gain.judge" and "career.gains".
mod common;

use common::*;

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

const PENDING: (&str, &str) = (
    "career/gains.jsonl",
    "{\"id\": \"g001\", \"stage\": \"offer\", \"tool\": \"dotfiles\", \"how\": \"synthetic\", \"evidence\": \"https://github.com/example/tool/pull/1\", \"evidence_kind\": \"url\", \"day\": \"2026-11-30\", \"spend_usd\": 1.0, \"added_at\": \"2026-11-30T10:00:00+00:00\", \"state\": \"pending\", \"rounds\": []}\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn same(home: &Home, args: &[&str], label: &str) {
    assert_same(home, args, true, label);
}

#[test]
fn telemetry_users_matches_python() {
    strict(NOW);
    let h = home("rust28g-users", &[ZONE, PLAIN]);
    std::env::set_var("CAREERBREW_TEST_POSTHOG_PERSONAL_KEY", "");
    same(&h, &["telemetry", "users"], "users no key");
    let plugin = prepare_setup(&Setup {
        id: "rust28g-users-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN],
    });
    same(
        &plugin,
        &["telemetry", "users"],
        "users no key with a plugin",
    );

    let profiled = home(
        "rust28g-users-profile",
        &[
            ZONE,
            PLAIN,
            ("profile.yaml", "sensitive: [public installs, read key]\n"),
        ],
    );
    let args = ["telemetry", "users"];
    same(&profiled, &args, "telemetry users with matching terms");
    let want = python(&profiled, &args)
        .env("CAREERBREW_NATIVE", "off")
        .output()
        .unwrap();
    let mut direct = std::process::Command::new(BIN);
    direct.args(args);
    base(&mut direct, &profiled);
    let native = direct.output().unwrap();
    assert_eq!(
        native.stderr, want.stderr,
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
    std::env::set_var("CAREERBREW_TEST_POSTHOG_PERSONAL_KEY", "not-a-key");
    same(&h, &["telemetry", "users"], "users odd key");
    // A made-up value of the key shape, built at run time (no key literal).
    let shaped = ["phx", "fake"].join("_");
    std::env::set_var("CAREERBREW_TEST_POSTHOG_PERSONAL_KEY", shaped);
    // Recorded answers stand for PostHog, so no run here uses the network.
    let answers = tempfile::tempdir().unwrap();
    let recorded = answers
        .path()
        .join("eu.posthog.com/api_projects_current_query.json");
    std::fs::create_dir_all(recorded.parent().unwrap()).unwrap();
    let mut read = home("rust28g-users-read", &[ZONE, PLAIN]);
    read.env.push((
        "CAREERBREW_HTTP_FIXTURES".into(),
        answers.path().to_str().unwrap().into(),
    ));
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
    std::env::remove_var("CAREERBREW_TEST_POSTHOG_PERSONAL_KEY");
    // In one test function: the variable above would reach these homes too.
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
    with_env(
        &mut personal,
        "CAREERBREW_HTTP_FIXTURES",
        answers.to_str().unwrap(),
    );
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
        let done = python(h, &["plugin", "add", plugin.to_str().unwrap()])
            .env("CAREERBREW_NATIVE", "off")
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
        with_env(
            &mut h,
            "CAREERBREW_HTTP_FIXTURES",
            answers.to_str().unwrap(),
        );
        same(&h, &["telemetry", "users"], label);
        // Python, the binary and the console script: three fake lookups,
        // all with the same arguments.
        let asked = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = asked.lines().collect();
        assert_eq!(lines.len(), 3, "{label}: {asked}");
        assert!(
            lines.iter().all(|line| *line == lines[0]
                && line.starts_with("find-generic-password -s posthog_personal_key -a ")),
            "{label}: {asked}"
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
        with_env(
            &mut h,
            "CAREERBREW_HTTP_FIXTURES",
            answers.to_str().unwrap(),
        );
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
    with_env(&mut h, "CAREERBREW_POSTHOG_API_URL", &address);
    same(&h, &["telemetry", "users"], "users local server");
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 3, "{requests:?}");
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
    // The first is Python, the second the binary.
    let native = sent(&requests[1]);
    assert_eq!(native, sent(&requests[0]));
    assert_eq!(native.len(), 3, "{native:?}");
    assert_eq!(native[0], "POST /api/projects/@current/query/ HTTP/1.1");
    assert_eq!(native[1], format!("authorization: Bearer {key}"));
    assert!(
        native[2].starts_with("user-agent: careerbrew/"),
        "{native:?}"
    );

    let mut proxied = make("rust28g-users-proxy");
    // Nothing listens on port 9, so only the proxy (the server) can answer.
    with_env(
        &mut proxied,
        "CAREERBREW_POSTHOG_API_URL",
        "http://127.0.0.1:9",
    );
    with_env(&mut proxied, "http_proxy", &address);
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
    assert_eq!(seen.lock().unwrap().len(), 6, "a stopped run sent");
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
            let answer = r#"{"results": [[42]]}"#;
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
fn indie_dashboard_reads_a_checkout() {
    strict(NOW);
    let setup = Setup {
        id: "rust28g-indie-live",
        cli: &[],
        files: &[ZONE, PLAIN],
    };
    let h = prepare_step(&setup, tempfile::tempdir().unwrap(), |h, _| {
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
                "bets:\n  sample-live:\n    path: {}\n    state: active\n    users_command: echo 12\n",
                repo.display()
            ),
        )
        .unwrap();
    });
    let args = ["indie", "dashboard", "--refresh"];
    let want = python(&h, &args)
        .env("CAREERBREW_NATIVE", "off")
        .output()
        .unwrap();
    let mut direct = std::process::Command::new(BIN);
    direct.args(args);
    base(&mut direct, &h);
    let got = direct.output().unwrap();
    assert_eq!(got.status.code(), Some(0), "{got:?}");
    assert_eq!(
        String::from_utf8_lossy(&got.stdout),
        String::from_utf8_lossy(&want.stdout)
    );
}

#[test]
fn career_gains_match_python() {
    strict(NOW);
    let h = home("rust28g-gains", &[ZONE, PLAIN, GAINS]);
    for args in [
        &["career", "gains"][..],
        &["career", "gains", "--json"],
        &["career", "gains", "--confirmed"],
        &["career", "gains", "--tool", "careerbrew"],
        &["career", "gains", "--tool", "careerbrew", "--json"],
        &["career", "gains", "--since", "2026-11-20"],
        &[
            "career",
            "gains",
            "--since",
            "2026-11-20",
            "--confirmed",
            "--json",
        ],
        &["career", "gains", "--since", "2026-11-31"],
        &["career", "gains", "--since", "20261120", "--json"],
    ] {
        same(&h, args, "gains list");
    }
    let edited = home(
        "rust28g-gains-edited",
        &[
            ZONE,
            PLAIN,
            (
                "career/gains.jsonl",
                "{\"id\": \"g001\", \"stage\": \"reply\", \"tool\": \"careerbrew\", \"how\": \"synthetic\", \"evidence\": \"https://github.com/example/tool/pull/1\", \"evidence_kind\": \"url\", \"day\": \"nov\", \"spend_usd\": 1.0, \"added_at\": \"2026-11-02T10:00:00+00:00\", \"state\": \"confirmed\", \"rounds\": []}\n",
            ),
        ],
    );
    same(&edited, &["career", "gains"], "gains with an edited day");
    let empty = home("rust28g-gains-empty", &[ZONE, PLAIN]);
    same(&empty, &["career", "gains"], "gains empty");
    same(&empty, &["career", "gains", "--json"], "gains empty json");
    let damaged = home(
        "rust28g-gains-damaged",
        &[ZONE, PLAIN, ("career/gains.jsonl", "{\"id\": 1}\n")],
    );
    rust_stops(
        &damaged,
        &["career", "gains"],
        "career/gains.jsonl holds a row",
        "gains damaged",
    );
}

/// Building a home empties its event log, so a test that needs a saved row
/// writes it afterwards, into the home and into the copy each run restores.
fn keep_log(home: &Home, log: &str) {
    let live = home.home.parent().unwrap();
    let data = home.data.strip_prefix(live).unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        let logs = root.join(data).join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("events.jsonl"), log).unwrap();
    }
}

const LOG: &str = "{\"event\": \"cli.run\", \"ts\": \"2026-11-02T10:00:00Z\", \"v\": \"0.2.0\", \"command\": \"work\", \"ms\": 12, \"ok\": true, \"other\": \"left out\"}\n";
const ATTEMPTS: (&str, &str) = (
    "tutor/attempts.jsonl",
    "{\"item\": \"graph-1\", \"at\": \"2026-11-02T10:00:00+00:00\", \"round\": 1, \"score\": 3}\n",
);

/// The model gets exactly Python's text, which holds neither `how` nor the
/// spend, for a URL, an event and a drill gain.
#[test]
fn career_gain_judges_receive_pythons_prompt() {
    strict(NOW);
    let ledger: String = [
        ("g001", "https://github.com/example/tool/pull/1", "url"),
        ("g002", "event:cli.run@2026-11-02T10:00:00Z", "event"),
        ("g003", "drill:graph-1@2026-11-02T10:00:00+00:00", "drill"),
    ]
    .iter()
    .map(|(id, evidence, kind)| {
        format!(
            "{}\n",
            serde_json::json!({
                "id": id, "stage": "offer", "tool": "dotfiles", "how": "SECRET-HOW synthetic",
                "evidence": evidence, "evidence_kind": kind, "day": "2026-11-30",
                "spend_usd": 77.25, "added_at": "2026-11-30T10:00:00+00:00",
                "state": "pending", "rounds": [],
            })
        )
    })
    .collect();
    let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
        ZONE,
        PLAIN,
        ATTEMPTS,
        ("career/gains.jsonl", Box::leak(ledger.into_boxed_str())),
    ]));
    let answers = tempfile::tempdir().unwrap();
    let mut h = home("rust28g-prompt", files);
    judges(&mut h, answers.path(), "VERDICT: no\n");
    keep_log(&h, LOG);

    let mut reference = std::process::Command::new(repo().join(".venv/bin/python"));
    reference.args([
        "-P",
        "-s",
        "-B",
        "-c",
        "import json\nfrom careerbrew import career_gains as cg\nprint(json.dumps([cg.prompt(g, lens) for g in cg.gains() for lens in cg.LENSES[:cg.JUDGES]]))",
    ]);
    base(&mut reference, &h);
    let reference = reference.output().unwrap();
    assert!(reference.status.success(), "{reference:?}");
    let want: Vec<String> = serde_json::from_slice(&reference.stdout).unwrap();

    let requests = answers.path().join("requests.jsonl");
    std::fs::write(&requests, "").unwrap();
    let mut direct = std::process::Command::new(BIN);
    direct.args(["career", "gain", "judge"]);
    base(&mut direct, &h);
    let done = direct.output().unwrap();
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    let got: Vec<String> = std::fs::read_to_string(requests)
        .unwrap()
        .lines()
        .map(|line| {
            let sent: serde_json::Value = serde_json::from_str(line).unwrap();
            let messages = sent["messages"].as_array().unwrap();
            messages.last().unwrap()["content"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(got.len(), 9);
    assert_eq!(got, want);
    for prompt in &got {
        for private in ["SECRET-HOW", "77.25", "spend", "left out"] {
            assert!(!prompt.contains(private), "{private}: {prompt}");
        }
    }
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
    const USERS: &str = "users_command: echo 12";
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

/// Records one reply for the local judge route.
fn judges(home: &mut Home, answers: &std::path::Path, reply: &str) {
    let folder = answers.join("localhost:11434");
    std::fs::create_dir_all(&folder).unwrap();
    let body = serde_json::json!({"choices": [{"message": {"content": reply}}]});
    std::fs::write(folder.join("v1_chat_completions.json"), body.to_string()).unwrap();
    with_env(home, "CAREERBREW_HTTP_FIXTURES", answers.to_str().unwrap());
}

const CAUSED: &str = "<think>\nVERDICT: no\n</think>\n**x**\nverdict: Caused.\nCITE: `https://github.com/example/tool/pull/1`\nREASON: the pull request shows it\n";

#[test]
fn career_gain_judge_matches_python() {
    strict(NOW);
    let h = home("rust28g-judge", &[ZONE, PLAIN, GAINS]);
    same(&h, &["career", "gain", "judge"], "judge none pending");
    same(&h, &["career", "gain", "judge", "--json"], "judge json");
    same(&h, &["career", "gain", "judge", "g404"], "judge unknown id");
    same(
        &h,
        &["career", "gain", "judge", "g001"],
        "judge a confirmed gain",
    );
    same(
        &h,
        &["career", "gain", "judge", "g001", "--json"],
        "judge a confirmed gain json",
    );
    for (id, reply, label) in [
        ("rust28g-judge-caused", CAUSED, "judge confirms"),
        (
            "rust28g-judge-no",
            "VERDICT: no\nCITE: none\n",
            "judge says no",
        ),
        ("rust28g-judge-silent", "  ", "judge without a model"),
    ] {
        for json in [false, true] {
            let answers = tempfile::tempdir().unwrap();
            let mut pending = home(id, &[ZONE, PLAIN, PENDING]);
            judges(&mut pending, answers.path(), reply);
            let mut args = vec!["career", "gain", "judge"];
            if json {
                args.push("--json");
            }
            same(&pending, &args, label);
        }
    }
    let answers = tempfile::tempdir().unwrap();
    let mut second = home(
        "rust28g-judge-second",
        &[
            ZONE,
            PLAIN,
            (
                "career/gains.jsonl",
                "{\"id\": \"g001\", \"stage\": \"offer\", \"tool\": \"dotfiles\", \"how\": \"synthetic\", \"evidence\": \"https://github.com/example/tool/pull/1\", \"evidence_kind\": \"url\", \"day\": \"2026-11-30\", \"spend_usd\": 1.0, \"added_at\": \"2026-11-30T10:00:00+00:00\", \"state\": \"pending\", \"rounds\": [{\"result\": \"pending\"}]}\n",
            ),
        ],
    );
    judges(&mut second, answers.path(), "VERDICT: no\n");
    same(
        &second,
        &["career", "gain", "judge", "g001"],
        "judge files a task",
    );
    let over = home(
        "rust28g-judge-over",
        &[
            ZONE,
            PLAIN,
            PENDING,
            (
                "jobs/search-hours.jsonl",
                "{\"day\": \"2026-11-29\", \"hours\": 9.5}\n",
            ),
        ],
    );
    same(&over, &["career", "gain", "judge"], "judge over the hours");
    same(
        &over,
        &["career", "gain", "judge", "--json"],
        "judge over the hours json",
    );
}

#[test]
fn career_gain_add_matches_python() {
    strict(NOW);
    let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
        ZONE,
        PLAIN,
        ATTEMPTS,
        ("profile.yaml", "sensitive: [secretrepo]\n"),
    ]));
    let h = home("rust28g-add", files);
    let add = |how: &'static str, evidence: &'static str| {
        vec![
            "career",
            "gain",
            "add",
            "--stage",
            "reply",
            "--tool",
            "careerbrew",
            "--how",
            how,
            "--evidence",
            evidence,
            "--spend-usd",
            "10",
        ]
    };
    same(&h, &add("   ", "event:x@y"), "add empty how");
    let long: &'static str = Box::leak("w ".repeat(201).into_boxed_str());
    same(&h, &add(long, "event:x@y"), "add long how");
    same(&h, &add("synthetic help", "nothing"), "add bad evidence");
    let url = "https://github.com/example/tool/pull/1";
    same(&h, &add("synthetic\u{a0} help  é", url), "add a URL gain");
    same(
        &h,
        &add("help", "https://github.com/secretrepo/tool/pull/1"),
        "add a private URL",
    );
    keep_log(&h, LOG);
    restore(&h);
    let mut direct = std::process::Command::new(BIN);
    direct.args(add("help", "event:cli.run@2026-11-02T10:00:00Z"));
    base(&mut direct, &h);
    let done = direct.output().unwrap();
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    same(
        &h,
        &add("help", "event:cli.run@2026-11-02T10:00:00Z"),
        "add an event gain",
    );
    same(
        &h,
        &add("help", "drill:graph-1@2026-11-02T10:00:00+00:00"),
        "add a drill gain",
    );
    same(
        &h,
        &add("help", "drill:graph-2@2026-11-02T10:00:00+00:00"),
        "add an unknown drill",
    );
    for extra in [
        &["--day", "2026-11-30", "--json"][..],
        &["--day", "20261130"],
        &["--day", "2026-12-02"],
        &["--day", "yesterday"],
    ] {
        let mut args = add("help", url);
        args.extend_from_slice(extra);
        same(&h, &args, "add on a day");
    }
    let mut spend = add("help", url);
    *spend.last_mut().unwrap() = "200000";
    same(&h, &spend, "add too much spend");
    let second = home("rust28g-add-second", &[ZONE, PLAIN, GAINS]);
    same(&second, &add("help", url), "add to a ledger");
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
