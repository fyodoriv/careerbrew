//! Weekly sharing at the local Sunday boundary, with recorded CLI answers.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Setup};

#[test]
fn weekly_reports_count_local_days_and_keep_the_sunday_note() {
    const EVENTS: &str = concat!(
        "{\"ts\":\"2026-10-25T02:00:00Z\",\"event\":\"x\"}\n",
        "{\"ts\":\"2026-10-25T14:00:00Z\",\"event\":\"x\"}\n",
    );
    strict("2026-10-25T20:09:00-04:00");
    let home = oracle::prepare_setup(&Setup {
        id: "map-b2-weekly-local-days",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: America/Toronto\n"),
            (
                "metrics-share.json",
                "{\"machine_id\":\"0123456789abcdef\"}\n",
            ),
            (
                "work/evidence.jsonl",
                "{\"title\":\"Shipped the importer\",\"at\":\"2026-10-26T00:09:00Z\"}\n",
            ),
            ("logs/events.jsonl", EVENTS),
        ],
    });
    // The setup harness removes its event log before taking the snapshot.
    std::fs::write(home.data.join("logs/events.jsonl"), EVENTS).unwrap();
    common::keep(&home);
    oracle::assert_same(
        &home,
        &["metrics", "weekly", "--dry-run"],
        true,
        "the Sunday evidence and two local days are in W43",
    );
}
