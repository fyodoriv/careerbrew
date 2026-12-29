//! rust-10 native handlers: `draft fit` and `draft check` must match the
//! Python console script byte for byte (stdout, exit code, data-root files,
//! event rows) in synthetic homes, and refuse every input they do not port.
//! All thread and draft text here is synthetic.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
mod seed;
use oracle::assert_same;
use seed::prepare_setup;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";

#[test]
fn configured_graph_scan_deduplicates_interviews_and_keeps_them_private() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "native-graph-mail",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "mail.yaml",
                "accounts: [{name: example, kind: graph, token: 'env:SYNTHETIC_MAIL_TOKEN'}]\n",
            ),
        ],
    });
    let fixtures = tempfile::tempdir().unwrap();
    let graph = fixtures.path().join("graph.microsoft.com");
    std::fs::create_dir(&graph).unwrap();
    std::fs::write(
        graph.join("v1.0_me_mailFolders_inbox_messages.json"),
        r#"{"value":[{"id":"mail-demo-1","subject":"Sample interview invitation","receivedDateTime":"2026-11-19T10:00:00Z","from":{"emailAddress":{"address":"sam@example.com"}}}]}"#,
    )
    .unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.path().to_str().unwrap(),
    );
    with_env(&mut home, "SYNTHETIC_MAIL_TOKEN", "synthetic-mail-value");
    let scan = || observe_current(&home, &["mail", "scan"], &Side::Native);
    let inbox = home.data.join("jobs/inbox.jsonl");
    for _ in 0..3 {
        let observed = scan();
        assert_eq!(observed.code, Some(0), "{observed:?}");
        assert!(observed.stdout.contains("interview=1"));
        assert!(!observed.stdout.contains("Sample interview invitation"));
        let rows = std::fs::read_to_string(&inbox).unwrap();
        assert!(!rows.contains("synthetic-mail-value"));
        let mut rows = rows.lines();
        let row: serde_json::Value = serde_json::from_str(rows.next().unwrap()).unwrap();
        assert_eq!(row["id"], "mail-demo-1");
        assert_eq!(row["sender_domain"], "example.com");
        assert!(rows.next().is_none(), "the same message was saved twice");
    }

    std::fs::remove_dir_all(home.data.join("jobs")).unwrap();
    std::fs::write(home.data.join("machine.yaml"), "role: corporate\n").unwrap();
    let corporate = scan();
    assert_eq!(corporate.code, Some(0), "{corporate:?}");
    assert!(corporate
        .stdout
        .contains("job-hunt mail is not processed here"));
    assert!(!corporate.stdout.contains("Sample interview invitation"));
    assert!(!home.data.join("jobs").exists());
}

/// A profile that is not a mapping: Python's `say` cannot read its terms
/// and stops, so the native handler refuses.
const ODD_PROFILE: (&str, &str) = ("profile.yaml", "- one\n- two\n");

/// Terms that match the words these commands print.
const SAY_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "careerbrew\ndraft\nclaims\nsession\nclaimed\nrename\nthanks\nevent stored\nhidden\nmessage\nmail\ncharacters\nsynth\nagent\nmerge\nreleased\n",
);

const ACK_THREAD: &str = r#"{"messages": [{"ts": "1700000000.000100", "text": "Could you rename the flag?", "mine": false}, {"ts": "1700000000.000200", "text": "thanks!", "mine": false}]}"#;
const DEPLOY_THREAD: &str = r#"{"messages": [{"ts": "1", "text": "Deploy started for the widget service.", "mine": false}, {"ts": "2", "text": "Rolling out to all regions now", "mine": false}]}"#;
const CHANGE_THREAD: &str = r#"[{"ts": 10, "text": "Here is the first version of the parser."}, {"ts": 11, "text": "I left two notes on the tests.", "author": "someone"}]"#;
const MINE_THREAD: &str = r#"{"messages": [{"text": "Can you look at the report?"}, {"text": "Looking now, will reply soon.", "mine": true}]}"#;
const UNICODE_THREAD: &str = "{\"messages\": [{\"ts\": \"1\", \"text\": \"Danke sch\u{f6}n\"}]}";
const FLOAT_THREAD: &str = r#"{"messages": [{"ts": 1.5, "text": "Shipped it."}]}"#;

const DRAFT_CHANGE: &str = "Could you rename it before we merge?\n";
const DRAFT_APPROVE: &str = "Looks good, thanks!\n";
const DRAFT_ACK: &str = "thanks\n";

fn fit_setup() -> Home {
    prepare_setup(&Setup {
        id: "draft-fit",
        cli: &[],
        files: &[
            ("in/ack.json", ACK_THREAD),
            ("in/deploy.json", DEPLOY_THREAD),
            ("in/change.json", CHANGE_THREAD),
            ("in/mine.json", MINE_THREAD),
            ("in/unicode.json", UNICODE_THREAD),
            ("in/float.json", FLOAT_THREAD),
            ("in/bad.json", "{\"messages\": [\n"),
            ("in/draft-change.txt", DRAFT_CHANGE),
            ("in/draft-approve.txt", DRAFT_APPROVE),
            ("in/draft-ack.txt", DRAFT_ACK),
            ("in/draft-crlf.txt", "Looks good\r\n"),
            ("in/channels.json", "{\"channels\": []}\n"),
            ("in/empty.json", "[]"),
            ("in/word.json", "\"messages\""),
        ],
    })
}

fn path(home: &Home, rel: &str) -> String {
    home.data.join(rel).display().to_string()
}

fn check(home: &Home, words: &[&str], must_serve: bool, label: &str) -> bool {
    assert_same(home, words, must_serve, label)
}

#[test]
fn draft_fit_matches_python() {
    strict(NOW);
    let home = fit_setup();
    let p = |rel: &str| path(&home, rel);
    let (ack, deploy, change, mine) = (
        p("in/ack.json"),
        p("in/deploy.json"),
        p("in/change.json"),
        p("in/mine.json"),
    );
    let (d_change, d_approve, d_ack) = (
        p("in/draft-change.txt"),
        p("in/draft-approve.txt"),
        p("in/draft-ack.txt"),
    );
    // "draft.fit": text and JSON forms over each kind of result.
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["draft", "fit", "--thread", &ack], "small ack: emoji"),
        (
            vec!["draft", "fit", "--thread", &ack, "--json"],
            "small ack json",
        ),
        (
            vec![
                "draft",
                "fit",
                "--thread",
                &ack,
                "--seen",
                "1700000000.0001",
            ],
            "stale since seen",
        ),
        (
            vec!["draft", "fit", "--thread", &deploy],
            "deploy started: ack",
        ),
        (
            vec!["draft", "fit", "--thread", &deploy, "--draft", &d_approve],
            "deploy started: keep the approving draft",
        ),
        (
            vec![
                "draft", "fit", "--thread", &deploy, "--draft", &d_change, "--json",
            ],
            "deploy started: a change draft is replaced",
        ),
        (
            vec![
                "draft",
                "fit",
                "--thread",
                &deploy,
                "--major",
                "the totals are wrong",
            ],
            "deploy started with a major issue: stop",
        ),
        (
            vec![
                "draft",
                "fit",
                "--thread",
                &deploy,
                "--major",
                "the totals are wrong",
                "--json",
            ],
            "stop json",
        ),
        (vec!["draft", "fit", "--thread", &change], "reply, no draft"),
        (
            vec!["draft", "fit", "--thread", &change, "--draft", &d_change],
            "reply, draft fits",
        ),
        (
            vec!["draft", "fit", "--thread", &change, "--draft", &d_ack],
            "draft is a small ack",
        ),
        (
            vec![
                "draft", "fit", "--thread", &change, "--draft", &d_change, "--seen", "10",
            ],
            "stale reply draft",
        ),
        (
            vec!["draft", "fit", "--thread", &change, "--draft", "", "--json"],
            "an empty --draft is no draft",
        ),
        (
            vec!["draft", "fit", "--thread", &mine],
            "mine is newest: none",
        ),
        (
            vec!["draft", "fit", "--thread", &mine, "--json"],
            "none json",
        ),
    ];
    for (words, label) in &cases {
        check(&home, words, true, label);
    }
    // A JSON file with no list of messages gets Python's error (#1995).
    for name in ["in/channels.json", "in/empty.json", "in/word.json"] {
        check(&home, &["draft", "fit", "--thread", &p(name)], true, name);
    }
}

