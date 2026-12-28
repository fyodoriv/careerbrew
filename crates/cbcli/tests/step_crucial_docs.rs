//! Crucial documents in the watch pass (#33): a change adds one project update
//! and the live session of the project is told once. Synthetic data.
mod port_home;
use port_home::Home;
use serde_json::{json, Value};
use std::path::Path;

const NOW: &str = "2026-10-07T09:00:00+00:00";
const SECRET: &str = "canary-sentence-of-the-document";
const UPDATE: &str = "crucial document changed";

fn home() -> Home {
    let connectors = r#"{"connectors":[{"kind":"gdocs","token":"env:CB_T"}]}"#;
    let home = Home::new(&[("work/connectors.yaml", connectors)]);
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home
}

/// A document outside the data folder, with the text given.
fn doc(home: &Home, name: &str, text: &str) -> String {
    let path = home.base.join(name);
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_owned()
}

fn source(home: &Home, rest: &[&str]) -> (i32, String, String) {
    let args = [&["work", "project", "source", "billing", "doc"][..], rest].concat();
    home.run(NOW, &args)
}

fn mark(home: &Home, reference: &str) {
    let (code, out, err) = source(home, &[reference, "--crucial", "on"]);
    assert_eq!(code, 0, "{out}{err}");
}

fn session(home: &Home) {
    home.ok(NOW, &["work", "session", "open", "billing", "--id", "s1"]);
}

/// One `day loop pass --json`. A home with no live feed exits 1, so the
/// answer is read and not the code.
fn pass(home: &Home) -> (Value, String) {
    let (code, out, err) = home.run_with(
        NOW,
        &[("CAREERBREW_EVENTS", "on")],
        &["day", "loop", "pass", "--json"],
    );
    assert!(code <= 1, "{out}{err}");
    let value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}{err}"));
    (value, format!("{out}{err}"))
}

fn documents(home: &Home) -> Vec<Value> {
    let (value, _) = pass(home);
    value["documents"].as_array().cloned().unwrap_or_default()
}

fn updates(home: &Home) -> usize {
    home.read("work/projects.yaml").matches(UPDATE).count()
}

fn told(rows: &[Value], session: Value) {
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["project"], "billing", "{rows:?}");
    assert_eq!(rows[0]["state"], "changed", "{rows:?}");
    assert_eq!(rows[0]["session"], session, "{rows:?}");
}

#[test]
fn a_changed_crucial_file_is_told_once_to_the_live_session() {
    let home = home();
    let path = doc(&home, "spec.md", "# one\n");
    mark(&home, &path);
    session(&home);
    assert_eq!(documents(&home), Vec::<Value>::new());

    doc(&home, "spec.md", "# two\n");
    told(&documents(&home), json!("s1"));
    assert_eq!(updates(&home), 1);
    // Every run is a new process, so this is also the restart case.
    assert_eq!(documents(&home), Vec::<Value>::new());
    // A new time with the same content is not a revision.
    doc(&home, "spec.md", "# two\n");
    assert_eq!(documents(&home), Vec::<Value>::new());
    assert_eq!(updates(&home), 1);

    doc(&home, "spec.md", "# three\n");
    told(&documents(&home), json!("s1"));
    assert_eq!(updates(&home), 2);
}

#[test]
fn a_change_with_no_live_session_waits_for_one() {
    let home = home();
    let path = doc(&home, "spec.md", "# one\n");
    mark(&home, &path);
    doc(&home, "spec.md", "# two\n");
    told(&documents(&home), Value::Null);
    assert_eq!(documents(&home), Vec::<Value>::new());
    session(&home);
    told(&documents(&home), json!("s1"));
    assert_eq!(documents(&home), Vec::<Value>::new());
    assert_eq!(updates(&home), 1);
}

