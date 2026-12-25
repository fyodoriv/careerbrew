//! Recorded command answers for the second group of unassigned unit tests.

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Setup};
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-10-30T12:00:00+00:00";
const PRIVATE_DRAFT: &str = "synthetic-private-line: no action needed.";
const PLAIN: (&str, &str) = (".plaintext", "");
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

#[test]
fn saved_and_explicit_pm_text_report_the_rule_without_exporting_the_line() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "map-2088-restricted-pm",
        cli: &[],
        files: &[PLAIN, ZONE, ("day/pm-2026-10-30.md", PRIVATE_DRAFT)],
    });
    assert_same(&home, &["day", "send"], true, "restricted saved draft");
    let home = prepare_setup(&Setup {
        id: "map-2088-explicit-pm",
        cli: &[],
        files: &[PLAIN, ZONE],
    });
    assert_same(
        &home,
        &["day", "send", "--text", PRIVATE_DRAFT],
        true,
        "restricted explicit text",
    );
}

#[test]
fn the_unknown_company_keeps_shared_ai_guidance_and_blank_names_fail() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "map-2088-unknown-company",
        cli: &[],
        files: &[PLAIN, ZONE],
    });
    for (name, label) in [
        ("Synthetic Unseeded Company", "unknown company guide"),
        ("  ", "blank company name"),
    ] {
        assert_same(&home, &["interview", name, "--show"], true, label);
    }
}

#[test]
fn review_uses_the_pinned_day_for_evidence_age_and_the_last_workday() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "map-2088-pinned-review",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            (
                "work/evidence.jsonl",
                "{\"id\":\"note:synthetic\",\"kind\":\"note\",\"title\":\"Shipped a synthetic export\",\"at\":\"2026-10-30T12:00:00+00:00\",\"tags\":[\"delivery\"],\"origin\":\"user\"}\n",
            ),
            (
                "day/plan-2026-10-30.json",
                r#"{"day":"2026-10-30","schedule":[{"task":"t001"}]}"#,
            ),
        ],
    });
    assert_same(&home, &["review"], true, "review of today's kept evidence");
}