/// `json.loads` refuses these files, so Python names the error (#1995).
#[test]
fn draft_fit_hands_over_broken_json() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "draft-fit-broken-json",
        cli: &[],
        files: &[
            ("in/break.json", "{\"ts\": 1, \"text\": \"hello\nworld\"}"),
            ("in/zero.json", "{\"ts\": 01}"),
        ],
    });
    for name in ["in/break.json", "in/zero.json"] {
        let thread = path(&home, name);
        let args = ["draft", "fit", "--thread", &thread];
        let seen = observe(&home, &args, &Side::Native);
        assert_eq!(seen.code, Some(64), "{name}: {seen:?}");
    }
}

#[test]
fn draft_fit_refuses_what_it_does_not_port() {
    strict(NOW);
    let home = fit_setup();
    let p = |rel: &str| path(&home, rel);
    let (ack, unicode, float, bad, missing, crlf) = (
        p("in/ack.json"),
        p("in/unicode.json"),
        p("in/float.json"),
        p("in/bad.json"),
        p("in/missing.json"),
        p("in/draft-crlf.txt"),
    );
    let refused: Vec<(Vec<&str>, &str)> = vec![
        (vec!["draft", "fit", "--thread", &unicode], "non-ASCII text"),
        (vec!["draft", "fit", "--thread", &float], "a float ts"),
        (vec!["draft", "fit", "--thread", &bad], "invalid JSON"),
        (
            vec!["draft", "fit", "--thread", &missing],
            "a missing thread",
        ),
        (
            vec!["draft", "fit", "--thread", "~/thread.json"],
            "a ~ path",
        ),
        (
            vec!["draft", "fit", "--thread", &ack, "--draft", &crlf],
            "a CRLF draft",
        ),
        (
            vec!["draft", "fit", "--thread", &ack, "--seen", "soon"],
            "a ts that is not a number",
        ),
        (
            vec!["draft", "fit", "--thread", &ack, "--major", ""],
            "an empty major (Python's error)",
        ),
    ];
    for (words, label) in &refused {
        check(
            &home,
            words,
            matches!(*label, "non-ASCII text" | "a CRLF draft"),
            label,
        );
    }
    let redacted = prepare_setup(&Setup {
        id: "draft-fit-redaction",
        cli: &[],
        files: &[ODD_PROFILE, ("in/ack.json", ACK_THREAD)],
    });
    let ack = path(&redacted, "in/ack.json");
    assert!(
        !check(
            &redacted,
            &["draft", "fit", "--thread", &ack],
            false,
            "redaction input"
        ),
        "redaction input: served"
    );
}

const SENT: &str = "Thanks for the review.\nI fixed the parser.\n";

fn check_setup() -> Home {
    prepare_setup(&Setup {
        id: "draft-check",
        cli: &[],
        files: &[
            ("in/sent.txt", SENT),
            ("in/same.txt", SENT),
            (
                "in/spaces.txt",
                "Thanks for the review.   \r\nI fixed the parser.\r\n\r\n",
            ),
            (
                "in/other.txt",
                "Thanks for the review.\nI fixed the tests.\nMore soon.\n",
            ),
            ("in/short.txt", "Thanks for the review.\n"),
            (
                "in/sep.txt",
                "Thanks for the review.\u{1f}\nI fixed the parser.\n",
            ),
            ("in/dir/inside.txt", "x\n"),
        ],
    })
}

#[test]
fn draft_check_matches_python() {
    strict(NOW);
    let home = check_setup();
    let p = |rel: &str| path(&home, rel);
    let (sent, same, spaces, other, short, missing) = (
        p("in/sent.txt"),
        p("in/same.txt"),
        p("in/spaces.txt"),
        p("in/other.txt"),
        p("in/short.txt"),
        p("in/missing.txt"),
    );
    // "draft.check": matches, mismatches (exit 1) and a missing file (exit 2).
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["draft", "check", "--sent", &sent, "--read-back", &same],
            "identical",
        ),
        (
            vec!["draft", "check", "--sent", &sent, "--read-back", &spaces],
            "trailing spaces and CRLF",
        ),
        (
            vec!["draft", "check", "--read-back", &other, "--sent", &sent],
            "a differing line",
        ),
        (
            vec!["draft", "check", "--sent", &sent, "--read-back", &short],
            "a shorter read-back",
        ),
        (
            vec!["draft", "check", "--sent", &missing, "--read-back", &same],
            "a missing sent file",
        ),
        (
            vec!["draft", "check", "--sent", &sent, "--read-back", &missing],
            "a missing read-back",
        ),
    ];
    for (words, label) in &cases {
        check(&home, words, true, label);
    }
}

#[test]
fn draft_check_refuses_what_it_does_not_port() {
    strict(NOW);
    let home = check_setup();
    let p = |rel: &str| path(&home, rel);
    let (sent, sep, dir) = (p("in/sent.txt"), p("in/sep.txt"), p("in/dir"));
    let refused: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["draft", "check", "--sent", &sent, "--read-back", &dir],
            "a directory",
        ),
        (
            vec!["draft", "check", "--sent", &sep, "--read-back", &sent],
            "a separator Python strips",
        ),
        (
            vec![
                "draft",
                "check",
                "--sent",
                "~/sent.txt",
                "--read-back",
                &sent,
            ],
            "a ~ path",
        ),
        (
            vec!["draft", "check", "--sent", &sent],
            "a missing required flag",
        ),
    ];
    for (words, label) in &refused {
        check(&home, words, false, label);
    }
}

/// Negative control: the comparison sees a planted difference, so a wrong
/// native answer could not pass as equal.
#[test]
fn the_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = check_setup();
    let p = |rel: &str| path(&home, rel);
    let (sent, same, other) = (p("in/sent.txt"), p("in/same.txt"), p("in/other.txt"));
    let matched = observe(
        &home,
        &["draft", "check", "--sent", &sent, "--read-back", &same],
        &Side::Native,
    );
    let differed = oracle::control(
        &home,
        &["draft", "check", "--sent", &sent, "--read-back", &other],
    );
    assert_ne!(matched, differed);
    assert_eq!(matched.code, Some(0));
    assert_eq!(differed.code, Some(1));
    let fit = fit_setup();
    let ack = path(&fit, "in/ack.json");
    let deploy = path(&fit, "in/deploy.json");
    let a = observe(&fit, &["draft", "fit", "--thread", &ack], &Side::Native);
    let b = oracle::control(&fit, &["draft", "fit", "--thread", &deploy]);
    assert_ne!(a.stdout, b.stdout);
    assert!(a.stdout.starts_with("draft: emoji"));
    assert!(b.stdout.starts_with("draft: ack"));
}

// ---------- work agent event, work claim take / release ----------

/// A sealed home (personal role) with three live sessions: `sess-1` on
/// `synth` holds a claim on `file:notes.md`, `sess-2` is on the quiet
/// project `calm`, and `sess-3` is on `other`. All names are synthetic.
/// Three projects with one open session each (one project is quiet), one
/// claim and one agent event.
const WORK_CLI: &[&[&str]] = &[
    &["machine", "set", "personal"],
    &["config", "set", "timezone", "America/New_York"],
    &["work", "project", "add", "synth"],
    &["work", "project", "add", "calm"],
    &["work", "project", "add", "other"],
    &["work", "session", "open", "synth", "--id", "sess-1"],
    &["work", "session", "open", "calm", "--id", "sess-2"],
    &["work", "session", "open", "other", "--id", "sess-3"],
    &[
        "work",
        "project",
        "set",
        "calm",
        "--quiet-until",
        "2026-12-01",
    ],
    &[
        "work",
        "claim",
        "take",
        "file:notes.md",
        "--session",
        "sess-1",
    ],
    &["work", "agent", "event", "bot", "started the review"],
];

