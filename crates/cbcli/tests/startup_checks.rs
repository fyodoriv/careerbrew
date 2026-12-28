//! The failure summary is the only repair output that reaches the owner.
use careerbrew_setup::preflight::{failure_detail, repair, repair_detail};

#[test]
fn failure_summary_limits_output_and_strips_controls() {
    let raw = "one\ntwo\r\n\x1b[31mthree\x1b[0m\n\n   \nfour\x07\n\x1b[2K\nfive\n";
    assert_eq!(
        failure_detail("3", raw.as_bytes(), &[]),
        "exit code 3\nthree\nfour\nfive"
    );
    assert_eq!(
        failure_detail("1", &[b'x'; 500], &[]),
        format!("exit code 1\n{}", "x".repeat(200))
    );
    let huge = "old line\n".repeat(20_000) + "last\n";
    assert_eq!(
        failure_detail("1", huge.as_bytes(), &[]).lines().last(),
        Some("last")
    );
    assert_eq!(failure_detail("1", b"", &[]), "exit code 1");
}

#[test]
fn only_a_failure_keeps_the_combined_output() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for (script, ok, detail) in [
        (
            "echo out-1\necho err-2 >&2\necho out-3\nexit 3",
            false,
            "exit code 3\nout-1\nerr-2\nout-3",
        ),
        ("echo synthetic-output", true, ""),
    ] {
        let argv = ["/bin/sh", "-c", script].map(String::from);
        assert_eq!(repair_detail(&argv, dir, &[]), (ok, detail.into()));
        assert_eq!(repair(&argv, dir), ok);
    }
    assert_eq!(
        repair_detail(&[dir.join("missing").display().to_string()], dir, &[]),
        (false, "could not start".into())
    );
}

#[test]
fn bounded_failure_tails_start_at_a_complete_line() {
    let terms = ["Zorblatt".to_owned()];
    let tail = format!("safe\n{}", " ".repeat(65_526));
    let output = format!("Zorblatt\n{tail}");
    assert_eq!(
        failure_detail("1", output.as_bytes(), &terms),
        "exit code 1\nsafe"
    );
    let dir = tempfile::tempdir().unwrap();
    let argv = [
        "/bin/sh",
        "-c",
        "printf 'Zorblatt\\nsafe\\n%65526s' ''; exit 1",
    ]
    .map(String::from);
    assert_eq!(
        repair_detail(&argv, dir.path(), &terms),
        (false, "exit code 1\nsafe".into())
    );
    let aligned = format!("old\nkeep\n{tail}");
    assert_eq!(
        failure_detail("1", aligned.as_bytes(), &terms),
        "exit code 1\nkeep\nsafe"
    );
}
