//! Compare the public proof commands and history with the Python store.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{assert_same, prepare_setup};

const ROWS: &str = concat!(
    r#"{"id":"p1","claim":"synthetic private","project":"Delta","status":"merged","role":"led","start":"2026-10-22","end":"2026-11-02","verdict":"pass","round":1,"sources":[{"url":"https://example.com/a","snapshot":"abc"}],"metric":"3","metric_scope":"week","history":[{"kind":"correct"}]}"#,
    "\n",
    r#"{"id":"p2","claim":"other","project":"Alpha","status":"open","role":"co-led","start":"2026-11-05","end":"2026-11-05","verdict":"pass","round":2,"sources":[],"history":[]}"#,
    "\n",
    r#"{"id":"p3","claim":"old","project":"Alpha","status":"","role":"","start":"","end":"","verdict":"unjudged","round":0,"sources":[],"retired":{"at":"2026-10-01"}}"#,
    "\n"
);
const LINKED: &str = concat!(
    r#"{"id":"p1","claim":"synthetic private","project":"Delta","status":"merged","role":"led","start":"2026-10-22","end":"2026-11-02","verdict":"pass","round":1,"sources":[{"url":"https://example.com/a","snapshot":"abc"}],"metric":"3","metric_scope":"week","co_owners":["Synthetic Peer"],"history":[]}"#,
    "\n",
    r#"{"id":"p2","claim":"other","project":"Alpha","status":"open","role":"co-led","start":"2026-11-05","end":"2026-11-05","verdict":"pass","round":2,"sources":[],"metric":"","metric_scope":"","co_owners":[],"history":[]}"#,
    "\n",
    r#"{"id":"p4","claim":"shipped thing","project":"Beta","status":"shipped","role":"executed","start":"2026-09-01","end":"2026-09-02","verdict":"pass","round":1,"sources":[],"metric":"","metric_scope":"","co_owners":[],"history":[]}"#,
    "\n"
);
fn proofs() -> Home {
    strict("2026-11-20T09:00:00+00:00");
    prepare_setup(&Setup {
        id: "proofs",
        cli: &[],
        files: &[(".plaintext", ""), ("work/proofs/records.jsonl", ROWS)],
    })
}

#[test]
fn route302_proof_queries() {
    let home = proofs();
    for opts in [
        &[][..],
        &["--json", "--retired"],
        &["--month", "2026-11", "--project", "delta", "--json"],
        &["--role", "led", "--status", "merged", "--verdict", "pass"],
        &["--month", "2026-09"],
    ] {
        let args = [&["work", "proofs", "list"][..], opts].concat();
        assert_same(&home, &args, true, "work.proofs.list");
    }
    for kind in ["promo", "monthly"] {
        for opts in [&[][..], &["--json", "--month", "2026-11"]] {
            let args = [&["work", "proofs", "view", kind][..], opts].concat();
            assert_same(&home, &args, true, "work.proofs.view");
            let got = observe(&home, &args, &Side::Native);
            assert!(!["synthetic private", "Delta", "example.com"]
                .iter()
                .any(|secret| got.stdout.contains(secret)));
        }
    }
    // A record without its co-owners is one Python stops on.
    assert_refused(
        &home,
        &["work", "proofs", "view", "linkedin"],
        "work.proofs.view linkedin incomplete record",
    );
    // A sensitive term in a claim or a project is counted, never shown.
    for id in ["proofs-linkedin", "proofs-linkedin-terms"] {
        let linked = prepare_setup(&Setup {
            id,
            cli: &[],
            files: match id {
                "proofs-linkedin" => &[(".plaintext", ""), ("work/proofs/records.jsonl", LINKED)],
                _ => &[
                    (".plaintext", ""),
                    ("work/proofs/records.jsonl", LINKED),
                    ("profile.yaml", "sensitive: [private, Delta, synthetic]\n"),
                ],
            },
        });
        for opts in [&[][..], &["--json"], &["--month", "2026-11"]] {
            let args = [&["work", "proofs", "view", "linkedin"][..], opts].concat();
            assert_same(&linked, &args, true, "work.proofs.view linkedin");
        }
    }
    // The full terminal form is compared live in step_rust16.rs.
    let mut latin = proofs();
    with_env(&mut latin, "LC_ALL", "en_US.ISO8859-1");
    terminal_refusal(&latin, &["work", "proofs", "list"], "not UTF-8");
}
#[test]
fn proof_output_on_a_pipe_follows_the_plugin_grant() {
    strict("2026-11-20T09:00:00+00:00");
    let home = proofs();
    let saved = home._dir.path().join("snap/data");
    let folder = saved.join("plugins/acme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        saved.join("plugins.lock.json"),
        r#"{"plugins":{"acme":{"name":"acme","origin":"plugin:acme","commands":[]}}}"#,
    )
    .unwrap();
    let records = LINKED.replace(
        r#""snapshot":"abc""#,
        r#""snapshot":"abc","fetched_at":"2026-11-02T09:00:00+00:00""#,
    );
    std::fs::write(saved.join("work/proofs/records.jsonl"), records).unwrap();
    for grant in [false, true] {
        std::fs::write(
            folder.join("careerbrew-plugin.yaml"),
            format!("name: acme\nversion: 1.0.0\npolicy:\n  agent_may_read_business: {grant}\n"),
        )
        .unwrap();
        for args in [
            &["work", "proofs", "list"][..],
            &["work", "proofs", "view", "promo", "--json"],
        ] {
            if common::repo().join(".venv/bin/python").is_file() {
                assert!(common::assert_same(&home, args, true, "proof policy"));
            }
            let got = observe(&home, args, &Side::Native);
            assert_eq!(got.stdout.contains("synthetic private"), grant, "{got:?}");
        }
    }
}