fn work_setup() -> Home {
    prepare_setup(&Setup {
        id: "work-claims",
        cli: WORK_CLI,
        files: &[],
    })
}

/// Plain stored files: a stale open session with an expired and a live
/// claim, an old ended session the next write prunes, and agent rows old
/// and new.
const OLD_SESSIONS: &str = r#"{"claims": [{"at": "2026-11-19T09:00:00-05:00", "resource": "browser:old", "session": "sess-9", "until": "2026-11-20T08:00:00+00:00"}, {"at": "2026-11-19T09:00:00-05:00", "resource": "browser:kept", "session": "sess-9", "until": "2026-11-20T23:00:00+00:00"}], "sessions": [{"day": "2026-11-19", "ended": "", "id": "sess-9", "project": "synth", "started": "2026-11-19T09:00:00-05:00"}, {"day": "2026-11-01", "ended": "2026-11-01T10:00:00-05:00", "id": "sess-8", "project": "synth", "started": "2026-11-01T09:00:00-05:00"}]}"#;
const OLD_AGENTS: &str = "{\"agent\": \"bot\", \"at\": \"2026-11-01T00:00:00+00:00\", \"project\": \"\", \"run\": \"bot\", \"status\": \"done\", \"title\": \"old\", \"url\": \"\"}\n\n{\"agent\": \"bot\", \"at\": \"2026-11-19T12:00:00+00:00\", \"project\": \"synth\", \"run\": \"r-1\", \"status\": \"running\", \"title\": \"recent\", \"url\": \"\"}\n";

fn old_setup() -> Home {
    prepare_setup(&Setup {
        id: "work-old-records",
        cli: &[&["config", "set", "timezone", "America/New_York"]],
        files: &[
            ("work/sessions.json", OLD_SESSIONS),
            ("work/projects.yaml", "projects:\n  synth: {}\n"),
            ("work/agents/events.jsonl", OLD_AGENTS),
        ],
    })
}

#[test]
fn work_claims_match_python() {
    strict(NOW);
    let home = work_setup();
    // "work.claim.take": taken, by project, renewed, a PR, and its errors.
    let take: Vec<(Vec<&str>, &str)> = vec![
        (
            vec![
                "work",
                "claim",
                "take",
                "browser:sso",
                "--session",
                "sess-1",
            ],
            "take a free resource",
        ),
        (
            vec![
                "work",
                "claim",
                "take",
                "browser:sso",
                "--session",
                "synth",
                "--minutes",
                "45",
            ],
            "take by project name",
        ),
        (
            vec![
                "work",
                "claim",
                "take",
                "file:notes.md",
                "--session",
                "sess-1",
            ],
            "renew its own claim",
        ),
        (
            vec![
                "work",
                "claim",
                "take",
                " browser:sso ",
                "--session",
                "sess-1",
            ],
            "a padded resource is stripped",
        ),
        (
            vec![
                "work",
                "claim",
                "take",
                "pr:Org/Repo#12",
                "--session",
                "sess-3",
            ],
            "a PR claim is lowercased",
        ),
        (
            vec![
                "work",
                "claim",
                "take",
                "browser:sso",
                "--session",
                "sess-1",
                "--minutes",
                "0",
            ],
            "zero minutes",
        ),
        (
            vec![
                "work",
                "claim",
                "take",
                "browser:sso",
                "--session",
                "sess-1",
                "--minutes",
                "481",
            ],
            "too many minutes",
        ),
        (
            vec!["work", "claim", "take", "browser:sso", "--session", "calm"],
            "a quiet project",
        ),
    ];
    // "work.claim.release": released, nothing held, a padded id.
    let release: Vec<(Vec<&str>, &str)> = vec![
        (
            vec![
                "work",
                "claim",
                "release",
                "file:notes.md",
                "--session",
                "sess-1",
            ],
            "release a held claim",
        ),
        (
            vec![
                "work",
                "claim",
                "release",
                "browser:sso",
                "--session",
                "sess-1",
            ],
            "release what it does not hold",
        ),
        (
            vec![
                "work",
                "claim",
                "release",
                "file:notes.md",
                "--session",
                "sess-3",
            ],
            "another session's claim stays",
        ),
        (
            vec![
                "work",
                "claim",
                "release",
                "file:notes.md",
                "--session",
                "sess-1 ",
            ],
            "a padded session id",
        ),
    ];
    for (words, label) in take.iter().chain(&release) {
        check(&home, words, true, label);
    }
    let old = old_setup();
    for (words, label) in [
        (
            vec![
                "work",
                "claim",
                "take",
                "browser:sso",
                "--session",
                "sess-9",
            ],
            "a stale session",
        ),
        (
            vec![
                "work",
                "claim",
                "release",
                "browser:kept",
                "--session",
                "sess-9",
            ],
            "release prunes old records and writes",
        ),
        (
            vec![
                "work",
                "claim",
                "release",
                "browser:none",
                "--session",
                "sess-9",
            ],
            "release nothing still prunes",
        ),
    ] {
        check(&old, &words, true, label);
    }
}

#[test]
fn work_agent_event_matches_python() {
    strict(NOW);
    let home = work_setup();
    let long_title = "a".repeat(201);
    let long_project = "p".repeat(81);
    // "work.agent.event": each status, a session's run, and each error.
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["work", "agent", "event", "bot", "did a thing"],
            "running",
        ),
        (
            vec![
                "work",
                "agent",
                "event",
                "bot",
                "  did   a  thing ",
                "--status",
                "done",
                "--project",
                " synth  core ",
                "--url",
                "https://example.com/x",
                "--run",
                "r-1",
            ],
            "done with every field",
        ),
        (
            vec!["work", "agent", "event", "bot", "x", "--status", "failed"],
            "failed",
        ),
        (
            vec!["work", "agent", "event", "bot", "x", "--session", "sess-1"],
            "a session sets run and project",
        ),
        (
            vec![
                "work",
                "agent",
                "event",
                "bot",
                "x",
                "--session",
                "sess-1",
                "--run",
                "sess-1",
            ],
            "the same run is allowed",
        ),
        (
            vec![
                "work",
                "agent",
                "event",
                "bot",
                "x",
                "--session",
                "sess-1",
                "--run",
                "other",
            ],
            "a conflicting run",
        ),
        (
            vec!["work", "agent", "event", "bot", "x", "--session", "calm"],
            "a quiet session",
        ),
        (
            vec!["work", "agent", "event", "bot", "   "],
            "an empty title",
        ),
        (
            vec!["work", "agent", "event", "bot", &long_title],
            "a long title",
        ),
        (
            vec![
                "work",
                "agent",
                "event",
                "bot",
                "x",
                "--project",
                &long_project,
            ],
            "a long project",
        ),
        (
            vec![
                "work",
                "agent",
                "event",
                "bot",
                "x",
                "--url",
                "ftp://example.com/a",
            ],
            "not http",
        ),
        (
            vec!["work", "agent", "event", "bot", "x", "--url", "https://"],
            "no host",
        ),
        (
            vec![
                "work",
                "agent",
                "event",
                "bot",
                "x",
                "--url",
                "example.com/a",
            ],
            "no scheme",
        ),
    ];
    for (words, label) in &cases {
        check(&home, words, true, label);
    }
    let old = old_setup();
    check(
        &old,
        &["work", "agent", "event", "bot", "next step", "--run", "r-1"],
        true,
        "old rows are dropped at the write",
    );
    check(
        &old,
        &["work", "agent", "event", "bot", "x", "--session", "sess-9"],
        true,
        "a stale session",
    );
}

