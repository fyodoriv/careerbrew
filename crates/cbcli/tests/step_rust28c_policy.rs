//! rust-28c native handlers (policy half): parity with the Python CLI in
//! synthetic homes for "connect" and "plugin.new".
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::{assert_same, compare_live, prepare_setup};
use terminal::{assert_same_tty, observe_tty};

const NOW: &str = "2026-11-30T09:00:00";

fn home() -> Home {
    prepare_setup(&Setup {
        id: "rust28c-policy",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    })
}

/// "connect" from a pipe with no plugin: the token guide, then a missing
/// field (exit 2) or the pipe refusal (exit 3).
#[test]
fn connect_from_a_pipe_matches_python() {
    strict(NOW);
    let h = home();
    for args in [
        vec!["connect", "jira"],
        vec!["connect", "jira", "--base-url", "https://jira.example.com"],
        vec![
            "connect",
            "jira",
            "--base-url",
            "https://jira.example.com",
            "--email",
            "a@example.com",
        ],
        vec!["connect", "github"],
        vec!["connect", "github", "--user", "synthetic"],
        vec!["connect", "slack"],
        vec!["connect", "gdocs", "--no-verify"],
        vec!["connect", "zoom", "--days", "3"],
        vec!["connect", "pagerduty"],
        vec!["connect", "outlook", "--paste"],
    ] {
        assert_same(&h, &args, true, "connect");
    }
}

#[test]
fn connect_with_references_and_enterprise_guidance_matches_python() {
    strict(NOW);
    let mut h = home();
    with_env(&mut h, "SYNTHETIC_TOKEN", "synthetic-token-value");
    h.oracle_inputs.push(repo().join("tests/fixtures/http"));
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        repo().join("tests/fixtures/http").to_str().unwrap(),
    );
    fake_tools(
        &mut h,
        &[
            ("security", "printf '%s\n' synthetic-token-value"),
            ("op", "printf '%s\n' synthetic-token-value"),
        ],
    );
    for args in [
        vec![
            "connect",
            "github",
            "--user",
            "synthetic",
            "--ref",
            "keychain:careerbrew.github",
        ],
        vec![
            "connect",
            "github",
            "--user",
            "synthetic",
            "--ref",
            "op://vault/item/field",
        ],
        vec!["connect", "slack", "--ref", "env:SYNTHETIC_UNSET"],
        vec!["connect", "slack", "--ref", "env:SYNTHETIC_TOKEN"],
        vec![
            "connect",
            "github",
            "--user",
            "synthetic",
            "--api",
            "https://github.example.com/api/v3",
        ],
    ] {
        let (observed, _) = compare_live(&h, &args, true, "secret reference and guidance");
        assert!(!observed.stdout.contains("synthetic-token-value"));
    }
    assert_same(
        &h,
        &["connect", "outlook"],
        true,
        "missing device client ID",
    );
    let args = ["connect", "outlook", "--client-id", "demo-client"];
    let (want, _) = compare_live(&h, &args, true, "device sign-in from a pipe");
    assert_eq!(want.code, Some(3));
}

/// "plugin.new" argument errors: no plugin name, unknown tools.
#[test]
fn plugin_new_errors_match_python() {
    strict(NOW);
    let h = home();
    let dir = h.home.join("plugins-new").display().to_string();
    for args in [
        vec!["plugin", "new", "!!"],
        vec!["plugin", "new", "a"],
        vec!["plugin", "new", "9lives", "--no-prompt"],
        vec![
            "plugin",
            "new",
            "Synthetic Co",
            "--dir",
            &dir,
            "--connect",
            "jira,nope,,other",
            "--no-prompt",
        ],
    ] {
        assert_same(&h, &args, true, "plugin.new");
    }
}

/// A run that creates the plugin, or a folder it cannot check, goes to
/// Python.
#[test]
fn plugin_new_refuses_what_it_cannot_match() {
    strict(NOW);
    let h = home();
    let inside = h.data.join("plugin").display().to_string();
    for args in [
        vec![
            "plugin",
            "new",
            "Synthetic",
            "--dir",
            "rel/dir",
            "--no-prompt",
        ],
        vec!["plugin", "new", "Synthetic", "--connect", "nope"],
        vec![
            "plugin",
            "new",
            "Synthetic",
            "--dir",
            &inside,
            "--connect",
            "nope",
        ],
    ] {
        assert_eq!(observe(&h, &args, &Side::Native).code, Some(64), "{args:?}");
    }
}

/// A home whose who-am-I calls read the recorded HTTP fixtures, with a
/// synthetic token in the environment.
fn fixture_home(files: &'static [(&'static str, &'static str)]) -> Home {
    let mut h = prepare_setup(&Setup {
        id: "rust28c-connect",
        cli: &[],
        files,
    });
    let fixtures = repo().join("tests/fixtures/http").display().to_string();
    h.oracle_inputs.push(std::path::PathBuf::from(&fixtures));
    with_env(&mut h, "CAREERBREW_HTTP_FIXTURES", &fixtures);
    with_env(&mut h, "SYNTHETIC_TOKEN", "synthetic-token-value");
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    h
}