#[test]
fn an_unread_document_is_named_and_the_pass_goes_on() {
    let home = home();
    let gone = doc(&home, "gone.md", "# one\n");
    let kept = doc(&home, "kept.md", "# one\n");
    mark(&home, &gone);
    mark(&home, &kept);
    std::fs::remove_file(&gone).unwrap();
    doc(&home, "kept.md", "# two\n");

    let rows = documents(&home);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0]["state"], "unread", "{rows:?}");
    assert_eq!(rows[0]["why"], "the file is not there", "{rows:?}");
    assert!(rows[0]["ref"].as_str().unwrap().ends_with("gone.md"));
    assert_eq!(rows[1]["state"], "changed", "{rows:?}");
    assert!(rows[1]["ref"].as_str().unwrap().ends_with("kept.md"));
}

#[test]
fn only_crucial_documents_are_checked() {
    let home = home();
    let path = doc(&home, "notes.md", "# one\n");
    let (code, out, err) = source(&home, &[&path]);
    assert_eq!(code, 0, "{out}{err}");
    doc(&home, "notes.md", "# two\n");
    let (value, _) = pass(&home);
    assert!(value.get("documents").is_none(), "{value}");

    // Marking a saved source records its content, so only a later edit counts.
    mark(&home, &path);
    assert_eq!(documents(&home), Vec::<Value>::new());
    let (code, out, err) = source(&home, &[&path, "--crucial", "off"]);
    assert_eq!(code, 0, "{out}{err}");
    doc(&home, "notes.md", "# three\n");
    let (value, _) = pass(&home);
    assert!(value.get("documents").is_none(), "{value}");
    assert_eq!(updates(&home), 0);
}

#[test]
fn a_remote_document_changes_by_the_time_the_agent_gives() {
    let home = home();
    let link = "https://docs.google.com/document/d/doc-other-2/edit";
    let (code, out, err) = source(
        &home,
        &[link, "--crucial", "on", "--changed-at", "2026-10-02T09:00Z"],
    );
    assert_eq!(code, 0, "{out}{err}");
    session(&home);
    // No connector answer is allowed here, and the given time is the baseline.
    assert_eq!(documents(&home), Vec::<Value>::new());

    let give = |time: &str| {
        let (code, out, err) = source(&home, &["doc-other-2", "--changed-at", time]);
        assert_eq!(code, 0, "{out}{err}");
    };
    give("2026-10-01T09:00Z");
    assert_eq!(documents(&home), Vec::<Value>::new());
    give("2026-10-06T09:00:00+00:00");
    told(&documents(&home), json!("s1"));
    give("2026-10-06T09:00:00Z");
    assert_eq!(documents(&home), Vec::<Value>::new());
    assert_eq!(updates(&home), 1);
    // With no new time and no connector answer, the pass did not check it.
    let rows = documents(&home);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["state"], "unread", "{rows:?}");
    let why = rows[0]["why"].as_str().unwrap();
    assert!(why.contains("--changed-at"), "{why}");
}

#[test]
fn two_revisions_within_one_second_are_both_told() {
    let home = home();
    session(&home);
    let give = |time: &str| {
        let args = ["doc-other-2", "--crucial", "on", "--changed-at", time];
        let (code, out, err) = source(&home, &args);
        assert_eq!(code, 0, "{out}{err}");
    };
    give("2026-10-06T09:00:00Z");
    assert_eq!(documents(&home), Vec::<Value>::new());
    give("2026-10-06T09:00:00.100Z");
    told(&documents(&home), json!("s1"));
    give("2026-10-06T09:00:00.900Z");
    told(&documents(&home), json!("s1"));
    assert_eq!(updates(&home), 2);
}