#[test]
fn work_commands_refuse_what_they_do_not_port() {
    strict(NOW);
    let home = work_setup();
    let refused: Vec<(Vec<&str>, &str)> = vec![
        (
            vec![
                "work",
                "claim",
                "take",
                "file:notes.md",
                "--session",
                "sess-3",
            ],
            "work.claim.take: held by another session",
        ),
        (
            vec![
                "work",
                "claim",
                "release",
                "browser:sso",
                "--session",
                "bad id!",
            ],
            "work.claim.release: a bad session id",
        ),
        (
            vec!["work", "agent", "event", "bad name!", "x"],
            "work.agent.event: a bad agent name",
        ),
        (
            vec!["work", "agent", "event", "bot", "caf\u{e9}"],
            "work.agent.event: a non-ASCII title",
        ),
        (
            vec![
                "work",
                "agent",
                "event",
                "bot",
                "x",
                "--url",
                "http://[::1]/",
            ],
            "work.agent.event: a bracketed host",
        ),
    ];
    for (words, label) in &refused {
        check(
            &home,
            words,
            matches!(
                *label,
                "work.claim.take: held by another session"
                    | "work.agent.event: a non-ASCII title"
                    | "work.agent.event: a bad agent name"
            ),
            label,
        );
    }
    let unknown = vec![
        "work",
        "claim",
        "take",
        "browser:sso",
        "--session",
        "nobody",
    ];
    // Intentional difference (#3053): the refusal names the live sessions.
    oracle::same_naming_live(
        &home,
        &unknown,
        "work.claim.take: an unknown session",
        "sess-1, sess-2, sess-3",
    );
    // A store holding a float or a duplicate key refuses.
    let odd = prepare_setup(&Setup {
        id: "work-odd-records",
        cli: &[&["config", "set", "timezone", "America/New_York"]],
        files: &[
            (
                "work/sessions.json",
                r#"{"claims": [], "sessions": [], "sessions": [], "x": 1.5}"#,
            ),
            (
                "work/agents/events.jsonl",
                "{\"at\": \"2026-11-19T12:00:00+00:00\", \"n\": 0.1}\n",
            ),
        ],
    });
    for (words, label) in [
        (
            vec![
                "work",
                "claim",
                "release",
                "browser:sso",
                "--session",
                "sess-1",
            ],
            "work.claim.release: an odd store",
        ),
        (
            vec!["work", "agent", "event", "bot", "x"],
            "work.agent.event: a float in the log",
        ),
    ] {
        check(&odd, &words, false, label);
    }
    let redacted = prepare_setup(&Setup {
        id: "work-redaction",
        cli: &[],
        files: &[ODD_PROFILE],
    });
    assert!(
        !check(
            &redacted,
            &["work", "agent", "event", "bot", "x"],
            false,
            "work.agent.event: redact inputs present",
        ),
        "redaction: served"
    );
}

/// Negative control: a taken and a renewed claim differ in stdout, events
/// and the stored claim, so a wrong native answer could not pass as equal.
#[test]
fn work_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = work_setup();
    let taken = observe(
        &home,
        &[
            "work",
            "claim",
            "take",
            "browser:sso",
            "--session",
            "sess-1",
        ],
        &Side::Native,
    );
    let renewed = oracle::control(
        &home,
        &[
            "work",
            "claim",
            "take",
            "file:notes.md",
            "--session",
            "sess-1",
        ],
    );
    assert_ne!(taken, renewed);
    assert!(taken.stdout.starts_with("claimed browser:sso"));
    assert!(renewed.stdout.starts_with("renewed file:notes.md"));
    assert_eq!(taken.code, Some(0));
}

/// Two plain ids and one outside ASCII, on a project outside ASCII, with a
/// made-up private term.
const FOREIGN_SESSIONS: &str = r#"{"claims": [{"at": "2026-11-20T08:00:00+00:00", "resource": "slack-draft:C999/1", "session": "sess-1", "until": "2026-11-20T23:00:00+00:00"}, {"at": "2026-11-20T08:00:00+00:00", "resource": "file:held.md", "session": "séance-1", "until": "2026-11-20T23:00:00+00:00"}], "sessions": [{"day": "2026-11-20", "ended": "", "id": "sess-1", "project": "synth", "started": "2026-11-20T08:00:00+00:00"}, {"day": "2026-11-20", "ended": "", "id": "séance-1", "project": "synth", "started": "2026-11-20T08:00:00+00:00"}, {"day": "2026-11-20", "ended": "", "id": "sess-4", "project": "café", "started": "2026-11-20T08:00:00+00:00"}]}"#;

#[test]
fn names_outside_ascii_match_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "work-foreign-names",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("in/draft.txt", "Thanks, merged it.\n"),
            ("work/sessions.json", FOREIGN_SESSIONS),
            ("work/projects.yaml", "projects:\n  synth: {}\n  café: {}\n"),
            ("sensitive-terms.txt", "zebrafinch\n"),
        ],
    });
    let draft = path(&home, "in/draft.txt");
    let long = "é".repeat(70);
    let term = "é zebrafinch";
    let claim = |resource, session| vec!["work", "claim", "take", resource, "--session", session];
    let event = |agent, rest: &[_]| {
        let mut words = vec!["work", "agent", "event", agent, "x"];
        words.extend_from_slice(rest);
        words
    };
    let replace = |target, rest: &[_]| {
        let mut words = vec!["draft", "replace", target, "--file", &draft];
        words.extend_from_slice(rest);
        words
    };
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (claim("file:café.md", "sess-1"), "claim: a resource"),
        (claim("file:a.md", "séance-1"), "claim: a session"),
        (claim("file:held.md", "sess-1"), "claim: an owner"),
        (claim("file:a.md", "sess-4"), "claim: a project"),
        (claim("file:a.md", "nöpe"), "claim: no such session"),
        (claim("file:a.md", &long), "claim: a long unknown session"),
        (claim("file:a.md", term), "claim: a private term"),
        (event("bót", &[]), "event: an agent"),
        (event(&long, &[]), "event: a long agent"),
        (event(term, &[]), "event: a private term"),
        (event("bot", &["--run", "rún"]), "event: a run"),
        (
            event("bót", &["--session", "sess-1"]),
            "event: in a session",
        ),
        (event("bót", &["--session", "nöpe"]), "event: no session"),
        (event("bot", &["--session", "séance-1"]), "event: a session"),
        (event("bot", &["--session", "café"]), "event: by project"),
        (
            event("bot", &["--session", "café", "--run", "r-2"]),
            "event: a project and a run",
        ),
        (vec!["draft", "show", "chat:é"], "draft.show: a target"),
        (vec!["draft", "show", " é'x "], "draft.show: quoted"),
        (vec!["draft", "show", &long], "draft.show: long"),
        (vec!["draft", "show", term], "draft.show: a private term"),
        (replace("é/1", &[]), "draft.replace: a target"),
        (
            replace("C555/1", &["--session", "séance-1"]),
            "draft.replace: a session",
        ),
        (
            replace("C999/1", &["--session", "séance-1"]),
            "draft.replace: claimed by another",
        ),
        (
            replace("C555/1", &["--session", "nöpe"]),
            "draft.replace: no such session",
        ),
    ];
    for (words, label) in cases {
        // Intentional difference (#3053): a claim names the live sessions.
        if matches!(
            label,
            "claim: no such session" | "claim: a long unknown session" | "claim: a private term"
        ) {
            oracle::same_naming_live(&home, &words, label, "sess-1, sess-4");
        } else {
            check(&home, &words, true, label);
        }
    }
    // Every Unicode space around a name goes, and the event is stored.
    let spaced = [
        (event("\u{a0}bot\u{3000}", &[]), "event: a spaced agent"),
        (
            event("bot", &["--run", "\u{3000}r-1\u{a0}"]),
            "event: a spaced run",
        ),
    ];
    for (words, label) in spaced {
        check(&home, &words, true, label);
    }
    // One difference from Python (docs/rust-migration.md): the term is hidden
    // before the cut, so the shown part is always 60 characters. "quokka" is
    // shorter than "[REDACTED]".
    std::fs::write(home.data.join("sensitive-terms.txt"), "quokka\n").unwrap();
    let cut = format!("é quokka{}", "a".repeat(70));
    let mut cmd = std::process::Command::new(common::BIN);
    base(&mut cmd, &home);
    let out = cmd.args(event(&cut, &[])).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let shown = format!("é [REDACTED]{}", "a".repeat(48));
    let printed = [out.stdout, out.stderr].concat();
    let printed = String::from_utf8_lossy(&printed);
    assert!(
        printed.contains(&format!("bad agent name '{shown}':")),
        "{printed}"
    );
}

