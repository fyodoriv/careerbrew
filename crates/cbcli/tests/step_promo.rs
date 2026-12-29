//! `work promo` for a known ladder and level against the Python CLI, in a
//! home `init` made (issue #1279). With the model off, Python and Rust write
//! the fixed summary. With it on, a fake local model answers.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};
#[path = "common/model.rs"]
mod model;
use common::{observe, strict, Home, Setup, Side};
use std::sync::atomic::Ordering;

const NOW: &str = "2026-12-03T10:00:00+00:00";

const EVIDENCE: (&str, &str) = (
    "work/evidence.jsonl",
    "{\"at\": \"2026-11-02T09:00:00+00:00\", \"id\": \"e1\", \"impact\": \"saved 2 h a week\", \"tags\": [\"mentoring\", \"delivery\"], \"title\": \"Mentored two juniors: design review\", \"url\": \"https://example.com/pr/1\"}\n{\"at\": \"2024-01-02T09:00:00+00:00\", \"id\": \"e2\", \"tags\": [\"design\"], \"title\": \"Led the zyxquo-works migration design\"}\n",
);

const GOALS: (&str, &str) = (
    "goals.yaml",
    "long_term:\n- id: g1\n  text: lead and mentor a team\nqueue: []\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[&["init"]],
        files,
    });
    common::native_checkout(&mut h);
    common::with_env(&mut h, "CAREERBREW_LLM", "off");
    h
}

#[test]
fn promotion_case_matches_python() {
    let h = home("promo-evidence", &[EVIDENCE, GOALS]);
    for args in [
        &["work", "promo"][..],
        &["work", "promo", "--level", "staff"],
        &["work", "promo", "--show"],
    ] {
        assert_same(&h, args, true, "work.promo");
    }
    let made = observe(&h, &["work", "promo"], &Side::Native);
    assert_eq!(made.code, Some(0), "{}", made.stdout);
    assert!(h.data.join("out/promo-generic-swe-senior.md").is_file());
}

#[test]
fn promotion_case_with_no_evidence_and_a_pro_link_matches_python() {
    let h = home(
        "promo-empty",
        &[(
            "settings.yaml",
            "ladder: generic-swe\npro_data_url: https://example.com/pro\n",
        )],
    );
    assert_same(&h, &["work", "promo"], true, "work.promo");
}

#[test]
fn printed_lines_are_redacted_as_python_redacts_them() {
    let h = home(
        "promo-terms",
        &[EVIDENCE, ("sensitive-terms.txt", "senior\nzyxquo-works\n")],
    );
    assert_same(&h, &["work", "promo", "--show"], true, "work.promo");
}

/// Python reads `window_months`, `expect` and `effort` with `int` and
/// `float`, so a ladder that writes them as text gives the same document.
#[test]
fn a_ladder_with_numbers_written_as_text_matches_python() {
    let h = home(
        "promo-text-numbers",
        &[
            EVIDENCE,
            (
                "ladders/named.yaml",
                "id: text-ladder\nname: Synthetic ladder\nlevels: [one]\nwindow_months: '6'\ncompetencies:\n  - id: craft\n    name: Craft\n    weight: 1\n    signals: {tags: [design]}\n    expect: {one: '2.5'}\n    effort: '1.5'\n",
            ),
        ],
    );
    let args = ["work", "promo", "--ladder", "text-ladder", "--level", "one"];
    assert_same(&h, &args, true, "work.promo");
    let made = observe(&h, &args, &Side::Native);
    assert_eq!(made.code, Some(0), "{}", made.stdout);
    assert!(h.data.join("out/promo-text-ladder-one.md").is_file());
}

/// Goal and evidence shapes Python may read another way stay with Python.
#[test]
fn odd_inputs_are_left_to_python() {
    let cases: [(&str, &[(&str, &str)]); 2] = [
        ("promo-odd-goals", &[("goals.yaml", "long_term: 5\n")]),
        (
            "promo-odd-evidence",
            &[("work/evidence.jsonl", "{\"title\": 5}\n")],
        ),
    ];
    for (id, files) in cases {
        let h = home(id, files);
        let got = observe(&h, &["work", "promo"], &Side::Native);
        assert_eq!(got.code, Some(64), "{id}: {}", got.stdout);
        assert!(!h.data.join("out/promo-generic-swe-senior.md").exists());
    }
}

/// A home whose one model route is a fake server on `port`.
fn model_home(id: &'static str, port: u16, response: serde_json::Value) -> Home {
    model_with_files(id, port, response, &[EVIDENCE, GOALS])
}

fn model_with_files(
    id: &'static str,
    port: u16,
    response: serde_json::Value,
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = home(id, files);
    h.env.retain(|(key, _)| key != "CAREERBREW_LLM");
    model::model_repo(&mut h, port, oracle::recording());
    h.aliases.push((format!("127.0.0.1:{port}"), "<model>"));
    h.oracle_inputs
        .push(h._dir.path().join("repo/config/models.yaml"));
    h.fixture = serde_json::json!([h.fixture, response]).to_string();
    if oracle::recording() {
        let checkout = h._dir.path().join("repo");
        let knowledge = checkout.join("knowledge");
        let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../knowledge");
        std::fs::remove_file(&knowledge).unwrap();
        std::os::unix::fs::symlink(built.canonicalize().unwrap(), knowledge).unwrap();
        // The frozen console must launch Rust with the local model route.
        common::with_env(&mut h, "BUILD_ROOT", checkout.to_str().unwrap());
    }
    h
}