#[test]
fn a_failed_check_is_said_and_the_next_pass_reports_the_change() {
    let home = home();
    let path = doc(&home, "spec.md", "# one\n");
    mark(&home, &path);
    session(&home);
    doc(&home, "spec.md", "# two\n");
    let records = home.data.join("work/projects.yaml");
    let kept = std::fs::read(&records).unwrap();
    std::fs::write(&records, "projects: [\n").unwrap();

    let (value, _) = pass(&home);
    let said = value["documents_error"].as_str().unwrap_or_default();
    assert!(said.contains("not checked"), "{value}");

    std::fs::write(&records, kept).unwrap();
    told(&documents(&home), json!("s1"));
}

#[test]
fn a_remote_document_without_a_time_is_named() {
    let home = home();
    mark(&home, "doc-other-2");
    let rows = documents(&home);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["state"], "unread", "{rows:?}");
    let why = rows[0]["why"].as_str().unwrap();
    assert!(why.contains("--changed-at"), "{why}");
}

#[test]
fn the_connector_gives_the_change_time_on_the_owners_terminal() {
    let home = home();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/http");
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
        ("CB_T", "synthetic"),
    ];
    let (code, out, err) = source(&home, &["doc-prd-1"]);
    assert_eq!(code, 0, "{out}{err}");
    // Checked before the recorded change of 2026-10-06.
    let args = ["work", "project", "check", "billing", "doc-prd-1"];
    let (code, out, err) = home.run_with("2026-10-01T09:00:00+00:00", &envs, &args);
    assert_eq!(code, 0, "{out}{err}");
    let given = [
        "doc-prd-1",
        "--crucial",
        "on",
        "--changed-at",
        "2026-10-02T09:00Z",
    ];
    let (code, out, err) = source(&home, &given);
    assert_eq!(code, 0, "{out}{err}");
    session(&home);

    let (code, out) = home.tty(NOW, &envs, &["day", "loop", "pass"]);
    assert!(code <= 1, "{out}");
    let line = "crucial doc changed: billing doc-prd-1; tell session s1";
    assert!(out.contains(line), "{out}");
    let (code, out) = home.tty(NOW, &envs, &["day", "loop", "pass"]);
    assert!(code <= 1, "{out}");
    assert!(!out.contains("crucial doc"), "{out}");
    assert_eq!(updates(&home), 1);

    // No token: the connector fails, and the old time does not hide that.
    let (code, out) = home.tty(NOW, &envs[..1], &["day", "loop", "pass"]);
    assert!(code <= 1, "{out}");
    assert!(
        out.contains("crucial doc unread: billing doc-prd-1"),
        "{out}"
    );
}

#[test]
fn the_text_of_a_document_stays_in_the_document() {
    let home = home();
    let path = doc(&home, "spec.md", SECRET);
    mark(&home, &path);
    session(&home);
    doc(&home, "spec.md", &format!("{SECRET} and more"));
    let (value, said) = pass(&home);
    told(value["documents"].as_array().unwrap(), json!("s1"));
    assert!(!said.contains(SECRET), "{said}");
    let mut folders = vec![home.data.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let found = entry.unwrap().path();
            if found.is_dir() {
                folders.push(found);
            } else {
                let bytes = std::fs::read(&found).unwrap();
                let text = String::from_utf8_lossy(&bytes);
                assert!(!text.contains(SECRET), "{}", found.display());
            }
        }
    }
}

#[test]
fn the_new_flags_refuse_other_uses() {
    let home = home();
    let args = ["work", "project", "source", "billing", "repo", "team/app"];
    let refused = [&args[..], &["--crucial", "on"]].concat();
    let (code, out, err) = home.run(NOW, &refused);
    assert_eq!(code, 2, "{out}{err}");
    assert!(
        out.contains("only a doc source can be crucial"),
        "{out}{err}"
    );

    let (code, out, err) = source(&home, &["doc-other-2", "--changed-at", "2026-10-06T09:00Z"]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("--crucial on"), "{out}{err}");

    let (code, out, err) = source(
        &home,
        &[
            "doc-other-2",
            "--crucial",
            "on",
            "--changed-at",
            "yesterday",
        ],
    );
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("ISO"), "{out}{err}");
}