const QUOTED_LOG: &str = concat!(
    "{\"agent\": \"a\", \"at\": \"2026-11-20T08:00:00+00:00\", \"project\": \"\", \"run\": \"a\", \"status\": \"running\", \"title\": \"t\", \"url\": \"\"}\n",
    "{\"agent\": \"b\", \"at\": \"2026-11-18T10:00:00+00:00\", \"project\": \"\", \"run\": \"b\", \"status\": \"running\", \"title\": \"t\", \"url\": \"\"}\n",
    "{\"agent\": \"c\", \"at\": \"2026-11-10T10:00:00+00:00\", \"project\": \"\", \"run\": \"c\", \"status\": \"running\", \"title\": \"t\", \"url\": \"\"}\n",
);

/// `GET /api/agents` with both agent settings written as quoted numbers. The
/// case is here because Linux records this suite.
#[test]
fn quoted_agent_settings_answer_in_the_web_view() {
    use careerbrew_web::http::Request;
    use careerbrew_web::server::{Outcome, State};
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "agents-quoted",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nagent_quiet_minutes: '30'\nagent_keep_days: ' 3 '\n",
            ),
            ("work/agents/events.jsonl", QUOTED_LOG),
        ],
    });
    let start = oracle::start(&home, &["GET", "/api/agents"]);
    let python = oracle::answer("agents-quoted/agents", start, || {
        let code =
            "from careerbrew import server; print(server._encode(server.agents_view()).decode())";
        let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, &home);
        let out = cmd.args(["-c", code]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::json!(String::from_utf8(out.stdout).unwrap().trim_end())
    });
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&home.data),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
    std::env::set_var("CAREERBREW_NOW", NOW);
    let ctx = careerbrew_vault::transfer::Context::from_env().unwrap();
    let token = "synthetic-token-synthetic-token";
    let state = State::new(ctx, 8765, Some(token.to_owned()), home.home.join("dist"));
    let request = Request {
        method: "GET".to_owned(),
        target: "/api/agents".to_owned(),
        headers: vec![
            ("Host".to_owned(), "127.0.0.1:8765".to_owned()),
            ("X-Careerbrew-Token".to_owned(), token.to_owned()),
        ],
        http09: false,
    };
    let Outcome::Answer(response) = state.handle(&request, b"") else {
        panic!("/api/agents was forwarded");
    };
    assert_eq!(response.status, 200);
    let native = String::from_utf8(response.body).unwrap();
    assert_eq!(native, python.as_str().unwrap());
}

// ---------- wave 4: claim list, agent show, draft show, draft replace ----------

#[test]
fn work_claim_list_and_agent_show_match_python() {
    strict(NOW);
    let sealed = work_setup();
    let old = old_setup();
    let empty = prepare_setup(&Setup {
        id: "work-empty",
        cli: &[],
        files: &[],
    });
    // "work.claim.list": text and JSON, live and pruned claims, none held.
    // "work.agent.show": text and JSON, running, quiet and done runs, none.
    for home in [&sealed, &old, &empty] {
        for (words, label) in [
            (vec!["work", "claim", "list"], "work.claim.list: text"),
            (
                vec!["work", "claim", "list", "--json"],
                "work.claim.list: json",
            ),
            (vec!["work", "agent", "show"], "work.agent.show: text"),
            (
                vec!["work", "agent", "show", "--json"],
                "work.agent.show: json",
            ),
        ] {
            check(home, &words, true, label);
        }
    }
}

const TARGET: &str = "C123/1700000000.000100";
const HELD_SESSIONS: &str = r#"{"claims": [{"at": "2026-11-20T08:00:00+00:00", "resource": "slack-draft:C999/1", "session": "sess-7", "until": "2026-11-21T23:00:00+00:00"}], "sessions": [{"day": "2026-11-20", "ended": "", "id": "sess-7", "project": "synth", "started": "2026-11-20T08:00:00+00:00"}]}"#;

fn draft_setup() -> Home {
    prepare_setup(&Setup {
        id: "draft-replace",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("in/draft.txt", "Thanks, merged it.\nI will follow up.\n"),
            ("in/empty.txt", "  \n"),
            (
                "drafts/c283d17aeab8d626409a5aa3.txt",
                "Saved reply for the synthetic chat.\n",
            ),
            ("drafts/5a732c310e01ae516185c138.txt", "An older draft.\n"),
            ("work/sessions.json", HELD_SESSIONS),
        ],
    })
}

#[test]
fn draft_show_and_replace_match_python() {
    strict(NOW);
    let home = draft_setup();
    let draft = path(&home, "in/draft.txt");
    let empty = path(&home, "in/empty.txt");
    let missing = path(&home, "in/missing.txt");
    // "draft.show": a saved draft, an overwritten one, none saved, a bad target.
    // "draft.replace": replaced, new, JSON, an empty draft, a missing file,
    // a bad target and a target another session claimed.
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["draft", "show", "chat:a1"], "draft.show: saved"),
        (vec!["draft", "show", TARGET], "draft.show: second saved"),
        (vec!["draft", "show", "chat:none"], "draft.show: none saved"),
        (vec!["draft", "show", " chat:a1 "], "draft.show: padded"),
        (vec!["draft", "show", "a b"], "draft.show: bad target"),
        (
            vec!["draft", "replace", TARGET, "--file", &draft],
            "draft.replace: replace a saved draft",
        ),
        (
            vec!["draft", "replace", "C555/1", "--file", &draft, "--json"],
            "draft.replace: a new draft as json",
        ),
        (
            vec!["draft", "replace", TARGET, "--file", &empty],
            "draft.replace: an empty draft",
        ),
        (
            vec!["draft", "replace", TARGET, "--file", &missing],
            "draft.replace: a missing file",
        ),
        (
            vec!["draft", "replace", "a b", "--file", &draft],
            "draft.replace: a bad target",
        ),
        (
            vec!["draft", "replace", "C999/1", "--file", &draft],
            "draft.replace: claimed by another session",
        ),
    ];
    for (words, label) in cases {
        check(&home, &words, true, label);
    }
}

#[test]
fn wave4_commands_refuse_what_they_do_not_port() {
    strict(NOW);
    let home = draft_setup();
    let draft = path(&home, "in/draft.txt");
    let refused: Vec<(Vec<&str>, &str)> = vec![
        (
            vec![
                "draft",
                "replace",
                TARGET,
                "--file",
                &draft,
                "--session",
                "sess-7",
            ],
            "draft.replace: a session claims first",
        ),
        (
            vec!["draft", "replace", "it's", "--file", &draft],
            "draft.replace: a quote in the target",
        ),
        (
            vec!["draft", "show", "it's"],
            "draft.show: a quote in the target",
        ),
    ];
    for (words, label) in refused {
        check(
            &home,
            &words,
            label == "draft.replace: a session claims first",
            label,
        );
    }
    let sealed = prepare_setup(&Setup {
        id: "draft-sealed",
        cli: &[],
        files: &[("in/draft.txt", "Thanks.\n")],
    });
    let sealed_draft = path(&sealed, "in/draft.txt");
    check(
        &sealed,
        &["draft", "replace", TARGET, "--file", &sealed_draft],
        true,
        "draft.replace encrypted",
    );
    let redacted = prepare_setup(&Setup {
        id: "wave4-redaction",
        cli: &[],
        files: &[(".plaintext", ""), ODD_PROFILE],
    });
    for (words, label) in [
        (
            vec!["work", "claim", "list"],
            "work.claim.list: redact inputs",
        ),
        (
            vec!["work", "agent", "show"],
            "work.agent.show: redact inputs",
        ),
        (
            vec!["draft", "show", "chat:a1"],
            "draft.show: redact inputs",
        ),
    ] {
        check(&redacted, &words, false, label);
    }
    let bad = prepare_setup(&Setup {
        id: "wave4-bad-records",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/sessions.json", "{\"claims\": [\n"),
            ("work/agents/events.jsonl", "{\"agent\": 1}\n"),
        ],
    });
    for (words, label) in [
        (
            vec!["work", "claim", "list"],
            "work.claim.list: unreadable sessions",
        ),
        (
            vec!["work", "agent", "show"],
            "work.agent.show: an odd agent row",
        ),
    ] {
        check(&bad, &words, false, label);
    }
}

