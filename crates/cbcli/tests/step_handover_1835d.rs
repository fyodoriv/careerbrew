//! Four hand-overs of #1835 that a normal day meets, served natively: `work
//! claim take` with a resource the store refuses, `work agent event` for a
//! session that does not exist, `work session ask` on a project with a quiet
//! date, and `work project check --since` on a source saved as a link. Each
//! case compares the native answer with Python's recorded one.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use oracle::{assert_same, compare_live, prepare_setup};

use common::{strict, synthetic_index, with_env, Home, Setup};

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

/// Fixed records: `session open` writes random ids, and two recordings of a
/// case must be equal.
const SYNTH: (&str, &str) = ("work/projects.yaml", "projects:\n  synth: {}\n");
const SESSION: (&str, &str) = (
    "work/sessions.json",
    r#"{"claims": [], "sessions": [{"day": "2026-11-30", "ended": "", "id": "sess-1", "project": "synth", "started": "2026-11-30T08:00:00+00:00"}]}"#,
);
const OPEN: &[(&str, &str)] = &[PLAIN, ZONE, SYNTH, SESSION];

fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = prepare_setup(&Setup { id, cli, files });
    synthetic_index(&mut h);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

fn same(h: &Home, args: &[&str], label: &str) {
    assert_same(h, args, true, label);
}

#[test]
fn a_claim_on_a_resource_the_store_refuses_matches_python() {
    strict(NOW);
    let h = home("h1835d-claim", &[], OPEN);
    let long = format!("file:{}", "a".repeat(200));
    for resource in [
        "file:a b",
        "notes.md",
        "mail:synthetic",
        "file:",
        "it's a \"file\"",
        "  café notes  ",
        "file:a\u{a0}b",
        "file:a\nb",
        long.as_str(),
        "pr:a/b#01",
        "pr:a/b#1 ",
        "pr:../b#1",
    ] {
        same(
            &h,
            &["work", "claim", "take", resource, "--session", "sess-1"],
            resource,
        );
    }
    same(
        &h,
        &[
            "work",
            "claim",
            "take",
            "bad",
            "--session",
            "no one",
            "--minutes",
            "900",
        ],
        "the resource is read before the session and the minutes",
    );
    same(
        &h,
        &[
            "work",
            "claim",
            "release",
            "file:a b",
            "--session",
            "sess-1",
        ],
        "release of a bad resource",
    );
    // A name outside ASCII is one the store does accept.
    let name = "file:r\u{e9}sum\u{e9}.md";
    let take = ["work", "claim", "take", name, "--session", "sess-1"];
    same(&h, &take, "a name outside ASCII");
    const CLAIMED: (&str, &str) = (
        "work/sessions.json",
        "{\"claims\": [{\"at\": \"2026-11-30T08:30:00+00:00\", \"resource\": \"file:r\\u00e9sum\\u00e9.md\", \"session\": \"sess-1\", \"until\": \"2026-11-30T23:00:00+00:00\"}], \"sessions\": [{\"day\": \"2026-11-30\", \"ended\": \"\", \"id\": \"sess-1\", \"project\": \"synth\", \"started\": \"2026-11-30T08:00:00+00:00\"}]}",
    );
    let held = home("h1835d-claim-held", &[], &[PLAIN, ZONE, SYNTH, CLAIMED]);
    let (renewed, _) = compare_live(&held, &take, true, "renewed");
    assert!(renewed.stdout.starts_with("renewed "), "{renewed:?}");
    let release = ["work", "claim", "release", name, "--session", "sess-1"];
    let (released, _) = compare_live(&held, &release, true, "released");
    assert!(released.stdout.starts_with("released "), "{released:?}");
}

#[test]
fn an_agent_event_for_a_session_that_does_not_exist_matches_python() {
    strict(NOW);
    let h = home("h1835d-agent", &[], OPEN);
    let long = "n".repeat(70);
    for session in [
        "nobody",
        "o'brien",
        "ren\u{e9}e",
        "a \\ \"b\"",
        long.as_str(),
    ] {
        same(
            &h,
            &[
                "work",
                "agent",
                "event",
                "bot",
                "did a step",
                "--session",
                session,
            ],
            session,
        );
    }
    same(
        &h,
        &[
            "work",
            "agent",
            "event",
            "bad name!",
            "caf\u{e9}",
            "--session",
            "nobody",
        ],
        "the session is read before the other words",
    );
    let empty = home("h1835d-agent-empty", &[], &[PLAIN, ZONE]);
    same(
        &empty,
        &["work", "agent", "event", "bot", "x", "--session", "sess-1"],
        "no saved session",
    );
}