#[test]
fn mixed_gap_ids_stop_only_on_a_tie_before_the_summary() {
    let reply = serde_json::json!({"choices":[{"message":{"role":"assistant","content":"Synthetic summary"}}]});
    let (port, asked) = model::fake_reply(reply.clone());
    let h = model_with_files(
        "promo-mixed-ids",
        port,
        reply,
        &[
            (".plaintext", ""),
            ("out/promo-mixed-one.md", "previous document\n"),
            ("out/promo-mixed-one.html", "previous chart\n"),
            (
                "metrics.jsonl",
                "{\"metric\":\"promo_coverage\",\"value\":0.25}\n",
            ),
        ],
    );
    for (id, weight, need, tied) in [
        ("1.5", 1, 1, true),
        ("2", 1, 1, true),
        ("1.5", 2, 1, false),
        ("1.5", 1, 0, false),
    ] {
        common::restore(&h);
        let ladder = format!(
            "id: mixed\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n  - {{id: {id}, name: Design, weight: {weight}, signals: {{}}, expect: {{one: {need}}}}}\n  - {{id: craft, name: Craft, weight: 1, signals: {{}}, expect: {{one: 1}}}}\n"
        );
        std::fs::create_dir_all(h.data.join("ladders")).unwrap();
        std::fs::write(h.data.join("ladders/mixed.yaml"), ladder).unwrap();
        let before = common::data_tree(&h.data);
        let mut cmd = std::process::Command::new(common::BIN);
        common::base(&mut cmd, &h);
        let out = cmd
            .args(["work", "promo", "--ladder", "mixed", "--level", "one"])
            .output()
            .unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        let calls = asked.swap(0, Ordering::SeqCst);
        if tied {
            assert_eq!(common::data_tree(&h.data), before);
            assert_eq!(calls, 0);
            assert_eq!(out.status.code(), Some(2), "{stderr}");
            assert!(out.stdout.is_empty());
            assert!(
                stderr.contains("equal priority") && stderr.contains("work promo"),
                "{stderr}"
            );
        } else {
            assert_eq!(out.status.code(), Some(0), "{stderr}");
            assert_eq!(calls, 1);
            for path in [
                "out/promo-mixed-one.md",
                "out/promo-mixed-one.html",
                "metrics.jsonl",
            ] {
                let path = h.data.join(path);
                let old = before.iter().find(|(p, _)| p == &path).unwrap();
                assert_ne!(std::fs::read(&path).unwrap(), old.1, "{path:?}");
            }
        }
    }
}

#[test]
fn promotion_case_with_a_model_that_answers_matches_python() {
    let reply = "Mentored juniors and led a synthetic migration.";
    let port = model::fake_model(reply);
    let h = model_home("promo-model", port, serde_json::json!([200, reply]));
    assert_same(&h, &["work", "promo"], true, "work.promo");
    let made = observe(&h, &["work", "promo"], &Side::Native);
    assert_eq!(made.code, Some(0), "{}", made.stdout);
    let called = made.events.iter().any(|row| row.contains("llm.call"));
    assert!(called, "{:?}", made.events);
}

/// Python and Rust both take an HTTP error as "no model" and write the fixed
/// summary.
#[test]
fn an_http_error_reply_falls_back_as_python_does() {
    for (id, status) in [
        ("promo-http-400", "400 Bad Request"),
        ("promo-http-500", "500 Internal Server Error"),
    ] {
        let body = serde_json::json!({});
        let (port, _) = model::fake_status(status, body.clone());
        let h = model_home(id, port, serde_json::json!([status, body]));
        assert_same(&h, &["work", "promo"], true, "work.promo");
    }
}

#[test]
fn the_model_does_not_count_or_answer_an_incomplete_post() {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpStream};

    let (port, asked) = model::fake_reply(serde_json::json!({}));
    for framing in [
        "Content-Length: 2",
        "Content-Length: invalid",
        "Transfer-Encoding: chunked",
        "Transfer-Encoding: chunked\r\nContent-Length: 1",
    ] {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let request = format!("POST /v1/chat/completions HTTP/1.1\r\n{framing}\r\n\r\n{{");
        stream.write_all(request.as_bytes()).unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 0, "{framing}");
        assert!(reply.is_empty(), "{framing}");
    }
}

