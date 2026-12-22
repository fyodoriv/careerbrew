//! Compare the public proof commands and history with the Python store.
mod common;
use common::*;

const ROWS: &str = concat!(
    r#"{"id":"p1","claim":"synthetic private","project":"Delta","status":"merged","role":"led","start":"2026-10-22","end":"2026-11-02","verdict":"pass","round":1,"sources":[{"url":"https://example.com/a","snapshot":"abc"}],"metric":"3","metric_scope":"week","history":[{"kind":"correct"}]}"#,
    "\n",
    r#"{"id":"p2","claim":"other","project":"Alpha","status":"open","role":"co-led","start":"2026-11-05","end":"2026-11-05","verdict":"pass","round":2,"sources":[],"history":[]}"#,
    "\n",
    r#"{"id":"p3","claim":"old","project":"Alpha","status":"","role":"","start":"","end":"","verdict":"unjudged","round":0,"sources":[],"retired":{"at":"2026-10-01"}}"#,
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
    assert_refused(
        &home,
        &["work", "proofs", "view", "linkedin"],
        "requires privacy scan",
    );
    assert_refused_tty(&home, &["work", "proofs", "list"], "owner text");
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
    assert!(!assert_same(
        &home,
        &[
            "work", "proofs", "correct", "p1", "--field", "role", "--value", "unknown", "--reason",
            "wrong"
        ],
        false,
        "invalid role"
    ));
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
        let (result, _) = compare_live(&protected, args, true, "proof redaction");
        assert_eq!(
            result.stdout.contains("[REDACTED]"),
            !args.contains(&"--json")
        );
    }
}