const fn projects(quiet: &'static str) -> (&'static str, &'static str) {
    ("work/projects.yaml", quiet)
}

/// A running session asks while its project is quiet, on the return date,
/// and after it.
#[test]
fn a_session_ask_with_a_saved_quiet_date_matches_python() {
    strict(NOW);
    const QUIET: &str = "projects:\n  synth: {quiet_until: '2026-12-01'}\n";
    const COMPACT: &str = "projects:\n  synth: {quiet_until: '20261201'}\n";
    const RETURN: &str = "projects:\n  synth: {quiet_until: '2026-11-30'}\n";
    const PAST: &str = "projects:\n  synth: {quiet_until: '2026-11-02'}\n";
    let ask: &[&str] = &[
        "work",
        "session",
        "ask",
        "sess-1",
        "Which synthetic option?",
        "--recheck",
        "https://example.com/decision",
    ];
    for (id, quiet) in [("h1835d-ask-quiet", QUIET), ("h1835d-ask-compact", COMPACT)] {
        let files: &'static [(&'static str, &'static str)] =
            Box::leak(Box::new([PLAIN, ZONE, projects(quiet), SESSION]));
        let h = home(id, &[], files);
        same(&h, ask, "a quiet project");
        same(
            &h,
            &["work", "session", "ask", "synth", "   "],
            "quiet is checked before the question",
        );
    }
    for (id, quiet) in [("h1835d-ask-return", RETURN), ("h1835d-ask-past", PAST)] {
        let files: &'static [(&'static str, &'static str)] =
            Box::leak(Box::new([PLAIN, ZONE, projects(quiet), SESSION]));
        let h = home(id, &[], files);
        same(&h, ask, "asked from the return date on");
    }
}

const LINKS: (&str, &str) = (
    "work/projects.yaml",
    r#"projects:
  alpha:
    sources:
      - {kind: tracker, ref: 'https://synthetic.atlassian.net/issues/SYN-1', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: chat, ref: 'https://synthetic.slack.com/messages/C0SYNTH', reference: false, checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: chat, ref: 'https://chat.example.com/messages/C0SYNTH', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: 'https://example.com/document/u/0/synthetic#heading=h.1', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: repo, ref: 'https://git.example.org/demo/synthetic', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: 'https://example.com/shared/plan?tab=1', checked_at: '2026-11-18T12:00:00+00:00'}
"#,
);
const CONNECTORS: (&str, &str) = (
    "work/connectors.yaml",
    "connectors:\n\
     - {kind: jira, base_url: 'https://synthetic.atlassian.net', email: 'someone@example.com', token: 'env:CB_SYNTHETIC_TOKEN'}\n\
     - {kind: slack, token: 'env:CB_SYNTHETIC_TOKEN'}\n\
     - {kind: gdocs, token: 'env:CB_SYNTHETIC_TOKEN'}\n\
     - {kind: github, token: 'env:CB_SYNTHETIC_TOKEN'}\n",
);
/// Without this grant Python says that reading is off and opens no link.
const READING: &[&[&str]] = &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]];
/// One recorded answer per request, kept in the test home: the recorder runs a
/// pinned tree, which holds no file of this branch.
const ANSWERS: &[(&str, &str)] = &[
    (
        "http/api.github.com/repos_https_git.example.org_demo_synthetic_pulls.json",
        r#"[{"number": 1, "updated_at": "2026-11-29T00:00:00Z"}, {"number": 2, "updated_at": "2026-11-01T00:00:00Z"}]"#,
    ),
    (
        "http/slack.com/api_search.messages.json",
        r#"{"ok": true, "messages": {"matches": [{"ts": "1795800000.000100", "permalink": "https://synthetic.slack.com/archives/C0SYNTH/p1"}]}}"#,
    ),
    (
        "http/synthetic.atlassian.net/rest_api_3_issue_https_synthetic.atlassian.net_issues_SYN-1.json",
        r#"{"__status": 404}"#,
    ),
    (
        "http/www.googleapis.com/drive_v3_files_https_example.com_document_u_0_synthetic.json",
        r#"{"__status": 404}"#,
    ),
    (
        "http/www.googleapis.com/drive_v3_files_https_example.com_shared_plan.json",
        r#"{"name": "Synthetic plan", "modifiedTime": "2026-11-20T10:00:00.000Z"}"#,
    ),
];
const SINCE: [&str; 5] = ["work", "project", "check", "alpha", "--since"];