/// Python crashes on these replies: exit 1 and a `cli.error` row, no run row.
/// Rust leaves the same, and never hands the run back, so the model is asked
/// once. Only the traceback differs.
#[test]
fn an_unusable_reply_fails_as_python_does_and_asks_once() {
    let cases = [
        (
            "promo-no-choice",
            serde_json::json!({"choices": []}),
            Some("IndexError"),
        ),
        (
            "promo-choices-number",
            serde_json::json!({"choices": 5}),
            Some("TypeError"),
        ),
        (
            "promo-no-text",
            serde_json::json!({"choices": [{"message": {"content": null}}]}),
            // Null reaches the caller, which raises AttributeError.
            None,
        ),
    ];
    for (id, reply, expected_class) in cases {
        let (port, asked) = model::fake_reply(reply.clone());
        let h = model_home(id, port, serde_json::json!([200, reply]));
        let args = ["work", "promo"];
        let expected = oracle::answer(
            id,
            serde_json::json!([oracle::start(&h, &args), reply]),
            || {
                let python = observe(&h, &args, &Side::Python);
                assert_eq!(asked.swap(0, Ordering::SeqCst), 1, "{id}");
                serde_json::json!([python.code, python.stdout, python.events])
            },
        );
        common::restore(&h);
        let output = common::native_command(&h, &args).output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        let class = stderr
            .lines()
            .find_map(|line| line.strip_prefix("promo transport: "))
            .map(str::to_owned);
        let native = common::observation(&h, output);
        let detail = format!("{id}: transport={class:?}, events={:?}", native.events);
        assert_eq!(asked.load(Ordering::SeqCst), 1, "{detail}");
        assert_eq!(native.code, Some(1), "{detail}");
        assert_eq!(class.as_deref(), expected_class, "{detail}");
        assert_eq!(
            serde_json::json!([native.code, native.stdout, native.events]),
            expected,
            "{detail}"
        );
        assert!(!h.data.join("out/promo-generic-swe-senior.md").exists());
    }
}

/// A folder the run cannot write: the model was asked, so Rust fails itself,
/// with Python's line, exit code and `cli.error` row.
#[test]
fn a_read_only_output_folder_fails_as_python_does() {
    use std::os::unix::fs::PermissionsExt;
    let h = home("promo-read-only", &[EVIDENCE, GOALS]);
    let out = h._dir.path().join("snap/data/out");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o555)).unwrap();
    assert_same(&h, &["work", "promo"], true, "work.promo");
    let got = observe(&h, &["work", "promo"], &Side::Native);
    assert_eq!(got.code, Some(2), "{}", got.stdout);
    assert!(
        got.stdout.starts_with("error: [Errno 13]"),
        "{}",
        got.stdout
    );
}

/// #3133 intentional difference from Python. Refuse shared files and
/// publish each replacement without truncating the previous inode.
#[test]
fn promo_preserves_shared_files_and_open_documents() {
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let h = home("promo-evidence", &[EVIDENCE, GOALS]);
    common::restore(&h);
    let out = h.data.join("out");
    fs::create_dir_all(&out).unwrap();
    let doc = out.join("promo-generic-swe-senior.md");
    let tasks = h.data.join("work/tasks.yaml");
    fs::write(&tasks, "tasks: []\n").unwrap();
    for path in [&doc, &out.join("promo-generic-swe-senior.html")] {
        fs::hard_link(&tasks, path).unwrap();
        let got = common::native_command(&h, &["work", "promo"])
            .output()
            .unwrap();
        assert_eq!(fs::read_to_string(&tasks).unwrap(), "tasks: []\n");
        assert_eq!(got.status.code(), Some(2));
        let error = String::from_utf8(got.stderr).unwrap();
        let name = if path == &doc { "document" } else { "chart" };
        assert!(error.contains(&format!("{name} is linked")), "{error}");
        fs::remove_file(path).unwrap();
    }
    fs::write(&doc, "previous notes").unwrap();
    fs::set_permissions(&doc, fs::Permissions::from_mode(0o644)).unwrap();
    let mut old = fs::File::open(&doc).unwrap();
    let got = common::observe_current(&h, &["work", "promo"], &Side::Native);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    let mut notes = String::new();
    old.read_to_string(&mut notes).unwrap();
    assert_eq!(notes, "previous notes");
    assert_eq!(
        fs::metadata(&doc).unwrap().permissions().mode() & 0o777,
        0o644
    );
    let chart = out.join("promo-generic-swe-senior.html");
    let mode = |path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&chart), mode(&tasks));
    assert!(fs::read_to_string(doc)
        .unwrap()
        .contains("Mentored two juniors"));
}

/// #3133 intentional difference from Python. Show the local day of delivery.
#[test]
fn promo_dates_evidence_in_the_configured_zone() {
    let h = home("promo-evidence", &[EVIDENCE, GOALS]);
    common::restore(&h);
    std::fs::write(h.data.join("settings.yaml"), "timezone: America/Toronto\n").unwrap();
    std::fs::write(
        h.data.join(EVIDENCE.0),
        r#"{"at":"2026-07-01T03:30:00Z","id":"e1","title":"Importer delivered","tags":["delivery"]}
"#,
    )
    .unwrap();
    let got = common::observe_current(&h, &["work", "promo"], &Side::Native);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    let doc = std::fs::read_to_string(h.data.join("out/promo-generic-swe-senior.md")).unwrap();
    assert!(doc.contains("2026-06-30 Importer delivered"), "{doc}");
}