/// The usual "connect" with `--ref env:NAME`: the who-am-I check against
/// the recorded fixtures (ok, a scoped token through the gateway, a
/// rejected token, a missing fixture), then the saved connector, in an
/// empty home and in one that already has connectors.
#[test]
fn connect_with_an_env_reference_matches_python() {
    strict(NOW);
    let plain: &'static [(&'static str, &'static str)] =
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")];
    let kept: &'static [(&'static str, &'static str)] = &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        (
            "work/connectors.yaml",
            "connectors:\n- kind: slack\n  token: env:OLD_SLACK\n- kind: jira\n  base_url: https://old.example.com\n  token: env:OLD_JIRA\n",
        ),
    ];
    let jira = |site: &'static str| {
        vec![
            "connect",
            "jira",
            "--base-url",
            site,
            "--email",
            "a@example.com",
            "--ref",
            "env:SYNTHETIC_TOKEN",
        ]
    };
    for files in [plain, kept] {
        let h = fixture_home(files);
        for args in [
            jira("https://jira.example.com/"),
            jira("https://scoped.atlassian.example.com"),
            jira("https://bad.atlassian.example.com"),
            vec![
                "connect",
                "github",
                "--user",
                "synthetic",
                "--ref",
                "env:SYNTHETIC_TOKEN",
            ],
            vec![
                "connect",
                "outlook",
                "--paste",
                "--ref",
                "env:SYNTHETIC_TOKEN",
            ],
            vec!["connect", "slack", "--ref", "env:SYNTHETIC_TOKEN"],
            vec![
                "connect",
                "zoom",
                "--days",
                "3",
                "--ref",
                "env:SYNTHETIC_TOKEN",
            ],
            vec![
                "connect",
                "gdocs",
                "--ref",
                "env:SYNTHETIC_TOKEN",
                "--no-verify",
            ],
        ] {
            assert_same(&h, &args, true, "connect");
        }
    }
}

fn plugin_home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn plugin_runs(h: &Home) {
    let dir = h.home.join("plugins-ok").display().to_string();
    for args in [
        vec!["plugin", "new", "Acme", "--no-prompt"],
        vec![
            "plugin",
            "new",
            "Acme",
            "--connect",
            "jira,github",
            "--no-prompt",
        ],
        vec![
            "plugin",
            "new",
            "Acme Corp",
            "--connect",
            "jira,github,slack",
            "--email",
            "a@example.com",
            "--github-user",
            "synthetic",
            "--github-api",
            "https://github.example.com/api/v3",
            "--jira-url",
            "https://synthetic.atlassian.net",
            "--dir",
            &dir,
            "--no-prompt",
        ],
    ] {
        assert_same(h, &args, true, "plugin.new create");
    }
}

/// "plugin.new" creates, installs and connects the plugin natively: a
/// plaintext and a sealed home, pages on and off, a corporate machine.
#[test]
fn plugin_new_creates_the_plugin_like_python() {
    strict(NOW);
    plugin_runs(&plugin_home(
        "rust28c-plugin-existing-connectors",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/connectors.yaml",
                "connectors: [{kind: zoom, token: 'env:SYNTHETIC_REFERENCE'}]\n",
            ),
        ],
    ));
    plugin_runs(&home());
    plugin_runs(&plugin_home(
        "rust28c-plugin-sealed",
        &[("settings.yaml", "timezone: Etc/UTC\nladder: generic-swe\n")],
    ));
    plugin_runs(&plugin_home(
        "rust28c-plugin-nopages",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ],
    ));
    plugin_runs(&plugin_home(
        "rust28c-plugin-corporate",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("machine.yaml", "role: corporate\n"),
        ],
    ));
}

#[test]
fn plugin_new_merges_a_connector_saved_during_scaffolding() {
    strict(NOW);
    let mut home = plugin_home(
        "rust28c-plugin-connector-edit",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ("work/connectors.yaml", "connectors: []\n"),
        ],
    );
    fake_tools(
        &mut home,
        &[(
            "git",
            r#"if [ "$1" = init ]; then
    printf 'connectors: [{kind: zoom, token: "env:SYNTHETIC_REFERENCE"}]\n' > "$CAREERBREW_HOME/work/connectors.yaml"
fi"#,
        )],
    );
    assert_same(
        &home,
        &["plugin", "new", "Demo", "--connect", "slack", "--no-prompt"],
        true,
        "connector saved during scaffold",
    );
    let saved = std::fs::read_to_string(home.data.join("work/connectors.yaml")).unwrap();
    assert!(saved.contains("kind: zoom") && saved.contains("kind: slack"));
}

#[test]
fn connector_guide_and_plugin_error_with_terms() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "rust28c-policy-profile",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "profile.yaml",
                "sensitive: [token, jira, unknown tools, nope]\n",
            ),
        ],
    });
    with_env(&mut h, "SYNTHETIC_TOKEN", "synthetic-token");
    let dir = h.home.join("plugins-new").display().to_string();
    for args in [
        &["connect", "jira"][..],
        &["connect", "slack"],
        &[
            "connect",
            "slack",
            "--ref",
            "env:SYNTHETIC_TOKEN",
            "--no-verify",
        ],
        &[
            "plugin",
            "new",
            "Example Co",
            "--dir",
            &dir,
            "--connect",
            "nope",
            "--no-prompt",
        ],
    ] {
        assert_same(&h, args, true, "redacted connector guide or plugin error");
    }
}