#[test]
fn project_check_since_a_source_saved_as_a_link_matches_python() {
    strict(NOW);
    let none = home("h1835d-since-none", READING, &[PLAIN, ZONE, LINKS]);
    let (missing, _) = compare_live(&none, &SINCE, true, "no connector");
    assert!(missing.stdout.contains("no jira connector"), "{missing:?}");

    let files: &'static [(&'static str, &'static str)] = Box::leak(
        [&[PLAIN, ZONE, LINKS, CONNECTORS], ANSWERS]
            .concat()
            .into_boxed_slice(),
    );
    let mut answered = home("h1835d-since-read", READING, files);
    with_env(&mut answered, "CB_SYNTHETIC_TOKEN", "synthetic");
    let served = answered.data.join("http");
    with_env(
        &mut answered,
        "CAREERBREW_HTTP_FIXTURES",
        served.to_str().unwrap(),
    );
    let (read, _) = compare_live(&answered, &SINCE, true, "each service answers");
    for line in [
        "tracker answered 404",
        "no reader for synthetic.slack.com",
        "doc answered 404",
        "1 change(s)",
    ] {
        assert!(read.stdout.contains(line), "{line}: {read:?}");
    }

    // A served link before a missing local doc: every source is checked before
    // the first request. The recorded answer is a pipe, so a read of it shows.
    let pipes = tempfile::tempdir().unwrap();
    std::fs::create_dir(pipes.path().join("slack.com")).unwrap();
    let pipe = pipes.path().join("slack.com/api_search.messages.json");
    let made = std::process::Command::new("/usr/bin/mkfifo")
        .arg(&pipe)
        .status()
        .unwrap();
    assert!(made.success());
    const CHAT: &str = "      - {kind: chat, ref: 'https://chat.example.com/messages/C0SYNTH', checked_at: '2026-11-18T12:00:00+00:00'}\n";
    const LOCAL_DOC: &str = "      - {kind: doc, ref: 'notes/weekly plan.md', checked_at: '2026-11-18T12:00:00+00:00'}\n";
    // The first run is the control: the served link alone does read the pipe.
    for (sources, sent) in [
        (CHAT.to_owned(), true),
        (format!("{CHAT}{LOCAL_DOC}"), false),
    ] {
        std::fs::write(
            answered.data.join("work/projects.yaml"),
            format!("projects:\n  alpha:\n    sources:\n{sources}"),
        )
        .unwrap();
        let requested = Arc::new(AtomicBool::new(false));
        let (seen, answer) = (requested.clone(), pipe.clone());
        let service = std::thread::spawn(move || {
            let mut pipe = std::fs::OpenOptions::new()
                .write(true)
                .open(answer)
                .unwrap();
            seen.store(true, Ordering::SeqCst);
            // The test releases an unread pipe, so a failed write is fine.
            let _ = pipe.write_all(br#"{"ok": true, "messages": {"matches": []}}"#);
        });
        let got = common::observe_configured(&answered, &SINCE, &common::Side::Native, |native| {
            native.env("CAREERBREW_HTTP_FIXTURES", pipes.path());
        });
        assert_eq!(requested.load(Ordering::SeqCst), sent, "{got:?}");
        assert_eq!(got.code, Some(if sent { 0 } else { 64 }), "{got:?}");
        if !sent {
            std::io::read_to_string(std::fs::File::open(&pipe).unwrap()).unwrap();
        }
        service.join().unwrap();
    }

    // `http.client` refuses the space before it sends, so this stays offline.
    const SPACED: (&str, &str) = (
        "work/projects.yaml",
        r#"projects:
  alpha:
    sources:
      - {kind: tracker, ref: 'https://synthetic.atlassian.net/issues/SYN 1', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: repo, ref: 'https://git.example.org/demo/syn thetic', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: tracker, ref: 'https://synthetic.atlassian.net/issues/Задача-1', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: 'https://example.com/café', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: repo, ref: 'https://git.example.org/demo/.github/naïve', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: 'https://example.com/a café', checked_at: '2026-11-18T12:00:00+00:00'}
"#,
    );
    let mut spaced = home(
        "h1835d-since-space",
        READING,
        &[PLAIN, ZONE, SPACED, CONNECTORS],
    );
    with_env(&mut spaced, "CB_SYNTHETIC_TOKEN", "synthetic");
    let (unsent, _) = compare_live(&spaced, &SINCE, true, "a link with a space");
    assert!(unsent.stdout.contains("(InvalidURL)"), "{unsent:?}");
    assert!(unsent.stdout.contains("(UnicodeEncodeError)"), "{unsent:?}");

    // `urllib` drops the fragment before it looks for a space.
    const FRAGMENT: &str = r#"projects:
  alpha:
    sources:
      - {kind: doc, ref: 'https://example.com/shared/plan?tab=1#my part', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: 'https://example.com/document/u/0/synthetic#my part', checked_at: '2026-11-18'}
      - {kind: chat, ref: 'https://chat.example.com/messages/канал', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: 'https://example.com/shared/plan?tab=1#раздел', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: repo, ref: 'https://git.example.org/demo/.github', checked_at: '2026-11-18T12:00:00+00:00'}
"#;
    let files: &'static [(&'static str, &'static str)] = Box::leak(
        [
            &[PLAIN, ZONE, ("work/projects.yaml", FRAGMENT), CONNECTORS],
            ANSWERS,
        ]
        .concat()
        .into_boxed_slice(),
    );
    let mut fragment = home("h1835d-since-fragment", READING, files);
    with_env(&mut fragment, "CB_SYNTHETIC_TOKEN", "synthetic");
    let served = fragment.data.join("http");
    with_env(
        &mut fragment,
        "CAREERBREW_HTTP_FIXTURES",
        served.to_str().unwrap(),
    );
    let (read, _) = compare_live(&fragment, &SINCE, true, "a space after the fragment sign");
    assert!(read.stdout.contains("1 change(s)"), "{read:?}");
    assert!(!read.stdout.contains("InvalidURL"), "{read:?}");
}