/// Negative control: two saved drafts of different length differ in
/// stdout, so a wrong native answer could not pass as equal.
#[test]
fn draft_show_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = draft_setup();
    let one = observe(&home, &["draft", "show", "chat:a1"], &Side::Native);
    let two = oracle::control(&home, &["draft", "show", TARGET]);
    assert_ne!(one, two);
    assert_eq!(one.code, Some(0));
    assert!(one.stdout.starts_with("draft chat:a1:"));
}

// ---------- wave 10: research page, mail scan ----------

/// The wave 10 commands these cases cover, by route key (parity.rs looks for each one).
#[allow(dead_code)]
const WAVE10_COMMANDS: [&str; 2] = ["research.page", "mail.scan"];

fn hunt_home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

#[test]
fn wave10_hunt_commands_match_python() {
    strict(NOW);
    let empty = hunt_home("hunt-empty", &[(".plaintext", "")]);
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["mail", "scan"], "mail.scan: no account"),
        (
            vec!["mail", "scan", "--days", "3"],
            "mail.scan: no account, three days",
        ),
        (
            vec!["research", "page", "http://example.com/page"],
            "research.page: a plain http URL",
        ),
        (
            vec!["research", "page", "ftp-example"],
            "research.page: not a URL",
        ),
    ];
    for (words, label) in &cases {
        check(&empty, words, true, label);
    }
    // An empty account list writes nothing.
    let listed = hunt_home(
        "hunt-listed",
        &[(".plaintext", ""), ("mail.yaml", "accounts: []\n")],
    );
    check(
        &listed,
        &["mail", "scan"],
        true,
        "mail.scan: no accounts listed",
    );
    // An encrypted data root: the scan writes nothing, so it is served.
    let sealed = hunt_home("hunt-sealed", &[]);
    check(&sealed, &["mail", "scan"], true, "mail.scan: sealed");
    // A corporate machine: no job-hunt mail.
    let corp = hunt_home(
        "hunt-corporate",
        &[(".plaintext", ""), ("machine.yaml", "role: corporate\n")],
    );
    check(&corp, &["mail", "scan"], true, "mail.scan: corporate");
}

#[test]
fn wave10_hunt_commands_refuse_what_they_do_not_port() {
    strict(NOW);
    // A mail account (an unknown kind: Python reads no network) goes to Python.
    let account = hunt_home(
        "hunt-account",
        &[
            (".plaintext", ""),
            ("mail.yaml", "accounts:\n- kind: none\n  name: box\n"),
        ],
    );
    check(&account, &["mail", "scan"], false, "mail.scan: an account");
}

/// Writes a data file into the home and the snapshot each run restores.
fn add_data(home: &Home, rel: &str, text: &str) {
    let snap = home.home.parent().unwrap().with_file_name("snap");
    for root in [home.data.clone(), snap.join("data")] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// Intentional difference from Python (#3206): no readable text means no replacement.
#[test]
fn research_page_keeps_the_last_readable_text() {
    strict(NOW);
    let mut home = hunt_home("hunt-page-empty", &[(".plaintext", "")]);
    let fixtures = home._dir.path().join("page-http");
    let page = fixtures.join("example.com/careers_loop.html");
    std::fs::create_dir_all(page.parent().unwrap()).unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let url = "https://example.com/careers/loop";
    let run = || {
        native_command(&home, &["research", "page", url])
            .output()
            .unwrap()
    };
    let saved = home.data.join(format!(
        "research/pages/{}.json",
        &careerbrew_day::sha256_hex(url)[..24]
    ));
    std::fs::write(&page, "Hiring").unwrap();
    assert!(run().status.success());
    let good = std::fs::read_to_string(&saved).unwrap();
    assert!(good.contains("Hiring"));
    for empty in ["", "<html><p>  </p></html>"] {
        std::fs::write(&page, empty).unwrap();
        let out = run();
        assert_eq!(out.status.code(), Some(2));
        assert!(String::from_utf8(out.stderr)
            .unwrap()
            .contains("research page returned no readable text"));
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), good);
    }
}

/// A recorded page: the first fetch, the same page again, then a changed one.
#[test]
fn research_page_reads_a_recorded_page() {
    strict(NOW);
    let mut home = hunt_home("hunt-page", &[(".plaintext", "")]);
    // Under the home's folder, so a recorded case names the same path each run.
    let fixtures = home._dir.path().join("page-http");
    let folder = fixtures.join("example.com");
    std::fs::create_dir_all(&folder).unwrap();
    let page = folder.join("careers_loop.html");
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let words = ["research", "page", "https://example.com/careers/loop"];
    let url = "https://example.com/careers/loop";
    let saved = format!(
        "research/pages/{}.json",
        &careerbrew_day::sha256_hex(url)[..24]
    );
    for (body, label) in [
        (
            "<html><body><h1>Loop &amp; rounds</h1>\n\t<p>Caf&eacute;&nbsp;4 &#x2014; &lt;b&gt;two&lt;/b&gt; &copy 2026</p></body></html>",
            "research.page: first fetch",
        ),
        ("<p>Another loop &notareference; &#150;</p>", "research.page: changed"),
    ] {
        std::fs::write(&page, body).unwrap();
        check(&home, &words, true, label);
        add_data(&home, &saved, "{\"sha256\": \"0\"}");
    }
    let missing = observe(
        &home,
        &["research", "page", "https://example.com/gone"],
        &Side::Native,
    );
    assert_eq!(missing.code, Some(2), "research.page: no answer");
    assert!(missing.stdout.is_empty() && missing.events.is_empty());
}

#[test]
fn wave10_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = hunt_home("hunt-plant", &[(".plaintext", "")]);
    let one = observe(&home, &["mail", "scan", "--days", "3"], &Side::Native);
    let two = oracle::control(&home, &["mail", "scan"]);
    assert_ne!(one, two);
    assert_eq!(one.code, Some(0));
    assert!(one.stdout.starts_with("mail: 0 message(s)"));
}

/// #809: an intentional difference from Python, which counted the configured
/// accounts and printed an empty inbox when both reads failed.
#[test]
fn a_mail_scan_says_how_many_accounts_it_read() {
    strict(NOW);
    const ACCOUNTS: &str = "accounts:\n- {name: one, kind: graph, token: 'env:SYNTHETIC_ONE'}\n- {name: two, kind: graph, token: 'env:SYNTHETIC_TWO'}\n";
    let mut home = hunt_home(
        "mail-read-none",
        &[(".plaintext", ""), ("mail.yaml", ACCOUNTS)],
    );
    let fixtures = tempfile::tempdir().unwrap();
    let graph = fixtures.path().join("graph.microsoft.com");
    std::fs::create_dir(&graph).unwrap();
    std::fs::write(
        graph.join("v1.0_me_mailFolders_inbox_messages.json"),
        r#"{"value":[]}"#,
    )
    .unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.path().to_str().unwrap(),
    );
    let scan = |home: &Home| observe_current(home, &["mail", "scan"], &Side::Native);

    // No token is set: neither account is read.
    let none = scan(&home);
    assert_eq!(none.code, Some(0), "{none:?}");
    assert!(
        none.stdout
            .starts_with("mail scan FAILED: no account was read"),
        "{}",
        none.stdout
    );
    assert!(
        none.stdout.contains("from 0 of 2 account(s)"),
        "{}",
        none.stdout
    );

    with_env(&mut home, "SYNTHETIC_ONE", "synthetic-mail-value");
    let one = scan(&home);
    assert!(one.stdout.starts_with("mail: "), "{}", one.stdout);
    assert!(
        one.stdout.contains("from 1 of 2 account(s)"),
        "{}",
        one.stdout
    );
    assert!(one.stdout.contains("(partial scan)"), "{}", one.stdout);
}

// ---------- redaction: the lines Python prints through `say` ----------