#[test]
fn outlook_collection_reports_a_denied_device_connector_like_python() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "collect-denied-device-outlook",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-policy-1249"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\ntimezone: Etc/UTC\n"),
            (
                "work/connectors.yaml",
                "connectors: [{kind: outlook, auth: device, client_id: demo-client, token: 'env:MISSING_SYNTHETIC'}]\n",
            ),
        ],
    });
    let args = ["work", "collect"];
    let answer = oracle::answer("outlook/denied", oracle::start(&h, &args), || {
        oracle::result(&common::compare_live(&h, &args, true, "outlook denied by plugin").0)
    });
    let out = observe(&h, &args, &Side::Native);
    assert_eq!(oracle::result(&out), answer);
    assert!(out
        .stdout
        .contains("connector outlook is not allowed by plugin policy"));
    assert!(!out.events.iter().any(|row| row.contains("secret.missing")));
}

#[test]
fn outlook_collection_past_a_proxy_leaves_a_refused_device_token_alone() {
    strict(NOW);
    const TOKEN_FILE: &str = "work/synthetic-refresh.txt";
    const EXPIRED: &str = "expired-synthetic-refresh-token\n";
    let mut h = prepare_setup(&Setup {
        id: "collect-proxied-device-outlook",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\ntimezone: Etc/UTC\n"),
            (
                "work/connectors.yaml",
                "connectors: [{kind: outlook, auth: device, client_id: demo-client, token: 'keychain:synthetic-outlook'}]\n",
            ),
            ("work/outlook-auth.json", r#"{"reconnect":true}"#),
            (TOKEN_FILE, EXPIRED),
        ],
    });
    with_env(&mut h, "HTTPS_PROXY", "socks5://127.0.0.1:9");
    with_env(
        &mut h,
        "NO_PROXY",
        "login.microsoftonline.com,graph.microsoft.com",
    );
    // `NO_PROXY` names both hosts, so the program reads the token. The stub
    // refuses it: no request is sent.
    fake_tools(
        &mut h,
        &[(
            "security",
            r#"if [ "$1" = "-i" ]; then
    cat > "$CAREERBREW_HOME/work/synthetic-refresh.txt"
else
    /usr/bin/touch "$CAREERBREW_HOME/work/synthetic-token-read"
    exit 1
fi"#,
        )],
    );
    let seen = observe(&h, &["work", "collect"], &Side::Native);
    assert_eq!(seen.code, Some(1), "{seen:?}");
    assert!(seen.stdout.contains("0 new, 0 total, 1 source error(s)"));
    assert!(seen
        .stdout
        .contains("secret keychain reference did not resolve"));
    assert!(h.data.join("work/synthetic-token-read").exists());
    assert_eq!(
        std::fs::read_to_string(h.data.join(TOKEN_FILE)).unwrap(),
        EXPIRED
    );
}

#[test]
fn graph_mail_selects_the_same_proxy_as_python_when_both_are_set() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "mail-via-both-proxies",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let https = TcpListener::bind("127.0.0.1:0").unwrap();
    let http = TcpListener::bind("127.0.0.1:0").unwrap();
    let direct = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let direct_port = direct.local_addr().unwrap().port();
    let proxied = origin.local_addr().unwrap();
    home.aliases.extend([
        (proxied.to_string(), "<proxy-origin>"),
        (format!("localhost:{direct_port}"), "<direct-origin>"),
        (https.local_addr().unwrap().to_string(), "<https-proxy>"),
        (http.local_addr().unwrap().to_string(), "<http-proxy>"),
    ]);
    let runs = if oracle::recording() { 3 } else { 1 };
    std::fs::write(
        home._dir.path().join("snap/data/mail.yaml"),
        format!(
            "accounts:\n- {{kind: graph, name: secure, api: 'https://mail.example.invalid/v1.0', token: 'env:SYNTHETIC_MAIL'}}\n\
             - {{kind: graph, name: forward, api: 'http://{proxied}/v1.0', token: 'env:SYNTHETIC_MAIL'}}\n\
             - {{kind: graph, name: bypass, api: 'http://localhost:{direct_port}/v1.0', token: 'env:SYNTHETIC_MAIL'}}\n"
        ),
    )
    .unwrap();
    with_env(
        &mut home,
        "https_proxy",
        &format!(
            "http://synthetic:proxy-test@{}",
            https.local_addr().unwrap()
        ),
    );
    with_env(
        &mut home,
        "http_proxy",
        &format!("http://{}", http.local_addr().unwrap()),
    );
    with_env(&mut home, "no_proxy", "localhost,other.example.invalid");
    with_env(&mut home, "SYNTHETIC_MAIL", "synthetic-mail-value");
    let listen = |listener: TcpListener, response: &'static [u8]| {
        listener.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut requests = Vec::new();
            while requests.len() < runs && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut peer, _)) => {
                        // An accepted socket can inherit the listener's nonblocking mode.
                        peer.set_nonblocking(false).unwrap();
                        peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                        let mut reader = BufReader::new(&peer);
                        let mut request = String::new();
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                                break;
                            }
                            request.push_str(&line);
                        }
                        requests.push(request);
                        peer.write_all(response).unwrap();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("{error}"),
                }
            }
            requests
        })
    };
    let tunnel = listen(
        https,
        b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n",
    );
    let empty_mail = b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\n{\"value\":[]}";
    let forward = listen(http, empty_mail);
    let bypass = listen(direct, empty_mail);
    let (out, _) = compare_live(&home, &["mail", "scan"], true, "scheme-specific proxies");
    assert_eq!(out.code, Some(0));
    assert!(out.stdout.contains("partial scan"));
    assert!(out.stdout.contains("account error secure: URLError"));
    assert!(!out.stdout.contains("account error forward"));
    assert!(!out.stdout.contains("account error bypass"));
    let requests = tunnel.join().unwrap();
    assert_eq!(requests.len(), runs, "{requests:?}");
    for request in requests {
        assert!(request.starts_with("CONNECT mail.example.invalid:443 HTTP/"));
        assert!(request
            .to_ascii_lowercase()
            .contains("proxy-authorization: basic "));
        assert!(!request.contains("synthetic-mail-value"));
    }
    for (requests, prefix) in [
        (
            forward.join().unwrap(),
            format!("GET http://{proxied}/v1.0/me/mailFolders/inbox/messages?"),
        ),
        (
            bypass.join().unwrap(),
            "GET /v1.0/me/mailFolders/inbox/messages?".to_owned(),
        ),
    ] {
        assert_eq!(requests.len(), runs, "{requests:?}");
        for request in requests {
            assert!(request.starts_with(&prefix), "{request}");
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: bearer synthetic-mail-value"));
        }
    }
    origin.set_nonblocking(true).unwrap();
    assert!(origin.accept().is_err());
}