/// The host rule comes before `http.client`: a link it cannot send says the
/// refused connector host, not the class of the send error.
#[test]
fn a_refused_connector_host_is_said_before_a_link_that_cannot_be_sent() {
    strict(NOW);
    const POLICY: (&str, &str) = (
        "plugins/demo-hosts/careerbrew-plugin.yaml",
        "name: demo-hosts\nversion: '1'\npolicy:\n  agent_may_read_business: true\n  allowed_hosts: [example.com]\n",
    );
    const LOCK: (&str, &str) = (
        "plugins.lock.json",
        r#"{"plugins":{"demo-hosts":{"name":"demo-hosts","version":"1","origin":"plugin:demo-hosts"}}}"#,
    );
    const REFUSED: (&str, &str) = (
        "work/projects.yaml",
        r#"projects:
  alpha:
    sources:
      - {kind: tracker, ref: 'https://example.com/issues/SYN 1', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: 'https://example.com/café', checked_at: '2026-11-18T12:00:00+00:00'}
"#,
    );
    let mut h = home(
        "h1835d-since-host",
        &[],
        &[PLAIN, ZONE, LOCK, POLICY, REFUSED, CONNECTORS],
    );
    with_env(&mut h, "CB_SYNTHETIC_TOKEN", "synthetic");
    let (refused, _) = compare_live(&h, &SINCE, true, "a refused connector host");
    assert!(refused.stdout.contains("allowed_hosts"), "{refused:?}");
    for class in ["InvalidURL", "UnicodeEncodeError"] {
        assert!(!refused.stdout.contains(class), "{refused:?}");
    }
}