fn native(home: &Home, args: &[&str]) -> String {
    observe(home, args, &Side::Native).stdout
}

const SAVE_IT: &str = "save it: [REDACTED] [REDACTED] replace <target> --file <[REDACTED] file>\n";

/// Every text line prints through `say`: with terms to redact, the native
/// lines are Python's lines. A `--json` text is a plain `print` and stays
/// as it is, except the one of `work agent show`, which is a `say` text.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "say-work",
        cli: WORK_CLI,
        files: &[
            ("in/ack.json", ACK_THREAD),
            ("in/deploy.json", DEPLOY_THREAD),
            ("in/change.json", CHANGE_THREAD),
            ("in/draft-change.txt", DRAFT_CHANGE),
            ("in/sent.txt", SENT),
            ("in/same.txt", SENT),
            (
                "in/other.txt",
                "Thanks for the review.\nI fixed the tests.\nMore soon.\n",
            ),
            SAY_TERMS,
        ],
    });
    let p = |rel: &str| path(&home, rel);
    let (ack, deploy, change) = (p("in/ack.json"), p("in/deploy.json"), p("in/change.json"));
    let (d_change, sent, same, other) = (
        p("in/draft-change.txt"),
        p("in/sent.txt"),
        p("in/same.txt"),
        p("in/other.txt"),
    );
    let cases: Vec<(Vec<&str>, String)> = vec![
        // `draft fit` appends its event row itself: one `say` per text,
        // redacted in the handler.
        (
            vec!["draft", "fit", "--thread", &ack],
            "[REDACTED]: emoji (the newest [REDACTED] is a small acknowledgement: react, do not reply)\nemoji: :pray:\n".into(),
        ),
        (
            vec!["draft", "fit", "--thread", &deploy],
            format!("[REDACTED]: ack (a release has started: approve or acknowledge)\ntext: Looks good, approved. [REDACTED] for shipping this.\n{SAVE_IT}"),
        ),
        (
            vec!["draft", "fit", "--thread", &deploy, "--major", "the totals are wrong"],
            format!("[REDACTED]: stop (a release has started and you named a major issue)\ntext: Please hold the release: the totals are wrong\n{SAVE_IT}"),
        ),
        (
            vec!["draft", "fit", "--thread", &change, "--draft", &d_change, "--seen", "10"],
            "[REDACTED]: reply (1 newer [REDACTED](s) since your [REDACTED]: re-read them and re[REDACTED])\nstale: 1 newer [REDACTED](s) since the one your [REDACTED] answers\n".into(),
        ),
        (
            vec!["draft", "check", "--sent", &sent, "--read-back", &same],
            "[REDACTED] check: the read-back matches (42 [REDACTED])\n".into(),
        ),
        // An `error:` line is one `say` text.
        (
            vec!["draft", "check", "--sent", &sent, "--read-back", &other],
            "error: the read-back differs at line 2 (52 vs 42 [REDACTED]): the chat tool kept other text (breaks US-98)\n".into(),
        ),
        // A note after a write is one `say` text.
        (
            vec!["work", "claim", "take", "browser:sso", "--session", "sess-1"],
            "[REDACTED] browser:sso for [REDACTED] sess-1 until 09:30; release it when done: [REDACTED] work claim release browser:sso --[REDACTED] sess-1\n".into(),
        ),
        (
            vec!["work", "claim", "release", "file:notes.md", "--session", "sess-1"],
            "[REDACTED] file:notes.md\n".into(),
        ),
        (
            vec!["work", "claim", "release", "browser:sso", "--session", "sess-1"],
            "error: [REDACTED] sess-1 holds no claim on browser:sso ([REDACTED] work claim list) (breaks US-107)\n".into(),
        ),
        // A listing: served only when the result cannot depend on how
        // Python groups its lines.
        (
            vec!["work", "claim", "list"],
            "  file:([REDACTED])  [REDACTED] sess-1  until 09:30\n[REDACTED]: 1 held\n".into(),
        ),
        (
            vec!["work", "agent", "event", "bot", "did a thing"],
            "[REDACTED]: bot running; [REDACTED] activity on Work shows it within seconds\n".into(),
        ),
        (
            vec!["work", "agent", "event", "bot", "x", "--session", "sess-1", "--run", "other"],
            "error: --[REDACTED] sets the run and the project: leave out --run and --project (breaks US-91)\n".into(),
        ),
        (
            vec!["work", "agent", "show"],
            concat!(
                "1 run(s): 1 running, 0 quiet, 0 done, 0 failed\n",
                "  running  bot  (no project)  1 event(s), last 2026-11-20T14:00:00+00:00\n",
                "titles and links [REDACTED]: stdout is not a terminal and no plugin policy allows [REDACTED]s to read business data\n",
            )
            .into(),
        ),
        // Fixed words and counts after the `mail.fetch` event row.
        (
            vec!["mail", "scan"],
            "[REDACTED]: 0 [REDACTED](s) from 0 account(s) in 7 day(s): linkedin_alert=0, linkedin_application=0, interview=0, other=0\n".into(),
        ),
        (
            vec!["research", "page", "http://example.com/page"],
            "error: research page needs an https URL\n".into(),
        ),
    ];
    for (words, text) in &cases {
        assert!(check(&home, words, true, "say-work"), "{words:?}");
        assert_eq!(&native(&home, words), text, "{words:?}");
    }
    // Plain `print` calls: the words `message`, `session` and `claims` stay.
    for (words, kept) in [
        (
            vec!["draft", "fit", "--thread", &ack, "--json"],
            "\"reason\": \"the newest message is a small acknowledgement: react, do not reply\"",
        ),
        (
            vec!["work", "claim", "list", "--json"],
            "{\"claims\": [{\"session\": \"sess-1\", ",
        ),
    ] {
        assert!(check(&home, &words, true, "say-work json"), "{words:?}");
        let text = native(&home, &words);
        assert!(text.contains(kept), "{text}");
        assert!(!text.contains("[REDACTED]"), "{text}");
    }
    // The JSON of `work agent show` is one `say` text: a term hides a key.
    let shown = ["work", "agent", "show", "--json"];
    assert!(check(&home, &shown, true, "say-work agent json"));
    let text = native(&home, &shown);
    assert!(
        text.contains("\"runs\": [{\"[REDACTED]\": \"bot\", "),
        "{text}"
    );
    assert!(!text.contains("\"agent\""), "{text}");

    let store = prepare_setup(&Setup {
        id: "say-drafts",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("in/draft.txt", "Thanks, merged it.\nI will follow up.\n"),
            (
                "drafts/c283d17aeab8d626409a5aa3.txt",
                "Saved reply for the synthetic chat.\n",
            ),
            ("drafts/5a732c310e01ae516185c138.txt", "An older draft.\n"),
            ("work/sessions.json", HELD_SESSIONS),
            SAY_TERMS,
        ],
    });
    let draft = path(&store, "in/draft.txt");
    let held = "error: slack-[REDACTED]:([REDACTED]) is [REDACTED] by [REDACTED] sess-7 until 23:00: skip it, or pass that [REDACTED]'s --[REDACTED] (breaks US-98)\n";
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["draft", "show", "chat:a1"],
            "[REDACTED] chat:a1: 35 [REDACTED], never sent (text [REDACTED]: stdout is not a terminal and no plugin policy allows [REDACTED]s to read business data)\n",
        ),
        (
            vec!["draft", "show", "chat:none"],
            "error: no [REDACTED] saved for chat:none (the live cycle lists each target it saved: [REDACTED] work live cycle) (breaks US-98)\n",
        ),
        (
            vec!["draft", "replace", TARGET, "--file", &draft],
            "[REDACTED] saved and read back: 36 [REDACTED] match; stored locally, not saved in the chat tool; save it there separately when needed; a step that writes it declares `uses: slack-[REDACTED]:C123/1700000000.000100`\n",
        ),
        // The JSON of a saved draft is a plain `print`.
        (
            vec!["draft", "replace", "C555/1", "--file", &draft, "--json"],
            "{\"same\": true, \"sent_chars\": 36, \"uses\": \"slack-draft:C555/1\", \"storage\": \"local\", \"chat_tool_saved\": false}\n",
        ),
        // An error line is a `say` text with or without `--json`.
        (vec!["draft", "replace", "C999/1", "--file", &draft], held),
        (
            vec!["draft", "replace", "C999/1", "--file", &draft, "--json"],
            held,
        ),
    ];
    for (words, text) in &cases {
        assert!(check(&store, words, true, "say-drafts"), "{words:?}");
        assert_eq!(&native(&store, words), text, "{words:?}");
    }
}