#[test]
fn verification_hands_proxy_settings_to_python_before_token_resolution() {
    strict(NOW);
    let mut h = home();
    with_env(&mut h, "HTTPS_PROXY", "socks5://127.0.0.1:9");
    with_env(&mut h, "NO_PROXY", "api.github.com");
    assert_refused_unwritten(
        &h,
        &[
            "connect",
            "github",
            "--user",
            "synthetic",
            "--ref",
            "env:MISSING_SYNTHETIC",
        ],
        "configured proxy",
    );
}

#[test]
fn connector_policy_refuses_before_resolving_or_writing() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "connect-plugin-policy",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-policy-1249"]],
        files: &[(".plaintext", "")],
    });
    with_env(&mut h, "SYNTHETIC_TOKEN", "synthetic-token");
    let fixtures = h._dir.path().join("fixtures");
    std::fs::create_dir(&fixtures).unwrap();
    h.oracle_inputs.push(fixtures.clone());
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    for (args, code, reason) in [
        (
            &["connect", "github"][..],
            3,
            "connector github is not allowed by plugin policy",
        ),
        (
            &["connect", "slack", "--ref", "keychain:synthetic"],
            2,
            "secret backend keychain is not allowed by plugin policy",
        ),
        (
            &[
                "connect",
                "jira",
                "--base-url",
                "https://outside.example.com",
                "--email",
                "a@example.com",
                "--ref",
                "env:SYNTHETIC_TOKEN",
            ],
            1,
            "host outside.example.com is not in the plugin policy allowed_hosts",
        ),
    ] {
        assert_same(&h, args, true, reason);
        let direct = observe(&h, args, &Side::Native);
        assert_eq!(direct.code, Some(code), "{direct:?}");
        assert!(direct.stdout.contains(reason), "{direct:?}");
        assert!(!h.data.join("work/connectors.yaml").exists());
    }
}

#[test]
fn plugin_outlook_mail_on_a_corporate_machine_matches_python() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "plugin-outlook-mail-read",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("machine.yaml", "role: corporate\n"),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
            ),
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nprovides: {evidence_sources: sources.yaml}\npolicy: {allowed_connectors: [outlook]}\n",
            ),
            (
                "plugins/demo/sources.yaml",
                "sources: [{kind: outlook, token: 'env:SYNTHETIC_MAIL'}]\n",
            ),
        ],
    });
    let fixtures = h._dir.path().join("http-fixtures");
    let graph = fixtures.join("graph.microsoft.com");
    std::fs::create_dir_all(&graph).unwrap();
    std::fs::write(
        graph.join("v1.0_me_mailFolders_inbox_messages.json"),
        r#"{"value":[{"id":"mail-demo","subject":"Synthetic interview invitation","receivedDateTime":"2026-11-29T10:00:00Z","from":{"emailAddress":{"address":"sam@example.com"}}}]}"#,
    )
    .unwrap();
    h.oracle_inputs.push(fixtures.clone());
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut h, "SYNTHETIC_MAIL", "synthetic-token-value");
    let (want, _) = compare_live(&h, &["mail", "scan"], true, "plugin-only Outlook mailbox");
    assert_eq!(want.code, Some(0));
    assert!(want.stdout.contains("1 message(s) from 1 of 1 account(s)"));
    assert!(want.stdout.contains("interview=1"));
    assert!(!want.stdout.contains("Synthetic interview invitation"));
    assert!(!h.data.join("jobs/inbox.jsonl").exists());
}

