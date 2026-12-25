//! The tracked checkout never receives a test lesson.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{assert_same, compare_live, prepare_setup};
const FILE: &str = "repo/skills/careerbrew-work-day/LESSONS.md";
const FIRST: &str = "- [L-work-4] check first (metric step_minutes: 4 -> 3, KEEP)";
const NEW: &str = "- [L-work-5] verify the result (metric step_minutes: 3.5 -> 2, KEEP)";
const VERDICT: &str =
    "- [L-indie-2] declined: check the queue (metric step_fail_rate: 1 -> 2, REVERT)";
const TRIALS: &str = concat!(
    r#"{"side":"work","closed":"today","change":"verify the result","metric":"step_minutes","baseline":3.5,"value":2,"lesson":"","verdict":"KEEP"}"#,
    "\n",
    r#"{"side":"work","closed":"today","change":"check the queue","metric":"step_fail_rate","baseline":1,"value":2,"lesson":"L-indie-2","verdict":"REVERT"}"#,
    "\n",
    r#"{"side":"work","closed":"today","lesson":"","verdict":"NO-DATA"}"#,
    "\n",
    r#"{"side":"indie","closed":"today"}"#,
    "\n"
);
fn scratch(files: &'static [(&'static str, &'static str)]) -> Home {
    strict("2026-11-20T09:00:00+00:00");
    let mut h = prepare_setup(&Setup {
        id: "peer",
        cli: &[],
        files,
    });
    let root = h.data.join("repo");
    with_env(&mut h, "CAREERBREW_PEER_ROOT", root.to_str().unwrap());
    h
}
/// The lesson is refused with Python's exit code (`peer_inputs.rs` compares
/// the message).
fn refused(home: &Home, args: &[&str], label: &str) {
    let done = observe(home, args, &Side::Native);
    assert_eq!(done.code, Some(2), "{label}");
    assert!(done.stdout.is_empty(), "{label}");
}

#[test]
fn route302_export() {
    let h = scratch(&[(FILE, FIRST), ("peer/experiments.jsonl", TRIALS)]);
    let args = &["peer", "export"];
    assert_same(&h, args, true, "peer.export");
    assert_eq!(
        observe(&h, args, &Side::Native).stdout,
        format!("{NEW}\n{VERDICT}\n")
    );
    let safe = scratch(&[
        (FILE, FIRST),
        ("peer/experiments.jsonl", TRIALS),
        ("profile.yaml", "name: Synthetic\n"),
    ]);
    assert_same(&safe, args, true, "safe export with profile");
    let protected = scratch(&[
        (FILE, FIRST),
        ("peer/experiments.jsonl", TRIALS),
        ("sensitive-terms.txt", "result\n"),
    ]);
    refused(&protected, args, "redaction");
}
#[test]
fn route302_import() {
    let h = scratch(&[(FILE, FIRST), ("machine.yaml", "role: personal\n")]);
    let source = h._dir.path().join("transfer.txt");
    let args = &["peer", "import", "--file", source.to_str().unwrap()];
    std::fs::write(&source, format!("{FIRST}\n{NEW}\n{VERDICT}\n{NEW}\n")).unwrap();
    assert_same(&h, args, true, "peer.import");
    assert_eq!(
        std::fs::read_to_string(h.data.join(FILE)).unwrap(),
        format!("{FIRST}\n{NEW}\n{VERDICT}\n")
    );
    let redacted = scratch(&[
        (FILE, FIRST),
        ("machine.yaml", "role: personal\n"),
        ("profile.yaml", "sensitive: [imported]\n"),
    ]);
    let redacted_file = redacted._dir.path().join("transfer.txt");
    std::fs::copy(&source, &redacted_file).unwrap();
    let redacted_args = &["peer", "import", "--file", redacted_file.to_str().unwrap()];
    let (status, _) = compare_live(&redacted, redacted_args, true, "import status");
    assert_eq!(status.stdout, "[REDACTED] 2 lesson line(s)\n");
    let unsafe_metric = scratch(&[
        (FILE, FIRST),
        ("machine.yaml", "role: personal\n"),
        ("sensitive-terms.txt", "step_minutes\n"),
    ]);
    refused(&unsafe_metric, args, "sensitive metric");
    assert_eq!(
        std::fs::read_to_string(unsafe_metric.data.join(FILE)).unwrap(),
        FIRST
    );
    std::fs::write(&source, FIRST).unwrap();
    assert_same(&h, args, true, "duplicate");
    assert_eq!(std::fs::read_to_string(h.data.join(FILE)).unwrap(), FIRST);
    let inside = h.data.join(FILE);
    let args_inside = &["peer", "import", "--file", inside.to_str().unwrap()];
    assert_same(&h, args_inside, true, "inside data");
    let corp = scratch(&[(FILE, FIRST), ("machine.yaml", "role: corporate\n")]);
    refused(&corp, args, "corporate");
    std::fs::write(&source, "not a trial").unwrap();
    assert_same(&h, args, true, "malformed");
    for unsafe_text in [
        "read private/notes",
        "read exampleCorp",
        "mail name@example.com",
    ] {
        std::fs::write(&source, NEW.replace("verify the result", unsafe_text)).unwrap();
        refused(&h, args, "unsafe");
        assert_eq!(std::fs::read_to_string(h.data.join(FILE)).unwrap(), FIRST);
    }
}
