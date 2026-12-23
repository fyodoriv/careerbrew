//! Synthetic CLI parity for stale PM records and authorized local source reads.
mod common;
use common::*;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");

#[test]
fn an_unbound_decision_needs_review_without_exposing_a_resolution() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "unbound-decision",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            ("day/.pm-sent-2026-11-19.lock", ""),
            ("work/feed/.lock", ""),
            ("work/projects.yaml", "projects:\n  p-one:\n    kind: promise\n    promise:\n      made_at: '2026-11-19T08:00:00+00:00'\n      pm_decision:\n        day: '2026-11-19'\n        state: done\n"),
        ],
    });
    let (seen, _) = compare_live(
        &home,
        &["work", "promise", "outcomes", "--json"],
        true,
        "unbound decision",
    );
    assert!(seen.stdout.contains("decision-needs-review"));
    assert!(seen.stdout.contains("\"resolutions\": []"));
    assert_same(
        &home,
        &["work", "promise", "stats", "--days", "30", "--json"],
        true,
        "unbound decision stats",
    );
}

#[test]
fn a_local_document_gets_a_checked_stamp_without_printing_its_body() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "local-doc-absorb",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    sources: []\n    tasks: []\n",
            ),
            (
                "work/local-notes.md",
                "- Decided to use the synthetic canary.\nThis is ordinary text.\n",
            ),
        ],
    });
    let path = home.data.join("work/local-notes.md");
    let args = ["work", "project", "absorb", "alpha", path.to_str().unwrap()];
    assert_same_tty(&home, &args, "authorized local document");
    let observed = observe_tty(&home, &args, &Side::Native);
    assert!(observed.stdout.contains("no memory path"));
    assert!(!observed.stdout.contains("synthetic canary"));
}