#[test]
fn configured_graph_mail_read_matches_python() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "handover-graph-read",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "mail.yaml",
                "accounts: [{kind: graph, name: demo, token: 'env:SYNTHETIC_MAIL'}]\n",
            ),
        ],
    });
    let fixtures = h._dir.path().join("http-fixtures");
    std::fs::create_dir_all(fixtures.join("graph.microsoft.com")).unwrap();
    std::fs::write(
        fixtures.join("graph.microsoft.com/v1.0_me_mailFolders_inbox_messages.json"),
        r#"{"value":[{"id":"mail-demo","subject":"Synthetic greeting","receivedDateTime":"2026-11-29T10:00:00Z","from":{"emailAddress":{"address":"sam@example.com"}}}]}"#,
    )
    .unwrap();
    h.oracle_inputs.push(fixtures.clone());
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut h, "SYNTHETIC_MAIL", "synthetic-token-value");
    let (want, _) = compare_live(&h, &["mail", "scan"], true, "configured Graph mailbox");
    assert_eq!(want.code, Some(0));
    assert!(want.stdout.contains("1 message(s) from 1 of 1 account(s)"));
    assert!(!want.stdout.contains("Synthetic greeting"));
}

#[test]
fn configured_imap_and_graph_read_only_mail_matches_python() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "mixed-imap-graph-mail",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    home.aliases
        .push((format!("port: {port},"), "port: <imap>,"));
    let runs = if oracle::recording() { 3 } else { 1 };
    let mail = format!(
        "accounts:\n- {{kind: imap, name: demo-imap, host: 127.0.0.1, port: {port}, starttls: false, user: 'env:SYNTHETIC_IMAP', password: 'env:SYNTHETIC_IMAP'}}\n- {{kind: graph, name: demo-graph, token: 'env:SYNTHETIC_GRAPH'}}\n"
    );
    std::fs::write(home._dir.path().join("snap/data/mail.yaml"), mail).unwrap();
    with_env(&mut home, "SYNTHETIC_IMAP", "synthetic-imap");
    with_env(&mut home, "SYNTHETIC_GRAPH", "synthetic-graph");
    let fixtures = home._dir.path().join("http-fixtures");
    std::fs::create_dir_all(fixtures.join("graph.microsoft.com")).unwrap();
    std::fs::write(
        fixtures.join("graph.microsoft.com/v1.0_me_mailFolders_inbox_messages.json"),
        r#"{"value":[{"id":"graph-demo","subject":"Synthetic notice","receivedDateTime":"2026-11-29T10:00:00Z","from":{"emailAddress":{"address":"sam@example.com"}}}]}"#,
    )
    .unwrap();
    home.oracle_inputs.push(fixtures.clone());
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        for _ in 0..runs {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("IMAP fixture was not contacted: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            stream.write_all(b"* OK synthetic IMAP ready\r\n").unwrap();
            loop {
                let mut request = String::new();
                assert!(reader.read_line(&mut request).unwrap() > 0);
                let (tag, command) = request.trim_end().split_once(' ').unwrap();
                let upper = command.to_ascii_uppercase();
                let action = upper.split_whitespace().next().unwrap();
                let reply = match action {
                    "CAPABILITY" => "* CAPABILITY IMAP4rev1\r\n".to_owned(),
                    "LOGIN" => {
                        assert!(command.contains("synthetic-imap"));
                        String::new()
                    }
                    "EXAMINE" => "* FLAGS (\\Seen)\r\n* 1 EXISTS\r\n".to_owned(),
                    "SEARCH" => {
                        assert!(upper.contains("SINCE 23-NOV-2026"), "{command}");
                        "* SEARCH 1\r\n".to_owned()
                    }
                    "FETCH" => {
                        assert!(
                            upper.contains(
                                "BODY.PEEK[HEADER.FIELDS (MESSAGE-ID FROM SUBJECT DATE)]"
                            ),
                            "{command}"
                        );
                        let headers = "Message-ID: <imap-demo@example.com>\r\nFrom: sam@example.com\r\nSubject: =?utf-8?B?VGVjaG5pY2FsIHNjcmVlbg==?=\r\nDate: Sun, 29 Nov 2026 10:00:00 +0000\r\n\r\n";
                        format!("* 1 FETCH (BODY[HEADER.FIELDS (MESSAGE-ID FROM SUBJECT DATE)] {{{}}}\r\n{headers})\r\n", headers.len())
                    }
                    "LOGOUT" => "* BYE synthetic IMAP closed\r\n".to_owned(),
                    _ => panic!("unexpected IMAP command: {command}"),
                };
                let reply = format!("{reply}{tag} OK {action} complete\r\n");
                let sent = stream.write_all(reply.as_bytes());
                if action == "LOGOUT" {
                    // The peer can close as soon as it sees BYE.
                    if let Err(error) = sent {
                        assert!(
                            matches!(
                                error.kind(),
                                std::io::ErrorKind::BrokenPipe
                                    | std::io::ErrorKind::ConnectionReset
                            ),
                            "{error}"
                        );
                    }
                    break;
                }
                sent.unwrap();
            }
        }
    });
    let (want, _) = compare_live(&home, &["mail", "scan"], true, "mixed IMAP and Graph mail");
    assert_eq!(want.code, Some(0), "{want:?}");
    assert!(
        want.stdout.contains("2 message(s) from 2 of 2 account(s)"),
        "{want:?}"
    );
    assert!(!want.stdout.contains("partial scan"), "{want:?}");
    assert!(want.stdout.contains("interview=1"), "{want:?}");
    server.join().unwrap();
}

