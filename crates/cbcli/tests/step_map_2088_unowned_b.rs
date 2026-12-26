//! Recorded command answers for the second group of unassigned unit tests.

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{observe, strict, Home, Setup, Side};
use oracle::{answer, prepare_setup, result, start};

const NOW: &str = "2026-10-30T12:00:00+00:00";
const PRIVATE_DRAFT: &str = "synthetic-private-line: no action needed.";
const PLAIN: (&str, &str) = (".plaintext", "");
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

fn same(home: &Home, args: &[&str], key: &str) {
    let want = answer(key, start(home, args), || {
        result(&observe(home, args, &Side::Python))
    });
    let native = observe(home, args, &Side::Native);
    assert_ne!(native.code, Some(64), "{key}: {native:?}");
    assert_eq!(result(&native), want, "{key}");
}

#[test]
fn saved_and_explicit_pm_text_report_the_rule_without_exporting_the_line() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "map-2088-restricted-pm",
        cli: &[],
        files: &[PLAIN, ZONE, ("day/pm-2026-10-30.md", PRIVATE_DRAFT)],
    });
    same(&home, &["day", "send"], "restricted saved draft");
    let home = prepare_setup(&Setup {
        id: "map-2088-explicit-pm",
        cli: &[],
        files: &[PLAIN, ZONE],
    });
    same(
        &home,
        &["day", "send", "--text", PRIVATE_DRAFT],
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
        same(&home, &["interview", name, "--show"], label);
    }
    same(
        &home,
        &["interview", "  ", "--level", "3", "--show", "--no-sources"],
        "blank company name with explicit display and level options",
    );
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
    same(&home, &["review"], "review of today's kept evidence");
}