#[test]
fn route302_proof_history() {
    let home = proofs();
    for id in ["p1", "p3", "absent"] {
        assert_same(
            &home,
            &["work", "proofs", "retire", id, "--reason", " superseded "],
            true,
            "work.proofs.retire",
        );
    }
    for (field, value) in [
        ("project", "beta"),
        ("when", "2024-02"),
        ("when", "2026-03-01..2026-03-24"),
        ("co-owners", "Alex, Sam, Alex"),
        ("project", "Delta"),
        ("claim", "revised claim"),
        ("metric", "4"),
        ("metric-scope", "month"),
        ("role", "executed"),
        ("status", "shipped"),
    ] {
        assert_same(
            &home,
            &[
                "work", "proofs", "correct", "p1", "--field", field, "--value", value, "--reason",
                " wrong ",
            ],
            true,
            "work.proofs.correct",
        );
    }
    assert_same(
        &home,
        &[
            "work", "proofs", "correct", "p1", "--field", "role", "--value", "unknown", "--reason",
            "wrong",
        ],
        false,
        "invalid role",
    );
    let protected = prepare_setup(&Setup {
        id: "protected",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/proofs/records.jsonl", ROWS),
            ("profile.yaml", "sensitive: [proofs, retired, count]\n"),
        ],
    });
    for args in [
        &["work", "proofs", "list"][..],
        &["work", "proofs", "list", "--json"],
        &["work", "proofs", "retire", "p1", "--reason", "superseded"],
    ] {
        assert_same(&protected, args, true, "proof redaction");
        let result = observe(&protected, args, &Side::Native);
        assert_eq!(
            result.stdout.contains("[REDACTED]"),
            !args.contains(&"--json")
        );
    }
}

/// Run the native refusal on a real terminal without starting a Python PTY.
fn terminal_refusal(home: &Home, args: &[&str], label: &str) {
    use std::{fs::File, io::Read, os::fd::FromRawFd, process::Command, ptr};
    restore(home);
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both descriptors are writable. Request default terminal settings.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: openpty returned two fresh descriptors. Transfer each exactly once.
    let (mut reader, terminal) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    let mut cmd = Command::new(BIN);
    base(&mut cmd, home);
    let mut child = cmd
        .args(args)
        .stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal)
        .spawn()
        .unwrap();
    drop(cmd);
    let mut output = String::new();
    if let Err(err) = reader.read_to_string(&mut output) {
        // Linux reports EIO after the last slave handle closes.
        assert_eq!(err.raw_os_error(), Some(libc::EIO));
    }
    assert_eq!(child.wait().unwrap().code(), Some(64), "{label}");
    assert!(output
        .lines()
        .all(|line| line.starts_with("native: unsupported") || line.starts_with("refused: ")));
    assert!(std::fs::read(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .is_empty());
}

/// A term spelled with fullwidth letters or a zero-width space is still a
/// finding, and the claim that holds it is never printed.
#[test]
fn linkedin_view_counts_a_look_alike_term() {
    let row = |claim: &str| {
        format!(
            "{{\"id\":\"p1\",\"claim\":\"{claim}\",\"project\":\"Beta\",\"status\":\"shipped\",\"role\":\"led\",\"start\":\"2026-09-01\",\"end\":\"2026-09-02\",\"verdict\":\"pass\",\"round\":1,\"sources\":[],\"metric\":\"\",\"metric_scope\":\"\",\"co_owners\":[],\"history\":[]}}\n"
        )
    };
    // "Delta" in fullwidth letters, then with a zero-width space inside.
    for (id, spelled) in [
        (
            "proofs-fullwidth",
            "\u{ff24}\u{ff45}\u{ff4c}\u{ff54}\u{ff41}",
        ),
        ("proofs-zero-width", "Del\u{200b}ta"),
    ] {
        let records: &'static str = Box::leak(row(&format!("shipped {spelled}")).into_boxed_str());
        let files: &'static [(&str, &str)] = Box::leak(Box::new([
            (".plaintext", ""),
            ("work/proofs/records.jsonl", records),
            ("profile.yaml", "sensitive: [Delta]\n"),
        ]));
        let h = common::prepare(&Scenario {
            id,
            cli: &[],
            files,
            serves: &[],
            must_refuse: false,
            odd_key_path: false,
        });
        let got = observe(&h, &["work", "proofs", "view", "linkedin"], &Side::Native);
        assert_eq!(got.code, Some(0), "{id}: {}", got.stdout);
        assert!(
            got.stdout.contains("(1 finding(s))"),
            "{id}: {}",
            got.stdout
        );
        assert!(!got.stdout.contains(spelled), "{id}: {}", got.stdout);
    }
}