#[test]
fn plugin_command_collection_requires_and_obeys_execution_permission() {
    strict(NOW);
    for (lock, count) in [
        (
            r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo","exec_allowed":true}}}"#,
            1,
        ),
        (
            r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo","exec_allowed":false}}}"#,
            0,
        ),
    ] {
        let home = prepare_setup(&Setup {
            id: "plugin-command-collection",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
                (
                    "plugins/demo/careerbrew-plugin.yaml",
                    "name: demo\nversion: '1'\nprovides: {evidence_sources: sources.yaml}\n",
                ),
                (
                    "plugins/demo/sources.yaml",
                    "sources: [{kind: command, run: '/bin/sh ./source.sh'}]\n",
                ),
                (
                    "plugins/demo/source.sh",
                    concat!(
                        r#"/usr/bin/touch "$CAREERBREW_HOME/work/command-ran""#,
                        "\n",
                        r#"printf '%s
' '{"id":"e1","title":"Synthetic result","at":"2026-11-29T10:00:00Z","tags":["quality"]}'"#,
                        "\n",
                    ),
                ),
                ("work/fixture.txt", "synthetic"),
            ],
        });
        std::fs::write(home._dir.path().join("snap/data/plugins.lock.json"), lock).unwrap();
        let (want, _) = compare_live(
            &home,
            &["work", "collect"],
            true,
            "plugin command execution policy",
        );
        assert!(
            want.stdout.contains(&format!("evidence: {count} new")),
            "{want:?}"
        );
        assert_eq!(home.data.join("work/command-ran").exists(), count == 1);
    }
}

#[test]
fn outlook_device_sign_in_on_a_terminal_matches_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "outlook-terminal-device",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\noutlook_client_id: demo-client\n",
            ),
            ("work/outlook-auth.json", r#"{"reconnect":true}"#),
        ],
    });
    let fixtures = home._dir.path().join("http-fixtures");
    let login = fixtures.join("login.microsoftonline.com");
    std::fs::create_dir_all(&login).unwrap();
    std::fs::write(
        login.join("organizations_oauth2_v2.0_devicecode.json"),
        r#"{"device_code":"synthetic-device-private","user_code":"DEMO-2026","verification_uri":"https://microsoft.com/devicelogin","expires_in":120,"interval":1}"#,
    )
    .unwrap();
    std::fs::write(
        login.join("organizations_oauth2_v2.0_token.json"),
        r#"{"access_token":"synthetic-access","refresh_token":"synthetic-refresh","expires_in":3600}"#,
    )
    .unwrap();
    home.oracle_inputs.push(fixtures.clone());
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    fake_tools(
        &mut home,
        &[(
            "security",
            r#"test "$1" = "-i" || exit 1
           read -r command
           case "$command" in
               *careerbrew.outlook.refresh*synthetic-refresh*) /usr/bin/touch "$CAREERBREW_HOME/keychain-wrote-fixture" ;;
               *) exit 1 ;;
           esac"#,
        )],
    );
    let args = ["connect", "outlook", "--no-verify"];
    assert_same_tty(&home, &args, "device sign-in and Keychain receipt");
    let result = observe_tty(&home, &args, &Side::Native);
    assert_eq!(result.code, Some(0), "{result:?}");
    assert!(result.stdout.contains("DEMO-2026"));
    assert!(!result.stdout.contains("synthetic-device-private"));
    assert!(!result.stdout.contains("synthetic-refresh"));
    assert!(home.data.join("keychain-wrote-fixture").exists());
    let saved = std::fs::read_to_string(home.data.join("work/connectors.yaml")).unwrap();
    assert!(saved.contains("keychain:careerbrew.outlook.refresh"));
    assert!(!saved.contains("synthetic-refresh"));
    restore(&home);
    mark_test_owner(&home.data);
    keep(&home);
    home.oracle_inputs
        .push(home._dir.path().join("snap/.data.careerbrew-test-owner"));
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    let (got, _) = compare_live(&home, &args, true, "US-81 marked fixture pipe");
    assert_eq!(got.code, Some(0));
    assert!(got.stdout.contains("DEMO-2026"));
    assert!(!got.stdout.contains("synthetic-refresh"));
    assert!(!got.stdout.contains("synthetic-device-private"));
}