#[test]
fn a_plugin_without_a_business_grant_is_served() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "guard-10-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    for args in [
        &["work", "claim", "list"][..],
        &["work", "agent", "show"][..],
    ] {
        assert!(assert_same(&home, args, true, "plugin home"), "{args:?}");
    }
}

// Keep the original test name because it keys the recorded Python answer.
#[test]
fn a_plugin_that_grants_business_reading_refuses() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "guard-10-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    assert_same(&home, &["work", "agent", "show"][..], true, "plugin grant");
}

#[test]
fn research_page_stamps_utc_in_another_zone() {
    strict(NOW);
    let mut home = hunt_home(
        "hunt-page-zone",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: America/Toronto\n"),
        ],
    );
    let fixtures = home._dir.path().join("page-http");
    std::fs::create_dir_all(fixtures.join("example.com")).unwrap();
    std::fs::write(
        fixtures.join("example.com/loop.html"),
        "<p>Synthetic loop</p>",
    )
    .unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let url = "https://example.com/loop";
    let done = observe(&home, &["research", "page", url], &Side::Native);
    assert_eq!(done.code, Some(0), "{done:?}");
    let saved = home.data.join(format!(
        "research/pages/{}.json",
        &careerbrew_day::sha256_hex(url)[..24]
    ));
    let record = std::fs::read_to_string(saved).unwrap();
    assert!(record.contains("2026-11-20T14:00:00+00:00"), "{record}");
}

#[test]
fn draft_check_is_independent_of_a_plugin_business_grant() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "draft-check-plugin-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[("synthetic-draft.txt", "synthetic draft\n")],
    });
    let path = home.data.join("synthetic-draft.txt");
    let path = path.to_str().unwrap();
    assert!(assert_same(
        &home,
        &["draft", "check", "--sent", path, "--read-back", path],
        true,
        "draft check with a plugin grant",
    ));
}

/// #2767: a no-break space at a line end is trailing space, as in Python.
#[test]
fn draft_check_strips_the_spaces_python_strips() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "draft-check-spaces",
        cli: &[],
        files: &[
            ("in/sent.txt", "Merci — café.\nDone 🚀\n"),
            (
                "in/spaces.txt",
                "Merci — café.\u{a0}\u{3000}\nDone 🚀\u{2003}\n\u{a0}\n",
            ),
            ("in/other.txt", "Merci — cafe.\nDone 🚀\n"),
        ],
    });
    let sent = path(&home, "in/sent.txt");
    for name in ["in/spaces.txt", "in/other.txt"] {
        let read = path(&home, name);
        check(
            &home,
            &["draft", "check", "--sent", &sent, "--read-back", &read],
            true,
            name,
        );
    }
}

/// #2767: a project name and a link outside ASCII; the limit counts characters.
#[test]
fn work_agent_event_outside_ascii_matches_python() {
    strict(NOW);
    let home = work_setup();
    let (fits, long) = ("é".repeat(80), "é".repeat(81));
    for (project, url) in [
        ("Éditeur\u{a0}\u{3000} café 🚀", "https://example.com/é?q=ü"),
        (fits.as_str(), "https://bücher.example/pull/7"),
        (long.as_str(), ""),
        ("", "\u{a0}https://example.com/x\u{a0}"),
    ] {
        check(
            &home,
            &[
                "work",
                "agent",
                "event",
                "bot",
                "x",
                "--project",
                project,
                "--url",
                url,
            ],
            true,
            "work.agent.event: outside ASCII",
        );
    }
    // `urlsplit` normalizes this sign into two characters: Python decides.
    check(
        &home,
        &[
            "work",
            "agent",
            "event",
            "bot",
            "x",
            "--url",
            "https://a\u{2100}b.example/",
        ],
        false,
        "a host Python normalizes",
    );
}

/// #2767: a saved row with a literal nonbreaking space is read natively, and a
/// log only Python reads hands over before the lock file is made.
#[test]
fn a_saved_agent_log_is_checked_before_the_lock() {
    strict(NOW);
    const ACCENTED: &str = "{\"agent\": \"bot\", \"at\": \"2026-11-19T12:00:00+00:00\", \"project\": \"Éditeur\u{a0}café 🚀\", \"run\": \"r-1\", \"status\": \"running\", \"title\": \"relu\u{a0}: prêt\", \"url\": \"\"}\n";
    let home = prepare_setup(&Setup {
        id: "agent-nbsp",
        cli: &[&["config", "set", "timezone", "America/New_York"]],
        files: &[("work/agents/events.jsonl", ACCENTED)],
    });
    for words in [
        &["work", "agent", "show"][..],
        &["work", "agent", "show", "--json"],
        &["work", "agent", "event", "bot", "next"],
    ] {
        check(&home, words, true, "a nonbreaking space in the log");
    }
    let float = prepare_setup(&Setup {
        id: "agent-float",
        cli: &[],
        files: &[
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/agents/events.jsonl",
                "{\"agent\": \"bot\", \"at\": \"2026-11-19T12:00:00+00:00\", \"n\": 1.5}\n",
            ),
        ],
    });
    restore(&float);
    let seen = observe_current(
        &float,
        &["work", "agent", "event", "bot", "next"],
        &Side::Native,
    );
    assert_eq!(seen.code, Some(64), "{seen:?}");
    assert!(!float.data.join("work/agents/.lock").exists());
}

/// `OLD_AGENTS`, then an event of the live session.
const AGENTS_AND_QUIET: &str = "{\"agent\": \"bot\", \"at\": \"2026-11-01T00:00:00+00:00\", \"project\": \"\", \"run\": \"bot\", \"status\": \"done\", \"title\": \"old\", \"url\": \"\"}\n\n{\"agent\": \"bot\", \"at\": \"2026-11-19T12:00:00+00:00\", \"project\": \"synth\", \"run\": \"r-1\", \"status\": \"running\", \"title\": \"recent\", \"url\": \"\"}\n{\"agent\": \"bot\", \"at\": \"2026-11-20T08:50:00+00:00\", \"project\": \"synth\", \"run\": \"sess-live\", \"status\": \"running\", \"title\": \"waiting\", \"url\": \"\"}\n";
const LIVE_SESSION: &str = "{\"sessions\": [{\"id\": \"sess-live\", \"project\": \"synth\", \"day\": \"2026-11-20\", \"started\": \"2026-11-20T08:00:00+00:00\", \"ended\": \"\", \"handoff\": \"\", \"handoff_link\": \"\", \"handoff_id\": \"\"}], \"claims\": []}\n";

/// #2767: a number a person quoted in settings.yaml is a number to Python.
#[test]
fn quoted_agent_settings_match_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "quoted-agent-settings",
        cli: &[],
        files: &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nagent_keep_days: \"3\"\nagent_quiet_minutes: \" 7 \"\nwork_session_cap: \" 2 \"\n",
            ),
            // The live session's last event is 10 minutes old.
            ("work/agents/events.jsonl", AGENTS_AND_QUIET),
            ("work/sessions.json", LIVE_SESSION),
        ],
    });
    for words in [
        &["work", "agent", "show"][..],
        &["work", "agent", "show", "--json"],
        &["work", "agent", "event", "bot", "next"],
        &["work", "session", "list"],
        &["work", "session", "list", "--json"],
    ] {
        check(&home, words, true, "quoted settings");
    }
    restore(&home);
    let seen = observe(&home, &["work", "session", "list"], &Side::Native);
    assert!(seen.stdout.contains("last event quiet"), "{seen:?}");
    assert!(seen.stdout.contains("of  2  live"), "{seen:?}");
}