/// `http.client` sends the path and query of the URL as they are, up to the
/// `#`. Every link that native serves must go out the same way.
#[test]
fn a_link_that_native_serves_goes_out_as_python_sends_it() {
    use careerbrew_sources::connectors::quote;
    use careerbrew_sources::http::rewritten;
    use std::io::Read;

    let send = |target: &str| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (mut request, mut byte) = (Vec::new(), [0_u8]);
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .unwrap();
            String::from_utf8(request).unwrap()
        });
        careerbrew_sources::transport::Transport::Network { deadline: None }
            .get_json_as_urllib(
                &format!("http://127.0.0.1:{port}{target}"),
                &[
                    ("Content-Type", "application/json".to_owned()),
                    ("Authorization", "Bearer synthetic".to_owned()),
                ],
                None,
            )
            .unwrap();
        server.join().unwrap()
    };

    // Every printable mark that is not handed over, in the path and the query.
    let target =
        "/issue/https://example.com//a'b!$&()*+,-:;=@[]_|~%20%zz/.github/..x/x../a%2eb?x=/y!$()*+,-:;=@[]_|~/./..?&a=%2F";
    assert!(!rewritten(target), "{target}");
    let request = send(target);
    assert!(
        request.starts_with(&format!("GET {target} HTTP/1.1\r\n")),
        "{request}"
    );
    for header in [
        "Accept: application/json",
        "Content-Type: application/json",
        "Authorization: Bearer synthetic",
    ] {
        assert!(request.contains(header), "{header}: {request}");
    }

    // `ureq` would change these, so another sender writes them.
    for changed in [
        "/a\"b",
        "/a<b",
        "/a>b",
        "/a^b",
        "/a{b",
        "/a}b",
        "/a`b",
        "/a/./b",
        "/a/%2e%2e/b",
        "/a/..",
        "/a/.%2E/b",
        "/a\\b",
        "/a?x='b",
    ] {
        assert!(rewritten(changed), "{changed}");
        let request = send(changed);
        assert!(
            request.starts_with(&format!("GET {changed} HTTP/1.1\r\n")),
            "{request}"
        );
        assert!(
            request.contains("Authorization: Bearer synthetic"),
            "{request}"
        );
    }

    let jql = format!("/search?jql={}", quote("parent = https://example.com/a%2F"));
    assert_eq!(
        jql,
        "/search?jql=parent%20%3D%20https%3A//example.com/a%252F"
    );
    assert!(send(&jql).starts_with(&format!("GET {jql} HTTP/1.1\r\n")));
}

/// A dotted link reaches the service as written, also at a connector host
/// that `urllib` decodes.
#[test]
fn a_dotted_link_goes_out_as_written_also_to_an_odd_api_host() {
    use std::io::Read;
    strict(NOW);
    let mut h = home("h1835d-since-none", READING, &[PLAIN, ZONE, LINKS]);
    with_env(&mut h, "CB_SYNTHETIC_TOKEN", "synthetic");
    let link = "https://example.com/a/../b";
    std::fs::write(
        h.data.join("work/projects.yaml"),
        format!("projects:\n  alpha:\n    sources:\n      - {{kind: tracker, ref: '{link}', checked_at: '2026-11-18T12:00:00+00:00'}}\n"),
    )
    .unwrap();
    let jira = |base: &str| {
        std::fs::write(
            h.data.join("work/connectors.yaml"),
            format!("connectors:\n - {{kind: jira, base_url: '{base}', email: 'someone@example.com', token: 'env:CB_SYNTHETIC_TOKEN'}}\n"),
        )
        .unwrap();
    };

    // `%6C` is an `l`: the second host is `localhost` once decoded.
    for host in ["127.0.0.1", "%6Cocalhost"] {
        let decoded = host.replace("%6C", "l");
        let listener = std::net::TcpListener::bind(format!("{decoded}:0")).unwrap();
        let port = listener.local_addr().unwrap().port();
        jira(&format!("http://{host}:{port}"));
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (mut request, mut byte) = (Vec::new(), [0_u8]);
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            String::from_utf8(request).unwrap()
        });
        let got = common::observe_configured(&h, &SINCE, &common::Side::Native, |_| {});
        assert_eq!(got.code, Some(0), "{host}: {got:?}");
        let request = server.join().unwrap().to_ascii_lowercase();
        assert!(request.lines().next().unwrap().contains(link), "{request}");
        let line = format!("host: {decoded}:{port}\r\n");
        assert!(request.contains(&line), "{host}: {request}");
    }
}