#[test]
fn configured_outlook_refresh_and_collection_match_python() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "handover-outlook-refresh",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/connectors.yaml",
                "connectors: [{kind: outlook, auth: device, client_id: demo-client, token: 'env:SYNTHETIC_OUTLOOK'}]\n",
            ),
        ],
    });
    with_env(&mut h, "SYNTHETIC_OUTLOOK", "synthetic-refresh-value");
    compare_outlook_collection(
        &mut h,
        r#"{"access_token":"synthetic-access","expires_in":3600}"#,
    );
}

const PROXY_TOKEN: &str = r#"{"access_token":"synthetic-access","expires_in":3600}"#;
const PROXY_CALENDAR: &str = r#"{"value":[{"id":"proxy-meeting-demo","subject":"Synthetic meeting","start":{"dateTime":"2026-11-29T10:00:00Z"},"isOrganizer":true}]}"#;

#[test]
fn outlook_collection_refreshes_and_fetches_through_an_https_proxy() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "outlook-collection-https-proxy",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/connectors.yaml",
                "connectors: [{kind: outlook, auth: device, client_id: demo-client, token: 'env:SYNTHETIC_OUTLOOK'}]\n",
            ),
        ],
    });
    // The proxy serves both upstream names over TLS on loopback. Each run
    // must complete a token POST and an authorized calendar GET.
    let proxy_dir = home._dir.path().join("outlook-proxy");
    std::fs::create_dir(&proxy_dir).unwrap();
    let (address, proxy) = outlook_proxy(&proxy_dir);
    home.aliases.push((address.clone(), "<outlook-proxy>"));
    home.oracle_inputs
        .extend(["ca.cnf", "server.ext"].map(|name| proxy_dir.join(name)));
    home.fixture = serde_json::json!([home.fixture, PROXY_TOKEN, PROXY_CALENDAR]).to_string();
    with_env(&mut home, "https_proxy", &format!("http://{address}"));
    with_env(&mut home, "no_proxy", "other.example.invalid");
    with_env(
        &mut home,
        "SSL_CERT_FILE",
        proxy_dir.join("ca.pem").to_str().unwrap(),
    );
    with_env(&mut home, "SYNTHETIC_OUTLOOK", "synthetic-refresh-value");
    let (want, _) = compare_live(
        &home,
        &["work", "collect"],
        true,
        "Outlook collection via an accepting HTTPS proxy",
    );
    proxy.join().unwrap();
    assert_eq!(want.code, Some(0), "{want:?}");
    let saved = std::fs::read_to_string(home.data.join("work/evidence.jsonl")).unwrap();
    assert!(saved.contains("proxy-meeting-demo"));
    assert!(!saved.contains("synthetic-access"));
}

fn outlook_proxy_tls(dir: &std::path::Path) -> std::sync::Arc<rustls::ServerConfig> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};

    let openssl = |args: &[&str]| {
        let out = std::process::Command::new("/usr/bin/openssl")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    // Own settings: the system's may already mark a CA, and an old openssl
    // then writes `basicConstraints` twice, which rustls refuses (#1934).
    std::fs::write(
        dir.join("ca.cnf"),
        "[req]\ndistinguished_name=name\n[name]\n[ca]\nbasicConstraints=critical,CA:TRUE\n",
    )
    .unwrap();
    openssl(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-days",
        "2",
        "-subj",
        "/CN=Careerbrew Test CA",
        "-config",
        "ca.cnf",
        "-extensions",
        "ca",
        "-keyout",
        "ca.key",
        "-out",
        "ca.pem",
    ]);
    openssl(&[
        "req",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-subj",
        "/CN=localhost",
        "-keyout",
        "server.key",
        "-out",
        "server.csr",
    ]);
    std::fs::write(
        dir.join("server.ext"),
        "subjectAltName=DNS:graph.microsoft.com,DNS:login.microsoftonline.com\nextendedKeyUsage=serverAuth\n",
    )
    .unwrap();
    openssl(&[
        "x509",
        "-req",
        "-in",
        "server.csr",
        "-CA",
        "ca.pem",
        "-CAkey",
        "ca.key",
        "-CAcreateserial",
        "-days",
        "2",
        "-extfile",
        "server.ext",
        "-out",
        "server.pem",
    ]);
    let cert = CertificateDer::from_pem_file(dir.join("server.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(dir.join("server.key")).unwrap();
    std::sync::Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap(),
    )
}

fn outlook_proxy(dir: &std::path::Path) -> (String, std::thread::JoinHandle<()>) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    fn request(reader: &mut impl BufRead) -> (String, std::collections::BTreeMap<String, String>) {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut headers = std::collections::BTreeMap::new();
        loop {
            let mut row = String::new();
            if reader.read_line(&mut row).unwrap() == 0 || row == "\r\n" {
                break;
            }
            let (name, value) = row.split_once(':').unwrap();
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
        (line, headers)
    }

    let tls = outlook_proxy_tls(dir);
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let count = if oracle::recording() { 3 } else { 1 };
    let thread = std::thread::spawn(move || {
        for _ in 0..count {
            for host in ["login.microsoftonline.com", "graph.microsoft.com"] {
                let deadline = Instant::now() + Duration::from_secs(20);
                let mut socket = loop {
                    match listener.accept() {
                        Ok((socket, _)) => break socket,
                        Err(error)
                            if error.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        Err(error) => panic!("proxy accept: {error}"),
                    }
                };
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                let (line, _) = request(&mut BufReader::new(&mut socket));
                assert!(
                    line.starts_with(&format!("CONNECT {host}:443 HTTP/")),
                    "{line}"
                );
                socket
                    .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                    .unwrap();
                let mut stream = rustls::StreamOwned::new(
                    rustls::ServerConnection::new(tls.clone()).unwrap(),
                    socket,
                );
                let mut reader = BufReader::new(&mut stream);
                let (line, headers) = request(&mut reader);
                let mut words = line.split_whitespace();
                let method = words.next().unwrap();
                let path = words.next().unwrap();
                let prefix = format!("https://{host}");
                let path = path.strip_prefix(&prefix).unwrap_or(path);
                let response = if host == "login.microsoftonline.com" {
                    assert!(method == "POST" && path.ends_with("/token"), "{line}");
                    let mut body = vec![0; headers["content-length"].parse().unwrap()];
                    reader.read_exact(&mut body).unwrap();
                    assert!(String::from_utf8(body)
                        .unwrap()
                        .contains("refresh_token=synthetic-refresh-value"));
                    PROXY_TOKEN
                } else {
                    assert!(
                        method == "GET" && path.starts_with("/v1.0/me/calendarView?"),
                        "{line}"
                    );
                    assert_eq!(headers["authorization"], "Bearer synthetic-access");
                    PROXY_CALENDAR
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                )
                .unwrap();
                stream.conn.send_close_notify();
                stream.flush().unwrap();
            }
        }
    });
    (address, thread)
}

#[test]
fn configured_outlook_refresh_persists_the_rotated_token_like_python() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "handover-outlook-rotation",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/connectors.yaml",
                "connectors: [{kind: outlook, auth: device, client_id: demo-client, token: 'keychain:synthetic-outlook'}]\n",
            ),
        ],
    });
    fake_tools(
        &mut h,
        &[(
            "security",
            r#"case "$1" in
                find-generic-password) printf '%s\n' synthetic-refresh-value ;;
                -i)
                    read -r command
                    case "$command" in
                        *" -w synthetic-rotated") /usr/bin/touch "$CAREERBREW_HOME/work/rotated-fixture" ;;
                        *) exit 1 ;;
                    esac
                    ;;
                *) exit 1 ;;
            esac"#,
        )],
    );
    compare_outlook_collection(
        &mut h,
        r#"{"access_token":"synthetic-access","refresh_token":"synthetic-rotated","expires_in":3600}"#,
    );
    assert!(h.data.join("work/rotated-fixture").exists());
}

fn compare_outlook_collection(h: &mut Home, refresh_reply: &str) {
    let fixtures = h._dir.path().join("http-fixtures");
    for (path, text) in [
        (
            "login.microsoftonline.com/organizations_oauth2_v2.0_token.json",
            refresh_reply,
        ),
        (
            "graph.microsoft.com/v1.0_me_calendarView.json",
            r#"{"value":[{"id":"meeting-demo","subject":"Synthetic meeting","start":{"dateTime":"2026-11-29T10:00:00Z"},"isOrganizer":true}]}"#,
        ),
    ] {
        let path = fixtures.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    h.oracle_inputs.push(fixtures.clone());
    with_env(h, "CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap());
    let (want, _) = compare_live(h, &["work", "collect"], true, "existing Outlook sign-in");
    assert_eq!(want.code, Some(0));
    let saved = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    assert!(saved.contains("meeting-demo"));
    assert!(!saved.contains("synthetic-access"));
}

#[test]
fn configured_jmap_mail_read_matches_python() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "handover-jmap-read",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "mail.yaml",
                "accounts: [{kind: jmap, name: demo, token: 'env:SYNTHETIC_MAIL'}]\n",
            ),
        ],
    });
    let fixtures = h._dir.path().join("http-fixtures");
    let server = fixtures.join("api.fastmail.com");
    std::fs::create_dir_all(&server).unwrap();
    std::fs::write(
        server.join("jmap_session.json"),
        r#"{"primaryAccounts":{"urn:ietf:params:jmap:mail":"demo"},"apiUrl":"https://api.fastmail.com/jmap/api"}"#,
    )
    .unwrap();
    std::fs::write(
        server.join("jmap_api.json"),
        r#"{"methodResponses":[["Mailbox/query",{"ids":["inbox-demo"]},"0"],["Email/query",{"ids":["mail-demo"],"position":0,"total":1},"0"],["Email/get",{"list":[{"id":"mail-demo","subject":"Synthetic greeting","receivedAt":"2026-11-29T10:00:00Z","from":[{"email":"sam@example.com"}]}]},"1"]]}"#,
    )
    .unwrap();
    h.oracle_inputs.push(fixtures.clone());
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut h, "SYNTHETIC_MAIL", "synthetic-token-value");
    let (want, _) = compare_live(&h, &["mail", "scan"], true, "configured JMAP mailbox");
    assert_eq!(want.code, Some(0));
    assert!(want.stdout.contains("1 message(s) from 1 of 1 account(s)"));
    assert!(!want.stdout.contains("Synthetic greeting"));
}
